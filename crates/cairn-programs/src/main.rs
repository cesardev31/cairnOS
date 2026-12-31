//! `cairn`: instala programas ya compilados, sin tocar CairnOS.
//!
//! - De Nixpkgs (`catalog`, `store`, `profile`).
//! - De su fabricante o de un archivo `.deb`, `.rpm`, AppImage o `.tar`
//!   (`sources`, `package`, `apps`), que corren aislados (`sandbox`).
//!
//! Los paquetes de Nixpkgs viven en `/nix/store`, cada uno en su carpeta y con sus propias
//! bibliotecas. Cada cuenta elige los suyos en su perfil (`profile`). Nunca
//! compila: si un programa no existe ya compilado, lo dice.
mod apps;
mod host;
mod catalog;
mod elf;
mod flatpak;
mod nar;
mod open;
mod orca_lock;
mod narinfo;
mod net;
mod package;
mod profile;
mod progress;
mod sandbox;
mod session_x11;
mod services;
mod sources;
mod store;
mod system;
mod windows;

use apps::Apps;
use catalog::Catalog;
use narinfo::NarInfo;
use profile::{Profile, Program, store_name};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{IsTerminal, Write};
use std::path::Path;
use std::process::{Command, ExitCode};

const HELP: &str = "\
cairn: programas para CairnOS

  cairn install PROGRAMA…   instala (también: instalar)
  cairn install org.mozilla.firefox   instala desde Flathub para tu cuenta
  cairn install ARCHIVO     instala un .deb, .rpm, AppImage o .tar descargado
  cairn remove PROGRAMA…    quita (quitar)
  cairn search TEXTO        busca en el catálogo (buscar)
  cairn info PROGRAMA       muestra detalles
  cairn list                programas instalados (lista)
  cairn update              actualiza todos los programas (actualizar)
  cairn system              actualiza CairnOS desde el repositorio [cairn] (sistema)
  cairn system --check      solo mira si hay versión nueva de CairnOS
  cairn rollback            deshace el último cambio (deshacer)
  cairn permit APP archivos|internet|desarrollo si|no
                            permisos de una app descargada (permitir);
                            desarrollo le da tu carpeta personal y tus órdenes
  cairn host ORDEN…         dentro de una app con permiso de desarrollo,
                            ejecuta la orden en el sistema real
  cairn clean               libera espacio; después no se puede deshacer (limpiar)

Los programas vienen compilados: de Nixpkgs, firmados, o de su fabricante, y
estos últimos corren aislados. Ninguno modifica el sistema.";

const CACHE: &str = "https://cache.nixos.org";

fn size(bytes: u64) -> String {
    let mib = bytes as f64 / 1048576.0;
    if mib >= 1024.0 { format!("{:.1} GB", mib / 1024.0) } else { format!("{mib:.1} MB") }
}

/// Fichas de todo lo que falta en el almacén para estos programas.
fn closure(programs: &[Program], directory: &Path) -> Result<Vec<NarInfo>, String> {
    let mut seen = HashSet::new();
    let mut infos = Vec::new();
    let mut wave: Vec<String> =
        programs.iter().flat_map(|p| &p.paths).filter_map(|p| store_name(p)).map(str::to_owned).collect();
    while !wave.is_empty() {
        wave.retain(|name| !store::present(name) && seen.insert(name.clone()));
        let file = |name: &str| directory.join(format!("{}.narinfo", &name[..32]));
        let list: Vec<_> =
            wave.iter().map(|n| (format!("{CACHE}/{}.narinfo", &n[..32]), file(n))).collect();
        net::fetch(&list, false, 0).map_err(|e| match e.as_str() {
            "no existe" => "falta una parte ya compilada en Nixpkgs; no se puede instalar".into(),
            _ => e,
        })?;
        let mut next = Vec::new();
        for name in &wave {
            let text = fs::read_to_string(file(name)).map_err(|e| e.to_string())?;
            let info = NarInfo::parse(&text)?;
            if info.name != *name {
                return Err(format!("el servidor respondió con otro paquete: {}", info.name));
            }
            next.extend(info.references.iter().cloned());
            infos.push(info);
        }
        wave = next;
    }
    Ok(infos)
}

/// ¿Alguno usa libglvnd, con la que los programas buscan el controlador de la GPU?
fn draws(programs: &[Program], infos: &[NarInfo]) -> bool {
    let fetched: HashMap<&str, &NarInfo> = infos.iter().map(|i| (i.name.as_str(), i)).collect();
    let mut pending: Vec<String> =
        programs.iter().flat_map(|p| &p.paths).filter_map(|p| store_name(p)).map(str::to_owned).collect();
    let mut seen = HashSet::new();
    while let Some(name) = pending.pop() {
        if store::is_glvnd(&name) {
            return true;
        }
        if seen.insert(name.clone()) {
            pending.extend(match fetched.get(name.as_str()) {
                Some(info) => info.references.clone(),
                None => store::references(&name).unwrap_or_default(),
            });
        }
    }
    false
}

