//! Instalación de versiones del kernel y del cargador y registro de arranques.
//!
//! La ESP guarda dos versiones del arranque (`current` y `previous`) y un bloque
//! de entorno que GRUB actualiza antes de cargar el núcleo. Si el arranque no
//! llega a los servicios, GRUB pasa a la versión anterior y, tras dos intentos,
//! a la consola de recuperación. `mark-good` deja el estado en la versión que
//! arrancó correctamente; una actualización vuelve a empezar por `current`.
use crate::env::{GrubEnv, sync_parent};
use crate::esp::{Esp, FatUuid};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

const ARTIFACTS: &str = "usr/lib/cairn/boot";
const TEMPLATE: &str = "usr/share/cairn/boot/cairn.cfg.in";
const BOOT_ARGS: &str = "etc/cairn/boot-args";
const INSTALLED: &str = "etc/cairn/installed";
const ESP_BOOT: &str = "EFI/BOOT";
const ESP_ENTRIES: &str = "cairn";
const LOADER: &str = "BOOTX64.EFI";
const LOADER_PREVIOUS: &str = "BOOTOLD.EFI";
const ESP_MENU: &str = "EFI/cairn";
const MENU: &str = "menu.efi";
const ENV_FILE: &str = "grubenv";
const CONFIG_FILE: &str = "cairn.cfg";

pub struct SyncOptions {
    pub root: PathBuf,
    pub esp: Option<PathBuf>,
    pub root_uuid: Option<String>,
    pub esp_uuid: Option<String>,
    /// Consola serie del kernel (`ttyS0`…), para equipos sin pantalla. Sin ella,
    /// la ESP conserva la que tuviera; la pantalla es siempre la primera.
    pub console: Option<String>,
    /// Medio live de solo lectura: GRUB no guarda la cuenta de arranques.
    pub live: bool,
}

/// `ttyS0`…`ttyS9`: lo único que GRUB sabe abrir como consola serie.
pub fn valid_console(name: &str) -> bool {
    name.len() == 5 && name.starts_with("ttyS") && name.as_bytes()[4].is_ascii_digit()
}

struct Artifacts {
    version: String,
    kernel: PathBuf,
    initramfs: PathBuf,
    loader: Option<(PathBuf, String)>,
    menu: Option<PathBuf>,
}

