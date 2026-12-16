//! `cairn`: instala programas ya compilados de Nixpkgs, sin tocar CairnOS.
//!
//! Los paquetes viven en `/nix/store`, cada uno en su carpeta y con sus propias
//! bibliotecas. Cada cuenta elige los suyos en su perfil (`profile`). Nunca
//! compila: si un programa no existe ya compilado, lo dice.
mod catalog;
mod nar;
mod narinfo;
mod net;
mod profile;
mod store;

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
  cairn remove PROGRAMA…    quita (quitar)
  cairn search TEXTO        busca en el catálogo (buscar)
  cairn info PROGRAMA       muestra detalles
  cairn list                programas instalados (lista)
  cairn update              actualiza todos los programas (actualizar)
  cairn rollback            deshace el último cambio (deshacer)
  cairn clean               libera espacio; después no se puede deshacer (limpiar)

Los programas vienen compilados y firmados de Nixpkgs. No modifican el sistema.";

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
        net::fetch(&list, false).map_err(|e| match e.as_str() {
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
    let directory = catalog::downloads()?.join(std::process::id().to_string());
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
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
        println!("Descarga: {} en {} paquetes · Ocupará: {}", size(packed), infos.len(), size(unpacked));
        let files: Vec<_> = infos
            .iter()
            .map(|i| (format!("{CACHE}/{}", i.url), directory.join(format!("{}.nar", &i.name[..32]))))
            .collect();
        net::fetch(&files, std::io::stderr().is_terminal())?;
        println!("Comprobando firmas e instalando…");
        let mut args = vec!["__store-add".as_ref(), directory.as_os_str()];
        args.extend(graphics.as_ref().map(std::ffi::OsStr::new));
        privileged(&args)
    })();
    let _ = fs::remove_dir_all(&directory);
    result
}

fn install(names: &[String]) -> Result<(), String> {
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
    Ok(())
}

fn update() -> Result<(), String> {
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
    Ok(())
}

fn search(query: &str) -> Result<(), String> {
    let catalog = Catalog::load(false)?;
    let found = catalog.search(query);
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
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.into_string().map_err(|_| "argumento no válido"))
        .collect::<Result<_, _>>()?;
    let (command, rest) = args.split_first().map_or(("help", &[][..]), |(c, r)| (c.as_str(), r));
    // Cada cuenta tiene sus programas; con sudo acabarían en la de root.
    let modifies = !matches!(command, "__store-add" | "__store-clean" | "help" | "--help" | "-h");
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
        "search" | "buscar" if !rest.is_empty() => search(&rest.join(" ")),
        "info" => info(one()?),
        "list" | "lista" => {
            let programs = Profile::open()?.programs()?;
            if programs.is_empty() {
                println!("Aún no has instalado programas. Prueba: cairn install git");
            }
            programs.iter().for_each(|p| println!("{} {}", p.name, p.version));
            Ok(())
        }
        "rollback" | "deshacer" => {
            let profile = Profile::open()?;
            profile.rollback()?;
            let names: Vec<String> = profile.programs()?.into_iter().map(|p| p.name).collect();
            println!("✓ Deshecho. Ahora tienes: {}", if names.is_empty() { "nada".into() } else { names.join(", ") });
            Ok(())
        }
        "clean" | "limpiar" => {
            let profile = Profile::open()?;
            profile.forget()?;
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
