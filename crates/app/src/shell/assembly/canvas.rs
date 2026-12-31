use super::view::button;
use crate::shell::{chrome, icons};

type Basis = [[f64; 3]; 4];
type Picture = Result<(Vec<u8>, Basis), String>;

#[derive(Clone, Copy, Default)]
struct Camera {
    yaw: f32,
    pitch: f32,
    pan: [f64; 2],
    zoom: f64,
}
impl Camera {
    fn zoom_at(&mut self, delta: f64, at: [f32; 2]) {
        let prev = self.zoom;
        self.zoom = (prev + delta).clamp(-2., 3.);
        for (pan, point) in self.pan.iter_mut().zip(at.map(f64::from)) {
            *pan = point + (*pan - point) * (self.zoom - prev).exp();
        }
    }
    fn render(self, scene: &render::Scene, a: &Assembly, shot: &render::Shot, fixed: Option<Basis>) -> Picture {
        let mut basis = [[0.; 3], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let mut rgba = scene.viewport(a, shot, &mut basis, self.zoom.exp(), self.pan, fixed)?;
        for pixel in rgba.chunks_exact_mut(4) {
            if pixel == [247, 248, 250, 255] {
                pixel.fill(0);
            }
        }
        Ok((rgba, basis))
    }
}
#[derive(Clone, Copy, PartialEq, Default)]
enum Navigation {
    #[default]
    Move,
    Orbit,
    Pan,
}

use super::*;
use crate::theme::{radius, space, text as ty};
use kelvin_engine::pcb::board_bbox::board_edges_bbox;
use rune::{Drag, El, Phase, Pixels, SurfaceFit, el, row, text};

#[derive(Default)]
pub(super) struct Canvas {
    pub(super) contact: Option<[f64; 3]>,
    pixels: Option<Pixels>,
    camera: Camera,
    start: Camera,
    navigation: Navigation,
    basis: Basis,
    hidden: Vec<String>,
    drag: Option<(Pose, Mode)>,
    measure: String,
    preview: Option<Pose>,
    pending: bool,
    pub(super) tilt: bool,
    pub(super) scene: Option<std::sync::Arc<render::Scene>>,
    next: Option<mpsc::Receiver<Picture>>,
}

#[derive(Clone, Copy)]
enum Mode {
    Plane,
    Height,
    Turn,
}

const SIZE: (u32, u32) = (1200, 800);

impl Canvas {
    fn shot(&self, p: &Product) -> render::Shot {
        let mut hidden = self.hidden.clone();
        let marked = &p.marked;
        let pins: Vec<_> = marked.iter().filter_map(|m| m.parse::<PinRef>().ok()).collect();
        if !pins.is_empty() && p.mode != super::Mode::Connect {
            let a = &p.loaded.assembly;
            hidden.extend(a.things.iter().map(|t| t.id.clone()));
            hidden.extend(a.boards.iter().filter(|b| !pins.iter().any(|pin| pin.part.board == b.id)).map(|b| b.id.clone()));
        }
        render::Shot {
            size: SIZE,
            tilt_degrees: if self.tilt { 0. } else { 45. + self.camera.pitch },
            turn_degrees: if self.tilt { 0. } else { 24. + self.camera.yaw },
            hidden,
            marked: marked.iter().filter(|_| self.contact.is_none()).map(|m| m.rsplit_once('.').map_or(m.clone(), |(part, _)| part.to_owned())).collect(),
            apart: 0.,
        }
    }

