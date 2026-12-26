// Port of KiCad 10.0.8 pcbnew/pcb_shape.cpp (the property registrations).

use crate::properties::prelude::*;
use crate::properties::pred::pcb_shape::*;

pub static PCB_SHAPE: Class = Class {
    name: "PCB_SHAPE",
    bases: &["BOARD_CONNECTED_ITEM", "EDA_SHAPE"],
    props: &[
        Property { name: "Layer", kind: K::Enum(Choices::AllLayers), ..D },
        Property { name: "Number Box", group: "Pad Primitives", kind: K::Bool, avail: Some(show_number_box_property), hidden: HIDE_RULES_EDITOR, ..D },
        Property { name: "Thermal Spoke Template", group: "Pad Primitives", kind: K::Bool, avail: Some(show_spoke_template_property), hidden: HIDE_RULES_EDITOR, ..D },
        Property { name: "Soldermask", group: "Technical Layers", kind: K::Bool, avail: Some(is_external_cu_layer), ..D },
        Property { name: "Soldermask Margin Override", group: "Technical Layers", kind: K::OptInt, display: Display::Size, avail: Some(is_external_cu_layer), ..D },
    ],
    replaced: &[("BOARD_CONNECTED_ITEM", "Layer")],
    masked: &[("EDA_SHAPE", "Fill Color"), ("EDA_SHAPE", "Line Color")],
    avail_overrides: &[("BOARD_CONNECTED_ITEM", "Net", is_copper), ("BOARD_ITEM", "Position X", is_polygon_or_ellipse), ("BOARD_ITEM", "Position Y", is_polygon_or_ellipse), ("EDA_SHAPE", "Center X", is_circle), ("EDA_SHAPE", "Center Y", is_circle), ("EDA_SHAPE", "End X", is_not_circle_or_ellipse), ("EDA_SHAPE", "End Y", is_not_circle_or_ellipse), ("EDA_SHAPE", "Fill", is_not_bezier_or_ellipse_arc), ("EDA_SHAPE", "Radius", is_circle), ("EDA_SHAPE", "Start X", is_not_circle_or_ellipse), ("EDA_SHAPE", "Start Y", is_not_circle_or_ellipse)],
    write_overrides: &[],
};

