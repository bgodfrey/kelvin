use super::ascii_parser::AltiumAsciiParser;
use super::parser_pcb::{
    ALTIUM_COMPONENT_NONE, ALTIUM_KEEPOUT_ALL, ALTIUM_NET_UNCONNECTED, ALTIUM_POLYGON_NONE, AltiumRegionKind, AltiumVertice,
    altium_layer_from_name, altium_parse_polygons, barcode_type, layer, mode, pad_hole_shape, pad_mode, pad_shape, pad_shape_alt,
    text_position, text_type,
};
use super::parser_pcb_props::{ABoard6, AComponent6, ANet6, APolygon6, ARule6};
use super::parser_pcb_records::{AArc6, AFill6, APad6, APad6SizeAndShape, ARegion6, AText6, ATrack6, AVia6, StrokeFontType};
use super::pcb::AltiumPcb;
use super::props_utils::{Props, convert_to_kicad_unit, read_bool, read_double, read_int, read_string, stream_double, to_c_double};
use crate::io_error::IoError;
use super::Log;
use crate::geom::V2;
use crate::pcb::export::Severity;

pub fn is_ascii_pcb(bytes: &[u8]) -> bool {
    let start = bytes.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(bytes.len());
    bytes[start..].starts_with(b"|RECORD=")
}

pub fn parse_ascii_pcb(bytes: &[u8], pcb: &mut AltiumPcb<'_>) -> Result<(), IoError> {
    let mut reader = AltiumAsciiParser::new(bytes);
    let mut board: Option<ABoard6> = None;
    let mut components: Vec<AComponent6> = Vec::new();
    let mut nets: Vec<ANet6> = Vec::new();
    let mut rules: Vec<ARule6> = Vec::new();
    let mut polygons: Vec<APolygon6> = Vec::new();
    let mut arcs: Vec<AArc6> = Vec::new();
    let mut pads: Vec<APad6> = Vec::new();
    let mut vias: Vec<AVia6> = Vec::new();
    let mut tracks: Vec<ATrack6> = Vec::new();
    let mut texts: Vec<AText6> = Vec::new();
    let mut fills: Vec<AFill6> = Vec::new();
    let mut shape_regions: Vec<ARegion6> = Vec::new();
    let mut fill_regions: Vec<ARegion6> = Vec::new();
    let mut unread: std::collections::BTreeMap<String, u32> = std::collections::BTreeMap::new();
    while reader.can_read() {
        let props = reader.read_properties();
        match props.get("RECORD").map(String::as_str).unwrap_or("") {
            "Board" => board = Some(ABoard6::from_props(&props, &mut pcb.log)),
            "Net" => nets.push(ANet6::from_props(&props)),
            "Component" => components.push(AComponent6::from_props(&props, &mut pcb.log)),
            "DXPRule" => rules.push(ARule6::from_props(&props)),
            "Polygon" => polygons.push(APolygon6::from_props(&props, &mut pcb.log)),
            "Arc" => arcs.push(arc_from_props(&props, &mut pcb.log)),
            "Pad" => {
                let pad = pad_from_props(&props, &mut pcb.log);
                if pad.padmode != pad_mode::SIMPLE && pad.layer == layer::MULTI_LAYER {
                    return Err(IoError::new(format!("pad {} has PADMODE={}: the per-layer lands of an ASCII PcbDoc are not read, so this board is not imported", pad.name, pad.padmode)));
                }
                pads.push(pad);
            }
            "Via" => vias.push(via_from_props(&props, &mut pcb.log)),
            "Track" => tracks.push(track_from_props(&props, &mut pcb.log)),
            "Text" => texts.push(text_from_props(&props, &mut pcb.log)),
            "Fill" => fills.push(fill_from_props(&props, &mut pcb.log)),
            "Region" if props.contains_key("POLYGON") => fill_regions.push(region_from_props(&props, false, &mut pcb.log)),
            "Region" => shape_regions.push(region_from_props(&props, true, &mut pcb.log)),
            other => *unread.entry(other.to_owned()).or_default() += 1,
        }
    }
    if reader.has_parsing_error() {
        return Err(IoError::new("the ASCII PcbDoc could not be parsed"));
    }
    for (kind, count) in &unread {
        pcb.report(format!("{count} {kind} records of the ASCII PcbDoc are not read"), Severity::Warning);
    }
    let Some(mut board) = board else { return Err(IoError::new("the ASCII PcbDoc has no Board record")) };
    pcb.apply_board6(&mut board)?;
    for component in &components {
        pcb.push_component(component);
    }
    let mut unnamed_net_count = 0;
    for net in &nets {
        pcb.push_net(net, &mut unnamed_net_count);
    }
    for rule in rules {
        pcb.rules.entry(rule.kind).or_default().push(rule);
    }
    pcb.apply_rules();
    for polygon in &polygons {
        pcb.apply_polygon6(polygon)?;
    }
    for (index, arc) in arcs.iter().enumerate() {
        pcb.apply_arc6(arc, index as i32)?;
    }
    for pad in &pads {
        pcb.apply_pad6(pad)?;
    }
    for via in vias {
        pcb.apply_via6(via)?;
    }
    for (index, track) in tracks.iter().enumerate() {
        pcb.apply_track6(track, index as i32)?;
    }
    for text in &texts {
        pcb.apply_text6(text)?;
    }
    for fill in &fills {
        pcb.apply_fill6(fill)?;
    }
    for (index, region) in shape_regions.iter().enumerate() {
        pcb.apply_shape_region6(region, index as i32)?;
    }
    for region in &fill_regions {
        pcb.apply_region6(region)?;
    }
    let finished = pcb.finish_parse();
    pcb.drain_log();
    finished
}

