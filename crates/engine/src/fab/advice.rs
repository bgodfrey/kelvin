use crate::geom::convert_basic_shapes_to_polygon::{transform_arc_to_polygon, transform_circle_to_polygon, transform_oval_to_polygon};
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::pad_bbox;
use crate::pcb::item_polygons::pad_to_polygon;
use crate::pcb::layer::{copper_stack, PcbLayerId, B_CU, B_SILKS, F_CU, F_SILKS};
use crate::pcb::text::FieldId;
use crate::pcb::track::BoardTrack;
use crate::pcb::zone::Zone;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;

use super::checks::{Check, Level};

pub fn advice_checks(board: &Board) -> Vec<Check> {
    let mut checks = Vec::new();
    if let Some(check) = reference_text(board) {
        checks.push(check);
    }
    if let Some(check) = vias_in_pads(board) {
        checks.push(check);
    }
    if let Some(check) = copper_balance(board) {
        checks.push(check);
    }
    checks
}

fn reference_text(board: &Board) -> Option<Check> {
    let mut named: Vec<String> = Vec::new();
    for footprint in &board.footprints {
        if footprint.pads.is_empty() || footprint.excluded_from_bom_for_variant(&board.current_variant) {
            continue;
        }
        let Some(field) = footprint.fields.iter().find(|field| field.id == FieldId::Reference) else {
            continue;
        };
        if field.text.base.text.trim().is_empty() {
            continue;
        }
        if !field.text.base.visible || !matches!(field.text.layer, F_SILKS | B_SILKS) {
            named.push(field.text.base.text.clone());
        }
    }
    if named.is_empty() {
        return None;
    }
    named.sort_by(|a, b| str_num_cmp_ignore_case(a, b));
    let total = named.len();
    let shown: Vec<String> = named.into_iter().take(10).collect();
    let mut detail = format!("the reference designators will not be on the silkscreen: {}", shown.join(", "));
    if total > 10 {
        detail.push_str(&format!(" +{} more", total - 10));
    }
    Some(Check::new(Level::Warn, "Reference text", detail))
}

pub(super) struct ViaInPad {
    pub via: crate::kiid::Kiid,
    pub pad: crate::kiid::Kiid,
    pub at: crate::geom::V2,
    pub label: String,
}

pub(super) fn vias_inside_pads(board: &Board) -> Vec<ViaInPad> {
    let pads: Vec<_> = board
        .footprints
        .iter()
        .flat_map(|footprint| footprint.pads.iter().map(move |pad| (footprint, pad, pad_bbox(pad, board.design.max_error))))
        .collect();
    let layers = copper_layers(board);
    let mut found = Vec::new();
    for item in board.tracks.iter() {
        let BoardTrack::Via(via) = item else {
            continue;
        };
        let hit = pads.iter().find(|(_, pad, bbox)| {
            bbox.contains(via.pos)
                && layers.iter().any(|&layer| via.is_on_layer(layer, board) && pad.is_on_layer(layer))
                && pad.hit_test(via.pos, 0, board.design.max_error)
        });
        if let Some((footprint, pad, _)) = hit {
            found.push(ViaInPad { via: via.uuid, pad: pad.uuid, at: via.pos, label: format!("{} pad {}", footprint.reference(), pad.number) });
        }
    }
    found
}

pub(super) fn via_pad_hits(board: &Board) -> (usize, Vec<String>) {
    let found = vias_inside_pads(board);
    (found.len(), found.into_iter().take(6).map(|hit| hit.label).collect())
}

fn vias_in_pads(board: &Board) -> Option<Check> {
    let (count, named) = via_pad_hits(board);
    if count == 0 {
        return None;
    }
    let mut detail = if count == 1 {
        format!("1 via is inside a pad: {}", named.join(", "))
    } else {
        format!("{} vias are inside pads: {}", count, named.join(", "))
    };
    if count > 6 {
        detail.push_str(&format!(" +{} more", count - 6));
    }
    detail.push_str(". The solder can run down a via in a pad unless the fab fills and caps it");
    Some(Check::new(Level::Info, "Vias in pads", detail))
}

fn copper_layers(board: &Board) -> Vec<PcbLayerId> {
    if board.copper_layer_count <= 1 {
        vec![F_CU]
    } else {
        copper_stack(board.copper_layer_count)
    }
}

fn add_zone(zone: &Zone, layer: PcbLayerId, buffer: &mut ShapePolySet) {
    if zone.is_rule_area {
        return;
    }
    let Some(fill) = zone.fills.get(&layer) else {
        return;
    };
    for chain in &fill.outlines {
        let outline = buffer.new_outline();
        for &point in &chain.points {
            buffer.append(point, outline, -1);
        }
    }
}

