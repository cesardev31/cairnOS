//! Ajustes › Idioma y región: mapa con la hora real del mundo, idioma del
//! escritorio, formatos de la región y teclados. Cada elección se aplica al
//! momento; las listas largas comparten un selector con buscador.
use super::*;
use crate::formats;
use crate::i18n::{self, LANGUAGES, tr, trf};
use crate::keyboards::{self, Keyboard};
use crate::timezones::{self, Zone};

/// Lo que se elige en el selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Zone,
    Language,
    Region,
    Keyboard,
}

/// Una fila del selector.
#[derive(Debug, Clone, Default)]
struct Item {
    id: String,
    title: String,
    sub: String,
    right: String,
    right_sub: String,
    /// Desfase de una zona: la hora de la derecha se calcula al dibujar.
    offset: Option<i32>,
    /// Texto ya normalizado en el que se busca.
    search: String,
}

#[derive(Debug, Clone)]
pub struct Picker {
    pub kind: Pick,
    pub query: String,
    scroll: f32,
    items: Vec<Item>,
}

/// Datos que dependen del idioma, leídos una vez.
#[derive(Debug, Default)]
pub struct Region {
    language: Option<usize>,
    zones: Vec<Zone>,
    keyboards: Vec<Keyboard>,
    pub picker: Option<Picker>,
    anchor: Option<Rect>,
    /// Zona bajo el puntero en el mapa.
    hover: Option<usize>,
    /// Texto del campo para probar el teclado.
    typed: String,
    map: Option<(MapKey, Canvas)>,
}

#[derive(Debug, Clone, PartialEq)]
struct MapKey {
    size: (usize, usize),
    colors: ([f32; 4], [f32; 4]),
    zone: String,
    /// La luz del Sol avanza un cuarto de grado por minuto: basta con cada 5.
    minutes: i64,
}

impl std::fmt::Debug for Canvas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Canvas({}×{})", self.width, self.height)
    }
}

const ROW: f32 = 44.;
/// Franja del mundo que se dibuja: sin la Antártida ni el polo norte.
const NORTH: f32 = 80.;
const SOUTH: f32 = -56.;
/// Tierra firme en celdas de 2° (Natural Earth, `scripts/update_places.py`).
const LAND: &[u8] = include_bytes!("../../data/land.bin");

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn capital(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or(String::new(), |c| c.to_uppercase().collect::<String>() + chars.as_str())
}

/// Hora local de una zona a partir de su desfase.
fn time_in(offset: i32, h24: bool) -> String {
    let minutes = (now() + offset as i64).rem_euclid(86_400) / 60;
    let t = crate::clock::LocalTime { hour: (minutes / 60) as u32, minute: (minutes % 60) as u32, ..Default::default() };
    crate::clock::time(t, h24)
}

/// Posición en el mapa de una latitud y longitud.
fn project(map: Rect, (lat, lon): (f32, f32)) -> (f32, f32) {
    (map.x + (lon + 180.) / 360. * map.w, map.y + (NORTH - lat) / (NORTH - SOUTH) * map.h)
}

