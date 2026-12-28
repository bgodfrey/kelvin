// Port of KiCad 10.0.8 pcbnew/pcb_io/altium/altium_parser_pcb.cpp: the records that are property lists.

use std::collections::BTreeSet;

use crate::io_error::IoError;
use super::binary_parser::AltiumBinaryParser;
use super::parser_pcb::{ABoard6LayerStackup, ALTIUM_NET_UNCONNECTED, AltiumConnectStyle, AltiumPolygonHatchstyle, AltiumRuleKind, AltiumUnit, AltiumVertice, altium_layer_from_name, altium_parse_polygons, altium_versioned_layer, no_props, parsed, read_altium_stackup_from_properties, unique_layer_names};
use super::props_utils::{Props, read_bool, read_double, read_int, read_kicad_unit, read_string, read_unicode_string};
use super::Log;
use crate::geom::vector2d::V2;

#[derive(Debug, Clone)]
pub struct ALibrary {
    pub layercount: i32,
    pub stackup: Vec<ABoard6LayerStackup>,
    pub layer_names: BTreeSet<String>,
}

impl ALibrary {
    pub fn read(reader: &mut AltiumBinaryParser, log: &mut Log) -> Result<ALibrary, IoError> {
        let props = reader.read_properties();
        no_props(&props, "Library stream has no properties!")?;
        let layercount = read_int(&props, "LAYERSETSCOUNT", 1) + 1;
        let mut stackup = read_altium_stackup_from_properties(&props, log);
        let layer_names = unique_layer_names(&mut stackup);
        parsed(reader, "Library stream was not parsed correctly!")?;
        Ok(ALibrary { layercount, stackup, layer_names })
    }
}

#[derive(Debug, Clone)]
pub struct ABoard6 {
    pub origin: V2,
    pub sheetpos: V2,
    pub sheetsize: V2,
    pub layercount: i32,
    pub stackup: Vec<ABoard6LayerStackup>,
    pub layer_names: BTreeSet<String>,
    pub board_vertices: Vec<AltiumVertice>,
    pub discarded_vertices: i32,
}

impl ABoard6 {
    pub fn read(reader: &mut AltiumBinaryParser, log: &mut Log) -> Result<ABoard6, IoError> {
        let props = reader.read_properties();
        no_props(&props, "Board6 stream has no properties!")?;
        let board = ABoard6::from_props(&props, log);
        parsed(reader, "Board6 stream was not parsed correctly!")?;
        Ok(board)
    }

    pub fn from_props(props: &Props, log: &mut Log) -> ABoard6 {
        let unit = |key: &str| read_kicad_unit(props, key, "0mil");
        let origin = V2::new(unit("ORIGINX"), -unit("ORIGINY"));
        let sheetpos = V2::new(unit("SHEETX"), -unit("SHEETY"));
        let sheetsize = V2::new(unit("SHEETWIDTH"), unit("SHEETHEIGHT"));
        let layercount = read_int(props, "LAYERSETSCOUNT", 1) + 1;
        let mut stackup = read_altium_stackup_from_properties(props, log);
        let layer_names = unique_layer_names(&mut stackup);
        let mut board_vertices = Vec::new();
        let discarded_vertices = altium_parse_polygons(props, &mut board_vertices);
        ABoard6 { origin, sheetpos, sheetsize, layercount, stackup, layer_names, board_vertices, discarded_vertices }
    }
}

#[derive(Debug, Clone)]
pub struct AClass6 {
    pub name: String,
    pub uniqueid: String,
    pub kind: i32,
    pub names: Vec<String>,
}

impl AClass6 {
    pub fn read(reader: &mut AltiumBinaryParser) -> Result<AClass6, IoError> {
        let props = reader.read_properties();
        no_props(&props, "Classes6 stream has no properties!")?;
        let mut names = Vec::new();
        for i in 0.. {
            match props.get(&format!("M{i}")) {
                Some(name) => names.push(name.clone()),
                None => break,
            }
        }
        let class = AClass6 {
            name: read_string(&props, "NAME", ""),
            uniqueid: read_string(&props, "UNIQUEID", ""),
            kind: read_int(&props, "KIND", -1),
            names,
        };
        parsed(reader, "Classes6 stream was not parsed correctly")?;
        Ok(class)
    }
}

