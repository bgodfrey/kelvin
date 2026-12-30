// Port of KiCad 10.0.8 pcbnew/pcbexpr_functions.cpp. The results that KiCad defers with SetDeferredEval are computed
// when the function runs.

use std::sync::Arc;

use crate::geom::shape::{ErrorLoc, Shape, ShapeRef};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::libeval::units::wild_compare_string;
use crate::libeval::value::Value;
use crate::libeval::vm::{FuncCall, VarRef};
use crate::properties::ItemRef;

use super::super::component_class::wx_split;
use super::super::drc::dp_suffix::match_dp_suffix;
use super::super::drc::geometry::flash_layer;
use super::super::drc::item_props::is_connected;
use super::super::item::{PCB_FOOTPRINT_T, PCB_PAD_T, PCB_VIA_T, PCB_ZONE_T};
use super::super::plot::layer_outlines::{footprint_pads_to_poly_set, transform_fp_shapes_to_poly_set};
use super::super::layer::{Lset, PcbLayerId, B_CU, B_SILKS, F_CU, F_SILKS, UNDEFINED_LAYER};
use super::super::pad::PadAttrib;
use super::super::track::{Via, ViaType};
use super::item::ItemId;
use super::memo::CourtyardSide;
use super::resolver::object_of;
use super::{ExprBoard, PcbContext, PcbExpr};

type Func = fn(&mut PcbContext, Option<&dyn VarRef<PcbExpr>>);

const FUNCTIONS: &[(&str, Func, bool)] = &[
    ("existsonlayer", exists_on_layer, false),
    ("isplated", is_plated, false),
    ("insidecourtyard", intersects_courtyard, true),
    ("insidefrontcourtyard", intersects_front_courtyard, true),
    ("insidebackcourtyard", intersects_back_courtyard, true),
    ("intersectscourtyard", intersects_courtyard, true),
    ("intersectsfrontcourtyard", intersects_front_courtyard, true),
    ("intersectsbackcourtyard", intersects_back_courtyard, true),
    ("insidearea", intersects_keepout, true),
    ("intersectsarea", intersects_area, true),
    ("intersectskeepout", intersects_keepout, true),
    ("enclosedbyarea", enclosed_by_area, true),
    ("ismicrovia", is_micro_via, false),
    ("isblindvia", is_blind_via, false),
    ("isburiedvia", is_buried_via, false),
    ("isblindburiedvia", is_blind_buried_via, false),
    ("memberof", member_of_group, false),
    ("memberofgroup", member_of_group, false),
    ("memberoffootprint", member_of_footprint, false),
    ("memberofsheet", member_of_sheet, false),
    ("memberofsheetorchildren", member_of_sheet_or_children, false),
    ("fromto", from_to, false),
    ("iscoupleddiffpair", is_coupled_diff_pair, false),
    ("indiffpair", in_diff_pair, false),
    ("getfield", get_field, false),
    ("hasnetclass", has_netclass, false),
    ("hasnetchain", has_net_chain, false),
    ("innetchain", in_net_chain, false),
    ("innetchainclass", in_net_chain_class, false),
    ("hasexactnetclass", has_exact_netclass, false),
    ("hascomponentclass", has_component_class, false),
];

pub const SIGNATURES: &[&str] = &[
    "existsOnLayer('x')",
    "isPlated()",
    "insideCourtyard('x') DEPRECATED",
    "insideFrontCourtyard('x') DEPRECATED",
    "insideBackCourtyard('x') DEPRECATED",
    "intersectsCourtyard('x')",
    "intersectsFrontCourtyard('x')",
    "intersectsBackCourtyard('x')",
    "insideArea('x') DEPRECATED",
    "intersectsArea('x')",
    "intersectsKeepout('x')",
    "enclosedByArea('x')",
    "isMicroVia()",
    "isBlindVia()",
    "isBuriedVia()",
    "isBlindBuriedVia()",
    "memberOf('x') DEPRECATED",
    "memberOfGroup('x')",
    "memberOfFootprint('x')",
    "memberOfSheet('x')",
    "memberOfSheetOrChildren('x')",
    "fromTo('x','y')",
    "isCoupledDiffPair()",
    "inDiffPair('x')",
    "getField('x')",
    "hasNetclass('x')",
    "hasExactNetclass('x')",
    "hasComponentClass('x')",
];

