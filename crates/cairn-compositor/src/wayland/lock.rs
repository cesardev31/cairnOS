//! Bloqueo interno: ningún cliente dibuja ni recibe entrada mientras está activo.
//! La contraseña se verifica fuera del hilo gráfico con un ayudante setuid que
//! solo puede comprobar la cuenta que lo ejecuta.
use super::CairnState;
use cairn_shell::{
    greeter::{Greeter, Phase, User},
    paint::{Canvas, Rect},
};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{
                Id, Kind,
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                solid::SolidColorRenderElement,
            },
            glow::GlowRenderer,
        },
    },
    input::keyboard::Keysym,
    utils::{Physical, Rectangle, Size, Transform},
};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    io::{Read, Write},
    os::unix::net::UnixStream,
    sync::mpsc,
    time::{Duration, Instant},
};

pub struct Lock {
    pub active: bool,
    password: String,
    checking: bool,
    failed: bool,
    /// El verificador no respondió (distinto de una contraseña incorrecta).
    unavailable: bool,
    /// Tras despertar, las teclas se ignoran un momento: la que despierta el
    /// equipo no forma parte de la contraseña.
    ignore_until: Instant,
    revision: u64,
    /// Una imagen por tamaño de pantalla, rehecha al cambiar `revision`.
    card: RefCell<Vec<(u64, (i32, i32), MemoryRenderBuffer)>>,
    /// La misma escena que la pantalla de inicio, con la cuenta de la sesión.
    view: RefCell<Option<Greeter>>,
    pub background: Id,
    pending_outputs: BTreeSet<String>,
    waiters: Vec<UnixStream>,
    request: Option<mpsc::SyncSender<Vec<u8>>>,
    response: Option<mpsc::Receiver<Option<bool>>>,
    compose: Option<xkbcommon::xkb::compose::State>,
    last_input: Instant,
    next_check: Instant,
    clock: (Instant, Duration),
    text: RefCell<Option<cairn_shell::text::FontText>>,
}

fn boot_time() -> Duration {
    let mut value: libc::timespec = unsafe { std::mem::zeroed() };
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut value) } == 0 {
        Duration::new(value.tv_sec.max(0) as u64, value.tv_nsec.max(0) as u32)
    } else {
        Duration::ZERO
    }
}

impl Default for Lock {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            active: false,
            password: String::new(),
            checking: false,
            failed: false,
            unavailable: false,
            ignore_until: now,
            revision: 0,
            card: RefCell::new(Vec::new()),
            view: RefCell::new(None),
            background: Id::new(),
            pending_outputs: BTreeSet::new(),
            waiters: Vec::new(),
            request: None,
            response: None,
            compose: None,
            last_input: now,
            next_check: now,
            clock: (now, boot_time()),
            text: RefCell::new(None),
        }
    }
}

/// `Some(acierto)` si el verificador respondió; `None` si no se pudo comprobar.
fn authenticate(mut password: Vec<u8>) -> Option<bool> {
    use std::{
        os::unix::fs::MetadataExt,
        process::{Command, Stdio},
    };
    let helper = "/usr/lib/cairn/cairn-lock-auth";
    // Tiene que ser de root, setuid y que nadie más pueda cambiarlo.
    let trusted = std::fs::metadata(helper).is_ok_and(|m| m.uid() == 0 && m.mode() & 0o4000 != 0 && m.mode() & 0o022 == 0);
    if !trusted {
        password.fill(0);
        return None;
    }
    let result = (|| -> std::io::Result<bool> {
        let mut child = Command::new(helper)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let mut greeting = [0; 14];
        let valid = (|| -> std::io::Result<bool> {
            output.read_exact(&mut greeting)?;
            let uid = std::fs::metadata("/proc/self")?.uid();
            if &greeting[..10] != b"CAIRN-AUTH"
                || u32::from_be_bytes(greeting[10..].try_into().unwrap()) != uid
            {
                return Err(std::io::Error::other("verificador no válido"));
            }
            input.write_all(&(password.len() as u16).to_be_bytes())?;
            input.write_all(&password)?;
            input.flush()?;
            password.fill(0);
            let mut reply = [0];
            output.read_exact(&mut reply)?;
            Ok(reply == [1])
        })();
        drop(input);
        drop(output);
        let _ = child.wait();
        valid
    })();
    password.fill(0);
    result.ok()
}

