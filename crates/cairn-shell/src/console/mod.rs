//! Modo consola: los juegos a pantalla completa, para usarlos desde el sofá con el mando.
//!
//! Lo abre el botón central del mando (o Super + G). Sin un juego delante sale la portada:
//! lo último jugado, la biblioteca y el equipo. La portada no es una ventana más: el
//! compositor le da una pantalla y pone encima los juegos y lo que se abra, así que se sale
//! de un juego y ya está ahí. Con uno delante, el botón saca un panel a un lado, sin salir
//! del juego: volumen, brillo, medidor, otros juegos abiertos y cerrarlo. Mantenerlo enseña
//! todo lo que hay abierto.
//!
//! Aquí está lo que se puede hacer y qué pasa al hacerlo; [`draw`] lo pinta y [`surface`]
//! lo enseña, lee el mando y cumple los [`Act`].

mod draw;
mod surface;

pub use surface::run;

use std::time::{Duration, Instant};

use crate::controls::{Power, Profile, Status};
use crate::gamepad::Button;
use crate::games::Game;
use crate::i18n::{tr, trf};
use crate::preferences::GAME_METERS;

/// Los de la portada: los demás están en la biblioteca.
const RECENT: usize = 9;
/// Tiempo para pulsar otra vez lo que cierra algo.
const CONFIRM: Duration = Duration::from_secs(4);
/// Un juego que en este tiempo no ha dado señales no va a abrirse.
const OPENING: Duration = Duration::from_secs(90);
/// Cuándo se ofrece dejar de esperar: detrás puede haber un aviso del lanzador.
const PATIENCE: Duration = Duration::from_secs(6);
/// Lo que tarda en ofrecerse el cierre forzado, y hasta cuándo.
const DEAF: Duration = Duration::from_secs(5);
const FORCE: Duration = Duration::from_secs(60);
const TOAST: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// A pantalla completa.
    Home,
    /// A un lado, con el juego detrás.
    Panel,
    /// Todo lo abierto, en fila.
    Switch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Now,
    Library,
    System,
}

impl Tab {
    pub const ALL: [Self; 3] = [Self::Now, Self::Library, Self::System];
    fn label(self) -> &'static str {
        match self {
            Self::Now => tr("Portada"),
            Self::Library => tr("Biblioteca"),
            Self::System => tr("Sistema"),
        }
    }
}

/// Una ventana abierta.
#[derive(Debug, Clone, PartialEq)]
pub struct Open {
    /// Número de su ventana.
    pub window: u32,
    /// Id en la biblioteca, si está.
    pub game: Option<String>,
    pub title: String,
    /// Otra app: su id, para el icono, y su nombre. Vacío si es un juego.
    pub app: Option<(String, String)>,
}

/// Una casilla de la portada.
#[derive(Debug, Clone, PartialEq)]
enum Tile {
    Game(usize),
    /// Un juego abierto que la biblioteca no conoce.
    Window(usize),
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Resume,
    Volume,
    Brightness,
    Meter,
    Profile,
    /// Otro juego abierto.
    Switch(u32),
    /// En qué pantalla está la consola y qué hace la otra.
    Screen,
    Others,
    Home,
    CloseGame,
    Power(Power),
    Desktop,
}

/// Lo que se ve a la derecha de una fila.
#[derive(Debug, Clone, PartialEq)]
enum Value {
    None,
    /// Nivel y si está silenciado.
    Level(u8, bool),
    Choice(String),
}

/// Una pantalla conectada.
#[derive(Debug, Clone, PartialEq)]
pub struct Display {
    /// Su conector.
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Launch(String),
    /// Poner delante esa ventana y quitarse.
    Activate(u32),
    Close(u32),
    /// No hizo caso: se corta.
    Force(u32),
    /// Quitarse: el juego de detrás sigue.
    Hide,
    /// A la portada; el juego se queda esperando.
    Home,
    /// Enseñar lo que se abrió mientras se esperaba al juego, o dejar de esperar.
    Peek,
    /// La consola pasa a esa pantalla.
    Screen(String),
    /// Las demás pantallas, en negro.
    Dark(bool),
    /// Salir del modo consola.
    Leave,
    Volume(u8),
    Mute,
    Brightness(u8),
    Meter(&'static str),
    Profile(Profile),
    Power(Power),
}

/// Con qué se maneja: cambia los dibujos de las ayudas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    Pad,
    Keys,
}