/// Ejecuta la parte que escribe en el almacén, con `sudo` si hace falta.
fn privileged(args: &[&std::ffi::OsStr]) -> Result<(), String> {
    let root = unsafe { libc::geteuid() } == 0;
    if !root && progress::wanted() {
        return match progress::sudo(args)? {
            true => Ok(()),
            false => Err("no se confirmó la contraseña; no cambió nada".into()),
        };
    }
    let mut command = Command::new(if root { "/usr/bin/cairn" } else { "/usr/bin/sudo" });
    if !root {
        command.arg("/usr/bin/cairn");
    }
    let status = command.args(args).status().map_err(|e| format!("sudo: {e}"))?;
    if status.success() { Ok(()) } else { Err("no se completó; no cambió nada en tus programas".into()) }
}

/// Deja en el almacén todo lo que necesitan `programs`. Si alguno dibuja con OpenGL
/// añade también los controladores gráficos, que no forman parte de sus dependencias.
fn download(programs: &[Program], catalog: &Catalog, renew: bool) -> Result<(), String> {
    let directory = catalog::installers()?;
    let result = (|| {
        let mut infos = closure(programs, &directory)?;
        let mut graphics = None;
        if (renew || !store::graphics_ready()) && draws(programs, &infos) {
            let drivers = catalog::resolve(catalog.find("mesa")?)?;
            let name = drivers.paths.iter().find_map(|p| store_name(p)).ok_or("faltan los controladores gráficos")?;
            if !store::graphics_is(name) {
                graphics = Some(name.to_owned());
                let mut all = programs.to_vec();
                all.push(drivers);
                infos = closure(&all, &directory)?;
            }
        }
        if infos.is_empty() && graphics.is_none() {
            return Ok(());
        }
        let (packed, unpacked) =
            infos.iter().fold((0, 0), |(a, b), i| (a + i.file_size, b + i.nar_size));
        progress::step("descargar", &format!("Descarga: {} en {} paquetes · Ocupará: {}", size(packed), infos.len(), size(unpacked)));
        let files: Vec<_> = infos
            .iter()
            .map(|i| (format!("{CACHE}/{}", i.url), directory.join(format!("{}.nar", &i.name[..32]))))
            .collect();
        net::fetch(&files, progress::wanted() || std::io::stderr().is_terminal(), packed)?;
        progress::step("comprobar", "Comprobando firmas e instalando…");
        let mut args = vec!["__store-add".as_ref(), directory.as_os_str()];
        args.extend(graphics.as_ref().map(std::ffi::OsStr::new));
        privileged(&args)
    })();
    let _ = fs::remove_dir_all(&directory);
    result
}

/// Programas de Nixpkgs que dan a los descargados sus bibliotecas, el filtro del
/// bus de sesión y la compatibilidad con X11.
const BASE: [&str; 3] = ["appimage-run", "xdg-dbus-proxy", "xwayland-satellite"];
/// Bibliotecas de 32 bits (Steam y juegos antiguos); solo se descargan si hacen falta.
const BASE32: &str = "steam-run-free";
/// Nombre con el que se anotan `libGL` y `libdrm` de 32 bits.
const GL32: &str = "graficos-32";

/// `libglvnd` y `libdrm` de 32 bits. Nixpkgs no los publica sueltos: se toman de lo
/// que necesita `lutris-free`, que sí los lleva, sin descargar el resto. Las de
/// 64 bits ya están en el equipo, así que las que faltan son las de 32.
fn gl32_paths(catalog: &Catalog) -> Result<Vec<String>, String> {
    let lutris = catalog::resolve(catalog.find("lutris-free")?)?;
    let directory = catalog::installers()?;
    let infos = closure(&[lutris], &directory);
    let _ = fs::remove_dir_all(&directory);
    let paths: Vec<String> = infos?
        .into_iter()
        .filter(|i| {
            let rest = i.name.get(33..).unwrap_or_default();
            ["libglvnd-", "libdrm-"].iter().any(|p| rest.strip_prefix(p).is_some_and(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.')))
        })
        .map(|i| format!("{}/{}", narinfo::STORE, i.name))
        .collect();
    if paths.is_empty() { Err("faltan las bibliotecas gráficas de 32 bits".into()) } else { Ok(paths) }
}

/// Raíz de un entorno `buildFHSEnv`, buscada entre lo que necesita el programa.
fn fhs_root(program: &Path) -> Result<std::path::PathBuf, String> {
    let mut pending = vec![program.file_name().unwrap_or_default().to_string_lossy().into_owned()];
    let mut seen = HashSet::new();
    while let Some(name) = pending.pop() {
        if name.ends_with("-fhsenv-rootfs") {
            return Ok(Path::new(narinfo::STORE).join(name));
        }
        if seen.insert(name.clone()) {
            pending.extend(store::references(&name)?);
        }
    }
    Err("faltan las bibliotecas de apoyo".into())
}

/// Piezas comunes ya instaladas. Se anotan junto a las versiones del perfil para
/// que `cairn clean` las conserve.
fn base() -> Result<sandbox::Base, String> {
    let text = fs::read_to_string(Profile::open()?.generations_path().join("base/manifest")).map_err(|_| "faltan las bibliotecas de apoyo")?;
    let path = |name: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix(' ')?.split(' ').nth(1))
            .map(std::path::PathBuf::from)
            .filter(|p| p.exists())
            .ok_or("faltan las bibliotecas de apoyo")
    };
    let lib32 = path(BASE32).ok().and_then(|p| fhs_root(&p).ok());
    let gl32 = text
        .lines()
        .find_map(|l| l.strip_prefix(GL32)?.strip_prefix(' '))
        .map(|l| l.split(' ').skip(1).map(std::path::PathBuf::from).filter(|p| p.exists()).collect())
        .unwrap_or_default();
    Ok(sandbox::Base { rootfs: fhs_root(&path(BASE[0])?)?, proxy: path(BASE[1])?, satellite: match satellite() {
        Some(program) => program,
        None => path(BASE[2])?.join("bin/xwayland-satellite"),
    }, lib32, gl32 })
}