impl Lock {
    fn clear(&mut self) {
        let mut bytes = std::mem::take(&mut self.password).into_bytes();
        bytes.fill(0);
        if let Some(compose) = &mut self.compose {
            compose.reset();
        }
    }
    pub fn input(&mut self) {
        self.last_input = Instant::now();
    }
    /// El equipo acaba de despertar: lo tecleado antes no vale y la tecla que
    /// lo despertó tampoco.
    pub fn resumed(&mut self) {
        self.clear();
        self.ignore_until = Instant::now() + Duration::from_secs(1);
        self.changed();
    }
    fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
    pub fn begin(&mut self, outputs: impl IntoIterator<Item = String>) {
        if self.active {
            return;
        }
        self.active = true;
        self.failed = false;
        self.checking = false;
        self.clear();
        self.pending_outputs = outputs.into_iter().collect();
        self.refresh_clock();
        self.changed();
    }
    pub fn relock(&mut self) {
        // Una comprobación iniciada antes de dormir nunca desbloquea al despertar.
        self.request.take();
        self.response.take();
        self.checking = false;
        self.failed = false;
        self.clear();
        self.changed();
    }
    pub fn wait_ready(&mut self, stream: UnixStream) {
        if self.waiters.len() < 16 {
            self.waiters.push(stream);
        }
        self.reply_ready();
    }
    pub fn presented(&mut self, output: &str) {
        if self.active {
            self.pending_outputs.remove(output);
            self.reply_ready();
        }
    }
    pub fn blanked(&mut self) {
        if self.active {
            self.pending_outputs.clear();
            self.reply_ready();
        }
    }
    fn reply_ready(&mut self) {
        if self.active && self.pending_outputs.is_empty() {
            for mut stream in self.waiters.drain(..) {
                super::workspace::reply_control(&mut stream, b"ok\n");
            }
        }
    }
    pub fn key(&mut self, sym: Keysym, ctrl: bool) {
        if self.checking || Instant::now() < self.ignore_until {
            return;
        }
        match sym {
            Keysym::Return | Keysym::KP_Enter => {
                if self.password.is_empty() {
                    return;
                }
                if self.request.is_none() {
                    let (tx, rx) = mpsc::sync_channel(1);
                    let (done, result) = mpsc::channel();
                    std::thread::spawn(move || {
                        while let Ok(password) = rx.recv() {
                            if done.send(authenticate(password)).is_err() {
                                break;
                            }
                        }
                    });
                    self.request = Some(tx);
                    self.response = Some(result);
                }
                let bytes = std::mem::take(&mut self.password).into_bytes();
                self.checking = self.request.as_ref().unwrap().try_send(bytes).is_ok();
            }
            Keysym::BackSpace => {
                self.password.pop();
            }
            Keysym::Escape => self.clear(),
            _ if ctrl && (sym == Keysym::u || sym == Keysym::U) => self.clear(),
            _ => {
                use xkbcommon::xkb::{self, compose};
                if self.compose.is_none() {
                    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                    let locale = std::env::var_os("LANG").unwrap_or_else(|| "C.UTF-8".into());
                    self.compose = compose::Table::new_from_locale(
                        &context,
                        &locale,
                        compose::COMPILE_NO_FLAGS,
                    )
                    .ok()
                    .map(|table| compose::State::new(&table, compose::STATE_NO_FLAGS));
                }
                let text = if let Some(state) = &mut self.compose {
                    state.feed(sym);
                    match state.status() {
                        compose::Status::Composed => {
                            let text = state.utf8();
                            state.reset();
                            text
                        }
                        compose::Status::Composing => None,
                        compose::Status::Cancelled => {
                            state.reset();
                            None
                        }
                        compose::Status::Nothing => sym.key_char().map(|c| c.to_string()),
                    }
                } else {
                    sym.key_char().map(|c| c.to_string())
                };
                if let Some(text) = text {
                    for ch in text.chars().filter(|c| !c.is_control()) {
                        if self.password.len() + ch.len_utf8() <= 512 {
                            self.password.push(ch);
                        }
                    }
                }
            }
        }
        self.failed = false;
        self.unavailable = false;
        self.changed();
    }
    fn poll(&mut self) -> bool {
        if let Some(answer) = self.response.as_ref().and_then(|rx| rx.try_recv().ok()) {
            let result = answer == Some(true);
            self.checking = false;
            self.clear();
            self.failed = answer == Some(false);
            self.unavailable = answer.is_none();
            if result {
                self.active = false;
                self.last_input = Instant::now();
                self.waiters.clear();
            }
            self.changed();
            return result;
        }
        false
    }
    pub fn background_element(&self, size: Size<i32, Physical>) -> SolidColorRenderElement {
        SolidColorRenderElement::new(
            self.background.clone(),
            Rectangle::from_size(size),
            0,
            [0.025, 0.03, 0.065, 1.0],
            Kind::Unspecified,
        )
    }
    /// Hora y fecha visibles: si cambian, la imagen se rehace.
    pub fn refresh_clock(&mut self) {
        let clock = cairn_shell::clock::strings(
            cairn_shell::clock::local_time(),
            cairn_shell::preferences::cached().1.is_none_or(|p| p.clock_24h),
        );
        let view = self.view.get_mut().get_or_insert_with(new_view);
        if view.clock != clock {
            view.clock = clock;
            self.changed();
        }
    }
    pub fn card_element(
        &self,
        renderer: &mut GlowRenderer,
        size: Size<i32, Physical>,
    ) -> Option<MemoryRenderBufferRenderElement<GlowRenderer>> {
        let (w, h) = (size.w.clamp(1, 8192), size.h.clamp(1, 8192));
        let mut cache = self.card.borrow_mut();
        cache.retain(|(revision, _, _)| *revision == self.revision);
        if !cache.iter().any(|(_, s, _)| *s == (w, h)) {
            let mut view = self.view.borrow_mut();
            let view = view.get_or_insert_with(new_view);
            view.show_typed(self.password.chars().count());
            view.phase = if self.checking {
                Phase::Checking { since: 99.0 }
            } else if self.failed {
                Phase::Failed { at: 0.0 }
            } else {
                Phase::Idle
            };
            view.notice = self
                .unavailable
                .then(|| "No se pudo comprobar la contraseña".to_owned());
            let mut painter = self.text.borrow_mut();
            if painter.is_none() {
                *painter = cairn_shell::text::FontText::new().ok();
            }
            let mut c = Canvas::new(w as usize, h as usize);
            if let Some(text) = painter.as_mut() {
                // Instante en que todas las animaciones de entrada ya acabaron.
                view.paint(&mut c, text, 100.0);
            }
            view.clear();
            let mut bytes = vec![0; (w * h * 4) as usize];
            c.write_argb8888(&mut bytes);
            let buffer = MemoryRenderBuffer::from_slice(
                &bytes,
                Fourcc::Argb8888,
                (w, h),
                1,
                Transform::Normal,
                None,
            );
            cache.push((self.revision, (w, h), buffer));
        }
        let (_, _, buffer) = cache.iter().find(|(_, s, _)| *s == (w, h))?;
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            (0., 0.),
            buffer,
            None,
            None,
            None,
            Kind::Unspecified,
        )
        .ok()
    }
}

