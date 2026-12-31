use rune::{Cursor, El, Pixels, SurfaceFit, el};

use super::State;

pub(super) fn fitted(pixels: &Pixels, w: f32, h: f32) -> [f32; 4] {
    let (across, down) = pixels.size();
    let scale = (w / across.max(1) as f32).min(h / down.max(1) as f32);
    let (across, down) = (across as f32 * scale, down as f32 * scale);
    [(w - across) / 2.0, (h - down) / 2.0, across, down]
}

pub(super) struct Viewport {
    zoom: f32,
    pan: [f32; 2],
    start: [f32; 2],
    least: f32,
}

impl Viewport {
    pub(super) fn new() -> Self {
        Self { zoom: 1.0, pan: [0.0; 2], start: [0.0; 2], least: 1.0 }
    }

    pub(super) fn is_fit(&self) -> bool {
        self.zoom == 1.0
    }

    pub(super) fn actual_size(&mut self, scale: f32) {
        self.pan = [0.0; 2];
        self.zoom = scale;
        self.least = scale.min(1.0);
    }

    pub(super) fn shortcut(&mut self, key: &str) -> bool {
        match key {
            "+" | "=" => self.zoom(4.0 / 3.0),
            "-" => self.zoom(0.75),
            "0" => self.zoom(0.0),
            _ => return false,
        }
        true
    }

    pub(super) fn zoom(&mut self, factor: f32) {
        let zoom = if factor == 0.0 { 1.0 } else { (self.zoom * factor).clamp(self.least, self.zoom.max(6.0)) };
        let ratio = if zoom <= 1.0 { 0.0 } else { zoom / self.zoom };
        self.pan = self.pan.map(|offset| offset * ratio);
        self.zoom = zoom;
    }

    fn zoom_at(&mut self, factor: f32, x: f32, y: f32) {
        let before = self.zoom;
        self.zoom(factor);
        if self.zoom > 1.0 {
            let shift = 1.0 - self.zoom / before;
            self.pan[0] += x * shift;
            self.pan[1] += y * shift;
        }
    }

    pub(super) fn canvas(&self, area: El, pixels: &Pixels, [w, h]: [f32; 2], access: fn(&mut State) -> Option<&mut Self>) -> El {
        let [_, _, width, height] = fitted(pixels, w, h);
        let (width, height) = (width * self.zoom, height * self.zoom);
        let (x, y) = ((w - width) * 0.5, (h - height) * 0.5);
        let limit = move |[dx, dy]: [f32; 2]| [dx.clamp(x.min(0.0), (-x).max(0.0)), dy.clamp(y.min(0.0), (-y).max(0.0))];
        let pan = limit(self.pan);
        let area = if x < 0.0 || y < 0.0 { area.cursor(Cursor::Grab) } else { area };
        area.clip_rounded(0.0)
            .child(el().pin(Some(x + pan[0]), Some(y + pan[1]), None, None)
                .size(width, height).pixels_fit(pixels, SurfaceFit::Fit))
            .on_magnify(move |s: &mut State, e: rune::MagnifyEvent, tx| {
                tx.instant();
                if let Some(p) = access(s) { p.zoom_at(1.0 + e.delta, e.x - w / 2.0, e.y - h / 2.0); }
                true
            })
            .on_wheel(move |s: &mut State, e: rune::WheelEvent, tx| {
                tx.instant();
                if let Some(p) = access(s) { p.zoom_at((e.dy * 0.006).exp(), e.x - w / 2.0, e.y - h / 2.0); }
                true
            })
            .on_drag(move |s: &mut State, d: &mut rune::Drag, tx| {
                tx.instant();
                if let Some(p) = access(s) {
                    if d.phase == rune::Phase::Down { p.start = pan; }
                    p.pan = limit([p.start[0] + d.dx, p.start[1] + d.dy]);
                }
            })
    }
}
