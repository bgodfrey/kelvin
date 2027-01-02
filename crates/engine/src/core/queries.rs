use crate::core::{Effect, ReadScope};
use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::geom::V2;
use crate::kiid::Kiid;

use super::args::{ArgDef, ArgKind, Args, missing_document};
use super::design::{Design, DocId};
use crate::sim::simulator::{command_dialog, queries as sim};
use super::sim_model_editor;
use super::{
    CommandError, Engine, calc, drawing_sheet, drc_rules, item_properties, library, listing, pcb_item, pcb_property, sch_annotate, sch_bus, sch_cvpcb,
    sch_fields, sch_fields_table, sch_find, sch_grid, sch_item, sch_terminal, variants,
};

pub struct QueryDef {
    pub name: &'static str,
    pub effects: &'static [Effect],
    pub scope: ReadScope,
    pub title: &'static str,
    pub description: &'static str,
    pub args: &'static [ArgDef],
    pub run: fn(&Engine, &Args) -> Result<Value, CommandError>,
}

pub const ITEM_KINDS: &[&str] = &[
    "symbol", "sheet", "junction", "no_connect", "bus_entry", "wire", "bus", "polyline",
    "arc", "circle", "rectangle", "bezier", "rule_area", "text", "label", "global_label",
    "hierarchical_label", "netclass_flag", "text_box", "table", "image", "group", "footprint", "gr_line",
    "gr_rect", "gr_arc", "gr_circle", "gr_poly", "gr_curve", "gr_ellipse", "gr_ellipse_arc", "gr_text",
    "gr_text_box", "dimension", "target", "barcode", "point", "segment", "via", "zone",
    "generated", "property", "pad", "fp_line", "fp_rect", "fp_arc", "fp_circle", "fp_poly",
    "fp_curve", "fp_ellipse", "fp_ellipse_arc", "fp_text", "fp_text_box",
];

