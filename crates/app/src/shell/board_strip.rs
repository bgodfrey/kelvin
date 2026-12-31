use rune::{El, Icon};

use super::chrome::{picture_button, tool_button};
use super::icons;
use super::keymap::Action;
use super::tools;
use super::toolbar_config::ToolbarEditor;
use super::view_strip::{self, Entry, Extras, Palette, Tool};
use super::{State, View, frame};

pub(super) const GROUPS: [&[Action]; 4] = [
    &[Action::PlaceFootprint, Action::RouteSingleTrack, Action::RouteDiffPair],
    &[Action::DrawZone, Action::DrawRuleArea],
    &[Action::DrawLine, Action::DrawRectangle, Action::DrawCircle, Action::DrawArc, Action::DrawBezier, Action::DrawPolygon, Action::DrawText],
    &[Action::Measure],
];

pub(super) const FOOTPRINT_GROUPS: [&[Action]; 3] = [
    &[Action::PlacePad, Action::DrawRuleArea, Action::PlaceAnchor],
    &[Action::DrawLine, Action::DrawRectangle, Action::DrawCircle, Action::DrawArc, Action::DrawBezier, Action::DrawPolygon, Action::DrawText],
    &[Action::DrawOrthogonalDimension, Action::Measure],
];

pub(super) static FLYOUT: [(&str, &[&str]); 8] = [
    ("File", &["pcbnew.ModuleEditor.newFootprint", "pcbnew.ModuleEditor.createFootprint", "common.Control.save", "common.Control.print"]),
    ("Edit", &["common.Interactive.undo", "common.Interactive.redo"]),
    ("Zoom", &["common.Control.zoomRedraw", "common.Control.zoomInCenter", "common.Control.zoomOutCenter", "common.Control.zoomFitScreen", "common.Control.zoomTool"]),
    (
        "Transform",
        &["pcbnew.InteractiveEdit.rotateCcw", "pcbnew.InteractiveEdit.rotateCw", "pcbnew.InteractiveEdit.mirrorVertically", "pcbnew.InteractiveEdit.mirrorHoriontally", "common.Interactive.group", "common.Interactive.ungroup"],
    ),
    (
        "Footprint",
        &[
            "pcbnew.ModuleEditor.footprintProperties",
            "pcbnew.ModuleEditor.padTable",
            "pcbnew.PadTool.defaultPadProperties",
            "common.Control.showDatasheet",
            "pcbnew.ModuleEditor.checkFootprint",
            "pcbnew.ModuleEditor.loadFootprintFromBoard",
            "pcbnew.ModuleEditor.saveFootprintToBoard",
        ],
    ),
    (
        "Draw",
        &[
            "pcbnew.InteractiveDrawing.ruleArea",
            "pcbnew.InteractiveDrawing.text",
            "pcbnew.InteractiveDrawing.placeReferenceImage",
            "pcbnew.InteractiveDrawing.textbox",
            "pcbnew.InteractiveDrawing.drawTable",
            "pcbnew.InteractiveDrawing.orthogonalDimension",
            "pcbnew.InteractiveDrawing.alignedDimension",
            "pcbnew.InteractiveDrawing.centerDimension",
            "pcbnew.InteractiveDrawing.radialDimension",
            "pcbnew.InteractiveDrawing.leader",
            "common.Interactive.deleteTool",
            "pcbnew.InteractiveDrawing.placePoint",
            "pcbnew.InteractiveDrawing.setAnchor",
            "common.Control.gridSetOrigin",
            "pcbnew.PointEditor.arcKeepCenter",
            "pcbnew.PointEditor.arcKeepEndpoint",
            "pcbnew.PointEditor.arcKeepRadius",
        ],
    ),
    ("Grid", &["common.Control.toggleGrid", "common.Control.toggleGridOverrides"]),
    (
        "Display",
        &[
            "pcbnew.Control.padDisplayMode",
            "pcbnew.Control.graphicOutlines",
            "pcbnew.Control.textOutlines",
            "common.Control.highContrastMode",
            "common.Control.toggleBoundingBoxes",
            "common.Control.showLibraryTree",
            "pcbnew.Control.showLayersManager",
            "common.Control.showProperties",
        ],
    ),
];

