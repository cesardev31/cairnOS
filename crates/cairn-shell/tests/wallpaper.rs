#![cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]

use std::{fs, process::Command};

#[test]
fn files_action_preserves_fit_and_rejects_invalid_images() {
    let home = std::env::temp_dir().join(format!("cairn-wallpaper-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let config = home.join(".config/cairn");
    fs::create_dir_all(&config).unwrap();
    let prefs = config.join("desktop.conf");
    let source = home.join("El río d'Ana.PNG");
    let action = || {
        Command::new(env!("CARGO_BIN_EXE_cairn-settings"))
            .env("HOME", &home)
            .arg("--set-wallpaper")
            .arg(&source)
            .output()
            .unwrap()
            .status
            .success()
    };
    image::RgbImage::new(2, 3).save(&source).unwrap();
    let bytes = fs::read(&source).unwrap();
    for (before, after) in [("lago", "custom-cover"), ("custom-fit", "custom-fit")] {
        fs::write(&prefs, format!("wallpaper={before}\naccent=rosa\n")).unwrap();
        assert!(action());
        let settings = fs::read_to_string(&prefs).unwrap();
        assert!(settings.contains(&format!("wallpaper={after}\n")));
        assert!(settings.contains("accent=rosa\n"));
    }
    let saved = fs::read(&prefs).unwrap();
    fs::write(&source, b"broken").unwrap();
    assert!(!action());
    assert_eq!(fs::read(&prefs).unwrap(), saved);
    assert_eq!(fs::read(config.join("wallpaper")).unwrap(), bytes);
    fs::remove_dir_all(home).unwrap();
}