pub static QUERIES: &[QueryDef] = &[
    super::rigid_flex::REPORT,
    QueryDef {
        name: "summary",
        effects: &[],
        scope: ReadScope::Any,
        title: "Summary",
        description: "Returns the project, the revision, the undo and redo depth, each document with its item counts per \
                      kind and whether a save would write it, and the sheet hierarchy.",
        args: &[],
        run: summary,
    },
    QueryDef {
        name: "items",
        effects: &[],
        scope: ReadScope::Any,
        title: "List items",
        description: "Lists the items of one document in file order with id, kind, position in nanometres, and a short \
                      label, one page at a time. A board lists footprints, graphics, tracks, zones, points, groups, and \
                      generators in that order.",
        args: &[
            ArgDef::new("document", ArgKind::Text, "The document, as summary names it; leave it out when the design has one, or when ids or kind fit only one."),
            ArgDef::new("kind", ArgKind::Text, "Only items of this kind. Left out, items of every kind.").values(ITEM_KINDS),
            ArgDef::new("ids", ArgKind::Ids, "Only these items; they name their document. Left out, no id filter."),
            ArgDef::new("box", ArgKind::Box, "Only items whose position is inside [x1, y1, x2, y2], in nanometres. Left out, no area filter."),
            ArgDef::new("offset", ArgKind::Integer, "The number of matching items to skip.").default("0"),
            ArgDef::new("limit", ArgKind::Integer, "The largest number of items to return.").default("100"),
        ],
        run: items,
    },
    QueryDef {
        name: "item",
        effects: &[],
        scope: ReadScope::Any,
        title: "Show item",
        description: "Returns one item as KiCad file text, exactly as a save writes it, with its document, kind, label and \
                      position in nanometres.",
        args: &[
            ArgDef::new("id", ArgKind::Id, "The item.").required(),
            ArgDef::new("document", ArgKind::Text, "The document that holds it, as summary names it, or \"board\"; needed only when two documents have an item with this id."),
        ],
        run: item,
    },
    sch_annotate::ANNOTATION_CHECK,
    crate::pcb::model3d::BOARD_MODEL3D,
    sch_grid::GRID_SNAP,
    super::pcb_item_reads::ORIGIN,
    super::pcb_item_reads::BOUNDING_BOX,
    super::pcb_item_reads::PAD_POLYGON,
    super::pcb_item_reads::TEXT_EXTENTS,
    sch_terminal::TERMINAL_POINT,
    sch_bus::BUS_MEMBERS,
    sch_fields::SYMBOL_FIELDS,
    sch_fields_table::SYMBOL_FIELDS_TABLE,
    sch_find::SCHEMATIC_FIND,
    super::sch_search::SEARCH,
    super::pcb_from_board::FOOTPRINT_PINS,
    drc_rules::DRC_RULES,
    drc_rules::DRC_RULE_MATCHES,
    super::checks::DRC_MARKERS,
    super::pcb_autoroute::ROUTE_SELECTED_ANCHORS,
    super::pcb_autoroute::AUTOROUTE_INTENT,
    super::pcb_route_contract::FAILED,
    super::pcb_courtyard_conflicts::COURTYARD_CONFLICTS,
    super::pcb_paste::PASTE,
    super::pcb_multichannel::MULTICHANNEL_AREAS,
    super::pcb_multichannel_generate::RULE_AREA_SOURCES,
    super::checks::DRC_REPORT,
    super::checks::ERC_MARKERS,
    super::checks::ERC_REPORT,
    super::inspection::INSPECT_CLEARANCE,
    super::inspection::INSPECT_CONSTRAINTS,
    super::inspection::INSPECT_VIOLATION,
    super::inspection::DIFF_FOOTPRINT,
    super::sch_inspection::DIFF_SYMBOL,
    super::sch_bom::BOM_GENERATOR,
    super::sch_bom::BOM_NETLIST,
    sch_cvpcb::FOOTPRINT_ASSIGNMENTS,
    sch_cvpcb::FOOTPRINT_CANDIDATES,
    sch_cvpcb::FOOTPRINT_AUTO_ASSOCIATE,
    sch_cvpcb::FOOTPRINT_LEGACY,
    QueryDef {
        name: "library.list",
        effects: &[],
        scope: ReadScope::Any,
        title: "List libraries",
        description: "Lists the symbol or footprint libraries of the project and of the user as the library tables merge \
                      them (the project table wins a nickname; nested tables are expanded), with each library's type, \
                      resolved path, scope, and whether it is disabled, hidden, or on disk.",
        args: library::LIST_ARGS,
        run: library::list,
    },
    QueryDef {
        name: "library.items",
        effects: &[Effect::ContactsLibraryServer],
        scope: ReadScope::Any,
        title: "List library items",
        description: "Lists the symbols or footprints of one library in natural name order, with the description, \
                      keywords, and the counts a chooser shows, one page at a time. A library loads on first use and \
                      loads again when its file changed.",
        args: library::ITEMS_ARGS,
        run: library::items,
    },
    QueryDef {
        name: "library.item",
        effects: &[Effect::ContactsLibraryServer],
        scope: ReadScope::Any,
        title: "Show library item",
        description: "Returns one library symbol (fields, description, keywords, datasheet, footprint filters, units, \
                      and every pin) or one library footprint (description, keywords, attributes, pads, layers, and \
                      3D model names).",
        args: library::ITEM_ARGS,
        run: library::item,
    },
    QueryDef {
        name: "library.search",
        effects: &[Effect::ContactsLibraryServer],
        scope: ReadScope::Any,
        title: "Search libraries",
        description: "Searches the symbol or footprint libraries that a chooser lists with KiCad's ranking: every word \
                      must match, an exact name first, then the score (library id 16, name 8, keywords and library name \
                      4, description 1, doubled when a match starts the text). A footprint search can keep only the \
                      footprints that one symbol's footprint filters and pin count allow.",
        args: library::SEARCH_ARGS,
        run: library::search,
    },
    QueryDef {
        name: "item.properties",
        effects: &[],
        scope: ReadScope::Any,
        title: "Show properties",
        description: "Returns every property that is available for one item, in the order of KiCad's properties panel: name, \
                      group, type, unit (lengths are in nanometres), choices for an enum, the value, and whether item.set \
                      takes it. A property whose setter is not complete says why.",
        args: &[
            ArgDef::new("id", ArgKind::Id, "The item, or an item that it holds: a pad, a footprint field, a symbol pin, a sheet pin, a table cell.").required(),
            ArgDef::new("field", ArgKind::Text, "A field name of a schematic symbol, sheet or label, matched without case; id then names the item that holds it. Left out, the properties of id itself."),
        ],
        run: item_properties_query,
    },
    QueryDef {
        name: "sim.run",
        effects: &[Effect::RunsSimulator],
        scope: ReadScope::Any,
        title: "Run simulation",
        description: "Exports the schematic as KiCad's simulator does, runs ngspice, and returns the analysis, the current \
                      plot with its vectors, the signals that sim.trace takes, the operating points of an .op analysis, \
                      the integrated noise of a .noise analysis, the netlist, and the ngspice log.",
        args: &sim::RUN_ARGS,
        run: sim::sim_run,
    },
    QueryDef {
        name: "sim.probe",
        effects: &[Effect::RunsSimulator],
        scope: ReadScope::Any,
        title: "Probe the schematic",
        description: "Says which simulation signal a probe click at a sheet position names, as KiCad's probe tool does: a wire or                       junction gives the voltage of its net, a symbol pin gives the current of its symbol. The signal is null when                       nothing is hit, for the ground net, and for a symbol without a current.",
        args: &sim::PROBE_ARGS,
        run: sim::sim_probe,
    },
    QueryDef {
        name: "sim.tuner",
        effects: &[Effect::RunsSimulator],
        scope: ReadScope::Any,
        title: "Tuner of a symbol",
        description: "The value that the simulator's tuner starts from for a symbol and the range of its slider: half to twice the value;                       0 to 1 for a potentiometer. Refused for a symbol that is not a passive R, L or C or a V or I source.",
        args: &sim::TUNER_ARGS,
        run: sim::sim_tuner,
    },
    QueryDef {
        name: "sim.model_editor",
        effects: &[Effect::RunsSimulator],
        scope: ReadScope::Any,
        title: "Simulation model editor",
        description: "The state of KiCad's Simulation Model Editor for a symbol: the source, the devices and types, the parameters in their groups, the pin assignments, the code preview, and the library models. One edit may be applied to the state first. The call keeps no state: it returns a session, and the next call takes that session back.",
        args: &sim_model_editor::SIM_MODEL_EDITOR_ARGS,
        run: sim_model_editor::sim_model_editor,
    },
    QueryDef {
        name: "sim.library_model_editor",
        effects: &[Effect::RunsSimulator],
        scope: ReadScope::Any,
        title: "Simulation model editor of a library symbol",
        description: "The state of KiCad's Simulation Model Editor for a symbol of a symbol library, as the Symbol Properties dialog opens it: the same view as sim.model_editor, with the pins of the library symbol and its fields resolved without a schematic. The call keeps no state: it returns a session, and the next call takes that session back.",
        args: &sim_model_editor::SIM_LIBRARY_MODEL_EDITOR_ARGS,
        run: sim_model_editor::sim_library_model_editor,
    },
    QueryDef {
        name: "sim.ngspice",
        effects: &[Effect::RunsSimulator],
        scope: ReadScope::Any,
        title: "Find ngspice",
        description: "Says whether the simulator library, ngspice, is found, and where: the path given, the KELVIN_NGSPICE variable, the folders beside the application, the folder of KiCad, then the PATH.",
        args: &sim::NGSPICE_ARGS,
        run: sim::sim_ngspice,
    },
    QueryDef {
        name: "sim.signals",
        effects: &[Effect::RunsSimulator],
        scope: ReadScope::Any,
        title: "List simulation signals",
        description: "Runs the simulation and lists its signals as KiCad's simulator offers them: voltages first, an AC \
                      signal as gain and phase.",
        args: &sim::SIM_ARGS,
        run: sim::sim_signals,
    },
    QueryDef {
        name: "sim.trace",
        effects: &[Effect::RunsSimulator],
        scope: ReadScope::Any,
        title: "Simulation trace",
        description: "Runs the simulation and returns one signal as x and y values: time, frequency, or the sweep on x; \
                      volts, amperes, watts, or radians on y. A two-source DC sweep gives the number of sweeps.",
        args: &sim::TRACE_ARGS,
        run: sim::sim_trace,
    },
    QueryDef {
        name: "sim.workbook",
        effects: &[Effect::RunsSimulator],
        scope: ReadScope::Any,
        title: "Simulation workbook",
        description: "Returns the simulator's workbook: each analysis tab with its command, netlist options, traces and \
                      measurements, the user-defined signals, and the workbook text as KiCad saves it. With run, each \
                      tab runs in ngspice and returns its trace data, measurement values, cursor values and log; the \
                      saved text then holds what the run changed (deleted traces, measurement units).",
        args: &sim::WORKBOOK_ARGS,
        run: sim::sim_workbook,
    },
    QueryDef {
        name: "sim.command_form",
        effects: &[Effect::RunsSimulator],
        scope: ReadScope::Any,
        title: "Simulation command dialog fields",
        description: "Returns the fields of the Simulation Analysis dialog for a simulation command, as the dialog fills them from the command (or for a new tab with *): the page, the fields of every page, the nets, the sources that a DC sweep can take (voltage, current, resistor, TEMP), the voltage sources that a noise analysis can take, and the simulation command of the schematic's directives.",
        args: &command_dialog::FORM_ARGS,
        run: command_dialog::sim_command_form,
    },
    QueryDef {
        name: "sim.command_build",
        effects: &[Effect::RunsSimulator],
        scope: ReadScope::Any,
        title: "Simulation command from the dialog fields",
        description: "Returns the simulation command that the Simulation Analysis dialog writes for the fields of one page, or the dialog's message for a field that is empty or not valid.",
        args: &command_dialog::BUILD_ARGS,
        run: command_dialog::sim_command_build,
    },
    QueryDef {
        name: "sim.workbook_text",
        effects: &[Effect::RunsSimulator],
        scope: ReadScope::Any,
        title: "Workbook text of analysis tabs",
        description: "Returns the text that Save Workbook writes for a list of analysis tabs, each with its simulation command and the signals that it plots.",
        args: &sim::WORKBOOK_TEXT_ARGS,
        run: sim::sim_workbook_text,
    },
    QueryDef {
        name: "nets",
        effects: &[],
        scope: ReadScope::Board,
        title: "List nets",
        description: "Lists the board's nets with net code, name, effective net class, and pad count.",
        args: &[],
        run: listing::nets,
    },
    QueryDef {
        name: "components",
        effects: &[],
        scope: ReadScope::Any,
        title: "List components",
        description: "Lists the board's footprints (reference, value, footprint, layer, position, schematic path) and the \
                      schematic's symbols once per sheet instance (reference, value, library id, sheet, page, position, \
                      board path). A footprint and a symbol with the same path are one component.",
        args: &[],
        run: listing::components,
    },
    QueryDef {
        name: "layers",
        effects: &[],
        scope: ReadScope::Board,
        title: "List layers",
        description: "Lists the board's enabled layers with id, name, user name, and whether each is copper and \
                      visible, and the active layer, the opacities, the high-contrast mode, and the visible objects \
                      (visible_items, as the .kicad_prl names them), from the project's local settings.",
        args: &[],
        run: listing::layers,
    },
    QueryDef {
        name: "history",
        effects: &[],
        scope: ReadScope::Any,
        title: "Show history",
        description: "Lists the undo history oldest first: each entry's label, author, and whether it is applied or \
                      undone, with the number applied and the revision.",
        args: &[],
        run: listing::history,
    },
    drawing_sheet::QUERY_ITEMS,
    drawing_sheet::QUERY_ITEM,
    drawing_sheet::QUERY_SETTINGS,
    drawing_sheet::QUERY_PREVIEW,
    QueryDef {
        name: "calc.regulator",
        effects: &[],
        scope: ReadScope::Any,
        title: "Regulator calculator",
        description: "Calculates the resistors or the output voltage of an adjustable regulator with a divider, with the \
                      tolerance of the resistors and of the reference voltage, as KiCad's Regulators calculator does.",
        args: calc::INPUTS,
        run: calc::regulator,
    },
    QueryDef {
        name: "calc.resistor_combination",
        effects: &[],
        scope: ReadScope::Any,
        title: "Resistor combinations",
        description: "Finds the combination of two, three, and four resistors of an E series that is nearest to a target \
                      resistance, as KiCad's Resistor Calculator does.",
        args: calc::REQUIRED_INPUTS,
        run: calc::resistor_combination,
    },
    QueryDef {
        name: "calc.spacing_ipc2221",
        effects: &[],
        scope: ReadScope::Any,
        title: "IPC-2221 spacing",
        description: "Returns the minimum conductor spacing in metres for a voltage, for each of the seven cases of \
                      IPC-2221 table 6-1, as KiCad's Electrical Spacing calculator does.",
        args: calc::REQUIRED_INPUTS,
        run: calc::spacing_ipc2221,
    },
    QueryDef {
        name: "calc.spacing_iec60664",
        effects: &[],
        scope: ReadScope::Any,
        title: "IEC 60664 spacing",
        description: "Returns the clearance, creepage, and minimum groove width in millimetres of IEC 60664-1 for a \
                      pollution degree, material group, insulation type, field, altitude, and voltages. With the inputs \
                      overvoltage_category and rated_voltage_v it returns the rated impulse withstand voltage instead.",
        args: calc::REQUIRED_INPUTS,
        run: calc::spacing_iec60664,
    },
    QueryDef {
        name: "calc.via_size",
        effects: &[],
        scope: ReadScope::Any,
        title: "Via size calculator",
        description: "Calculates the resistance, voltage drop, power loss, ampacity, thermal resistance, capacitance, rise \
                      time degradation, inductance, and reactance of a via, as KiCad's Via Size calculator does.",
        args: calc::INPUTS,
        run: calc::via_size,
    },
    QueryDef {
        name: "calc.track_width",
        effects: &[],
        scope: ReadScope::Any,
        title: "Track width calculator",
        description: "Calculates the track width for a current, or the current for a track width, on external and internal \
                      layers by the IPC-2221 formula, with resistance, voltage drop, and power loss.",
        args: calc::INPUTS,
        run: calc::track_width,
    },
    QueryDef {
        name: "calc.fusing_current",
        effects: &[],
        scope: ReadScope::Any,
        title: "Fusing current calculator",
        description: "Solves the adiabatic fusing equation of a copper track for its width, thickness, current, or time to \
                      fuse, as KiCad's Fusing Current calculator does.",
        args: calc::INPUTS,
        run: calc::fusing_current,
    },
    QueryDef {
        name: "calc.cable_size",
        effects: &[],
        scope: ReadScope::Any,
        title: "Cable size calculator",
        description: "Calculates the diameter, area, linear resistance, ampacity, DC resistance, voltage drop, and \
                      dissipated power of a wire, from its diameter, area, resistance, or current density.",
        args: calc::INPUTS,
        run: calc::cable_size,
    },
    QueryDef {
        name: "calc.wavelength",
        effects: &[],
        scope: ReadScope::Any,
        title: "Wavelength calculator",
        description: "Calculates frequency, period, wavelength in vacuum and in a medium, and the speed in the medium from \
                      one of them and the relative permittivity and permeability.",
        args: calc::INPUTS,
        run: calc::wavelength,
    },
    QueryDef {
        name: "calc.attenuator",
        effects: &[],
        scope: ReadScope::Any,
        title: "RF attenuator calculator",
        description: "Calculates the resistors of a pi, tee, bridge, or splitter attenuator for an attenuation and two \
                      impedances.",
        args: calc::INPUTS,
        run: calc::attenuator,
    },
    QueryDef {
        name: "calc.transline",
        effects: &[],
        scope: ReadScope::Any,
        title: "Transmission line calculator",
        description: "Analyses or synthesizes a microstrip, coupled microstrip, stripline, coupled stripline, coplanar, \
                      grounded coplanar, twisted pair, coax, or rectangular waveguide line, as KiCad's Transmission Lines \
                      calculator does. A synthesis that did not converge says so and returns the last values.",
        args: calc::TRANSLINE,
        run: calc::transline,
    },
    QueryDef {
        name: "calc.eseries",
        effects: &[],
        scope: ReadScope::Any,
        title: "E series values",
        description: "Lists the values of an E series in one decade, as KiCad's E-Series memo does.",
        args: calc::ESERIES,
        run: calc::eseries,
    },
    QueryDef {
        name: "calc.color_code",
        effects: &[],
        scope: ReadScope::Any,
        title: "Resistor colour code",
        description: "Decodes the colour bands of a resistor into a resistance and a tolerance.",
        args: calc::BANDS,
        run: calc::color_code,
    },
    QueryDef {
        name: "calc.board_class",
        effects: &[],
        scope: ReadScope::Any,
        title: "Board classes",
        description: "Lists the minimum line width, clearance, and hole ratios of the six board classes of KiCad's Board \
                      Classes memo.",
        args: &[],
        run: calc::board_class,
    },
    QueryDef {
        name: "calc.galvanic_corrosion",
        effects: &[],
        scope: ReadScope::Any,
        title: "Galvanic corrosion",
        description: "Returns the electrode potentials of the metals of KiCad's Galvanic Corrosion memo and the table of \
                      potential differences with the verdict of each pair, for a threshold in millivolts (the input \
                      threshold_mv).",
        args: calc::INPUTS,
        run: calc::galvanic_corrosion,
    },
    super::sch_connection::CONNECTION_EXPAND,
    super::sch_netclass_assign::NETCLASS_ASSIGNMENT,
    super::pcb_netclass_assign::NETCLASS_ASSIGNMENT,
    super::sch_net_navigator::NET_NAVIGATOR,
    super::sch_bus_migration::BUS_MIGRATIONS,
    super::sch_change_symbols::UPDATE_SYMBOL_FIELDS,
    super::sch_rescue::RESCUE_CANDIDATES,
    super::sch_net_navigator::CONNECTION_AT,
    super::sch_sheet::SHEET_PIN_SYNC,
    super::sch_move_to_sheet::SHEET_DROP_TARGET,
    super::sch_drag::DRAG_NET_COLLISION,
    super::sch_clipboard::CLIPBOARD_COPY,
    super::circuit::CIRCUIT_COPY,
    super::sch_copy_text::COPY_AS_TEXT,
    super::sch_wire_label::WIRE_LABEL_NAME,
    super::sync::KICAD_NETLIST,
    super::sync::DESIGN_AUDIT,
    super::sync::ITEM_NAME,
    QueryDef {
        name: "variants",
        effects: &[],
        scope: ReadScope::Any,
        title: "Show design variants",
        description: "Returns the design variants of the schematic and of the board: the names (the schematic's in \
                      KiCad's menu order, the board's in file order), each description, and the current variant (empty \
                      for the default).",
        args: &[],
        run: variants::variants,
    },
    QueryDef {
        name: "variant.item",
        effects: &[],
        scope: ReadScope::Any,
        title: "Show item in a variant",
        description: "Returns a symbol, sheet, or footprint as one design variant gives it: DNP and the exclusions, and the \
                      text of each field. An empty variant gives the item's own values.",
        args: &[
            ArgDef::new("id", ArgKind::Id, "A symbol, sheet, or footprint.").required(),
            ArgDef::new("variant", ArgKind::Text, "The variant name; empty for the default variant.").default("\"\""),
            ArgDef::new("sheet_path", ArgKind::Text, "The sheet path of the instance; the first path that shows the item's sheet by default."),
        ],
        run: variants::variant_item,
    },
    QueryDef {
        name: "variant.compare",
        effects: &[],
        scope: ReadScope::Any,
        title: "Compare design versions",
        description: "Lists the parts that differ between two design variants: fitted or not, in the parts list or the \
                      position file, and every field text. An empty name is the main version. only_in marks a difference \
                      that only the schematic or only the board has: update the board from the schematic.",
        args: &[
            ArgDef::new("from", ArgKind::Text, "The version to compare from; empty for the main version.").default("\"\""),
            ArgDef::new("to", ArgKind::Text, "The version to compare to.").required(),
        ],
        run: crate::core::variant_compare::variant_compare,
    },
    super::pcb_select::SELECT_BOX,
    super::pcb_filter_selection::FILTER_SELECTION,
    super::similar::SELECT_SIMILAR,
    super::pcb_select::SELECT_LASSO,
    super::pcb_select_point::SELECT_POINT,
    super::pcb_corner::EDIT_POINTS,
    super::sch_point_editor::ITEM_EDIT_POINTS,
    super::pcb_corner::VERTICES,
    super::pcb_select::SELECT_NET,
    super::pcb_generators::GENERATORS,
    super::pcb_select::SELECT_SHEET,
    super::distances::LIST,
    super::pcb_snap::SNAP,
    super::pcb_inspect::STATISTICS,
    super::pcb_inspect::HYPERLYNX,
    super::pcb_inspect::IDF,
    super::pcb_inspect::VRML,
    super::pcb_inspect::SPECCTRA_DSN,
    super::pcb_inspect::MEASURE,
    super::pcb_expand::EXPAND_CONNECTION,
    super::pcb_sync_selection::SYNC_SELECTION,
    super::pcb_search::SEARCH,
    super::pcb_net_query::NETS,
    super::pcb_net_query::NET_ITEMS,
    super::pcb_net_query::RATSNEST,
    super::pcb_crosstalk::CROSSTALK,
    super::pcb_signals::CHECK_SIGNALS,
    super::rule_preset::CHECK,
    super::net_rules::NET_RULES,
    super::signal_type::WIDTHS,
    super::signal_type::MARKS,
    super::pcb_select_unconnected::SELECT_UNCONNECTED,
    super::pcb_migrate_3d::MIGRATE_3D_MODELS_MISSING,
    super::pcb_migrate_3d::UNRESOLVED_WRL_REFERENCES,
    super::pcb_select_unconnected::GRAB_UNCONNECTED,
    super::pcb_unroute::UNROUTE_SEGMENT_REMAINDER,
    super::pcb_net_inspector::NET_INSPECTOR,
    super::pcb_timing::TIMING,
    super::chip_pins::CHOICES,
    super::pcb_net_colors::NET_COLORS,
    super::setup::SETUP_QUERY,
    super::setup::REPORT,
    super::setup::CHECK_RULES,
    super::setup::TUNING_CALCULATE,
    super::footprint_edit::CHECK,
    super::pcb_zone_manager::AUTO_ASSIGNED_PRIORITIES,
    super::footprint_edit::WIZARDS_LIST,
    super::footprint_edit::COPY,
    super::footprint_edit::PAD_TABLE,
    super::footprint_edit::FIELD_TABLE,
    super::pcb_footprint_fields::FOOTPRINT_FIELD_TABLE,
    super::project_import_board::IMPORT_LAYERS,
    super::footprint_edit::EXPORT_FILE,
    super::symbol_edit::LIB_SYMBOL_TEXT,
    super::symbol_edit::LIB_SYMBOL_FILE_SYMBOLS,
    super::symbol_edit::LIB_ITEM_COPY,
    super::symbol_edit::LIB_SYMBOL_ITEMS,
    super::symbol_edit::LIB_SHAPE_EDIT_POINTS,
    super::symbol_edit::LIB_SYMBOL_CHECK,
    super::symbol_edit::SYMBOL_LIBRARY_LINKS,
    super::symbol_edit::SYMBOL_LIBRARY_FIELDS_TABLE,
    super::symbol_edit::LIB_SYMBOL_PIN_TABLE,
    super::symbol_edit::LIB_SYMBOL_PIN_TABLE_TEXT,
    super::symbol_edit::LIB_PIN_PARSE_TABLE,
    super::design_block::LIBRARIES,
    super::design_block::LIST,
    super::design_block::INFO,
    super::design_block::LAYOUT,
    super::parts_library::PART_SEARCH,
    super::components::COMPONENT_LIBRARIES, super::components::COMPONENT_SEARCH, super::components::COMPONENT_GET,
    super::components::COMPONENT_DIFFERENCES, super::components::COMPONENT_BOM,
    super::partreel::ONLINE_SEARCH,
    super::lceda::DEVICE_SEARCH,
    super::lceda::FOOTPRINT_SEARCH,
    super::lceda::BLOCK_SEARCH,
];

