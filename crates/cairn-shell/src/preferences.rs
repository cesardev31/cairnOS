//! Preferencias de la cuenta instalada: formato declarativo, nunca código shell.
use cairn_installer::Account;
use cairn_theme::colors::{Accent, ThemeMode, ThemeTokens, theme_vars};
pub fn load() -> Option<Account> {
    let home = std::env::var_os("HOME")?;
    let text =
        std::fs::read_to_string(std::path::Path::new(&home).join(".config/cairn/desktop.conf"))
            .ok()?;
    let mut a = Account::default();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        match k {
            "dark" => a.dark = v != "false",
            "accent" if Accent::ALL.iter().any(|a| a.id() == v) => a.accent = v.into(),
            "reduced_motion" => a.reduced_motion = v == "true",
            "keyboard" if ["latam", "es", "us"].contains(&v) => a.keyboard = v.into(),
            _ => {}
        }
    }
    Some(a)
}
pub fn theme(a: &Account) -> ThemeTokens {
    theme_vars(
        if a.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        Accent::ALL
            .into_iter()
            .find(|c| c.id() == a.accent)
            .unwrap_or(Accent::Indigo),
        45,
        a.dark,
    )
}
