use std::path::PathBuf;
use std::process::ExitCode;

use cairn_settingsd::auth::{AuthPolicy, PeerIdentity};
use cairn_settingsd::backends::BackendSet;
use cairn_settingsd::server::SettingsService;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "Uso: cairn-settingsd [--socket <ruta>] [--mock]\n\
             \n\
             Opciones:\n\
               --socket <ruta>  Ruta del socket Unix (por defecto: /run/cairn/settingsd.sock)\n\
               --mock           Usa backends simulados (por defecto en sistemas no Linux)\n\
               -h, --help       Muestra esta ayuda"
        );
        return ExitCode::SUCCESS;
    }

    let mut socket_path = PathBuf::from("/run/cairn/settingsd.sock");
    let mut use_mock = !cfg!(target_os = "linux");

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" if i + 1 < args.len() => {
                socket_path = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--mock" => {
                use_mock = true;
                i += 1;
            }
            other => {
                eprintln!("cairn-settingsd: opción desconocida '{other}'");
                return ExitCode::from(2);
            }
        }
    }

    #[cfg(target_os = "linux")]
    let backends = if use_mock {
        BackendSet::mock()
    } else {
        BackendSet::linux()
    };

    #[cfg(not(target_os = "linux"))]
    let backends = {
        let _ = use_mock;
        BackendSet::mock()
    };

    let mut service = SettingsService::new(AuthPolicy::default(), backends);
    eprintln!("cairn-settingsd: escuchando en {}", socket_path.display());
    if let Err(err) = service.bind_and_serve(&socket_path, PeerIdentity::desktop_user(1000, 1000), None) {
        eprintln!("cairn-settingsd: error en socket Unix: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
