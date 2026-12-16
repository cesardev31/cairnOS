//! Extrae un archivo NAR (el formato de los paquetes de Nixpkgs) en una ruta nueva.
//!
//! Se ejecuta como administrador sobre datos aún sin comprobar: nunca sigue
//! enlaces ni sobrescribe, y quien llama descarta el resultado si la suma no
//! coincide.
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink};
use std::path::Path;

const MAX_DEPTH: usize = 128;

struct Reader<R> {
    inner: R,
    hash: Sha256,
    left: u64,
}

fn bad<T>(what: &str) -> io::Result<T> {
    Err(io::Error::new(io::ErrorKind::InvalidData, format!("paquete dañado: {what}")))
}

impl<R: Read> Reader<R> {
    fn fill(&mut self, buffer: &mut [u8]) -> io::Result<()> {
        if buffer.len() as u64 > self.left {
            return bad("más largo de lo firmado");
        }
        self.inner.read_exact(buffer)?;
        self.left -= buffer.len() as u64;
        self.hash.update(&*buffer);
        Ok(())
    }
    fn number(&mut self) -> io::Result<u64> {
        let mut b = [0; 8];
        self.fill(&mut b)?;
        Ok(u64::from_le_bytes(b))
    }
    fn padding(&mut self, length: u64) -> io::Result<()> {
        let mut b = [0u8; 8];
        let n = (8 - length % 8) as usize % 8;
        self.fill(&mut b[..n])?;
        if b != [0; 8] { bad("relleno") } else { Ok(()) }
    }
    fn bytes(&mut self, max: u64) -> io::Result<Vec<u8>> {
        let length = self.number()?;
        if length > max {
            return bad("texto demasiado largo");
        }
        let mut b = vec![0; length as usize];
        self.fill(&mut b)?;
        self.padding(length)?;
        Ok(b)
    }
    fn expect(&mut self, text: &str) -> io::Result<()> {
        if self.bytes(64)? == text.as_bytes() { Ok(()) } else { bad(text) }
    }

    fn node(&mut self, path: &Path, depth: usize) -> io::Result<()> {
        use std::os::unix::ffi::OsStringExt;
        if depth > MAX_DEPTH {
            return bad("demasiados niveles");
        }
        self.expect("(")?;
        self.expect("type")?;
        match self.bytes(16)?.as_slice() {
            b"regular" => {
                let mut mode = 0o444;
                let mut tag = self.bytes(16)?;
                if tag == b"executable" {
                    self.expect("")?;
                    mode = 0o555;
                    tag = self.bytes(16)?;
                }
                let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
                if tag == b"contents" {
                    let length = self.number()?;
                    let (mut left, mut buffer) = (length, vec![0; 1 << 16]);
                    while left > 0 {
                        let n = left.min(buffer.len() as u64) as usize;
                        self.fill(&mut buffer[..n])?;
                        file.write_all(&buffer[..n])?;
                        left -= n as u64;
                    }
                    self.padding(length)?;
                    tag = self.bytes(16)?;
                }
                file.set_permissions(fs::Permissions::from_mode(mode))?;
                if tag == b")" { Ok(()) } else { bad("fin de archivo") }
            }
            b"symlink" => {
                self.expect("target")?;
                let target = self.bytes(4096)?;
                symlink(std::ffi::OsString::from_vec(target), path)?;
                self.expect(")")
            }
            b"directory" => {
                fs::create_dir(path)?;
                let mut previous: Option<Vec<u8>> = None;
                loop {
                    match self.bytes(16)?.as_slice() {
                        b")" => break,
                        b"entry" => {}
                        _ => return bad("directorio"),
                    }
                    self.expect("(")?;
                    self.expect("name")?;
                    let name = self.bytes(255)?;
                    if matches!(name.as_slice(), b"" | b"." | b"..")
                        || name.iter().any(|c| matches!(c, 0 | b'/'))
                        || previous.as_ref().is_some_and(|p| *p >= name)
                    {
                        return bad("nombre de archivo");
                    }
                    self.expect("node")?;
                    self.node(&path.join(std::ffi::OsString::from_vec(name.clone())), depth + 1)?;
                    self.expect(")")?;
                    previous = Some(name);
                }
                fs::set_permissions(path, fs::Permissions::from_mode(0o755))
            }
            _ => bad("tipo de archivo"),
        }
    }
}

/// Extrae en `path`, que no debe existir, y comprueba tamaño y suma firmados.
pub fn unpack(input: impl Read, path: &Path, size: u64, hash: &[u8; 32]) -> io::Result<()> {
    let mut reader = Reader { inner: input, hash: Sha256::new(), left: size };
    reader.expect("nix-archive-1")?;
    reader.node(path, 0)?;
    if reader.left != 0 || reader.inner.read(&mut [0])? != 0 {
        return bad("tamaño distinto del firmado");
    }
    if reader.hash.finalize().as_slice() != hash {
        return bad("la suma no coincide con la firmada");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(out: &mut Vec<u8>, b: &[u8]) {
        out.extend((b.len() as u64).to_le_bytes());
        out.extend(b);
        out.resize(out.len().next_multiple_of(8), 0);
    }
    fn archive(name: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for t in [&b"nix-archive-1"[..], b"(", b"type", b"directory", b"entry", b"(", b"name", name, b"node", b"(", b"type", b"regular", b"executable", b"", b"contents", b"hola", b")", b")", b")"] {
            text(&mut out, t);
        }
        out
    }
    fn try_unpack(name: &str, data: &[u8], size: u64, hash: [u8; 32]) -> (io::Result<()>, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("cairn-nar-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        (unpack(data, &path, size, &hash), path)
    }

    #[test]
    fn extrae_y_comprueba() {
        let data = archive(b"hola");
        let hash: [u8; 32] = Sha256::digest(&data).into();
        let (result, path) = try_unpack("ok", &data, data.len() as u64, hash);
        result.unwrap();
        assert_eq!(fs::read(path.join("hola")).unwrap(), b"hola");
        assert_eq!(fs::metadata(path.join("hola")).unwrap().permissions().mode() & 0o777, 0o555);
        fs::remove_dir_all(path).unwrap();
        for (n, size, h) in [("suma", data.len() as u64, [0; 32]), ("corto", data.len() as u64 - 8, hash)] {
            let (result, path) = try_unpack(n, &data, size, h);
            assert!(result.is_err());
            let _ = fs::remove_dir_all(path);
        }
    }

    #[test]
    fn rechaza_salir_del_directorio() {
        for name in [&b".."[..], b"a/b", b"", b"/etc"] {
            let data = archive(name);
            let hash = Sha256::digest(&data).into();
            let (result, path) = try_unpack("fuera", &data, data.len() as u64, hash);
            assert!(result.is_err());
            let _ = fs::remove_dir_all(path);
        }
    }
}
