//! Comprueba el estado que reciben el dock y las islas por foreign-toplevel.
use wayland_client::{Connection, Dispatch, QueueHandle, protocol::wl_registry};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{zwlr_foreign_toplevel_manager_v1 as manager, zwlr_foreign_toplevel_handle_v1 as handle};

#[derive(Default)]
struct Probe { windows: Vec<Window> }
struct Window { handle: handle::ZwlrForeignToplevelHandleV1, title: String, flags: Vec<u32> }
impl Dispatch<wl_registry::WlRegistry, ()> for Probe {
    fn event(_: &mut Self, r: &wl_registry::WlRegistry, e: wl_registry::Event, _: &(), _: &Connection, q: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = e
            && interface == "zwlr_foreign_toplevel_manager_v1"
        { r.bind::<manager::ZwlrForeignToplevelManagerV1, _, _>(name, version.min(3), q, ()); }
    }
}
impl Dispatch<manager::ZwlrForeignToplevelManagerV1, ()> for Probe {
    fn event(s: &mut Self, _: &manager::ZwlrForeignToplevelManagerV1, e: manager::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let manager::Event::Toplevel { toplevel } = e { s.windows.push(Window { handle: toplevel, title: String::new(), flags: Vec::new() }); }
    }
    wayland_client::event_created_child!(Probe, manager::ZwlrForeignToplevelManagerV1, [0 => (handle::ZwlrForeignToplevelHandleV1, ())]);
}
impl Dispatch<handle::ZwlrForeignToplevelHandleV1, ()> for Probe {
    fn event(s: &mut Self, h: &handle::ZwlrForeignToplevelHandleV1, e: handle::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(window) = s.windows.iter_mut().find(|w| w.handle == *h) else { return };
        match e {
            handle::Event::Title { title } => window.title = title,
            handle::Event::State { state } => window.flags = state.chunks_exact(4).map(|v| u32::from_ne_bytes(v.try_into().unwrap())).collect(),
            handle::Event::Closed => s.windows.retain(|w| w.handle != *h),
            _ => {}
        }
    }
}
fn main() {
    let connection = Connection::connect_to_env().unwrap();
    let mut queue = connection.new_event_queue();
    connection.display().get_registry(&queue.handle(), ());
    let mut state = Probe::default();
    queue.roundtrip(&mut state).unwrap();
    queue.roundtrip(&mut state).unwrap();
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let [action, title] = args.as_slice() {
        let window = state.windows.iter().find(|w| &w.title == title).expect("ventana no encontrada");
        match action.as_str() {
            "--maximize" => window.handle.set_maximized(),
            "--close" => window.handle.close(),
            "--restore" => window.handle.unset_maximized(),
            _ => panic!("acción desconocida"),
        }
        queue.roundtrip(&mut state).unwrap();
    }
    let rows: Vec<_> = state.windows.iter().map(|w| serde_json::json!({
        "title": w.title, "maximized": w.flags.contains(&0), "active": w.flags.contains(&2),
    })).collect();
    println!("{}", serde_json::to_string(&rows).unwrap());
}
