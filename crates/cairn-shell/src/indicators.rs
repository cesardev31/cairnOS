//! Indicadores del bus de sesión. Ninguna llamada D-Bus bloquea el dibujo.
use crate::paint::{Canvas, Color, Rect};
use std::{
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
use zbus::{Connection, Proxy, message::Header};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const STORE: &str = "org.cairnos.Downloads";
const STORE_PATH: &str = "/org/cairnos/Downloads";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Address {
    bus: String,
    path: String,
}
type Registry = Arc<Mutex<Vec<Address>>>;
struct Watcher(Registry);

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(&self, service: &str, #[zbus(header)] header: Header<'_>) {
        let Some(sender) = header.sender() else {
            return;
        };
        let address = if service.starts_with('/') {
            Address {
                bus: sender.to_string(),
                path: service.into(),
            }
        } else {
            if !service.starts_with("org.kde.StatusNotifierItem-") && service != sender.as_str() {
                return;
            }
            Address {
                bus: service.into(),
                path: "/StatusNotifierItem".into(),
            }
        };
        let mut list = self.0.lock().unwrap();
        if list.len() < 32 && !list.contains(&address) {
            list.push(address)
        }
    }
    fn register_status_notifier_host(&self, _service: &str) {}
    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .map(|a| format!("{}{}", a.bus, a.path))
            .collect()
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }
}

type Pixmap = (i32, i32, Vec<u8>);
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    address: Address,
    name: String,
    app_id: String,
    pixels: Option<Pixmap>,
    progress: Option<i32>,
    attention: bool,
}

fn select(images: Vec<Pixmap>) -> Option<Pixmap> {
    images
        .into_iter()
        .filter(|(w, h, b)| {
            (1..=256).contains(w) && (1..=256).contains(h) && b.len() == (*w * *h * 4) as usize
        })
        .min_by_key(|(w, _, _)| (*w - 24).abs())
}

async fn read(c: &Connection, a: &Address) -> Option<Item> {
    let p = Proxy::new(c, a.bus.as_str(), a.path.as_str(), ITEM)
        .await
        .ok()?;
    let status = p.get_property::<String>("Status").await.ok()?;
    if status == "Passive" {
        return None;
    }
    let name = p
        .get_property::<String>("IconName")
        .await
        .unwrap_or_default();
    let pixels = select(
        p.get_property::<Vec<Pixmap>>("IconPixmap")
            .await
            .unwrap_or_default(),
    );
    Some(Item {
        app_id: p.get_property::<String>("Id").await.unwrap_or_default(),
        address: a.clone(),
        name,
        pixels,
        progress: None,
        attention: status == "NeedsAttention",
    })
}