/// Puente entre X11 y Wayland del sistema (paquete `cairn-x11`): usa el Mesa y
/// las bibliotecas X de CairnOS, sin descargar nada.
const SYSTEM_SATELLITE: &str = "/usr/bin/xwayland-satellite";

/// Programa del puente: el del sistema o, en equipos aún sin actualizar, el que
/// se descargó de Nixpkgs.
fn satellite() -> Option<std::path::PathBuf> {
    let system = std::path::Path::new(SYSTEM_SATELLITE);
    if system.is_file() && std::path::Path::new("/usr/bin/Xwayland").is_file() {
        return Some(system.to_path_buf());
    }
    let text = fs::read_to_string(Profile::open().ok()?.generations_path().join("base/manifest")).ok()?;
    let line = text.lines().find(|l| l.split(' ').next() == Some(BASE[2]))?;
    line.split(' ').nth(2).map(|p| std::path::PathBuf::from(p).join("bin/xwayland-satellite")).filter(|p| p.exists())
}

/// Compatibilidad con X11 para las apps de Flathub que no hablan Wayland. Con
/// `cairn-x11` ya está; si falta, se descarga de Nixpkgs como antes.
fn ensure_satellite() -> Result<(), String> {
    if satellite().is_some() {
        return Ok(());
    }
    progress::step("bibliotecas", "Preparando la compatibilidad con X11 que pide esta app (solo la primera vez)…");
    let catalog = Catalog::load(false)?;
    let program = catalog::resolve(catalog.find(BASE[2])?)?;
    download(std::slice::from_ref(&program), &catalog, false)?;
    let directory = Profile::open()?.generations_path().join("base");
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let old = fs::read_to_string(directory.join("manifest")).unwrap_or_default();
    let mut text: String = old.lines().filter(|l| l.split(' ').next() != Some(BASE[2])).map(|l| format!("{l}\n")).collect();
    text += &format!("{} {} {}\n", program.name, program.version, program.paths.join(" "));
    fs::write(directory.join("nuevo"), text).and_then(|_| fs::rename(directory.join("nuevo"), directory.join("manifest"))).map_err(|e| e.to_string())
}

fn install_flatpak(id: &str) -> Result<(), String> {
    progress::step("preparar", &format!("Consultando {id} en Flathub…"));
    if flatpak::prepare(id)? && satellite().is_none() {
        // Al instalar CairnOS el almacén común aún no es el del disco nuevo: la
        // compatibilidad con X11 se prepara en la primera sesión.
        if std::env::var_os("CAIRN_X11_LATER").is_some() {
            println!("@x11");
        } else {
            ensure_satellite()?;
        }
    }
    flatpak::install(id)?;
    if !progress::wanted() {
        println!("✓ {id} instalado. Ábrelo desde Aplicaciones o con: cairn run {id}");
    }
    Ok(())
}

/// Descarga las bibliotecas de 32 bits y las anota junto a las demás.
fn ensure_lib32() -> Result<std::path::PathBuf, String> {
    progress::step("bibliotecas", "Preparando las bibliotecas de 32 bits que pide esta app (solo la primera vez)…");
    let catalog = Catalog::load(false)?;
    let program = catalog::resolve(catalog.find(BASE32)?)?;
    let gl = Program { name: GL32.into(), version: "-".into(), paths: gl32_paths(&catalog)? };
    download(&[program.clone(), gl.clone()], &catalog, false)?;
    let manifest = Profile::open()?.generations_path().join("base/manifest");
    let old = fs::read_to_string(&manifest).map_err(|e| e.to_string())?;
    let mut text: String = old.lines().filter(|l| !l.starts_with(&format!("{BASE32} ")) && !l.starts_with(&format!("{GL32} "))).map(|l| format!("{l}\n")).collect();
    for p in [&program, &gl] {
        text += &format!("{} {} {}\n", p.name, p.version, p.paths.join(" "));
    }
    let temporary = manifest.with_file_name("nuevo");
    fs::write(&temporary, text).and_then(|_| fs::rename(&temporary, &manifest)).map_err(|e| e.to_string())?;
    base()?.lib32.ok_or_else(|| "faltan las bibliotecas de 32 bits".into())
}