pub fn get(lower_name: &str) -> Option<FuncCall<PcbExpr>> {
    FUNCTIONS.iter().find(|(name, _, _)| *name == lower_name).map(|&(_, func, _)| {
        Arc::new(move |ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>| func(ctx, vref)) as FuncCall<PcbExpr>
    })
}

pub fn is_geometry_dependent(lower_name: &str) -> bool {
    FUNCTIONS.iter().any(|(name, _, geometry)| *name == lower_name && *geometry)
}

fn push_number(ctx: &mut PcbContext, value: bool) {
    ctx.push(Arc::new(Value::from_f64(if value { 1.0 } else { 0.0 })));
}

struct StringArgument(Arc<Value>);

impl std::ops::Deref for StringArgument {
    type Target = str;

    fn deref(&self) -> &str {
        self.0.as_str()
    }
}

fn string_argument(ctx: &mut PcbContext, message: &str) -> Option<StringArgument> {
    let arg = StringArgument(ctx.pop());
    if arg.is_empty() {
        if ctx.has_error_callback() {
            ctx.report_error(message);
        }
        push_number(ctx, false);
        return None;
    }
    Some(arg)
}

fn board_and_item<'b>(ctx: &PcbContext<'b>, vref: Option<&dyn VarRef<PcbExpr>>) -> Option<(&'b ExprBoard<'b>, ItemId)> {
    let item = object_of(ctx, vref)?;
    Some((ctx.env.board?, item))
}

fn from_to(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    let item = object_of(ctx, vref);
    let to = ctx.pop();
    let from = ctx.pop();
    let on_path = match (item, ctx.env.board) {
        (Some(item), Some(board)) => board.is_on_from_to_path(item, from.as_str(), to.as_str()),
        _ => false,
    };
    push_number(ctx, on_path);
}

fn exists_on_layer(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    let item = object_of(ctx, vref);
    let layer_name = StringArgument(ctx.pop());
    let Some((board, item)) = item.and_then(|item| Some((ctx.env.board?, item))) else {
        push_number(ctx, false);
        return;
    };
    if layer_name.is_empty() {
        if ctx.has_error_callback() {
            ctx.report_error("Missing layer name argument to existsOnLayer().");
        }
        push_number(ctx, false);
        return;
    }
    let choices = board.layer_choices.clone();
    let mask = choices.matching(&layer_name);
    let result = if ctx.has_error_callback() {
        if !choices.any_match(&layer_name) {
            ctx.report_error(&format!("Unrecognized layer '{}'", &*layer_name));
        }
        mask.seq().any(|layer| item.is_on_layer(board.board, layer))
    } else {
        item.layer_set(board.board).and(mask).any()
    };
    push_number(ctx, result);
}

fn is_plated(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    let result = board_and_item(ctx, vref).is_some_and(|(board, item)| match item.view(board.board) {
        ItemRef::Pad(pad) => pad.attribute == PadAttrib::Pth,
        ItemRef::Via(_) => true,
        _ => false,
    });
    push_number(ctx, result);
}

pub(crate) fn test_footprint_selector(board: &ExprBoard, footprint: usize, selector: &str) -> bool {
    let fp = &board.board.footprints[footprint];
    if selector.is_empty() {
        return false;
    }
    let class = b"${CLASS:";
    if selector.ends_with('}') && selector.as_bytes().get(..class.len()).is_some_and(|head| head.eq_ignore_ascii_case(class)) {
        board.component_class(footprint).contains_class_name(&selector[class.len()..selector.len() - 1])
    } else if wild_compare_string(selector, &fp.reference(), true) {
        true
    } else {
        selector.contains(':') && wild_compare_string(selector, &fp.fpid.format(), true)
    }
}

pub(crate) fn collides_with_courtyard(board: &ExprBoard, item: ItemId, thin: Option<&Shape>, layer: PcbLayerId, footprint: usize, side: PcbLayerId) -> bool {
    let courtyard = board.courtyard(footprint, side);
    if courtyard.outline_count() == 0 {
        return false;
    }
    let bbox = thin.map_or_else(|| board.bounding_box(item), |shape| shape.as_ref().bbox(0));
    if !courtyard.bbox(0).intersects(&bbox) {
        return false;
    }
    if let Some(shape) = thin {
        return courtyard.collide_shape(shape.as_ref(), 0, None, None);
    }
    if item.kicad_type(board.board) == PCB_ZONE_T {
        return courtyard.collide_shape(ShapeRef::PolySet(&board.zone_outline(item)), 0, None, None);
    }
    courtyard.collide_shape(board.effective_shape(item, layer).as_ref(), 0, None, None)
}

