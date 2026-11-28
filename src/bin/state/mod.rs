#![allow(clippy::single_match)]

mod draw;
mod wayland;

use wayland_client::Connection;
use wayland_client::Dispatch;
use wayland_client::EventQueue;
use wayland_client::Proxy;
use wayland_client::QueueHandle;

use wayland_client::protocol::wl_callback::WlCallback;

use log::Level;
use log::log;

use crate::render::Backend;
use crate::render::WgpuState;

macro_rules! delegate_log {
    ($proxy:ty) => {
        impl Dispatch<$proxy, ()> for State {
            fn event(
                _state: &mut Self,
                _proxy: &$proxy,
                event: <$proxy as Proxy>::Event,
                _data: &(),
                _conn: &Connection,
                _qhandle: &QueueHandle<Self>,
            ) {
                log!(
                    target: "chameleos::wayland",
                    Level::Info,
                    "{}: {:?}",
                    std::any::type_name::<$proxy>(),
                    event,
                );
            }
        }
    };
}
use delegate_log;

pub struct State {
    active: bool,
    hidden: bool,

    wayland: wayland::WaylandState,
    draw: draw::DrawState,

    mouse: wayland::MouseState,
    tablet: wayland::TabletState,

    wgpu: Option<WgpuState>,
}

impl State {
    pub fn setup(cli: crate::Cli) -> (Self, Connection, EventQueue<Self>) {
        let (wayland_state, connection, event_queue) =
            wayland::WaylandState::setup(cli.force_backend);

        let state = Self {
            active: false,
            hidden: false,
            wayland: wayland_state,
            draw: draw::DrawState::new(cli.stroke_width, cli.stroke_color),
            mouse: wayland::MouseState::default(),
            tablet: wayland::TabletState::default(),
            wgpu: None,
        };

        (state, connection, event_queue)
    }

    pub fn toggle_input(&mut self) {
        if self.active {
            self.deactivate();
        } else {
            self.activate();
        }
    }

    pub fn activate(&mut self) {
        // reset to full region
        log!(target: "chameleos::general", Level::Info, "activate");

        if self.hidden {
            self.unhide();
        }
        self.wayland.activate();
        self.active = true;
    }

    pub fn deactivate(&mut self) {
        log!(target: "chameleos::general", Level::Info, "deactivate");
        self.wayland.deactivate();
        self.active = false;
    }

    pub fn toggle_hide(&mut self) {
        if self.hidden {
            self.unhide();
        } else {
            self.hide();
        }
        self.force_render();
    }

    pub fn hide(&mut self) {
        log!(target: "chameleos::general", Level::Info, "hide");
        self.hidden = true;
        self.deactivate();
        self.force_render();
    }

    pub fn unhide(&mut self) {
        log!(target: "chameleos::general", Level::Info, "unhide");
        self.hidden = false;
        self.force_render();
    }

    pub fn undo(&mut self) {
        if !self.hidden {
            self.draw.undo(&self.wayland);
        }
    }

    pub fn redo(&mut self) {
        if !self.hidden {
            self.draw.redo(&self.wayland);
        }
    }

    pub fn clear(&mut self) {
        if !self.hidden {
            self.draw.clear(&self.wayland);
        }
    }

    pub fn set_stroke_width(&mut self, width: f32) {
        self.draw.set_stroke_width(width);
    }

    pub fn set_stroke_color(&mut self, color: csscolorparser::Color) {
        self.draw.set_stroke_color(color);
    }

    fn configure(&mut self, width: u32, height: u32, force_backend: Option<Backend>) {
        if self.wgpu.is_none() {
            self.draw.set_height(height);

            let wgpu = WgpuState::new(
                self.wayland.display(),
                self.wayland.surface(),
                width,
                height,
                force_backend,
            );

            if wgpu.surface_config().alpha_mode == wgpu::CompositeAlphaMode::PreMultiplied {
                self.draw.set_pre_multiply_stroke_color(true);
            }

            self.wgpu = Some(wgpu);

            // some compositors are unhappy if we don't force render here
            self.force_render();
        }
    }

    fn render(&mut self) {
        if let Some(ref wgpu) = self.wgpu {
            self.draw.render(wgpu, self.hidden);
        }
    }

    fn force_render(&mut self) {
        if let Some(ref wgpu) = self.wgpu {
            self.draw.force_render(wgpu, self.hidden);
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.wgpu.take();
    }
}

impl Dispatch<WlCallback, ()> for State {
    fn event(
        state: &mut Self,
        _callback: &WlCallback,
        event: <WlCallback as Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qhandle: &QueueHandle<Self>,
    ) {
        log!(target: "chameleos::wayland", Level::Trace, "WlCallback: {:?}", event);

        use wayland_client::protocol::wl_callback::Event;
        match event {
            Event::Done { callback_data: _ } => {
                state.render();
            }
            _ => {}
        }
    }
}
