//! Despacho de entrada (teclado y ratón) desde winit o libinput hacia el seat Wayland.

use smithay::backend::input::{
    AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent,
    GestureBeginEvent, GestureEndEvent, GestureSwipeUpdateEvent,
    KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent, Switch,
    SwitchState, SwitchToggleEvent,
};
use smithay::input::keyboard::{FilterResult, Keysym};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};

use super::CairnState;

/// Botón izquierdo (`BTN_LEFT` de linux/input-event-codes.h).
const BTN_LEFT: u32 = 0x110;

/// Qué hace una tecla especial.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Special {
    /// La atiende el escritorio (volumen, brillo, multimedia, modo avión).
    Desktop(cairn_shell::hotkeys::Hotkey),
    Touchpad,
    Sleep,
    /// Impr Pant: captura de pantalla.
    Screenshot,
}

fn special_key(sym: Keysym) -> Option<Special> {
    use cairn_shell::hotkeys::Hotkey;
    Some(match sym {
        Keysym::XF86_AudioRaiseVolume => Special::Desktop(Hotkey::VolumeUp),
        Keysym::XF86_AudioLowerVolume => Special::Desktop(Hotkey::VolumeDown),
        Keysym::XF86_AudioMute => Special::Desktop(Hotkey::Mute),
        Keysym::XF86_AudioMicMute => Special::Desktop(Hotkey::MicMute),
        Keysym::XF86_MonBrightnessUp => Special::Desktop(Hotkey::BrightnessUp),
        Keysym::XF86_MonBrightnessDown => Special::Desktop(Hotkey::BrightnessDown),
        Keysym::XF86_AudioPlay | Keysym::XF86_AudioPause => Special::Desktop(Hotkey::PlayPause),
        Keysym::XF86_AudioNext => Special::Desktop(Hotkey::Next),
        Keysym::XF86_AudioPrev => Special::Desktop(Hotkey::Previous),
        Keysym::XF86_RFKill | Keysym::XF86_WLAN => Special::Desktop(Hotkey::Airplane),
        Keysym::XF86_TouchpadToggle => Special::Touchpad,
        Keysym::XF86_Display => Special::Desktop(Hotkey::Displays),
        Keysym::XF86_Sleep | Keysym::XF86_Suspend => Special::Sleep,
        Keysym::Print | Keysym::Sys_Req => Special::Screenshot,
        _ => return None,
    })
}

impl CairnState {
    /// Recuerda los paneles táctiles que conecta libinput. Si el panel estaba
    /// apagado con su tecla, el que se conecte de nuevo sigue apagado.
    #[cfg(feature = "backend-drm")]
    pub fn track_touchpad<B: InputBackend<Device = smithay::reexports::input::Device>>(
        &mut self,
        event: &InputEvent<B>,
    ) {
        use smithay::reexports::input::{ClickMethod, ScrollMethod, SendEventsMode};
        if let InputEvent::DeviceAdded { device } = event
            && device.has_capability(smithay::reexports::input::DeviceCapability::Keyboard)
        {
            // Uno que se conecta con Bloq Mayús ya activo enciende su luz.
            let mut keyboard = device.clone();
            keyboard.led_update(self.leds.into());
            self.keyboard_devices.push(keyboard);
        }
        if let InputEvent::DeviceRemoved { device } = event {
            self.keyboard_devices.retain(|d| d != device);
        }
        match event {
            InputEvent::DeviceAdded { device } if device.config_tap_finger_count() > 0 => {
                let mut device = device.clone();
                let apply = |setting: &str, result: Result<(), smithay::reexports::input::DeviceConfigError>| {
                    if let Err(error) = result {
                        eprintln!("cairn-compositor: touchpad {setting}: {error:?}");
                    }
                };
                apply("tap", device.config_tap_set_enabled(true));
                apply("drag", device.config_tap_set_drag_enabled(true));
                let methods = device.config_scroll_methods();
                if let Some(method) = [ScrollMethod::TwoFinger, ScrollMethod::Edge]
                    .into_iter().find(|m| methods.contains(m))
                {
                    apply("scroll", device.config_scroll_set_method(method));
                }
                // Conserva las zonas de botones que marca el portátil.
                if device.config_click_methods().contains(&ClickMethod::ButtonAreas) {
                    apply("buttons", device.config_click_set_method(ClickMethod::ButtonAreas));
                }
                if self.touchpad_off {
                    apply("disabled", device.config_send_events_set_mode(SendEventsMode::DISABLED));
                }
                self.touchpads.push(device);
            }
            InputEvent::DeviceRemoved { device } => self.touchpads.retain(|d| d != device),
            _ => {}
        }
    }