pub fn find_query(name: &str) -> Option<&'static QueryDef> {
    QUERIES.iter().chain(super::vcs::VCS_QUERIES).find(|def| def.name == name)
}

fn nanometres(doc: DocId, at: V2) -> (i64, i64) {
    let unit = match doc {
        DocId::Screen(_) => 100,
        DocId::Board | DocId::Footprint(_) | DocId::SymbolLib(_) => 1,
        DocId::DrawingSheet => panic!("a drawing sheet has no integer positions"),
    };
    (i64::from(at.x) * unit, i64::from(at.y) * unit)
}

fn summary(engine: &Engine, _: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let documents: Vec<Value> = design
        .documents()
        .into_iter()
        .map(|doc| {
            let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
            for (_, _, kind) in design.entries(doc) {
                *counts.entry(kind).or_default() += 1;
            }
            json!({
                "document": design.name(doc),
                "kind": match doc { DocId::Board => "board", DocId::DrawingSheet => "drawing_sheet", DocId::Footprint(_) => "footprint", DocId::Screen(_) => "schematic", DocId::SymbolLib(_) => unreachable!("documents lists no symbol library") },
                "items": design.item_count(doc),
                "counts": counts,
                "modified": engine.modified.contains(&doc),
            })
        })
        .collect();
    let sheets: Vec<Value> = design
        .schematic
        .iter()
        .flat_map(|schematic| &schematic.hierarchy)
        .map(|path| json!({ "path": path.path.as_string(), "page": path.page_number, "document": design.name(DocId::Screen(path.screen)) }))
        .collect();
    Ok(json!({
        "project": engine.project.as_ref().map(|project| project.name.clone()),
        "directory": design.dir.to_string_lossy(),
        "revision": engine.revision,
        "undo": engine.undo.len(),
        "redo": engine.redo.len(),
        "documents": documents,
        "sheets": sheets,
        "load_errors": engine.load_errors(),
        "not_shown": engine.unread_notices(),
    }))
}

