//! Bluetooth: lo que comparten Ajustes y el panel rápido.
//!
//! [`Panel`] es el estado (adaptador, equipos cerca y emparejados, lo que se está
//! haciendo) y decide qué pedir; [`Client`] habla con `bluetoothd` por el bus
//! del sistema (`org.bluez`) en otro hilo para que la ventana no espere nunca a
//! la radio. Emparejar no pide códigos: el agente acepta lo que la persona
//! acaba de pedir (auriculares, ratones, teclados y mandos).
use crate::i18n::tr;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Device {
    /// Objeto de BlueZ (`/org/bluez/hci0/dev_AA_BB_…`).
    pub path: String,
    pub address: String,
    pub name: String,
    /// Tipo que anuncia el equipo (`audio-headset`, `input-mouse`…).
    pub kind: String,
    pub paired: bool,
    pub connected: bool,
    /// Intensidad de la señal mientras se busca.
    pub rssi: Option<i16>,
    /// Batería que informa (auriculares, ratones).
    pub battery: Option<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub adapter: bool,
    pub powered: bool,
    /// Apagado con la tecla o el interruptor del equipo (rfkill).
    pub blocked: bool,
    pub discovering: bool,
    pub devices: Vec<Device>,
}

impl Report {
    /// Primer equipo conectado, para el panel rápido.
    pub fn connected(&self) -> Option<&Device> {
        self.devices.iter().find(|d| d.connected)
    }

    /// Emparejados primero; luego los cercanos por señal.
    pub fn sort(&mut self) {
        self.devices.sort_by(|a, b| {
            (b.connected, b.paired, b.rssi.unwrap_or(i16::MIN), &a.name).cmp(&(a.connected, a.paired, a.rssi.unwrap_or(i16::MIN), &b.name))
        });
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// La lista está a la vista (`true`): se busca y se refresca.
    Watch(bool),
    Power(bool),
    /// Empareja, confía y conecta.
    Pair(String),
    Connect(String),
    Disconnect(String),
    Forget(String),
}

/// Pulsaciones en la lista.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Press {
    Toggle,
    /// Emparejar o conectar, según lo que haga falta.
    Choose(String),
    Disconnect(String),
    Forget(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    Pairing,
    Connecting,
    Disconnecting,
}

#[derive(Debug, Default)]
pub struct Panel {
    pub report: Report,
    /// `false` hasta que responde el servicio: no se afirma que falte el adaptador.
    pub known: bool,
    /// Equipo con el que se está haciendo algo.
    pub busy: Option<(String, Busy)>,
    pub error: Option<String>,
}

/// Respuesta del hilo que habla con BlueZ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    Report(Report),
    /// Terminó lo que se pidió para ese equipo (con el error, si lo hubo).
    Done(String, Result<(), String>),
    /// No hay servicio Bluetooth (sin bus del sistema o sin bluetoothd).
    Unavailable,
}

impl Panel {
    pub fn press(&mut self, press: Press) -> Option<Command> {
        self.error = None;
        match press {
            Press::Toggle => {
                if !self.report.adapter || self.report.blocked {
                    return None;
                }
                self.report.powered = !self.report.powered;
                if !self.report.powered {
                    self.report.devices.retain(|d| d.paired);
                    for d in &mut self.report.devices {
                        d.connected = false;
                    }
                }
                Some(Command::Power(self.report.powered))
            }
            Press::Choose(path) => {
                if self.busy.is_some() {
                    return None;
                }
                let device = self.report.devices.iter().find(|d| d.path == path)?;
                let (command, busy) = match (device.paired, device.connected) {
                    (_, true) => return None,
                    (true, false) => (Command::Connect(path.clone()), Busy::Connecting),
                    (false, _) => (Command::Pair(path.clone()), Busy::Pairing),
                };
                self.busy = Some((path, busy));
                Some(command)
            }
            Press::Disconnect(path) => {
                self.busy = Some((path.clone(), Busy::Disconnecting));
                Some(Command::Disconnect(path))
            }
            Press::Forget(path) => {
                self.report.devices.retain(|d| d.path != path);
                if self.busy.as_ref().is_some_and(|b| b.0 == path) {
                    self.busy = None;
                }
                Some(Command::Forget(path))
            }
        }
    }

