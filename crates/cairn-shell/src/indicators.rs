//! Indicadores del bus de sesión. Ninguna llamada D-Bus bloquea el dibujo.
use crate::paint::{Canvas, Color, Rect};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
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
struct Refresh(mpsc::Sender<Option<(Address, i32, i32, bool)>>);
#[zbus::interface(name = "org.cairnos.Indicators")]
impl Refresh {
    fn refresh(&self) {
        let _ = self.0.send(None);
    }
}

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
    pub(crate) details: serde_json::Value,
    progress: Option<i32>,
    attention: bool,
    is_menu: bool,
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
    let (_, _, mut title, description) = p
        .get_property::<(String, Vec<Pixmap>, String, String)>("ToolTip")
        .await
        .unwrap_or_default();
    if title.is_empty() {
        title = p.get_property::<String>("Title").await.unwrap_or_default();
    }
    Some(Item {
        app_id: p.get_property::<String>("Id").await.unwrap_or_default(),
        address: a.clone(),
        name,
        pixels,
        details: serde_json::json!({"title":crate::notify_server::plain(&title),"description":crate::notify_server::plain(&description)}),
        progress: None,
        attention: status == "NeedsAttention",
        is_menu: p.get_property::<bool>("ItemIsMenu").await.unwrap_or(false),
    })
}

async fn collect(
    c: &Connection,
    registry: &Registry,
    cached: Option<&[Item]>,
) -> zbus::Result<Vec<Item>> {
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
            details: store
                .call::<_, _, String>("Snapshot", &())
                .await
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default(),
            progress: Some(value),
            attention: false,
            is_menu: false,
        });
    }
    if let Some(previous) = cached {
        items.extend(previous.iter().filter(|v| v.progress.is_none()).cloned());
        return Ok(items);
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
    click: mpsc::Sender<Option<(Address, i32, i32, bool)>>,
    pub wake: Option<UnixStream>,
    pub preview: Preview,
}
impl Monitor {
    pub fn spawn() -> Self {
        let (tx, updates) = mpsc::channel();
        let (click, rx) = mpsc::channel::<Option<(Address, i32, i32, bool)>>();
        let refresh = Refresh(click.clone());
        let (wake, mut notify) = UnixStream::pair()
            .ok()
            .and_then(|(r, w)| {
                r.set_nonblocking(true).ok()?;
                w.set_nonblocking(true).ok()?;
                Some((Some(r), Some(w)))
            })
            .unwrap_or_default();
        std::thread::spawn(move || {
            let registry = Registry::default();
            let builder =
                zbus::connection::Builder::session().method_timeout(Duration::from_millis(650));
            let Ok(c) = zbus::block_on(
                builder
                    .serve_at("/StatusNotifierWatcher", Watcher(registry.clone()))
                    .serve_at("/org/cairnos/Indicators", refresh)
                    .build(),
            ) else {
                return;
            };
            let _ = zbus::block_on(c.request_name(WATCHER));
            let _ = zbus::block_on(c.request_name("org.cairnos.Indicators"));
            let mut prev = Vec::new();
            let mut last_scan = None::<std::time::Instant>;
            loop {
                let cache = if last_scan.is_some_and(|t| t.elapsed() < Duration::from_millis(850)) {
                    Some(prev.as_slice())
                } else {
                    last_scan = Some(std::time::Instant::now());
                    None
                };
                if let Ok(items) = zbus::block_on(collect(&c, &registry, cache))
                    && items != prev
                {
                    if tx.send(items.clone()).is_err() {
                        break;
                    }
                    if let Some(w) = &mut notify {
                        let _ = w.write(&[1]);
                    }
                    prev = items;
                }
                match rx.recv_timeout(Duration::from_millis(900)) {
                    Ok(None) => continue,
                    Ok(Some((a, x, y, context))) => zbus::block_on(async {
                        let store = a.bus == STORE;
                        if let Ok(p) = Proxy::new(
                            &c,
                            a.bus.as_str(),
                            if a.path.starts_with("control/"){STORE_PATH}else{a.path.as_str()},
                            if store { STORE } else { ITEM },
                        )
                        .await
                        {
                            if store && a.path.starts_with("control/") {
                                let parts:Vec<_>=a.path.split('/').collect();
                                if parts.len()==3 && let Ok(pid)=parts[1].parse::<u32>() {
                                    let _=p.call::<_,_,()>("Control",&(pid,parts[2])).await;
                                }
                            } else if store {
                                let _ = p.call::<_, _, ()>("Activate", &()).await;
                            } else if context {
                                let _ = p.call::<_, _, ()>("ContextMenu", &(x, y)).await;
                            } else if p.call::<_, _, ()>("Activate", &(x, y)).await.is_err() {
                                let _ = p.call::<_, _, ()>("ContextMenu", &(x, y)).await;
                            }
                        }
                    }),
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    _ => {}
                }
            }
        });
        Self {
            items: vec![],
            updates,
            click,
            wake,
            preview: Preview::new(),
        }
    }
    pub fn poll(&mut self) -> bool {
        if let Some(r) = &mut self.wake {
            let _ = r.read(&mut [0; 128]);
        }
        if let Some(items) = self.updates.try_iter().last() {
            self.items = items;
            true
        } else {
            false
        }
    }
    pub fn control_at(&self,x:f32,y:f32)->bool {
        if let Some((_,pid,command))=self.preview.buttons.iter().find(|(r,_,_)|x>=r.x&&x<r.x+r.w&&y>=r.y&&y<r.y+r.h){
            let a=Address{bus:STORE.into(),path:format!("control/{pid}/{command}")};
            let _=self.click.send(Some((a,0,0,false)));
            return true
        }
        self.preview.contains(x,y)
    }
    pub fn application(&self, i: usize, catalog: &[crate::apps::AppEntry]) -> Option<String> {
        let item = self.items.get(i)?;
        if item.progress.is_some() || item.is_menu { return None; }
        crate::apps::notification_app(catalog, &item.app_id, &item.app_id)
            .or_else(|| crate::apps::notification_app(catalog, &item.name, item.name.split(['_', '-']).next().unwrap_or_default()))
    }
    pub fn context_menu(&self, i: usize, x: f32, y: f32) {
        if let Some(item) = self.items.get(i) {
            let _ = self.click.send(Some((item.address.clone(), x as i32, y as i32, true)));
        }
    }
    pub fn activate(&self, i: usize, x: f32, y: f32) {
        if let Some(item) = self.items.get(i) {
            let _ = self
                .click
                .send(Some((item.address.clone(), x as i32, y as i32, item.is_menu)));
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
    struct Demo(mpsc::Sender<(String, i32, i32)>);
    #[zbus::interface(name = "org.kde.StatusNotifierItem")]
    impl Demo {
        #[zbus(property)]
        fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
            ("".into(), vec![], "Demo".into(), "<b>42%</b>".into())
        }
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
            self.0.send(("activate".into(), x, y)).unwrap();
        }
        fn context_menu(&self, x: i32, y: i32) {
            self.0.send(("menu".into(), x, y)).unwrap();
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
        assert_eq!(monitor.items[0].details["description"], "42%");
        assert!(monitor.items[0].pixels.is_some());
        monitor.activate(0, 10., 20.);
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), ("activate".into(), 10, 20));
        monitor.context_menu(0, 30., 40.);
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), ("menu".into(), 30, 40));
        // Los indicadores ItemIsMenu usan ContextMenu también en el clic primario.
        monitor.items[0].is_menu = true;
        monitor.activate(0, 50., 60.);
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), ("menu".into(), 50, 60));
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