fn valid_name(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn release(root: &Path, name: &str) -> Result<String, String> {
    let path = root.join(ARTIFACTS).join(name);
    let text = fs::read_to_string(&path)
        .map_err(|e| format!("falta {}: {e}", path.display()))?
        .trim()
        .to_owned();
    if !valid_name(&text) {
        return Err(format!("versión inválida en {}: {text}", path.display()));
    }
    Ok(text)
}

fn artifacts(root: &Path) -> Result<Artifacts, String> {
    let version = release(root, "kernel-release")?;
    let kernel = root.join(ARTIFACTS).join("vmlinuz");
    let initramfs = root.join(ARTIFACTS).join("initramfs.cpio.gz");
    for path in [&kernel, &initramfs] {
        if !path.is_file() {
            return Err(format!("falta {}", path.display()));
        }
    }
    if !is_kernel(&kernel)? {
        return Err(format!("{} no es una imagen de kernel x86", kernel.display()));
    }
    if !is_gzip(&initramfs)? {
        return Err(format!("{} no es un initramfs gzip", initramfs.display()));
    }
    let loader_path = root.join(ARTIFACTS).join(LOADER);
    let loader = if loader_path.is_file() {
        let loader_version = release(root, "loader-release")?;
        if !is_efi(&loader_path)? {
            return Err(format!("{} no es un ejecutable EFI", loader_path.display()));
        }
        Some((loader_path, loader_version))
    } else {
        None
    };
    let menu = Some(root.join(ARTIFACTS).join(MENU)).filter(|path| path.is_file());
    if let Some(path) = &menu
        && !is_efi(path)?
    {
        return Err(format!("{} no es un ejecutable EFI", path.display()));
    }
    Ok(Artifacts {
        version,
        kernel,
        initramfs,
        loader,
        menu,
    })
}

fn is_kernel(path: &Path) -> Result<bool, String> {
    let mut header = [0u8; 0x210];
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let n = file.read(&mut header).map_err(|e| e.to_string())?;
    Ok(n >= header.len() && header[0x1fe..0x200] == [0x55, 0xaa] && &header[0x202..0x206] == b"HdrS")
}

fn is_gzip(path: &Path) -> Result<bool, String> {
    let mut magic = [0u8; 2];
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    Ok(file.read(&mut magic).map_err(|e| e.to_string())? == 2 && magic == [0x1f, 0x8b])
}

fn is_efi(path: &Path) -> Result<bool, String> {
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    if length < 64 * 1024 {
        return Ok(false);
    }
    let mut header = [0u8; 1024];
    let n = file.read(&mut header).map_err(|e| e.to_string())?;
    if n < 0x40 || &header[..2] != b"MZ" {
        return Ok(false);
    }
    let at = u32::from_le_bytes(header[0x3c..0x40].try_into().unwrap()) as usize;
    Ok(at + 24 <= n
        && &header[at..at + 4] == b"PE\0\0"
        && u16::from_le_bytes(header[at + 4..at + 6].try_into().unwrap()) == 0x8664)
}

fn copy_atomic(source: &Path, destination: &Path) -> Result<(), String> {
    let temporary = destination.with_extension("new");
    {
        fs::copy(source, &temporary)
            .map_err(|e| format!("no se pudo copiar a {}: {e}", temporary.display()))?;
        fs::File::open(&temporary)
            .and_then(|f| f.sync_all())
            .map_err(|e| format!("no se pudo sincronizar {}: {e}", temporary.display()))?;
    }
    fs::rename(&temporary, destination)
        .map_err(|e| format!("no se pudo reemplazar {}: {e}", destination.display()))?;
    sync_parent(destination);
    Ok(())
}

fn read_root_uuid(options: &SyncOptions) -> Result<Option<String>, String> {
    let Some(text) = options
        .root_uuid
        .clone()
        .or_else(|| crate::esp::cmdline_value("cairn.rootuuid"))
        .or_else(|| {
            fs::read_to_string(options.root.join(INSTALLED))
                .ok()?
                .lines()
                .find_map(|line| line.trim().strip_prefix("root_uuid=").map(str::to_owned))
        })
    else {
        // La ESP de rescate no tiene raíz persistente.
        return Ok(None);
    };
    let text = text.trim().to_owned();
    let bytes = text.as_bytes();
    let valid = bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, c)| {
            if [8, 13, 18, 23].contains(&i) {
                *c == b'-'
            } else {
                c.is_ascii_hexdigit()
            }
        });
    if !valid {
        return Err(format!("UUID de raíz inválido: {text}"));
    }
    Ok(Some(text))
}

fn boot_args(root: &Path) -> Result<String, String> {
    let path = root.join(BOOT_ARGS);
    if !path.exists() {
        return Ok(String::new());
    }
    let text = fs::read_to_string(&path)
        .map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
    let text = text.trim();
    if text.len() > 512 || text.contains('\n') || text.contains('\r') {
        return Err("los argumentos adicionales del kernel no son válidos".into());
    }
    if !text
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '=' | ',' | '.' | '_' | '-' | ':' | '/' | '@'))
    {
        return Err("caracteres no permitidos en los argumentos adicionales del kernel".into());
    }
    Ok(text.to_owned())
}

fn bootloader_entry(esp: &Path) -> String {
    if esp.join(ESP_BOOT).join(LOADER_PREVIOUS).is_file() {
        format!(
            "menuentry 'CairnOS (cargador anterior)' --id cairn-loader-previous {{\n  chainloader ($esp)/{ESP_BOOT}/{LOADER_PREVIOUS}\n  boot\n}}\n"
        )
    } else {
        String::new()
    }
}

fn render_config(
    root: &Path,
    esp: &Path,
    current: &str,
    previous: &str,
    root_uuid: Option<&str>,
    esp_uuid: FatUuid,
) -> Result<String, String> {
    let path = root.join(TEMPLATE);
    let template = fs::read_to_string(&path)
        .map_err(|e| format!("falta la plantilla {}: {e}", path.display()))?;
    let extra = boot_args(root)?;
    let root_arg = match root_uuid {
        Some(uuid) => format!("cairn.rootuuid={uuid}"),
        None => String::new(),
    };
    Ok(template
        .replace("@CURRENT@", current)
        .replace("@PREVIOUS@", previous)
        .replace("@ROOT_ARG@", &root_arg)
        .replace("@ESP_UUID@", &esp_uuid.text())
        .replace("@EXTRA_ARGS@", &extra)
        .replace("@BOOTLOADER_ENTRY@", &bootloader_entry(esp)))
}