/// La cuenta de esta sesión, con su nombre visible y su foto de Ajustes.
fn new_view() -> Greeter {
    let uid = unsafe { libc::getuid() };
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let user = passwd
        .lines()
        .map(|line| line.split(':').collect::<Vec<_>>())
        .find(|f| f.len() >= 6 && f[2].parse() == Ok(uid))
        .map(|f| {
            let display = f[4].split(',').next().unwrap_or("").trim();
            User {
                name: f[0].to_owned(),
                display: if display.is_empty() { f[0] } else { display }.to_owned(),
            }
        })
        .unwrap_or_else(|| {
            let name = std::env::var("USER").unwrap_or_default();
            User { display: name.clone(), name }
        });
    let host = std::fs::read_to_string("/etc/hostname")
        .map(|h| h.trim().to_owned())
        .unwrap_or_else(|_| "cairn".into());
    let mut view = Greeter::new(vec![user.clone()], host, String::new());
    view.locked = true;
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    if let Some(photo) = home.and_then(|home| portrait(&home.join(".config/cairn/avatar.png"))) {
        view.add_portrait(user.name, photo);
    }
    view
}

/// Lee la miniatura cuadrada que guarda Ajustes (como mucho 512 px).
fn portrait(path: &std::path::Path) -> Option<Canvas> {
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > 320 * 1024 {
        return None;
    }
    let mut decoder = png::Decoder::new(file);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let (w, h) = (reader.info().width as usize, reader.info().height as usize);
    if w != h || w == 0 || w > 512 {
        return None;
    }
    let mut data = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut data).ok()?;
    let channels = match frame.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        _ => return None,
    };
    let mut c = Canvas::new(w, h);
    for (dst, px) in c.data.iter_mut().zip(data[..frame.buffer_size()].chunks_exact(channels)) {
        let a = if channels == 4 { px[3] as f32 / 255. } else { 1. };
        let f = a / 255.;
        *dst = [px[2] as f32 * f, px[1] as f32 * f, px[0] as f32 * f, a];
    }
    let side = w as f32;
    c.mask_rounded(Rect::new(0., 0., side, side), side / 2., 1.);
    Some(c)
}