/// Las instala la primera vez o, con `renew`, las pone al día.
fn ensure_base(renew: bool) -> Result<sandbox::Base, String> {
    let old = base();
    if old.is_ok() && !renew {
        return old;
    }
    progress::step("bibliotecas", "Preparando las bibliotecas que comparten las apps descargadas (solo la primera vez)…");
    let catalog = Catalog::load(false)?;
    let with32 = old.as_ref().is_ok_and(|b| b.lib32.is_some());
    // Con la capa X11 del sistema, el puente de Nixpkgs sobra.
    let system_x11 = std::path::Path::new(SYSTEM_SATELLITE).is_file();
    let names = BASE.iter().copied().filter(|n| !(system_x11 && *n == BASE[2])).chain(with32.then_some(BASE32));
    let mut programs = names.map(|n| catalog::resolve(catalog.find(n)?)).collect::<Result<Vec<_>, String>>()?;
    if with32 {
        programs.push(Program { name: GL32.into(), version: "-".into(), paths: gl32_paths(&catalog)? });
    }
    download(&programs, &catalog, renew)?;
    let directory = Profile::open()?.generations_path().join("base");
    let text: String = programs.iter().map(|p| format!("{} {} {}\n", p.name, p.version, p.paths.join(" "))).collect();
    fs::create_dir_all(&directory)
        .and_then(|_| fs::write(directory.join("nuevo"), text))
        .and_then(|_| fs::rename(directory.join("nuevo"), directory.join("manifest")))
        .map_err(|e| e.to_string())?;
    let new = base()?;
    if old.is_ok_and(|o| o != new) {
        Apps::open()?.relink(&new)?;
    }
    Ok(new)
}

/// Instala un archivo descargado.
/// Nombres del paquete .deb oficial de Steam y su versión en Flathub.
const STEAM_PACKAGES: &[&str] = &["steam", "steam-launcher", "steam-installer"];
const STEAM_FLATHUB: &str = "com.valvesoftware.Steam";

fn install_file(file: &Path, origin: &str, version: &str) -> Result<(), String> {
    let apps = Apps::open()?;
    let file = fs::canonicalize(file).map_err(|_| format!("no existe el archivo {}", file.display()))?;
    let work = apps.work()?;
    let result = (|| {
        let mut info = package::inspect(&file, &work)?;
        // El instalador de Steam monta su propio contenedor de bibliotecas, que no
        // encuentra las de Nixpkgs; la versión de Flathub sí funciona.
        if origin.is_empty() && STEAM_PACKAGES.contains(&info.name.as_str()) && flatpak::available() {
            println!("Steam se instala desde Flathub: su paquete .deb no funciona fuera de Ubuntu.");
            if apps.get(&info.name).is_some() {
                println!("Puedes quitar la copia anterior con: cairn remove {}", info.name);
            }
            return Ok(None);
        }
        // En la tienda el nombre es el suyo, se llame como se llame el paquete.
        if !origin.is_empty() {
            info.name = origin.into();
            if let Some(item) = sources::items().iter().find(|i| i.id == origin) {
                info.title = item.title.into();
            }
        }
        if !version.is_empty() {
            info.version = version.into();
        }
        let mut base = ensure_base(false)?;
        progress::step("organizar", &format!("Instalando {} {}…", info.title, info.version));
        apps.install(&file, &info, &mut base, &work, origin, ensure_lib32).map(Some)
    })();
    let _ = fs::remove_dir_all(&work);
    let Some(app) = result? else { return install_flatpak(STEAM_FLATHUB) };
    if progress::wanted() {
        println!("@listo {}", app.name);
        return Ok(());
    }
    println!("✓ {} {}", app.title, app.version);
    if !app.missing.is_empty() {
        println!("Puede que no abra: pide bibliotecas que no están: {}", app.missing.join(", "));
    }
    if app.window {
        println!("Ábrelo desde Aplicaciones, como los demás.");
    } else {
        println!("Abre una terminal nueva para usarlo.");
    }
    Ok(())
}

fn install_official(item: &sources::Item) -> Result<(), String> {
    let found = sources::latest(&item.origin)?;
    let directory = catalog::downloads()?.join(std::process::id().to_string());
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    let result = (|| {
        progress::step("descargar", &format!("Descargando {} de su fabricante…", item.title));
        let file = sources::fetch(&found, &directory)?;
        install_file(&file, item.id, &found.version)
    })();
    let _ = fs::remove_dir_all(directory);
    result
}