fn copper_balance(board: &Board) -> Option<Check> {
    let (closed, outline_set) = board_polygon_outlines(board, false);
    if !closed || outline_set.outline_count() == 0 {
        return None;
    }
    let board_area = outline_set.area();
    if board_area <= 0.0 {
        return None;
    }
    let layers = copper_layers(board);
    let mut percents: Vec<(PcbLayerId, i64)> = Vec::new();
    for &layer in &layers {
        let mut buffer = ShapePolySet::new();
        for zone in board.zones.iter() {
            add_zone(zone, layer, &mut buffer);
        }
        for footprint in &board.footprints {
            for zone in &footprint.zones {
                add_zone(zone, layer, &mut buffer);
            }
            for pad in footprint.pads.iter().filter(|pad| pad.is_on_layer(layer)) {
                pad_to_polygon(pad, &mut buffer, layer, 0, board.design.max_error, ErrorLoc::Inside, board.design.max_error);
            }
        }
        for drawing in board.drawings.iter().chain(board.footprints.iter().flat_map(|footprint| &footprint.drawings)) {
            if let Drawing::Shape(shape) = drawing
                && shape.layer == layer
            {
                shape.base.transform_shape_to_polygon(&mut buffer, 0, board.design.max_error, ErrorLoc::Inside, false);
            }
        }
        for item in board.tracks.iter() {
            match item {
                BoardTrack::Track(track) if track.layer == layer => {
                    if let Some(mid) = track.mid {
                        transform_arc_to_polygon(&mut buffer, track.start, mid, track.end, track.width, board.design.max_error, ErrorLoc::Inside);
                    } else {
                        transform_oval_to_polygon(&mut buffer, track.start, track.end, track.width, board.design.max_error, ErrorLoc::Inside, 0);
                    }
                }
                BoardTrack::Via(via) if via.is_on_layer(layer, board) && !via.conditionally_flashed(layer) => {
                    let radius = via.width(layer) / 2;
                    if radius > 0 {
                        transform_circle_to_polygon(&mut buffer, via.pos, radius, board.design.max_error, ErrorLoc::Inside);
                    }
                }
                _ => {}
            }
        }
        buffer.simplify();
        buffer.boolean_intersection(&outline_set);
        let percent = (buffer.area() * 100.0 / board_area).round() as i64;
        percents.push((layer, percent.clamp(0, 100)));
    }
    let mut detail = percents.iter().map(|(layer, percent)| format!("{} {} %", layer.name(), percent)).collect::<Vec<_>>().join(", ");
    let level = if layers.len() > 1 {
        let front = percents.iter().find(|(layer, _)| *layer == F_CU).map(|(_, percent)| *percent).unwrap_or(0);
        let back = percents.iter().find(|(layer, _)| *layer == B_CU).map(|(_, percent)| *percent).unwrap_or(0);
        let differ = (front - back).abs();
        if differ > 30 {
            detail.push_str(&format!("; the outer layers differ by {} points, which can bow the board in the oven. A fab can add copper thieving", differ));
            Level::Warn
        } else {
            Level::Info
        }
    } else {
        Level::Info
    };
    let unfilled = board.zones.iter().any(|zone| !zone.is_rule_area && !zone.is_filled);
    if unfilled {
        detail.push_str("; zones not refilled: the numbers leave out pours that are not filled");
    }
    Some(Check::new(level, "Copper balance", detail))
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use crate::geom::V2;
    use crate::kiid::Kiid;
    use crate::pcb::board::Board;
    use crate::pcb::layer::{Lset, F_CU};
    use crate::pcb::polyline::LineChain;
    use crate::pcb::track::{BoardTrack, Track};
    use crate::pcb::zone::{Zone, ZoneFill};

    use super::advice_checks;
    use super::super::checks::Level;

    fn row(board: &Board, title: &str) -> (Level, String) {
        let checks = advice_checks(board);
        let check = checks.iter().find(|check| check.title == title).unwrap_or_else(|| panic!("no {title} row in {checks:#?}"));
        (check.level, check.detail.clone())
    }

    #[test]
    fn a_hidden_reference_is_named() {
        let footprint = |n: u32, reference: &str, layer: &str, hide: bool| {
            let hidden = if hide { " (hide yes)" } else { "" };
            format!(
                "(footprint \"R_0402_1005Metric\" (layer \"F.Cu\") (uuid \"aaaaaaaa-0000-4000-8000-{n:012}\") (at {} 5) (attr smd) \
                 (property \"Reference\" \"{reference}\" (at 0 -1 0) (layer \"{layer}\"){hidden} (uuid \"aaaaaaaa-0000-4000-8000-{r:012}\")) \
                 (property \"Value\" \"10k\" (at 0 1 0) (layer \"F.Fab\") (uuid \"aaaaaaaa-0000-4000-8000-{v:012}\")) \
                 (pad \"1\" smd rect (at 0 0) (size 0.5 0.5) (layers \"F.Cu\")))",
                n * 2,
                r = n * 100 + 1,
                v = n * 100 + 2
            )
        };
        let items = [
            footprint(1, "R1", "F.SilkS", false),
            footprint(2, "R2", "F.SilkS", true),
            footprint(3, "R3", "F.Fab", false),
        ];
        let items: Vec<&str> = items.iter().map(String::as_str).collect();
        let (_, board) = super::super::house_rules::tests::board("advice-reference", None, &items);
        assert_eq!(
            row(&board, "Reference text"),
            (Level::Warn, "the reference designators will not be on the silkscreen: R2, R3".to_string())
        );
    }

    #[test]
    fn a_via_on_a_pad_centre_is_counted_and_one_beside_it_is_not() {
        let pad = "(footprint \"Pad\" (layer \"F.Cu\") (uuid \"bbbbbbbb-0000-4000-8000-000000000001\") (at 0 0) (attr smd) \
                   (property \"Reference\" \"U1\" (at 0 -1 0) (layer \"F.SilkS\") (uuid \"bbbbbbbb-0000-4000-8000-000000000002\")) \
                   (property \"Value\" \"x\" (at 0 1 0) (layer \"F.Fab\") (uuid \"bbbbbbbb-0000-4000-8000-000000000003\")) \
                   (pad \"1\" smd circle (at 0 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\" \"F.Paste\")))";
        let via = |n: u32, x: f64, y: f64| {
            format!("(via (at {x} {y}) (size 0.45) (drill 0.2) (layers \"F.Cu\" \"B.Cu\") (net \"A\") (uuid \"bbbbbbbb-0000-4000-8000-{n:012}\"))")
        };
        let vias = [via(4, 0.0, 0.0), via(5, 0.8, 0.0), via(6, 0.4, 0.4)];
        let items: Vec<&str> = std::iter::once(pad).chain(vias.iter().map(String::as_str)).collect();
        let (_, board) = super::super::house_rules::tests::board("advice-via-pad", None, &items);
        assert_eq!(
            row(&board, "Vias in pads"),
            (
                Level::Info,
                "1 via is inside a pad: U1 pad 1. The solder can run down a via in a pad unless the fab fills and caps it".to_string()
            )
        );
    }

    fn half_poured() -> Board {
        half_poured_beside("advice-copper", &[])
    }

    fn half_poured_beside(name: &str, items: &[&str]) -> Board {
        let (_, mut board) = super::super::house_rules::tests::board(name, None, items);
        let mut chain = LineChain::default();
        for point in [V2::new(0, 0), V2::new(20_000_000, 0), V2::new(20_000_000, 30_000_000), V2::new(0, 30_000_000)] {
            chain.append(point);
        }
        chain.closed = true;
        let mut zone = Zone::new();
        zone.layers = Lset::of(&[F_CU]);
        zone.is_filled = true;
        zone.outline = vec![chain.clone()];
        zone.fills = BTreeMap::from([(F_CU, ZoneFill { outlines: vec![chain], islands: BTreeSet::from([0]) })]);
        board.zones = vec![zone.into()];
        board
    }

    #[test]
    fn coverage_of_a_half_poured_square() {
        let board = half_poured();
        assert_eq!(
            row(&board, "Copper balance"),
            (
                Level::Warn,
                "F.Cu 50 %, B.Cu 0 %; the outer layers differ by 50 points, which can bow the board in the oven. A fab can add copper thieving".to_string()
            )
        );
    }

    #[test]
    fn copper_drawn_as_a_shape_counts() {
        let drawn = "(gr_rect (start 0 0) (end 20 30) (stroke (width 0) (type solid)) (fill yes) (layer \"B.Cu\") (uuid \"dddddddd-0000-4000-8000-000000000001\"))";
        let board = half_poured_beside("advice-copper-drawn", &[drawn]);
        assert_eq!(row(&board, "Copper balance"), (Level::Info, "F.Cu 50 %, B.Cu 50 %".to_string()));
    }

    #[test]
    fn overlapping_copper_counts_once() {
        let mut board = half_poured();
        let uuid = |n: u32| Kiid::parse(&format!("cccccccc-0000-4000-8000-{n:012}")).unwrap();
        *board.tracks = vec![BoardTrack::Track(Track {
            start: V2::new(2_000_000, 15_000_000),
            mid: None,
            end: V2::new(18_000_000, 15_000_000),
            width: 1_000_000,
            layer: F_CU,
            has_solder_mask: false,
            local_solder_mask_margin: None,
            net: 0,
            locked: false,
            uuid: uuid(1),
        })];
        assert_eq!(
            row(&board, "Copper balance"),
            (
                Level::Warn,
                "F.Cu 50 %, B.Cu 0 %; the outer layers differ by 50 points, which can bow the board in the oven. A fab can add copper thieving".to_string()
            )
        );
    }
}
