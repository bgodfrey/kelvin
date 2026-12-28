use std::collections::HashMap;

use kelvin_engine::settings::builtin_color_themes::{classic_theme, default_theme};
use kelvin_engine::settings::color4d::Color4d;
use kelvin_engine::settings::layer_ids::*;
use rune::{Color, color, oklch};

use super::{Appearance, Colors, LayerPalette};

pub fn to_color4d(c: Color) -> Color4d {
    let e = |v: f32| f64::from(color::srgb_encode(v));
    Color4d::new(e(c.r), e(c.g), e(c.b), f64::from(c.a))
}

pub fn sheet_colors(palette: LayerPalette, c: &Colors, user: Option<&HashMap<i32, Color4d>>) -> Vec<(i32, Color4d)> {
    match palette {
        LayerPalette::KiCad => default_theme(),
        LayerPalette::User => {
            let mut theme = default_theme();
            for (layer, color) in &mut theme {
                if let Some(own) = user.and_then(|user| user.get(layer)).filter(|_| (SCH_LAYER_ID_START..SCH_LAYER_ID_END).contains(layer)) {
                    *color = own.clone();
                }
            }
            theme
        }
        LayerPalette::KiCadClassic => classic_theme(),
        LayerPalette::Kelvin => kelvin(c),
    }
}

struct Sheet {
    body: Color,
    body_fill: Color,
    quiet: Color,
    global: Color,
    hierarchical: Color,
    frame: Color,
    notes: Color,
    private_notes: Color,
    drawing_sheet: Color,
    page_limits: Color,
    hidden: Color,
    selection: Color,
}

fn sheet(c: &Colors) -> Sheet {
    match c.appearance {
        Appearance::Cold => Sheet {
            body: oklch(0.74, 0.025, 250.0),
            body_fill: oklch(0.245, 0.014, 258.0),
            quiet: oklch(0.6, 0.014, 258.0),
            global: oklch(0.8, 0.07, 70.0),
            hierarchical: oklch(0.78, 0.07, 300.0),
            frame: oklch(0.62, 0.02, 258.0),
            notes: oklch(0.72, 0.05, 230.0),
            private_notes: oklch(0.66, 0.05, 280.0),
            drawing_sheet: oklch(0.5, 0.015, 258.0),
            page_limits: oklch(0.3, 0.012, 258.0),
            hidden: oklch(0.45, 0.01, 258.0),
            selection: c.accent.alpha(0.7),
        },
        Appearance::Porcelain => Sheet {
            body: oklch(0.36, 0.02, 255.0),
            body_fill: oklch(0.945, 0.012, 88.0),
            quiet: oklch(0.6, 0.008, 85.0),
            global: oklch(0.5, 0.11, 62.0),
            hierarchical: oklch(0.5, 0.13, 300.0),
            frame: oklch(0.5, 0.02, 255.0),
            notes: oklch(0.5, 0.08, 240.0),
            private_notes: oklch(0.52, 0.08, 285.0),
            drawing_sheet: oklch(0.62, 0.006, 85.0),
            page_limits: oklch(0.84, 0.005, 85.0),
            hidden: oklch(0.74, 0.005, 85.0),
            selection: c.accent.alpha(0.45),
        },
    }
}

fn kelvin(c: &Colors) -> Vec<(i32, Color4d)> {
    let Sheet { body, body_fill, quiet, global, hierarchical, frame, notes, private_notes, drawing_sheet, page_limits, hidden, selection } = sheet(c);
    let severity = if c.appearance == Appearance::Cold { 1.0 } else { 0.8 };
    let muted = if c.appearance == Appearance::Cold { oklch(0.715, 0.014, 258.0) } else { c.ink_muted };
    let overrides = [
        (LAYER_SCHEMATIC_BACKGROUND, if c.appearance == Appearance::Cold { oklch(0.20, 0.013, 258.0) } else { c.ground }),
        (LAYER_SCHEMATIC_CURSOR, c.ink),
        (LAYER_WIRE, c.wire),
        (LAYER_JUNCTION, c.wire),
        (LAYER_BUS, c.bus),
        (LAYER_BUS_JUNCTION, c.bus),
        (LAYER_NOCONNECT, c.bus),
        (LAYER_DEVICE, body),
        (LAYER_PIN, body),
        (LAYER_DEVICE_BACKGROUND, body_fill),
        (LAYER_PINNUM, quiet),
        (LAYER_PINNAM, muted),
        (LAYER_REFERENCEPART, c.ink),
        (LAYER_VALUEPART, muted),
        (LAYER_FIELDS, quiet),
        (LAYER_LOCLABEL, c.ink),
        (LAYER_GLOBLABEL, global),
        (LAYER_HIERLABEL, hierarchical),
        (LAYER_INTERSHEET_REFS, quiet),
        (LAYER_NETCLASS_REFS, quiet),
        (LAYER_SHEET, frame),
        (LAYER_SHEET_BACKGROUND, Color::TRANSPARENT),
        (LAYER_SHEETNAME, c.ink),
        (LAYER_SHEETFILENAME, muted),
        (LAYER_SHEETLABEL, hierarchical),
        (LAYER_SHEETFIELDS, quiet),
        (LAYER_NOTES, notes),
        (LAYER_PRIVATE_NOTES, private_notes),
        (LAYER_NOTES_BACKGROUND, Color::TRANSPARENT),
        (LAYER_SCHEMATIC_DRAWINGSHEET, drawing_sheet),
        (LAYER_SCHEMATIC_PAGE_LIMITS, page_limits),
        (LAYER_SELECTION_SHADOWS, selection),
        (LAYER_BRIGHTENED, c.accent),
        (LAYER_HOVERED, c.accent),
        (LAYER_SCHEMATIC_ANCHOR, c.accent),
        (LAYER_HIDDEN, hidden),
        (LAYER_SCHEMATIC_AUX_ITEMS, muted),
        (LAYER_EXCLUDED_FROM_SIM, hidden.alpha(0.95)),
        (LAYER_ERC_ERR, c.error.alpha(severity)),
        (LAYER_ERC_WARN, c.warning.alpha(severity)),
        (LAYER_ERC_EXCLUSION, quiet.alpha(0.8)),
        (LAYER_DNP_MARKER, c.error.alpha(0.85)),
        (LAYER_RULE_AREAS, c.error),
    ];
    let mut theme = default_theme();
    for (layer, color) in overrides {
        let color = to_color4d(color);
        match theme.iter_mut().find(|(l, _)| *l == layer) {
            Some(entry) => entry.1 = color,
            None => theme.push((layer, color)),
        }
    }
    theme
}