/// Reparte lo pedido: archivos, programas de la tienda y programas de Nixpkgs.
fn install(names: &[String]) -> Result<(), String> {
    let items = sources::items();
    let apps = Apps::open()?;
    let installed = Profile::open()?.programs()?;
    let mut nix = Vec::new();
    for name in names {
        if package::is_file(name) {
            install_file(Path::new(name), "", "")?;
            continue;
        }
        let item = items.iter().find(|i| i.id == name);
        // Lo que ya se instaló de otra fuente se queda en ella: nunca dos copias.
        let elsewhere = item.is_some_and(|i| match &i.origin {
            sources::Origin::Nix(program) => installed.iter().any(|p| p.name == *program),
            _ => apps.get(i.id).is_some(),
        });
        if !elsewhere && flatpak::available() && let Some(id) = flatpak::id(name) {
            install_flatpak(id)?;
            continue;
        }
        match item {
            Some(item) => match &item.origin {
                sources::Origin::Nix(program) => nix.push((*program).to_owned()),
                _ if apps.get(item.id).is_some() => println!("{} ya está instalado.", item.title),
                _ => install_official(item)?,
            },
            None => nix.push(name.clone()),
        }
    }
    if nix.is_empty() { Ok(()) } else { install_nix(&nix) }
}

fn install_nix(names: &[String]) -> Result<(), String> {
    let profile = Profile::open()?;
    let catalog = Catalog::load(false)?;
    let mut programs = profile.programs()?;
    let mut new = Vec::new();
    let mut repair = false;
    for name in names {
        let entry = catalog.find(name)?;
        if programs.iter().chain(&new).any(|p: &Program| p.name == entry.name) {
            println!("{} ya está instalado.", entry.name);
            repair = true;
            continue;
        }
        new.push(catalog::resolve(entry)?);
    }
    // Lo ya instalado puede haber perdido algo, o ser anterior a los controladores gráficos.
    if repair {
        download(&programs, &catalog, false)?;
    }
    if new.is_empty() {
        return Ok(());
    }
    for p in &new {
        println!("Instalando {} {}", p.name, p.version);
    }
    download(&new, &catalog, false)?;
    programs.extend(new.iter().cloned());
    profile.activate(&programs)?;
    for p in &new {
        let commands = commands(p);
        match commands.as_slice() {
            [] => println!("✓ {} {}", p.name, p.version),
            list if list.len() <= 6 => println!("✓ {} {} · orden: {}", p.name, p.version, list.join(", ")),
            list => println!("✓ {} {} · {} órdenes", p.name, p.version, list.len()),
        }
    }
    services::notify(&new.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), true);
    if new.iter().any(has_window) {
        println!("Ábrelo desde Aplicaciones, como los demás.");
    }
    let bin = profile.bin();
    if !std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d == bin)) {
        println!("Abre una terminal nueva para usarlo.");
    }
    Ok(())
}

/// Trae una entrada de escritorio, así que aparece en Aplicaciones.
fn has_window(program: &Program) -> bool {
    program.paths.iter().any(|p| {
        fs::read_dir(Path::new(p).join("share/applications"))
            .is_ok_and(|d| d.flatten().any(|e| e.path().extension().is_some_and(|e| e == "desktop")))
    })
}

/// Entradas de escritorio de un programa de Nixpkgs.
fn entries(program: &Program) -> Vec<String> {
    program
        .paths
        .iter()
        .filter_map(|p| fs::read_dir(Path::new(p).join("share/applications")).ok())
        .flatten()
        .flatten()
        .filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".desktop")?.to_owned()))
        .collect()
}

fn commands(program: &Program) -> Vec<String> {
    let mut list: Vec<String> = program
        .paths
        .iter()
        .filter_map(|p| fs::read_dir(Path::new(p).join("bin")).ok())
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.'))
        .collect();
    list.sort();
    list
}

fn remove(names: &[String]) -> Result<(), String> {
    let apps = Apps::open()?;
    let data = names.iter().any(|n| n == "--data" || n == "--datos");
    let mut nix = Vec::new();
    for name in names.iter().filter(|n| !n.starts_with("--")) {
        if let Some(id) = flatpak::id(name) && flatpak::has(id) {
            flatpak::remove(id, data)?;
        } else if apps.get(name).is_some() {
            let app = apps.remove(name, data)?;
            println!("✓ Quitado: {}{}", app.title, if data { " y sus datos" } else { ". Sus ajustes se conservan; para borrarlos: --datos" });
        } else {
            nix.push(match sources::items().iter().find(|i| i.id == name).map(|i| &i.origin) {
                Some(sources::Origin::Nix(program)) => (*program).to_owned(),
                _ => name.clone(),
            });
        }
    }
    if nix.is_empty() { Ok(()) } else { remove_nix(&nix) }
}