struct Listed {
    id: Kiid,
    kind: &'static str,
    position: Option<V2>,
    label: String,
}

const SCREEN_KINDS: &[&str] = &[
    "symbol", "sheet", "junction", "no_connect", "bus_entry", "wire", "bus", "polyline", "arc", "circle", "rectangle", "bezier", "rule_area", "text",
    "label", "global_label", "hierarchical_label", "netclass_flag", "text_box", "table", "image", "group",
];
const BOARD_KINDS: &[&str] = &[
    "footprint", "gr_line", "gr_rect", "gr_arc", "gr_circle", "gr_poly", "gr_curve", "gr_ellipse", "gr_ellipse_arc", "gr_text", "gr_text_box", "dimension", "target", "barcode",
    "image", "table", "segment", "arc", "via", "zone", "point", "group", "generated",
];
const FOOTPRINT_KINDS: &[&str] = &[
    "property", "pad", "fp_line", "fp_rect", "fp_arc", "fp_circle", "fp_poly", "fp_curve", "fp_ellipse", "fp_ellipse_arc", "fp_text", "fp_text_box", "dimension", "target",
    "barcode", "image", "table", "zone", "point", "group",
];

fn documents_with_kind(design: &Design, kind: Option<&str>) -> Vec<DocId> {
    let able: Vec<DocId> = design
        .documents()
        .into_iter()
        .filter(|doc| {
            let held = match doc {
                DocId::Screen(_) => SCREEN_KINDS,
                DocId::Board => BOARD_KINDS,
                DocId::Footprint(_) => FOOTPRINT_KINDS,
                DocId::DrawingSheet | DocId::SymbolLib(_) => &[],
            };
            kind.is_some_and(|kind| held.contains(&kind))
        })
        .collect();
    if able.is_empty() { design.documents() } else { able }
}

