//! Elegir una red Wi-Fi: lo que comparten Ajustes y el asistente de instalación.
//!
//! [`Picker`] es el estado (redes a la vista, la elegida, la contraseña que se
//! escribe) y decide qué pedir; [`Client`] habla con `cairn-wifi` en otro hilo
//! para que la ventana no espere nunca a la radio.
use crate::i18n::tr;
use cairn_wifi::{Failure, Link, Network, Report, Security};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// La lista está a la vista (`true`): se busca y se refresca.
    Watch(bool),
    Enable(bool),
    Connect(Vec<u8>, Option<String>),
    Disconnect,
    Forget(Vec<u8>),
}

/// Pulsaciones en la lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Press {
    Toggle,
    Choose(Vec<u8>),
    /// Conecta con la contraseña escrita.
    Join,
    Reveal,
    Disconnect,
    Forget(Vec<u8>),
}

#[derive(Debug, Default)]
pub struct Picker {
    pub report: Report,
    /// `false` hasta que responde el servicio: no se afirma que falte el adaptador.
    pub known: bool,
    /// Red que espera su contraseña.
    pub chosen: Option<Vec<u8>>,
    pub password: String,
    pub reveal: bool,
    pub error: Option<String>,
}

impl Picker {
    fn clear(&mut self) {
        self.chosen = None;
        self.password.clear();
        self.reveal = false;
    }

    fn connect(&mut self, ssid: Vec<u8>, password: Option<String>) -> Option<Command> {
        // Se enseña ya; el servicio lo confirmará o lo corregirá.
        self.report.link = Link::Connecting;
        self.report.ssid = ssid.clone();
        self.report.failure = None;
        self.error = None;
        Some(Command::Connect(ssid, password))
    }

    pub fn press(&mut self, press: Press) -> Option<Command> {
        match press {
            Press::Toggle => {
                self.report.enabled = !self.report.enabled;
                self.report.networks.clear();
                self.report.link = Link::Idle;
                self.error = None;
                self.clear();
                Some(Command::Enable(self.report.enabled))
            }
            Press::Choose(ssid) => {
                if self.chosen.as_ref() == Some(&ssid) {
                    self.clear();
                    return None;
                }
                let network = self.report.networks.iter().find(|n| n.ssid == ssid)?;
                let (security, ready) = (network.security, network.active || self.connecting(&ssid));
                let saved = network.saved && !self.rejected(&ssid);
                self.clear();
                match security {
                    _ if ready => None,
                    Security::Unsupported => None,
                    Security::Password if !saved => {
                        self.chosen = Some(ssid);
                        None
                    }
                    _ => self.connect(ssid, None),
                }
            }
            Press::Join => {
                let ssid = self.chosen.clone().filter(|_| self.can_join())?;
                let password = std::mem::take(&mut self.password);
                self.clear();
                self.connect(ssid, Some(password))
            }
            Press::Reveal => {
                self.reveal = !self.reveal;
                None
            }
            Press::Disconnect => {
                self.report.link = Link::Idle;
                Some(Command::Disconnect)
            }
            Press::Forget(ssid) => {
                self.clear();
                if let Some(n) = self.report.networks.iter_mut().find(|n| n.ssid == ssid) {
                    (n.saved, n.active) = (false, false);
                }
                Some(Command::Forget(ssid))
            }
        }
    }

    /// Las contraseñas de WPA2 tienen al menos 8 caracteres.
    pub fn can_join(&self) -> bool {
        self.password.len() >= 8
    }