fn remove_nix(names: &[String]) -> Result<(), String> {
    let profile = Profile::open()?;
    let mut programs = profile.programs()?;
    for name in names {
        let before = programs.len();
        programs.retain(|p| p.name != *name);
        if programs.len() == before {
            return Err(format!("«{name}» no está instalado. Mira los tuyos con: cairn list"));
        }
    }
    profile.activate(&programs)?;
    println!("✓ Quitado: {}. Para recuperar el espacio: cairn clean", names.join(", "));
    services::notify(&names.iter().map(String::as_str).collect::<Vec<_>>(), false);
    Ok(())
}

/// Estado completo para la tienda.
fn describe() -> Result<(), String> {
    let nix: Vec<_> = Profile::open()?.programs()?.iter().map(|p| serde_json::json!({"name": p.name, "version": p.version, "window": has_window(p), "entries": entries(p)})).collect();
    let apps: Vec<_> = Apps::open()?.list().iter().map(apps::App::json).collect();
    let flathub = flatpak::available();
    let items: Vec<_> = sources::items().iter().map(|i| {
        let mut row = i.json();
        row["flatpak"] = (flathub && flatpak::id(i.id).is_some()).into();
        row
    }).collect();
    println!("{}", serde_json::json!({"items": items, "flatpaks": flatpak::installed()?, "programs": nix, "apps": apps, "ready": base().is_ok()}));
    Ok(())
}

/// Busca en Nixpkgs para la tienda.
fn find(query: &str) -> Result<(), String> {
    let catalog = Catalog::load(false)?;
    let found: Vec<_> = catalog
        .search(query)
        .into_iter()
        .filter(|e| e.blocked.is_empty())
        .take(40)
        .map(|e| serde_json::json!({"name": e.name, "version": e.version, "summary": e.description}))
        .collect();
    println!("{}", serde_json::Value::from(found));
    Ok(())
}

fn inspect(file: &str) -> Result<(), String> {
    let apps = Apps::open()?;
    let work = apps.work()?;
    let info = package::inspect(Path::new(file), &work);
    let _ = fs::remove_dir_all(work);
    let info = info?;
    let mut json = info.json();
    json["installed"] = apps.get(&info.name).map(|a| a.version).into();
    println!("{json}");
    Ok(())
}

fn run_app(args: &[String]) -> Result<(), String> {
    // Así llegan los accesos directos que exporta Flatpak: opciones y después la app.
    if args.first().is_some_and(|a| a.starts_with("--")) {
        std::process::exit(flatpak::run(args, satellite())?);
    }
    let (name, rest) = args.split_first().ok_or("uso: cairn run APP")?;
    let apps = Apps::open()?;
    if let Some(id) = flatpak::id(name) && flatpak::has(id) {
        let mut args = vec![id.to_owned()];
        args.extend(rest.iter().skip(usize::from(rest.first().is_some_and(|s| s == "--"))).cloned());
        std::process::exit(flatpak::run(&args, satellite())?);
    }
    let app = apps.get(name).ok_or_else(|| format!("«{name}» no se instaló desde un archivo"))?;
    let rest = rest.strip_prefix(&["--".to_owned()][..]).unwrap_or(rest);
    let command = if rest.is_empty() { app.command.clone() } else { rest.to_vec() };
    let code = sandbox::run(&base()?, &app, &apps.directory(name), &apps.data(name), &command)?;
    std::process::exit(code)
}

/// Pone al día las apps de fabricante instaladas desde la tienda.
fn update_official() -> Result<(), String> {
    let apps = Apps::open()?;
    let list = apps.list();
    if !list.is_empty() {
        ensure_base(true)?;
    }
    for app in list {
        let Some(item) = sources::items().into_iter().find(|i| i.id == app.origin) else {
            if app.origin.is_empty() {
                println!("{}: se instaló desde un archivo; para actualizarla instala uno más nuevo.", app.title);
            }
            continue;
        };
        let known = sources::latest(&item.origin).map(|d| d.version);
        match known {
            Ok(v) if !v.is_empty() && v == app.version => {}
            Ok(_) => {
                if let Err(e) = install_official(&item) {
                    eprintln!("{} se queda en {}: {e}", app.title, app.version);
                }
            }
            Err(e) => eprintln!("{} se queda en {}: {e}", app.title, app.version),
        }
    }
    Ok(())
}

fn update() -> Result<(), String> {
    if !flatpak::installed()?.is_empty() {
        flatpak::update()?;
    }
    if !Profile::open()?.programs()?.is_empty() { update_nix()?; }
    update_official()
}