async fn collect(c: &Connection, registry: &Registry) -> zbus::Result<Vec<Item>> {
    let dbus = Proxy::new(
        c,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .await?;
    let names = dbus.call::<_, _, Vec<String>>("ListNames", &()).await?;
    let mut items = Vec::new();
    if names.iter().any(|n| n == STORE)
        && let Ok(store) = Proxy::new(c, STORE, STORE_PATH, STORE).await
        && let Ok(value @ -2..=100) = store.get_property::<i32>("Progress").await
    {
        items.push(Item {
            address: Address {
                bus: STORE.into(),
                path: STORE_PATH.into(),
            },
            app_id: String::new(),
            name: String::new(),
            pixels: None,
            progress: Some(value),
            attention: false,
        });
    }
    let addresses = {
        let mut list = registry.lock().unwrap();
        list.retain(|a| names.contains(&a.bus));
        list.clone()
    };
    for a in addresses {
        if let Some(item) = read(c, &a).await {
            items.push(item)
        }
    }
    Ok(items)
}

pub struct Monitor {
    pub items: Vec<Item>,
    updates: mpsc::Receiver<Vec<Item>>,
    click: mpsc::Sender<(Address, i32, i32)>,
}
impl Monitor {
    pub fn spawn() -> Self {
        let (tx, updates) = mpsc::channel();
        let (click, rx) = mpsc::channel::<(Address, i32, i32)>();
        std::thread::spawn(move || {
            zbus::block_on(async move {
                let registry = Registry::default();
                let builder =
                    zbus::connection::Builder::session().method_timeout(Duration::from_millis(650));
                let Ok(c) = builder
                    .serve_at("/StatusNotifierWatcher", Watcher(registry.clone()))
                    .build()
                    .await
                else {
                    return;
                };
                let _ = c.request_name(WATCHER).await;
                let mut prev = Vec::new();
                loop {
                    if let Ok(items) = collect(&c, &registry).await
                        && items != prev
                    {
                        if tx.send(items.clone()).is_err() {
                            break;
                        }
                        prev = items;
                    }
                    match rx.recv_timeout(Duration::from_millis(900)) {
                        Ok((a, x, y)) => {
                            let store = a.bus == STORE;
                            if let Ok(p) = Proxy::new(
                                &c,
                                a.bus.as_str(),
                                a.path.as_str(),
                                if store { STORE } else { ITEM },
                            )
                            .await
                            {
                                if store {
                                    let _ = p.call::<_, _, ()>("Activate", &()).await;
                                } else if p.call::<_, _, ()>("Activate", &(x, y)).await.is_err() {
                                    let _ = p.call::<_, _, ()>("ContextMenu", &(x, y)).await;
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        _ => {}
                    }
                }
            })
        });
        Self {
            items: vec![],
            updates,
            click,
        }
    }
    pub fn poll(&mut self) -> bool {
        if let Some(items) = self.updates.try_iter().last() {
            self.items = items;
            true
        } else {
            false
        }
    }
    pub fn activate(&self, i: usize, x: f32, y: f32) {
        if let Some(item) = self.items.get(i) {
            let _ = self.click.send((item.address.clone(), x as i32, y as i32));
        }
    }
}

impl Item {
    pub fn draw(&self, c: &mut Canvas, r: Rect, catalog: &[crate::apps::AppEntry]) {
        let (x, y) = (r.x + r.w / 2., r.y + r.h / 2.);
        let rect = Rect::new(x - 9., y - 9., 18., 18.);
        if let Some(value) = self.progress {
            let ink = Color::hex(0xbcc5ff);
            crate::icon::draw(
                c,
                if value == -2 { "Pause" } else { "Download" },
                Rect::new(x - 7., y - 7., 14., 14.),
                2.,
                ink,
            );
            c.stroke_rounded(
                Rect::new(x - 11., y - 11., 22., 22.),
                11.,
                1.5,
                ink.with_alpha(0.26),
            );
            if value > 0 {
                for i in 0..=value {
                    let t = i as f32 * std::f32::consts::TAU / 100.;
                    c.fill_circle(x + 10.25 * t.sin(), y - 10.25 * t.cos(), 1., ink);
                }
            }
        } else if let Some((w, h, bytes)) = &self.pixels {
            let mut icon = Canvas::new(*w as usize, *h as usize);
            for (p, b) in icon.data.iter_mut().zip(bytes.chunks_exact(4)) {
                let a = b[0] as f32 / 255.;
                let f = a / 255.;
                *p = [b[3] as f32 * f, b[2] as f32 * f, b[1] as f32 * f, a];
            }
            c.draw_canvas_scaled(&icon, rect, 1.);
        } else {
            let id = format!("tray:{}", self.name);
            if !self.name.contains('/') {
                crate::app_icons::register(&id, &self.name);
            }
            let fallback = || {
                let key = self.name.split(['_', '-']).next().unwrap_or_default();
                let app = crate::apps::notification_app(catalog, &self.app_id, &self.app_id)
                    .or_else(|| crate::apps::notification_app(catalog, &self.name, key))?;
                crate::app_icons::image(&app, 18)
            };
            if let Some(image) = crate::app_icons::image(&id, 18).or_else(fallback) {
                c.draw_canvas(&image, rect.x as i32, rect.y as i32);
            } else {
                crate::icon::draw(c, "Box", rect, 1.8, Color::WHITE);
            }
        }
        if self.attention {
            c.fill_circle(x + 8., y - 8., 3., Color::hex(0xff966b))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Demo(mpsc::Sender<(i32, i32)>);
    #[zbus::interface(name = "org.kde.StatusNotifierItem")]
    impl Demo {
        #[zbus(property)]
        fn status(&self) -> &str {
            "Active"
        }
        #[zbus(property)]
        fn icon_name(&self) -> &str {
            "demo"
        }
        #[zbus(property)]
        fn icon_pixmap(&self) -> Vec<Pixmap> {
            vec![(1, 1, vec![255, 255, 0, 0])]
        }
        fn activate(&self, x: i32, y: i32) {
            self.0.send((x, y)).unwrap();
        }
    }
    #[test]
    #[ignore = "requiere dbus-run-session"]
    fn indicator_lifecycle() {
        let mut monitor = Monitor::spawn();
        let (tx, rx) = mpsc::channel();
        let c = zbus::block_on(
            zbus::connection::Builder::session()
                .serve_at("/Demo", Demo(tx))
                .build(),
        )
        .unwrap();
        let registered = zbus::block_on(async {
            let p = Proxy::new(&c, WATCHER, "/StatusNotifierWatcher", WATCHER)
                .await
                .unwrap();
            for _ in 0..30 {
                if p.call::<_, _, ()>("RegisterStatusNotifierItem", &("/Demo",))
                    .await
                    .is_ok()
                {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            false
        });
        assert!(registered);
        monitor.items = monitor
            .updates
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert_eq!(monitor.items[0].name, "demo");
        assert!(monitor.items[0].pixels.is_some());
        monitor.activate(0, 10., 20.);
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), (10, 20));
        drop(c);
        assert!(
            monitor
                .updates
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .is_empty()
        );
    }
}