    pub fn receive(&mut self, update: Result<Report, String>) {
        match update {
            Ok(report) => {
                // Contraseña rechazada: se vuelve a pedir en el mismo sitio.
                let rejected = report.failure.as_ref().filter(|f| f.0 == Failure::Password && report.failure != self.report.failure);
                if let Some((_, ssid)) = rejected
                    && self.chosen.is_none()
                    && report.networks.iter().any(|n| n.ssid == *ssid)
                {
                    self.chosen = Some(ssid.clone());
                }
                self.report = report;
                self.known = true;
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn connecting(&self, ssid: &[u8]) -> bool {
        self.report.link == Link::Connecting && self.report.ssid == ssid
    }

    fn rejected(&self, ssid: &[u8]) -> bool {
        self.report.failure.as_ref().is_some_and(|f| f.0 == Failure::Password && f.1 == ssid)
    }

    /// Lo que se dice de una red bajo su nombre y si es un problema.
    pub fn detail(&self, n: &Network) -> (&'static str, bool) {
        let failure = self.report.failure.as_ref().filter(|f| f.1 == n.ssid).map(|f| f.0);
        match failure {
            _ if self.connecting(&n.ssid) => (tr("Conectando…"), false),
            _ if n.active => (tr("Conectada"), false),
            Some(Failure::Password) => (tr("La contraseña no es correcta"), true),
            Some(Failure::Unreachable) => (tr("No respondió; acércate e inténtalo de nuevo"), true),
            None if n.security == Security::Unsupported => (tr("Usa una seguridad que no se admite"), false),
            None if n.saved => (tr("Guardada"), false),
            None if n.security == Security::Open => (tr("Abierta: lo que envíes puede verse"), false),
            None => (tr("Protegida con contraseña"), false),
        }
    }

    /// Estado general, para el interruptor.
    pub fn summary(&self) -> &'static str {
        let r = &self.report;
        match () {
            _ if !self.known => tr("Buscando el adaptador…"),
            _ if !r.adapter => tr("Este equipo no tiene adaptador Wi-Fi."),
            _ if r.blocked => tr("Apagado con la tecla o el interruptor del equipo."),
            _ if !r.enabled => tr("Apagado"),
            _ if r.networks.is_empty() => tr("Buscando redes…"),
            _ => tr("Elige una red para conectarte. Las guardadas se conectan solas."),
        }
    }

    /// Lo que se enseña en el campo de la contraseña.
    pub fn shown_password(&self) -> String {
        if self.reveal { self.password.clone() } else { "•".repeat(self.password.chars().count()) }
    }
}

/// Icono según la señal.
pub fn signal_icon(signal: u8) -> &'static str {
    match signal {
        0..30 => "WifiLow",
        30..60 => "WifiHigh",
        _ => "Wifi",
    }
}

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub use client::Client;

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
mod client {
    use super::*;
    use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
    use std::time::{Duration, Instant};

    pub struct Client {
        pub updates: Receiver<Result<Report, String>>,
        commands: Sender<Command>,
    }

    impl Client {
        pub fn spawn() -> Self {
            let (commands, orders) = channel();
            let (tx, updates) = channel();
            std::thread::spawn(move || work(orders, tx));
            Self { updates, commands }
        }

        pub fn send(&self, command: Command) {
            let _ = self.commands.send(command);
        }
    }

