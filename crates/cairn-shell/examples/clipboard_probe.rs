//! Lee los tipos ofrecidos y verifica la entrega de PNG sin cambiar el foco.
use std::{os::fd::AsFd, io::Read};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop, protocol::{wl_registry, wl_seat}};
use wayland_protocols_wlr::data_control::v1::client::{zwlr_data_control_manager_v1 as manager, zwlr_data_control_device_v1 as device, zwlr_data_control_offer_v1 as offer};

#[derive(Default)]
struct Probe { manager: Option<manager::ZwlrDataControlManagerV1>, seat: Option<wl_seat::WlSeat>, png_offer: Option<offer::ZwlrDataControlOfferV1>, selected: Option<offer::ZwlrDataControlOfferV1> }
impl Dispatch<wl_registry::WlRegistry, ()> for Probe {
    fn event(s: &mut Self, r: &wl_registry::WlRegistry, e: wl_registry::Event, _: &(), _: &Connection, q: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = e {
            match interface.as_str() {
                "zwlr_data_control_manager_v1" => s.manager = Some(r.bind(name, version.min(2), q, ())),
                "wl_seat" => s.seat = Some(r.bind(name, version.min(7), q, ())),
                _ => {}
            }
        }
    }
}
impl Dispatch<device::ZwlrDataControlDeviceV1, ()> for Probe {
    fn event(s: &mut Self, _: &device::ZwlrDataControlDeviceV1, e: device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let device::Event::Selection { id } = e { println!("selection_present={}", id.is_some()); s.selected = id; }
    }
    wayland_client::event_created_child!(Probe, device::ZwlrDataControlDeviceV1, [0 => (offer::ZwlrDataControlOfferV1, ())]);
}
impl Dispatch<offer::ZwlrDataControlOfferV1, ()> for Probe {
    fn event(s: &mut Self, o: &offer::ZwlrDataControlOfferV1, e: offer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let offer::Event::Offer { mime_type } = e {
            println!("mime={mime_type}");
            if mime_type == "image/png" {
                s.png_offer = Some(o.clone());
            }
        }
    }
}
delegate_noop!(Probe: ignore wl_seat::WlSeat);
delegate_noop!(Probe: ignore manager::ZwlrDataControlManagerV1);
fn main() {
    let connection = Connection::connect_to_env().unwrap();
    let mut queue = connection.new_event_queue();
    let q = queue.handle();
    connection.display().get_registry(&q, ());
    let mut state = Probe::default();
    queue.roundtrip(&mut state).unwrap();
    let _device = state.manager.as_ref().expect("sin data-control").get_data_device(state.seat.as_ref().unwrap(), &q, ());
    queue.roundtrip(&mut state).unwrap();
    let offer = state.png_offer.expect("el portapapeles no ofrece PNG");
    assert_eq!(Some(&offer), state.selected.as_ref(), "PNG no pertenece a la selección actual");
    let (mut reader, writer) = std::io::pipe().unwrap();
    offer.receive("image/png".into(), writer.as_fd());
    connection.flush().unwrap();
    drop(writer);
    let mut data = Vec::new();
    reader.read_to_end(&mut data).unwrap();
    assert!(data.starts_with(b"\x89PNG\r\n\x1a\n"));
    println!("png_bytes={}", data.len());
}
