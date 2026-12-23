//! Plan de instalación GPT, independiente de la interfaz y del hardware.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
pub const MIB: u64 = 1024 * 1024;
pub const GIB: u64 = 1024 * MIB;
pub const SOCKET: &str = "/run/cairn-installer/control.sock";
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Disk {
    pub id: String,
    pub name: String,
    pub path: String,
    pub bytes: u64,
    pub partitions: Vec<String>,
    pub blocked: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Plan {
    pub disk_id: String,
    pub path: String,
    pub disk_bytes: u64,
    pub esp_mib: u64,
    pub root_gib: u64,
    pub esp_start: u64,
    pub esp_sectors: u64,
    pub root_start: u64,
    pub root_sectors: u64,
    pub token: String,
}
impl Plan {
    pub fn new(disk: &Disk, esp_mib: u64, root_gib: u64) -> Result<Self, String> {
        if let Some(reason) = &disk.blocked {
            return Err(reason.clone());
        }
        if ![256, 512, 1024].contains(&esp_mib) {
            return Err("EFI debe tener 256, 512 o 1024 MiB".into());
        }
        let sectors = disk.bytes / 512;
        let esp_start = 2048;
        let esp_sectors = esp_mib * 2048;
        let root_start = esp_start + esp_sectors;
        let available = sectors
            .checked_sub(root_start + 34)
            .ok_or("Disco demasiado pequeño")?
            / 2048
            * 2048;
        let root_sectors = if root_gib == 0 {
            available
        } else {
            root_gib.checked_mul(GIB / 512).ok_or("Tamaño inválido")?
        };
        if root_sectors > available || root_sectors < 8 * GIB / 512 {
            return Err("La raíz necesita al menos 8 GiB y debe caber en el disco".into());
        }
        let mut p = Self {
            disk_id: disk.id.clone(),
            path: disk.path.clone(),
            disk_bytes: disk.bytes,
            esp_mib,
            root_gib,
            esp_start,
            esp_sectors,
            root_start,
            root_sectors,
            token: String::new(),
        };
        p.token = format!("{:x}", Sha256::digest(serde_json::to_vec(&p).unwrap()));
        Ok(p)
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Account {
    pub username: String,
    pub display_name: String,
    pub dark: bool,
    pub accent: String,
    pub reduced_motion: bool,
    pub keyboard: String,
    /// Modo claro, oscuro o automático (`light`, `dark`, `auto`); manda sobre `dark`.
    #[serde(default = "default_mode")]
    pub mode: String,
    /// Idioma del escritorio (`es`, `en`…) y región de los formatos (`es_CO`).
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_region")]
    pub region: String,
    #[serde(default = "default_true")]
    pub clock_24h: bool,
    #[serde(default = "default_wallpaper")]
    pub wallpaper: String,
    #[serde(default = "default_dock")]
    pub dock: String,
    /// Navegador elegido (id de Flathub): obligatorio, el sistema no trae uno.
    #[serde(default)]
    pub browser: String,
    /// Más apps de Flathub para instalar en el primer inicio de sesión.
    #[serde(default)]
    pub apps: Vec<String>,
}
fn default_mode() -> String { "dark".into() }
fn default_language() -> String { "es".into() }
fn default_region() -> String { "es_CO".into() }
fn default_true() -> bool { true }
fn default_wallpaper() -> String { "lago".into() }
fn default_dock() -> String { "flotante".into() }
/// Teclados que ofrece el asistente; los acepta también la pantalla de inicio.
pub const KEYBOARDS: [&str; 8] = ["latam", "es", "us", "us-intl", "br", "fr", "de", "it"];
/// Idiomas del escritorio y valores que entiende `desktop.conf`.
pub const LANGUAGES: [&str; 6] = ["es", "en", "pt", "fr", "de", "it"];
pub const MODES: [&str; 3] = ["light", "dark", "auto"];
pub const WALLPAPERS: [&str; 4] = ["lago", "alba", "noche", "bruma"];
pub const DOCKS: [&str; 3] = ["flotante", "barra", "lateral"];
/// ¿Es un id de Flathub (`org.mozilla.firefox`)? Va a un archivo que lee la Tienda.
pub fn flathub_id(v: &str) -> bool {
    v.len() <= 255
        && v.split('.').count() >= 3
        && v.split('.').all(|p| !p.is_empty() && !p.starts_with('-') && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)))
}
impl Default for Account {
    fn default() -> Self {
        Self {
            username: "cairn".into(),
            display_name: String::new(),
            dark: true,
            accent: "indigo".into(),
            reduced_motion: false,
            keyboard: "latam".into(),
            mode: default_mode(),
            language: default_language(),
            region: default_region(),
            clock_24h: true,
            wallpaper: default_wallpaper(),
            dock: default_dock(),
            browser: String::new(),
            apps: Vec::new(),
        }
    }
}
impl Account {
    pub fn validate(&self, password: &str) -> Result<(), String> {
        let u = self.username.as_bytes();
        if u.is_empty()
            || u.len() > 32
            || !u[0].is_ascii_lowercase()
            || !u
                .iter()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(b))
            || ["root", "daemon", "nobody"].contains(&self.username.as_str())
        {
            return Err(
                "Usuario: letra minúscula inicial, letras, números, _ o -; máximo 32".into(),
            );
        }
        if password.chars().count() < 12
            || password.len() > 128
            || password.chars().any(char::is_control)
        {
            return Err("La contraseña necesita al menos 12 caracteres, máximo 128 bytes y ningún carácter de control".into());
        }
        if self.display_name.len() > 80
            || self
                .display_name
                .chars()
                .any(|c| c.is_control() || c == ':')
        {
            return Err("Nombre de cuenta inválido".into());
        }
        if !["indigo", "violeta", "azul", "turquesa", "rosa", "cobre"]
            .contains(&self.accent.as_str())
            || !KEYBOARDS.contains(&self.keyboard.as_str())
            || !MODES.contains(&self.mode.as_str())
            || !LANGUAGES.contains(&self.language.as_str())
            || !WALLPAPERS.contains(&self.wallpaper.as_str())
            || !DOCKS.contains(&self.dock.as_str())
            || !matches!(self.region.split_once('_'), Some((l, c)) if l.len() == 2 && c.len() == 2 && l.bytes().all(|b| b.is_ascii_lowercase()) && c.bytes().all(|b| b.is_ascii_uppercase()))
        {
            return Err("Preferencia inválida".into());
        }
        Ok(())
    }
    /// El navegador es obligatorio; las demás apps, opcionales.
    pub fn validate_apps(&self) -> Result<(), String> {
        if self.browser.is_empty() {
            return Err("Elige un navegador".into());
        }
        if !flathub_id(&self.browser) || self.apps.len() > 64 || !self.apps.iter().all(|a| flathub_id(a)) {
            return Err("Aplicación inválida".into());
        }
        Ok(())
    }
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Request {
    List,
    Plan {
        disk_id: String,
        esp_mib: u64,
        root_gib: u64,
    },
    Install {
        plan: Plan,
        account: Account,
        password: String,
        confirmation: String,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Reply {
    Disks { disks: Vec<Disk> },
    Plan { plan: Plan },
    Progress { percent: u8, message: String },
    Done { root_uuid: String },
    Error { message: String },
    /// Descarga estas apps de Flathub en `home` (la carpeta de la cuenta nueva,
    /// montada donde la persona llega) y responde con [`AppsDone`].
    Apps { home: String, ids: Vec<String>, lang: String },
}
/// Respuesta del asistente a [`Reply::Apps`]: cada id y, si falló, por qué.
#[derive(Serialize, Deserialize, Debug, Default)]
pub struct AppsDone {
    pub results: Vec<(String, Option<String>)>,
    /// Instaladas que necesitan la compatibilidad con X11, que se prepara al entrar.
    #[serde(default)]
    pub x11: Vec<String>,
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for b in data {
        c ^= *b as u32;
        for _ in 0..8 {
            c = (c >> 1) ^ if c & 1 != 0 { 0xedb88320 } else { 0 };
        }
    }
    !c
}
fn set64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes())
}
fn set32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes())
}
/// Tabla primaria y copia de respaldo; sectores lógicos de 512 bytes.
pub fn gpt(plan: &Plan, guids: [[u8; 16]; 3]) -> Vec<(u64, Vec<u8>)> {
    let last = plan.disk_bytes / 512 - 1;
    let mut entries = vec![0u8; 128 * 128];
    let kinds = [
        [
            0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0, 0xa0, 0xc9, 0x3e, 0xc9,
            0x3b,
        ],
        [
            0xaf, 0x3d, 0xc6, 0x0f, 0x83, 0x84, 0x72, 0x47, 0x8e, 0x79, 0x3d, 0x69, 0xd8, 0x47,
            0x7d, 0xe4,
        ],
    ];
    for (i, (start, len, label)) in [
        (plan.esp_start, plan.esp_sectors, "Cairn EFI"),
        (plan.root_start, plan.root_sectors, "CairnOS"),
    ]
    .into_iter()
    .enumerate()
    {
        let e = &mut entries[i * 128..(i + 1) * 128];
        e[..16].copy_from_slice(&kinds[i]);
        e[16..32].copy_from_slice(&guids[i + 1]);
        set64(e, 32, start);
        set64(e, 40, start + len - 1);
        for (j, c) in label.encode_utf16().enumerate() {
            e[56 + j * 2..58 + j * 2].copy_from_slice(&c.to_le_bytes())
        }
    }
    let header = |lba, other, table| {
        let mut b = vec![0u8; 512];
        b[..8].copy_from_slice(b"EFI PART");
        set32(&mut b, 8, 0x10000);
        set32(&mut b, 12, 92);
        set64(&mut b, 24, lba);
        set64(&mut b, 32, other);
        set64(&mut b, 40, 34);
        set64(&mut b, 48, last - 33);
        b[56..72].copy_from_slice(&guids[0]);
        set64(&mut b, 72, table);
        set32(&mut b, 80, 128);
        set32(&mut b, 84, 128);
        set32(&mut b, 88, crc32(&entries));
        let crc = crc32(&b[..92]);
        set32(&mut b, 16, crc);
        b
    };
    let mut mbr = vec![0u8; 512];
    mbr[450] = 0xee;
    set32(&mut mbr, 454, 1);
    set32(&mut mbr, 458, last.min(u32::MAX as u64) as u32);
    mbr[510] = 0x55;
    mbr[511] = 0xaa;
    vec![
        (0, mbr),
        (512, header(1, last, 2)),
        (1024, entries.clone()),
        ((last - 32) * 512, entries.clone()),
        (last * 512, header(last, 1, last - 32)),
    ]
}
#[cfg(test)]
mod tests {
    use super::*;
    fn disk() -> Disk {
        Disk {
            id: "disk".into(),
            name: "Disco".into(),
            path: "/dev/example".into(),
            bytes: 32 * GIB,
            partitions: vec![],
            blocked: None,
        }
    }
    #[test]
    fn geometry_and_backup() {
        let p = Plan::new(&disk(), 512, 0).unwrap();
        assert_eq!(p.root_start % 2048, 0);
        assert!(p.root_start + p.root_sectors <= p.disk_bytes / 512 - 34);
        let blocks = gpt(&p, [[1; 16]; 3]);
        for (_, h) in [&blocks[1], &blocks[4]] {
            assert_eq!(&h[..8], b"EFI PART");
            let mut data = h[..92].to_vec();
            let crc = u32::from_le_bytes(data[16..20].try_into().unwrap());
            data[16..20].fill(0);
            assert_eq!(crc32(&data), crc);
        }
        assert_eq!(blocks[2].1, blocks[3].1);
    }
    #[test]
    fn rejects_protected_and_invalid_layout() {
        let mut d = disk();
        d.blocked = Some("En uso".into());
        assert!(Plan::new(&d, 512, 0).is_err());
        d.blocked = None;
        for (e, r) in [(1, 0), (512, 33), (512, 1), (u64::MAX, u64::MAX)] {
            assert!(Plan::new(&d, e, r).is_err())
        }
        assert!(Plan::new(&d, 1024, 16).is_ok());
    }
    #[test]
    fn credentials_validation() {
        let mut a = Account::default();
        assert!(a.validate("una frase privada larga").is_ok());
        a.username = "root".into();
        assert!(a.validate("una frase privada larga").is_err());
        a.username = "eva".into();
        assert!(a.validate("corta").is_err());
        a.display_name = "Eva:root".into();
        assert!(a.validate("una frase privada larga").is_err());
    }
    #[test]
    fn a_browser_is_required() {
        let mut a = Account::default();
        assert_eq!(a.validate_apps(), Err("Elige un navegador".into()));
        a.browser = "org.mozilla.firefox".into();
        assert!(a.validate_apps().is_ok());
        a.apps = vec!["org.gimp.GIMP".into(), "../../etc/passwd".into()];
        assert!(a.validate_apps().is_err());
        a.apps.pop();
        a.browser = "firefox; rm -rf /".into();
        assert!(a.validate_apps().is_err());
    }
}