/// Algo que se puede pulsar con el puntero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hit {
    Tab(Tab),
    Tile(usize),
    Cell(usize),
    Row(usize),
    Card(usize),
    Play,
    /// Fuera del panel.
    Out,
}

pub struct Console {
    games: Vec<Game>,
    /// Los juegos abiertos y las demás ventanas, lo último usado primero.
    open: Vec<Open>,
    apps: Vec<Open>,
    /// La que se ve en la pantalla de la consola.
    front: Option<u32>,
    /// Lo que se enseña al mantener el botón y cuál está elegida.
    cards: Vec<Open>,
    card: usize,
    displays: Vec<Display>,
    /// Pantalla de la consola.
    screen: String,
    dark: bool,
    /// Mientras se espera al juego se abrió otra ventana.
    behind: bool,
    /// Y ya se esperó bastante: se puede ver.
    peek: bool,
    view: View,
    tab: Tab,
    tile: usize,
    cell: usize,
    columns: usize,
    row: usize,
    status: Status,
    meter: String,
    by: By,
    /// Falta pulsar otra vez para hacerlo.
    confirm: Option<(Row, Instant)>,
    opening: Option<(String, Instant)>,
    /// La ventana a la que se pidió cerrarse y que se puede cortar, desde cuándo y si ya se
    /// ve que no responde.
    closing: Option<(u32, Instant, bool)>,
    toast: Option<(String, Instant)>,
    /// Minutos jugados e imágenes por segundo de la partida.
    played: Option<Played>,
    look: draw::Look,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Played {
    pub minutes: u32,
    pub fps: u32,
}

impl Played {
    /// Lo que contesta el compositor a `game`.
    pub fn parse(answer: &str) -> Option<Self> {
        let mut fields = answer.trim_end().split('\t');
        let seconds: f32 = fields.next()?.parse().ok()?;
        Some(Self { minutes: (seconds / 60.) as u32, fps: fields.next()?.parse().ok()? })
    }
}

impl Console {
    pub fn new(games: Vec<Game>, prefs: &crate::preferences::Desktop) -> Self {
        Self {
            games,
            open: Vec::new(),
            apps: Vec::new(),
            front: None,
            cards: Vec::new(),
            card: 0,
            displays: Vec::new(),
            screen: String::new(),
            dark: prefs.console_dark,
            behind: false,
            peek: false,
            view: View::Home,
            tab: Tab::Now,
            tile: 0,
            cell: 0,
            columns: 6,
            row: 0,
            status: Status::default(),
            meter: prefs.game_meter.clone(),
            by: By::Pad,
            confirm: None,
            opening: None,
            closing: None,
            toast: None,
            played: None,
            look: draw::Look::new(prefs),
        }
    }

    // ── Lo que pasa fuera ───────────────────────────────────────────────

    /// Aparece: con un juego detrás, de panel; si no, la portada.
    pub fn show(&mut self, view: View) {
        self.view = view;
        self.row = 0;
        self.confirm = None;
        self.toast = None;
        self.opening = None;
        if view == View::Home {
            self.tab = Tab::Now;
            self.tile = 0;
        }
        if view == View::Switch {
            self.cards = self.open.iter().chain(&self.apps).cloned().collect();
            self.cards.sort_by_key(|o| Some(o.window) != self.front);
            // Lo de delante ya se ve: se empieza por lo siguiente.
            self.card = usize::from(self.front.is_some() && self.cards.len() > 1);
        }
        self.look.appear();
    }

    /// Se ve otra vez la portada que estaba detrás: entera, sin volver a aparecer.
    pub fn back(&mut self, view: View) {
        self.show(view);
        self.look.arrive();
    }

    pub fn view(&self) -> View {
        self.view
    }

    pub fn set_games(&mut self, games: Vec<Game>) {
        self.games = games.into_iter().filter(|g| !g.hidden).collect();
        self.cell = self.cell.min(self.games.len().saturating_sub(1));
        self.tile = self.tile.min(self.tiles().len() - 1);
    }

    /// Los juegos abiertos, el último usado primero.
    pub fn set_open(&mut self, open: Vec<Open>) {
        if open == self.open {
            return;
        }
        // La casilla elegida sigue siendo la misma aunque cambie el orden.
        let chosen = self.tiles().get(self.tile).cloned().and_then(|t| self.key(&t));
        self.keep_row(|c| c.open = open);
        let tiles = self.tiles();
        self.tile = tiles.iter().position(|t| chosen.is_some() && self.key(t) == chosen).unwrap_or(self.tile.min(tiles.len() - 1));
    }

