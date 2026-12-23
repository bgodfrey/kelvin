use kelvin_engine::geom::V2;

use super::{Handle, LayerId, LayerStyle, Scene};
use crate::encode::GpuTri;

impl Scene {
    pub fn overlay_layers(&mut self, count: usize) -> Vec<LayerId> {
        let mut found: Vec<LayerId> = self.layers.iter().enumerate().filter(|(_, layer)| layer.overlay).map(|(at, _)| LayerId(at as u32)).take(count).collect();
        while found.len() < count {
            let id = self.add_layer(LayerStyle { color: [1.0; 3], opacity: 1.0, visible: true });
            self.layers[id.0 as usize].overlay = true;
            found.push(id);
        }
        found
    }

    pub fn insert_triangles(&mut self, layer: LayerId, triangles: &[([V2; 3], u32)]) -> Handle {
        let id = self.new_slot();
        self.scratch_prims.clear();
        self.scratch_tris.clear();
        self.scratch_tris.extend(triangles.iter().map(|(corners, edges)| GpuTri { v: corners.map(|at| [at.x, at.y]), edges: *edges, shape: id }));
        self.place(layer, id, None)
    }
}
