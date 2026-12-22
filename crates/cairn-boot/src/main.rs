//! Herramienta de arranque de CairnOS.
//!
//! `sync` instala el kernel, el initramfs y el cargador del sistema en la ESP
//! con dos versiones y regenera la configuración de GRUB. `mark-good` registra
//! que el arranque llegó a los servicios. `menu` enciende o apaga el menú de
//! arranque. `status` lee el estado sin modificarlo.
mod boot;
mod env;
mod esp;

use std::path::PathBuf;

fn usage() -> ! {
    eprintln!(
        "uso: cairn-boot sync [--root DIR] [--esp DIR] [--root-uuid UUID] [--esp-uuid UUID] [--console ttyS0] [--live]\n\
         \x20     cairn-boot mark-good\n\
         \x20     cairn-boot menu on|off\n\
         \x20     cairn-boot status [--esp DIR]"
    );
    std::process::exit(2)
}

fn value(args: &mut std::iter::Peekable<std::vec::IntoIter<String>>, name: &str) -> String {
    match args.next() {
        Some(value) => value,
        None => {
            eprintln!("falta el valor de {name}");
            std::process::exit(2);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut args = args.into_iter().peekable();
    let Some(command) = args.next() else { usage() };
    let result = match command.as_str() {
        "sync" => {
            let mut options = boot::SyncOptions {
                root: PathBuf::from("/"),
                esp: None,
                root_uuid: None,
                esp_uuid: None,
                console: None,
                live: false,
            };
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--root" => options.root = PathBuf::from(value(&mut args, "--root")),
                    "--esp" => options.esp = Some(PathBuf::from(value(&mut args, "--esp"))),
                    "--root-uuid" => options.root_uuid = Some(value(&mut args, "--root-uuid")),
                    "--esp-uuid" => options.esp_uuid = Some(value(&mut args, "--esp-uuid")),
                    "--console" => options.console = Some(value(&mut args, "--console")),
                    "--live" => options.live = true,
                    other => {
                        eprintln!("opción desconocida: {other}");
                        usage();
                    }
                }
            }
            boot::sync(&options)
        }
        "mark-good" => {
            if args.next().is_some() {
                usage();
            }
            boot::mark_good()
        }
        "menu" => match (args.next().as_deref(), args.next()) {
            (Some("on"), None) => boot::menu(true),
            (Some("off"), None) => boot::menu(false),
            _ => usage(),
        },
        "status" => {
            let mut esp = None;
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--esp" => esp = Some(PathBuf::from(value(&mut args, "--esp"))),
                    other => {
                        eprintln!("opción desconocida: {other}");
                        usage();
                    }
                }
            }
            boot::status(esp)
        }
        other => {
            eprintln!("orden desconocida: {other}");
            usage();
        }
    };
    if let Err(error) = result {
        eprintln!("cairn-boot: {error}");
        std::process::exit(1);
    }
}