    /// Tecla Fn del panel táctil: lo apaga o lo enciende y dice cómo quedó.
    fn toggle_touchpad(&mut self) -> cairn_shell::hotkeys::Hotkey {
        use cairn_shell::hotkeys::Hotkey;
        self.touchpad_off = !self.touchpad_off;
        #[cfg(feature = "backend-drm")]
        {
            use smithay::reexports::input::SendEventsMode;
            let mode = if self.touchpad_off { SendEventsMode::DISABLED } else { SendEventsMode::ENABLED };
            for device in &mut self.touchpads {
                let _ = device.config_send_events_set_mode(mode);
            }
        }
        if self.touchpad_off { Hotkey::TouchpadOff } else { Hotkey::TouchpadOn }
    }

    /// Procesa un evento de entrada genérico (winit o libinput).
    pub fn handle_input_event<B: InputBackend>(&mut self, event: InputEvent<B>) {
        self.wake();
        self.lock_tick();
        self.lock.input();
        self.last_use = std::time::Instant::now();
        if let InputEvent::SwitchToggle { event } = &event {
            if event.switch() == Some(Switch::Lid) {
                self.power.lid(event.state() == SwitchState::On);
            }
            return;
        }
        // Con la pantalla apagada, un clic o la rueda solo la encienden: no se
        // pulsa nada que no se ve. El teclado y el movimiento pasan.
        let woke = matches!(
            event,
            InputEvent::Keyboard { .. }
                | InputEvent::PointerMotion { .. }
                | InputEvent::PointerMotionAbsolute { .. }
                | InputEvent::PointerButton { .. }
                | InputEvent::PointerAxis { .. }
                | InputEvent::TouchDown { .. }
        ) && self.power.input();
        if woke && matches!(event, InputEvent::PointerButton { .. } | InputEvent::PointerAxis { .. }) {
            return;
        }
        // Bloqueada, la tecla que enciende la pantalla solo la enciende: si no,
        // se colaría en la contraseña.
        if woke && self.lock.active {
            return;
        }
        if self.lock.active && !matches!(event, InputEvent::Keyboard { .. }) { return; }
        match event {
            InputEvent::Keyboard { event } => self.on_keyboard_key::<B>(event),
            InputEvent::PointerMotion { event } => self.on_pointer_motion::<B>(event),
            InputEvent::PointerMotionAbsolute { event } => {
                self.on_pointer_motion_absolute::<B>(event)
            }
            InputEvent::PointerButton { event } => self.on_pointer_button::<B>(event),
            InputEvent::PointerAxis { event } => self.on_pointer_axis::<B>(event),
            InputEvent::GestureSwipeBegin { event } => {
                self.power.input();
                self.swipe = (event.fingers() == 3).then_some((0.0, 0.0));
            }
            InputEvent::GestureSwipeUpdate { event } => {
                self.power.input();
                if let Some((x, y)) = &mut self.swipe {
                    *x += event.delta_x();
                    *y += event.delta_y();
                }
            }
            InputEvent::GestureSwipeEnd { event } => {
                // Arriba: vista de ventanas; abajo: la cierra.
                if let Some((x, y)) = self.swipe.take() {
                    if overview_swipe(x, y, event.cancelled()) {
                        cairn_shell::hotkeys::send(cairn_shell::hotkeys::Hotkey::Windows);
                    } else if overview_swipe(x, -y, event.cancelled()) {
                        cairn_shell::hotkeys::send(cairn_shell::hotkeys::Hotkey::WindowsClose);
                    }
                }
            }
            _ => {}
        }
    }

    fn on_keyboard_key<B: InputBackend>(&mut self, event: B::KeyboardKeyEvent) {
        let serial = SERIAL_COUNTER.next_serial();
        let time = Event::time_msec(&event);
        let key_code = event.key_code();
        let key_state = event.state();

        if key_code.raw() == super::console::GUIDE_KEY {
            self.guide_pressed(key_state == smithay::backend::input::KeyState::Pressed);
            return;
        }

        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };

        let mut quit_requested = false;
        let mut lock_requested = false;
        let mut screenshot = false;
        let mut snip = false;
        let mut next_keyboard = false;
        let mut find_apps = false;
        let mut power_key = false;
        let mut hotkey = None;
        let mut toggle_touchpad = false;
        let mut sleep_key = false;
        let allow_vt_switch = self.allow_vt_switch;
        let mut requested_vt = None;
        let mut workspace_action = None;
        let mut display_move = None;
        let mut tab_step = None;

        keyboard.input::<(), _>(
            self,
            key_code,
            key_state,
            serial,
            time,
            |_state, modifiers, handle| {
                let sym = handle.modified_sym();
                if _state.lock.active {
                    if key_state == smithay::backend::input::KeyState::Pressed { _state.lock.key(sym, modifiers.ctrl); }
                    return FilterResult::Intercept(());
                }
                // Super + Mayús + S: recorte (zona, ventana o pantalla completa).
                if modifiers.logo && modifiers.shift && matches!(handle.raw_latin_sym_or_raw_current_sym().unwrap_or(sym), Keysym::s | Keysym::S) {
                    if key_state == smithay::backend::input::KeyState::Pressed { snip = true; }
                    return FilterResult::Intercept(());
                }
                if modifiers.logo && matches!(handle.raw_latin_sym_or_raw_current_sym().unwrap_or(sym), Keysym::l | Keysym::L) {
                    if key_state == smithay::backend::input::KeyState::Pressed { lock_requested = true; }
                    return FilterResult::Intercept(());
                }
                if allow_vt_switch
                    && modifiers.ctrl
                    && modifiers.alt
                    && key_state == smithay::backend::input::KeyState::Pressed
                {
                    use smithay::input::keyboard::keysyms::{
                        KEY_XF86Switch_VT_1 as KEY_XF86_SWITCH_VT_FIRST,
                        KEY_XF86Switch_VT_12 as KEY_XF86_SWITCH_VT_LAST,
                    };
                    let raw = sym.raw();
                    let number =
                        if (KEY_XF86_SWITCH_VT_FIRST..=KEY_XF86_SWITCH_VT_LAST).contains(&raw) {
                            Some(raw - KEY_XF86_SWITCH_VT_FIRST + 1)
                        } else if (Keysym::F1.raw()..=Keysym::F12.raw()).contains(&raw) {
                            Some(raw - Keysym::F1.raw() + 1)
                        } else {
                            None
                        };
                    if let Some(number) = number {
                        requested_vt = Some(number as i32);
                        return FilterResult::Intercept(());
                    }
                }
                // Teclas de volumen, brillo, multimedia y Fn: no llegan a las apps.
                if let Some(action) = special_key(sym) {
                    if key_state == smithay::backend::input::KeyState::Pressed {
                        match action {
                            Special::Desktop(key) => hotkey = Some(key),
                            Special::Touchpad => toggle_touchpad = true,
                            Special::Sleep => sleep_key = true,
                            Special::Screenshot => screenshot = true,
                        }
                    }
                    return FilterResult::Intercept(());
                }
                if sym == Keysym::XF86_PowerOff {
                    power_key = key_state == smithay::backend::input::KeyState::Pressed;
                    return FilterResult::Intercept(());
                }
                if modifiers.ctrl
                    && modifiers.alt
                    && key_state == smithay::backend::input::KeyState::Pressed
                    && (sym == Keysym::Left || sym == Keysym::Right)
                {
                    workspace_action =
                        Some((if sym == Keysym::Left { -1 } else { 1 }, modifiers.shift));
                    return FilterResult::Intercept(());
                }
                // Selector de ventanas: soltar Alt/Super elige, Esc cancela.
                if _state.switching {
                    if !modifiers.alt && !modifiers.logo {
                        _state.switching = false;
                        hotkey = Some(cairn_shell::hotkeys::Hotkey::WindowCommit);
                        return FilterResult::Forward;
                    }
                    if sym == Keysym::Escape {
                        if key_state == smithay::backend::input::KeyState::Pressed {
                            _state.switching = false;
                            hotkey = Some(cairn_shell::hotkeys::Hotkey::WindowCancel);
                        }
                        return FilterResult::Intercept(());
                    }
                }
                // Ctrl+Tab / Ctrl+Mayús+Tab y Ctrl+AvPág / RePág: pestañas de la ventana.
                if modifiers.ctrl
                    && !modifiers.alt
                    && !modifiers.logo
                    && matches!(sym, Keysym::Tab | Keysym::ISO_Left_Tab | Keysym::Page_Down | Keysym::Page_Up)
                    && _state.space.elements().next_back().is_some_and(|w| _state.tab_count(w) > 1)
                {
                    if key_state == smithay::backend::input::KeyState::Pressed {
                        tab_step = Some(!(modifiers.shift && sym != Keysym::Page_Down) && sym != Keysym::Page_Up);
                    }
                    return FilterResult::Intercept(());
                }
                if (modifiers.alt || modifiers.logo)
                    && matches!(sym, Keysym::Tab | Keysym::ISO_Left_Tab)
                {
                    if key_state == smithay::backend::input::KeyState::Pressed {
                        _state.switching = true;
                        hotkey = Some(if modifiers.shift {
                            cairn_shell::hotkeys::Hotkey::WindowPrevious
                        } else {
                            cairn_shell::hotkeys::Hotkey::WindowNext
                        });
                    }
                    return FilterResult::Intercept(());
                }
                if modifiers.logo && sym == Keysym::Up {
                    if key_state == smithay::backend::input::KeyState::Pressed {
                        // Super + ↑: ventanas; con Mayús, el panel de escritorios.
                        hotkey = Some(if modifiers.shift {
                            cairn_shell::hotkeys::Hotkey::Overview
                        } else {
                            cairn_shell::hotkeys::Hotkey::Windows
                        });
                    }
                    return FilterResult::Intercept(());
                }
                if modifiers.logo && key_state == smithay::backend::input::KeyState::Pressed {
                    if sym == Keysym::space {
                        // Con Mayús cambia el teclado; sin ella, el buscador.
                        if modifiers.shift {
                            next_keyboard = true;
                        } else {
                            find_apps = true;
                        }
                        return FilterResult::Intercept(());
                    }
                    // Con un teclado no latino la tecla sigue siendo la misma.
                    let latin = handle.raw_latin_sym_or_raw_current_sym().unwrap_or(sym);
                    if latin == Keysym::q || latin == Keysym::Q {
                        quit_requested = true;
                        return FilterResult::Intercept(());
                    }
                    // Super + P: cambia cómo se usan las pantallas, como la tecla Fn.
                    if latin == Keysym::p || latin == Keysym::P {
                        hotkey = Some(cairn_shell::hotkeys::Hotkey::Displays);
                        return FilterResult::Intercept(());
                    }
                    // Super + F: otra vista del medidor de juegos.
                    if latin == Keysym::f || latin == Keysym::F {
                        hotkey = Some(cairn_shell::hotkeys::Hotkey::GameMeter);
                        return FilterResult::Intercept(());
                    }
                    // Super + G: el modo consola, como el botón central del mando.
                    if latin == Keysym::g || latin == Keysym::G {
                        hotkey = Some(cairn_shell::hotkeys::Hotkey::Console);
                        return FilterResult::Intercept(());
                    }
                    // Super + V: historial del portapapeles (Ctrl + Mayús + V pega en las terminales).
                    if latin == Keysym::v || latin == Keysym::V {
                        hotkey = Some(cairn_shell::hotkeys::Hotkey::Clipboard);
                        return FilterResult::Intercept(());
                    }
                    // Super + Mayús + ← / →: la ventana pasa a la otra pantalla.
                    if modifiers.shift && (sym == Keysym::Left || sym == Keysym::Right) {
                        display_move = Some(if sym == Keysym::Left { -1 } else { 1 });
                        return FilterResult::Intercept(());
                    }
                }
                FilterResult::Forward
            },
        );

