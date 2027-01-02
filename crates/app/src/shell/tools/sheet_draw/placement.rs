// Port of KiCad 10.0.8 eeschema/tools/sch_drawing_tools.cpp.

use super::*;

pub(super) fn place_call(s: &mut State, at: V2, preview: bool) -> Option<Call> {
    let document = sheet_of(s).0?;
    let annotate = s.ui.eeschema.annotation_automatic;
    let power_symbols = s.ui.eeschema.drawing_new_power_symbols;
    let autoplace = s.ui.eeschema.autoplace_fields_enable;
    let Some(Active::SheetDraw(tool)) = &s.tools.active else { return None };
    let placing = tool.placing.as_ref()?;
    if placing.linked {
        return Some(Call { command: "design_block.place_linked".into(), args: json!({ "group": placing.lib_id, "at": nm(at) }) });
    }
    if placing.block {
        return Some(Call { command: "design_block.place".into(), args: json!({ "block": placing.lib_id, "document": document, "at": nm(at) }) });
    }
    if let Some(id) = placing.unit_of {
        return Some(Call { command: "symbol.place_unit".into(), args: json!({ "id": id.to_string(), "at": nm(at), "unit": placing.unit }) });
    }
    if let Some(choice) = &placing.component {
        if preview && let Some((value, footprint)) = &choice.stock_preview {
            return Some(Call { command: "symbol.place".into(), args: json!({
                "document": document, "at": nm(at), "lib_id": placing.lib_id, "value": value,
                "footprint": footprint, "angle": placing.angle, "mirror": placing.mirror,
                "annotate": true, "autoplace": autoplace
            }) });
        }
        return Some(Call { command: "component.place".into(), args: json!({
            "document":document, "at":nm(at), "library":choice.library, "component":choice.id,
            "revision":choice.revision, "mpn":choice.mpn, "angle":placing.angle, "mirror":placing.mirror, "autoplace":autoplace
        }) });
    }
    let mut args = json!({ "document": document, "lib_id": placing.lib_id, "at": nm(at), "unit": placing.unit.unwrap_or(1), "body_style": placing.body_style.unwrap_or(1), "angle": placing.angle, "mirror": placing.mirror, "annotate": annotate, "autoplace": autoplace, "power_symbols": power_symbols });
    if let Some(value) = placing.part.as_ref().and_then(|part| part.value.as_ref()) {
        args["value"] = json!(value);
    }
    if let Some(footprint) = placing.part.as_ref().map(|part| part.footprint.clone()).or_else(|| placement_footprint(s, &placing.lib_id)) {
        args["footprint"] = json!(footprint);
    }
    Some(Call { command: "symbol.place".into(), args })
}

fn placement_footprint(s: &State, lib_id: &str) -> Option<String> {
    let engine = s.engine.as_ref()?;
    let file = &engine.project.as_ref()?.file;
    footprint_defaults::lookup(file, lib_id)?;
    let lib = engine.design().library_manager.symbol(lib_id).ok()?;
    let own = lib.field(FieldId::Footprint).map_or("", |field| field.text.text.as_str());
    footprint_defaults::placement_default(file, lib_id, own)
}

pub fn selected_symbol(s: &State) -> Option<(Kiid, String)> {
    use kelvin_engine::sch::screen::SchItem;
    let design = s.engine.as_ref()?.design();
    let doc = design.document(&sheet_of(s).0?).ok()?;
    let selected = s.shown_selection();
    let mut symbols = design.screen(doc).items.iter().filter_map(|item| match item {
        SchItem::Symbol(symbol) if selected.contains(&symbol.uuid) => Some((symbol.uuid, symbol.lib_id.format())),
        _ => None,
    });
    let first = symbols.next()?;
    (selected.len() == 1).then_some(first)
}

pub fn start_block(s: &mut State, block: String, sheet: bool) {
    if sheet {
        start(s, Kind::Sheet);
        if let Some(d) = draw(s) {
            d.block = Some(block);
        }
        return;
    }
    if s.ui.view != View::Schematic || s.sheets.is_none() || s.engine.is_none() {
        return;
    }
    start_with(s, Kind::Symbol, Placing { block: true, ..Placing::plain(block) });
}

pub fn start_linked_block(s: &mut State, group: String) {
    if s.ui.view != View::Schematic || s.sheets.is_none() || s.engine.is_none() {
        return;
    }
    start_with(s, Kind::Symbol, Placing { block: true, linked: true, ..Placing::plain(group) });
}

pub fn start_next_unit(s: &mut State) {
    let Some((id, lib_id)) = selected_symbol(s) else { return };
    start_with(s, Kind::Symbol, Placing { unit_of: Some(id), ..Placing::plain(lib_id) });
}

pub fn start_unit_of(s: &mut State, id: Kiid, unit: i32) {
    let Some((_, lib_id)) = selected_symbol(s).filter(|(selected, _)| *selected == id) else { return };
    start_with(s, Kind::Symbol, Placing { unit_of: Some(id), unit: Some(unit), ..Placing::plain(lib_id) });
}

pub fn start_placing(s: &mut State, lib_id: String, power: bool) {
    start_placing_shape(s, lib_id, power, None, None);
}

