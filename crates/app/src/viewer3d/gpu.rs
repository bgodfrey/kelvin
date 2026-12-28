// Port of KiCad 10.0.8 3d-viewer/3d_canvas/eda_3d_canvas.cpp (DoRePaint): the GPU side of the 3D view, which draws
// the board before the interface pass and puts the picture into the slot of the 3D view.

use std::sync::{Arc, Weak};

use kelvin_app::canvas::slot_rect;
use kelvin_render::CompositeTarget;
use kelvin_render::model3d::canvas::Canvas3d;
use kelvin_render::model3d::pbr::{Backdrop, ModelArrays, StudioCanvas, StudioScene, View};
use rune::compose::{DeviceKey, Frame};
use rune::render::EffectSite;

use super::MARK;
use super::preview::PREVIEW_MARK;
use crate::multiboard::MULTIBOARD_MARK;
use crate::crash::{Crash, contained};
use crate::shell::State;

#[derive(Default)]
pub(super) struct ShownScene(Weak<StudioScene>);

impl ShownScene {
    pub(super) fn replace(&mut self, scene: &Arc<StudioScene>) -> bool {
        let new = !std::ptr::eq(self.0.as_ptr(), Arc::as_ptr(scene));
        if new {
            self.0 = Arc::downgrade(scene);
        }
        new
    }
}

struct Gpu {
    key: DeviceKey,
    canvas: Canvas3d,
    studio: Option<StudioCanvas>,
    scene: ShownScene,
    marked: Option<Option<Arc<Vec<kelvin_render::model3d::marks::Sheet>>>>,
}

impl Gpu {
    fn new(key: DeviceKey, device: &wgpu::Device) -> Gpu {
        Gpu { key, canvas: Canvas3d::new(device), studio: None, scene: ShownScene::default(), marked: None }
    }

    fn show_scene(&mut self, scene: &Arc<StudioScene>) -> bool {
        if !self.scene.replace(scene) {
            return false;
        }
        self.canvas.reset_scene();
        if let Some(studio) = &mut self.studio {
            studio.reset_scene();
        }
        self.marked = None;
        true
    }
}

#[derive(Default)]
pub struct Viewer3dGpu {
    gpu: Option<Gpu>,
    preview: Option<Gpu>,
    boards: Option<(Gpu, u64)>,
    camera_moving: bool,
    stopped: Option<(u32, Crash)>,
}

impl Viewer3dGpu {
    pub fn animating(&self) -> bool {
        self.camera_moving || self.stopped.is_some()
    }

    pub fn render(&mut self, f: &mut Frame<'_, State>) {
        self.camera_moving = f.rt.state.viewer3d.moving.is_some();
        let stopped = self.stopped.take().or_else(|| contained(|| self.render_view(f)).err().map(|crash| (MARK, crash))).or_else(|| contained(|| self.render_preview(f)).err().map(|crash| (PREVIEW_MARK, crash))).or_else(|| contained(|| self.render_boards(f)).err().map(|crash| (MULTIBOARD_MARK, crash)));
        let Some((mark, crash)) = stopped else { return };
        if mark == MARK {
            self.gpu = None;
        } else if mark == MULTIBOARD_MARK {
            self.boards = None;
        } else {
            self.preview = None;
        }
        f.rt.state.viewer3d.stopped = Some((mark, crash));
        if let Some(wake) = &f.rt.state.waker {
            wake();
        }
    }

