use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};

use kelvin_engine::geom::V2;
use kelvin_render::{LayerId, SlotsStamp};

use super::{board, canvas, editor, grid_snapping, pointer_snapped};
use crate::shell::{State, View};

#[derive(PartialEq)]
struct Key {
    camera: [u64; 4],
    mirror: [i32; 2],
    pointer: [u32; 2],
    project: u64,
    revision: u64,
    board: usize,
    scene: u64,
    slots: SlotsStamp,
    moved: V2,
    shown: u64,
    grid: i64,
    grid_snapping: bool,
    grid_origin: V2,
    active_layer: u8,
    magnetic: [i32; 2],
    magnetic_graphics: bool,
    all_layers: bool,
    extensions: bool,
}

#[derive(Default)]
pub struct SnapCache {
    held: RefCell<Option<(Key, V2)>>,
    #[cfg(test)]
    pub computed: std::cell::Cell<u32>,
}

fn key(s: &State) -> Option<Key> {
    if s.ui.view != View::Board {
        return None;
    }
    let host = board::host(s).filter(|host| !host.footprint_editor)?;
    let revision = s.engine.as_ref()?.revision();
    let pointer = s.ui.pointer?;
    let view = canvas(s);
    let scene = &view.scene;
    let mut shown = DefaultHasher::new();
    scene.moving_handles().hash(&mut shown);
    for layer in 0..scene.layer_count() {
        scene.layer_style(LayerId(layer as u32)).visible.hash(&mut shown);
    }
    scene.lod_scale.to_bits().hash(&mut shown);
    let [origin_x, origin_y] = view.world_at([0.0, 0.0]);
    let mirror = editor(s).mirror(s, V2::new(1, 1));
    let settings = &s.ui.pcbnew;
    Some(Key {
        camera: [origin_x.to_bits(), origin_y.to_bits(), view.points_per_nm.to_bits(), view.rotation_deg.to_bits()],
        mirror: [mirror.x, mirror.y],
        pointer: pointer.map(f32::to_bits),
        project: s.engine_nonce,
        revision,
        board: std::ptr::from_ref(host.board) as usize,
        scene: scene.serial(),
        slots: scene.slots_stamp(),
        moved: scene.moved(),
        shown: shown.finish(),
        grid: s.grid(),
        grid_snapping: grid_snapping(s),
        grid_origin: editor(s).grid_origin(s),
        active_layer: s.active_layer().0,
        magnetic: [settings.editing_magnetic_pads, settings.editing_magnetic_tracks],
        magnetic_graphics: settings.editing_magnetic_graphics,
        all_layers: s.snap_all_layers(),
        extensions: s.ui.advanced.enable_extension_snaps,
    })
}

impl SnapCache {
    pub fn pointer(&self, s: &State) -> Option<V2> {
        let Some(key) = key(s) else { return pointer_snapped(s) };
        if let Some((held, snapped)) = self.held.borrow().as_ref()
            && *held == key
        {
            return Some(*snapped);
        }
        #[cfg(test)]
        self.computed.set(self.computed.get() + 1);
        let snapped = pointer_snapped(s)?;
        *self.held.borrow_mut() = Some((key, snapped));
        Some(snapped)
    }
}
