// Port of the ENUM_MAP registrations of KiCad 10.0.8 that property tables name: the integer value of each enumerator and its label, in registration order.

type Map = &'static [(i32, &'static str)];

pub static BACKDRILL_MODE: Map = &[(0, "No backdrill"), (1, "Backdrill bottom"), (2, "Backdrill top"), (3, "Backdrill both")];
pub static BARCODE_ECC_T: Map = &[(1, "L (Low)"), (2, "M (Medium)"), (3, "Q (Quartile)"), (4, "H (High)")];
pub static BARCODE_T: Map = &[(0, "CODE_39"), (1, "CODE_128"), (2, "DATA_MATRIX"), (3, "QR_CODE"), (4, "MICRO_QR_CODE")];
pub static CAPPING_MODE: Map = &[(0, "From board stackup"), (1, "Capped"), (2, "Not capped")];
pub static COVERING_MODE: Map = &[(0, "From board stackup"), (1, "Covered"), (2, "Not covered")];
pub static FILLING_MODE: Map = &[(0, "From board stackup"), (1, "Filled"), (2, "Not filled")];
pub static PLUGGING_MODE: Map = &[(0, "From board stackup"), (1, "Plugged"), (2, "Not plugged")];
pub static TENTING_MODE: Map = &[(0, "From board stackup"), (1, "Tented"), (2, "Not tented")];
pub static DIM_ARROW_DIRECTION: Map = &[(0, "Inward"), (1, "Outward")];
pub static DIM_PRECISION: Map = &[
    (0, "0"),
    (1, "0.0"),
    (2, "0.00"),
    (3, "0.000"),
    (4, "0.0000"),
    (5, "0.00000"),
    (6, "0.00 in / 0 mils / 0.0 mm"),
    (7, "0.000 / 0 / 0.00"),
    (8, "0.0000 / 0.0 / 0.000"),
    (9, "0.00000 / 0.00 / 0.0000"),
];
pub static DIM_TEXT_BORDER: Map = &[(0, "None"), (1, "Rectangle"), (2, "Circle")];
pub static DIM_TEXT_POSITION: Map = &[(0, "Outside"), (1, "Inline"), (2, "Manual")];
pub static DIM_UNITS_FORMAT: Map = &[(0, "1234.0"), (1, "1234.0 mm"), (2, "1234.0 (mm)")];
pub static DIM_UNITS_MODE: Map = &[(0, "Inches"), (1, "Mils"), (2, "Millimeters"), (3, "Automatic")];
pub static ELECTRICAL_PINTYPE: Map = &[
    (0, "Input"),
    (1, "Output"),
    (2, "Bidirectional"),
    (3, "Tri-state"),
    (4, "Passive"),
    (5, "Free"),
    (6, "Unspecified"),
    (7, "Power input"),
    (8, "Power output"),
    (9, "Open collector"),
    (10, "Open emitter"),
    (11, "Unconnected"),
];
pub static FILL_T: Map = &[(1, "None"), (2, "Body outline color"), (3, "Body background color"), (4, "Fill color")];
pub static FLAG_SHAPE: Map = &[(5, "Dot"), (6, "Circle"), (7, "Diamond"), (8, "Rectangle")];
pub static GRAPHIC_PINSHAPE: Map = &[
    (0, "Line"),
    (1, "Inverted"),
    (2, "Clock"),
    (3, "Inverted clock"),
    (4, "Input low"),
    (5, "Clock low"),
    (6, "Output low"),
    (7, "Falling edge clock"),
    (8, "NonLogic"),
];
pub static GR_TEXT_H_ALIGN_T: Map = &[(-1, "Left"), (0, "Center"), (1, "Right")];
pub static GR_TEXT_V_ALIGN_T: Map = &[(-1, "Top"), (0, "Center"), (1, "Bottom")];
pub static ISLAND_REMOVAL_MODE: Map = &[(0, "Always"), (1, "Never"), (2, "Below area limit")];
pub static LABEL_SHAPE: Map = &[(0, "Input"), (1, "Output"), (2, "Bidirectional"), (3, "Tri-state"), (4, "Passive")];
pub static LENGTH_TUNING_MODE: Map = &[(0, "Single track"), (1, "Differential pair"), (2, "Diff pair skew")];
pub static LINE_STYLE: Map = &[(0, "Solid"), (1, "Dashed"), (2, "Dotted"), (3, "Dash-Dot"), (4, "Dash-Dot-Dot")];
pub static LINE_ENDING_STYLE: Map = &[(0, "None"), (1, "Arrow"), (4, "Open Arrow"), (2, "Circle"), (3, "Square")];
pub static PAD_ATTRIB: Map = &[(0, "Through-hole"), (1, "SMD"), (2, "Edge connector"), (3, "NPTH, mechanical")];
pub static PAD_DRILL_POST_MACHINING_MODE: Map = &[(1, "Not post-machined"), (2, "Counterbore"), (3, "Countersink")];
pub static PAD_DRILL_SHAPE: Map = &[(0, "Undefined"), (1, "Round"), (2, "Oblong")];
pub static PAD_PROP: Map = &[
    (0, "None"),
    (1, "BGA pad"),
    (2, "Fiducial, global to board"),
    (3, "Fiducial, local to footprint"),
    (4, "Test point pad"),
    (5, "Heatsink pad"),
    (6, "Castellated pad"),
    (7, "Mechanical pad"),
    (8, "Press-fit pad"),
];
pub static PAD_SHAPE: Map = &[
    (0, "Circle"),
    (1, "Rectangle"),
    (2, "Oval"),
    (3, "Trapezoid"),
    (4, "Rounded rectangle"),
    (5, "Chamfered rectangle"),
    (6, "Custom"),
];
pub static PIN_ORIENTATION: Map = &[(0, "Right"), (1, "Left"), (2, "Up"), (3, "Down")];
pub static PLACEMENT_SOURCE_T: Map = &[(0, "Sheet Name"), (1, "Component Class"), (2, "Group")];
pub static PNS_MEANDER_SIDE: Map = &[(0, "Left"), (1, "Right"), (2, "Default")];
pub static SHAPE_T: Map = &[(0, "Segment"), (1, "Rectangle"), (2, "Arc"), (3, "Circle"), (4, "Polygon"), (5, "Bezier"), (6, "Ellipse"), (7, "Elliptical Arc")];
pub static SYMBOL_ORIENTATION_PROP: Map = &[(0, "0"), (1, "90"), (2, "180"), (3, "270")];
pub static UI_FILL_MODE: Map = &[(0, "None"), (1, "Solid"), (2, "Hatch"), (3, "Reverse Hatch"), (4, "Cross-hatch")];
pub static UNCONNECTED_LAYER_MODE: Map = &[
    (0, "All copper layers"),
    (2, "Connected layers only"),
    (3, "Front, back and connected layers"),
    (1, "Start and end layers only"),
];
pub static VIATYPE: Map = &[(4, "Through"), (2, "Blind"), (3, "Buried"), (1, "Micro")];
pub static WIRE_STYLE: Map = &[(-1, "Default"), (0, "Solid"), (1, "Dashed"), (2, "Dotted"), (3, "Dash-Dot"), (4, "Dash-Dot-Dot")];
pub static ZONE_CONNECTION: Map = &[(-1, "Inherited"), (0, "None"), (1, "Thermal reliefs"), (2, "Solid"), (3, "Thermal reliefs for PTH")];
pub static ZONE_FILL_MODE: Map = &[(0, "Solid fill"), (1, "Hatch pattern"), (2, "Copper thieving")];