    fn render_boards(&mut self, f: &mut Frame<'_, State>) {
        let Some(rect) = slot_rect(&f.rt.instances, MULTIBOARD_MARK) else {
            self.boards = None;
            return;
        };
        let (key, scale) = (f.device_key(), f.rt.env.scale);
        let axes = f.rt.state.theme.c.axes.map(|axis| axis.map(|channel| f32::from(channel) / 255.0));
        let Some(stage) = f.rt.state.multi_board_stage() else { return };
        let size = (rect[2].round().max(1.0) as u32, rect[3].round().max(1.0) as u32);
        let labels_move = stage.prepare([size.0 as i32, size.1 as i32], scale);
        stage.gizmo.set_axis_colors(axes);
        let Some(scene) = &stage.scene else { return };
        if self.boards.as_ref().is_none_or(|(gpu, _)| gpu.key != key) {
            self.boards = Some((Gpu::new(key, f.device), scene.generation));
        }
        let (gpu, shown) = self.boards.as_mut().expect("made above");
        if std::mem::replace(shown, scene.generation) != scene.generation {
            gpu.canvas.reset_scene();
        }
        gpu.canvas.render(f.device, f.queue, f.encoder, &scene.adapter, &scene.lists, &stage.camera, &stage.gizmo, &[], size, stage.moving);
        if let Some(wake) = f.rt.state.waker.as_ref().filter(|_| labels_move) {
            wake();
        }
    }

    fn render_preview(&mut self, f: &mut Frame<'_, State>) {
        let Some(rect) = slot_rect(&f.rt.instances, PREVIEW_MARK) else { return };
        let key = f.device_key();
        let (device, queue) = (f.device, f.queue);
        let scale = f.rt.env.scale;
        let axes = f.rt.state.theme.c.axes.map(|axis| axis.map(|channel| f32::from(channel) / 255.0));
        let preview = &mut f.rt.state.viewer3d.preview;
        let Some(built) = &preview.built else { return };
        if self.preview.as_ref().is_none_or(|gpu| gpu.key != key) {
            self.preview = Some(Gpu::new(key, device));
        }
        let gpu = self.preview.as_mut().expect("made above");
        gpu.show_scene(&built.studio);
        let size = (rect[2].round().max(1.0) as u32, rect[3].round().max(1.0) as u32);
        preview.scale = scale;
        preview.camera.set_cur_window_size([size.0 as i32, size.1 as i32]);
        preview.gizmo.set_viewport(0, 0, size.0 as i32, size.1 as i32);
        preview.gizmo.set_axis_colors(axes);
        gpu.canvas.render(device, queue, f.encoder, &built.adapter, &built.lists, &preview.camera, &preview.gizmo, &[], size, preview.moving);
    }