fn fill_from_props(props: &Props, log: &mut Log) -> AFill6 {
    let layer = altium_layer_from_name(&read_string(props, "LAYER", ""), log);
    AFill6 {
        is_locked: read_bool(props, "LOCKED", false),
        is_keepout: read_bool(props, "KEEPOUT", false),
        layer_v6: layer,
        layer_v7: layer::UNKNOWN,
        layer,
        component: component_of(props),
        net: net_of(props),
        keepoutrestrictions: read_int(props, "KEEPOUTRESTRICTIONS", i32::from(ALTIUM_KEEPOUT_ALL)) as u8,
        pos1: V2::new(read_len(props, "X1", "0mil", log), -read_len(props, "Y1", "0mil", log)),
        pos2: V2::new(read_len(props, "X2", "0mil", log), -read_len(props, "Y2", "0mil", log)),
        rotation: read_double(props, "ROTATION", 0.0),
    }
}

fn len_of_value(raw: &str) -> i32 {
    let number = raw.strip_suffix("mil").unwrap_or(raw);
    match to_c_double(number) {
        Some(mils) => convert_to_kicad_unit(mils * 10000.0),
        None => 0,
    }
}

fn read_len(props: &Props, key: &str, default: &str, log: &mut Log) -> i32 {
    let Some(value) = props.get(key) else { return len_of_value(default) };
    let number = value.trim();
    let number = number.strip_suffix("mil").unwrap_or(number);
    match to_c_double(number) {
        Some(mils) => convert_to_kicad_unit(mils * 10000.0),
        None => {
            log.push(format!("{key}={value:?} is not a length; it is read as 0"));
            0
        }
    }
}

fn raw_prop(props: &Props, key: &str) -> i32 {
    props.get(key).map(|value| convert_to_kicad_unit(stream_double(value))).unwrap_or(0)
}

fn net_of(props: &Props) -> u16 {
    if props.contains_key("NET") { read_int(props, "NET", i32::from(ALTIUM_NET_UNCONNECTED)) as u16 } else { ALTIUM_NET_UNCONNECTED }
}