pub fn start_placing_shape(s: &mut State, lib_id: String, power: bool, unit: Option<i32>, body_style: Option<i32>) {
    if s.ui.view != View::Schematic || s.sheets.is_none() || s.engine.is_none() {
        return;
    }
    start_with(s, if power { Kind::Power } else { Kind::Symbol }, Placing { unit, body_style, ..Placing::plain(lib_id) });
}

pub fn start_placing_chosen(s: &mut State, lib_id: String, power: bool, keep: bool, all_units: bool, unit: Option<i32>, part: Option<PartChoice>) {
    if s.ui.view != View::Schematic || s.sheets.is_none() || s.engine.is_none() {
        return;
    }
    start_with(s, if power { Kind::Power } else { Kind::Symbol }, Placing { keep, chain: all_units, unit, part, ..Placing::plain(lib_id) });
}

fn units_remain(s: &State, id: Kiid) -> bool {
    s.engine.as_ref().and_then(|engine| kelvin_engine::core::sch_symbol::unplaced_units_of_symbol(engine.design(), id)).is_some_and(|missing| !missing.is_empty())
}

pub(super) fn after_placement(s: &mut State, placed: Option<Kiid>) {
    let Some(p) = draw(s).and_then(|d| d.placing.as_ref()) else { return };
    if p.component.is_some() || p.block || (p.unit_of.is_some() && !p.chain) {
        cancel(s);
        return;
    }
    let (keep, chain) = (p.keep, p.chain);
    let next_unit = placed.filter(|&id| chain && units_remain(s, id));
    let Some(p) = draw(s).and_then(|d| d.placing.as_mut()) else { return };
    if next_unit.is_some() || keep {
        p.unit_of = next_unit;
        if chain {
            p.unit = None;
        }
        ghost(s);
        return;
    }
    if let Some(d) = draw(s) {
        d.placing = None;
    }
    s.rebuild_sheet();
}

pub fn start_component(s: &mut State, lib_id: String, choice: crate::components::Choice) {
    start_with(s, Kind::Symbol, Placing { component: Some(choice), keep: false, ..Placing::plain(lib_id) });
}

fn start_with(s: &mut State, kind: Kind, placing: Placing) {
    super::super::take_over(s);
    let mut tool = Draw::new(kind);
    tool.placing = Some(placing);
    if let Some(point) = s.ui.pointer.or(s.ui.pointer_held) {
        let at = world(s, point);
        tool.cursor = Some((at, false));
    }
    s.tools.active = Some(Active::SheetDraw(tool));
    ghost(s);
}

pub fn put_cursor(s: &mut State, at: V2) {
    if let Some(d) = draw(s) {
        d.cursor = Some((at, false));
    }
    ghost(s);
}

pub(super) fn ghost(s: &mut State) {
    let Some(cursor) = draw(s).and_then(|d| d.cursor).map(|(at, _)| at) else { return };
    if let Some(call) = draw(s).and_then(|d| d.staged.as_ref()).map(|call| staged_at(call, cursor)) {
        show_preview(s, call);
        return;
    }
    let Some(call) = place_call(s, cursor, true) else { return };
    show_preview(s, call);
}

fn show_preview(s: &mut State, call: Call) {
    let colors = sheet_colors(s.ui.layer_colors, &s.theme.c, s.ui.user_theme.as_deref());
    let (Some(engine), Some(sheets)) = (s.engine.as_mut(), s.sheets.as_ref()) else { return };
    let built = engine.preview_batch_with(&[call], |design, diff| {
        let changed: HashSet<Kiid> = diff.added.iter().chain(&diff.modified).filter_map(|c| Kiid::parse(&c.id)).collect();
        design.schematic.as_ref().map(|schematic| (sheets.scene_of(schematic, colors, &s.ui.eeschema), changed))
    });
    let Ok((_, Some((mut built, changed)))) = built else { return };
    let marked: Vec<_> = built.items.iter().filter(|item| changed.contains(&item.uuid)).flat_map(|item| item.handles.iter().copied()).collect();
    for &handle in marked.iter().filter(|h| !built.backgrounds.contains(h)) {
        built.scene.set_emphasis(handle, Emphasis::Highlight);
    }
    let importing = draw(s).is_some_and(|d| d.kind == Kind::Import);
    if importing {
        let marked_set: HashSet<_> = marked.iter().copied().collect();
        for item in &built.items {
            for &handle in item.handles.iter().filter(|h| !marked_set.contains(h) && !built.backgrounds.contains(h)) {
                built.scene.set_emphasis(handle, Emphasis::Dim);
            }
        }
    }
    let bounds = (importing || draw(s).is_some_and(|d| d.placing.is_some())).then(|| {
        marked.iter().filter_map(|&handle| built.scene.bounds(handle)).fold(None::<(V2, V2)>, |all, (lo, hi)| {
            Some(match all {
                None => (lo, hi),
                Some((old_lo, old_hi)) => (V2::new(old_lo.x.min(lo.x), old_lo.y.min(lo.y)), V2::new(old_hi.x.max(hi.x), old_hi.y.max(hi.y))),
            })
        })
    }).flatten();
    s.canvases[SHEET].scene = built.scene;
    if let Some(d) = draw(s) {
        d.staged_bounds = bounds;
    }
}