    fn render_view(&mut self, f: &mut Frame<'_, State>) {
        let Some(rect) = slot_rect(&f.rt.instances, MARK) else { return };
        let key = f.device_key();
        let (device, queue) = (f.device, f.queue);
        let waker = f.rt.state.waker.clone();
        let axes = f.rt.state.theme.c.axes.map(|axis| axis.map(|channel| f32::from(channel) / 255.0));
        let viewer = &mut f.rt.state.viewer3d;
        let Some(built) = &viewer.built else { return };
        if self.gpu.as_ref().is_none_or(|gpu| gpu.key != key) {
            self.gpu = Some(Gpu::new(key, device));
        }
        let gpu = self.gpu.as_mut().expect("made above");
        if gpu.show_scene(&built.studio) {
            viewer.studio_gpu = None;
        }
        let size = (rect[2].round().max(1.0) as u32, rect[3].round().max(1.0) as u32);
        viewer.scale = f.rt.env.scale;
        let opening = viewer.camera.window_size == [0, 0] && viewer.camera.zoom == 1.0;
        viewer.camera.set_cur_window_size([size.0 as i32, size.1 as i32]);
        let automatic = opening && viewer.studio_shown() && viewer.camera.rotate_aux == [0.0; 3] && viewer.moving.is_none();
        if let Some(shot) = viewer.pending_shot.take().or_else(|| automatic.then(|| kelvin_render::export::Composition::for_preset(viewer.look.preset))) {
            let placed = kelvin_render::model3d::pbr::instances(&built.adapter, &built.studio, &[]);
            let reference = viewer.studio_reference.as_deref().filter(|_| shot == kelvin_render::export::Composition::Hero);
            if let Err(reason) = shot.compose(&mut viewer.camera, &built.studio, &placed, viewer.studio_fill, reference) {
                viewer.studio_reference = None;
                f.rt.state.say(crate::shell::feedback::Kind::Refusal { near: None }, "Cannot focus", reason);
                return;
            }
            viewer.studio_shot = shot;
            viewer.macro_lens = shot.close();
        } else if opening {
            let zoom = super::navigation::fit_zoom(&viewer.camera, viewer.scale, &built.adapter);
            viewer.camera.zoom(zoom.recip());
        }
        viewer.gizmo.set_viewport(0, 0, size.0 as i32, size.1 as i32);
        viewer.gizmo.set_axis_colors(axes);
        let same = gpu.marked.as_ref().is_some_and(|shown| shown.as_ref().map(Arc::as_ptr) == viewer.xray_marks.as_ref().map(Arc::as_ptr));
        if !same {
            gpu.canvas.set_marks(device, queue, &built.adapter, viewer.xray_marks.as_ref().map_or(&[], |marks| marks.as_slice()));
            gpu.marked = Some(viewer.xray_marks.clone());
        }
        gpu.canvas.aim_marks(&viewer.camera);
        if viewer.cfg.render_engine != 0 {
            viewer.tracing.advance(&built.raytrace, &viewer.camera, [size.0, size.1], viewer.generation, waker.clone());
            if let Some(picture) = &viewer.tracing.picture {
                gpu.canvas.show_picture(device, queue, &picture.rgba, (picture.size[0], picture.size[1]));
                return;
            }
        }
        let highlighted = viewer.highlighted_footprints(built, &f.rt.state.selected);
        let models = ModelArrays { vertices: &built.lists.model_vertices, indices: &built.lists.model_indices };
        if viewer.studio_shown() || viewer.capture_waits_for_gpu() {
            let studio = gpu.studio.get_or_insert_with(|| StudioCanvas::new(device, queue));
            studio.load(device, queue, &built.studio, models);
            if viewer.studio_gpu.is_none() {
                viewer.studio_gpu = studio.shared(device).map(|studio| super::studio::StudioGpu { device: device.clone(), queue: queue.clone(), studio });
            }
        }
        if viewer.studio_shown() {
            let studio = gpu.studio.as_mut().expect("made above");
            let view = View { effects: viewer.effects, camera: &viewer.camera, preset: viewer.display_preset(), key: viewer.studio_key(built, &highlighted), backdrop: Backdrop::Studio, selection: viewer.selection_color() };
            let output = gpu.canvas.studio_target(device, size).clone();
            let make = || viewer.studio_instances(built, &highlighted).1;
            let moving = viewer.mouse_is_moving || viewer.moving.is_some();
            if studio.render(device, queue, f.encoder, &built.adapter, &built.studio, &view, &make, &viewer.gizmo, size, &output, moving)
                && let Some(wake) = waker
            {
                wake();
            }
            return;
        }
        if let Some(studio) = &mut gpu.studio {
            studio.release_targets();
        }
        gpu.canvas.render(device, queue, f.encoder, &built.adapter, &built.lists, &viewer.camera, &viewer.gizmo, &highlighted, size, viewer.mouse_is_moving || viewer.moving.is_some());
    }

    pub fn composite(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pass: &mut wgpu::RenderPass<'_>, site: &EffectSite<'_>) -> bool {
        let gpu = match site.mark {
            MARK => self.gpu.as_mut(),
            PREVIEW_MARK => self.preview.as_mut(),
            MULTIBOARD_MARK => self.boards.as_mut().map(|(gpu, _)| gpu),
            _ => return false,
        };
        let Some(gpu) = gpu else { return true };
        let r = site.instance.rect;
        let rect = [r[0].round() - site.origin[0], r[1].round() - site.origin[1], r[2].round().max(1.0), r[3].round().max(1.0)];
        if let Err(crash) = contained(|| gpu.canvas.composite(device, queue, pass, CompositeTarget { format: site.format, linear: !site.srgb_blend, size: site.size }, rect)) {
            self.stopped = Some((site.mark, crash));
        }
        true
    }
}