    pub fn open(&self) -> &[Open] {
        &self.open
    }

    /// Las demás ventanas abiertas y cuál se ve.
    pub fn set_apps(&mut self, apps: Vec<Open>, front: Option<u32>) {
        self.keep_row(|c| (c.apps, c.front) = (apps, front));
        // Una tarjeta cerrada se va; las demás no cambian de sitio.
        let there: Vec<u32> = self.open.iter().chain(&self.apps).map(|o| o.window).collect();
        let before = self.cards.iter().take(self.card).filter(|o| there.contains(&o.window)).count();
        self.cards.retain(|o| there.contains(&o.window));
        self.card = before.min(self.cards.len().saturating_sub(1));
    }

    pub fn has_apps(&self) -> bool {
        !self.apps.is_empty()
    }

    pub fn dark(&self) -> bool {
        self.dark
    }

    pub fn name_of_window(&self, window: u32) -> String {
        self.open.iter().chain(&self.apps).find(|o| o.window == window).map(|o| self.name_of(o)).unwrap_or_default()
    }

    /// Se quita lo de encima: la portada sigue como estaba.
    pub fn uncover(&mut self) {
        self.view = View::Home;
        self.confirm = None;
        self.row = 0;
        self.look.arrive();
    }

    pub fn set_behind(&mut self, behind: bool) {
        self.behind = behind;
    }

    /// Pantallas conectadas y en cuál está la consola.
    pub fn set_displays(&mut self, displays: Vec<Display>, screen: String) {
        self.keep_row(|c| (c.displays, c.screen) = (displays, screen));
    }

    /// `true` si cambió algo de lo que se ve: el uso del procesador llega sin parar.
    pub fn set_status(&mut self, status: Status) -> bool {
        let seen = |s: &Status| (s.volume, s.brightness, s.profile, s.profiles.clone(), s.battery.as_ref().map(|b| (b.percent, b.charging, b.full)), s.power_actions());
        if seen(&self.status) == seen(&status) {
            return false;
        }
        self.keep_row(|c| c.status = status);
        true
    }

    /// Cambia algo y deja elegida la misma fila aunque aparezcan o se vayan otras.
    fn keep_row(&mut self, change: impl FnOnce(&mut Self)) {
        let row = self.rows().get(self.row).copied();
        change(self);
        let rows = self.rows();
        self.row = rows.iter().position(|r| Some(*r) == row).unwrap_or(self.row.min(rows.len() - 1));
    }

    pub fn set_played(&mut self, played: Option<Played>) {
        self.played = played;
    }

    pub fn launched(&mut self, id: &str, now: Instant) {
        self.opening = Some((id.to_string(), now));
        self.behind = false;
    }

    /// El juego que se está abriendo.
    pub fn opening(&self) -> Option<&str> {
        self.opening.as_ref().map(|(id, _)| id.as_str())
    }

    /// Se le pidió que se cerrara.
    pub fn asked_to_close(&mut self, window: u32, now: Instant) {
        self.closing = Some((window, now, false));
    }

    /// Sigue abierta después de pedirle que se cerrara.
    fn deaf(&self, window: u32) -> bool {
        self.closing.is_some_and(|(w, _, deaf)| deaf && w == window)
    }

    fn close(&self, window: u32) -> Act {
        if self.deaf(window) { Act::Force(window) } else { Act::Close(window) }
    }

    pub fn say(&mut self, text: String, now: Instant) {
        self.toast = Some((text, now));
    }

    /// Lo que caduca con el tiempo. `true` si cambió algo.
    pub fn tick(&mut self, now: Instant) -> bool {
        let old = |at: Instant, after: Duration| now.duration_since(at) >= after;
        let mut changed = self.confirm.take_if(|(_, at)| old(*at, CONFIRM)).is_some();
        let peek = self.behind && self.opening.as_ref().is_some_and(|(_, at)| old(*at, PATIENCE));
        changed |= std::mem::replace(&mut self.peek, peek) != peek;
        changed |= self.toast.take_if(|(_, at)| old(*at, TOAST)).is_some();
        if let Some((window, at, deaf)) = self.closing {
            let there = self.open.iter().chain(&self.apps).any(|o| o.window == window);
            if !there || old(at, FORCE) {
                self.closing = None;
                changed |= deaf;
            } else if !deaf && old(at, DEAF) {
                self.closing = Some((window, at, true));
                let name = self.name_of_window(window);
                self.say(trf("{} no responde. Puedes forzar el cierre.", &[&name]), now);
                changed = true;
            }
        }
        if let Some((id, _)) = self.opening.take_if(|(_, at)| old(*at, OPENING)) {
            let name = self.game(&id).map(|g| g.name.clone()).unwrap_or_default();
            self.say(trf("{} no llegó a abrirse", &[&name]), now);
            changed = true;
        }
        changed
    }