fn search_footprints_near_item(
    board: &ExprBoard,
    selector: &str,
    ctx: &PcbContext,
    item: ItemId,
    mut test: impl FnMut(usize) -> bool,
) -> bool {
    let footprint_in = |slot: usize| match ctx.env.item(slot) {
        Some(ItemId::Footprint(index)) => Some(index as usize),
        _ => None,
    };
    match selector {
        "A" => return footprint_in(0).is_some_and(&mut test),
        "B" => return footprint_in(1).is_some_and(&mut test),
        _ => {}
    }
    let mut found = false;
    let mut near = board.bounding_box(item);
    if let Some(replaced) = ctx.env.thin_edge(item) {
        near.merge(&replaced.as_ref().as_ref().bbox(0));
    }
    board.query_courtyard_index(&near, |footprint| {
        if test_footprint_selector(board, footprint, selector) && test(footprint) {
            found = true;
            return false;
        }
        true
    });
    found
}

fn courtyard_function(
    ctx: &mut PcbContext,
    vref: Option<&dyn VarRef<PcbExpr>>,
    name: &str,
    which: CourtyardSide,
    sides: fn(bool) -> &'static [PcbLayerId],
) {
    let Some(selector) = string_argument(ctx, &format!("Missing footprint argument (A, B, or reference designator) to {name}."))
    else {
        return;
    };
    let Some((board, item)) = board_and_item(ctx, vref) else {
        push_number(ctx, false);
        return;
    };
    let layer = ctx.env.layer;
    let thin = ctx.env.thin_edge(item);
    let transient = board.is_transient(item) || thin.is_some();
    let memoize = !transient && !matches!(&*selector, "A" | "B");
    let key = (item, selector.to_string(), layer, ctx.env.constraint);
    if memoize {
        if let Some(whole) = board.memo.courtyard_results[which as usize].get(&key) {
            push_number(ctx, whole);
            return;
        }
    }
    let result = search_footprints_near_item(board, &selector, ctx, item, |footprint| {
        if !transient {
            if let Some(cached) = board.memo.courtyard[which as usize].get(&(footprint, item)) {
                return cached;
            }
        }
        let flipped = board.board.footprints[footprint].is_flipped();
        let hit = sides(flipped).iter().any(|&side| collides_with_courtyard(board, item, thin.as_deref(), layer, footprint, side));
        if !transient {
            board.memo.courtyard[which as usize].insert((footprint, item), hit);
        }
        hit
    });
    if memoize {
        board.memo.courtyard_results[which as usize].insert(key, result);
    }
    push_number(ctx, result);
}

fn intersects_courtyard(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    courtyard_function(ctx, vref, "intersectsCourtyard()", CourtyardSide::Any, |_| &[F_CU, B_CU]);
}

fn intersects_front_courtyard(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    courtyard_function(ctx, vref, "intersectsFrontCourtyard()", CourtyardSide::Front, |flipped| if flipped { &[B_CU] } else { &[F_CU] });
}

fn intersects_back_courtyard(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    courtyard_function(ctx, vref, "intersectsBackCourtyard()", CourtyardSide::Back, |flipped| if flipped { &[F_CU] } else { &[B_CU] });
}

