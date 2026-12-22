use std::sync::{Arc, OnceLock};

use crate::geom::box2::Box2I;
use crate::geom::shape::ShapeRef;
use crate::geom::vector2d::V2;

use super::super::connectivity::algo::zone_layer_items;
use super::super::connectivity::items::ZoneLayer;
use super::super::expr::item::ItemId;
use super::super::expr::ExprBoard;
use super::super::layer::PcbLayerId;
use super::item_props::zone_of;
use super::rtree::{box_query_hits, box_query_outline, DrcRtree};

pub struct CopperZone {
    item: ItemId,
    indexed: Option<Vec<(PcbLayerId, Vec<Arc<ZoneLayer>>)>>,
    tree: OnceLock<DrcRtree>,
}

enum Nearest {
    Found(Option<(i32, V2)>),
    Tied,
}

fn query_box(bbox: &Box2I) -> [i32; 4] {
    [bbox.x(), bbox.y(), bbox.right(), bbox.bottom()]
}

fn nearest(layers: &[Arc<ZoneLayer>], query: [i32; 4], ref_shape: ShapeRef, clearance: i32) -> Nearest {
    let mut best: Option<(i32, V2)> = None;
    let mut best_tied = false;
    let mut touching: Option<V2> = None;
    let mut touching_tied = false;
    for layer in layers {
        layer.any_triangle(query, |tri| {
            let mut actual = 0;
            let mut pos = V2::default();
            if !ref_shape.collide(&ShapeRef::Tri(tri), clearance, Some(&mut actual), Some(&mut pos)) {
                return false;
            }
            if actual <= 0 {
                match touching {
                    None => touching = Some(pos),
                    Some(first) => touching_tied |= first != pos,
                }
            }
            match best {
                Some((least, _)) if actual > least => {}
                Some((least, at)) if actual == least => best_tied |= at != pos,
                _ => {
                    best = Some((actual, pos));
                    best_tied = false;
                }
            }
            false
        });
    }
    match touching {
        Some(_) if touching_tied => Nearest::Tied,
        Some(pos) => Nearest::Found(Some((0, pos))),
        None if best_tied => Nearest::Tied,
        None => Nearest::Found(best.map(|(actual, pos)| (actual.max(0), pos))),
    }
}

impl CopperZone {
    pub fn new(board: &ExprBoard, item: ItemId) -> Option<CopperZone> {
        let zone = zone_of(board.board, item)?;
        let layers: Vec<PcbLayerId> = zone.layers.seq().into_iter().filter(|layer| layer.is_copper()).collect();
        let indexed = match item {
            ItemId::Zone(index) => layers
                .iter()
                .filter(|layer| zone.fills.contains_key(*layer))
                .map(|&layer| {
                    let fill = board.zone_fill(item, layer);
                    let items = zone_layer_items(board.board, index as usize, layer);
                    let triangles = (0..fill.triangulated_poly_count() as i32).map(|poly| fill.triangulated_polygon(poly).get_triangle_count()).sum::<usize>();
                    let same = items.iter().all(|zone_layer| Arc::ptr_eq(zone_layer.fill(), &fill));
                    let counted = items.iter().map(|zone_layer| zone_layer.indexed_triangles()).sum::<Option<usize>>();
                    (same && counted == Some(triangles)).then_some((layer, items))
                })
                .collect::<Option<Vec<_>>>(),
            _ => None,
        };
        Some(CopperZone { item, indexed, tree: OnceLock::new() })
    }

    fn tree(&self, board: &ExprBoard) -> &DrcRtree {
        self.tree.get_or_init(|| {
            let mut tree = DrcRtree::new();
            let zone = zone_of(board.board, self.item).expect("a copper zone query names a zone");
            for layer in zone.layers.seq() {
                if layer.is_copper() {
                    tree.insert(board, self.item, layer, 0, false);
                }
            }
            tree
        })
    }

    fn layer(&self, layer: PcbLayerId) -> Option<&[Arc<ZoneLayer>]> {
        let indexed = self.indexed.as_ref()?;
        Some(indexed.iter().find(|(on, _)| *on == layer).map_or(&[][..], |(_, items)| &items[..]))
    }

    pub fn query_colliding_actual(&self, board: &ExprBoard, bbox: &Box2I, ref_shape: ShapeRef, layer: PcbLayerId, clearance: i32) -> Option<(i32, V2)> {
        if let Some(items) = self.layer(layer) {
            let mut query = *bbox;
            query.inflate_by(clearance);
            if let Nearest::Found(found) = nearest(items, query_box(&query), ref_shape, clearance) {
                return found;
            }
        }
        self.tree(board).query_colliding_actual(bbox, ref_shape, layer, clearance)
    }