    // ── Lo que hay ──────────────────────────────────────────────────────

    fn game(&self, id: &str) -> Option<&Game> {
        self.games.iter().find(|g| g.id == id)
    }

    fn window_of(&self, game: &Game) -> Option<&Open> {
        self.open.iter().find(|o| o.game.as_ref() == Some(&game.id))
    }

    fn key(&self, tile: &Tile) -> Option<String> {
        match tile {
            Tile::Game(i) => Some(self.games[*i].id.clone()),
            Tile::Window(i) => self.open.get(*i).map(|o| format!("#{}", o.window)),
            Tile::All => None,
        }
    }

    /// Primero lo abierto y después lo último jugado.
    fn tiles(&self) -> Vec<Tile> {
        let known = |o: &Open| o.game.as_ref().and_then(|id| self.games.iter().position(|g| g.id == *id));
        let mut tiles: Vec<Tile> = Vec::new();
        for (i, o) in self.open.iter().enumerate() {
            let tile = known(o).map_or(Tile::Window(i), Tile::Game);
            if !tiles.contains(&tile) {
                tiles.push(tile);
            }
        }
        let rest: Vec<Tile> = (0..self.games.len()).map(Tile::Game).filter(|t| !tiles.contains(t)).collect();
        tiles.extend(rest);
        if tiles.len() > RECENT {
            tiles.truncate(RECENT);
            tiles.push(Tile::All);
        }
        if tiles.is_empty() {
            tiles.push(Tile::All);
        }
        tiles
    }

    fn rows(&self) -> Vec<Row> {
        let adjust = [
            (Row::Volume, self.status.volume.is_some()),
            (Row::Brightness, self.status.brightness.is_some()),
            (Row::Meter, true),
            (Row::Profile, self.status.profile.is_some()),
        ];
        let adjust = adjust.into_iter().filter(|(_, on)| *on).map(|(row, _)| row);
        match self.view {
            View::Panel | View::Switch => {
                let others = self.open.iter().filter(|o| Some(o.window) != self.front).take(3).map(|o| Row::Switch(o.window));
                std::iter::once(Row::Resume).chain(adjust).chain(others).chain([Row::Home]).chain(self.front.map(|_| Row::CloseGame)).collect()
            }
            View::Home => {
                let adjust = adjust.chain([(Row::Screen), (Row::Others)].into_iter().filter(|_| self.displays.len() > 1));
                let power = self.status.power_actions().into_iter();
                let power = power.filter(|p| matches!(p, Power::Suspend | Power::Restart | Power::PowerOff)).map(Row::Power);
                adjust.chain([Row::Desktop]).chain(power).collect()
            }
        }
    }

    fn row_label(&self, row: Row) -> String {
        if self.confirm.is_some_and(|(r, _)| r == row) {
            // En la portada y entre lo abierto cerrar tiene su propio botón.
            let y = row == Row::CloseGame && self.view != View::Panel;
            let button = match (self.by, y) {
                (By::Pad, false) => "A",
                (By::Pad, true) => "Y",
                (By::Keys, false) => tr("Intro"),
                (By::Keys, true) => tr("Supr"),
            };
            return trf("Pulsa {} otra vez para confirmar", &[&button]);
        }
        let text = match row {
            Row::Resume if self.front_app() => tr("Seguir"),
            Row::Resume => tr("Seguir jugando"),
            Row::CloseGame if self.chosen_window().is_some_and(|w| self.deaf(w)) => tr("Forzar cierre"),
            Row::CloseGame if self.front_app() => tr("Cerrar la ventana"),
            Row::Screen => tr("Pantalla de la consola"),
            Row::Others => tr("La otra pantalla"),
            Row::Volume => tr("Volumen"),
            Row::Brightness => tr("Brillo"),
            Row::Meter => tr("Medidor de juegos"),
            Row::Profile => tr("Modo de energía"),
            Row::Switch(window) => return self.open.iter().find(|o| o.window == window).map(|o| self.name_of(o)).unwrap_or_default(),
            Row::Home => tr("Ir a la portada"),
            Row::CloseGame => tr("Cerrar el juego"),
            Row::Power(Power::Restart) => tr("Reiniciar el equipo"),
            Row::Power(Power::PowerOff) => tr("Apagar el equipo"),
            Row::Power(power) => tr(power.label()),
            Row::Desktop => tr("Volver al escritorio"),
        };
        text.into()
    }