use cairn_theme::motion::{MotionSpec, SpringIntegrator};
pub struct Preview {
    at: Option<usize>,
    reveal: SpringIntegrator,
    percent: SpringIntegrator,
    time: f32,
    spin: bool,
    pub region:Option<Rect>,
    buttons:Vec<(Rect,u32,String)>,
}
impl Preview {
    fn new() -> Self {
        Self {
            at: None,
            reveal: SpringIntegrator::new(0., MotionSpec::DESKTOP_PANEL),
            percent: SpringIntegrator::new(0., MotionSpec::TOGGLE),
            time: 0.,
            spin: false,region:None,buttons:vec![],
        }
    }
    pub fn hover(&mut self, index: Option<usize>, reduced: bool) {
        if index.is_some() {
            self.at = index
        }
        self.reveal
            .set_target(if index.is_some() { 1. } else { 0. }, reduced);
    }
    pub fn contains(&self,x:f32,y:f32)->bool {
        self.region.is_some_and(|r|x>=r.x&&x<r.x+r.w&&y>=r.y&&y<r.y+r.h)
    }
    pub fn tick(&mut self, dt: f32, reduced: bool) -> bool {
        let old = self.reveal.value;
        let moving = self.reveal.step(dt, reduced) | self.percent.step(dt, reduced);
        if self.spin && !reduced {
            self.time += dt;
        }
        moving || old != self.reveal.value || (self.spin && !reduced && self.reveal.value > 0.01)
    }
}