fn collides_with_area(
    ctx: &mut PcbContext,
    board: &ExprBoard,
    item: ItemId,
    layer: PcbLayerId,
    area: ItemId,
    area_layers: Lset,
    for_keepout: bool,
) -> bool {
    let area_bbox = board.bounding_box(area);
    let area_outline = board.deflated_zone_outline(area);
    let item_type = item.kicad_type(board.board);
    let collides = |shape: ShapeRef| area_outline.collide_shape(shape, 0, None, None);
    if ctx.env.is_hole_proxy(item) {
        if item_type == PCB_PAD_T {
            return board.effective_hole_shape(item).is_some_and(|hole| collides(ShapeRef::Segment(&hole)));
        }
        if item_type == PCB_VIA_T {
            let overlap = item.layer_set(board.board).and(area_layers);
            if overlap.any() && (ctx.env.layer == UNDEFINED_LAYER || overlap.contains(ctx.env.layer)) {
                return board.effective_hole_shape(item).is_some_and(|hole| collides(ShapeRef::Segment(&hole)));
            }
        }
        return false;
    }
    if let ItemId::Footprint(footprint) = item {
        let footprint = footprint as usize;
        if board.courtyards[footprint].is_malformed() {
            if ctx.has_error_callback() {
                ctx.report_error("Footprint's courtyard is not a single, closed shape.");
            }
            return false;
        }
        for (mask, side, message) in [
            (Lset::front_mask(), F_CU, "Footprint has no front courtyard."),
            (Lset::back_mask(), B_CU, "Footprint has no back courtyard."),
        ] {
            if !area_layers.and(mask).any() {
                continue;
            }
            let courtyard = board.courtyard(footprint, side);
            if courtyard.outline_count() == 0 {
                if ctx.has_error_callback() {
                    ctx.report_error(message);
                }
            } else if collides(ShapeRef::LineChain(courtyard.coutline(0))) {
                return true;
            }
        }
        return false;
    }
    if item_type == PCB_ZONE_T {
        if for_keepout {
            let ItemRef::Zone(zone) = item.view(board.board) else { unreachable!("a zone item is a zone") };
            let untriangulated = board.untriangulated_teardrops && zone.is_teardrop_area();
            return zone.is_filled && !untriangulated && board.zone_fill_collides(item, layer, &area_bbox, &area_outline);
        }
        return collides(ShapeRef::PolySet(&board.zone_outline(item)));
    }
    if !area_layers.contains(layer) {
        return false;
    }
    match ctx.env.thin_edge(item) {
        Some(shape) => collides(shape.as_ref().as_ref()),
        None => collides(board.effective_shape(item, layer).as_ref()),
    }
}