pub static KICAD_T: Map = &[
    (-1, "<not used>"),
    (2, "Screen"),
    (87, "Schematic"),
    (3, "Footprint"),
    (4, "Pad"),
    (5, "Graphic"),
    (6, "Reference Image"),
    (8, "Generator"),
    (7, "Text"),
    (9, "Text"),
    (10, "Text Box"),
    (11, "Table"),
    (12, "Table Cell"),
    (13, "Track"),
    (15, "Track"),
    (14, "Via"),
    (16, "Marker"),
    (19, "Dimension"),
    (23, "Dimension"),
    (21, "Dimension"),
    (22, "Dimension"),
    (20, "Leader"),
    (24, "Target"),
    (30, "Point"),
    (25, "Zone"),
    (26, "ItemList"),
    (27, "NetInfo"),
    (28, "Group"),
    (18, "Barcode"),
    (56, "Marker"),
    (57, "Junction"),
    (58, "No-Connect Flag"),
    (59, "Wire Entry"),
    (60, "Bus Entry"),
    (61, "Line"),
    (62, "Bitmap"),
    (51, "Graphic"),
    (68, "Rule Area"),
    (53, "Text"),
    (54, "Text Box"),
    (63, "Table"),
    (64, "Table Cell"),
    (65, "Net Label"),
    (69, "Directive Label"),
    (66, "Global Label"),
    (67, "Hierarchical Label"),
    (52, "Field"),
    (70, "Symbol"),
    (55, "Pin"),
    (72, "Sheet Pin"),
    (73, "Sheet"),
    (71, "Group"),
    (86, "SCH Screen"),
    (50, "Symbol"),
    (88, "Gerber Layout"),
    (89, "Draw Item"),
    (90, "Image"),
];