    pub fn query_colliding_box(&self, board: &ExprBoard, bbox: &Box2I, ref_shape: ShapeRef, layer: PcbLayerId) -> bool {
        let Some(items) = self.layer(layer) else { return self.tree(board).query_colliding_box(bbox, ref_shape, layer) };
        let outline = box_query_outline(ref_shape);
        items.iter().any(|item| item.any_triangle(query_box(bbox), |tri| box_query_hits(outline, ref_shape, ShapeRef::Tri(tri))))
    }

    pub fn has_object_at(&self, board: &ExprBoard, point: V2, layer: PcbLayerId, clearance: i32) -> bool {
        let Some(items) = self.layer(layer) else { return !self.tree(board).objects_at(point, layer, clearance).is_empty() };
        let query = [point.x - clearance, point.y - clearance, point.x + clearance, point.y + clearance];
        items.iter().any(|item| item.any_triangle(query, |_| true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::shape_circle::ShapeCircle;
    use crate::pcb::drc::job::DrcBoard;
    use crate::pcb::layer::F_CU;

    fn comb(turn: usize, origin: (i32, i32)) -> String {
        let outline = [(0, 0), (10, 0), (10, 10), (9, 10), (9, 2), (7, 2), (7, 10), (6, 10), (6, 2), (4, 2), (4, 10), (3, 10), (3, 2), (1, 2), (1, 10), (0, 10)];
        outline
            .iter()
            .map(|&(x, y)| {
                let (x, y) = (0..turn).fold((x, y), |(x, y), _| (10 - y, x));
                format!("(xy {} {}) ", origin.0 + x, origin.1 + y)
            })
            .collect()
    }

    #[test]
    fn zone_queries_on_the_shared_triangle_index_equal_the_kicad_rtree_also_where_triangles_tie() {
        let zones: String = (0..4)
            .map(|turn| {
                let points = comb(turn, (100 + 20 * turn as i32, 100));
                format!(
                    "(zone (net 0) (net_name \"\") (layer \"F.Cu\") (uuid \"cccccccc-0000-4000-8000-00000000000{turn}\") (hatch edge 0.5)\n\
                     (connect_pads (clearance 0)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))\n\
                     (polygon (pts {points})) (filled_polygon (layer \"F.Cu\") (pts {points})))\n"
                )
            })
            .collect();
        let text = format!(
            "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\") (general (thickness 1.6)) (paper \"A4\")\n\
             (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) (net 0 \"\")\n{zones})"
        );
        let drc = DrcBoard::from_board(crate::pcb::parse_board(&text).unwrap());
        let board = drc.expr_board();
        let (mut ties, mut probes) = (0, 0);
        for turn in 0..4u32 {
            let item = ItemId::Zone(turn);
            let query = CopperZone::new(&board, item).unwrap();
            let items = query.layer(F_CU).expect("a filled board zone is queried on its triangle index");
            assert!(!items.is_empty());
            let mut tree = DrcRtree::new();
            tree.insert(&board, item, F_CU, 0, false);
            let left = (100 + 20 * turn as i32 - 2) * 1_000_000;
            for i in 0..=56 {
                for j in 0..=56 {
                    let circle = ShapeCircle::new(V2::new(left + i * 250_000, 98 * 1_000_000 + j * 250_000), 100_000);
                    let shape = ShapeRef::Circle(&circle);
                    let bbox = circle.bbox(0);
                    for clearance in [0, 500_000, 1_200_000] {
                        let mut reach = bbox;
                        reach.inflate_by(clearance);
                        ties += matches!(nearest(items, query_box(&reach), shape, clearance), Nearest::Tied) as usize;
                        probes += 1;
                        assert_eq!(query.query_colliding_actual(&board, &bbox, shape, F_CU, clearance), tree.query_colliding_actual(&bbox, shape, F_CU, clearance));
                    }
                    assert_eq!(query.query_colliding_box(&board, &bbox, shape, F_CU), tree.query_colliding_box(&bbox, shape, F_CU));
                    assert_eq!(query.has_object_at(&board, circle.center(), F_CU, 300_000), !tree.objects_at(circle.center(), F_CU, 300_000).is_empty());
                }
            }
        }
        assert!(ties > 100, "{ties} of {probes} probes tie between triangles, so the fallback runs");
    }
}