    /// La ventana que cerraría el botón de cerrar.
    fn chosen_window(&self) -> Option<u32> {
        match self.view {
            View::Panel => self.front,
            View::Switch => self.cards.get(self.card).map(|o| o.window),
            View::Home => self.tiles().get(self.tile).and_then(|t| self.tile_window(t)),
        }
    }

    /// Lo de delante no es un juego.
    fn front_app(&self) -> bool {
        self.apps.iter().any(|o| Some(o.window) == self.front)
    }

    /// La ventana de delante.
    fn front_open(&self) -> Option<&Open> {
        self.open.iter().chain(&self.apps).find(|o| Some(o.window) == self.front)
    }

    fn name_of(&self, open: &Open) -> String {
        if let Some((_, name)) = open.app.as_ref().filter(|(_, name)| !name.is_empty()) {
            return name.clone();
        }
        open.game.as_ref().and_then(|id| self.game(id)).map_or_else(|| open.title.clone(), |g| g.name.clone())
    }

    fn row_value(&self, row: Row) -> Value {
        match row {
            Row::Volume => self.status.volume.map_or(Value::None, |v| Value::Level(v.percent, v.muted)),
            Row::Brightness => self.status.brightness.map_or(Value::None, |v| Value::Level(v, false)),
            Row::Meter => Value::Choice(tr(crate::preferences::label(&GAME_METERS, &self.meter)).into()),
            Row::Profile => self.status.profile.map_or(Value::None, |p| Value::Choice(tr(p.label()).into())),
            Row::Screen => Value::Choice(self.displays.iter().find(|d| d.id == self.screen).map(|d| d.name.clone()).unwrap_or_default()),
            Row::Others => Value::Choice(if self.dark { tr("En negro") } else { tr("Escritorio") }.into()),
            _ => Value::None,
        }
    }

    // ── Lo que hace la persona ──────────────────────────────────────────

    pub fn press(&mut self, button: Button, by: By, now: Instant) -> Vec<Act> {
        self.by = by;
        self.toast = None;
        let confirm = self.confirm.take();
        if let Some((_, since)) = &self.opening {
            // Mientras se abre solo se puede dejar de esperar.
            if matches!(button, Button::B | Button::Guide) {
                let waited = now.duration_since(*since) >= PATIENCE;
                self.opening = None;
                return if waited { vec![Act::Peek] } else { Vec::new() };
            }
            return Vec::new();
        }
        match self.view {
            View::Panel => match button {
                Button::Guide | Button::B => vec![Act::Hide],
                _ => self.press_rows(button, confirm, now),
            },
            View::Switch => self.press_cards(button, confirm, now),
            View::Home => self.press_home(button, confirm, now),
        }
    }

    fn press_home(&mut self, button: Button, confirm: Option<(Row, Instant)>, now: Instant) -> Vec<Act> {
        match button {
            // Al último juego. Sin ninguno, a lo del equipo, donde está la salida; otra vez, atrás.
            Button::Guide => {
                if let Some(open) = self.open.first() {
                    return vec![Act::Activate(open.window)];
                }
                let out = self.tab == Tab::System;
                self.go(if out { Tab::Now } else { Tab::System });
                if !out {
                    self.row = self.rows().iter().position(|r| *r == Row::Desktop).unwrap_or(0);
                }
                return Vec::new();
            }
            Button::Lb | Button::Rb => {
                let at = Tab::ALL.iter().position(|t| *t == self.tab).unwrap_or(0);
                let next = if button == Button::Lb { at.checked_sub(1) } else { Some(at + 1) };
                if let Some(tab) = next.and_then(|n| Tab::ALL.get(n)) {
                    self.go(*tab);
                }
                return Vec::new();
            }
            Button::B if self.tab != Tab::Now => {
                self.go(Tab::Now);
                return Vec::new();
            }
            Button::B => return Vec::new(),
            _ => {}
        }
        match self.tab {
            Tab::Now => self.press_now(button, confirm, now),
            Tab::Library => self.press_library(button),
            Tab::System => self.press_rows(button, confirm, now),
        }
    }