fn documents_with_id(design: &Design, id: Kiid) -> Vec<DocId> {
    let mut found: Vec<DocId> = design.find(id).into_iter().map(|(doc, _)| doc).filter(|doc| !matches!(doc, DocId::Footprint(_))).collect();
    found.extend(design.documents().into_iter().filter(|&doc| {
        matches!(doc, DocId::Footprint(_)) && super::footprint_edit::children(design.footprint(doc)).iter().any(|(child, _)| *child == id)
    }));
    found.dedup();
    found
}

fn names_of(design: &Design, docs: &[DocId]) -> Vec<String> {
    docs.iter().map(|&doc| design.name(doc)).collect()
}

fn not_listed(design: &Design, id: Kiid) -> CommandError {
    match design.container(id) {
        Some(parent) => CommandError::InsideItem { id, parent },
        None => CommandError::UnknownItem(id),
    }
}

fn listed_document(design: &Design, args: &Args) -> Result<DocId, CommandError> {
    let ids = args.opt_ids("ids").unwrap_or_default();
    if let Some(name) = args.opt_text("document") {
        let doc = design.document(name)?;
        for &id in ids {
            let homes = documents_with_id(design, id);
            if homes.is_empty() {
                return Err(not_listed(design, id));
            }
            if !homes.contains(&doc) {
                let homes = names_of(design, &homes).join(", ");
                return Err(CommandError::Refused(format!("The id {id} is not in {name}; it is in {homes}. Pass that document, or leave document out.")));
            }
        }
        return Ok(doc);
    }
    let mut groups: Vec<(DocId, Vec<Kiid>)> = Vec::new();
    for &id in ids {
        match documents_with_id(design, id).as_slice() {
            [] => return Err(not_listed(design, id)),
            [doc] => match groups.iter_mut().find(|(at, _)| at == doc) {
                Some((_, held)) => held.push(id),
                None => groups.push((*doc, vec![id])),
            },
            many => {
                let homes = names_of(design, many).join(", ");
                return Err(CommandError::Refused(format!("The id {id} is in more than one document: {homes}. Pass document as one of them.")));
            }
        }
    }
    match groups.as_slice() {
        [] => match documents_with_kind(design, args.opt_text("kind")).as_slice() {
            [doc] => Ok(*doc),
            many => Err(missing_document(&names_of(design, many), "document")),
        },
        [(doc, _)] => Ok(*doc),
        many => {
            let listed = |held: &[Kiid]| held.iter().map(Kiid::to_string).collect::<Vec<_>>().join(", ");
            let each: Vec<String> = many.iter().map(|(doc, held)| format!("{} has {}", design.name(*doc), listed(held))).collect();
            Err(CommandError::Refused(format!("The ids are in {} documents: {}. Call items once for each document with its own ids.", many.len(), each.join("; "))))
        }
    }
}