pub(crate) fn sniff_kiid(candidate: &str) -> bool {
    candidate.chars().count() == 36 && candidate.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

fn search_areas(board: &ExprBoard, selector: &str, ctx: &PcbContext) -> Vec<Option<ItemId>> {
    let zone_in = |slot: usize| ctx.env.item(slot).filter(|item| item.kicad_type(board.board) == PCB_ZONE_T);
    match selector {
        "A" => vec![zone_in(0)],
        "B" => vec![zone_in(1)],
        _ if sniff_kiid(selector) => match Kiid::parse(selector).and_then(|uuid| board.item_by_uuid(&uuid)) {
            Some(item) if item.kicad_type(board.board) == PCB_ZONE_T => vec![Some(item)],
            _ => Vec::new(),
        },
        _ => board.zones_named(selector).into_iter().map(Some).collect(),
    }
}

fn is_area_of_item(area: ItemId, item: ItemId) -> bool {
    area == item || matches!((area, item), (ItemId::FpZone { footprint, .. }, ItemId::Footprint(index)) if footprint == index)
}

fn do_intersects_area(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>, for_keepout: bool) {
    let name = if for_keepout { "intersectsKeepout()" } else { "intersectsArea()" };
    let Some(selector) = string_argument(ctx, &format!("Missing rule-area argument (A, B, or rule-area name) to {name}."))
    else {
        return;
    };
    let Some((board, item)) = board_and_item(ctx, vref) else {
        push_number(ctx, false);
        return;
    };
    let layer = ctx.env.layer;
    let transient = board.is_transient(item) || ctx.env.thin_edge(item).is_some();
    let memoize = !transient && !matches!(&*selector, "A" | "B");
    let key = (item, selector.to_string(), layer, ctx.env.constraint);
    if memoize {
        if let Some(whole) = board.memo.area_results.get(&key) {
            push_number(ctx, whole);
            return;
        }
    }
    let mut item_bbox = board.bounding_box(item);
    if let Some(replaced) = ctx.env.thin_edge(item) {
        item_bbox.merge(&replaced.as_ref().as_ref().bbox(0));
    }
    let mut result = false;
    for area in search_areas(board, &selector, ctx).into_iter().flatten() {
        if is_area_of_item(area, item) {
            continue;
        }
        let mut area_layers = area.layer_set(board.board);
        if ctx.env.constraint == DrcConstraintType::SilkClearance as i32
            && ((area_layers.contains(F_SILKS) && layer.is_front()) || (area_layers.contains(B_SILKS) && layer.is_back()))
        {
            area_layers.set(layer);
        }
        let common = area_layers.and(item.layer_set(board.board));
        if !common.any() || !board.bounding_box(area).intersects(&item_bbox) {
            continue;
        }
        let test_layers = if layer != UNDEFINED_LAYER { Lset::of(&[layer]) } else { common };
        let mut to_compute = Vec::new();
        let mut any = false;
        for test_layer in test_layers.ui_order() {
            match board.memo.area.get(&(area, item, test_layer)).filter(|_| !transient) {
                Some(true) => {
                    any = true;
                    break;
                }
                Some(false) => {}
                None => to_compute.push(test_layer),
            }
        }
        if !any {
            for test_layer in to_compute {
                let collides = collides_with_area(ctx, board, item, test_layer, area, area_layers, for_keepout);
                if !transient {
                    board.memo.area.insert((area, item, test_layer), collides);
                }
                any |= collides;
            }
        }
        if any {
            result = true;
            break;
        }
    }
    if memoize {
        board.memo.area_results.insert(key, result);
    }
    push_number(ctx, result);
}

fn intersects_keepout(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    do_intersects_area(ctx, vref, true);
}

fn intersects_area(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    do_intersects_area(ctx, vref, false);
}

fn footprint_to_poly_set(board: &ExprBoard, footprint: u32, layer: PcbLayerId, max_error: i32, buffer: &mut ShapePolySet) {
    let flashed = |pad: usize| flash_layer(board, ItemId::Pad { footprint, pad: pad as u32 }, layer);
    footprint_pads_to_poly_set(board.board, footprint as usize, buffer, layer, 0, max_error, ErrorLoc::Outside, flashed);
    transform_fp_shapes_to_poly_set(board.board, board.board.footprint(footprint), buffer, layer, 0, max_error, ErrorLoc::Outside, true, true, false);
}

fn enclosed_by_area(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    let Some(selector) = string_argument(ctx, "Missing rule-area argument (A, B, or rule-area name) to enclosedByArea().") else {
        return;
    };
    let Some((board, item)) = board_and_item(ctx, vref) else {
        push_number(ctx, false);
        return;
    };
    let layer = ctx.env.layer;
    let candidate = ctx.env.thin_edge(item).filter(|shape| matches!(shape.as_ref(), Shape::PolySet(_)));
    let transient = board.is_transient(item) || candidate.is_some();
    let memoize = !transient && !matches!(&*selector, "A" | "B");
    let key = (item, selector.to_string(), layer, ctx.env.constraint);
    if memoize {
        if let Some(whole) = board.memo.enclosed_results.get(&key) {
            push_number(ctx, whole);
            return;
        }
    }
    let max_error = board.design.max_error;
    let mut item_bbox = board.bounding_box(item);
    if let Some(candidate) = &candidate {
        item_bbox.merge(&candidate.as_ref().as_ref().bbox(0));
    }
    let item_type = item.kicad_type(board.board);
    let result = search_areas(board, &selector, ctx).into_iter().flatten().any(|area| {
        if is_area_of_item(area, item) {
            return false;
        }
        if item_type != PCB_FOOTPRINT_T && !area.layer_set(board.board).and(item.layer_set(board.board)).any() {
            return false;
        }
        if !board.bounding_box(area).intersects(&item_bbox) {
            return false;
        }
        if let Some(cached) = board.memo.enclosed.get(&(area, item, layer)).filter(|_| !transient) {
            return cached;
        }
        let mut item_shape = ShapePolySet::new();
        match item {
            _ if candidate.is_some() => {
                if let Some(Shape::PolySet(poly)) = candidate.as_deref() {
                    item_shape = (**poly).clone();
                }
            }
            ItemId::Footprint(footprint) => {
                for test_layer in area.layer_set(board.board).seq() {
                    footprint_to_poly_set(board, footprint, test_layer, max_error, &mut item_shape);
                }
            }
            _ if item_type == PCB_ZONE_T => item_shape = board.zone_outline(item).clone_drop_triangulation(),
            _ => board.transform_shape_to_polygon(item, &mut item_shape, layer, 0, max_error, ErrorLoc::Outside),
        }
        let enclosed = if item_shape.is_empty() {
            false
        } else {
            item_shape.clear_arcs();
            item_shape.boolean_subtract(&board.zone_outline(area));
            item_shape.is_empty()
        };
        if !transient {
            board.memo.enclosed.insert((area, item, layer), enclosed);
        }
        enclosed
    });
    if memoize {
        board.memo.enclosed_results.insert(key, result);
    }
    push_number(ctx, result);
}

fn member_of_group(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    let Some(pattern) = string_argument(ctx, "Missing group name argument to memberOfGroup().") else { return };
    let Some((board, item)) = board_and_item(ctx, vref) else {
        push_number(ctx, false);
        return;
    };
    let board = board.board;
    let mut group = item.parent_group(board);
    if group.is_none() {
        if let Some(footprint) = item.parent_footprint() {
            group = ItemId::Footprint(footprint as u32).parent_group(board);
        }
    }
    let mut result = false;
    while let Some(current) = group {
        let name = match current.view(board) {
            ItemRef::PcbGroup(g) => g.name.as_str(),
            ItemRef::TuningPattern(_) => "Tuning Pattern",
            _ => "",
        };
        if wild_compare_string(&pattern, name, true) {
            result = true;
            break;
        }
        group = current.parent_group(board);
    }
    push_number(ctx, result);
}

fn footprint_of(item: ItemId) -> Option<usize> {
    match item {
        ItemId::Footprint(index) => Some(index as usize),
        other => other.parent_footprint(),
    }
}

fn trim_trailing_slash(text: &str) -> &str {
    text.strip_suffix('/').unwrap_or(text)
}

fn sheet_test(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>, name: &str, test: fn(&str, &str) -> bool) {
    let Some(reference) = string_argument(ctx, &format!("Missing sheet name argument to {name}.")) else { return };
    let result = board_and_item(ctx, vref).is_some_and(|(board, item)| {
        footprint_of(item)
            .is_some_and(|fp| test(trim_trailing_slash(&board.board.footprints[fp].sheetname), trim_trailing_slash(&reference)))
    });
    push_number(ctx, result);
}

fn member_of_sheet(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    sheet_test(ctx, vref, "memberOfSheet()", |sheet_name, reference| {
        wild_compare_string(reference, sheet_name, true) || ((reference == "/" || reference.is_empty()) && sheet_name.is_empty())
    });
}

fn member_of_sheet_or_children(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    sheet_test(ctx, vref, "memberOfSheetOrChildren()", |sheet_name, reference| {
        let sheet_path = wx_split(sheet_name, '/');
        let ref_path = wx_split(reference, '/');
        if ref_path.len() > sheet_path.len() {
            return false;
        }
        if (reference == "/" || reference.is_empty()) && sheet_name.is_empty() {
            return true;
        }
        ref_path.iter().zip(&sheet_path).all(|(r, s)| wild_compare_string(r, s, true))
    });
}

fn member_of_footprint(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    let Some(selector) = string_argument(ctx, "Missing footprint argument (reference designator) to memberOfFootprint().")
    else {
        return;
    };
    let result = board_and_item(ctx, vref)
        .is_some_and(|(board, item)| item.parent_footprint().is_some_and(|fp| test_footprint_selector(board, fp, &selector)));
    push_number(ctx, result);
}

fn via_test(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>, test: fn(&Via) -> bool) {
    let result = board_and_item(ctx, vref).is_some_and(|(board, item)| match item.view(board.board) {
        ItemRef::Via(via) => test(via),
        _ => false,
    });
    push_number(ctx, result);
}

fn is_outer(layer: PcbLayerId) -> bool {
    layer == F_CU || layer == B_CU
}

pub fn via_is_blind(via: &Via) -> bool {
    matches!(via.via_type, ViaType::Blind | ViaType::Buried) && (is_outer(via.padstack.drill.start) ^ is_outer(via.padstack.drill.end))
}

pub fn via_is_buried(via: &Via) -> bool {
    matches!(via.via_type, ViaType::Blind | ViaType::Buried) && !is_outer(via.padstack.drill.start) && !is_outer(via.padstack.drill.end)
}

fn is_micro_via(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    via_test(ctx, vref, |via| via.via_type == ViaType::Micro);
}

fn is_blind_via(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    via_test(ctx, vref, via_is_blind);
}

fn is_buried_via(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    via_test(ctx, vref, via_is_buried);
}

fn is_blind_buried_via(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    via_test(ctx, vref, |via| via_is_blind(via) || via_is_buried(via));
}

fn is_coupled_diff_pair(ctx: &mut PcbContext, _vref: Option<&dyn VarRef<PcbExpr>>) {
    let result = (|| {
        let board = ctx.env.board?;
        let connected = |slot: usize| ctx.env.item(slot).filter(|item| item.is_connected_item(board.board));
        let net = connected(0)?.net(board.board).filter(|&net| net >= 0)?;
        let (polarity, coupled_net, _) = match_dp_suffix(&board.board.nets[net as usize]);
        if polarity == 0 {
            return Some(false);
        }
        let constraint = ctx.env.constraint;
        let pair_constraint = [DrcConstraintType::DiffPairGap, DrcConstraintType::Length, DrcConstraintType::Skew]
            .iter()
            .any(|&ty| constraint == ty as i32);
        if pair_constraint && board.board.nets.iter().any(|name| *name == coupled_net) {
            return Some(true);
        }
        Some(connected(1).is_some_and(|b| b.net_name(board.board) == coupled_net))
    })()
    .unwrap_or(false);
    push_number(ctx, result);
}

fn in_diff_pair(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    let item = object_of(ctx, vref);
    let Some(arg) = string_argument(ctx, "Missing diff-pair name argument to inDiffPair().") else { return };
    let result = item.zip(ctx.env.board).is_some_and(|(item, board)| {
        if !is_connected(board.board, item) {
            return false;
        }
        let Some(net) = item.net(board.board).filter(|&net| net >= 0) else { return false };
        in_pair_named(|name| board.board.nets.iter().any(|known| known == name), &board.board.nets[net as usize], &arg)
    });
    push_number(ctx, result);
}

pub(crate) fn in_pair_named(has_net: impl Fn(&str) -> bool, net: &str, pattern: &str) -> bool {
    let (polarity, coupled_net, base_name) = match_dp_suffix(net);
    if polarity == 0 || !has_net(&coupled_net) {
        return false;
    }
    wild_compare_string(pattern, &base_name, true) || (base_name.ends_with('_') && wild_compare_string(pattern, &base_name[..base_name.len() - 1], true))
}

fn get_field(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    let item = object_of(ctx, vref);
    let name = ctx.pop().as_string();
    let text = match item.zip(ctx.env.board) {
        Some((ItemId::Footprint(index), board)) => {
            let fp = board.board.footprint(index);
            fp.field_by_name(&name).map(|f| fp.fields[f].text.base.text.clone()).unwrap_or_default()
        }
        _ => String::new(),
    };
    ctx.push(Arc::new(Value::from_string(&text, false)));
}

fn chain_of<'b>(ctx: &PcbContext<'b>, vref: Option<&dyn VarRef<PcbExpr>>) -> Option<(&'b ExprBoard<'b>, &'b str)> {
    let (board, item) = board_and_item(ctx, vref)?;
    Some((board, board.net_chain(item.net(board.board)?)?))
}

