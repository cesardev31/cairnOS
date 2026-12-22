//! Transparencia de la terminal: la misma que el resto de ventanas.
//!
//! `cairn-terminal` abre foot con la opacidad elegida en Ajustes, y el shell
//! se la cambia a las que ya están abiertas con OSC 11, la secuencia estándar
//! para el color de fondo. Si la persona tiene su propio `foot.ini`, manda él.

use std::ffi::OsString;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// Fondo de `/etc/xdg/foot/foot.ini`.
const BACKGROUND: &str = "0e102c";

/// El clic derecho abre el menú del escritorio (Copiar, Pegar…). Los programas que
/// usan el ratón (vim, htop) lo siguen recibiendo; con Mayús sale igualmente.
const MENU: &str = "[mouse-bindings]\nselect-extend=none\nclipboard-paste=none\npipe-visible=[cairn-terminal --menu] BTN_RIGHT\n";

// Viajan con cairn-terminal: /etc puede conservar la configuración de una
// imagen anterior aunque el paquete del escritorio ya se haya actualizado.
const TAB_KEY: &str = "pipe-visible=[cairn-terminal --tab] Control+t Control+Shift+t\n";
const PASTE_KEY: &str = "clipboard-paste=Control+Shift+v Shift+Insert XF86Paste\n";

fn system_has_tab_binding(config: &str) -> bool {
    let mut keys = false;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            keys = line == "[key-bindings]";
        } else if keys
            && let Some(binding) = line.strip_prefix("pipe-visible=")
            && let Some((command, shortcuts)) = binding.trim().strip_prefix('[').and_then(|s| s.split_once(']'))
            && command.split_whitespace().eq(["cairn-terminal", "--tab"])
            && shortcuts.split('#').next().unwrap_or("").split_whitespace().any(|s| s != "none")
        {
            return true;
        }
    }
    false
}

/// Archivo con el que la Terminal pide el menú: el shell vigila su carpeta.
pub fn menu_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("cairn-terminal-menu"))
}

/// ¿Tiene la cuenta su propia configuración de foot?
fn customized() -> bool {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")));
    config.is_some_and(|dir| dir.join("foot/foot.ini").exists())
}

/// Configuración de foot: la del sistema con la opacidad elegida.
fn configuration(transparency: u8) -> String {
    let alpha = cairn_theme::colors::surface_alpha(transparency);
    // Los pipes son acumulativos en foot. Repetir el mismo comando al incluir
    // una configuración que ya lo lleva provoca un fallo en su lector de ini.
    let inherited = std::fs::read_to_string("/etc/xdg/foot/foot.ini")
        .is_ok_and(|config| system_has_tab_binding(&config));
    let tab = if inherited { "" } else { TAB_KEY };
    format!("include=/etc/xdg/foot/foot.ini\n\n{MENU}\n[key-bindings]\n{tab}{PASTE_KEY}\n[colors-dark]\nalpha={alpha:.2}\n")
}

/// Guarda la configuración para la sesión y devuelve dónde. Va en un archivo
/// porque foot se lo pasa a las ventanas que abre él (Ctrl+Mayús+N).
fn write_configuration(transparency: u8) -> Option<PathBuf> {
    let directory = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    let path = directory.join("cairn-terminal.ini");
    let partial = directory.join(format!(".cairn-terminal.{}", std::process::id()));
    std::fs::write(&partial, configuration(transparency)).ok()?;
    std::fs::rename(&partial, &path).ok()?;
    Some(path)
}

/// Argumentos de foot para la transparencia guardada (0–100).
pub fn arguments(transparency: u8) -> Vec<OsString> {
    if customized() {
        return Vec::new();
    }
    write_configuration(transparency).map_or_else(Vec::new, |path| vec!["--config".into(), path.into()])
}

/// Fondo con su opacidad, en tanto por ciento.
fn background_sequence(transparency: u8) -> String {
    let percent = (cairn_theme::colors::surface_alpha(transparency) * 100.0).round();
    format!("\x1b]11;[{percent}]#{BACKGROUND}\x1b\\")
}