        if lock_requested { self.lock_session(); return; }
        if screenshot { self.request_screenshot(); }
        if snip { self.request_snip(); }
        self.requested_vt = requested_vt.or(self.requested_vt);
        if let Some((direction, move_window)) = workspace_action {
            if move_window {
                self.move_focused_to_adjacent_workspace(direction);
            } else {
                let target = self.workspaces.adjacent(direction);
                self.switch_workspace(&target);
            }
        }
        if let Some(forward) = tab_step {
            self.step_tab(forward);
        }
        if let Some(direction) = display_move {
            self.move_focused_to_display(direction);
        }
        if next_keyboard {
            self.next_keyboard();
        }
        if power_key {
            self.power.power_key();
        }
        if toggle_touchpad {
            hotkey = Some(self.toggle_touchpad());
        }
        if let Some(key) = hotkey {
            let sent = cairn_shell::hotkeys::send(key);
            eprintln!("{{\"input\":\"hotkey\",\"key\":\"{}\",\"sent\":{sent}}}", key.name());
        }
        if sleep_key {
            self.power.suspend();
        }
        if find_apps {
            // El escritorio vigila esa carpeta y abre o cierra el buscador.
            let asked = cairn_shell::launcher::request_path().is_some_and(|path| std::fs::write(path, "").is_ok());
            eprintln!("{{\"input\":\"find-apps\",\"sent\":{asked}}}");
        }
        if quit_requested {
            self.restore_tick(true);
            self.shutdown_requested = true;
            self.loop_signal.stop();
        }
    }

    fn on_pointer_motion<B: InputBackend>(&mut self, event: B::PointerMotionEvent) {
        let delta = event.delta();
        // El puntero pasa de una pantalla a otra por el borde que comparten.
        let target = self.clamp_pointer(self.pointer_location + delta);
        self.pointer_moved(target, delta, event.delta_unaccel(), Event::time(&event));
    }

    fn on_pointer_motion_absolute<B: InputBackend>(
        &mut self,
        event: B::PointerMotionAbsoluteEvent,
    ) {
        // Una tableta recorre todo el escritorio, con todas sus pantallas.
        let bounds = self.desktop_bounds();
        let pos = event.position_transformed(bounds.size) + bounds.loc.to_f64();
        let target = self.clamp_pointer(pos);
        let delta = target - self.last_absolute.replace(target).unwrap_or(self.pointer_location);
        self.pointer_moved(target, delta, delta, Event::time(&event));
    }

    /// Lo que hay bajo el puntero: el borde de una ventana (para redimensionar) o la
    /// superficie de un programa.
    pub fn pointer_target(&self) -> (Option<super::resize::Edges>, Option<(WlSurface, Point<f64, Logical>)>) {
        if self.resize.is_some() {
            return (None, None);
        }
        let edge = if self.pointer_held()
            || self.pointer_over_top_layer()
            || self.seat.get_pointer().is_some_and(|p| p.is_grabbed())
        {
            None
        } else {
            self.resize_edge_at(self.pointer_location).map(|(_, edges)| edges)
        };
        let under = if edge.is_some() { None } else { self.surface_under_pointer() };
        (edge, under)
    }

    pub fn dispatch_pointer_motion(&mut self, time: u32) {
        let serial = SERIAL_COUNTER.next_serial();
        self.update_drag();
        let resizing = self.update_resize();
        self.update_decoration_hover();
        // Borde de una ventana: cursor de redimensionar y sin foco de cliente.
        let (edge, under) = self.pointer_target();
        if let Some(edges) = edge {
            self.cursor_status = smithay::input::pointer::CursorImageStatus::Named(edges.cursor());
        } else if under.is_none() && !resizing {
            // Fuera de los clientes (marcos del compositor): la flecha del tema.
            self.cursor_status = smithay::input::pointer::CursorImageStatus::default_named();
        }
        if let Some(pointer) = self.seat.get_pointer() {
            pointer.motion(
                self,
                under,
                &MotionEvent {
                    location: self.pointer_location,
                    serial,
                    time,
                },
            );
            pointer.frame(self);
        }
    }

    fn on_pointer_button<B: InputBackend>(&mut self, event: B::PointerButtonEvent) {
        // Una capa puede cambiar su región de entrada sin mover el ratón
        // (por ejemplo al cerrar un menú). Actualiza el destino antes del clic.
        self.dispatch_pointer_motion(Event::time_msec(&event));
        let serial = SERIAL_COUNTER.next_serial();
        let button = event.button_code();
        let button_state = event.state();

        if button_state == ButtonState::Pressed && self.pointer_over_top_layer() {
            self.desktop_was_used();
        }
        if button_state == ButtonState::Released && button == BTN_LEFT {
            self.end_drag();
            self.end_resize();
        }
        if button_state == ButtonState::Pressed
            && button == BTN_LEFT
            && !self.seat.get_pointer().is_some_and(|p| p.is_grabbed())
            && !self.pointer_over_top_layer()
            && let Some((window, edges)) = self.resize_edge_at(self.pointer_location)
        {
            self.person_chose(&window);
            self.focus_window(&window, serial);
            self.start_resize(window, edges);
        } else if button_state == ButtonState::Pressed
            && !self.pointer_over_top_layer()
            && let Some((window, hit)) = self.window_under(self.pointer_location)
        {
            self.person_chose(&window);
            match hit {
                Some(hit) if button == BTN_LEFT => self.decoration_press(window, hit, serial),
                _ => self.focus_window(&window, serial),
            }
        } else if button_state == ButtonState::Pressed && !self.pointer_over_top_layer() {
            self.stage_clicked();
        }

        if let Some(pointer) = self.seat.get_pointer() {
            pointer.button(
                self,
                &ButtonEvent {
                    button,
                    state: button_state,
                    serial,
                    time: Event::time_msec(&event),
                },
            );
            pointer.frame(self);
        }
    }

    fn on_pointer_axis<B: InputBackend>(&mut self, event: B::PointerAxisEvent) {
        // Solo si bajo el puntero hay otra superficie (una ventana se movió o
        // se cerró sin mover el ratón). Mandar siempre un movimiento añadía un
        // cuadro vacío justo antes de cada desplazamiento, separado por
        // microsegundos: Chromium calculaba con él una velocidad enorme y, al
        // soltar los dedos, la inercia llevaba la página al principio o al final.
        let under = self.surface_under_pointer().map(|(surface, _)| surface);
        let focus = self.seat.get_pointer().and_then(|p| p.current_focus());
        if under != focus {
            self.dispatch_pointer_motion(Event::time_msec(&event));
        }
        let source = event.source();
        let mut frame = AxisFrame::new(Event::time_msec(&event)).source(source);
        let mut any = false;
        for (i, axis) in [Axis::Horizontal, Axis::Vertical].into_iter().enumerate() {
            let amount = event.amount(axis);
            // Al levantar los dedos libinput manda 0: como wlroots, solo se avisa
            // de la parada, y solo en el eje que se estaba moviendo.
            if axis_stops(source, amount) {
                if std::mem::take(&mut self.finger_scroll[i]) {
                    frame = frame.stop(axis);
                    any = true;
                }
                continue;
            }
            if let Some(amount) = amount {
                frame = frame.value(axis, amount);
                any = true;
                if source == AxisSource::Finger && amount != 0.0 {
                    self.finger_scroll[i] = true;
                }
            }
            if let Some(v120) = event.amount_v120(axis) {
                frame = frame.v120(axis, v120 as i32);
            }
        }
        if !any {
            return;
        }
        if let Some(pointer) = self.seat.get_pointer() {
            pointer.axis(self, frame);
            pointer.frame(self);
        }
    }
}