fn component_of(props: &Props) -> u16 {
    props.get("COMPONENT").map_or(ALTIUM_COMPONENT_NONE, |_| read_int(props, "COMPONENT", i32::from(ALTIUM_COMPONENT_NONE)) as u16)
}

fn polygon_of(props: &Props) -> u16 {
    props.get("POLYGON").map_or(ALTIUM_POLYGON_NONE, |_| read_int(props, "POLYGON", i32::from(ALTIUM_POLYGON_NONE)) as u16)
}

fn mode_of(name: &str) -> i32 {
    match name {
        "Rule" => mode::RULE,
        "Manual" => mode::MANUAL,
        "None" => mode::NONE,
        _ => mode::NONE,
    }
}

fn pad_shape_of(name: &str) -> u8 {
    match name {
        "RECTANGLE" | "RECT" => pad_shape::RECT,
        "OCTAGONAL" | "OCTAGON" => pad_shape::OCTAGONAL,
        _ => pad_shape::CIRCLE,
    }
}

fn layer_shape(props: &Props, shape_key: &str, radius_key: &str, fallback: &str) -> (u8, u8, u8) {
    let name = props.get(shape_key).map(String::as_str).unwrap_or(fallback);
    if name == "ROUNDEDRECTANGLE" {
        (pad_shape::CIRCLE, pad_shape_alt::ROUNDRECT, read_int(props, radius_key, 50) as u8)
    } else {
        (pad_shape_of(name), pad_shape_alt::UNKNOWN, 0)
    }
}

fn arc_from_props(props: &Props, log: &mut Log) -> AArc6 {
    let layer = altium_layer_from_name(&read_string(props, "LAYER", ""), log);
    AArc6 {
        is_locked: read_bool(props, "LOCKED", false),
        is_keepout: read_bool(props, "KEEPOUT", false),
        is_polygonoutline: false,
        layer_v6: layer,
        layer_v7: layer::UNKNOWN,
        layer,
        net: net_of(props),
        component: component_of(props),
        polygon: polygon_of(props),
        subpolyindex: read_int(props, "SUBPOLYINDEX", i32::from(ALTIUM_POLYGON_NONE)) as u16,
        keepoutrestrictions: read_int(props, "KEEPOUTRESTRICTIONS", i32::from(ALTIUM_KEEPOUT_ALL)) as u8,
        unionindex: read_int(props, "UNIONINDEX", 0) as u32,
        center: V2::new(read_len(props, "LOCATION.X", "0mil", log), -read_len(props, "LOCATION.Y", "0mil", log)),
        radius: read_len(props, "RADIUS", "0mil", log) as u32,
        startangle: read_double(props, "STARTANGLE", 0.0),
        endangle: read_double(props, "ENDANGLE", 0.0),
        width: read_len(props, "WIDTH", "0mil", log),
    }
}