fn write_config(esp: &Path, text: &str) -> Result<(), String> {
    let path = esp.join(ESP_BOOT).join(CONFIG_FILE);
    let temporary = path.with_extension("new");
    fs::write(&temporary, text).map_err(|e| format!("no se pudo escribir {}: {e}", temporary.display()))?;
    fs::File::open(&temporary)
        .and_then(|f| f.sync_all())
        .map_err(|e| format!("no se pudo sincronizar {}: {e}", temporary.display()))?;
    fs::rename(&temporary, &path).map_err(|e| format!("no se pudo reemplazar {}: {e}", path.display()))?;
    sync_parent(&path);
    Ok(())
}

fn prune(esp: &Path, keep: &[&str]) -> Result<(), String> {
    let directory = esp.join(ESP_ENTRIES);
    if !directory.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(&directory).map_err(|e| format!("no se pudo listar {}: {e}", directory.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().to_string();
        let version = name
            .strip_prefix("kernel-")
            .or_else(|| name.strip_prefix("initramfs-").map(|v| v.trim_end_matches(".cpio.gz")));
        if let Some(version) = version {
            if !keep.contains(&version) {
                fs::remove_file(entry.path())
                    .map_err(|e| format!("no se pudo borrar {}: {e}", entry.path().display()))?;
            }
        }
    }
    Ok(())
}

fn install_loader(esp: &Path, loader: &Path, version: &str) -> Result<(), String> {
    let target = esp.join(ESP_BOOT).join(LOADER);
    let same = match (fs::read(loader), fs::read(&target)) {
        (Ok(new), Ok(old)) => new == old,
        _ => false,
    };
    if same {
        return Ok(());
    }
    if target.is_file() {
        copy_atomic(&target, &esp.join(ESP_BOOT).join(LOADER_PREVIOUS))?;
    }
    copy_atomic(loader, &target)?;
    println!("CAIRN_BOOT_LOADER {version}");
    Ok(())
}

/// Copia el menú y lo activa si es nuevo: uno que se colgó sigue apagado hasta
/// que llega otra versión o se pide con `cairn-boot menu on`.
fn install_menu(esp: &Path, menu: &Path, environment: &mut GrubEnv) -> Result<(), String> {
    let directory = esp.join(ESP_MENU);
    let target = directory.join(MENU);
    let new = fs::read(menu).map_err(|e| e.to_string())?;
    if fs::read(&target).is_ok_and(|old| old == new) {
        return Ok(());
    }
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    copy_atomic(menu, &target)?;
    if environment.get("cairn_menu") != Some("off") {
        environment.set("cairn_menu", "usable");
    }
    println!("CAIRN_BOOT_MENU installed");
    Ok(())
}

/// Enciende o apaga el menú de arranque.
pub fn menu(on: bool) -> Result<(), String> {
    let esp = Esp::open(None)?;
    if on && !esp.path.join(ESP_MENU).join(MENU).is_file() {
        return Err("el menú no está instalado".into());
    }
    let env_path = esp.path.join(ESP_BOOT).join(ENV_FILE);
    let mut environment = GrubEnv::load(&env_path)?;
    environment.set("cairn_menu", if on { "usable" } else { "off" });
    environment.save(&env_path)?;
    unsafe {
        libc::sync();
    }
    Ok(())
}

pub fn sync(options: &SyncOptions) -> Result<(), String> {
    let root = options.root.clone();
    if options.esp.is_none() && !root.join(INSTALLED).exists() {
        return Err(format!("{} no marca un sistema instalado", root.join(INSTALLED).display()));
    }
    let artifacts = artifacts(&root)?;
    let esp = match &options.esp {
        Some(path) => Esp::directory(path.clone(), options.esp_uuid.as_deref().and_then(FatUuid::parse))?,
        None => Esp::open(options.esp_uuid.clone())?,
    };
    let esp_uuid = esp.uuid.ok_or("falta el UUID de la ESP (--esp-uuid)")?;
    let root_uuid = read_root_uuid(options)?;
    fs::create_dir_all(esp.path.join(ESP_BOOT)).map_err(|e| e.to_string())?;
    fs::create_dir_all(esp.path.join(ESP_ENTRIES)).map_err(|e| e.to_string())?;
    let env_path = esp.path.join(ESP_BOOT).join(ENV_FILE);
    let mut environment = GrubEnv::load(&env_path)?;
    let current = environment.get("cairn_current").map(str::to_owned);
    let good = environment.get("cairn_good").map(str::to_owned);
    let mut previous = environment.get("cairn_previous").map(str::to_owned);
    // La versión que arrancó bien es el respaldo natural; una versión que solo se
    // instaló y nunca llegó a los servicios no reemplaza a la anterior.
    // Repetir la versión instalada conserva el respaldo que hubiera.
    if current.is_some() && good == current && current.as_ref() != Some(&artifacts.version) {
        previous = current.clone();
    }
    if previous.as_deref() == Some(artifacts.version.as_str()) {
        // Volver a instalar la versión de respaldo no la deja como única salida.
        previous = [&current, &good]
            .into_iter()
            .flatten()
            .find(|candidate| *candidate != &artifacts.version)
            .cloned()
            .or_else(|| Some(artifacts.version.clone()));
    }
    let previous = previous.unwrap_or_else(|| artifacts.version.clone());
    let previous = if previous == artifacts.version
        || (esp.path.join(ESP_ENTRIES).join(format!("kernel-{previous}")).is_file()
            && esp.path.join(ESP_ENTRIES).join(format!("initramfs-{previous}")).is_file())
    {
        previous
    } else {
        // Sin archivos de respaldo no se promete una entrada que no arrancaría.
        artifacts.version.clone()
    };
    copy_atomic(
        &artifacts.kernel,
        &esp.path.join(ESP_ENTRIES).join(format!("kernel-{}", artifacts.version)),
    )?;
    copy_atomic(
        &artifacts.initramfs,
        &esp.path.join(ESP_ENTRIES).join(format!("initramfs-{}", artifacts.version)),
    )?;
    environment.set("cairn_current", &artifacts.version);
    environment.set("cairn_previous", &previous);
    environment.set("cairn_state", "current");
    environment.set("cairn_esp_uuid", &esp_uuid.text());
    if let Some(console) = &options.console {
        if !valid_console(console) {
            return Err(format!("consola no válida: {console} (se espera ttyS0…ttyS9)"));
        }
        environment.set("cairn_console", console);
    }
    if options.live {
        environment.set("cairn_live", "1");
    }
    if let Some((loader, version)) = &artifacts.loader {
        install_loader(&esp.path, loader, version)?;
        environment.set("cairn_loader", version);
    }
    if let Some(menu) = &artifacts.menu {
        install_menu(&esp.path, menu, &mut environment)?;
    }
    environment.save(&env_path)?;
    let config = render_config(
        &root,
        &esp.path,
        &artifacts.version,
        &previous,
        root_uuid.as_deref(),
        esp_uuid,
    )?;
    write_config(&esp.path, &config)?;
    prune(&esp.path, &[&artifacts.version, &previous])?;
    unsafe {
        libc::sync();
    }
    println!(
        "CAIRN_BOOT_SYNC current={} previous={} loader={} esp_uuid={}",
        artifacts.version,
        previous,
        environment.get("cairn_loader").unwrap_or("none"),
        esp_uuid.text()
    );
    Ok(())
}

pub fn mark_good() -> Result<(), String> {
    let Some(entry) = crate::esp::cmdline_value("cairn.entry") else {
        println!("CAIRN_BOOT_GOOD entry=none");
        return Ok(());
    };
    if !valid_name(&entry) {
        return Err(format!("entrada de arranque inválida: {entry}"));
    }
    let esp = Esp::open(None)?;
    let env_path = esp.path.join(ESP_BOOT).join(ENV_FILE);
    let mut environment = GrubEnv::load(&env_path)?;
    let known = [environment.get("cairn_current"), environment.get("cairn_previous")];
    if !known.contains(&Some(entry.as_str())) {
        return Err(format!("la entrada {entry} no pertenece a la ESP"));
    }
    let state = "stable";
    environment.set("cairn_state", state);
    environment.set("cairn_good", &entry);
    environment.save(&env_path)?;
    unsafe {
        libc::sync();
    }
    println!("CAIRN_BOOT_GOOD entry={entry} state={state}");
    Ok(())
}

pub fn status(esp: Option<PathBuf>) -> Result<(), String> {
    let esp = match esp {
        Some(path) => Esp::directory(path, None)?,
        None => Esp::open(None)?,
    };
    let environment = GrubEnv::load(&esp.path.join(ESP_BOOT).join(ENV_FILE))?;
    let value = |name: &str| environment.get(name).unwrap_or("none").to_owned();
    let previous_loader = esp.path.join(ESP_BOOT).join(LOADER_PREVIOUS).is_file();
    println!("current={}", value("cairn_current"));
    println!("previous={}", value("cairn_previous"));
    println!("state={}", value("cairn_state"));
    println!("good={}", value("cairn_good"));
    println!("loader={}", value("cairn_loader"));
    println!("menu={}", value("cairn_menu"));
    println!("esp_uuid={}", value("cairn_esp_uuid"));
    println!("loader_previous={}", if previous_loader { "yes" } else { "no" });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Raíz falsa con los artefactos mínimos que `sync` valida.
    fn root(base: &Path, version: &str) -> PathBuf {
        let root = base.join(format!("root-{version}"));
        let artifacts = root.join(ARTIFACTS);
        fs::create_dir_all(&artifacts).unwrap();
        fs::create_dir_all(root.join("usr/share/cairn/boot")).unwrap();
        let mut kernel = vec![0u8; 0x210];
        kernel[0x1fe..0x200].copy_from_slice(&[0x55, 0xaa]);
        kernel[0x202..0x206].copy_from_slice(b"HdrS");
        fs::write(artifacts.join("vmlinuz"), kernel).unwrap();
        fs::write(artifacts.join("initramfs.cpio.gz"), [0x1f, 0x8b, 0, 0]).unwrap();
        fs::write(artifacts.join("kernel-release"), format!("{version}\n")).unwrap();
        fs::write(
            root.join(TEMPLATE),
            "current=@CURRENT@ previous=@PREVIOUS@ @ROOT_ARG@ esp=@ESP_UUID@\n",
        )
        .unwrap();
        root
    }

    fn sync_to(root: PathBuf, esp: &Path) {
        sync(&SyncOptions {
            root,
            esp: Some(esp.to_owned()),
            root_uuid: Some("64183087-7912-45cd-9c90-fbd85f64f313".into()),
            esp_uuid: Some("ABCD-1234".into()),
            console: None,
            live: false,
        })
        .unwrap();
    }

    fn env(esp: &Path) -> GrubEnv {
        GrubEnv::load(&esp.join(ESP_BOOT).join(ENV_FILE)).unwrap()
    }

    #[test]
    fn actualizacion_conserva_la_version_buena_como_anterior() {
        let base = std::env::temp_dir().join(format!("cairn-boot-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let esp = base.join("esp");
        fs::create_dir_all(&esp).unwrap();

        sync_to(root(&base, "1.0"), &esp);
        let first = env(&esp);
        assert_eq!(first.get("cairn_current"), Some("1.0"));
        assert_eq!(first.get("cairn_previous"), Some("1.0"));
        assert_eq!(first.get("cairn_state"), Some("current"));

        // Arranque correcto de 1.0 (lo que haría mark-good).
        let mut good = env(&esp);
        good.set("cairn_state", "stable");
        good.set("cairn_good", "1.0");
        good.save(&esp.join(ESP_BOOT).join(ENV_FILE)).unwrap();

        sync_to(root(&base, "2.0"), &esp);
        let second = env(&esp);
        assert_eq!(second.get("cairn_current"), Some("2.0"));
        assert_eq!(second.get("cairn_previous"), Some("1.0"));
        assert_eq!(second.get("cairn_state"), Some("current"));
        assert!(esp.join("cairn/kernel-1.0").is_file());
        assert!(esp.join("cairn/kernel-2.0").is_file());

        // 2.0 nunca arrancó bien: instalar 3.0 no debe sacrificar a 1.0.
        sync_to(root(&base, "3.0"), &esp);
        let third = env(&esp);
        assert_eq!(third.get("cairn_current"), Some("3.0"));
        assert_eq!(third.get("cairn_previous"), Some("1.0"));
        assert!(!esp.join("cairn/kernel-2.0").exists());
        let config = fs::read_to_string(esp.join(ESP_BOOT).join(CONFIG_FILE)).unwrap();
        assert!(config.contains("current=3.0 previous=1.0"));
        assert!(config.contains("cairn.rootuuid=64183087-7912-45cd-9c90-fbd85f64f313"));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn repetir_la_version_conserva_el_respaldo_y_el_menu_apagado() {
        let base = std::env::temp_dir().join(format!("cairn-boot-menu-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let esp = base.join("esp");
        fs::create_dir_all(&esp).unwrap();
        let write = |name: &str, value: &str| {
            let mut environment = env(&esp);
            environment.set(name, value);
            environment.save(&esp.join(ESP_BOOT).join(ENV_FILE)).unwrap();
        };
        let menu = |version: &str, mark: u8| {
            let mut image = vec![mark; 70 * 1024];
            image[..2].copy_from_slice(b"MZ");
            image[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
            image[0x40..0x46].copy_from_slice(b"PE\0\0\x64\x86");
            let root = root(&base, version);
            fs::write(root.join(ARTIFACTS).join(MENU), image).unwrap();
            root
        };
        sync_to(root(&base, "1.0"), &esp);
        assert_eq!(env(&esp).get("cairn_menu"), None);
        write("cairn_good", "1.0");
        sync_to(menu("2.0", 1), &esp);
        assert_eq!(env(&esp).get("cairn_menu"), Some("usable"));
        assert!(esp.join("EFI/cairn/menu.efi").is_file());

        // Se colgó: la misma copia no lo vuelve a encender, y 1.0 sigue de respaldo.
        write("cairn_good", "2.0");
        write("cairn_menu", "trying");
        sync_to(menu("2.0", 1), &esp);
        assert_eq!(env(&esp).get("cairn_menu"), Some("trying"));
        assert_eq!(env(&esp).get("cairn_previous"), Some("1.0"));
        assert!(esp.join("cairn/kernel-1.0").is_file());

        // Otra versión del menú sí, salvo que la persona lo haya apagado.
        sync_to(menu("2.0", 2), &esp);
        assert_eq!(env(&esp).get("cairn_menu"), Some("usable"));
        write("cairn_menu", "off");
        sync_to(menu("2.0", 3), &esp);
        assert_eq!(env(&esp).get("cairn_menu"), Some("off"));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn grubenv_ocupa_un_bloque_de_1024_bytes() {
        let mut environment = GrubEnv::default();
        environment.set("cairn_state", "current");
        let data = environment.render().unwrap();
        assert_eq!(data.len(), 1024);
        assert!(data.starts_with(crate::env::SIGNATURE.as_bytes()));
        assert!(data.ends_with(b"#"));
    }

    #[test]
    fn consola_serie_solo_si_se_pide_y_se_conserva() {
        let base = std::env::temp_dir().join(format!("cairn-boot-consola-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let esp = base.join("esp");
        fs::create_dir_all(&esp).unwrap();
        let options = |console: Option<&str>, version| SyncOptions {
            root: root(&base, version),
            esp: Some(esp.clone()),
            root_uuid: Some("64183087-7912-45cd-9c90-fbd85f64f313".into()),
            esp_uuid: Some("ABCD-1234".into()),
            console: console.map(str::to_owned),
            live: false,
        };
        sync(&options(None, "1.0")).unwrap();
        assert_eq!(env(&esp).get("cairn_console"), None);
        sync(&options(Some("ttyS0"), "1.0")).unwrap();
        assert_eq!(env(&esp).get("cairn_console"), Some("ttyS0"));
        // Una actualización posterior no la pierde.
        sync(&options(None, "1.1")).unwrap();
        assert_eq!(env(&esp).get("cairn_console"), Some("ttyS0"));
        assert!(sync(&options(Some("tty0 rdinit=/bin/sh"), "1.1")).is_err());
        assert!(!valid_console("ttyS") && !valid_console("ttyUSB0") && valid_console("ttyS1"));
        let config = fs::read_to_string(esp.join(ESP_BOOT).join(CONFIG_FILE)).unwrap();
        assert!(!config.contains("console=ttyS"), "la serie solo llega por la variable");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn uuid_fat_y_nombres() {
        assert_eq!(FatUuid::parse("abcd-1234").unwrap().text(), "ABCD-1234");
        assert!(FatUuid::parse("abcd").is_none());
        assert!(valid_name("7.3.8-cairn"));
        assert!(!valid_name("../x"));
    }
}