pub(super) static BOARD_FLYOUT: [(&str, &[&str]); 10] = [
    ("File", &["common.Control.new", "common.Control.open", "common.Control.save", "pcbnew.EditorControl.boardSetup", "common.Control.pageSettings", "common.Control.print", "common.Control.plot"]),
    ("Edit", &["common.Interactive.undo", "common.Interactive.redo", "common.Interactive.find"]),
    ("Zoom", &["common.Control.zoomRedraw", "common.Control.zoomInCenter", "common.Control.zoomOutCenter", "common.Control.zoomFitScreen", "common.Control.zoomFitObjects", "common.Control.zoomTool"]),
    (
        "Transform",
        &[
            "pcbnew.InteractiveEdit.rotateCcw",
            "pcbnew.InteractiveEdit.rotateCw",
            "pcbnew.InteractiveEdit.mirrorVertically",
            "pcbnew.InteractiveEdit.mirrorHoriontally",
            "common.Interactive.group",
            "common.Interactive.ungroup",
            "pcbnew.EditorControl.lock",
            "pcbnew.EditorControl.unlock",
        ],
    ),
    ("Select", &["common.Interactive.selectSetRect", "common.Interactive.selectSetLasso", "pcbnew.Control.localRatsnestTool"]),
    (
        "Route",
        &[
            "pcbnew.InteractiveRouter.SelectLayerPair",
            "pcbnew.InteractiveRouter.HighlightMode",
            "pcbnew.InteractiveRouter.ShoveMode",
            "pcbnew.InteractiveRouter.WalkaroundMode",
            "pcbnew.InteractiveRouter.SettingsDialog",
            "pcbnew.LengthTuner.TuneSingleTrack",
            "pcbnew.LengthTuner.TuneDiffPair",
            "pcbnew.LengthTuner.TuneDiffPairSkew",
            "kelvin.Route.traceShape",
            "kelvin.Route.viaStitching",
            "pcbnew.EditorControl.autoTrackWidth",
        ],
    ),
    (
        "Place",
        &[
            "pcbnew.EditorControl.placeFootprint",
            "pcbnew.InteractiveDrawing.via",
            "pcbnew.ZoneFiller.zoneFillAll",
            "pcbnew.ZoneFiller.zoneUnfillAll",
            "pcbnew.Control.zonesManager",
            "pcbnew.InteractiveDrawing.placeReferenceImage",
            "pcbnew.InteractiveDrawing.textbox",
            "pcbnew.InteractiveDrawing.drawTable",
            "pcbnew.InteractiveDrawing.orthogonalDimension",
            "pcbnew.InteractiveDrawing.alignedDimension",
            "pcbnew.InteractiveDrawing.centerDimension",
            "pcbnew.InteractiveDrawing.radialDimension",
            "pcbnew.InteractiveDrawing.leader",
            "pcbnew.InteractiveDrawing.barcode",
            "common.Interactive.deleteTool",
            "common.Control.gridSetOrigin",
            "pcbnew.EditorControl.drillOrigin",
            "pcbnew.InteractiveDrawing.placePoint",
            "pcbnew.PointEditor.arcKeepCenter",
            "pcbnew.PointEditor.arcKeepEndpoint",
            "pcbnew.PointEditor.arcKeepRadius",
        ],
    ),
    (
        "Grid",
        &[
            "common.Control.toggleGrid",
            "common.Control.editGrids",
            "common.Control.editGridOrigin",
            "common.Control.toggleGridOverrides",
            "common.Control.metricUnits",
            "common.Control.imperialUnits",
            "common.Control.mils",
            "common.Control.cursorSmallCrosshairs",
            "common.Control.cursorFullCrosshairs",
            "common.Control.cursor45Crosshairs",
            "pcbnew.EditorControl.lineModeFree",
            "pcbnew.EditorControl.lineModeOrthonal",
            "pcbnew.EditorControl.lineMode45",
        ],
    ),
    (
        "Display",
        &[
            "pcbnew.Control.showRatsnest",
            "pcbnew.Control.ratsnestLineMode",
            "common.Control.highContrastMode",
            "pcbnew.EditorControl.toggleNetHighlight",
            "pcbnew.Control.zoneDisplayEnable",
            "pcbnew.Control.zoneDisplayOutlines",
            "pcbnew.Control.zoneDisplayTesselation",
            "pcbnew.Control.padDisplayMode",
            "pcbnew.Control.viaDisplayMode",
            "pcbnew.Control.trackDisplayMode",
            "common.Control.toggleBoundingBoxes",
            "pcbnew.Control.showLayersManager",
            "common.Control.showProperties",
        ],
    ),
    (
        "Editors",
        &[
            "common.Control.showFootprintEditor",
            "common.Control.showFootprintBrowser",
            "common.Control.show3DViewer",
            "common.Control.updatePcbFromSchematic",
            "pcbnew.EditorControl.importNetlist",
            "pcbnew.DRCTool.runDRC",
            "pcbnew.EditorControl.showEeschema",
            "pcbnew.Control.showPythonConsole",
        ],
    ),
];

const MORE: &str = "board-tool-more";

fn glyph(action: Action) -> Option<&'static Icon> {
    match action {
        Action::PlaceFootprint => Some(&icons::PART),
        Action::RouteSingleTrack => Some(&icons::ROUTE),
        Action::RouteDiffPair => Some(&icons::ROUTE_PAIR),
        Action::DrawLine => Some(&icons::LINE),
        Action::DrawRectangle => Some(&icons::RECTANGLE),
        Action::DrawCircle | Action::DrawVia => Some(&icons::CIRCLE),
        Action::DrawArc => Some(&icons::ARC),
        Action::DrawBezier => Some(&icons::BEZIER),
        Action::DrawPolygon => Some(&icons::POLYGON),
        Action::DrawZone => Some(&icons::ZONE),
        Action::DrawRuleArea => Some(&icons::RULE_AREA),
        Action::DrawText => Some(&icons::TEXT),
        Action::PlacePad => Some(&icons::PAD),
        Action::PlaceAnchor => Some(&icons::ANCHOR),
        Action::DrawOrthogonalDimension => Some(&icons::DIMENSION),
        Action::Measure => Some(&icons::RULER),
        _ => None,
    }
}