fn pad_from_props(props: &Props, log: &mut Log) -> APad6 {
    let layer = altium_layer_from_name(&read_string(props, "LAYER", ""), log);
    let name = read_string(props, "NAME", "");
    let default_shape = read_string(props, "SHAPE", "");
    let size = V2::new(read_len(props, "XSIZE", "0mil", log), read_len(props, "YSIZE", "0mil", log));
    let (topshape, alt_top, radius_top) = layer_shape(props, "TOPLAYERSHAPE", "TOPLAYERCRPCT", &default_shape);
    let (botshape, alt_bot, radius_bot) = layer_shape(props, "BOTTOMLAYERSHAPE", "BOTTOMLAYERCRPCT", &default_shape);
    let mut alt_shape = [pad_shape_alt::UNKNOWN; 32];
    let mut cornerradius = [0u8; 32];
    alt_shape[0] = alt_top;
    cornerradius[0] = radius_top;
    alt_shape[31] = alt_bot;
    cornerradius[31] = radius_bot;
    for n in 1..=30 {
        let shape_key = format!("MIDLAYER{n}SHAPE");
        let radius_key = format!("MIDLAYER{n}CRPCT");
        let (_, alt, radius) = layer_shape(props, &shape_key, &radius_key, &default_shape);
        alt_shape[n] = alt;
        cornerradius[n] = radius;
    }
    let mut holeoffset = [V2::default(); 32];
    for n in 0..32 {
        let x_key = format!("PADXOFFSET{n}");
        let y_key = format!("PADYOFFSET{n}");
        if props.contains_key(&x_key) || props.contains_key(&y_key) {
            holeoffset[n] = V2::new(read_len(props, &x_key, "0mil", log), -read_len(props, &y_key, "0mil", log));
        }
    }
    let holerotation = read_double(props, "HOLEROTATION", 0.0);
    let holeshape = read_int(props, "HOLETYPE", i32::from(pad_hole_shape::ROUND)) as u8;
    let slotsize = read_len(props, "HOLEWIDTH", "0mil", log);
    let padmode = read_int(props, "PADMODE", 0) as u8;
    let size_and_shape = Some(Box::new(APad6SizeAndShape {
        holeshape,
        slotsize,
        slotrotation: holerotation,
        inner_size: [V2::default(); 29],
        inner_shape: [0u8; 29],
        holeoffset,
        alt_shape,
        cornerradius,
    }));
    APad6 {
        is_locked: read_bool(props, "LOCKED", false),
        is_tent_top: read_bool(props, "TENTINGTOP", false),
        is_tent_bottom: read_bool(props, "TENTINGBOTTOM", false),
        is_test_fab_top: false,
        is_test_fab_bottom: false,
        name,
        layer_v6: layer,
        layer_v7: layer::UNKNOWN,
        layer,
        net: net_of(props),
        component: component_of(props),
        position: V2::new(read_len(props, "X", "0mil", log), -read_len(props, "Y", "0mil", log)),
        topsize: size,
        midsize: size,
        botsize: size,
        holesize: read_len(props, "HOLESIZE", "0mil", log),
        topshape,
        midshape: topshape,
        botshape,
        padmode,
        direction: read_double(props, "ROTATION", 0.0),
        plated: read_bool(props, "PLATED", true),
        pastemaskexpansionmode: mode_of(&read_string(props, "PASTEMASKEXPANSIONMODE", "")),
        pastemaskexpansionmanual: read_len(props, "PASTEMASKEXPANSION_MANUAL", "0mil", log),
        soldermaskexpansionmode: mode_of(&read_string(props, "SOLDERMASKEXPANSIONMODE", "")),
        soldermaskexpansionmanual: read_len(props, "SOLDERMASKEXPANSION_MANUAL", "0mil", log),
        holerotation,
        tolayer: layer::UNKNOWN,
        fromlayer: layer::UNKNOWN,
        pad_to_die_length: 0,
        pad_to_die_delay: 0,
        size_and_shape,
    }
}