    fn work(orders: Receiver<Command>, updates: Sender<Result<Report, String>>) {
        let (mut watching, mut busy) = (false, false);
        let mut scanned: Option<Instant> = None;
        loop {
            let order = if watching {
                // Mientras se conecta se mira más a menudo.
                match orders.recv_timeout(Duration::from_millis(if busy { 400 } else { 2000 })) {
                    Ok(order) => Some(order),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match orders.recv() {
                    Ok(order) => Some(order),
                    Err(_) => return,
                }
            };
            let result = match &order {
                Some(Command::Watch(on)) => {
                    watching = *on;
                    scanned = None;
                    Ok(())
                }
                Some(Command::Enable(on)) => {
                    scanned = None;
                    cairn_wifi::set_enabled(*on)
                }
                Some(Command::Connect(ssid, password)) => cairn_wifi::connect(ssid, password.as_deref()),
                Some(Command::Disconnect) => cairn_wifi::ask("disconnect").map(drop),
                Some(Command::Forget(ssid)) => cairn_wifi::forget(ssid),
                None => Ok(()),
            };
            if let Err(e) = result
                && updates.send(Err(e)).is_err()
            {
                return;
            }
            let Ok(report) = cairn_wifi::list() else { continue };
            busy = report.link == Link::Connecting || (report.enabled && report.networks.is_empty());
            // Buscar mientras se conecta la retrasaría.
            let due = scanned.is_none_or(|at| at.elapsed() > Duration::from_secs(12));
            if watching && due && report.adapter && report.enabled && report.link != Link::Connecting && cairn_wifi::ask("scan").is_ok() {
                scanned = Some(Instant::now());
            }
            if updates.send(Ok(report)).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn sample() -> Report {
        let network = |name: &str, signal, security, saved, active| Network { ssid: name.into(), signal, security, saved, active };
        Report {
            adapter: true,
            enabled: true,
            link: Link::Connected,
            ssid: "Casa".into(),
            signal: 82,
            networks: vec![
                network("Casa", 82, Security::Password, true, true),
                network("Vecina", 64, Security::Password, false, false),
                network("Cafetería", 41, Security::Open, false, false),
                network("Trabajo", 33, Security::Password, true, false),
                network("eduroam", 20, Security::Unsupported, false, false),
            ],
            ..Report::default()
        }
    }

    fn picker() -> Picker {
        let mut p = Picker::default();
        p.receive(Ok(sample()));
        p
    }

    #[test]
    fn a_new_protected_network_asks_for_its_password_once() {
        let mut p = picker();
        assert_eq!(p.press(Press::Choose("Vecina".into())), None);
        assert_eq!(p.chosen.as_deref(), Some(b"Vecina".as_slice()));
        p.password = "corta".into();
        assert_eq!(p.press(Press::Join), None, "demasiado corta");
        p.password = "clave segura".into();
        assert_eq!(p.press(Press::Join), Some(Command::Connect("Vecina".into(), Some("clave segura".into()))));
        assert!(p.password.is_empty() && p.chosen.is_none(), "la contraseña no se queda en la ventana");
        assert_eq!(p.detail(&p.report.networks[1]).0, "Conectando…");
    }

    #[test]
    fn saved_and_open_networks_connect_at_once() {
        let mut p = picker();
        assert_eq!(p.press(Press::Choose("Trabajo".into())), Some(Command::Connect("Trabajo".into(), None)));
        let mut p = picker();
        assert_eq!(p.press(Press::Choose("Cafetería".into())), Some(Command::Connect("Cafetería".into(), None)));
        let mut p = picker();
        assert_eq!(p.press(Press::Choose("eduroam".into())), None);
        assert_eq!(p.press(Press::Choose("Casa".into())), None);
        assert!(p.chosen.is_none());
    }

    #[test]
    fn a_rejected_password_is_asked_again_even_if_saved() {
        let mut p = picker();
        let mut report = sample();
        report.link = Link::Idle;
        report.failure = Some((Failure::Password, "Trabajo".into()));
        p.receive(Ok(report.clone()));
        assert_eq!(p.chosen.as_deref(), Some(b"Trabajo".as_slice()));
        assert!(p.detail(&p.report.networks[3]).1);
        // Cerrarla no la vuelve a abrir con cada refresco.
        p.press(Press::Choose("Trabajo".into()));
        p.receive(Ok(report));
        assert!(p.chosen.is_none());
        p.press(Press::Choose("Trabajo".into()));
        assert!(p.chosen.is_some());
    }

    #[test]
    fn turning_it_off_empties_the_list() {
        let mut p = picker();
        assert_eq!(p.press(Press::Toggle), Some(Command::Enable(false)));
        assert!(p.report.networks.is_empty());
        assert_eq!(p.summary(), "Apagado");
        assert_eq!(Picker::default().summary(), "Buscando el adaptador…");
    }
}
