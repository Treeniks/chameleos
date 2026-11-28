mod setup;

mod mouse;
mod tablet;
pub use mouse::MouseState;
pub use tablet::TabletState;

use std::process::ExitCode;

use wayland_client::Connection;
use wayland_client::Dispatch;
use wayland_client::EventQueue;
use wayland_client::Proxy;
use wayland_client::QueueHandle;
use wayland_client::WEnum;
use wayland_client::delegate_dispatch;

use wayland_client::protocol::wl_callback::WlCallback;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_display::WlDisplay;
use wayland_client::protocol::wl_region::WlRegion;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_surface::WlSurface;

use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::WpCursorShapeDeviceV1;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;

use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::ZwlrLayerShellV1;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::ZwlrLayerSurfaceV1;

use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_manager_v2::ZwpTabletManagerV2;

use log::Level;
use log::log;

use crate::render::Backend;

use super::State;
use super::delegate_log;

#[allow(unused)]
pub struct WaylandState {
    /// This is required to be kept in order to prevent a SIGSEGV from wgpu on drop. We could
    /// alternatively make sure the [State] is dropped before the [Connection] in main, but this
    /// way [State] is more resilient.
    connection: Connection,
    qhandle: QueueHandle<State>,

    display: WlDisplay,
    compositor: WlCompositor,
    surface: WlSurface,
    seat: WlSeat,

    layer_shell: ZwlrLayerShellV1,
    layer_surface: ZwlrLayerSurfaceV1,

    cursor_shape_manager: WpCursorShapeManagerV1,
    tablet_manager: ZwpTabletManagerV2,

    frame_pending: bool,
}

impl WaylandState {
    pub fn setup(force_backend: Option<Backend>) -> (Self, Connection, EventQueue<State>) {
        let connection = Connection::connect_to_env().unwrap();
        let mut setup_queue = connection.new_event_queue();
        let event_queue = connection.new_event_queue();

        let display = connection.display();
        let _registry = display.get_registry(&setup_queue.handle(), event_queue.handle());

        let mut setup_wayland_state = setup::SetupWaylandState::new(force_backend);

        setup_queue.roundtrip(&mut setup_wayland_state).unwrap();

        let mut wayland_state = setup_wayland_state.into_wayland_state(
            connection.clone(),
            event_queue.handle(),
            display,
        );
        wayland_state.request_frame();

        (wayland_state, connection, event_queue)
    }

    pub fn request_frame(&mut self) {
        if !self.frame_pending {
            self.frame_pending = true;
            self.surface.frame(&self.qhandle, ());
            self.surface.commit();
        }
    }

    pub fn activate(&self) {
        self.surface.set_input_region(None);
        self.surface.commit();
    }

    pub fn deactivate(&self) {
        let empty_region = self.compositor.create_region(&self.qhandle, ());
        self.surface.set_input_region(Some(&empty_region));
        self.surface.commit();
    }

    pub fn surface(&self) -> &WlSurface {
        &self.surface
    }

    pub fn display(&self) -> &WlDisplay {
        &self.display
    }
}

impl Dispatch<WlCallback, (), State> for WaylandState {
    fn event(
        state: &mut State,
        _callback: &WlCallback,
        event: <WlCallback as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qhandle: &QueueHandle<State>,
    ) {
        log!(target: "chameleos::wayland", Level::Debug, "WlCallback: {:?}", event);

        use wayland_client::protocol::wl_callback::Event;
        match event {
            Event::Done { callback_data: _ } => {
                state.wayland.frame_pending = false;
                state.render();
            }
            _ => {}
        }
    }
}
delegate_dispatch!(State: [WlCallback: ()] => WaylandState);

delegate_log!(WlCompositor);
delegate_log!(WlSurface);
delegate_log!(WlRegion);

impl Dispatch<WlSeat, (), State> for WaylandState {
    fn event(
        state: &mut State,
        seat: &WlSeat,
        event: <WlSeat as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        qhandle: &QueueHandle<State>,
    ) {
        log!(target: "chameleos::wayland", Level::Info, "WlSeat: {:?}", event);

        use wayland_client::protocol::wl_seat::Capability;
        use wayland_client::protocol::wl_seat::Event;
        match event {
            Event::Capabilities { capabilities } => match capabilities {
                WEnum::Value(capabilities) => {
                    if capabilities.contains(Capability::Pointer) {
                        let pointer = seat.get_pointer(qhandle, ());
                        let device =
                            state
                                .wayland
                                .cursor_shape_manager
                                .get_pointer(&pointer, qhandle, ());
                        state.mouse.set_cursor_shape_device(device);
                    }
                }
                WEnum::Unknown(_) => {}
            },
            Event::Name { name: _ } => {
                let tablet_seat = state
                    .wayland
                    .tablet_manager
                    .get_tablet_seat(seat, qhandle, ());
                state.tablet.set_tablet_seat(tablet_seat);
            }
            _ => {}
        }
    }
}
delegate_dispatch!(State: [WlSeat: ()] => WaylandState);

delegate_log!(ZwlrLayerShellV1);
impl Dispatch<ZwlrLayerSurfaceV1, Option<Backend>, State> for WaylandState {
    fn event(
        state: &mut State,
        layer_surface: &ZwlrLayerSurfaceV1,
        event: <ZwlrLayerSurfaceV1 as Proxy>::Event,
        force_backend: &Option<Backend>,
        _conn: &Connection,
        _qhandle: &QueueHandle<State>,
    ) {
        log!(target: "chameleos::wayland", Level::Info, "LayerSurface: {:?}", event);

        use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Event;
        match event {
            Event::Configure {
                serial,
                width,
                height,
            } => {
                layer_surface.ack_configure(serial);
                state.configure(width, height, *force_backend);
            }
            Event::Closed => {
                eprintln!("layer surface closed");
                state.request_exit(ExitCode::FAILURE);
            }
            _ => {}
        }
    }
}
delegate_dispatch!(State: [ZwlrLayerSurfaceV1: Option<Backend>] => WaylandState);

delegate_log!(WpCursorShapeManagerV1);
delegate_log!(WpCursorShapeDeviceV1);