/// Aplica la transparencia a las terminales abiertas; devuelve cuántas son.
pub fn update_open(transparency: u8) -> usize {
    if customized() {
        return 0;
    }
    write_configuration(transparency);
    let sequence = background_sequence(transparency);
    open_terminals(Path::new("/proc"))
        .into_iter()
        .filter(|tty| {
            // Sin esperar: una terminal pausada (Ctrl+S) no debe frenar al shell.
            std::fs::OpenOptions::new()
                .write(true)
                .custom_flags((rustix::fs::OFlags::NONBLOCK | rustix::fs::OFlags::NOCTTY).bits() as i32)
                .open(tty)
                .and_then(|mut tty| tty.write_all(sequence.as_bytes()))
                .is_ok()
        })
        .count()
}

/// Terminales (`/dev/pts/N`) de los programas que foot lanzó en esta cuenta.
fn open_terminals(proc: &Path) -> Vec<PathBuf> {
    let Ok(own) = std::fs::metadata(proc.join("self")).map(|m| m.uid()) else {
        return Vec::new();
    };
    let processes: Vec<(u32, u32, bool)> = std::fs::read_dir(proc)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.metadata().is_ok_and(|m| m.uid() == own))
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
            let (parent, is_foot) = parse_stat(&stat)?;
            Some((pid, parent, is_foot))
        })
        .collect();
    let mut found: Vec<PathBuf> = processes
        .iter()
        .filter(|(_, parent, _)| processes.iter().any(|(pid, _, foot)| pid == parent && *foot))
        .filter_map(|(pid, ..)| std::fs::read_link(proc.join(format!("{pid}/fd/0"))).ok())
        .filter(|tty| tty.starts_with("/dev/pts"))
        .collect();
    found.sort();
    found.dedup();
    found
}

/// Proceso padre y si el programa es foot, de `/proc/<pid>/stat`. El nombre va
/// entre paréntesis y puede llevar espacios.
fn parse_stat(stat: &str) -> Option<(u32, bool)> {
    let (head, tail) = stat.rsplit_once(')')?;
    let name = head.split_once('(')?.1;
    Some((tail.split_whitespace().nth(1)?.parse().ok()?, name == "foot"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_tab_pipe_is_inherited_only_once() {
        assert!(system_has_tab_binding(&format!("[key-bindings]\n{TAB_KEY}")));
        assert!(!system_has_tab_binding(&format!("[mouse-bindings]\n{TAB_KEY}")));
        assert!(!system_has_tab_binding(&format!("[key-bindings]\n#{TAB_KEY}")));
        assert!(!system_has_tab_binding("[key-bindings]\npipe-visible=[cairn-terminal --tab] none\n"));
        assert!(!system_has_tab_binding("[key-bindings]\npipe-visible=[cairn-terminal --tab] none # sin atajo\n"));
        assert!(!system_has_tab_binding("[key-bindings]\npipe-visible=[cairn-terminal --menu] Control+t\n"));
    }

    #[test]
    fn the_terminal_uses_the_opacity_of_the_other_windows() {
        assert_eq!(background_sequence(0), "\x1b]11;[94]#0e102c\x1b\\");
        assert_eq!(background_sequence(100), "\x1b]11;[50]#0e102c\x1b\\");
        assert!(configuration(0).ends_with("[colors-dark]\nalpha=0.94\n"));
        let config = include_str!("../../../config/base/etc/xdg/foot/foot.ini");
        assert!(config.lines().any(|l| l == format!("background={BACKGROUND}")));
    }

    #[test]
    fn process_names_with_spaces_do_not_confuse_the_parent() {
        assert_eq!(parse_stat("12 (foot) S 7 12 12 0"), Some((7, true)));
        assert_eq!(parse_stat("13 (tmux: a) b) S 12 13"), Some((12, false)));
        assert_eq!(parse_stat("basura"), None);
    }
}