fn update_nix() -> Result<(), String> {
    let profile = Profile::open()?;
    let old = profile.programs()?;
    let catalog = Catalog::load(true)?;
    let mut new = Vec::new();
    for program in &old {
        match catalog.find(&program.name).and_then(catalog::resolve) {
            Ok(p) => new.push(p),
            // Uno que ya no se publica se queda como está; el resto sí avanza.
            Err(e) => {
                eprintln!("{} se queda en {}: {e}", program.name, program.version);
                new.push(program.clone());
            }
        }
    }
    if new == old {
        download(&new, &catalog, true)?;
        println!("Todo está al día.");
        return Ok(());
    }
    let before: HashMap<_, _> = old.iter().map(|p| (&p.name, p)).collect();
    for p in new.iter().filter(|p| before[&p.name] != *p) {
        let was = &before[&p.name].version;
        if *was == p.version {
            println!("{} {} (recompilado con correcciones)", p.name, p.version);
        } else {
            println!("{} {was} → {}", p.name, p.version);
        }
    }
    download(&new, &catalog, true)?;
    profile.activate(&new)?;
    println!("✓ Actualizado. Si algo falla: cairn rollback");
    let changed: Vec<&str> = new.iter().filter(|p| before[&p.name] != *p).map(|p| p.name.as_str()).collect();
    services::notify(&changed, true);
    Ok(())
}

fn search(query: &str) -> Result<(), String> {
    // Primero las apps de Flathub; después los programas de terminal.
    let mut shown = 0;
    if flatpak::available() {
        match flatpak::catalog() {
            Ok(all) => {
                let q = query.to_lowercase();
                let has = |r: &serde_json::Value, k: &str| r[k].as_str().unwrap_or("").to_lowercase().contains(&q);
                let mut rows: Vec<_> = all["apps"].as_array().into_iter().flatten().filter(|r| ["title", "id", "summary"].iter().any(|k| has(r, k))).collect();
                rows.sort_by_key(|r| (!has(r, "title") && !has(r, "id"), r["title"].as_str().unwrap_or("").len()));
                let mut out = std::io::stdout().lock();
                for r in rows.iter().take(10) {
                    let field = |k: &str| r[k].as_str().unwrap_or("");
                    if writeln!(out, "{} · {} (Flathub)\n    {}", field("id"), field("title"), field("summary")).is_err() { return Ok(()); }
                }
                if rows.len() > 10 { let _ = writeln!(out, "… y {} más en Flathub.", rows.len() - 10); }
                shown = rows.len();
            }
            Err(e) => eprintln!("Flathub no está disponible: {e}"),
        }
    }
    let catalog = Catalog::load(false)?;
    let found = catalog.search(query);
    if found.is_empty() && shown > 0 {
        return Ok(());
    }
    if found.is_empty() {
        return Err(format!("no hay programas que coincidan con «{query}»"));
    }
    let mut out = std::io::stdout().lock();
    for e in found.iter().take(25) {
        let note = if e.blocked.is_empty() { "" } else { " [no disponible]" };
        // Una tubería cerrada (`| head`) no es un error.
        if writeln!(out, "{} {}{note}\n    {}", e.name, e.version, e.description).is_err() {
            return Ok(());
        }
    }
    if found.len() > 25 {
        let _ = writeln!(out, "… y {} más. Escribe algo más concreto.", found.len() - 25);
    }
    Ok(())
}

fn info(name: &str) -> Result<(), String> {
    if flatpak::available() && let Some(id) = flatpak::id(name) {
        return flatpak::info(id);
    }
    let catalog = Catalog::load(false)?;
    let e = catalog.find(name)?;
    println!("{} {}\n{}", e.name, e.version, e.description);
    if !e.command.is_empty() {
        println!("Orden: {}", e.command);
    }
    if !e.blocked.is_empty() {
        println!("No se puede instalar: {}", e.blocked);
    }
    Ok(())
}