    pub fn receive(&mut self, update: Update) {
        match update {
            Update::Report(report) => {
                self.report = report;
                self.known = true;
            }
            Update::Done(path, result) => {
                if self.busy.as_ref().is_some_and(|b| b.0 == path) {
                    self.busy = None;
                }
                if let Err(e) = result {
                    self.error = Some(e);
                }
            }
            Update::Unavailable => {
                self.report = Report::default();
                self.known = true;
            }
        }
    }

    /// Lo que se dice de un equipo bajo su nombre.
    pub fn detail(&self, d: &Device) -> String {
        let busy = self.busy.as_ref().filter(|b| b.0 == d.path).map(|b| b.1);
        let state = match busy {
            Some(Busy::Pairing) => tr("Emparejando…"),
            Some(Busy::Connecting) => tr("Conectando…"),
            Some(Busy::Disconnecting) => tr("Desconectando…"),
            None if d.connected => tr("Conectado"),
            None if d.paired => tr("Emparejado"),
            None => tr("Pulsa para emparejar"),
        };
        match d.battery.filter(|_| d.connected && busy.is_none()) {
            Some(b) => crate::i18n::trf("{} · batería {} %", &[&state, &b]),
            None => state.to_string(),
        }
    }

    /// Estado general, para el interruptor.
    pub fn summary(&self) -> &'static str {
        let r = &self.report;
        match () {
            _ if !self.known => tr("Buscando el adaptador…"),
            _ if !r.adapter => tr("Este equipo no tiene Bluetooth."),
            _ if r.blocked => tr("Apagado con la tecla o el interruptor del equipo."),
            _ if !r.powered => tr("Apagado"),
            _ if r.connected().is_some() => tr("Conectado. Los equipos emparejados vuelven a conectarse solos."),
            _ => tr("Pon el otro equipo en modo de emparejamiento y elígelo en la lista."),
        }
    }
}

/// Icono según el tipo de equipo.
pub fn device_icon(kind: &str) -> &'static str {
    match kind {
        k if k.starts_with("audio-headset") || k.starts_with("audio-headphones") => "Headphones",
        k if k.starts_with("audio") => "Speaker",
        "input-keyboard" => "Keyboard",
        "input-gaming" => "Gamepad2",
        k if k.starts_with("phone") => "Smartphone",
        "computer" | "video-display" => "Monitor",
        _ => "Bluetooth",
    }
}

/// Si algún adaptador Bluetooth está bloqueado por rfkill (tecla o interruptor).
pub fn blocked(sys: &std::path::Path) -> bool {
    let Ok(entries) = std::fs::read_dir(sys.join("class/rfkill")) else { return false };
    entries.flatten().any(|e| {
        let read = |f: &str| std::fs::read_to_string(e.path().join(f)).unwrap_or_default();
        read("type").trim() == "bluetooth" && (read("soft").trim() == "1" || read("hard").trim() == "1")
    })
}

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
pub use client::Client;

#[cfg(all(target_os = "linux", feature = "wayland-layer-shell"))]
mod client {
    use super::*;
    use std::collections::HashMap;
    use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
    use std::time::Duration;
    use zbus::{ObjectPath, OwnedObjectPath, OwnedVariant as OwnedValue, Variant as Value};
    use zbus::{Connection, Proxy, interface};

    const AGENT: &str = "/org/cairn/bluetooth/agent";
    type Objects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

    pub struct Client {
        pub updates: Receiver<Update>,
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

    /// Agente sin pantalla ni teclado: lo que se empareja lo pidió la persona
    /// desde la lista, así que se acepta. Los teclados antiguos que piden un PIN
    /// reciben el habitual («0000»).
    struct Agent;

