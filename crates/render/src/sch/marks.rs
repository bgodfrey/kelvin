use kelvin_engine::geom::V2;

use crate::hit::join;
use crate::scene::{Emphasis, Handle, LayerStyle, Scene, Shape};

use super::build::SheetLayers;

const MARK_GAP: i32 = 5_000;
const MARK_ARM: i32 = 12_700;

impl SheetLayers {
    pub fn mark_selection<'a>(&mut self, scene: &mut Scene, items: impl IntoIterator<Item = &'a [Handle]>) {
        if !self.belong_to(scene) {
            return;
        }
        for handle in self.marks.drain(..).rev() {
            scene.remove(handle);
        }
        let boxes: Vec<(V2, V2)> = items.into_iter().filter_map(|handles| handles.iter().filter(|&&h| !scene.is_backdrop(h)).filter_map(|&h| scene.bounds(h)).reduce(join)).collect();
        if boxes.is_empty() {
            return;
        }
        let layer = match self.mark_layer {
            Some(layer) => layer,
            None => {
                let [r, g, b, _] = self.mark_color;
                let layer = scene.add_layer(LayerStyle { color: [r, g, b], opacity: 1.0, visible: true });
                scene.layers[layer.index()].backdrop = true;
                self.order.push(((usize::MAX, false), layer));
                scene.set_layer_order(&self.order.iter().map(|&(_, layer)| layer).collect::<Vec<_>>());
                self.mark_layer = Some(layer);
                layer
            }
        };
        for (lo, hi) in boxes {
            let (lo, hi) = (lo - V2::new(MARK_GAP, MARK_GAP), hi + V2::new(MARK_GAP, MARK_GAP));
            let arm = ((hi.x - lo.x).min(hi.y - lo.y) / 3).min(MARK_ARM);
            for (corner, x, y) in [(lo, arm, arm), (V2::new(hi.x, lo.y), -arm, arm), (V2::new(lo.x, hi.y), arm, -arm), (hi, -arm, -arm)] {
                for end in [corner + V2::new(x, 0), corner + V2::new(0, y)] {
                    let handle = scene.insert(layer, &Shape::Hairline { a: corner, b: end });
                    scene.set_emphasis(handle, Emphasis::Keep);
                    self.marks.push(handle);
                }
            }
        }
    }
}
