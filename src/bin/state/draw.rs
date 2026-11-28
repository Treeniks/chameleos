use super::wayland::WaylandState;
use crate::render::Geometry;
use crate::render::WgpuState;

use undoredo::Recorder;
use undoredo::UndoRedo;
use undoredo::aliases::VecDelta;
use undoredo::aliases::VecHalfDelta;

type Line = (Geometry, lyon::path::Path);

pub struct DrawState {
    changed: bool,

    current_line: Vec<(f32, f32)>,
    recorder: Recorder<Vec<Line>, VecHalfDelta<Line>>,
    undoredo: UndoRedo<VecDelta<Line>>,

    height: u32,
    stroke_width: f32,
    stroke_color: csscolorparser::Color,
    color_needs_pre_multiply: bool,
}

impl DrawState {
    pub fn new(stroke_width: f32, stroke_color: csscolorparser::Color) -> Self {
        Self {
            changed: false,

            current_line: Vec::new(),
            recorder: Recorder::new(Vec::new()),
            undoredo: UndoRedo::new(),

            height: 0,
            stroke_width,
            stroke_color,
            color_needs_pre_multiply: false,
        }
    }

    pub fn set_height(&mut self, height: u32) {
        self.height = height;
    }

    pub fn set_stroke_width(&mut self, width: f32) {
        self.stroke_width = width;
    }

    pub fn set_stroke_color(&mut self, color: csscolorparser::Color) {
        self.stroke_color = color;
        if self.color_needs_pre_multiply {
            self.pre_multiply_stroke_color();
        }
    }

    pub fn set_pre_multiply_stroke_color(&mut self, b: bool) {
        if b {
            self.pre_multiply_stroke_color();
        }
        self.color_needs_pre_multiply = b;
    }

    fn pre_multiply_stroke_color(&mut self) {
        self.stroke_color.r *= self.stroke_color.a;
        self.stroke_color.g *= self.stroke_color.a;
        self.stroke_color.b *= self.stroke_color.a;
    }

    pub fn render(&mut self, wgpu: &WgpuState, hidden: bool) {
        if self.changed {
            self.force_render(wgpu, hidden);
        }
    }

    pub fn force_render(&mut self, wgpu: &WgpuState, hidden: bool) {
        let lines = self.recorder.container();
        if hidden {
            wgpu.render(std::iter::empty());
        } else {
            wgpu.render(
                lines
                    .iter()
                    .map(|(geometry, _)| geometry)
                    .chain(self.tessellate_current_line().map(|(g, _)| g).iter()),
            );
        }
        self.changed = false;
    }

    fn mark_change(&mut self, wayland_state: &WaylandState) {
        wayland_state.frame();
        self.changed = true;
    }

    pub fn add_point_to_line(
        &mut self,
        wayland_state: &WaylandState,
        (mouse_x, mouse_y): (f64, f64),
    ) {
        let new_x = mouse_x as f32;
        let new_y = self.height as f32 - mouse_y as f32;
        match self.current_line.last() {
            Some((x, y)) => {
                if f32::abs(x - new_x) + f32::abs(y - new_y) > crate::EPSILON {
                    self.current_line.push((new_x, new_y));
                    self.mark_change(wayland_state);
                }
            }
            None => {
                self.current_line.push((new_x, new_y));
                self.mark_change(wayland_state);
            }
        }

        // lines shouldn't get *too* long or it'll cause performance issues
        // also lyon has an upper limit at some point
        if self.current_line.len() > 0x800 {
            self.cut_line();
        }
    }

    /// returns true if a line was added
    pub fn cut_line(&mut self) -> bool {
        let mut result = false;
        if let Some(line) = self.tessellate_current_line() {
            self.recorder.push(line);
            result = true;
        }
        self.current_line.clear();
        result
    }

    pub fn undo(&mut self, wayland_state: &WaylandState) {
        self.undoredo.undo(&mut self.recorder);
        self.mark_change(wayland_state);
    }

    pub fn redo(&mut self, wayland_state: &WaylandState) {
        self.undoredo.redo(&mut self.recorder);
        self.mark_change(wayland_state);
    }

    pub fn commit_undoredo(&mut self) {
        self.undoredo.commit(&mut self.recorder);
    }

    pub fn clear(&mut self, wayland_state: &WaylandState) {
        // we cut the line first so an existing line is added to the undoredo stack
        if self.cut_line() {
            self.commit_undoredo();
        }

        if !self.recorder.container().is_empty() {
            self.recorder.clear();
            self.commit_undoredo();
            self.mark_change(wayland_state);
        }
    }

    /// Returns true if something was erased.
    pub fn erase(&mut self, wayland_state: &WaylandState, (mouse_x, mouse_y): (f64, f64)) -> bool {
        let x = mouse_x as f32;
        let y = self.height as f32 - mouse_y as f32;

        let p = lyon::math::point(x, y);

        let eraser_size = self.stroke_width * 10.0;

        let mut to_remove = None;

        for (i, (_, line)) in self.recorder.container().iter().enumerate() {
            // simple distance check from each point to our cursor
            // we could also use lyon::math::hit_test
            // but that has caused problems with short paths
            for event in line {
                match event {
                    lyon::path::Event::Begin { at } => {
                        if (at - p).square_length() < eraser_size {
                            to_remove = Some(i);
                            break;
                        }
                    }
                    lyon::path::Event::Line { from: _, to } => {
                        if (to - p).square_length() < eraser_size {
                            to_remove = Some(i);
                            break;
                        }
                    }
                    lyon::path::Event::End {
                        last: _,
                        first: _,
                        close: _,
                    } => {}
                    lyon::path::Event::Quadratic {
                        from: _,
                        ctrl: _,
                        to: _,
                    } => unreachable!(),
                    lyon::path::Event::Cubic {
                        from: _,
                        ctrl1: _,
                        ctrl2: _,
                        to: _,
                    } => unreachable!(),
                }
            }
        }

        if let Some(i) = to_remove {
            self.recorder.swap_remove(&i);
            self.mark_change(wayland_state);
            true
        } else {
            false
        }
    }

    fn tessellate_current_line(&self) -> Option<(Geometry, lyon::path::Path)> {
        use crate::render::Vertex;
        use lyon::math::point;
        use lyon::path::Path;
        use lyon::tessellation::BuffersBuilder;
        use lyon::tessellation::StrokeOptions;
        use lyon::tessellation::StrokeTessellator;
        use lyon::tessellation::StrokeVertex;
        use lyon::tessellation::VertexBuffers;

        let line = &self.current_line;

        let mut geometry: VertexBuffers<Vertex, u16> = VertexBuffers::new();

        let mut builder = Path::builder();
        if line.is_empty() {
            return None;
        }

        builder.begin(point(line[0].0, line[0].1));
        // small hack for drawing dots
        builder.line_to(point(line[0].0, line[0].1));
        for &(x, y) in line.iter().skip(1) {
            builder.line_to(point(x, y));
        }
        builder.end(false);
        let path = builder.build();

        let mut tessellator = StrokeTessellator::new();
        let stroke_options = StrokeOptions::default()
            .with_line_width(self.stroke_width)
            .with_line_cap(lyon::path::LineCap::Round)
            .with_line_join(lyon::path::LineJoin::Round);

        tessellator
            .tessellate_path(
                &path,
                &stroke_options,
                &mut BuffersBuilder::new(&mut geometry, |vertex: StrokeVertex| {
                    Vertex::new(vertex, &self.stroke_color)
                }),
            )
            .unwrap();

        Some((Geometry::new(geometry), path))
    }
}
