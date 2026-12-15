//! Bloque de entorno de GRUB (`grubenv`): formato de 1024 bytes con relleno `#`.
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

pub const SIGNATURE: &str = "# GRUB Environment Block\n";
pub const DEFAULT_SIZE: usize = 1024;

#[derive(Debug, Clone, Default)]
pub struct GrubEnv {
    values: BTreeMap<String, String>,
    size: usize,
}

impl GrubEnv {
    pub fn load(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Ok(Self {
                values: BTreeMap::new(),
                size: DEFAULT_SIZE,
            });
        }
        let data = fs::read(path).map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
        if data.len() < SIGNATURE.len() || !data.starts_with(SIGNATURE.as_bytes()) {
            return Err(format!("{} no es un bloque de entorno de GRUB", path.display()));
        }
        let mut values = BTreeMap::new();
        for line in data[SIGNATURE.len()..].split(|b| *b == b'\n') {
            if line.is_empty() || line[0] == b'#' {
                break;
            }
            let Some(at) = line.iter().position(|b| *b == b'=') else {
                continue;
            };
            let name = std::str::from_utf8(&line[..at]).map_err(|_| "nombre de entorno inválido")?;
            let value = std::str::from_utf8(&line[at + 1..]).map_err(|_| "valor de entorno inválido")?;
            values.insert(name.to_owned(), value.to_owned());
        }
        Ok(Self {
            values,
            size: data.len().max(DEFAULT_SIZE),
        })
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    pub fn set(&mut self, name: &str, value: &str) {
        self.values.insert(name.to_owned(), value.to_owned());
    }

    pub fn render(&self) -> Result<Vec<u8>, String> {
        let mut body = Vec::new();
        for (name, value) in &self.values {
            if name.is_empty() || value.contains('\n') || name.contains('=') {
                return Err("variable de entorno de GRUB inválida".into());
            }
            body.extend_from_slice(name.as_bytes());
            body.push(b'=');
            body.extend_from_slice(value.as_bytes());
            body.push(b'\n');
        }
        let needed = SIGNATURE.len() + body.len() + 1;
        let size = self.size.max(DEFAULT_SIZE).max(needed);
        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(SIGNATURE.as_bytes());
        out.extend_from_slice(&body);
        while out.len() < size {
            out.push(b'#');
        }
        Ok(out)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let data = self.render()?;
        let temporary = path.with_extension("new");
        {
            let mut file = fs::File::create(&temporary)
                .map_err(|e| format!("no se pudo crear {}: {e}", temporary.display()))?;
            file.write_all(&data)
                .map_err(|e| format!("no se pudo escribir {}: {e}", temporary.display()))?;
            file.sync_all()
                .map_err(|e| format!("no se pudo sincronizar {}: {e}", temporary.display()))?;
        }
        fs::rename(&temporary, path)
            .map_err(|e| format!("no se pudo reemplazar {}: {e}", path.display()))?;
        sync_parent(path);
        Ok(())
    }
}

pub fn sync_parent(path: &Path) {
    // fsync del directorio deja el renombrado visible tras un corte de corriente.
    if let Some(parent) = path.parent() {
        if let Ok(directory) = fs::File::open(parent) {
            let _ = directory.sync_all();
        }
    }
}