pub fn items_reads(design: &Design, args: &Value) -> Vec<DocId> {
    let Some(Ok(args)) = find_query("items").map(|def| Args::parse(def.args, args)) else { return Vec::new() };
    if let Ok(doc) = listed_document(design, &args) {
        return vec![doc];
    }
    let named = args.opt_text("document").and_then(|name| design.document(name).ok());
    let ids = args.opt_ids("ids").unwrap_or_default();
    let mut docs: Vec<DocId> = ids.iter().flat_map(|&id| documents_with_id(design, id)).chain(named).collect();
    if ids.is_empty() && args.opt_text("document").is_none() {
        docs = documents_with_kind(design, args.opt_text("kind"));
    }
    docs
}

fn across_documents(design: &Design, error: CommandError) -> CommandError {
    let CommandError::AmbiguousItem(id) = error else { return error };
    let homes = documents_with_id(design, id);
    if homes.len() < 2 {
        return error;
    }
    let homes = names_of(design, &homes).join(", ");
    CommandError::Refused(format!(
        "More than one item has the id {id}, in {homes}. Name the document: {{id, document}}; give them their own ids before a change by id."
    ))
}

pub fn page_rows(name: &str) -> Option<&'static str> {
    match name {
        "items" | "library.items" => Some("items"),
        "footprint.candidates" => Some("footprints"),
        "library.search" => Some("hits"),
        _ => None,
    }
}

