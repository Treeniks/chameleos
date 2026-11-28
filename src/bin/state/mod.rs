#![allow(clippy::single_match)]

mod draw;
mod wayland;

use std::process::ExitCode;

use wayland_client::Connection;
use wayland_client::EventQueue;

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
    exit_requested: Option<ExitCode>,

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
            exit_requested: None,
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

    pub fn request_exit(&mut self, exit_code: ExitCode) {
        self.exit_requested.get_or_insert(exit_code);
    }

    pub fn exit_requested(&self) -> Option<ExitCode> {
        self.exit_requested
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
    }

    pub fn hide(&mut self) {
        log!(target: "chameleos::general", Level::Info, "hide");
        self.hidden = true;
        self.deactivate();
        self.request_frame();
    }

    pub fn unhide(&mut self) {
        log!(target: "chameleos::general", Level::Info, "unhide");
        self.hidden = false;
        self.request_frame();
    }

    pub fn undo(&mut self) {
        if !self.hidden {
            self.draw.undo();
        }
    }

    pub fn redo(&mut self) {
        if !self.hidden {
            self.draw.redo();
        }
    }

    pub fn clear(&mut self) {
        if !self.hidden {
            self.draw.clear();
        }
    }

    pub fn set_stroke_width(&mut self, width: f32) {
        self.draw.set_stroke_width(width);
    }

    pub fn set_stroke_color(&mut self, color: csscolorparser::Color) {
        self.draw.set_stroke_color(color);
    }

    fn configure(&mut self, width: u32, height: u32, force_backend: Option<Backend>) {
        self.draw.set_height(height);
        match self.wgpu.as_mut() {
            Some(wgpu) => wgpu.resize(width, height),
            None => {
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
            }
        }
        self.render();
    }

    fn render(&mut self) {
        if let Some(ref wgpu) = self.wgpu {
            self.draw.render(wgpu, self.hidden);
        }
    }

    pub fn request_frame(&mut self) {
        self.wayland.request_frame();
    }

    pub fn request_frame_if_changed(&mut self) {
        if self.draw.changed() {
            self.wayland.request_frame();
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.wgpu.take();
    }
}
