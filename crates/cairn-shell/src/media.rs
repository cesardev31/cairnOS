//! Reproductores del bus de sesión MPRIS, independientes de la aplicación.
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
use std::sync::mpsc;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Player {
    pub bus: String,
    pub app: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub position: i64,
    pub length: i64,
    pub can_pause: bool,
    pub can_play: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command { PlayPause, Next, Previous }

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub struct Monitor {
    pub updates: mpsc::Receiver<Vec<Player>>,
    pub commands: mpsc::Sender<(String, Command)>,
}

/// Conserva la selección mientras no haya otro reproductor sonando.
pub fn selected(players: &[Player], current: &str) -> Option<Player> {
    players.iter().find(|p| p.bus == current && p.playing)
        .or_else(|| players.iter().find(|p| p.playing))
        .or_else(|| players.iter().find(|p| p.bus == current))
        .or_else(|| players.first()).cloned()
}

/// La isla muestra los reproductores que suenan o están en pausa, no los detenidos.
pub fn shown(status: &str) -> bool {
    matches!(status, "Playing" | "Paused")
}

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
mod bus {
    use super::*;
    use std::{collections::HashMap, time::Duration};
    use zbus::{Connection, OwnedVariant, Proxy};
    const PATH: &str = "/org/mpris/MediaPlayer2";
    const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

    async fn read(c: &Connection, name: &str) -> zbus::Result<Player> {
        let proxy = Proxy::new(c, name, PATH, PLAYER).await?;
        let status: String = proxy.get_property("PlaybackStatus").await?;
        // Chromium deja registrado un reproductor «Stopped» vacío aunque no
        // suene nada: sin nada que reproducir no es un reproductor para la isla.
        if !shown(&status) {
            return Err(zbus::Error::Failure("detenido".into()));
        }
        let root = Proxy::new(c, name, PATH, "org.mpris.MediaPlayer2").await?;
        let app: String = root.get_property("Identity").await.unwrap_or_else(|_| name.trim_start_matches("org.mpris.MediaPlayer2.").into());
        let mut metadata: HashMap<String, OwnedVariant> = proxy.get_property("Metadata").await.unwrap_or_default();
        let title = metadata.remove("xesam:title").and_then(|v| String::try_from(v).ok()).unwrap_or_else(|| app.clone());
        let artist = metadata.remove("xesam:artist").and_then(|v| Vec::<String>::try_from(v).ok()).unwrap_or_default().join(", ");
        let length = metadata.remove("mpris:length").and_then(|v| i64::try_from(v).ok()).unwrap_or(0).max(0);
        let control: bool = proxy.get_property("CanControl").await.unwrap_or(false);
        Ok(Player {
            bus: name.into(), app, title, artist, length,
            playing: status == "Playing",
            position: proxy.get_property::<i64>("Position").await.unwrap_or(0).max(0),
            can_pause: control && proxy.get_property("CanPause").await.unwrap_or(false),
            can_play: control && proxy.get_property("CanPlay").await.unwrap_or(false),
            can_next: control && proxy.get_property("CanGoNext").await.unwrap_or(false),
            can_previous: control && proxy.get_property("CanGoPrevious").await.unwrap_or(false),
        })
    }

    pub fn spawn() -> Monitor {
        let (updates_tx, updates) = mpsc::sync_channel(2);
        let (commands, commands_rx) = mpsc::channel::<(String, Command)>();
        std::thread::spawn(move || {
            zbus::block_on(async move {
                loop {
                    let builder = zbus::connection::Builder::session().method_timeout(Duration::from_secs(2));
                    let Ok(c) = builder.build().await else { std::thread::sleep(Duration::from_secs(2)); continue };
                    loop {
                        let Ok(dbus) = Proxy::new(&c, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus").await else { break };
                        let Ok(names) = dbus.call::<_, _, Vec<String>>("ListNames", &()).await else { break };
                        let mut players = Vec::new();
                        for name in names.into_iter().filter(|n| n.starts_with("org.mpris.MediaPlayer2.")) {
                            if let Ok(p) = read(&c, &name).await { players.push(p); }
                        }
                        players.sort_by(|a,b| a.bus.cmp(&b.bus));
                        if let Err(mpsc::TrySendError::Disconnected(_)) = updates_tx.try_send(players.clone()) { return }
                        match commands_rx.recv_timeout(Duration::from_secs(1)) {
                            Ok((name, command)) => {
                                let Some(p) = players.iter().find(|p| p.bus == name) else { continue };
                                let allowed = match command {
                                    Command::PlayPause => if p.playing { p.can_pause } else { p.can_play },
                                    Command::Next => p.can_next,
                                    Command::Previous => p.can_previous,
                                };
                                if !allowed { continue }
                                let method = match command { Command::PlayPause => "PlayPause", Command::Next => "Next", Command::Previous => "Previous" };
                                if let Ok(proxy) = Proxy::new(&c, name.as_str(), PATH, PLAYER).await {
                                    if let Err(e) = proxy.call::<_, _, ()>(method, &()).await {
                                        eprintln!("{{\"shell\":\"media-command\",\"error\":{:?}}}", e.to_string());
                                    }
                                }
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => return,
                            Err(mpsc::RecvTimeoutError::Timeout) => {},
                        }
                    }
                    let _ = updates_tx.try_send(Vec::new());
                    std::thread::sleep(Duration::from_secs(1));
                }
            });
        });
        Monitor { updates, commands }
    }
}
#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub use bus::spawn;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn un_reproductor_detenido_no_sale_en_la_isla() {
        assert!(shown("Playing") && shown("Paused"));
        assert!(!shown("Stopped") && !shown(""));
    }

    #[test]
    fn selection_follows_playback_and_preserves_paused_player() {
        let a = Player { bus: "a".into(), ..Player::default() };
        let b = Player { bus: "b".into(), playing: true, ..Player::default() };
        assert_eq!(selected(&[a.clone(), b.clone()], "a"), Some(b.clone()));
        assert_eq!(selected(&[a.clone(), b.clone()], "b"), Some(b));
        assert_eq!(selected(&[a.clone()], "a"), Some(a));
        assert_eq!(selected(&[], "a"), None);
    }
}

#[cfg(all(test, target_os = "linux", feature = "wayland-layer-shell"))]
mod bus_tests {
    use super::*;
    use std::{sync::{Arc, Mutex}, time::{Duration, Instant}};
    struct Root;
    #[zbus::interface(name = "org.mpris.MediaPlayer2")]
    impl Root {
        #[zbus(property)]
        fn identity(&self) -> &str { "Reproductor de prueba" }
    }
    struct Mock(Arc<Mutex<(bool, i32)>>);
    #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
    impl Mock {
        fn play_pause(&self) { let mut s = self.0.lock().unwrap(); s.0 = !s.0; }
        fn next(&self) { self.0.lock().unwrap().1 += 1; }
        fn previous(&self) { self.0.lock().unwrap().1 -= 1; }
        #[zbus(property)]
        fn playback_status(&self) -> String { if self.0.lock().unwrap().0 { "Playing" } else { "Paused" }.into() }
        #[zbus(property)]
        fn metadata(&self) -> std::collections::HashMap<String, zbus::OwnedVariant> {
            std::collections::HashMap::from([
                ("xesam:title".into(), zbus::Str::from(format!("Pista {}", self.0.lock().unwrap().1)).into()),
                ("mpris:length".into(), 120_000_000i64.into()),
            ])
        }
        #[zbus(property)]
        fn position(&self) -> i64 { 30_000_000 }
        #[zbus(property)]
        fn can_control(&self) -> bool { true }
        #[zbus(property)]
        fn can_pause(&self) -> bool { true }
        #[zbus(property)]
        fn can_play(&self) -> bool { true }
        #[zbus(property)]
        fn can_go_next(&self) -> bool { true }
        #[zbus(property)]
        fn can_go_previous(&self) -> bool { false }
    }
    /// Ejecutar bajo dbus-run-session: nunca usa el bus del usuario.
    #[test]
    #[ignore = "requiere bus D-Bus aislado: dbus-run-session -- cargo test ... --ignored"]
    fn discovers_controls_and_removes_players() {
        let state = Arc::new(Mutex::new((true, 1)));
        let c = zbus::block_on(zbus::connection::Builder::session()
            .name("org.mpris.MediaPlayer2.cairn_test")
            .serve_at("/org/mpris/MediaPlayer2", Root)
            .serve_at("/org/mpris/MediaPlayer2", Mock(state.clone())).build()).unwrap();
        let monitor = spawn();
        let wait = |predicate: &dyn Fn(&[Player]) -> bool| {
            let end = Instant::now() + Duration::from_secs(12);
            loop {
                let players = monitor.updates.recv_timeout(Duration::from_secs(4)).unwrap();
                if predicate(&players) { return players; }
                assert!(Instant::now() < end, "estado esperado no recibido: {players:?}");
            }
        };
        let p = wait(&|p| p.iter().any(|p| p.title == "Pista 1"));
        assert_eq!(p[0].position, 30_000_000);
        assert_eq!(p[0].length, 120_000_000);
        assert_eq!(p[0].app, "Reproductor de prueba");
        monitor.commands.send((p[0].bus.clone(), Command::PlayPause)).unwrap();
        wait(&|p| p.first().is_some_and(|p| !p.playing));
        monitor.commands.send((p[0].bus.clone(), Command::Next)).unwrap();
        wait(&|p| p.first().is_some_and(|p| p.title == "Pista 2"));
        monitor.commands.send((p[0].bus.clone(), Command::Previous)).unwrap();
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(state.lock().unwrap().1, 2, "Previous no anunciado no se ejecuta");
        drop(c);
        wait(&|p| p.is_empty());
    }
}