fn items(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let doc = listed_document(design, args)?;
    let all: Vec<Listed> = match doc {
        DocId::Screen(index) => {
            let ordinal_path = design.schematic().hierarchy.iter().find(|path| path.screen == index).map(|path| &path.path);
            let items = &design.screen(doc).items;
            items
                .iter()
                .map(|item| Listed {
                    id: item.uuid(),
                    kind: sch_item::kind(item),
                    position: sch_item::position(item),
                    label: sch_item::label(item, ordinal_path),
                })
                .collect()
        }
        DocId::DrawingSheet => Vec::new(),
        DocId::Board => design
            .board_items()
            .map(|(_, item)| Listed {
                id: item.uuid(),
                kind: item.kind(),
                position: pcb_item::position(item),
                label: pcb_item::label(item, design.pcb()),
            })
            .collect(),
        DocId::Footprint(_) => super::footprint_edit::children(design.footprint(doc))
            .into_iter()
            .map(|(id, child)| {
                let (position, label) = super::footprint_edit::child_position_and_label(child);
                Listed { id, kind: super::footprint_edit::child_kind(child), position, label }
            })
            .collect(),
        DocId::SymbolLib(_) => unreachable!("a symbol library is not a document that a name gives"),
    };
    let kind = args.opt_text("kind");
    let area = args.opt_box("box");
    let wanted = args.opt_ids("ids");
    let (offset, limit) = (args.int("offset").max(0) as usize, args.int("limit").max(0) as usize);
    let mut total = 0;
    let mut listed = Vec::new();
    for item in all {
        if kind.is_some_and(|kind| kind != item.kind) || wanted.is_some_and(|wanted| !wanted.contains(&item.id)) {
            continue;
        }
        let position = item.position.map(|at| nanometres(doc, at));
        if let Some([x1, y1, x2, y2]) = area {
            let inside = position.is_some_and(|(x, y)| x >= x1.min(x2) && x <= x1.max(x2) && y >= y1.min(y2) && y <= y1.max(y2));
            if !inside {
                continue;
            }
        }
        total += 1;
        if total <= offset || listed.len() >= limit {
            continue;
        }
        let mut entry = json!({ "id": item.id, "kind": item.kind });
        if let Some((x, y)) = position {
            entry["x"] = json!(x);
            entry["y"] = json!(y);
        }
        if !item.label.is_empty() {
            entry["label"] = json!(item.label);
        }
        listed.push(entry);
    }
    Ok(json!({ "document": design.name(doc), "total": total, "offset": offset, "items": listed }))
}

