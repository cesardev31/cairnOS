#[cfg(target_os = "linux")]
mod service;
fn main() {
    #[cfg(target_os = "linux")]
    if let Err(e) = service::run() {
        eprintln!("cairn-installer: {e}");
        std::process::exit(1)
    }
}