/// Fin de un desplazamiento con los dedos en ese eje.
fn axis_stops(source: AxisSource, amount: Option<f64>) -> bool {
    source == AxisSource::Finger && amount == Some(0.0)
}

/// Rechaza desplazamientos cortos, diagonales y gestos cancelados por libinput.
fn overview_swipe(x: f64, y: f64, cancelled: bool) -> bool {
    !cancelled && y < -60.0 && -y > x.abs() * 1.5
}

#[cfg(test)]
mod tests {
    use super::{axis_stops, overview_swipe};
    use smithay::backend::input::AxisSource;

    #[test]
    fn levantar_los_dedos_solo_para_el_desplazamiento() {
        assert!(axis_stops(AxisSource::Finger, Some(0.0)));
        assert!(!axis_stops(AxisSource::Finger, Some(3.5)));
        assert!(!axis_stops(AxisSource::Finger, None), "un eje que no se movió no se para");
        assert!(!axis_stops(AxisSource::Wheel, Some(0.0)));
    }

    #[test]
    fn solo_el_deslizamiento_vertical_completo_abre_el_panel() {
        assert!(overview_swipe(5.0, -90.0, false));
        assert!(!overview_swipe(5.0, -90.0, true));
        assert!(!overview_swipe(0.0, -20.0, false));
        assert!(!overview_swipe(100.0, -90.0, false));
        assert!(!overview_swipe(0.0, 90.0, false));
    }
}