#[derive(Debug, Clone)]
pub struct AComponent6 {
    pub layer: u32,
    pub position: V2,
    pub rotation: f64,
    pub locked: bool,
    pub nameon: bool,
    pub commenton: bool,
    pub source_unique_id: String,
    pub source_hierachical_path: String,
    pub sourcedesignator: String,
    pub sourcefootprintlibrary: String,
    pub pattern: String,
    pub sourcecomponentlibrary: String,
    pub sourcelibreference: String,
    pub nameautoposition: i32,
    pub commentautoposition: i32,
}

impl AComponent6 {
    pub fn read(reader: &mut AltiumBinaryParser, log: &mut Log) -> Result<AComponent6, IoError> {
        let props = reader.read_properties();
        no_props(&props, "Components6 stream has no props")?;
        let component = AComponent6::from_props(&props, log);
        parsed(reader, "Components6 stream was not parsed correctly")?;
        Ok(component)
    }

    pub fn from_props(props: &Props, log: &mut Log) -> AComponent6 {
        let mut source_unique_id = read_string(props, "SOURCEUNIQUEID", "");
        if let Some(rest) = source_unique_id.strip_prefix('\\') {
            source_unique_id = rest.to_string();
        }
        AComponent6 {
            layer: altium_layer_from_name(&read_string(props, "LAYER", ""), log),
            position: V2::new(read_kicad_unit(props, "X", "0mil"), -read_kicad_unit(props, "Y", "0mil")),
            rotation: read_double(props, "ROTATION", 0.0),
            locked: read_bool(props, "LOCKED", false),
            nameon: read_bool(props, "NAMEON", true),
            commenton: read_bool(props, "COMMENTON", false),
            sourcedesignator: read_string(props, "SOURCEDESIGNATOR", ""),
            source_unique_id,
            source_hierachical_path: read_string(props, "SOURCEHIERARCHICALPATH", ""),
            sourcefootprintlibrary: read_unicode_string(props, "SOURCEFOOTPRINTLIBRARY", ""),
            pattern: read_unicode_string(props, "PATTERN", ""),
            sourcecomponentlibrary: read_string(props, "SOURCECOMPONENTLIBRARY", ""),
            sourcelibreference: read_string(props, "SOURCELIBREFERENCE", ""),
            nameautoposition: read_int(props, "NAMEAUTOPOSITION", 0),
            commentautoposition: read_int(props, "COMMENTAUTOPOSITION", 0),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ADimension6 {
    pub layer_v6: u32,
    pub layer_v7: u32,
    pub layer: u32,
    pub kind: i32,
    pub textformat: String,
    pub textprefix: String,
    pub textsuffix: String,
    pub height: i32,
    pub angle: f64,
    pub linewidth: u32,
    pub textheight: u32,
    pub textlinewidth: u32,
    pub textprecision: i32,
    pub textgap: u32,
    pub textbold: bool,
    pub textitalic: bool,
    pub arrowsize: i32,
    pub textunit: AltiumUnit,
    pub xy1: V2,
    pub reference_point: Vec<V2>,
    pub text_point: Vec<V2>,
}

impl ADimension6 {
    pub fn read(reader: &mut AltiumBinaryParser, log: &mut Log) -> Result<ADimension6, IoError> {
        reader.skip(2);
        let props = reader.read_properties();
        no_props(&props, "Dimensions6 stream has no props")?;
        let unit = |key: &str, default: &str| read_kicad_unit(&props, key, default);
        let layer_v6 = altium_layer_from_name(&read_string(&props, "LAYER", ""), log);
        let layer_v7 = altium_layer_from_name(&read_string(&props, "LAYER_V7", ""), log);
        let refcount = read_int(&props, "REFERENCES_COUNT", 0);
        let reference_point = (0..refcount.max(0))
            .map(|i| V2::new(unit(&format!("REFERENCE{i}POINTX"), "0mil"), -unit(&format!("REFERENCE{i}POINTY"), "0mil")))
            .collect();
        let mut text_point = Vec::new();
        for i in 1.. {
            let (x, y) = (format!("TEXT{i}X"), format!("TEXT{i}Y"));
            if !props.contains_key(&x) || !props.contains_key(&y) {
                break;
            }
            text_point.push(V2::new(unit(&x, "0mil"), -unit(&y, "0mil")));
        }
        let textunit = match read_string(&props, "TEXTDIMENSIONUNIT", "Millimeters").as_str() {
            "Inches" => AltiumUnit::Inch,
            "Mils" => AltiumUnit::Mils,
            "Millimeters" => AltiumUnit::Mm,
            "Centimeters" => AltiumUnit::Cm,
            _ => AltiumUnit::Unknown,
        };
        let dimension = ADimension6 {
            layer_v6,
            layer_v7,
            layer: altium_versioned_layer(layer_v6, layer_v7),
            kind: read_int(&props, "DIMENSIONKIND", 0),
            textformat: read_string(&props, "TEXTFORMAT", ""),
            textprefix: read_string(&props, "TEXTPREFIX", ""),
            textsuffix: read_string(&props, "TEXTSUFFIX", ""),
            height: unit("HEIGHT", "0mil"),
            angle: read_double(&props, "ANGLE", 0.0),
            linewidth: unit("LINEWIDTH", "10mil") as u32,
            textheight: unit("TEXTHEIGHT", "10mil") as u32,
            textlinewidth: unit("TEXTLINEWIDTH", "6mil") as u32,
            textprecision: read_int(&props, "TEXTPRECISION", 2),
            textbold: read_bool(&props, "BOLD", false),
            textitalic: read_bool(&props, "ITALIC", false),
            textgap: unit("TEXTGAP", "10mil") as u32,
            arrowsize: unit("ARROWSIZE", "60mil"),
            textunit,
            xy1: V2::new(unit("X1", "0mil"), -unit("Y1", "0mil")),
            reference_point,
            text_point,
        };
        parsed(reader, "Dimensions6 stream was not parsed correctly")?;
        Ok(dimension)
    }
}

#[derive(Debug, Clone)]
pub struct AModel {
    pub name: String,
    pub id: String,
    pub is_embedded: bool,
    pub rotation: [f64; 3],
    pub z_offset: f64,
    pub checksum: i32,
}

impl AModel {
    pub fn read(reader: &mut AltiumBinaryParser) -> Result<AModel, IoError> {
        let props = reader.read_properties();
        no_props(&props, "Model stream has no properties!")?;
        let model = AModel {
            name: read_string(&props, "NAME", ""),
            id: read_string(&props, "ID", ""),
            is_embedded: read_bool(&props, "EMBED", false),
            rotation: [read_double(&props, "ROTX", 0.0), read_double(&props, "ROTY", 0.0), read_double(&props, "ROTZ", 0.0)],
            z_offset: read_double(&props, "DZ", 0.0),
            checksum: read_int(&props, "CHECKSUM", 0),
        };
        parsed(reader, "Model stream was not parsed correctly")?;
        Ok(model)
    }
}

#[derive(Debug, Clone)]
pub struct ANet6 {
    pub name: String,
}

impl ANet6 {
    pub fn read(reader: &mut AltiumBinaryParser) -> Result<ANet6, IoError> {
        let props = reader.read_properties();
        no_props(&props, "Nets6 stream has no properties")?;
        let net = ANet6::from_props(&props);
        parsed(reader, "Nets6 stream was not parsed correctly")?;
        Ok(net)
    }

    pub fn from_props(props: &Props) -> ANet6 {
        ANet6 { name: read_string(props, "NAME", "") }
    }
}

#[derive(Debug, Clone)]
pub struct APolygon6 {
    pub layer_v6: u32,
    pub layer_v7: u32,
    pub layer: u32,
    pub net: u16,
    pub locked: bool,
    pub hatchstyle: AltiumPolygonHatchstyle,
    pub gridsize: i32,
    pub trackwidth: i32,
    pub minprimlength: i32,
    pub useoctagons: bool,
    pub pourindex: i32,
    pub vertices: Vec<AltiumVertice>,
    pub discarded_vertices: i32,
}

impl APolygon6 {
    pub fn read(reader: &mut AltiumBinaryParser, log: &mut Log) -> Result<APolygon6, IoError> {
        let props = reader.read_properties();
        no_props(&props, "Polygons6 stream has no properties")?;
        let polygon = APolygon6::from_props(&props, log);
        parsed(reader, "Polygons6 stream was not parsed correctly")?;
        Ok(polygon)
    }

    pub fn from_props(props: &Props, log: &mut Log) -> APolygon6 {
        let layer_v6 = altium_layer_from_name(&read_string(props, "LAYER", ""), log);
        let layer_v7 = altium_layer_from_name(&read_string(props, "LAYER_V7", ""), log);
        let hatchstyle = match read_string(props, "HATCHSTYLE", "").as_str() {
            "Solid" => AltiumPolygonHatchstyle::Solid,
            "45Degree" => AltiumPolygonHatchstyle::Degree45,
            "90Degree" => AltiumPolygonHatchstyle::Degree90,
            "Horizontal" => AltiumPolygonHatchstyle::Horizontal,
            "Vertical" => AltiumPolygonHatchstyle::Vertical,
            "None" => AltiumPolygonHatchstyle::None,
            _ => AltiumPolygonHatchstyle::Unknown,
        };
        let mut vertices = Vec::new();
        let discarded_vertices = altium_parse_polygons(props, &mut vertices);
        APolygon6 {
            layer_v6,
            layer_v7,
            layer: altium_versioned_layer(layer_v6, layer_v7),
            net: read_int(props, "NET", i32::from(ALTIUM_NET_UNCONNECTED)) as u16,
            locked: read_bool(props, "LOCKED", false),
            hatchstyle,
            gridsize: read_kicad_unit(props, "GRIDSIZE", "0mil"),
            trackwidth: read_kicad_unit(props, "TRACKWIDTH", "0mil"),
            minprimlength: read_kicad_unit(props, "MINPRIMLENGTH", "0mil"),
            useoctagons: read_bool(props, "USEOCTAGONS", false),
            pourindex: read_int(props, "POURINDEX", 0),
            vertices,
            discarded_vertices,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ARule6 {
    pub name: String,
    pub priority: i32,
    pub enabled: bool,
    pub kind: AltiumRuleKind,
    pub scope1expr: String,
    pub scope2expr: String,
    pub clearance_gap: i32,
    pub min_limit: i32,
    pub max_limit: i32,
    pub preferred_width: i32,
    pub width: i32,
    pub min_width: i32,
    pub max_width: i32,
    pub hole_width: i32,
    pub min_hole_width: i32,
    pub max_hole_width: i32,
    pub planeclearance_clearance: i32,
    pub soldermask_expansion: i32,
    pub pastemask_expansion: i32,
    pub polygonconnect_airgapwidth: i32,
    pub polygonconnect_reliefconductorwidth: i32,
    pub polygonconnect_reliefentries: i32,
    pub polygonconnect_style: AltiumConnectStyle,
}

impl Default for ARule6 {
    fn default() -> ARule6 {
        ARule6 {
            name: String::new(),
            priority: 0,
            enabled: true,
            kind: AltiumRuleKind::Unknown,
            scope1expr: String::new(),
            scope2expr: String::new(),
            clearance_gap: 0,
            min_limit: 0,
            max_limit: 0,
            preferred_width: 0,
            width: 0,
            min_width: 0,
            max_width: 0,
            hole_width: 0,
            min_hole_width: 0,
            max_hole_width: 0,
            planeclearance_clearance: 0,
            soldermask_expansion: 0,
            pastemask_expansion: 0,
            polygonconnect_airgapwidth: 0,
            polygonconnect_reliefconductorwidth: 0,
            polygonconnect_reliefentries: 0,
            polygonconnect_style: AltiumConnectStyle::Unknown,
        }
    }
}

impl ARule6 {
    pub fn read(reader: &mut AltiumBinaryParser) -> Result<ARule6, IoError> {
        reader.skip(2);
        let props = reader.read_properties();
        no_props(&props, "Rules6 stream has no props")?;
        let rule = ARule6::from_props(&props);
        parsed(reader, "Rules6 stream was not parsed correctly")?;
        Ok(rule)
    }

    pub fn from_props(props: &Props) -> ARule6 {
        let unit = |key: &str, default: &str| read_kicad_unit(props, key, default);
        let mut rule = ARule6 {
            name: read_string(props, "NAME", ""),
            priority: read_int(props, "PRIORITY", 1),
            enabled: read_bool(props, "ENABLED", true),
            scope1expr: read_string(props, "SCOPE1EXPRESSION", ""),
            scope2expr: read_string(props, "SCOPE2EXPRESSION", ""),
            ..ARule6::default()
        };
        match read_string(props, "RULEKIND", "").as_str() {
            "Clearance" => {
                rule.kind = AltiumRuleKind::Clearance;
                rule.clearance_gap = unit("GAP", "10mil");
            }
            "BoardOutlineClearance" => {
                rule.kind = AltiumRuleKind::BoardOutlineClearance;
                rule.clearance_gap = unit("GAP", "10mil");
            }
            "DiffPairsRouting" => rule.kind = AltiumRuleKind::DiffPairRoutings,
            "Height" => rule.kind = AltiumRuleKind::Height,
            "HoleSize" => {
                rule.kind = AltiumRuleKind::HoleSize;
                rule.min_limit = unit("MINLIMIT", "1mil");
                rule.max_limit = unit("MAXLIMIT", "150mil");
            }
            "HoleToHoleClearance" => {
                rule.kind = AltiumRuleKind::HoleToHoleClearance;
                rule.clearance_gap = unit("GAP", "10mil");
            }
            "RoutingVias" => {
                rule.kind = AltiumRuleKind::RoutingVias;
                rule.width = unit("WIDTH", "20mil");
                rule.min_width = unit("MINWIDTH", "20mil");
                rule.max_width = unit("MAXWIDTH", "50mil");
                rule.hole_width = unit("HOLEWIDTH", "10mil");
                rule.min_hole_width = unit("MINHOLEWIDTH", "10mil");
                rule.max_hole_width = unit("MAXHOLEWIDTH", "28mil");
            }
            "Width" => {
                rule.kind = AltiumRuleKind::Width;
                rule.min_limit = unit("MINLIMIT", "6mil");
                rule.max_limit = unit("MAXLIMIT", "40mil");
                rule.preferred_width = unit("PREFEREDWIDTH", &read_string(props, "PREFERREDWIDTH", "6mil"));
            }
            "PasteMaskExpansion" => {
                rule.kind = AltiumRuleKind::PasteMaskExpansion;
                rule.pastemask_expansion = unit("EXPANSION", "0");
            }
            "SolderMaskExpansion" => {
                rule.kind = AltiumRuleKind::SolderMaskExpansion;
                rule.soldermask_expansion = unit("EXPANSION", "4mil");
            }
            "PlaneClearance" => {
                rule.kind = AltiumRuleKind::PlaneClearance;
                rule.planeclearance_clearance = unit("CLEARANCE", "10mil");
            }
            "PolygonConnect" => {
                rule.kind = AltiumRuleKind::PolygonConnect;
                rule.polygonconnect_airgapwidth = unit("AIRGAPWIDTH", "10mil");
                rule.polygonconnect_reliefconductorwidth = unit("RELIEFCONDUCTORWIDTH", "10mil");
                rule.polygonconnect_reliefentries = read_int(props, "RELIEFENTRIES", 4);
                rule.polygonconnect_style = match read_string(props, "CONNECTSTYLE", "").as_str() {
                    "Direct" => AltiumConnectStyle::Direct,
                    "Relief" => AltiumConnectStyle::Relief,
                    "NoConnect" => AltiumConnectStyle::None,
                    _ => AltiumConnectStyle::Unknown,
                };
            }
            _ => rule.kind = AltiumRuleKind::Unknown,
        }
        rule
    }
}

#[derive(Debug, Clone, Default)]
pub struct ASmartUnion6 {
    pub unionindex: i32,
    pub is_tuning: bool,
    pub is_diffpair: bool,
    pub style: i32,
    pub gap: i32,
    pub amplitude: i32,
    pub minamplitude: i32,
    pub mitterradiusratio: f64,
    pub singleside: bool,
    pub baseline: Vec<V2>,
    pub baselinecoupled: Vec<V2>,
}

impl ASmartUnion6 {
    pub fn read(reader: &mut AltiumBinaryParser) -> Result<ASmartUnion6, IoError> {
        let props = reader.read_properties();
        no_props(&props, "SmartUnions stream has no props")?;
        let unit = |key: &str| read_kicad_unit(&props, key, "0mil");
        let read_baseline = |prefix: &str| {
            let mut out: Vec<V2> = Vec::new();
            for i in 0.. {
                let base = format!("{prefix}{i}.");
                let first_x = format!("{base}X1");
                if !props.contains_key(&first_x) {
                    break;
                }
                let a = V2::new(unit(&first_x), -unit(&format!("{base}Y1")));
                let b = V2::new(unit(&format!("{base}X2")), -unit(&format!("{base}Y2")));
                for pt in [a, b] {
                    if out.last() != Some(&pt) {
                        out.push(pt);
                    }
                }
            }
            out
        };
        let union = ASmartUnion6 {
            unionindex: read_int(&props, "UNIONINDEX", 0),
            is_tuning: read_bool(&props, "TRACETUNINGVALID", false),
            is_diffpair: !read_string(&props, "TUNEDOBJECTDIFFPAIR", "").is_empty(),
            style: read_int(&props, "STYLE", 0),
            gap: unit("GAP"),
            amplitude: unit("AMPLITUDE"),
            minamplitude: unit("MINAMPLITUDE"),
            mitterradiusratio: read_double(&props, "MITTERRADIUSRATIO", 0.0),
            singleside: read_bool(&props, "SINGLESIDE", false),
            baseline: read_baseline("LINE"),
            baselinecoupled: read_baseline("LINEOTHER"),
        };
        parsed(reader, "SmartUnions stream was not parsed correctly")?;
        Ok(union)
    }
}