/// La zona cuya ciudad de referencia está más cerca.
fn nearest(zones: &[Zone], (lat, lon): (f32, f32)) -> Option<usize> {
    let narrow = lat.to_radians().cos();
    zones
        .iter()
        .enumerate()
        .filter_map(|(i, z)| {
            let (zlat, zlon) = z.at?;
            let dx = ((lon - zlon + 540.).rem_euclid(360.) - 180.) * narrow;
            Some((i, dx * dx + (lat - zlat) * (lat - zlat)))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

impl Settings {
    /// Lee zonas y teclados con los nombres del idioma actual.
    fn region_data(&mut self) {
        if self.region.language == Some(i18n::current()) {
            return;
        }
        self.region.language = Some(i18n::current());
        self.region.zones = timezones::load(&self.zoneinfo, now());
        self.region.keyboards = keyboards::load(&self.xkb_rules, &self.locales, i18n::language().id);
        self.region.map = None;
        self.region.hover = None;
    }

    fn keyboard_name(&self, id: &str) -> String {
        self.region.keyboards.iter().find(|k| k.id == id).map_or_else(|| id.to_string(), |k| k.name.clone())
    }

    /// Nombres de los teclados elegidos, para «Acerca de».
    pub(super) fn keyboard_names(&mut self) -> String {
        self.region_data();
        self.prefs.keyboard.split(',').map(|id| self.keyboard_name(id)).collect::<Vec<_>>().join(", ")
    }

    pub fn open_picker(&mut self, kind: Pick) {
        self.region_data();
        let mut items: Vec<Item> = match kind {
            Pick::Zone => self
                .region
                .zones
                .iter()
                .map(|z| Item {
                    id: z.id.clone(),
                    title: z.city.clone(),
                    sub: z.country.clone(),
                    right_sub: timezones::offset_label(z.offset),
                    offset: Some(z.offset),
                    ..Item::default()
                })
                .collect(),
            Pick::Language => LANGUAGES
                .iter()
                .map(|l| Item { id: l.id.into(), title: l.name.into(), ..Item::default() })
                .collect(),
            Pick::Region => {
                let t = crate::clock::local_time();
                let mut items: Vec<Item> = formats::REGIONS
                    .iter()
                    .map(|r| {
                        let sample = formats::sample(r, (t.year, t.month, t.day));
                        let (right, right_sub) = sample.map_or_else(Default::default, |s| (s.date, s.money));
                        let name = formats::name(r);
                        let (title, sub) = name.split_once(" · ").unwrap_or((&name, ""));
                        Item { id: (*r).into(), title: title.into(), sub: sub.into(), right, right_sub, ..Item::default() }
                    })
                    .collect();
                // Solo lo que el sistema sabe aplicar, salvo que falten todos los locales.
                if items.iter().any(|i| !i.right.is_empty()) {
                    items.retain(|i| !i.right.is_empty());
                }
                items.sort_by_cached_key(|i| (timezones::sort_key(&i.title), i.id.clone()));
                items
            }
            Pick::Keyboard => {
                let used: Vec<&str> = self.prefs.keyboard.split(',').collect();
                self.region
                    .keyboards
                    .iter()
                    .filter(|k| !used.contains(&k.id.as_str()))
                    .map(|k| Item { id: k.id.clone(), title: k.name.clone(), ..Item::default() })
                    .collect()
            }
        };
        for item in &mut items {
            item.search = timezones::sort_key(&format!("{} {} {} {}", item.title, item.sub, item.id, item.right_sub));
        }
        let current = self.picked(kind);
        let at = items.iter().position(|i| i.id == current).unwrap_or(0);
        let picker = Picker { kind, query: String::new(), scroll: (at as f32 - 1.).max(0.) * ROW, items };
        self.region.picker = Some(picker);
        self.focus = Some(Field::Picker);
    }

    /// Identificador elegido ahora mismo.
    fn picked(&self, kind: Pick) -> &str {
        match kind {
            Pick::Zone => &self.sys.timezone,
            Pick::Language => &self.prefs.language,
            Pick::Region => &self.prefs.region,
            Pick::Keyboard => "",
        }
    }

    /// Primera coincidencia de la búsqueda, para Intro.
    pub(super) fn first_match(&self) -> Option<(Pick, String)> {
        let picker = self.region.picker.as_ref()?;
        if picker.query.trim().is_empty() {
            return None;
        }
        Some((picker.kind, picker.found().first()?.id.clone()))
    }

    pub(super) fn pick(&mut self, kind: Pick, id: String) -> Effect {
        self.close_menus();
        match kind {
            Pick::Zone => {
                self.message = match (self.set_zone)(&id) {
                    Ok(()) => {
                        eprintln!("{{\"settings\":\"timezone\",\"zone\":{id:?}}}");
                        self.sys.timezone = id;
                        None
                    }
                    Err(e) => Some(trf("No se pudo cambiar la zona horaria: {}.", &[&tr(&e)])),
                };
                Effect::None
            }
            Pick::Language => {
                i18n::set(&id);
                self.prefs.language = id;
                self.message = None;
                Effect::Save
            }
            Pick::Region => {
                self.prefs.region = id;
                Effect::Save
            }
            Pick::Keyboard => {
                self.edit_keyboards(|list| {
                    if list.len() < keyboards::MAX && !list.contains(&id) {
                        list.push(id);
                    }
                })
            }
        }
    }

    pub(super) fn edit_keyboards(&mut self, edit: impl FnOnce(&mut Vec<String>)) -> Effect {
        let mut list: Vec<String> = self.prefs.keyboard.split(',').map(String::from).collect();
        edit(&mut list);
        let joined = list.join(",");
        if !keyboards::valid(&joined) || joined == self.prefs.keyboard {
            return Effect::None;
        }
        self.prefs.keyboard = joined;
        Effect::Save
    }

    /// Rueda sobre el selector. El límite lo pone el dibujo, que sabe cuántas filas caben.
    pub(super) fn scroll_picker(&mut self, dy: f32) -> bool {
        match &mut self.region.picker {
            Some(p) => {
                p.scroll = (p.scroll + dy).max(0.);
                true
            }
            None => false,
        }
    }

    pub(super) fn typed(&mut self) -> &mut String {
        &mut self.region.typed
    }

    /// Mueve el puntero. `true` si hay que redibujar.
    pub fn point(&mut self, x: f64, y: f64) -> bool {
        let hover = self.hit(x, y);
        let map = hover.and_then(|i| match self.widgets[i].1 {
            Action::Map(map) => self.zone_at(map, (x as f32, y as f32)),
            _ => None,
        });
        let changed = hover != self.hover || map != self.region.hover;
        self.hover = hover;
        self.region.hover = map;
        changed
    }

    fn zone_at(&self, map: Rect, (x, y): (f32, f32)) -> Option<usize> {
        let lon = (x - map.x) / map.w * 360. - 180.;
        let lat = NORTH - (y - map.y) / map.h * (NORTH - SOUTH);
        nearest(&self.region.zones, (lat, lon))
    }

    pub(super) fn pick_on_map(&mut self, map: Rect, at: (f32, f32)) -> Effect {
        match self.zone_at(map, at) {
            Some(i) => self.pick(Pick::Zone, self.region.zones[i].id.clone()),
            None => Effect::None,
        }
    }

    pub(super) fn paint_language(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        self.region_data();
        self.region.anchor = None;
        let y = self.paint_world(p, x0, y0, cw) + 26.;
        let y = self.paint_formats(p, x0, y, cw) + 26.;
        let y = self.paint_keyboards(p, x0, y, cw) + 18.;
        let k = p.k;
        let note = tr("Todo cambia al momento. Las aplicaciones abiertas toman el idioma y los formatos al volver a abrirlas.");
        p.wrap(x0, y, cw, note, 12., k.muted, 16.)
    }

    // ── Hora ─────────────────────────────────────────────────────────────────

    fn paint_world(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        let map = Rect::new(x0, y0 + 10., cw, (cw * (NORTH - SOUTH) / 360.).round());
        let card = Rect::new(x0, y0, cw, map.h + 10. + 66.);
        p.c.fill_rounded(card, 16., k.card);
        self.world_map(k, map.w as usize, map.h as usize);
        if let Some((_, canvas)) = &self.region.map {
            p.c.draw_canvas(canvas, map.x as i32, map.y as i32);
        }
        self.widgets.push((map, Action::Map(map)));

        let zone = self.region.zones.iter().find(|z| z.id == self.sys.timezone).cloned();
        if let Some(at) = zone.as_ref().and_then(|z| z.at) {
            let (x, y) = project(map, at);
            p.c.fill_circle(x, y, 11., k.accent.with_alpha(0.28));
            p.c.fill_circle(x, y, 6., Color::hex(0xffffff));
            p.c.fill_circle(x, y, 4., k.accent);
        }

        // Hora y fecha sobre el Pacífico sur, la parte vacía del mapa.
        let t = crate::clock::local_time();
        let (hour, minute, suffix) = crate::clock::time_parts(t, self.prefs.clock_24h);
        let size = (cw * 0.066).clamp(30., 42.);
        let base = map.y + map.h - 32.;
        let end = p.text(x0 + 20., base, &format!("{hour}:{minute}"), size, 700., k.fg);
        p.text(end + 6., base, suffix, size * 0.36, 600., k.muted);
        p.text(x0 + 21., base + 20., &capital(&crate::clock::short_date(t)), 13., 500., k.muted);

        // Ciudad elegida.
        let foot = map.y + map.h;
        p.c.fill_rect(Rect::new(x0 + 16., foot, cw - 32., 1.), k.line);
        let label = tr("Cambiar ciudad");
        let bw = p.t.measure(label, style(13.5, 600., k.fg)) + 32.;
        let b = Rect::new(x0 + cw - bw - 14., foot + 15., bw, 36.);
        button(p, b, label, true);
        self.widgets.push((b, Action::Open(Pick::Zone)));
        self.anchor(Pick::Zone, b);
        crate::icon::draw(p.c, "MapPin", Rect::new(x0 + 20., foot + 23., 20., 20.), 2., k.accent_text);
        let room = cw - bw - 80.;
        let city = zone.as_ref().map_or_else(|| timezones::city(&self.sys.timezone), |z| z.city.clone());
        let city = ellipsis(p.t, &city, room, 15., 600.);
        p.text(x0 + 52., foot + 30., &city, 15., 600., k.fg);
        let (sub, color) = match (&self.message, zone) {
            (Some(error), _) => (error.clone(), Color::hex(0xe5565f)),
            (None, Some(z)) => (format!("{} · {}", z.country, timezones::offset_label(z.offset)), k.muted),
            (None, None) => (self.sys.timezone.clone(), k.muted),
        };
        let sub = ellipsis(p.t, &sub, room, 12.5, 400.);
        p.text(x0 + 52., foot + 49., &sub, 12.5, 400., color);

        // Ciudad que se elegiría con un clic.
        if let Some(zone) = self.region.hover.and_then(|i| self.region.zones.get(i))
            && self.region.picker.is_none()
            && let Some(at) = zone.at
        {
            let (x, y) = project(map, at);
            p.c.stroke_rounded(Rect::new(x - 6., y - 6., 12., 12.), 6., 2., k.fg);
            let text = format!("{} · {}", zone.city, time_in(zone.offset, self.prefs.clock_24h));
            let w = p.t.measure(&text, style(12.5, 600., k.fg)) + 24.;
            let tx = (x - w / 2.).clamp(x0 + 6., (x0 + cw - w - 6.).max(x0 + 6.));
            let ty = if y - 42. < map.y { y + 14. } else { y - 42. };
            let tip = Rect::new(tx, ty, w, 28.);
            p.c.fill_rounded(tip, 9., k.menu);
            p.c.stroke_rounded(tip, 9., 1., k.line_strong);
            p.text_c(tip.x + w / 2., tip.y + 18.5, &text, 12.5, 600., k.fg);
        }
        card.y + card.h
    }

    /// Mapa de puntos: brilla donde ahora es de día y lleva el color de
    /// acento donde rige la misma hora que la elegida.
    fn world_map(&mut self, k: &Kit, width: usize, height: usize) {
        let minutes = now() / 300;
        let key = MapKey {
            size: (width, height),
            colors: ([k.fg.r, k.fg.g, k.fg.b, k.fg.a], [k.accent_text.r, k.accent_text.g, k.accent_text.b, k.accent_text.a]),
            zone: self.sys.timezone.clone(),
            minutes,
        };
        if self.region.map.as_ref().is_some_and(|(old, _)| *old == key) {
            return;
        }
        let zones = &self.region.zones;
        let offset = zones.iter().find(|z| z.id == self.sys.timezone && z.at.is_some()).map(|z| z.offset);
        let sun = timezones::subsolar(minutes * 300);
        let mut c = Canvas::new(width, height);
        let map = Rect::new(0., 0., width as f32, height as f32);
        let radius = map.w / 180. * 0.36;
        for (row, line) in LAND.chunks(23).enumerate() {
            let lat = 89. - row as f32 * 2.;
            if !(SOUTH..NORTH).contains(&lat) {
                continue;
            }
            for col in (0..180).filter(|c| line[c / 8] & (0x80 >> (c % 8)) != 0) {
                let at = (lat, col as f32 * 2. - 179.);
                // El crepúsculo ocupa unos 12° alrededor del horizonte.
                let light = ((timezones::sun_height(at, sun) + 0.1) / 0.2).clamp(0., 1.);
                let same = offset.is_some() && nearest(zones, at).map(|i| zones[i].offset) == offset;
                let color = if same {
                    k.accent_text.with_alpha(0.6 + 0.4 * light)
                } else {
                    k.fg.with_alpha(0.16 + 0.42 * light)
                };
                let (x, y) = project(map, at);
                c.fill_circle(x, y, radius, color);
            }
        }
        // El Sol, donde está en el cenit.
        let (x, y) = project(map, sun);
        let warm = Color::hex(0xffb43a);
        c.radial_glow(x, y, map.w * 0.05, warm, &[(0., 0.5), (1., 0.)]);
        c.fill_circle(x, y, 5., warm);
        self.region.map = Some((key, c));
    }

    // ── Idioma y formatos ────────────────────────────────────────────────────

    fn paint_formats(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        p.text(x0, y0 + 10., tr("Idioma y formatos"), 13., 600., k.fg);
        let y = y0 + 24.;
        let card = Rect::new(x0, y, cw, 64. * 3. + 58.);
        p.c.fill_rounded(card, 16., k.card);
        let language = LANGUAGES[i18n::index(&self.prefs.language).unwrap_or(0)].name;
        self.choice(p, Rect::new(x0, y, cw, 64.), "Languages", ["Idioma", "Cairn y tus aplicaciones"], language, Pick::Language);
        p.c.fill_rect(Rect::new(x0 + 16., y + 64., cw - 32., 1.), k.line);
        let region = formats::name(&self.prefs.region);
        self.choice(p, Rect::new(x0, y + 64., cw, 64.), "Globe", ["Región", "Fechas, números y moneda"], &region, Pick::Region);

        // Cómo se ve la región, con los datos que reciben las aplicaciones.
        let strip = Rect::new(x0 + 16., y + 128., cw - 32., 50.);
        p.c.fill_rounded(strip, 12., k.track);
        let t = crate::clock::local_time();
        let sample = formats::sample(&self.prefs.region, (t.year, t.month, t.day));
        let cells = sample.map_or_else(Vec::new, |s| {
            vec![
                ("Fecha", s.date),
                ("Número", s.number),
                ("Moneda", s.money),
                ("La semana empieza", capital(crate::clock::weekday(s.week_start))),
            ]
        });
        if cells.is_empty() {
            p.text(strip.x + 14., strip.y + 30., &self.prefs.region, 13.5, 600., k.muted);
        }
        let each = strip.w / 4.;
        for (i, (label, value)) in cells.iter().enumerate() {
            let x = strip.x + 14. + i as f32 * each;
            let label = ellipsis(p.t, tr(label), each - 18., 11.5, 400.);
            p.text(x, strip.y + 20., &label, 11.5, 400., k.muted);
            let value = ellipsis(p.t, value, each - 18., 13.5, 600.);
            p.text(x, strip.y + 38., &value, 13.5, 600., k.fg);
        }

        let ry = y + 186.;
        tile(p, x0 + 16., ry + 12., "Clock");
        let half = (cw * 0.42).min(230.);
        let title = ellipsis(p.t, tr("Formato de hora"), cw - half - 100., 14., 600.);
        p.text(x0 + 70., ry + 37., &title, 14., 600., k.fg);
        let opts = [
            (Action::Clock(true), tr("24 horas"), None, self.prefs.clock_24h),
            (Action::Clock(false), tr("12 horas"), None, !self.prefs.clock_24h),
        ];
        self.segmented(p, x0 + cw - half - 14., ry + 10., half, &opts);
        card.y + card.h
    }

    /// Fila con lo elegido a la derecha, que abre el selector.
    fn choice(&mut self, p: &mut P, r: Rect, icon: &str, [title, desc]: [&str; 2], value: &str, kind: Pick) {
        let k = p.k;
        tile(p, r.x + 16., r.y + 12., icon);
        let most = r.w * 0.44;
        let value = ellipsis(p.t, value, most - 46., 13.5, 600.);
        let w = p.t.measure(&value, style(13.5, 600., k.fg)) + 46.;
        let pill = Rect::new(r.x + r.w - w - 14., r.y + 14., w, 36.);
        let open = self.region.picker.as_ref().is_some_and(|p| p.kind == kind);
        p.c.fill_rounded(pill, 11., k.track);
        if open {
            p.c.stroke_rounded(pill, 11., 2., k.accent);
        }
        p.text(pill.x + 14., pill.y + 23., &value, 13.5, 600., k.fg);
        crate::icon::draw(p.c, "ChevronDown", Rect::new(pill.x + w - 26., pill.y + 11., 14., 14.), 2.2, k.muted);
        let room = r.w - w - 96.;
        let title = ellipsis(p.t, tr(title), room, 14., 600.);
        p.text(r.x + 70., r.y + 29., &title, 14., 600., k.fg);
        let desc = ellipsis(p.t, tr(desc), room, 12.5, 400.);
        p.text(r.x + 70., r.y + 47., &desc, 12.5, 400., k.muted);
        self.widgets.push((r, Action::Open(kind)));
        self.anchor(kind, pill);
    }

    fn anchor(&mut self, kind: Pick, r: Rect) {
        if self.region.picker.as_ref().is_some_and(|p| p.kind == kind) {
            self.region.anchor = Some(r);
        }
    }

    // ── Teclado ──────────────────────────────────────────────────────────────

    fn paint_keyboards(&mut self, p: &mut P, x0: f32, y0: f32, cw: f32) -> f32 {
        let k = p.k;
        p.text(x0, y0 + 10., tr("Teclado"), 13., 600., k.fg);
        let y = y0 + 24.;
        let ids: Vec<String> = self.prefs.keyboard.split(',').map(String::from).collect();
        let many = ids.len() > 1;
        let more = ids.len() < keyboards::MAX;
        let rows = ids.len() as f32 * 52. + if more { 52. } else { 0. };
        let card = Rect::new(x0, y, cw, rows + 62. + if many { 22. } else { 0. });
        p.c.fill_rounded(card, 16., k.card);
        for (i, id) in ids.iter().enumerate() {
            let ry = y + i as f32 * 52.;
            if i > 0 {
                p.c.fill_rect(Rect::new(x0 + 16., ry, cw - 32., 1.), k.line);
            }
            crate::icon::draw(p.c, "Keyboard", Rect::new(x0 + 26., ry + 16., 20., 20.), 2., if i == 0 { k.accent_text } else { k.muted });
            let mut right = x0 + cw - 14.;
            if many {
                let x = Rect::new(right - 32., ry + 10., 32., 32.);
                crate::icon::draw(p.c, "X", Rect::new(x.x + 8., x.y + 8., 16., 16.), 2.2, k.muted);
                self.widgets.push((x, Action::RemoveKeyboard(i)));
                right = x.x - 6.;
                let label = tr(if i == 0 { "Principal" } else { "Usar primero" });
                let w = p.t.measure(label, style(12., 600., k.fg)) + 22.;
                let pill = Rect::new(right - w, ry + 13., w, 26.);
                if i == 0 {
                    p.c.fill_rounded(pill, 13., k.accent_soft);
                } else {
                    p.c.stroke_rounded(pill, 13., 1., k.line_strong);
                    self.widgets.push((pill, Action::FirstKeyboard(i)));
                }
                p.text_c(pill.x + w / 2., pill.y + 17.5, label, 12., 600., if i == 0 { k.accent_text } else { k.fg });
                right = pill.x;
            }
            let name = ellipsis(p.t, &self.keyboard_name(id), right - x0 - 82., 14., 600.);
            p.text(x0 + 70., ry + 31., &name, 14., 600., k.fg);
        }
        let mut ry = y + ids.len() as f32 * 52.;
        if more {
            p.c.fill_rect(Rect::new(x0 + 16., ry, cw - 32., 1.), k.line);
            crate::icon::draw(p.c, "Plus", Rect::new(x0 + 26., ry + 16., 20., 20.), 2.2, k.accent_text);
            let end = p.text(x0 + 70., ry + 31., tr("Añadir teclado"), 14., 600., k.accent_text);
            let r = Rect::new(x0, ry, cw, 52.);
            self.widgets.push((r, Action::Open(Pick::Keyboard)));
            self.anchor(Pick::Keyboard, Rect::new(x0 + 16., ry + 8., (end - x0 - 16.).max(360.).min(cw - 32.), 36.));
            ry += 52.;
        }
        let test = Rect::new(x0 + 14., ry + 4., cw - 28., 44.);
        field(p, test, "Languages", &self.region.typed, tr("Escribe aquí para probarlo"), self.focus == Some(Field::Try));
        self.widgets.push((test, Action::Focus(Field::Try)));
        if many {
            p.text(x0 + 18., ry + 68., tr("Super + Espacio cambia de un teclado a otro."), 12., 400., k.muted);
        }
        card.y + card.h
    }

    // ── Selector ─────────────────────────────────────────────────────────────

    /// Lista con buscador, junto al control que la abrió: debajo o, si no cabe, encima.
    pub(super) fn paint_picker(&mut self, p: &mut P, w: f32, h: f32) {
        let k = p.k;
        let (Some(anchor), Some(mut picker)) = (self.region.anchor, self.region.picker.take()) else { return };
        let found: Vec<Item> = picker.found().into_iter().cloned().collect();
        let width = anchor.w.max(360.).min(w - 24.);
        let x = (anchor.x + anchor.w - width).max(12.);
        // Las listas cortas no llevan buscador.
        let head = if picker.items.len() > 8 { 54. } else { 6. };
        let wanted = picker.items.len().clamp(1, 7);
        let fits = |room: f32| ((room - head - 6.) / ROW).floor().max(1.) as usize;
        let (below, above) = (h - 14. - (anchor.y + anchor.h + 6.), anchor.y - 6. - 14.);
        let up = fits(below) < wanted && above > below;
        let rows = wanted.min(fits(if up { above } else { below }));
        let height = head + rows as f32 * ROW + 6.;
        let top = if up { anchor.y - 6. - height } else { anchor.y + anchor.h + 6. }.min(h - 14. - height).max(14.);
        let r = Rect::new(x, top, width, height);
        p.c.drop_shadow(r, 14., crate::paint::Shadow { offset_x: 0., offset_y: 18., blur: 36., spread: -12., color: Color::hex(0x000000).with_alpha(0.45) });
        p.c.fill_rounded(r, 14., k.menu);
        p.c.stroke_rounded(r, 14., 1., k.line_strong);
        // Todo el menú recibe el clic: nada pasa a los controles de debajo.
        self.widgets.push((r, Action::Focus(Field::Picker)));
        if head > 10. {
            let hint = match picker.kind {
                Pick::Zone => tr("Buscar ciudad o país"),
                Pick::Language => tr("Buscar idioma"),
                Pick::Region => tr("Buscar país"),
                Pick::Keyboard => tr("Buscar teclado"),
            };
            field(p, Rect::new(r.x + 8., r.y + 8., r.w - 16., 38.), "Search", &picker.query, hint, true);
        }
        let max = found.len().saturating_sub(rows);
        picker.scroll = picker.scroll.min(max as f32 * ROW);
        let first = (picker.scroll / ROW).round() as usize;
        if found.is_empty() {
            p.text_c(r.x + r.w / 2., r.y + head + 27., tr("No hay nada con ese nombre."), 13., 500., k.muted);
        }
        for (i, item) in found.iter().skip(first).take(rows).enumerate() {
            let it = Rect::new(r.x + 6., r.y + head + i as f32 * ROW, r.w - 18., ROW - 2.);
            let action = Action::Pick(picker.kind, item.id.clone());
            let on = item.id == self.picked(picker.kind);
            if on {
                p.c.fill_rounded(it, 9., k.accent_soft);
            } else if self.hover.and_then(|h| self.widgets.get(h)).is_some_and(|(_, a)| *a == action) {
                p.c.fill_rounded(it, 9., k.card_hover);
            }
            let right = item.offset.map_or_else(|| item.right.clone(), |o| time_in(o, self.prefs.clock_24h));
            let edge = it.x + it.w - 12.;
            let mut side = p.t.measure(&right, style(13.5, 600., k.fg)).max(p.t.measure(&item.right_sub, style(11.5, 400., k.muted)));
            if right.is_empty() && on {
                crate::icon::draw(p.c, "Check", Rect::new(edge - 16., it.y + 13., 16., 16.), 2.6, k.accent_text);
                side = 16.;
            }
            let two = |y1: f32, y2: f32, alone: bool| if alone { (it.y + 26., 0.) } else { (it.y + y1, it.y + y2) };
            let (ry, rsub) = two(18., 34., item.right_sub.is_empty());
            p.text_r(edge, ry, &right, 13.5, 600., k.fg);
            p.text_r(edge, rsub, &item.right_sub, 11.5, 400., k.muted);
            let room = it.w - side - 40.;
            let (ty, tsub) = two(18., 34., item.sub.is_empty());
            let title = ellipsis(p.t, &item.title, room, 13.5, 600.);
            p.text(it.x + 12., ty, &title, 13.5, 600., if on { k.accent_text } else { k.fg });
            let sub = ellipsis(p.t, &item.sub, room, 11.5, 400.);
            p.text(it.x + 12., tsub, &sub, 11.5, 400., k.muted);
            self.widgets.push((it, action));
        }
        if max > 0 {
            let track = rows as f32 * ROW - 4.;
            let bar = (track * rows as f32 / found.len() as f32).max(28.);
            let y = r.y + head + (track - bar) * first as f32 / max as f32;
            p.c.fill_rounded(Rect::new(r.x + r.w - 9., y, 4., bar), 2., k.line_strong);
        }
        self.region.picker = Some(picker);
    }
}

impl Picker {
    /// Cada palabra buscada aparece en el título, el detalle, el código o el
    /// desfase; primero lo que empieza así («tok» es Tokio, no Vostok).
    fn found(&self) -> Vec<&Item> {
        let query = timezones::sort_key(&self.query);
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut found: Vec<&Item> = self
            .items
            .iter()
            .filter(|i| words.iter().all(|w| i.search.contains(w) || i.search.contains(&w.replace('-', "−"))))
            .collect();
        if let Some(first) = words.first() {
            found.sort_by_key(|i| match i.search.split([' ', '(']).position(|w| w.starts_with(first)) {
                Some(0) => 0,
                Some(_) => 1,
                None => 2,
            });
        }
        found
    }

    pub(super) fn edit(&mut self, edit: impl FnOnce(&mut String)) {
        edit(&mut self.query);
        self.scroll = 0.;
    }
}

fn tile(p: &mut P, x: f32, y: f32, icon: &str) {
    let k = p.k;
    p.c.fill_rounded(Rect::new(x, y, 40., 40.), 12., k.accent_soft);
    crate::icon::draw(p.c, icon, Rect::new(x + 10.5, y + 10.5, 19., 19.), 2., k.accent_text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_render::NoText;

    /// Ajustes con 40 ciudades y tres teclados de prueba.
    fn ui(name: &str) -> (Settings, PathBuf) {
        let base = std::env::temp_dir().join(format!("cairn-region-{name}-{}", std::process::id()));
        let mut zone = b"TZif2".to_vec();
        zone.extend([0; 15]);
        for n in [0u32, 0, 0, 0, 1, 1] {
            zone.extend(n.to_be_bytes());
        }
        let block = [zone, vec![0; 7]].concat();
        let file = [block.clone(), block].concat();
        std::fs::create_dir_all(base.join("America")).unwrap();
        let mut table = String::new();
        for i in 0..40 {
            table += &format!("CO\t+{i:02}00-07400\tAmerica/Ciudad_{i:02}\n");
            std::fs::write(base.join(format!("America/Ciudad_{i:02}")), &file).unwrap();
        }
        std::fs::write(base.join("zone.tab"), table).unwrap();
        std::fs::write(base.join("evdev.lst"), "! layout\n  latam Spanish (Latin American)\n  fr French\n! variant\n  intl us: English (intl.)\n").unwrap();
        let mut s = Settings::new(Desktop::default(), System::default(), base.clone());
        s.zoneinfo = base.clone();
        s.xkb_rules = base.join("evdev.lst");
        s.locales = base.clone();
        s.set_zone = |_| Ok(());
        s.section = Section::Language;
        (s, base)
    }

    fn click(s: &mut Settings, a: &Action) -> Effect {
        s.paint(980, 1400, &mut NoText);
        let r = s.widgets.iter().find(|(_, b)| b == a).expect("control").0;
        let at = (r.x + r.w / 2., r.y + r.h / 2.);
        let i = s.hit(at.0 as f64, at.1 as f64).unwrap();
        let action = s.widgets[i].1.clone();
        s.activate(action, at)
    }

    fn shown(s: &Settings) -> Vec<String> {
        s.widgets.iter().filter_map(|(_, a)| if let Action::Pick(_, id) = a { Some(id.clone()) } else { None }).collect()
    }

    #[test]
    fn zona_con_buscador_y_errores() {
        let _guard = i18n::test_lock();
        let (mut s, base) = ui("zona");
        s.paint(980, 660, &mut NoText);
        s.open_picker(Pick::Zone);
        s.paint(980, 660, &mut NoText);
        assert_eq!(shown(&s)[0], "America/Ciudad_00");
        // La rueda mueve la lista, no la página, y se para al final.
        s.scroll_by(100_000.);
        s.paint(980, 660, &mut NoText);
        assert_eq!(shown(&s).last().unwrap(), "America/Ciudad_39");
        assert_eq!(s.scroll, 0.);
        // Buscar y elegir con el ratón; luego con Intro.
        s.input("ciudad 07");
        assert_eq!(click(&mut s, &Action::Pick(Pick::Zone, "America/Ciudad_07".into())), Effect::None);
        assert_eq!(s.sys.timezone, "America/Ciudad_07");
        assert!(s.region.picker.is_none() && s.focus.is_none());
        s.open_picker(Pick::Zone);
        s.input("12");
        s.set_zone = |_| Err("sin permiso".into());
        s.enter();
        assert_eq!(s.sys.timezone, "America/Ciudad_07");
        assert!(s.message.as_ref().unwrap().contains("sin permiso"));
        // Esc cierra el selector antes que la ventana.
        s.open_picker(Pick::Zone);
        assert!(!s.escape() && s.region.picker.is_none());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn el_mapa_elige_la_ciudad_mas_cercana() {
        let _guard = i18n::test_lock();
        let (mut s, base) = ui("mapa");
        s.paint(980, 660, &mut NoText);
        let map = s.widgets.iter().find_map(|(_, a)| if let Action::Map(m) = a { Some(*m) } else { None }).unwrap();
        let (x, y) = project(map, (21.2, -80.));
        assert!(s.point(x as f64, y as f64));
        assert!(!s.point(x as f64, y as f64 + 0.1));
        assert_eq!(s.activate(Action::Map(map), (x, y)), Effect::None);
        assert_eq!(s.sys.timezone, "America/Ciudad_21");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn idioma_region_y_teclados_se_guardan() {
        let _guard = i18n::test_lock();
        let (mut s, base) = ui("idioma");
        click(&mut s, &Action::Open(Pick::Language));
        assert_eq!(click(&mut s, &Action::Pick(Pick::Language, "fr".into())), Effect::Save);
        assert_eq!((s.prefs.language.as_str(), tr("Ajustes")), ("fr", "Réglages"));
        i18n::set("es");
        s.open_picker(Pick::Region);
        s.input("mexico");
        assert_eq!(s.enter(), Effect::Save);
        assert_eq!(s.prefs.region, "es_MX");

        // Añadir, poner primero y quitar; nunca se queda sin teclado.
        click(&mut s, &Action::Open(Pick::Keyboard));
        s.input("intl");
        assert_eq!(s.enter(), Effect::Save);
        assert_eq!(s.prefs.keyboard, "latam,us-intl");
        assert_eq!(click(&mut s, &Action::FirstKeyboard(1)), Effect::Save);
        assert_eq!(s.prefs.keyboard, "us-intl,latam");
        assert_eq!(click(&mut s, &Action::RemoveKeyboard(0)), Effect::Save);
        assert_eq!(s.prefs.keyboard, "latam");
        assert_eq!(s.activate(Action::RemoveKeyboard(0), (0., 0.)), Effect::None);
        click(&mut s, &Action::Focus(Field::Try));
        assert_eq!(s.input("ñandú"), Effect::None);
        assert_eq!(s.region.typed, "ñandú");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn el_selector_cabe_en_la_ventana() {
        let _guard = i18n::test_lock();
        let (mut s, base) = ui("cabe");
        for kind in [Pick::Zone, Pick::Language, Pick::Region, Pick::Keyboard] {
            for (w, h) in [(980, 660), (720, 480), (1600, 1000)] {
                s.scroll = 0.;
                s.paint(w, h, &mut NoText);
                s.scroll_by(if kind == Pick::Zone { 0. } else { 10_000. });
                s.open_picker(kind);
                s.paint(w, h, &mut NoText);
                let from = s.widgets.iter().position(|(_, a)| *a == Action::Focus(Field::Picker)).expect("selector");
                for (r, a) in &s.widgets[from..] {
                    assert!(r.y >= 0. && r.y + r.h <= h as f32 && r.x >= 0. && r.x + r.w <= w as f32, "{kind:?} {w}×{h} {a:?} {r:?}");
                }
                s.close_menus();
            }
        }
        std::fs::remove_dir_all(&base).unwrap();
    }
}