    fn put(&mut self, result: Picture) -> Result<(), String> {
        let (data, basis) = result?;
        self.basis = basis;
        let pixels = Pixels::new();
        pixels.set(SIZE.0, SIZE.1, data);
        self.pixels = Some(pixels);
        Ok(())
    }
}

pub(super) fn redraw(s: &mut State) {
    let Some(p) = s.product.as_mut() else { return };
    let Some(scene) = p.canvas.scene.clone() else {
        return;
    };
    if p.canvas.next.is_some() {
        p.canvas.pending = true;
        return;
    }
    p.canvas.pending = false;
    let mut a = p.loaded.assembly.clone();
    if let Some(pose) = p.canvas.preview {
        if p.selected < a.boards.len() {
            a.place_board(p.selected, pose);
        } else if let Some(part) = a.things.iter_mut().flat_map(|t| &mut t.places).nth(p.selected - a.boards.len()) {
            *part = pose;
        }
    }
    let shot = p.canvas.shot(p);
    let camera = p.canvas.camera;
    let fixed = p.canvas.preview.map(|_| p.canvas.basis);
    let wake = s.waker.clone();
    let (send, recv) = mpsc::channel();
    p.canvas.next = Some(recv);
    std::thread::spawn(move || {
        if send.send(camera.render(&scene, &a, &shot, fixed)).is_ok()
            && let Some(wake) = wake
        {
            wake();
        }
    });
}

pub(super) fn poll(s: &mut State) -> bool {
    let Some(p) = s.product.as_mut() else {
        return false;
    };
    let Some(rx) = &p.canvas.next else {
        return false;
    };
    let result = match rx.try_recv() {
        Ok(r) => r,
        Err(mpsc::TryRecvError::Empty) => return false,
        Err(_) => Err("The picture stopped. Run checks again.".into()),
    };
    p.canvas.next = None;
    if let Err(e) = p.canvas.put(result) {
        p.error = e;
    }
    if p.canvas.pending {
        redraw(s);
    }
    true
}

pub(super) fn draw(p: &mut Product, scene: std::sync::Arc<render::Scene>) {
    p.canvas.scene = Some(scene);
    if let Some(scene) = &p.canvas.scene
        && !p.loaded.boards.is_empty()
    {
        let result = p.canvas.camera.render(scene, &p.loaded.assembly, &p.canvas.shot(p), None);
        if let Err(e) = p.canvas.put(result) {
            p.error = e;
        }
    }
}

pub(super) fn bounds(l: &Loaded, b: &BoardLink) -> Option<[[f64; 2]; 2]> {
    let board = &l.boards.get(&b.id)?.board;
    let rect = board_edges_bbox(board);
    let (a, z) = (rect.origin(), rect.end());
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for x in [a.x, z.x] {
        for y in [a.y, z.y] {
            let pt = b.world(kelvin_engine::geom::V2 { x, y }, 0.);
            for axis in 0..2 {
                low[axis] = low[axis].min(pt[axis]);
                high[axis] = high[axis].max(pt[axis]);
            }
        }
    }
    Some([low, high])
}

fn snap(p: &Product, pose: &mut Pose, threshold: f64) -> String {
    let l = &p.loaded;
    let Some(mut moving) = l.assembly.boards.get(p.selected).cloned() else {
        return String::new();
    };
    moving.pose = *pose;
    let Some(area) = bounds(l, &moving) else {
        return String::new();
    };
    let mut best = [threshold; 2];
    let mut delta = [0.; 2];
    let mut cue = String::new();
    let targets: Vec<_> = l.assembly.boards.iter().filter(|b| b.id != moving.id).filter_map(|b| Some((b, bounds(l, b)?))).collect();
    for (b, other) in &targets {
        if let (Some(one), Some(two)) = (l.boards.get(&moving.id), l.boards.get(&b.id)) {
            for first in &one.board.footprints {
                let Some(kind @ ('H' | 'J' | 'P')) = first.reference().chars().next() else {
                    continue;
                };
                for second in two.board.footprints.iter().filter(|f| f.reference().starts_with(kind)) {
                    let a = moving.world(first.pos, 0.);
                    let z = b.world(second.pos, 0.);
                    if (a[0] - z[0]).hypot(a[1] - z[1]) < threshold {
                        for i in 0..2 {
                            pose.at[i] += z[i] - a[i];
                        }
                        return format!("{} · {}   0 mm", first.reference(), second.reference());
                    }
                }
            }
        }
        for i in 0..2 {
            for edge in area {
                for target in other {
                    let d = target[i] - edge[i];
                    if d.abs() < best[i] {
                        best[i] = d.abs();
                        delta[i] = d;
                        cue = format!("{} edge   0 mm", b.id);
                    }
                }
            }
            for (_, far) in &targets {
                if far[0][i] <= other[1][i] {
                    continue;
                }
                let gap = (far[0][i] - other[1][i] - (area[1][i] - area[0][i])) / 2.;
                let d = other[1][i] + gap - area[0][i];
                if gap >= 0. && d.abs() < best[i] {
                    best[i] = d.abs();
                    delta[i] = d;
                    cue = format!("Equal gaps   {}", mm(gap));
                }
            }
        }
    }
    for i in 0..2 {
        pose.at[i] += delta[i];
    }
    {
        let nearest = targets
            .iter()
            .map(|(_, other)| {
                let gap = |i: usize| (area[0][i] + delta[i] - other[1][i]).max(other[0][i] - area[1][i] - delta[i]).max(0.);
                gap(0).hypot(gap(1))
            })
            .min_by(f64::total_cmp);
        if let Some(distance) = nearest {
            return if cue.is_empty() { format!("Gap {}", mm(distance)) } else { format!("{cue} · Gap {}", mm(distance)) };
        }
    }
    cue
}

fn drag(s: &mut State, d: &mut Drag, mode: Mode, w: f32, h: f32) {
    let Some(p) = s.product.as_mut() else { return };
    if matches!(mode, Mode::Plane) && p.canvas.navigation != Navigation::Move {
        let v = &mut p.canvas;
        if d.phase == Phase::Down {
            v.start = v.camera;
        }
        v.camera = v.start;
        if !d.cancelled() {
            if v.navigation == Navigation::Orbit {
                v.tilt = false;
                v.camera.yaw += d.dx * 0.5;
                v.camera.pitch = (v.start.pitch + d.dy * 0.5).clamp(-45., 39.);
            } else {
                v.camera.pan[0] += f64::from(d.dx / w);
                v.camera.pan[1] += f64::from(d.dy / h);
            }
        }
        redraw(s);
        return;
    }
    let [o, u, v, z] = p.canvas.basis;
    let (a, b, c, e) = (u[0] - o[0], v[0] - o[0], u[1] - o[1], v[1] - o[1]);
    let det = a * e - b * c;
    if det.abs() < 1e-9 {
        return;
    }
    let plane = |x: f64, y: f64| [(e * x - b * y) / det, (a * y - c * x) / det];
    let factor = f64::from(SIZE.0) / f64::from(w);
    let scale = a.hypot(b) / factor;
    if d.phase == Phase::Down {
        if matches!(mode, Mode::Plane) && d.w > space::ICON_BUTTON {
            let [x, y] = plane(f64::from(d.x) * factor - o[0], f64::from(d.y) * factor - o[1]);
            let a = &p.loaded.assembly;
            let hidden = p.canvas.shot(p).hidden;
            let hardware = a
                .things
                .iter()
                .flat_map(|t| t.places.iter().map(move |q| (&t.id, q)))
                .enumerate()
                .find(|(_, (id, q))| !hidden.contains(id) && (q.at[0] - x).hypot(q.at[1] - y) < 3.);
            if let Some((i, _)) = hardware {
                p.selected = a.boards.len() + i;
            } else if let Some(i) = a.boards.iter().position(|b| {
                !hidden.contains(&b.id) && bounds(&p.loaded, b).is_some_and(|[lo, hi]| (lo[0]..=hi[0]).contains(&x) && (lo[1]..=hi[1]).contains(&y))
            }) {
                p.selected = i;
            } else {
                return;
            }
        }
        p.canvas.drag = p.pose().map(|q| (q, mode));
        if !p.marked.is_empty() {
            p.canvas.contact = None;
            p.marked.clear();
            redraw(s);
            return;
        }
    }
    let Some((start, mode)) = p.canvas.drag else {
        return;
    };
    let mut pose = start;
    let [dx, dy_ground] = plane(f64::from(d.dx) * factor, f64::from(d.dy) * factor);
    let dy = f64::from(d.dy) / scale;
    p.canvas.measure = match mode {
        Mode::Plane => {
            pose.at[0] += dx;
            pose.at[1] += dy_ground;
            let cue = if dx != 0. || dy != 0. { snap(p, &mut pose, 6. / scale) } else { String::new() };
            if cue.is_empty() { format!("X {}   Y {}", mm(pose.at[0]), mm(pose.at[1])) } else { cue }
        }
        Mode::Height => {
            pose.at[2] -= dy * (a.hypot(b) / (z[1] - o[1]).abs().max(a.hypot(b) * 0.25));
            format!("Z {}", mm(pose.at[2]))
        }
        Mode::Turn => {
            pose.turn[2] += f64::from(d.dx);
            crate::shell::model::angle_text(pose.turn[2])
        }
    };
    if d.phase == Phase::Up {
        p.canvas.preview = None;
        p.canvas.drag = None;
        p.canvas.measure.clear();
        if !d.cancelled() && pose != start {
            change(s, |p| p.set_pose(pose));
        } else {
            redraw(s);
        }
    } else if d.dx != 0. || d.dy != 0. {
        p.canvas.preview = Some(pose);
        redraw(s);
    }
}

pub(super) fn view(s: &State, p: &Product, width: f32) -> El {
    let c = &s.theme.c;
    let w = width.max(space::ROW_H);
    let h = (w * SIZE.1 as f32 / SIZE.0 as f32).max(space::FIELD_H);
    let [origin, x_axis, y_axis, z_axis] = p.canvas.basis;
    let project = |point: [f64; 3]| {
        std::array::from_fn::<_, 2, _>(|i| {
            let value = origin[i] + [x_axis, y_axis, z_axis].iter().zip(point).map(|(axis, v)| (axis[i] - origin[i]) * v).sum::<f64>();
            value as f32 * w / SIZE.0 as f32
        })
    };
    let mut image = el()
        .key("asm-canvas")
        .size(w, h)
        .center()
        .role("region")
        .label("Assembly placement")
        .on_drag(move |s: &mut State, d: &mut Drag, tx| {
            tx.instant();
            drag(s, d, Mode::Plane, w, h);
        })
        .on_wheel(move |s: &mut State, e: rune::WheelEvent, tx| {
            tx.instant();
            if let Some(p) = s.product.as_mut() {
                let camera = &mut p.canvas.camera;
                if e.precise && !e.mods.ctrl {
                    camera.pan[0] += f64::from(e.dx / w);
                    camera.pan[1] += f64::from(e.dy / h);
                } else {
                    camera.zoom_at(f64::from(e.dy) * 0.006, [e.x / w - 0.5, e.y / h - 0.5]);
                }
                redraw(s);
            }
            true
        })
        .on_magnify(move |s: &mut State, e: rune::MagnifyEvent, tx| {
            tx.instant();
            if let Some(p) = s.product.as_mut() {
                p.canvas.camera.zoom_at(f64::from(e.delta.max(-0.99)).ln_1p(), [e.x / w - 0.5, e.y / h - 0.5]);
                redraw(s);
            }
            true
        })
        .on_double_press(|s: &mut State| {
            if let Some(p) = &s.product
                && let Some(b) = p.loaded.assembly.boards.get(p.selected)
            {
                let file = p.loaded.dir.join(&b.project);
                crate::project_manager::open(s, &file, false);
            }
        });
    if let Some(pixels) = &p.canvas.pixels {
        image = image.pixels_fit(pixels, SurfaceFit::Fit);
    } else {
        image = image.child(text(if p.checking.is_some() { "Loading models…" } else { "Choose a board project." }).font(ty::LABEL).color(c.ink_muted));
    }
    if p.mode == super::Mode::Connect {
        return connections::wires(s, p, image, project, w, h);
    }
    if let Some(pose) = p.canvas.preview {
        let [x, y] = project(pose.at);
        let size = space::ROW_PAD;
        image = image.child(el().size(size, size).absolute(x - size / 2., y - size / 2.).radius(radius::FULL).fill(c.accent)).child(
            row()
                .absolute(x.clamp(0., (w - space::ROW_H * 6.).max(0.)), (y - space::HEADER_H).max(0.))
                .px(space::ROW_PAD)
                .h(space::FIELD_H)
                .items_center()
                .fill(c.raised)
                .radius(radius::FIELD)
                .child(text(p.canvas.measure.clone()).font(ty::MONO).color(c.ink)),
        );
    }
    if p.mode == super::Mode::Hardware {
        for b in &p.loaded.assembly.boards {
            for hole in hardware::free(p, b) {
                let Some((link, _, fp)) = p.loaded.part(&hole) else { continue };
                let [x, y] = project(link.world(fp.pos, 0.));
                let size = space::DIALOG_PAD;
                image = image.child(
                    el().key(format!("asm-hole-{hole}"))
                        .absolute(x - size / 2., y - size / 2.)
                        .size(size, size)
                        .radius(radius::FULL)
                        .border(1., c.accent)
                        .hover(c.hover)
                        .press(c.pressed)
                        .label(format!("Fit screw in {hole}"))
                        .role("button")
                        .on_press(move |s: &mut State| hardware::fit(s, vec![hole.clone()])),
                );
            }
        }
    }
    if let Some(at) = p.canvas.contact
        && !p.marked.is_empty()
    {
        let size = space::ROW_H;
        let mut area = p.loaded.assembly.boards.iter().filter(|b| p.marked.contains(&b.id)).filter_map(|b| bounds(&p.loaded, b));
        let [x, y] = if let (Some([a, b]), Some([c0, d])) = (area.next(), area.next())
            && p.canvas.tilt
        {
            let [x0, y0] = project([a[0].max(c0[0]), a[1].max(c0[1]), at[2]]);
            let [x1, y1] = project([b[0].min(d[0]), b[1].min(d[1]), at[2]]);
            image = image.child(el().absolute(x0.min(x1), y0.min(y1)).size((x1 - x0).abs(), (y1 - y0).abs()).border(2., c.error).inert());
            [(x0 + x1) / 2., (y0 + y1) / 2.]
        } else {
            let [x, y] = project(at);
            image = image.child(el().absolute(x - size / 2., y - size / 2.).size(size, size).radius(radius::FULL).border(2., c.error).inert());
            [x, y]
        };
        image = image.child(
            row()
                .absolute(x - size, y + size / 2.)
                .h(space::FIELD_H)
                .px(space::ROW_PAD)
                .items_center()
                .radius(radius::FIELD)
                .fill(c.raised)
                .child(text("Overlap").font(ty::LABEL).color(c.error))
                .inert(),
        );
    }
    for (index, mark) in p.marked.iter().enumerate() {
        let Ok(pin) = mark.parse::<PinRef>() else {
            continue;
        };
        let Some((link, _, fp)) = p.loaded.part(&pin.part) else {
            continue;
        };
        let Some(pad) = fp.pads.iter().find(|pad| pad.number == pin.pin) else {
            continue;
        };
        let [x, y] = project(link.world(pad.pos, 0.));
        let size = space::ROW_PAD;
        let dy = if index % 2 == 0 { -space::HEADER_H } else { space::DIALOG_PAD };
        image = image.child(el().size(size, size).absolute(x - size / 2., y - size / 2.).radius(radius::FULL).fill(c.error));
        if index >= 2 {
            continue;
        }
        image = image.child(
            row()
                .absolute((x - space::ROW_H).clamp(0., (w - space::ROW_H * 4.).max(0.)), (y + dy).clamp(0., h - space::FIELD_H))
                .h(space::FIELD_H)
                .px(space::ROW_PAD)
                .items_center()
                .radius(radius::FIELD)
                .fill(c.raised)
                .child(text(mark.clone()).font(ty::MONO).color(c.ink)),
        );
    }
    if let Some(pose) = p.pose()
        && p.marked.is_empty()
        && p.canvas.preview.is_none()
    {
        let unit = space::ICON_BUTTON;
        let [mut x, mut y] = project(pose.at);
        if let Some(b) = p.loaded.assembly.boards.get(p.selected)
            && let Some(one) = p.loaded.boards.get(&b.id)
        {
            let rect = board_edges_bbox(&one.board);
            let (lo, hi) = (rect.origin(), rect.end());
            let corners = [[lo.x, lo.y], [hi.x, lo.y], [hi.x, hi.y], [lo.x, hi.y]].map(|[x, y]| project(b.world(kelvin_engine::geom::V2 { x, y }, 0.)));
            let mut outline = rune::Shape::new();
            for i in 0..4 {
                outline = outline.line(corners[i], corners[(i + 1) % 4], 1.5, rune::LineCap::Round, c.accent);
            }
            image = image.child(rune::canvas(outline).size(w, h).absolute(0., 0.).inert());
            y = corners.iter().map(|v| v[1]).fold(f32::NEG_INFINITY, f32::max) + unit;
        }
        x = x.clamp(unit * 1.5, (w - unit * 1.5).max(unit * 1.5));
        y = y.clamp(unit / 2., (h - unit / 2.).max(unit / 2.));
        for (name, mode, glyph, dx, dy) in [
            ("Move", Mode::Plane, &icons::CROSS_FULL, 0., 0.),
            ("Height", Mode::Height, &icons::MOVE_UP, -1., 0.),
            ("Turn", Mode::Turn, &icons::ROTATE_Z_CCW, 1., 0.),
        ] {
            image = image.child(
                chrome::icon_button(c, format!("asm-handle-{name}"), glyph, unit, false)
                    .label(name)
                    .help(name)
                    .fill(c.overlay)
                    .border(0.5, c.edge)
                    .absolute(x + (dx - 0.5) * unit, y + (dy - 0.5) * unit)
                    .on_drag(move |s: &mut State, d: &mut Drag, tx| {
                        tx.instant();
                        drag(s, d, mode, w, h);
                    }),
            );
        }
    }
    image
}

pub(super) fn controls(s: &State, p: &Product) -> El {
    let c = &s.theme.c;
    let mut controls = row().items_center();
    for (name, nav, glyph) in
        [("Move", Navigation::Move, &icons::POINTER), ("Orbit", Navigation::Orbit, &icons::ROTATE_Z_CCW), ("Pan", Navigation::Pan, &icons::CROSS_FULL)]
    {
        controls = controls.child(
            chrome::icon_button(c, format!("asm-{name}"), glyph, space::ICON_BUTTON, p.canvas.navigation == nav).label(name).help(name).on_press(
                move |s: &mut State| {
                    if let Some(p) = s.product.as_mut() {
                        p.canvas.navigation = nav;
                    }
                },
            ),
        );
    }
    for (label, top) in [("Top", true), ("Isometric", false)] {
        controls = controls.child(
            button(s, label, move |s, _| {
                if let Some(p) = s.product.as_mut() {
                    p.canvas.tilt = top;
                    p.canvas.camera = Camera::default();
                }
                redraw(s);
            })
            .fill(if p.canvas.tilt == top && p.canvas.camera.yaw == 0. && p.canvas.camera.pitch == 0. {
                c.active
            } else {
                rune::Color::TRANSPARENT
            }),
        );
    }
    for thing in p.loaded.assembly.things.iter().filter(|t| t.role == Role::Case) {
        let id = thing.id.clone();
        let hidden = p.canvas.hidden.contains(&id);
        controls = controls.child(button(s, format!("{} {}", if hidden { "Show" } else { "Hide" }, id), move |s, _| {
            if let Some(p) = s.product.as_mut() {
                if hidden {
                    p.canvas.hidden.retain(|key| key != &id);
                } else {
                    p.canvas.hidden.push(id.clone());
                }
            }
            redraw(s);
        }));
    }
    controls
}