    fn press_cards(&mut self, button: Button, confirm: Option<(Row, Instant)>, now: Instant) -> Vec<Act> {
        let Some(chosen) = self.cards.get(self.card).map(|o| o.window) else { return vec![Act::Hide] };
        match button {
            Button::Left | Button::Lb => self.card = self.card.saturating_sub(1),
            Button::Right | Button::Rb => self.card = (self.card + 1).min(self.cards.len() - 1),
            Button::A => return vec![Act::Activate(chosen)],
            Button::Y => return self.twice(Row::CloseGame, confirm, now, self.close(chosen)),
            Button::B | Button::Guide => return vec![Act::Hide],
            _ => {}
        }
        Vec::new()
    }

    fn go(&mut self, tab: Tab) {
        if tab != self.tab {
            self.tab = tab;
            self.row = 0;
            self.look.turned();
        }
    }

    fn press_now(&mut self, button: Button, confirm: Option<(Row, Instant)>, now: Instant) -> Vec<Act> {
        let tiles = self.tiles();
        match button {
            Button::Left => self.tile = self.tile.saturating_sub(1),
            Button::Right => self.tile = (self.tile + 1).min(tiles.len() - 1),
            Button::Down => self.go(Tab::Library),
            Button::A => return self.choose(&tiles[self.tile]),
            Button::Y => {
                let Some(window) = self.tile_window(&tiles[self.tile]) else { return Vec::new() };
                return self.twice(Row::CloseGame, confirm, now, self.close(window));
            }
            _ => {}
        }
        Vec::new()
    }

    /// La ventana abierta de una casilla.
    fn tile_window(&self, tile: &Tile) -> Option<u32> {
        match tile {
            Tile::Game(i) => self.window_of(&self.games[*i]).map(|o| o.window),
            Tile::Window(i) => self.open.get(*i).map(|o| o.window),
            Tile::All => None,
        }
    }

    fn choose(&mut self, tile: &Tile) -> Vec<Act> {
        if let Some(window) = self.tile_window(tile) {
            return vec![Act::Activate(window)];
        }
        match tile {
            Tile::Game(i) => vec![Act::Launch(self.games[*i].id.clone())],
            _ => {
                self.go(Tab::Library);
                Vec::new()
            }
        }
    }

    fn press_library(&mut self, button: Button) -> Vec<Act> {
        let (count, columns) = (self.games.len(), self.columns.max(1));
        if count == 0 {
            return Vec::new();
        }
        match button {
            Button::Left => self.cell = self.cell.saturating_sub(1),
            Button::Right => self.cell = (self.cell + 1).min(count - 1),
            Button::Up if self.cell < columns => self.go(Tab::Now),
            Button::Up => self.cell -= columns,
            // Desde la penúltima fila se llega a la última aunque esté incompleta.
            Button::Down if self.cell / columns < (count - 1) / columns => self.cell = (self.cell + columns).min(count - 1),
            Button::A => return self.choose(&Tile::Game(self.cell)),
            _ => {}
        }
        Vec::new()
    }

    fn press_rows(&mut self, button: Button, confirm: Option<(Row, Instant)>, now: Instant) -> Vec<Act> {
        let rows = self.rows();
        let row = rows[self.row.min(rows.len() - 1)];
        match button {
            // Da la vuelta: cerrar el juego, abajo del todo, queda a una pulsación.
            Button::Up => self.row = self.row.checked_sub(1).unwrap_or(rows.len() - 1),
            Button::Down => self.row = (self.row + 1) % rows.len(),
            Button::Left | Button::Right => return self.adjust(row, button == Button::Right).into_iter().collect(),
            Button::A => {
                return match row {
                    Row::Resume => vec![Act::Hide],
                    Row::Volume => {
                        if let Some(v) = &mut self.status.volume {
                            v.muted = !v.muted;
                        }
                        vec![Act::Mute]
                    }
                    Row::Brightness => Vec::new(),
                    Row::Meter | Row::Profile | Row::Screen | Row::Others => self.cycle(row).into_iter().collect(),
                    Row::Switch(window) => vec![Act::Activate(window)],
                    Row::Home => vec![Act::Home],
                    Row::CloseGame => match self.front {
                        Some(window) => self.twice(row, confirm, now, self.close(window)),
                        None => Vec::new(),
                    },
                    Row::Power(power) if power.closes_apps() => self.twice(row, confirm, now, Act::Power(power)),
                    Row::Power(power) => vec![Act::Power(power)],
                    Row::Desktop => vec![Act::Leave],
                };
            }
            _ => {}
        }
        Vec::new()
    }