fn via_from_props(props: &Props, log: &mut Log) -> AVia6 {
    let mut via = AVia6 {
        is_locked: read_bool(props, "LOCKED", false),
        is_tent_top: read_bool(props, "TENTINGTOP", false),
        is_tent_bottom: read_bool(props, "TENTINGBOTTOM", false),
        is_test_fab_top: false,
        is_test_fab_bottom: false,
        net: net_of(props),
        component: component_of(props),
        position: V2::new(read_len(props, "X", "0mil", log), -read_len(props, "Y", "0mil", log)),
        pos_tolerance: 2147483640,
        neg_tolerance: 2147483640,
        diameter: read_len(props, "DIAMETER", "0mil", log),
        holesize: read_len(props, "HOLESIZE", "0mil", log),
        thermal_relief_airgap: 0,
        thermal_relief_conductorcount: 0,
        thermal_relief_conductorwidth: 0,
        soldermask_expansion_front: 0,
        soldermask_expansion_back: 0,
        soldermask_expansion_manual: false,
        soldermask_expansion_linked: false,
        soldermask_expansion_from_hole: false,
        layer_start: 0,
        layer_end: 0,
        viamode: pad_mode::SIMPLE,
        diameter_by_layer: [0; 32],
    };
    via.layer_start = altium_layer_from_name(&read_string(props, "STARTLAYER", ""), log);
    via.layer_end = altium_layer_from_name(&read_string(props, "ENDLAYER", ""), log);
    via.soldermask_expansion_manual = mode_of(&read_string(props, "SOLDERMASKEXPANSIONMODE", "")) == mode::MANUAL;
    let manual = read_string(props, "SOLDERMASKEXPANSION_MANUAL", "0mil");
    let front = props.get("CSE").cloned().unwrap_or(manual.clone());
    let back = props.get("CSB").cloned().unwrap_or(manual);
    via.soldermask_expansion_front = len_of_value(&front);
    via.soldermask_expansion_back = len_of_value(&back);
    via
}

fn track_from_props(props: &Props, log: &mut Log) -> ATrack6 {
    let layer = altium_layer_from_name(&read_string(props, "LAYER", ""), log);
    ATrack6 {
        is_locked: read_bool(props, "LOCKED", false),
        is_keepout: read_bool(props, "KEEPOUT", false),
        is_polygonoutline: read_bool(props, "POLYGONOUTLINE", false),
        layer_v6: layer,
        layer_v7: layer::UNKNOWN,
        layer,
        net: net_of(props),
        component: component_of(props),
        polygon: polygon_of(props),
        subpolyindex: read_int(props, "SUBPOLYINDEX", i32::from(ALTIUM_POLYGON_NONE)) as u16,
        keepoutrestrictions: read_int(props, "KEEPOUTRESTRICTIONS", i32::from(ALTIUM_KEEPOUT_ALL)) as u8,
        unionindex: read_int(props, "UNIONINDEX", 0) as u32,
        start: V2::new(read_len(props, "X1", "0mil", log), -read_len(props, "Y1", "0mil", log)),
        end: V2::new(read_len(props, "X2", "0mil", log), -read_len(props, "Y2", "0mil", log)),
        width: read_len(props, "WIDTH", "0mil", log),
    }
}

fn text_from_props(props: &Props, log: &mut Log) -> AText6 {
    let layer = altium_layer_from_name(&read_string(props, "LAYER", ""), log);
    let ttf = read_bool(props, "USETTFONTS", false);
    let justify = "TTFINVERTEDTEXTJUSTIFY";
    AText6 {
        layer_v6: layer,
        layer_v7: layer::UNKNOWN,
        layer,
        component: component_of(props),
        position: V2::new(read_len(props, "X", "0mil", log), -read_len(props, "Y", "0mil", log)),
        height: read_len(props, "HEIGHT", "0mil", log),
        rotation: read_double(props, "ROTATION", 0.0),
        strokewidth: read_len(props, "WIDTH", "0mil", log),
        strokefonttype: StrokeFontType::Default,
        is_bold: read_bool(props, "BOLD", false),
        is_italic: read_bool(props, "ITALIC", false),
        is_mirrored: read_bool(props, "MIRROR", false),
        is_inverted: read_bool(props, "INVERTED", false),
        is_inverted_rect: read_bool(props, "INVERTED", false),
        is_frame: read_bool(props, "USEINVERTEDRECTANGLE", false),
        is_offset_border: false,
        is_justification_valid: props.contains_key(justify),
        margin_border_width: read_len(props, "INVERTEDTTTEXTBORDER", "0mil", log),
        textbox_rect_width: read_len(props, "INVRECTWIDTH", "0mil", log),
        textbox_rect_height: read_len(props, "INVRECTHEIGHT", "0mil", log),
        text_offset_width: read_len(props, "TTFOFFSETFROMINVERTEDRECT", "0mil", log),
        textbox_rect_justification: read_int(props, justify, text_position::CENTER_CENTER),
        widestring_index: 0,
        is_comment: read_bool(props, "COMMENT", false),
        is_designator: read_bool(props, "DESIGNATOR", false),
        fonttype: if ttf { text_type::TRUETYPE } else { text_type::STROKE },
        fontname: read_string(props, "FONTNAME", ""),
        barcode_fontname: String::new(),
        barcode_margin: V2::new(0, 0),
        barcode_type: barcode_type::CODE39,
        barcode_inverted: false,
        barcode_name: String::new(),
        barcode_show_text: false,
        text: read_string(props, "TEXT", ""),
    }
}