    #[interface(name = "org.bluez.Agent1")]
    impl Agent {
        fn release(&self) {}
        fn request_pin_code(&self, _device: ObjectPath<'_>) -> String {
            "0000".into()
        }
        fn display_pin_code(&self, _device: ObjectPath<'_>, _pin: &str) {}
        fn request_passkey(&self, _device: ObjectPath<'_>) -> u32 {
            0
        }
        fn display_passkey(&self, _device: ObjectPath<'_>, _passkey: u32, _entered: u16) {}
        fn request_confirmation(&self, _device: ObjectPath<'_>, _passkey: u32) {}
        fn request_authorization(&self, _device: ObjectPath<'_>) {}
        fn authorize_service(&self, _device: ObjectPath<'_>, _uuid: &str) {}
        fn cancel(&self) {}
    }

    fn work(orders: Receiver<Command>, updates: Sender<Update>) {
        zbus::block_on(async move {
            let mut watching = false;
            loop {
                // La ruta de siempre del bus del sistema; zbus por omisión mira /var/run.
                let connection = zbus::connection::Builder::address("unix:path=/run/dbus/system_bus_socket")
                    .method_timeout(Duration::from_secs(40))
                    .build()
                    .await;
                let connection = match connection {
                    Ok(connection) => connection,
                    Err(e) => {
                        eprintln!("{{\"shell\":\"bluetooth\",\"bus\":{:?}}}", e.to_string());
                        if updates.send(Update::Unavailable).is_err() {
                            return;
                        }
                        if wait(&orders, &mut watching, Duration::from_secs(5)).is_err() {
                            return;
                        }
                        continue;
                    }
                };
                let _ = connection.object_server().at(AGENT, Agent).await;
                let mut agent = false;
                loop {
                    let objects = match objects(&connection).await {
                        Ok(objects) => objects,
                        Err(e) => {
                            eprintln!("{{\"shell\":\"bluetooth\",\"objects\":{:?}}}", e.to_string());
                            agent = false;
                            if updates.send(Update::Unavailable).is_err() {
                                return;
                            }
                            if wait(&orders, &mut watching, Duration::from_secs(3)).is_err() {
                                return;
                            }
                            // Sin bluetoothd se sigue preguntando; si lo que falta es el
                            // bus (se reinició), hace falta otra conexión.
                            if answers(&connection).await { continue } else { break }
                        }
                    };
                    if !agent {
                        agent = register(&connection).await.is_ok();
                    }
                    let report = report(&objects);
                    let adapter = adapter_path(&objects);
                    if let Some(adapter) = &adapter {
                        if watching && report.powered && !report.discovering {
                            let _ = call(&connection, adapter, "org.bluez.Adapter1", "StartDiscovery", &()).await;
                        } else if !watching && report.discovering {
                            let _ = call(&connection, adapter, "org.bluez.Adapter1", "StopDiscovery", &()).await;
                        }
                    }
                    if updates.send(Update::Report(report)).is_err() {
                        return;
                    }
                    let pace = Duration::from_millis(if watching { 1500 } else { 5000 });
                    let order = match wait(&orders, &mut watching, pace) {
                        Err(()) => return,
                        Ok(order) => order,
                    };
                    let Some(order) = order else { continue };
                    let (path, result) = run(&connection, adapter.as_deref(), order).await;
                    if let Some(path) = path
                        && updates.send(Update::Done(path, result)).is_err()
                    {
                        return;
                    }
                }
            }
        });
    }

    /// Espera una orden; `Watch` se atiende aquí mismo.
    fn wait(orders: &Receiver<Command>, watching: &mut bool, timeout: Duration) -> Result<Option<Command>, ()> {
        match orders.recv_timeout(timeout) {
            Ok(Command::Watch(on)) => {
                *watching = on;
                Ok(None)
            }
            Ok(order) => Ok(Some(order)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(()),
        }
    }

    /// Si el propio bus contesta por esta conexión.
    async fn answers(c: &Connection) -> bool {
        let bus = Proxy::new(c, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus").await;
        match bus {
            Ok(bus) => bus.call::<_, _, String>("GetId", &()).await.is_ok(),
            Err(_) => false,
        }
    }

    async fn objects(c: &Connection) -> zbus::Result<Objects> {
        let proxy = Proxy::new(c, "org.bluez", "/", "org.freedesktop.DBus.ObjectManager").await?;
        proxy.call("GetManagedObjects", &()).await
    }

    async fn register(c: &Connection) -> zbus::Result<()> {
        let path = ObjectPath::try_from(AGENT)?;
        let manager = Proxy::new(c, "org.bluez", "/org/bluez", "org.bluez.AgentManager1").await?;
        manager.call::<_, _, ()>("RegisterAgent", &(&path, "NoInputNoOutput")).await?;
        manager.call::<_, _, ()>("RequestDefaultAgent", &(&path,)).await
    }

    async fn call<B>(c: &Connection, path: &str, interface: &str, method: &str, body: &B) -> zbus::Result<()>
    where
        B: zbus::export::serde::Serialize + zbus::zvariant::DynamicType,
    {
        let proxy = Proxy::new(c, "org.bluez", path, interface).await?;
        proxy.call::<_, _, ()>(method, body).await
    }

    async fn set(c: &Connection, path: &str, interface: &str, name: &str, value: bool) -> zbus::Result<()> {
        call(c, path, "org.freedesktop.DBus.Properties", "Set", &(interface, name, Value::from(value))).await
    }

    /// Mensaje para la persona a partir del error de BlueZ.
    fn explain(e: zbus::Error) -> String {
        let text = e.to_string();
        let message = match () {
            _ if text.contains("AuthenticationFailed") || text.contains("AuthenticationRejected") => tr("El otro equipo rechazó el emparejamiento."),
            _ if text.contains("AuthenticationTimeout") || text.contains("Timeout") || text.contains("timed out") => tr("No respondió a tiempo. Ponlo en modo de emparejamiento y vuelve a intentarlo."),
            _ if text.contains("Blocked") || text.contains("rfkill") => tr("Bluetooth está apagado con la tecla o el interruptor del equipo."),
            _ if text.contains("AlreadyExists") => return String::new(),
            _ if text.contains("ConnectionAttemptFailed") || text.contains("page-timeout") || text.contains("HostDown") => tr("No se pudo conectar: acércalo y comprueba que está encendido."),
            _ => tr("No se pudo completar. Vuelve a intentarlo."),
        };
        eprintln!("{{\"shell\":\"bluetooth\",\"error\":{text:?}}}");
        message.to_string()
    }

    async fn device(c: &Connection, path: &str, order: &Command) -> zbus::Result<()> {
        match order {
            Command::Pair(_) => {
                match call(c, path, "org.bluez.Device1", "Pair", &()).await {
                    Err(e) if !e.to_string().contains("AlreadyExists") => return Err(e),
                    _ => {}
                }
                // Confiar: vuelve a conectarse solo sin preguntar.
                let _ = set(c, path, "org.bluez.Device1", "Trusted", true).await;
                match call(c, path, "org.bluez.Device1", "Connect", &()).await {
                    // Emparejado, pero sin nada que conectar desde aquí (un teléfono, otro equipo).
                    Err(e) if e.to_string().contains("profile-unavailable") || e.to_string().contains("NotAvailable") => Ok(()),
                    other => other,
                }
            }
            Command::Connect(_) => call(c, path, "org.bluez.Device1", "Connect", &()).await,
            Command::Disconnect(_) => call(c, path, "org.bluez.Device1", "Disconnect", &()).await,
            _ => Ok(()),
        }
    }

    async fn run(c: &Connection, adapter: Option<&str>, order: Command) -> (Option<String>, Result<(), String>) {
        match &order {
            Command::Power(on) => {
                let Some(adapter) = adapter else { return (None, Ok(())) };
                (None, set(c, adapter, "org.bluez.Adapter1", "Powered", *on).await.map_err(explain))
            }
            Command::Forget(path) => {
                let Some(adapter) = adapter else { return (None, Ok(())) };
                let Ok(object) = ObjectPath::try_from(path.as_str()) else { return (None, Ok(())) };
                let r = call(c, adapter, "org.bluez.Adapter1", "RemoveDevice", &(object,)).await.map_err(explain);
                (Some(path.clone()), r)
            }
            Command::Pair(path) | Command::Connect(path) | Command::Disconnect(path) => {
                let r = device(c, path, &order).await;
                eprintln!("{{\"shell\":\"bluetooth\",\"order\":{:?},\"ok\":{}}}", format!("{order:?}"), r.is_ok());
                (Some(path.clone()), r.map_err(explain).or_else(|e| if e.is_empty() { Ok(()) } else { Err(e) }))
            }
            Command::Watch(_) => (None, Ok(())),
        }
    }

    fn adapter_path(objects: &Objects) -> Option<String> {
        let mut adapters: Vec<&str> = objects
            .iter()
            .filter(|(_, ifaces)| ifaces.contains_key("org.bluez.Adapter1"))
            .map(|(path, _)| path.as_str())
            .collect();
        adapters.sort();
        adapters.first().map(|s| s.to_string())
    }

    fn prop<'a, T: TryFrom<&'a OwnedValue>>(props: &'a HashMap<String, OwnedValue>, name: &str) -> Option<T> {
        props.get(name).and_then(|v| T::try_from(v).ok())
    }

    fn text(props: &HashMap<String, OwnedValue>, name: &str) -> Option<String> {
        props.get(name).and_then(|v| <&str>::try_from(v).ok()).map(String::from)
    }

    fn report(objects: &Objects) -> Report {
        let Some(adapter) = adapter_path(objects) else {
            return Report { blocked: blocked(std::path::Path::new("/sys")), ..Report::default() };
        };
        let props = &objects[&OwnedObjectPath::try_from(adapter.as_str()).unwrap()]["org.bluez.Adapter1"];
        let mut report = Report {
            adapter: true,
            powered: prop::<bool>(props, "Powered").unwrap_or(false),
            blocked: blocked(std::path::Path::new("/sys")),
            discovering: prop::<bool>(props, "Discovering").unwrap_or(false),
            devices: Vec::new(),
        };
        let prefix = format!("{adapter}/");
        for (path, ifaces) in objects {
            if !path.as_str().starts_with(&prefix) {
                continue;
            }
            let Some(d) = ifaces.get("org.bluez.Device1") else { continue };
            let paired = prop::<bool>(d, "Paired").unwrap_or(false);
            // Sin nombre no se sabe qué es: solo se enseñan los que lo anuncian.
            let Some(name) = text(d, "Name").or_else(|| paired.then(|| text(d, "Alias")).flatten()) else { continue };
            let battery = ifaces.get("org.bluez.Battery1").and_then(|b| prop::<u8>(b, "Percentage"));
            report.devices.push(Device {
                path: path.to_string(),
                address: text(d, "Address").unwrap_or_default(),
                name,
                kind: text(d, "Icon").unwrap_or_default(),
                paired,
                connected: prop::<bool>(d, "Connected").unwrap_or(false),
                rssi: prop::<i16>(d, "RSSI"),
                battery,
            });
        }
        report.sort();
        report
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn sample() -> Report {
        let device = |name: &str, kind: &str, paired, connected, rssi| Device {
            path: format!("/org/bluez/hci0/dev_{name}"),
            address: "AA:BB:CC:DD:EE:FF".into(),
            name: name.into(),
            kind: kind.into(),
            paired,
            connected,
            rssi,
            battery: connected.then_some(80),
        };
        let mut r = Report {
            adapter: true,
            powered: true,
            blocked: false,
            discovering: true,
            devices: vec![
                device("Teclado", "input-keyboard", false, false, Some(-70)),
                device("Auriculares", "audio-headset", true, true, None),
                device("Altavoz", "audio-card", false, false, Some(-40)),
                device("Ratón", "input-mouse", true, false, None),
            ],
        };
        r.sort();
        r
    }

    fn panel() -> Panel {
        let mut p = Panel::default();
        p.receive(Update::Report(sample()));
        p
    }

    #[test]
    fn conectados_y_emparejados_van_primero_y_los_cercanos_por_senal() {
        let names: Vec<_> = sample().devices.into_iter().map(|d| d.name).collect();
        assert_eq!(names, ["Auriculares", "Ratón", "Altavoz", "Teclado"]);
    }

    #[test]
    fn elegir_empareja_o_conecta_segun_haga_falta() {
        let mut p = panel();
        assert_eq!(p.press(Press::Choose("/org/bluez/hci0/dev_Altavoz".into())), Some(Command::Pair("/org/bluez/hci0/dev_Altavoz".into())));
        assert_eq!(p.detail(&p.report.devices[2].clone()), "Emparejando…");
        // Mientras empareja no se pide otra cosa.
        assert_eq!(p.press(Press::Choose("/org/bluez/hci0/dev_Ratón".into())), None);
        p.receive(Update::Done("/org/bluez/hci0/dev_Altavoz".into(), Ok(())));
        assert_eq!(p.press(Press::Choose("/org/bluez/hci0/dev_Ratón".into())), Some(Command::Connect("/org/bluez/hci0/dev_Ratón".into())));
        p.receive(Update::Done("/org/bluez/hci0/dev_Ratón".into(), Err("No respondió".into())));
        assert_eq!(p.error.as_deref(), Some("No respondió"));
        assert!(p.busy.is_none());
        assert_eq!(p.press(Press::Choose("/org/bluez/hci0/dev_Auriculares".into())), None, "ya conectado");
        assert_eq!(p.detail(&p.report.devices[0].clone()), "Conectado · batería 80 %");
    }

    #[test]
    fn apagar_deja_solo_los_emparejados_y_olvidar_los_quita() {
        let mut p = panel();
        assert_eq!(p.press(Press::Toggle), Some(Command::Power(false)));
        assert_eq!(p.report.devices.len(), 2);
        assert!(p.report.connected().is_none());
        assert_eq!(p.summary(), "Apagado");
        assert_eq!(p.press(Press::Forget("/org/bluez/hci0/dev_Ratón".into())), Some(Command::Forget("/org/bluez/hci0/dev_Ratón".into())));
        assert_eq!(p.report.devices.len(), 1);
        p.report.blocked = true;
        assert_eq!(p.press(Press::Toggle), None);
        assert_eq!(Panel::default().summary(), "Buscando el adaptador…");
        let mut none = Panel::default();
        none.receive(Update::Unavailable);
        assert_eq!(none.summary(), "Este equipo no tiene Bluetooth.");
    }

    #[test]
    fn iconos_por_tipo() {
        assert_eq!(device_icon("audio-headset"), "Headphones");
        assert_eq!(device_icon("audio-card"), "Speaker");
        assert_eq!(device_icon("input-keyboard"), "Keyboard");
        assert_eq!(device_icon("input-mouse"), "Bluetooth");
    }

    #[test]
    fn rfkill_bloquea_solo_si_es_bluetooth() {
        let root = std::env::temp_dir().join(format!("cairn-rfkill-{}", std::process::id()));
        for (n, kind, soft) in [("rfkill0", "wlan", "1"), ("rfkill1", "bluetooth", "0")] {
            let d = root.join("class/rfkill").join(n);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("type"), kind).unwrap();
            std::fs::write(d.join("soft"), soft).unwrap();
            std::fs::write(d.join("hard"), "0").unwrap();
        }
        assert!(!blocked(&root));
        std::fs::write(root.join("class/rfkill/rfkill1/soft"), "1").unwrap();
        assert!(blocked(&root));
        std::fs::remove_dir_all(root).unwrap();
    }
}
