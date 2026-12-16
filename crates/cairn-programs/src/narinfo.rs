//! Ficha firmada de un paquete (`.narinfo`) de la caché de Nixpkgs.
use ed25519_dalek::{Signature, VerifyingKey};

/// Clave pública de cache.nixos.org.
const KEY_NAME: &str = "cache.nixos.org-1";
const KEY: &str = "6NCHdD59X431o0gWypbMrAURkbJ16ZPMQFGspcDShjY=";
pub const STORE: &str = "/nix/store";

#[derive(Debug, Clone)]
pub struct NarInfo {
    /// Nombre dentro de `/nix/store`: `<hash>-<nombre>`.
    pub name: String,
    pub url: String,
    pub compression: String,
    pub file_size: u64,
    pub nar_hash: [u8; 32],
    pub nar_size: u64,
    pub references: Vec<String>,
}

const ALPHABET: &[u8; 32] = b"0123456789abcdfghijklmnpqrsvwxyz";

/// Base 32 de Nix: alfabeto propio y orden de bits invertido.
pub fn base32(text: &str) -> Option<[u8; 32]> {
    if text.len() != 52 {
        return None;
    }
    let mut out = [0u8; 32];
    for (n, c) in text.bytes().rev().enumerate() {
        let digit = ALPHABET.iter().position(|a| *a == c)? as u16;
        let (i, shift) = (n * 5 / 8, n * 5 % 8);
        let value = digit << shift;
        out[i] |= value as u8;
        let carry = (value >> 8) as u8;
        if i + 1 < 32 {
            out[i + 1] |= carry;
        } else if carry != 0 {
            return None;
        }
    }
    Some(out)
}

pub fn base64(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut bits, mut count) = (Vec::new(), 0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | v as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    Some(out)
}

/// Nombre válido de un elemento del almacén. Sin `/` ni caracteres raros: se usa
/// como nombre de archivo con permisos de administrador.
pub fn valid_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() > 33
        && bytes.len() <= 244
        && bytes[..32].iter().all(|c| ALPHABET.contains(c))
        && bytes[32] == b'-'
        && bytes[33] != b'.'
        && bytes[33..].iter().all(|c| c.is_ascii_alphanumeric() || b"+-._?=".contains(c))
}

impl NarInfo {
    /// Interpreta la ficha y exige la firma de la caché sobre nombre, contenido y
    /// dependencias.
    pub fn parse(text: &str) -> Result<Self, String> {
        Self::parse_with(text, KEY_NAME, &base64(KEY).unwrap())
    }

    fn parse_with(text: &str, key_name: &str, key: &[u8]) -> Result<Self, String> {
        let field = |name: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(name)?.strip_prefix(':').map(str::trim))
                .ok_or_else(|| format!("ficha de paquete sin {name}"))
        };
        let path = field("StorePath")?;
        let name = path
            .strip_prefix("/nix/store/")
            .filter(|n| valid_name(n))
            .ok_or("ruta de paquete inválida")?
            .to_owned();
        let hash = field("NarHash")?;
        let nar_hash = hash
            .strip_prefix("sha256:")
            .and_then(base32)
            .ok_or("suma de paquete inválida")?;
        let nar_size: u64 = field("NarSize")?.parse().map_err(|_| "tamaño inválido")?;
        let references: Vec<String> =
            // Sin dependencias, la ficha puede omitir el campo; la firma cubre la lista vacía.
            field("References").unwrap_or("").split_whitespace().map(str::to_owned).collect();
        if !references.iter().all(|r| valid_name(r)) {
            return Err("dependencia inválida".into());
        }
        let list: Vec<String> = references.iter().map(|r| format!("{STORE}/{r}")).collect();
        let message = format!("1;{path};{hash};{nar_size};{}", list.join(","));
        let key = key.try_into().ok().and_then(|k| VerifyingKey::from_bytes(k).ok());
        let key = key.ok_or("clave pública inválida")?;
        let signed = text
            .lines()
            .filter_map(|l| l.strip_prefix("Sig:")?.trim().strip_prefix(key_name)?.strip_prefix(':'))
            .filter_map(|s| Signature::from_slice(&base64(s)?).ok())
            .any(|s| key.verify_strict(message.as_bytes(), &s).is_ok());
        if !signed {
            return Err(format!("firma no válida: {name}"));
        }
        let url = field("URL")?.to_owned();
        let safe = url.starts_with("nar/")
            && !url.contains("..")
            && url.bytes().all(|c| c.is_ascii_alphanumeric() || b"/._-".contains(&c));
        if !safe {
            return Err("dirección de descarga inválida".into());
        }
        Ok(Self {
            name,
            url,
            compression: field("Compression")?.to_owned(),
            file_size: field("FileSize")?.parse().map_err(|_| "tamaño inválido")?,
            nar_hash,
            nar_size,
            references,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const REAL: &str = "StorePath: /nix/store/00ig0g6yvmfkx5n2sm2kbw1456shz6qb-ruby4.0-git-4.0.6
URL: nar/1rv4jij00icap2jxq7zmas9gk10158pikvxlc477484l9428b3bf.nar.zst
Compression: zstd
FileSize: 69028
NarHash: sha256:1rv4jij00icap2jxq7zmas9gk10158pikvxlc477484l9428b3bf
NarSize: 297112
References: 00ig0g6yvmfkx5n2sm2kbw1456shz6qb-ruby4.0-git-4.0.6 7rplapj3x7hkxngf6vk0igv4d1s4xg69-ruby4.0-rchardet-1.10.0 jpfba6gbxgyy18a0g5nx4ghmppikjh4w-ruby4.0-addressable-2.8.7 xihzwlhn3j97m561fd52hcp2gv11cva8-ruby4.0-activesupport-7.2.3 yv662pbrsb5dzd47v2m9vivpfrlvmibi-ruby4.0-process_executer-4.0.0
Sig: cache.nixos.org-1:tAvTfW4jKYlBogBMaew80qckNlbn2LyzHb++3NoX5Q/P1KMzmQx7Ye0+KKRCluXMzqAB/GE0wDtmcElQX2c7Bw==
";

    #[test]
    fn firma_real_y_alterada() {
        assert_eq!(NarInfo::parse(REAL).unwrap().references.len(), 5);
        for (a, b) in [("297112", "297113"), ("rchardet-1.10.0", "rchardet-1.10.1"), ("4.0.6\nURL", "4.0.7\nURL"), ("1rv4jij00icap2jxq7zmas9gk10158pikvxlc477484l9428b3bf\nNarSize", "0rv4jij00icap2jxq7zmas9gk10158pikvxlc477484l9428b3bf\nNarSize")] {
            assert!(REAL.contains(a));
            assert!(NarInfo::parse(&REAL.replace(a, b)).is_err(), "{a}");
        }
        // Quitar las dependencias de una ficha que sí las tiene rompe la firma.
        assert!(NarInfo::parse(&REAL.replace("References:", "Otro:")).is_err());
        assert!(NarInfo::parse(&REAL.replace("cache.nixos.org-1", "otra-1")).is_err());
        assert!(NarInfo::parse(&REAL.replace("URL: nar/", "URL: nar/../")).is_err());
    }

    #[test]
    fn nombres() {
        let h = "00ig0g6yvmfkx5n2sm2kbw1456shz6qb";
        assert!(valid_name(&format!("{h}-git-2.56.1")));
        for bad in ["/../x", "-", "-.oculto", "-a/b", "-a b", "x"] {
            assert!(!valid_name(&format!("{h}{bad}")), "{bad}");
        }
    }
}