impl CairnState {
    pub fn lock_session(&mut self) {
        use std::os::unix::fs::MetadataExt;
        let person =
            std::fs::metadata("/proc/self").is_ok_and(|m| (1000..60000).contains(&m.uid()));
        let live = std::fs::read_to_string("/proc/cmdline")
            .is_ok_and(|s| s.split_whitespace().any(|word| word == "cairn.live=1"));
        if self.lock.active || !person || live {
            return;
        }
        let outputs = std::iter::once(self.output.name())
            .chain(self.extras.iter().map(|e| e.output.name()))
            .collect::<Vec<_>>();
        self.lock.begin(outputs);
        let serial = smithay::utils::SERIAL_COUNTER.next_serial();
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.unset_grab(self);
            keyboard.set_focus(self, None, serial);
        }
        if let Some(pointer) = self.seat.get_pointer() {
            pointer.unset_grab(self, serial, 0);
            pointer.motion(
                self,
                None,
                &smithay::input::pointer::MotionEvent {
                    location: self.pointer_location,
                    serial,
                    time: 0,
                },
            );
            pointer.frame(self);
        }
        self.decorations.drag = None;
        self.resize = None;
        self.wake();
        eprintln!("{{\"session\":\"locked\"}}");
    }
    /// Una app visible pide la pantalla encendida (un vídeo): el bloqueo
    /// automático cuenta desde ahora.
    pub fn keep_awake(&mut self) {
        self.lock.last_input = Instant::now();
    }

    pub fn lock_tick(&mut self) {
        let now = Instant::now();
        if now >= self.lock.next_check {
            self.lock.next_check = now + Duration::from_secs(1);
            let wall = boot_time();
            let monotonic = now.duration_since(self.lock.clock.0);
            let elapsed = wall.saturating_sub(self.lock.clock.1);
            let resumed = elapsed > monotonic + Duration::from_secs(3);
            self.lock.clock = (now, wall);
            if self.lock.active {
                self.lock.refresh_clock();
            }
            let minutes = cairn_shell::preferences::cached()
                .1
                .unwrap_or_default()
                .lock_minutes;
            if resumed
                || (minutes > 0
                    && self.lock.last_input.elapsed()
                        >= Duration::from_secs(u64::from(minutes) * 60))
            {
                self.lock_session();
            }
            if resumed && self.lock.active {
                self.lock.resumed();
            }
        }
        if self.lock.poll() {
            self.power.input();
            self.wake();
            let window = self.space.elements().next_back().cloned();
            if let Some(window) = window {
                self.focus_window(&window, smithay::utils::SERIAL_COUNTER.next_serial());
            }
            eprintln!("{{\"session\":\"unlocked\"}}");
        }
    }
}

