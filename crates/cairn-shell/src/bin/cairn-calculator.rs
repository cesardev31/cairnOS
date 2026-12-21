fn main() {
    if let Some(expr) = std::env::args().skip_while(|a| a != "--eval").nth(1) {
        // Para scripts y pruebas: imprime el resultado o sale con error.
        match cairn_shell::calc::eval(&expr) {
            Some(v) => println!("{}", cairn_shell::calc::format(v)),
            None => std::process::exit(1),
        }
        return;
    }
    #[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
    if let Err(e) = cairn_shell::calculator::run() {
        eprintln!("cairn-calculator: {e}");
        std::process::exit(1)
    }
}
