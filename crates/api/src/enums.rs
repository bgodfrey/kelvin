// Port of KiCad 10.0.8 common/api/api_enums.cpp and pcbnew/api/api_pcb_enums.cpp: the conversions between the API's
// enums and the model's.

use kelvin_engine::pcb::layer::*;
use kelvin_engine::pcb::padstack::{DrillShape, PadShape, PadstackMode, UnconnectedLayerMode};
use kelvin_engine::pcb::shape::LineStyle;
use kelvin_engine::pcb::text::{HAlign, VAlign};
use kelvin_engine::pcb::track::ViaType;

use crate::kiapi::board::types as bt;
use crate::kiapi::common::types as ct;

pub const UNSELECTED_LAYER: PcbLayerId = PcbLayerId(-2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KicadT {
    PcbFootprint,
    PcbPad,
    PcbShape,
    PcbBarcode,
    PcbReferenceImage,
    PcbField,
    PcbGenerator,
    PcbText,
    PcbTextbox,
    PcbTable,
    PcbTablecell,
    PcbTrace,
    PcbVia,
    PcbArc,
    PcbMarker,
    PcbDimension,
    PcbDimAligned,
    PcbDimOrthogonal,
    PcbDimRadial,
    PcbDimLeader,
    PcbDimCenter,
    PcbZone,
    PcbGroup,
    PcbPoint,
    PcbTarget,
    SchGroup,
    SchMarker,
    SchJunction,
    SchNoConnect,
    SchBusWireEntry,
    SchBusBusEntry,
    SchLine,
    SchShape,
    SchRuleArea,
    SchBitmap,
    SchTextbox,
    SchText,
    SchTable,
    SchTablecell,
    SchLabel,
    SchGlobalLabel,
    SchHierLabel,
    SchDirectiveLabel,
    SchField,
    SchSymbol,
    SchSheetPin,
    SchSheet,
    SchPin,
    LibSymbol,
    WsgLine,
    WsgRect,
    WsgPoly,
    WsgText,
    WsgBitmap,
    WsgPage,
}

const OBJECT_TYPES: &[(ct::KiCadObjectType, KicadT)] = {
    use ct::KiCadObjectType as K;
    &[
        (K::KotPcbFootprint, KicadT::PcbFootprint),
        (K::KotPcbPad, KicadT::PcbPad),
        (K::KotPcbShape, KicadT::PcbShape),
        (K::KotPcbBarcode, KicadT::PcbBarcode),
        (K::KotPcbReferenceImage, KicadT::PcbReferenceImage),
        (K::KotPcbField, KicadT::PcbField),
        (K::KotPcbGenerator, KicadT::PcbGenerator),
        (K::KotPcbText, KicadT::PcbText),
        (K::KotPcbTextbox, KicadT::PcbTextbox),
        (K::KotPcbTable, KicadT::PcbTable),
        (K::KotPcbTablecell, KicadT::PcbTablecell),
        (K::KotPcbTrace, KicadT::PcbTrace),
        (K::KotPcbVia, KicadT::PcbVia),
        (K::KotPcbArc, KicadT::PcbArc),
        (K::KotPcbMarker, KicadT::PcbMarker),
        (K::KotPcbDimension, KicadT::PcbDimension),
        (K::KotPcbZone, KicadT::PcbZone),
        (K::KotPcbGroup, KicadT::PcbGroup),
        (K::KotPcbPoint, KicadT::PcbPoint),
        (K::KotSchGroup, KicadT::SchGroup),
        (K::KotSchMarker, KicadT::SchMarker),
        (K::KotSchJunction, KicadT::SchJunction),
        (K::KotSchNoConnect, KicadT::SchNoConnect),
        (K::KotSchBusWireEntry, KicadT::SchBusWireEntry),
        (K::KotSchBusBusEntry, KicadT::SchBusBusEntry),
        (K::KotSchLine, KicadT::SchLine),
        (K::KotSchShape, KicadT::SchShape),
        (K::KotSchRuleArea, KicadT::SchRuleArea),
        (K::KotSchBitmap, KicadT::SchBitmap),
        (K::KotSchTextbox, KicadT::SchTextbox),
        (K::KotSchText, KicadT::SchText),
        (K::KotSchTable, KicadT::SchTable),
        (K::KotSchTablecell, KicadT::SchTablecell),
        (K::KotSchLabel, KicadT::SchLabel),
        (K::KotSchGlobalLabel, KicadT::SchGlobalLabel),
        (K::KotSchHierLabel, KicadT::SchHierLabel),
        (K::KotSchDirectiveLabel, KicadT::SchDirectiveLabel),
        (K::KotSchField, KicadT::SchField),
        (K::KotSchSymbol, KicadT::SchSymbol),
        (K::KotSchSheetPin, KicadT::SchSheetPin),
        (K::KotSchSheet, KicadT::SchSheet),
        (K::KotSchPin, KicadT::SchPin),
        (K::KotLibSymbol, KicadT::LibSymbol),
        (K::KotWsgLine, KicadT::WsgLine),
        (K::KotWsgRect, KicadT::WsgRect),
        (K::KotWsgPoly, KicadT::WsgPoly),
        (K::KotWsgText, KicadT::WsgText),
        (K::KotWsgBitmap, KicadT::WsgBitmap),
        (K::KotWsgPage, KicadT::WsgPage),
    ]
};

pub fn kicad_t_from_proto(value: i32) -> Option<KicadT> {
    OBJECT_TYPES.iter().find(|(proto, _)| *proto as i32 == value).map(|(_, kicad)| *kicad)
}

pub fn kicad_t_to_proto(value: KicadT) -> ct::KiCadObjectType {
    OBJECT_TYPES.iter().find(|(_, kicad)| *kicad == value).map_or(ct::KiCadObjectType::KotUnknown, |(proto, _)| *proto)
}

const FIXED_LAYERS: &[(bt::BoardLayer, PcbLayerId)] = {
    use bt::BoardLayer as L;
    &[
        (L::BlUndefined, UNDEFINED_LAYER),
        (L::BlUnselected, UNSELECTED_LAYER),
        (L::BlFCu, F_CU),
        (L::BlBCu, B_CU),
        (L::BlBAdhes, B_ADHES),
        (L::BlFAdhes, F_ADHES),
        (L::BlBPaste, B_PASTE),
        (L::BlFPaste, F_PASTE),
        (L::BlBSilkS, B_SILKS),
        (L::BlFSilkS, F_SILKS),
        (L::BlBMask, B_MASK),
        (L::BlFMask, F_MASK),
        (L::BlDwgsUser, DWGS_USER),
        (L::BlCmtsUser, CMTS_USER),
        (L::BlEco1User, ECO1_USER),
        (L::BlEco2User, ECO2_USER),
        (L::BlEdgeCuts, EDGE_CUTS),
        (L::BlMargin, MARGIN),
        (L::BlBCrtYd, B_CRTYD),
        (L::BlFCrtYd, F_CRTYD),
        (L::BlBFab, B_FAB),
        (L::BlFFab, F_FAB),
        (L::BlRescue, RESCUE),
    ]
};

const PROTO_IN1_CU: i32 = bt::BoardLayer::BlIn1Cu as i32;
const PROTO_IN30_CU: i32 = bt::BoardLayer::BlIn30Cu as i32;
const PROTO_USER_1: i32 = bt::BoardLayer::BlUser1 as i32;
const PROTO_USER_9: i32 = bt::BoardLayer::BlUser9 as i32;
const PROTO_USER_10: i32 = bt::BoardLayer::BlUser10 as i32;
const PROTO_USER_45: i32 = bt::BoardLayer::BlUser45 as i32;

pub fn layer_to_proto(layer: PcbLayerId) -> i32 {
    if let Some((proto, _)) = FIXED_LAYERS.iter().find(|(_, id)| *id == layer) {
        return *proto as i32;
    }
    let id = layer.0;
    if layer.is_copper() && (IN1_CU.0..=IN30_CU.0).contains(&id) {
        return PROTO_IN1_CU + (id - IN1_CU.0) / 2;
    }
    if id >= USER_1.0 && id < PCB_LAYER_ID_COUNT && id & 1 == 1 {
        let number = (id - USER_1.0) / 2 + 1;
        return if number <= 9 { PROTO_USER_1 + number - 1 } else { PROTO_USER_10 + number - 10 };
    }
    bt::BoardLayer::BlUnknown as i32
}

pub fn layer_from_proto(value: i32) -> PcbLayerId {
    if let Some((_, id)) = FIXED_LAYERS.iter().find(|(proto, _)| *proto as i32 == value) {
        return *id;
    }
    match value {
        PROTO_IN1_CU..=PROTO_IN30_CU => PcbLayerId(IN1_CU.0 + (value - PROTO_IN1_CU) * 2),
        PROTO_USER_1..=PROTO_USER_9 => PcbLayerId(USER_1.0 + (value - PROTO_USER_1) * 2),
        PROTO_USER_10..=PROTO_USER_45 => PcbLayerId(USER_1.0 + (value - PROTO_USER_10 + 9) * 2),
        _ => UNDEFINED_LAYER,
    }
}

pub fn h_align_to_proto(value: HAlign) -> ct::HorizontalAlignment {
    match value {
        HAlign::Left => ct::HorizontalAlignment::HaLeft,
        HAlign::Center => ct::HorizontalAlignment::HaCenter,
        HAlign::Right => ct::HorizontalAlignment::HaRight,
    }
}

pub fn h_align_from_proto(value: ct::HorizontalAlignment) -> HAlign {
    match value {
        ct::HorizontalAlignment::HaLeft => HAlign::Left,
        ct::HorizontalAlignment::HaRight => HAlign::Right,
        _ => HAlign::Center,
    }
}

pub fn v_align_to_proto(value: VAlign) -> ct::VerticalAlignment {
    match value {
        VAlign::Top => ct::VerticalAlignment::VaTop,
        VAlign::Center => ct::VerticalAlignment::VaCenter,
        VAlign::Bottom => ct::VerticalAlignment::VaBottom,
    }
}

pub fn v_align_from_proto(value: ct::VerticalAlignment) -> VAlign {
    match value {
        ct::VerticalAlignment::VaTop => VAlign::Top,
        ct::VerticalAlignment::VaBottom => VAlign::Bottom,
        _ => VAlign::Center,
    }
}

pub fn line_style_to_proto(value: LineStyle) -> ct::StrokeLineStyle {
    match value {
        LineStyle::Default => ct::StrokeLineStyle::SlsDefault,
        LineStyle::Solid => ct::StrokeLineStyle::SlsSolid,
        LineStyle::Dash => ct::StrokeLineStyle::SlsDash,
        LineStyle::Dot => ct::StrokeLineStyle::SlsDot,
        LineStyle::DashDot => ct::StrokeLineStyle::SlsDashdot,
        LineStyle::DashDotDot => ct::StrokeLineStyle::SlsDashdotdot,
    }
}

pub fn line_style_from_proto(value: ct::StrokeLineStyle) -> LineStyle {
    match value {
        ct::StrokeLineStyle::SlsUnknown | ct::StrokeLineStyle::SlsDefault => LineStyle::Default,
        ct::StrokeLineStyle::SlsSolid => LineStyle::Solid,
        ct::StrokeLineStyle::SlsDash => LineStyle::Dash,
        ct::StrokeLineStyle::SlsDot => LineStyle::Dot,
        ct::StrokeLineStyle::SlsDashdot => LineStyle::DashDot,
        ct::StrokeLineStyle::SlsDashdotdot => LineStyle::DashDotDot,
    }
}

pub fn drill_shape_to_proto(value: DrillShape) -> bt::DrillShape {
    match value {
        DrillShape::Circle => bt::DrillShape::DsCircle,
        DrillShape::Oblong => bt::DrillShape::DsOblong,
        DrillShape::Undefined => bt::DrillShape::DsUndefined,
    }
}

pub fn drill_shape_from_proto(value: bt::DrillShape) -> DrillShape {
    match value {
        bt::DrillShape::DsCircle => DrillShape::Circle,
        bt::DrillShape::DsOblong => DrillShape::Oblong,
        bt::DrillShape::DsUnknown | bt::DrillShape::DsUndefined => DrillShape::Undefined,
    }
}

pub fn pad_shape_to_proto(value: PadShape) -> bt::PadStackShape {
    match value {
        PadShape::Circle => bt::PadStackShape::PssCircle,
        PadShape::Rectangle => bt::PadStackShape::PssRectangle,
        PadShape::Oval => bt::PadStackShape::PssOval,
        PadShape::Trapezoid => bt::PadStackShape::PssTrapezoid,
        PadShape::RoundRect => bt::PadStackShape::PssRoundrect,
        PadShape::ChamferedRect => bt::PadStackShape::PssChamferedrect,
        PadShape::Custom => bt::PadStackShape::PssCustom,
    }
}

pub fn pad_shape_from_proto(value: bt::PadStackShape) -> PadShape {
    match value {
        bt::PadStackShape::PssUnknown | bt::PadStackShape::PssCircle => PadShape::Circle,
        bt::PadStackShape::PssRectangle => PadShape::Rectangle,
        bt::PadStackShape::PssOval => PadShape::Oval,
        bt::PadStackShape::PssTrapezoid => PadShape::Trapezoid,
        bt::PadStackShape::PssRoundrect => PadShape::RoundRect,
        bt::PadStackShape::PssChamferedrect => PadShape::ChamferedRect,
        bt::PadStackShape::PssCustom => PadShape::Custom,
    }
}

pub fn padstack_mode_to_proto(value: PadstackMode) -> bt::PadStackType {
    match value {
        PadstackMode::Normal => bt::PadStackType::PstNormal,
        PadstackMode::FrontInnerBack => bt::PadStackType::PstFrontInnerBack,
        PadstackMode::Custom => bt::PadStackType::PstCustom,
    }
}

pub fn padstack_mode_from_proto(value: bt::PadStackType) -> PadstackMode {
    match value {
        bt::PadStackType::PstUnknown | bt::PadStackType::PstNormal => PadstackMode::Normal,
        bt::PadStackType::PstFrontInnerBack => PadstackMode::FrontInnerBack,
        bt::PadStackType::PstCustom => PadstackMode::Custom,
    }
}

pub fn via_type_to_proto(value: ViaType) -> bt::ViaType {
    match value {
        ViaType::Through => bt::ViaType::VtThrough,
        ViaType::Blind => bt::ViaType::VtBlind,
        ViaType::Buried => bt::ViaType::VtBuried,
        ViaType::Micro => bt::ViaType::VtMicro,
    }
}

pub fn via_type_from_proto(value: bt::ViaType) -> ViaType {
    match value {
        bt::ViaType::VtUnknown | bt::ViaType::VtThrough => ViaType::Through,
        bt::ViaType::VtBlindBuried | bt::ViaType::VtBlind => ViaType::Blind,
        bt::ViaType::VtBuried => ViaType::Buried,
        bt::ViaType::VtMicro => ViaType::Micro,
    }
}

pub fn zone_connection_to_proto(value: i32) -> bt::ZoneConnectionStyle {
    match value {
        -1 => bt::ZoneConnectionStyle::ZcsInherited,
        0 => bt::ZoneConnectionStyle::ZcsNone,
        1 => bt::ZoneConnectionStyle::ZcsThermal,
        2 => bt::ZoneConnectionStyle::ZcsFull,
        3 => bt::ZoneConnectionStyle::ZcsPthThermal,
        _ => bt::ZoneConnectionStyle::ZcsUnknown,
    }
}

pub fn zone_connection_from_proto(value: bt::ZoneConnectionStyle) -> i32 {
    match value {
        bt::ZoneConnectionStyle::ZcsUnknown | bt::ZoneConnectionStyle::ZcsInherited => -1,
        bt::ZoneConnectionStyle::ZcsNone => 0,
        bt::ZoneConnectionStyle::ZcsThermal => 1,
        bt::ZoneConnectionStyle::ZcsFull => 2,
        bt::ZoneConnectionStyle::ZcsPthThermal => 3,
    }
}

pub fn unconnected_layer_mode_to_proto(value: UnconnectedLayerMode) -> bt::UnconnectedLayerRemoval {
    match value {
        UnconnectedLayerMode::KeepAll => bt::UnconnectedLayerRemoval::UlrKeep,
        UnconnectedLayerMode::RemoveAll => bt::UnconnectedLayerRemoval::UlrRemove,
        UnconnectedLayerMode::RemoveExceptStartAndEnd => bt::UnconnectedLayerRemoval::UlrRemoveExceptStartAndEnd,
        UnconnectedLayerMode::StartEndOnly => bt::UnconnectedLayerRemoval::UlrStartEndOnly,
    }
}

pub fn unconnected_layer_mode_from_proto(value: bt::UnconnectedLayerRemoval) -> UnconnectedLayerMode {
    match value {
        bt::UnconnectedLayerRemoval::UlrUnknown | bt::UnconnectedLayerRemoval::UlrKeep => UnconnectedLayerMode::KeepAll,
        bt::UnconnectedLayerRemoval::UlrRemove => UnconnectedLayerMode::RemoveAll,
        bt::UnconnectedLayerRemoval::UlrRemoveExceptStartAndEnd => UnconnectedLayerMode::RemoveExceptStartAndEnd,
        bt::UnconnectedLayerRemoval::UlrStartEndOnly => UnconnectedLayerMode::StartEndOnly,
    }
}
