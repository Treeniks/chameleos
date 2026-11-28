use std::collections::HashMap;

use wayland_backend::client::ObjectId;

use wayland_client::Connection;
use wayland_client::Dispatch;
use wayland_client::Proxy;
use wayland_client::QueueHandle;
use wayland_client::WEnum;
use wayland_client::delegate_dispatch;

use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::WpCursorShapeDeviceV1;

use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_manager_v2::ZwpTabletManagerV2;
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_pad_v2::ZwpTabletPadV2;
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_seat_v2::ZwpTabletSeatV2;
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_tool_v2::ZwpTabletToolV2;
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_v2::ZwpTabletV2;

use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_seat_v2::EVT_PAD_ADDED_OPCODE;
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_seat_v2::EVT_TABLET_ADDED_OPCODE;
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_seat_v2::EVT_TOOL_ADDED_OPCODE;

use log::Level;
use log::log;

use super::State;
use super::delegate_log;

#[derive(Default)]
pub struct TabletState {
    event_sequence: EventSequence,

    tablet_seat: Option<ZwpTabletSeatV2>,
    tablet_cursor_shape_devices: HashMap<ObjectId, WpCursorShapeDeviceV1>,

    pos: Option<(f64, f64)>,
    pen_held: bool,
    button_held: bool,
    erased_something: bool,
}

impl TabletState {
    pub fn set_tablet_seat(&mut self, tablet_seat: ZwpTabletSeatV2) {
        self.tablet_seat = Some(tablet_seat);
    }

    fn update_state(&mut self, sequence: EventSequence) {
        if let Some(new_pos) = sequence.motion {
            self.pos = Some(new_pos);
        }

        if sequence.pen_pressed {
            self.pen_held = true;
        }
        if sequence.pen_released {
            self.pen_held = false;
        }

        if sequence.button_pressed {
            self.button_held = true;
        }
        if sequence.button_released {
            self.button_held = false;
        }
    }
}

impl Dispatch<ZwpTabletSeatV2, (), State> for TabletState {
    fn event(
        state: &mut State,
        _tablet_seat: &ZwpTabletSeatV2,
        event: <ZwpTabletSeatV2 as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        qhandle: &QueueHandle<State>,
    ) {
        log!(target: "chameleos::wayland", Level::Info, "ZwpTabletSeatV2: {:?}", event);

        use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_seat_v2::Event;
        match event {
            Event::TabletAdded { id: _ } => {}
            Event::ToolAdded { id } => {
                let cursor_shape_device =
                    state
                        .wayland
                        .cursor_shape_manager
                        .get_tablet_tool_v2(&id, qhandle, ());
                state
                    .tablet
                    .tablet_cursor_shape_devices
                    .insert(id.id(), cursor_shape_device);
            }
            Event::PadAdded { id: _ } => {}
            _ => {}
        }
    }

    wayland_client::event_created_child!(State, ZwpTabletSeatV2, [
        EVT_TABLET_ADDED_OPCODE => (ZwpTabletV2, ()),
        EVT_TOOL_ADDED_OPCODE => (ZwpTabletToolV2, ()),
        EVT_PAD_ADDED_OPCODE => (ZwpTabletPadV2, ()),
    ]);
}
delegate_dispatch!(State: [ZwpTabletSeatV2: ()] => TabletState);

impl Dispatch<ZwpTabletToolV2, (), State> for TabletState {
    fn event(
        state: &mut State,
        tablet_tool: &ZwpTabletToolV2,
        event: <ZwpTabletToolV2 as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qhandle: &QueueHandle<State>,
    ) {
        log!(target: "chameleos::wayland", Level::Debug, "ZwpTabletToolV2: {:?}", event);

        let tablet = &mut state.tablet;
        let draw = &mut state.draw;
        let wayland_state = &state.wayland;

        // TODO this is very similar to MouseState
        if let Some(sequence) = tablet.event_sequence.dispatch(event) {
            tablet.update_state(sequence);

            if let Some(device) = tablet.tablet_cursor_shape_devices.get(&tablet_tool.id())
                && let Some(serial) = sequence.enter_serial
            {
                device.set_shape(serial, Shape::Crosshair);
            }

            if tablet.pen_held
                && let Some(pos) = sequence.motion.or(tablet.pos)
            {
                if tablet.button_held {
                    tablet.erased_something |= draw.erase(wayland_state, pos);
                } else {
                    draw.add_point_to_line(wayland_state, pos);
                }
            }

            if ((sequence.pen_released && !tablet.button_held)
                || (tablet.pen_held && sequence.button_pressed))
                && draw.cut_line()
            {
                draw.commit_undoredo();
            }

            if tablet.erased_something && (sequence.pen_released || sequence.button_released) {
                draw.commit_undoredo();
                tablet.erased_something = false;
            }
        }
    }
}
delegate_dispatch!(State: [ZwpTabletToolV2: ()] => TabletState);

delegate_log!(ZwpTabletManagerV2);
delegate_log!(ZwpTabletV2);
delegate_log!(ZwpTabletPadV2);

#[derive(Default, Clone, Copy)]
struct EventSequence {
    motion: Option<(f64, f64)>,

    pen_pressed: bool,
    pen_released: bool,

    button_pressed: bool,
    button_released: bool,

    enter_serial: Option<u32>,
}

impl EventSequence {
    fn dispatch(&mut self, event: <ZwpTabletToolV2 as Proxy>::Event) -> Option<Self> {
        use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_tool_v2::Event;
        match event {
            Event::ProximityIn {
                serial,
                tablet: _,
                surface: _,
            } => {
                self.enter_serial = Some(serial);
                None
            }
            Event::Down { serial: _ } => {
                self.pen_pressed = true;
                None
            }
            Event::Up => {
                self.pen_released = true;
                None
            }
            Event::Motion { x, y } => {
                self.motion = Some((x, y));
                None
            }
            Event::Button {
                serial: _,
                button,
                state: button_state,
            } => {
                use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_tool_v2::ButtonState;
                if button == 331 {
                    match button_state {
                        WEnum::Value(ButtonState::Released) => self.button_released = true,
                        WEnum::Value(ButtonState::Pressed) => self.button_pressed = true,
                        _ => {}
                    }
                }
                None
            }
            Event::Frame { time: _ } => {
                let mut tmp = Self::default();
                std::mem::swap(self, &mut tmp);
                Some(tmp)
            }
            Event::Pressure { pressure: _ } => {
                // TODO maybe support pressure sensitivity down the line
                None
            }
            _ => None,
        }
    }
}