fn creating(action: Action) -> bool {
    matches!(
        action,
        Action::RouteSingleTrack | Action::RouteDiffPair | Action::DrawLine | Action::DrawRectangle | Action::DrawCircle | Action::DrawArc | Action::DrawBezier | Action::DrawPolygon | Action::DrawZone | Action::DrawRuleArea | Action::DrawText | Action::PlacePad | Action::PlaceAnchor | Action::DrawOrthogonalDimension
    )
}

fn place() -> Tool {
    Tool { key: "board-tool-place", anchor: "board-tool-place-group", name: "Place", glyph: &icons::PART, label: Some("Place"), main: Some(Action::PlaceFootprint), menu: &[Action::PlaceFootprint, Action::DrawVia] }
}

fn route() -> Tool {
    Tool {
        key: "board-tool-route",
        anchor: "board-tool-route-group",
        name: "Route",
        glyph: &icons::ROUTE,
        label: Some("Route"),
        main: Some(Action::RouteSingleTrack),
        menu: &[Action::RouteSingleTrack, Action::RouteDiffPair, Action::TuneSingleTrack, Action::TuneDiffPair, Action::TuneDiffPairSkew, Action::Panel("trace-shape"), Action::Panel("via-stitch")],
    }
}

fn zone() -> Tool {
    Tool { key: "board-tool-zone", anchor: "board-tool-zone-group", name: "Zone", glyph: &icons::ZONE, label: None, main: Some(Action::DrawZone), menu: &[Action::DrawZone, Action::DrawRuleArea] }
}

fn draw() -> Tool {
    Tool {
        key: "board-tool-draw",
        anchor: "board-tool-draw-group",
        name: "Draw",
        glyph: &icons::RECTANGLE,
        label: None,
        main: None,
        menu: &[Action::DrawLine, Action::DrawRectangle, Action::DrawCircle, Action::DrawArc, Action::DrawBezier, Action::DrawPolygon, Action::DrawText, Action::DrawTextBox, Action::DrawTable],
    }
}

fn curated() -> Vec<Entry> {
    vec![Entry::Gap, Entry::Tool(place()), Entry::Tool(route()), Entry::Tool(zone()), Entry::Tool(draw()), Entry::Action(Action::Measure)]
}

fn strip(s: &State, room: f32) -> Option<El> {
    let footprint = s.ui.view == View::Footprint && s.footprint_editor.open.is_some();
    if footprint && s.footprint_editor.show_3d {
        return None;
    }
    if !footprint && (s.ui.view != View::Board || s.engine.as_ref().is_none_or(|engine| engine.design().board.is_none())) {
        return None;
    }
    if !footprint && super::agentbar::occupies_palette(s) {
        return None;
    }
    let c = &s.theme.c;
    let size = super::chrome::toolbar_button(s).max(crate::theme::space::ICON_BUTTON);
    let running = tools::board_tool(s);
    let select = tool_button(c, "board-tool-select".into(), &icons::POINTER, size, running.is_none())
        .label("Select")
        .help("Select")
        .help_keys(s.keymap.caps(Action::ClearSelection))
        .on_press(|s: &mut State| tools::selection_tool(s));
    let editor = if footprint { ToolbarEditor::Footprint } else { ToolbarEditor::Board };
    let entries = if footprint || s.ui.toolbars.customized(editor) { view_strip::flat_entries(s, editor) } else { curated() };
    let plugins: Vec<(usize, String, El)> = if footprint || s.view_only() {
        Vec::new()
    } else {
        super::plugin_runner::ordered(&s.plugins.entries, &s.ui.pcbnew.action_plugins)
            .into_iter()
            .filter(|(_, shown)| *shown)
            .map(|(entry, _)| {
                let index = entry.index;
                let key = format!("board-plugin-{index}");
                let face = match s.plugins.icon(&entry.path) {
                    Some(picture) => picture_button(c, key, picture, size, false),
                    None => tool_button(c, key, &icons::PLUGIN, size, false),
                };
                (index, entry.name.clone(), face.label(entry.name.clone()).help(entry.name).on_press(move |s: &mut State| s.run_plugin(index)))
            })
            .collect()
    };
    let agent = if footprint { None } else { super::agentbar::palette_button(s) };
    let spec = Palette { key: "board-tools", prefix: "board-tool", more: MORE, flyout: if footprint { &FLYOUT[..] } else { &BOARD_FLYOUT[..] }, running, underline: s.layer_color(s.active_layer()), creating, glyph: &glyph };
    Some(view_strip::palette(s, &spec, Extras { select, plugins, agent }, entries, room))
}

pub fn row_of(s: &State, frame: &frame::Frame) -> Option<El> {
    let strip = strip(s, view_strip::palette_room(s, frame))?;
    Some(view_strip::bottom_row(s, frame, "board-tools-row", strip, super::inspector::breadcrumb(s)))
}