#[cfg(unix)]
pub fn exchange(request: &Request, receive: impl FnMut(Reply)) -> Result<(), String> {
    exchange_with(request, receive, |_, _, _| AppsDone::default())
}
/// Como [`exchange`], y además atiende [`Reply::Apps`] con `apps`.
#[cfg(unix)]
pub fn exchange_with(
    request: &Request,
    mut receive: impl FnMut(Reply),
    mut apps: impl FnMut(&str, &[String], &str) -> AppsDone,
) -> Result<(), String> {
    use std::io::{BufRead, Write};
    let mut stream = std::os::unix::net::UnixStream::connect(SOCKET)
        .map_err(|e| format!("No se puede conectar con el instalador: {e}"))?;
    serde_json::to_writer(&mut stream, request).map_err(|e| e.to_string())?;
    stream.write_all(b"\n").map_err(|e| e.to_string())?;
    let mut answer = stream.try_clone().map_err(|e| e.to_string())?;
    for line in std::io::BufReader::new(stream).lines() {
        let value: Reply =
            serde_json::from_str(&line.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        if let Reply::Apps { home, ids, lang } = &value {
            let done = apps(home, ids, lang);
            serde_json::to_writer(&mut answer, &done).map_err(|e| e.to_string())?;
            answer.write_all(b"\n").map_err(|e| e.to_string())?;
            continue;
        }
        let end = matches!(
            value,
            Reply::Done { .. } | Reply::Error { .. } | Reply::Disks { .. } | Reply::Plan { .. }
        );
        receive(value);
        if end {
            return Ok(());
        }
    }
    Err("El instalador cerró la conexión antes de terminar".into())
}
/// Descarga de Flathub las apps `ids` con `cairn install`, como la persona que
/// ejecuta el asistente y con `home` como carpeta personal. `progress` recibe el
/// avance de cada una (0–1000) y su número.
#[cfg(unix)]
pub fn download_apps(home: &str, ids: &[String], lang: &str, mut progress: impl FnMut(usize, u64)) -> AppsDone {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let mut done = AppsDone::default();
    for (k, id) in ids.iter().enumerate() {
        if !flathub_id(id) {
            done.results.push((id.clone(), Some("id no válido".into())));
            continue;
        }
        progress(k, 0);
        let child = Command::new("/usr/bin/cairn")
            .args(["install", id])
            .env("HOME", home)
            .env("LANG", lang)
            .env("CAIRN_STORE", "1")
            .env("CAIRN_X11_LATER", "1")
            .env_remove("XDG_DATA_HOME")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_CACHE_HOME")
            .env_remove("XDG_STATE_HOME")
            .current_dir(home)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let result = match child {
            Ok(mut child) => {
                let errors = child.stderr.take();
                let errors = std::thread::spawn(move || errors.and_then(|e| std::io::read_to_string(e).ok()).unwrap_or_default());
                for line in child.stdout.take().into_iter().flat_map(|o| BufReader::new(o).lines()).map_while(Result::ok) {
                    if let Some(t) = line.strip_prefix("@avance ").and_then(|v| v.trim().parse::<u64>().ok()) {
                        progress(k, t.min(1000));
                    }
                    if line.trim() == "@x11" && !done.x11.contains(id) {
                        done.x11.push(id.clone());
                    }
                }
                let ok = child.wait().is_ok_and(|s| s.success());
                let why = errors.join().unwrap_or_default();
                let last = why.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("cairn no terminó").trim().to_owned();
                (!ok).then_some(last)
            }
            Err(e) => Some(e.to_string()),
        };
        done.results.push((id.clone(), result));
    }
    // Índice de Flathub en la cuenta nueva: trae los iconos de las apps que solo
    // llevan un SVG, así el dock y Aplicaciones los muestran desde el primer inicio.
    if done.results.iter().any(|(_, r)| r.is_none()) {
        let _ = Command::new("/usr/bin/cairn")
            .arg("__flathub")
            .env("HOME", home)
            .env("LANG", lang)
            .env_remove("XDG_DATA_HOME")
            .env_remove("XDG_CACHE_HOME")
            .current_dir(home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    done
}