fn has_net_chain(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    push_number(ctx, chain_of(ctx, vref).is_some());
}

fn in_net_chain(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    let Some(pattern) = string_argument(ctx, "Missing chain name argument to inNetChain()") else { return };
    let matched = chain_of(ctx, vref).is_some_and(|(_, chain)| wild_compare_string(&pattern, chain, true));
    push_number(ctx, matched);
}

fn in_net_chain_class(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    let Some(pattern) = string_argument(ctx, "Missing chain class argument to inNetChainClass()") else { return };
    let class = chain_of(ctx, vref).and_then(|(board, chain)| board.net_settings.net_chain_classes.get(chain));
    push_number(ctx, class.is_some_and(|name| wild_compare_string(&pattern, name, true)));
}

fn has_netclass(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    let Some(name) = string_argument(ctx, "Missing netclass name argument to hasNetclass()") else { return };
    let result = board_and_item(ctx, vref).is_some_and(|(board, item)| {
        is_connected(board.board, item) && board.effective_net_class(item).contains_netclass_with_name(&name)
    });
    push_number(ctx, result);
}

fn has_exact_netclass(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    let Some(name) = string_argument(ctx, "Missing netclass name argument to hasExactNetclass()") else { return };
    let result = board_and_item(ctx, vref)
        .is_some_and(|(board, item)| is_connected(board.board, item) && board.effective_net_class(item).shared_name() == *name);
    push_number(ctx, result);
}

fn has_component_class(ctx: &mut PcbContext, vref: Option<&dyn VarRef<PcbExpr>>) {
    let Some(name) = string_argument(ctx, "Missing component class name argument to hasComponentClass()") else { return };
    let result = board_and_item(ctx, vref)
        .is_some_and(|(board, item)| footprint_of(item).is_some_and(|fp| board.component_class(fp).contains_class_name(&name)));
    push_number(ctx, result);
}