    /// Lo que no se puede deshacer pide una segunda pulsación.
    fn twice(&mut self, row: Row, before: Option<(Row, Instant)>, now: Instant, act: Act) -> Vec<Act> {
        if before.is_some_and(|(r, _)| r == row) {
            return vec![act];
        }
        self.confirm = Some((row, now));
        Vec::new()
    }

    fn adjust(&mut self, row: Row, up: bool) -> Option<Act> {
        use crate::hotkeys::stepped;
        match row {
            Row::Volume => {
                let level = self.status.volume.as_mut()?;
                level.percent = stepped(level.percent, up, 0);
                level.muted &= !up;
                Some(Act::Volume(level.percent))
            }
            Row::Brightness => {
                let level = self.status.brightness.as_mut()?;
                // A cero la pantalla se queda a oscuras.
                *level = stepped(*level, up, crate::hotkeys::STEP);
                Some(Act::Brightness(*level))
            }
            Row::Meter => {
                let at = GAME_METERS.iter().position(|m| m.0 == self.meter).unwrap_or(0);
                let next = if up { at + 1 } else { at.checked_sub(1)? };
                self.set_meter(GAME_METERS.get(next)?.0)
            }
            Row::Profile => {
                let at = self.status.profiles.iter().position(|p| Some(*p) == self.status.profile)?;
                let next = if up { at + 1 } else { at.checked_sub(1)? };
                self.set_profile(*self.status.profiles.get(next)?)
            }
            Row::Screen => {
                let at = self.displays.iter().position(|d| d.id == self.screen)?;
                let next = if up { at + 1 } else { at.checked_sub(1)? };
                self.set_screen(next)
            }
            Row::Others => (up != self.dark).then(|| self.set_dark(up)),
            _ => None,
        }
    }

    fn set_screen(&mut self, at: usize) -> Option<Act> {
        self.screen = self.displays.get(at)?.id.clone();
        Some(Act::Screen(self.screen.clone()))
    }

    fn set_dark(&mut self, dark: bool) -> Act {
        self.dark = dark;
        Act::Dark(dark)
    }

    /// Con A se pasa al siguiente y del último se vuelve al primero.
    fn cycle(&mut self, row: Row) -> Option<Act> {
        if let Some(act) = self.adjust(row, true) {
            return Some(act);
        }
        match row {
            Row::Meter => self.set_meter(GAME_METERS[0].0),
            Row::Profile => self.set_profile(*self.status.profiles.first()?),
            Row::Screen => self.set_screen(0),
            Row::Others => Some(self.set_dark(false)),
            _ => None,
        }
    }

    fn set_meter(&mut self, id: &'static str) -> Option<Act> {
        self.meter = id.into();
        Some(Act::Meter(id))
    }

    fn set_profile(&mut self, profile: Profile) -> Option<Act> {
        self.status.profile = Some(profile);
        Some(Act::Profile(profile))
    }

    pub fn click(&mut self, x: f32, y: f32, now: Instant) -> Vec<Act> {
        let Some(hit) = self.look.at(x, y) else { return Vec::new() };
        match hit {
            Hit::Out => self.press(Button::B, By::Keys, now),
            Hit::Play => self.press(Button::A, By::Keys, now),
            Hit::Tab(tab) => {
                self.go(tab);
                Vec::new()
            }
            // El primer clic elige y el segundo lo hace.
            Hit::Tile(n) if n != self.tile => {
                self.tile = n;
                Vec::new()
            }
            Hit::Cell(n) if n != self.cell => {
                self.cell = n;
                Vec::new()
            }
            Hit::Card(n) if n != self.card => {
                self.card = n;
                Vec::new()
            }
            Hit::Tile(_) | Hit::Cell(_) | Hit::Card(_) => self.press(Button::A, By::Keys, now),
            Hit::Row(n) => {
                if n != self.row {
                    self.confirm = None;
                }
                self.row = n;
                self.press(Button::A, By::Keys, now)
            }
        }
    }
}

#[cfg(test)]
mod tests;