fn raw_contour(props: &Props, declared: i32, x_prefix: &str, y_prefix: &str, log: &mut Log) -> Vec<AltiumVertice> {
    let mut contour = Vec::new();
    for i in 0..declared.max(0) {
        let (x, y) = (format!("{x_prefix}{i}"), format!("{y_prefix}{i}"));
        if !props.contains_key(&x) && !props.contains_key(&y) {
            log.push(format!("a region declares {declared} vertices and holds {i}"));
            break;
        }
        contour.push(AltiumVertice::at(V2::new(raw_prop(props, &x), -raw_prop(props, &y))));
    }
    contour
}

fn raw_holes(props: &Props, holecount: i32, log: &mut Log) -> Vec<Vec<AltiumVertice>> {
    let declared = usize::try_from(holecount).unwrap_or(0);
    if declared > props.len() {
        log.push(format!("a region declares {declared} holes, more than its record has properties"));
    }
    (0..declared.min(props.len()))
        .map(|h| raw_contour(props, read_int(props, &format!("HOLE{h}VERTEXCOUNT"), 0), &format!("H{h}VX"), &format!("H{h}VY"), log))
        .filter(|hole| !hole.is_empty())
        .collect()
}

fn region_from_props(props: &Props, extended: bool, log: &mut Log) -> ARegion6 {
    let layer = altium_layer_from_name(&read_string(props, "LAYER", ""), log);
    let is_cutout = read_bool(props, "ISBOARDCUTOUT", false);
    let pkind = read_int(props, "KIND", 0);
    let kind = if is_cutout {
        AltiumRegionKind::BoardCutout
    } else {
        match pkind {
            0 => AltiumRegionKind::Copper,
            1 => AltiumRegionKind::PolygonCutout,
            2 => AltiumRegionKind::DashedOutline,
            3 => AltiumRegionKind::Unknown3,
            4 => AltiumRegionKind::CavityDefinition,
            _ => AltiumRegionKind::Unknown,
        }
    };
    let holecount = read_int(props, "HOLECOUNT", 0);
    let outline = if extended {
        let mut outline = Vec::new();
        altium_parse_polygons(props, &mut outline);
        outline
    } else {
        raw_contour(props, read_int(props, "MAINCONTOURVERTEXCOUNT", 0), "MVX", "MVY", log)
    };
    let holes = raw_holes(props, holecount, log);
    ARegion6 {
        is_locked: read_bool(props, "LOCKED", false),
        is_teardrop: read_bool(props, "TEARDROP", false),
        is_keepout: read_bool(props, "KEEPOUT", false),
        is_shapebased: read_bool(props, "ISSHAPEBASED", false),
        layer_v6: layer,
        layer_v7: layer::UNKNOWN,
        layer,
        net: net_of(props),
        component: component_of(props),
        polygon: polygon_of(props),
        subpolyindex: read_int(props, "SUBPOLYINDEX", i32::from(ALTIUM_POLYGON_NONE)) as u16,
        keepoutrestrictions: read_int(props, "KEEPOUTRESTRICTIONS", i32::from(ALTIUM_KEEPOUT_ALL)) as u8,
        holecount: holes.len() as u16,
        kind,
        outline,
        holes,
    }
}