fn run() -> Result<(), String> {
    // Dentro del encierro, `xdg-open` es este mismo programa (open.rs).
    if std::env::args_os().next().is_some_and(|a| Path::new(&a).file_name().is_some_and(|n| n == "xdg-open")) {
        let args: Vec<String> = std::env::args().skip(1).collect();
        return open::request(&args);
    }
    // `/usr/bin/python3` también es este programa (windows.rs).
    if std::env::args_os().next().is_some_and(|a| Path::new(&a).file_name().is_some_and(|n| n == "python3")) {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        if let Err(e) = windows::python(&args, satellite) {
            eprintln!("python3: {e}");
            // El código con el que la terminal dice «no existe esa orden».
            std::process::exit(127);
        }
        return Ok(());
    }
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string().map_err(|_| "argumento no válido"))
        .collect::<Result<_, _>>()?;
    let (command, rest) = args.split_first().map_or(("help", &[][..]), |(c, r)| (c.as_str(), r));
    // Cada cuenta tiene sus programas; con sudo acabarían en la de root.
    let modifies = !matches!(command, "__store-add" | "__store-clean" | "__system-update" | "help" | "--help" | "-h");
    if modifies && unsafe { libc::geteuid() } == 0 && std::env::var_os("SUDO_USER").is_some() {
        return Err("no hace falta sudo: escribe solo «cairn …»".into());
    }
    let one = || match rest {
        [only] => Ok(only.as_str()),
        _ => Err(format!("uso: cairn {command} NOMBRE")),
    };
    match command {
        "install" | "instalar" | "remove" | "uninstall" | "rm" | "quitar" | "desinstalar" | "borrar" if rest.is_empty() => {
            Err(format!("uso: cairn {command} PROGRAMA…"))
        }
        "install" | "instalar" => install(rest),
        "remove" | "uninstall" | "rm" | "quitar" | "desinstalar" | "borrar" => remove(rest),
        "update" | "upgrade" | "actualizar" => update(),
        // Compatibilidad con X11 para las apps de Flathub que la piden, sin
        // reinstalarlas (las elegidas al instalar CairnOS la dejan para aquí).
        "x11" => ensure_satellite(),
        "system" | "sistema" => match rest {
            [] => system::update(),
            [flag] if flag == "--check" || flag == "comprobar" => system::check(),
            [flag] if flag == "--watch" => system::watch(),
            _ => Err("uso: cairn system [--check]".into()),
        },
        "__system-update" => system::run_as_root(rest.first().is_some_and(|f| f == "--store")),
        "search" | "buscar" if !rest.is_empty() => search(&rest.join(" ")),
        "info" => info(one()?),
        "list" | "lista" => {
            let programs = Profile::open()?.programs()?;
            let apps = Apps::open()?.list();
            apps.iter().for_each(|a| println!("{} {} ({})", a.name, a.version, a.kind));
            let flatpaks = flatpak::installed()?;
            for row in &flatpaks {
                println!("{} {} (Flathub)", row["id"].as_str().unwrap_or(""), row["version"].as_str().unwrap_or(""));
            }
            if programs.is_empty() && apps.is_empty() && flatpaks.is_empty() {
                println!("Aún no has instalado programas. Prueba: cairn install git");
            }
            programs.iter().for_each(|p| println!("{} {}", p.name, p.version));
            Ok(())
        }
        "run" | "abrir" => run_app(rest),
        "host" => host::run(rest).map(|code| std::process::exit(code)),
        "inspect" => inspect(one()?),
        "permit" | "permitir" => match rest {
            [name, what, on] => Apps::open()?.permit(name, what, matches!(on.as_str(), "si" | "sí" | "on" | "yes")),
            _ => Err("uso: cairn permit APP archivos|internet|desarrollo si|no".into()),
        },
        "__flathub" => {
            let _ = writeln!(std::io::stdout(), "{}", flatpak::catalog()?);
            Ok(())
        }
        "__describe" => describe(),
        "__find" => find(&rest.join(" ")),
        "rollback" | "deshacer" => {
            let profile = Profile::open()?;
            let before = profile.programs()?;
            profile.rollback()?;
            let after = profile.programs()?;
            let names: Vec<String> = after.iter().map(|p| p.name.clone()).collect();
            println!("✓ Deshecho. Ahora tienes: {}", if names.is_empty() { "nada".into() } else { names.join(", ") });
            let gone: Vec<&str> =
                before.iter().filter(|p| !names.contains(&p.name)).map(|p| p.name.as_str()).collect();
            let changed: Vec<&str> =
                after.iter().filter(|p| !before.contains(p)).map(|p| p.name.as_str()).collect();
            services::notify(&changed, true);
            services::notify(&gone, false);
            Ok(())
        }
        "clean" | "limpiar" => {
            let profile = Profile::open()?;
            profile.forget()?;
            if flatpak::available() { flatpak::clean()?; }
            privileged(&["__store-clean".as_ref(), profile.generations_path().as_os_str()])
        }
        "__store-add" => match rest {
            [directory] => store::add(Path::new(directory), None),
            [directory, graphics] => store::add(Path::new(directory), Some(graphics)),
            _ => Err("uso interno".into()),
        },
        "__store-clean" => store::clean(Path::new(one()?)),
        "help" | "--help" | "-h" | "ayuda" => {
            println!("{HELP}");
            Ok(())
        }
        other => Err(format!("no conozco «{other}». Escribe: cairn help")),
    }
}

/// «No space left on device» también sale cuando al disco le quedan gigas pero
/// ya no admite más archivos; se dice cuál de las dos cosas pasa y qué hacer.
fn explain(error: String) -> String {
    if !error.contains(&format!("(os error {})", libc::ENOSPC)) {
        return error;
    }
    let mut disk: libc::statvfs = unsafe { std::mem::zeroed() };
    let known = unsafe { libc::statvfs(c"/nix".as_ptr(), &mut disk) } == 0;
    let free = disk.f_bavail as u64 * disk.f_frsize as u64;
    let what = if known && free > 1 << 30 {
        format!("al disco no le caben más archivos, aunque le quedan {} libres", size(free))
    } else {
        "el disco está lleno".to_owned()
    };
    format!("{what}. Libera espacio con: cairn clean")
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("cairn: {}", explain(e));
            ExitCode::FAILURE
        }
    }
}