fn item(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let id = args.id("id");
    let design = engine.design();
    let (doc, slot) = match args.opt_text("document") {
        Some(name) => {
            let doc = design.document(name)?;
            (doc, design.locate(doc, id).ok_or_else(|| not_listed(design, id))?)
        }
        None => design.find_one(id).map_err(|error| across_documents(design, error))?,
    };
    let (kind, text, label, position) = match doc {
        DocId::Screen(screen) => {
            let schematic = design.schematic();
            let item = &schematic.screens[screen].screen.items[slot.index];
            let ordinal_path = schematic.hierarchy.iter().find(|path| path.screen == screen).map(|path| &path.path);
            let text = crate::sch::write_item(item, &schematic.save_context(screen));
            (sch_item::kind(item), text, sch_item::label(item, ordinal_path), sch_item::position(item))
        }
        DocId::DrawingSheet => unreachable!("find_one gives no drawing sheet item"),
        DocId::Board => {
            let (_, item) = design.board_items().find(|(at, _)| *at == slot).expect("find_one gives a slot of the board");
            let text = pcb_item::write_item(design.pcb(), item);
            (item.kind(), text, pcb_item::label(item, design.pcb()), pcb_item::position(item))
        }
        DocId::Footprint(_) => ("footprint", crate::pcb::footprint_text_with_ids(design.footprint(doc)), design.name(doc), Some(design.footprint(doc).pos)),
        DocId::SymbolLib(_) => unreachable!("find_one finds only items of screens and the board"),
    };
    let mut entry = json!({ "document": design.name(doc), "id": id, "kind": kind, "label": label, "text": text });
    if let Some((x, y)) = position.map(|at| nanometres(doc, at)) {
        entry["x"] = json!(x);
        entry["y"] = json!(y);
    }
    Ok(entry)
}

fn item_properties_query(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let id = args.id("id");
    let design = engine.design();
    let (doc, holder) = item_properties::holder(design, id).map_err(|error| across_documents(design, error))?;
    let slot = design.locate(doc, holder).ok_or(CommandError::UnknownItem(id))?;
    let item = design.get(doc, slot);
    let target = item_properties::Target { id, field: args.opt_text("field") };
    let project = engine.project.as_ref().map(|project| &project.file);
    let (variant, listed) = item_properties::describe(design, project, doc, &item, target).ok_or_else(|| match target.field {
        Some(name) => CommandError::argument("field", format!("the item has no field {name:?}")),
        None => CommandError::UnknownItem(id),
    })?;
    let kind = match (doc, holder == id && target.field.is_none()) {
        (_, true) => item.kind(),
        (DocId::Board, false) => pcb_property::child_kind_of(design, id)?,
        (_, false) => variant,
    };
    Ok(json!({
        "document": design.name(doc),
        "id": id,
        "kind": kind,
        "holder": holder.to_string(),
        "properties": listed,
    }))
}

pub fn instead_of(name: &str) -> String {
    let (scope, last) = name.rsplit_once('.').unwrap_or(("", name));
    if matches!(last, "undo" | "redo") {
        return format!(" It is not a command: send do {{undo: {last:?}}} by itself, outside a script or plan.");
    }
    let prefix = match scope {
        "board" | "pcb" => "gr_",
        "schematic" | "sch" => "",
        _ => return String::new(),
    };
    let one = last.strip_suffix('s').unwrap_or(last);
    ITEM_KINDS
        .iter()
        .find(|kind| kind.strip_prefix(prefix) == Some(one))
        .or_else(|| ITEM_KINDS.iter().find(|kind| **kind == one))
        .map_or_else(String::new, |kind| format!(" Read them with the items query, kind {kind:?}; in a script, kelvin.items({{kind: {kind:?}}})."))
}