/// Canal accesible al servicio de energía sin abrir permisos del runtime privado.
/// Solo acepta a root y únicamente bloqueo o guardado previo al cierre.
pub fn install_power_listener(
    handle: &smithay::reexports::calloop::LoopHandle<'static, CairnState>,
) -> Result<(), String> {
    use smithay::reexports::calloop::{Interest, Mode, PostAction, generic::Generic};
    use std::os::{
        fd::AsRawFd,
        linux::net::SocketAddrExt,
        unix::{
            fs::MetadataExt,
            net::{SocketAddr, UnixListener},
        },
    };
    let uid = std::fs::metadata("/proc/self")
        .map_err(|e| e.to_string())?
        .uid();
    if !(1000..60000).contains(&uid) {
        return Ok(());
    }
    let addr = SocketAddr::from_abstract_name(format!("cairn-session-lock-{uid}"))
        .map_err(|e| e.to_string())?;
    let listener = UnixListener::bind_addr(&addr).map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let client_loop = handle.clone();
    handle
        .insert_source(
            Generic::new(listener, Interest::READ, Mode::Level),
            move |_, listener, _| {
                while let Ok((stream, _)) = listener.accept() {
                    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
                    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
                    if unsafe {
                        libc::getsockopt(
                            stream.as_raw_fd(),
                            libc::SOL_SOCKET,
                            libc::SO_PEERCRED,
                            (&raw mut cred).cast(),
                            &mut len,
                        )
                    } != 0
                        || cred.uid != 0
                    {
                        continue;
                    }
                    if stream.set_nonblocking(true).is_err() {
                        continue;
                    }
                    let mut request = super::workspace::ControlLine::default();
                    let _ = client_loop.insert_source(
                        Generic::new(stream, Interest::READ, Mode::Level),
                        move |_, stream, state| {
                            let stream = unsafe { stream.get_mut() };
                            match super::workspace::pump_control(stream, &mut request) {
                                super::workspace::ControlPump::Pending => Ok(PostAction::Continue),
                                super::workspace::ControlPump::Closed => Ok(PostAction::Remove),
                                super::workspace::ControlPump::Line(command) => {
                                    state.wake();
                                    match command.as_str() {
                                        "lock-ready" => {
                                            state.lock_session();
                                            state.lock.relock();
                                            if let Ok(waiter) = stream.try_clone() {
                                                state.lock.wait_ready(waiter);
                                            }
                                        }
                                        "prepare-exit" => {
                                            let response = state.workspace_control("prepare-exit");
                                            super::workspace::reply_control(
                                                stream,
                                                response.as_bytes(),
                                            );
                                        }
                                        _ => super::workspace::reply_control(stream, b"error\n"),
                                    }
                                    Ok(PostAction::Remove)
                                }
                            }
                        },
                    );
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn espera_todas_las_pantallas_y_se_mantiene_bloqueado_si_falla_la_clave() {
        let mut lock = Lock::default();
        lock.begin(["panel".into(), "externa".into()]);
        let (server, mut client) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        lock.wait_ready(server);
        lock.presented("panel");
        let mut reply = [0; 3];
        assert!(client.read_exact(&mut reply).is_err());
        lock.presented("externa");
        client.read_exact(&mut reply).unwrap();
        assert_eq!(&reply, b"ok\n");
        let (tx, rx) = mpsc::channel();
        lock.response = Some(rx);
        lock.checking = true;
        tx.send(Some(false)).unwrap();
        assert!(!lock.poll());
        assert!(lock.active && lock.failed);
        tx.send(Some(true)).unwrap();
        assert!(lock.poll());
        assert!(!lock.active);
    }
    #[test]
    fn dormir_descarta_un_desbloqueo_que_estaba_pendiente_y_la_entrada_es_acotada() {
        let mut lock = Lock::default();
        lock.begin(["panel".into()]);
        for _ in 0..1000 {
            lock.key(Keysym::a, false);
        }
        assert_eq!(lock.password.len(), 512);
        let (tx, rx) = mpsc::channel();
        lock.response = Some(rx);
        lock.checking = true;
        lock.relock();
        assert!(lock.password.is_empty());
        assert!(!lock.checking);
        assert!(tx.send(Some(true)).is_err());
        assert!(!lock.poll());
        assert!(lock.active);
        lock.key(Keysym::a, false);
        lock.key(Keysym::Escape, false);
        assert!(lock.active && lock.password.is_empty());
        lock.blanked();
        assert!(lock.pending_outputs.is_empty());
    }
    #[test]
    fn la_tecla_que_despierta_no_entra_en_la_contrasena() {
        let mut lock = Lock::default();
        lock.begin(["panel".into()]);
        lock.key(Keysym::a, false);
        lock.resumed();
        assert!(lock.password.is_empty());
        lock.key(Keysym::b, false);
        assert!(lock.password.is_empty());
        lock.ignore_until = Instant::now();
        lock.key(Keysym::c, false);
        assert_eq!(lock.password, "c");
        let (tx, rx) = mpsc::channel();
        lock.response = Some(rx);
        lock.checking = true;
        tx.send(None).unwrap();
        assert!(!lock.poll());
        assert!(lock.active && lock.unavailable && !lock.failed);
    }
}

#[cfg(test)]
mod view_tests {
    use super::*;

    #[test]
    fn la_pantalla_de_bloqueo_usa_la_escena_del_inicio_sin_apagado() {
        let mut lock = Lock::default();
        lock.begin(["DP-1".to_owned()]);
        let view = lock.view.get_mut().as_mut().unwrap();
        assert!(view.locked);
        assert_eq!(view.users.len(), 1);
        assert!(!view.clock.0.is_empty());
        // Se pinta a pantalla completa y solo deja puntos, nunca el texto.
        let mut text = cairn_shell::text::FontText::new().unwrap();
        let mut c = Canvas::new(1280, 800);
        view.show_typed(5);
        view.paint(&mut c, &mut text, 100.0);
        assert_eq!(view.password.chars().filter(|c| *c != '•').count(), 0);
        if let Some(path) = std::env::var_os("CAIRN_LOCK_PREVIEW") {
            let mut bytes = vec![0; 1280 * 800 * 4];
            c.write_argb8888(&mut bytes);
            let rgba: Vec<u8> = bytes.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            let mut enc = png::Encoder::new(std::fs::File::create(path).unwrap(), 1280, 800);
            enc.set_color(png::ColorType::Rgba);
            enc.write_header().unwrap().write_image_data(&rgba).unwrap();
        }
    }
}