impl Monitor {
    pub fn preview(
        &mut self,
        canvas: &mut Canvas,
        slots: &[Rect],
        text: &mut dyn crate::desktop_render::TextPainter,
        theme: &cairn_theme::colors::ThemeTokens,
        reduced: bool,
    ) {
        use crate::i18n::tr;
        use crate::settings::{Kit, P, ellipsis};
        let anim = &mut self.preview;
        anim.region=None;anim.buttons.clear();
        anim.spin = false;
        let Some(i) = anim.at else { return };
        let Some((item, slot)) = self.items.get(i).zip(slots.get(i)) else {
            return;
        };
        let open = anim.reveal.value.clamp(0., 1.);
        if open < 0.01 {
            return;
        }
        let data = &item.details;
        let download = item.progress.is_some();
        let title = data["title"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(if download {
                tr("Descargas")
            } else if !item.app_id.is_empty() {
                &item.app_id
            } else {
                &item.name
            });
        let step = data["step"].as_str().unwrap_or(tr("Descargas"));
        let pct = data["percent"]
            .as_u64()
            .or_else(|| item.progress.and_then(|v| u64::try_from(v).ok()));
        let queue = data["queue"].as_u64().unwrap_or_default();
        let bytes = data["bytes"].as_str().unwrap_or("");
        let extra = if queue > 0 {
            format!(
                "{} ({queue})  ·  {}",
                tr("En cola"),
                data["next"].as_str().unwrap_or("")
            )
        } else {
            String::new()
        };
        let description = data["description"].as_str().unwrap_or("").trim();
        let w = if download {
            320.
        } else if description.is_empty() {
            226.
        } else {
            290.
        };
        let h = if !download {
            if description.is_empty() { 52. } else { 76. }
        } else if queue > 0 {
            128.
        } else {
            92.
        };
        let controls=download && data["controllable"]==true;
        let h=h+if controls{42.}else{0.};
        let mut local_buttons=Vec::new();
        let mut layer = Canvas::new(w as usize + 40, h as usize + 40);
        let area = Rect::new(20., 12., w, h);
        layer.fill_rounded(area, 20., Color::hex(0x10112a).with_alpha(0.84));
        crate::topbar::glass_capsule(&mut layer, area, 20., 1., 0.04);
        let mut k = Kit::new(theme);
        k.accent = Color::hex(0xb6baff);
        let mut p = P {
            c: &mut layer,
            t: text,
            k: &k,
        };
        let white = Color::hex(0xf6f6ff);
        let muted = Color::hex(0xbfc2de);
        if download {
            let title = ellipsis(p.t, title, w - 110., 16., 700.);
            p.text(106., 45., &title, 16., 700., white);
            let status = ellipsis(p.t, step, w - 110., 13., 500.);
            p.text(106., 66., &status, 13., 500., k.accent);
            let summary = ellipsis(
                p.t,
                if bytes.is_empty() {
                    tr("Tienda")
                } else {
                    bytes
                },
                w - 110.,
                12.,
                500.,
            );
            p.text(106., 85., &summary, 12., 500., muted);
            anim.spin = pct.is_none() && item.progress != Some(-2);
            let target = pct.unwrap_or_default().min(100) as f32 / 100.;
            anim.percent
                .set_target(target, reduced || target < anim.percent.value);
            p.ring(
                63.,
                58.,
                28.,
                pct.map(|_| anim.percent.value.clamp(0., 1.)),
                anim.time,
            );
            if item.progress == Some(-2) || pct.is_none() {
                crate::icon::draw(
                    p.c,
                    if item.progress == Some(-2) {
                        "Pause"
                    } else {
                        "Download"
                    },
                    Rect::new(53., 48., 20., 20.),
                    2.,
                    white,
                );
            } else if let Some(v) = pct {
                p.text_c(63., 63., &format!("{v}%"), 13., 700., white);
            }
            if queue > 0 {
                p.c.fill_rect(Rect::new(38., 103., w - 36., 1.), k.line_strong);
                crate::icon::draw(p.c, "Layers", Rect::new(39., 114., 15., 15.), 1.7, muted);
                let label = ellipsis(p.t, &extra, w - 66., 12., 500.);
                p.text(64., 126., &label, 12., 500., muted);
            }
        } else {
            let label = ellipsis(p.t, title, w - 32., 14., 600.);
            if description.is_empty() {
                p.text_c(20. + w / 2., 43., &label, 14., 600., white);
            } else {
                p.text(36., 42., &label, 14., 600., white);
                let detail = ellipsis(p.t, description, w - 32., 12., 500.);
                p.text(36., 65., &detail, 12., 500., muted);
            }
        }
        if controls && let Some(pid)=data["pid"].as_u64().and_then(|v|u32::try_from(v).ok()){
            let paused=data["paused"]==true;
            for (i,label,command) in [(0,if paused{tr("Reanudar")}else{tr("Pausar")},if paused{"resume"}else{"pause"}),(1,tr("Cancelar"),"cancel")]{
                let r=Rect::new(36.+i as f32*144.,h-26.,136.,30.);
                p.c.fill_rounded(r,9.,k.accent_soft);
                p.text_c(r.x+r.w/2.,r.y+20.,label,12.,600.,white);
                local_buttons.push((r,pid,command.to_owned()));
            }
        }
        let scale = 0.91 + 0.09 * anim.reveal.value.min(1.06);
        let anchor = slot.x + slot.w / 2.;
        let x = (anchor - w / 2.)
            .min(canvas.width as f32 - w - 12.)
            .max(12.);
        let dest = Rect::new(
            anchor + (x - anchor - 20.) * scale,
            36. - 8. * (1. - open),
            (w + 40.) * scale,
            (h + 40.) * scale,
        );
        canvas.draw_canvas_scaled(&layer, dest, open);
        anim.region=Some(Rect::new(dest.x+20.*scale,30.,w*scale,(h+18.)*scale));
        if open>0.9 {
            anim.buttons=local_buttons.into_iter().map(|(r,pid,cmd)|(Rect::new(dest.x+r.x*scale,dest.y+r.y*scale,r.w*scale,r.h*scale),pid,cmd)).collect();
        }
    }
}
