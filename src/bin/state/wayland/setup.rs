use crate::render::Backend;

use wayland_client::Connection;
use wayland_client::Dispatch;
use wayland_client::Proxy;
use wayland_client::QueueHandle;

use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_display::WlDisplay;
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_surface::WlSurface;

use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::ZwlrLayerShellV1;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::ZwlrLayerSurfaceV1;

use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_manager_v2::ZwpTabletManagerV2;

use log::Level;
use log::log;

use super::State;
use super::WaylandState;

#[derive(Default)]
pub struct SetupWaylandState {
    force_backend: Option<Backend>,

    compositor: Option<WlCompositor>,
    surface: Option<WlSurface>,
    seat: Option<WlSeat>,

    layer_shell: Option<ZwlrLayerShellV1>,
    layer_surface: Option<ZwlrLayerSurfaceV1>,

    cursor_shape_manager: Option<WpCursorShapeManagerV1>,
    tablet_manager: Option<ZwpTabletManagerV2>,
}

impl SetupWaylandState {
    pub fn new(force_backend: Option<Backend>) -> Self {
        Self {
            force_backend,
            ..Default::default()
        }
    }

    pub fn into_wayland_state(
        self,
        connection: Connection,
        qhandle: QueueHandle<State>,
        display: WlDisplay,
    ) -> WaylandState {
        WaylandState {
            connection,
            qhandle,
            display,
            compositor: self.compositor.unwrap(),
            surface: self.surface.unwrap(),
            seat: self.seat.unwrap(),
            layer_shell: self.layer_shell.unwrap(),
            layer_surface: self.layer_surface.unwrap(),
            cursor_shape_manager: self.cursor_shape_manager.unwrap(),
            tablet_manager: self.tablet_manager.unwrap(),
            frame_pending: false,
        }
    }
}

impl Dispatch<WlRegistry, QueueHandle<State>> for SetupWaylandState {
    fn event(
        setup_state: &mut Self,
        registry: &WlRegistry,
        event: <WlRegistry as Proxy>::Event,
        state_qhandle: &QueueHandle<State>,
        _conn: &Connection,
        _qhandle: &QueueHandle<Self>,
    ) {
        log!(target: "chameleos::wayland", Level::Info, "WlRegistry: {:?}", event);

        use wayland_client::protocol::wl_registry::Event;
        match event {
            Event::Global {
                name,
                interface,
                version: _, // TODO should maybe use?
            } => match interface.as_str() {
                "wl_compositor" => {
                    let compositor =
                        registry.bind::<WlCompositor, _, _>(name, 5, state_qhandle, ());
                    let surface = compositor.create_surface(state_qhandle, ());

                    setup_state.compositor = Some(compositor);
                    setup_state.surface = Some(surface);
                }
                "wl_seat" => {
                    let seat = registry.bind::<WlSeat, _, _>(name, 9, state_qhandle, ());
                    setup_state.seat = Some(seat);
                }
                "zwlr_layer_shell_v1" => {
                    let wl_surface = setup_state.surface.as_ref().unwrap();

                    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
                    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::Anchor;
                    use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;

                    let layer_shell =
                        registry.bind::<ZwlrLayerShellV1, _, _>(name, 4, state_qhandle, ());
                    let layer_surface = layer_shell.get_layer_surface(
                        wl_surface,
                        None, // TODO this sets the monitor we should spawn on
                        Layer::Overlay,
                        "chameleos".to_string(),
                        state_qhandle,
                        setup_state.force_backend,
                    );

                    layer_surface.set_anchor(Anchor::all());
                    layer_surface.set_keyboard_interactivity(KeyboardInteractivity::None);
                    layer_surface.set_exclusive_zone(-1);

                    setup_state.layer_shell = Some(layer_shell);
                    setup_state.layer_surface = Some(layer_surface);
                }
                "wp_cursor_shape_manager_v1" => {
                    let cursor_shape_manager =
                        registry.bind::<WpCursorShapeManagerV1, _, _>(name, 1, state_qhandle, ());
                    setup_state.cursor_shape_manager = Some(cursor_shape_manager);
                }
                "zwp_tablet_manager_v2" => {
                    let tablet_manager =
                        registry.bind::<ZwpTabletManagerV2, _, _>(name, 1, state_qhandle, ());
                    setup_state.tablet_manager = Some(tablet_manager);
                }
                _ => {}
            },
            Event::GlobalRemove { name: _ } => {}
            _ => {}
        }
    }
}
