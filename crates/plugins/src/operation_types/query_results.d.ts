
// Reply types of kelvin.query. KelvinQueryResults maps each engine query to its reply; KelvinSetupPages maps each page
// of the "setup" query. Coordinates and lengths are nanometres unless the field name or a comment says otherwise.

type KelvinXY = [number, number];
type KelvinTriple = [number, number, number];
/** [left, top, right, bottom], or what the query's comment says. */
type KelvinQuad = [number, number, number, number];
type KelvinDocumentKind = "board" | "drawing_sheet" | "footprint" | "schematic";
type KelvinLibraryScope = "global" | "project";

interface KelvinSummaryReply {
  project: string | null;
  directory: string;
  revision: number;
  undo: number;
  redo: number;
  documents: { document: string; kind: KelvinDocumentKind; items: number; counts: Record<string, number>; modified: boolean }[];
  sheets: { path: string; page: string; document: string }[];
  load_errors: string[];
}
interface KelvinItemsReply { document: string; total: number; offset: number; items: { id: string; kind: string; x?: number; y?: number; label?: string }[]; next_offset?: number }
interface KelvinItemReply { document: string; id: string; kind: string; label: string; text: string; x?: number; y?: number }
interface KelvinItemProperty {
  name: string;
  group: string;
  type: "integer" | "number" | "boolean" | "string" | "enum" | "color" | "angle" | "integer or null" | "number or null";
  writable: boolean;
  unit?: "nm" | "nm2" | "deg" | "decideg" | "ratio" | "ps";
  choices?: { value: number; name: string }[] | string[];
  value?: number | boolean | string | { value: number; name?: string } | { r: number; g: number; b: number; a: number } | null;
  error?: string;
  incomplete?: string;
}
interface KelvinItemPropertiesReply { document: string; id: string; kind: string; holder: string; properties: KelvinItemProperty[] }
interface KelvinHistoryReply { revision: number; applied: number; entries: { label: string; author: { kind: "human" } | { kind: "agent"; name: string }; state: "applied" | "undone" }[] }
interface KelvinComponentsReply {
  footprints: { id: string; reference: string; value: string; footprint: string; layer: string; x: number; y: number; path: string }[];
  symbols: { id: string; document: string; sheet: string; page: string; reference: string; value: string; lib_id: string; x: number; y: number; path: string }[];
}
interface KelvinNetsReply { nets: { code: number; name: string; class: string; pads: number }[] }
type KelvinLayersReply =
  | { layers: []; copper_layers?: undefined; active?: undefined; opacity?: undefined; high_contrast_mode?: undefined; visible_items?: undefined }
  | {
      layers: { id: number; name: string; user_name: string; copper: boolean; visible: boolean }[];
      copper_layers: number;
      active: number;
      opacity: { tracks: number; vias: number; pads: number; zones: number; images: number; shapes: number };
      high_contrast_mode: number;
      visible_items: string[];
    };
interface KelvinVariantList { names: string[]; descriptions: Record<string, string>; current: string }
interface KelvinVariantsReply { schematic?: KelvinVariantList; board?: KelvinVariantList }
interface KelvinVariantItemReply {
  id: string;
  variant: string;
  sheet_path: string | null;
  attributes: { dnp?: boolean; exclude_from_bom?: boolean; exclude_from_sim?: boolean; exclude_from_board?: boolean; exclude_from_pos_files?: boolean };
  fields: { name: string; text: string | null }[];
}
interface KelvinTextReply { text: string }
interface KelvinIdsReply { ids: string[] }
interface KelvinItemIdsReply { items: string[] }

type KelvinAnnotationReply = { kind: "unannotated" | "extra_units" | "duplicate_reference" | "different_unit_value"; message: string; items: { symbol: string; document: string; sheet_path: string }[] }[];
interface KelvinGridSnapReply { at: KelvinXY; grid: number; snapped_to: "grid" | "anchor" | "none"; item: string | null; document?: string }
interface KelvinTerminalReply { terminal: boolean; document?: string }
interface KelvinWireLabelReply { name: string; document?: string }
interface KelvinBusMember { name: string; ui: string; members: KelvinBusMember[]; submenu: boolean }
interface KelvinSymbolFieldsReply {
  rows: {
    reference: string;
    unit: number;
    id: string;
    sheet: string;
    fields: Record<string, string>;
    dnp: boolean;
    exclude_from_board: boolean;
    exclude_from_bom: boolean;
    exclude_from_pos_files: boolean;
    exclude_from_sim: boolean;
  }[];
}
interface KelvinBomField { name: string; label: string; show: boolean; group_by: boolean }
interface KelvinBomPreset {
  name: string;
  sort_field: string;
  sort_asc: boolean;
  filter_string: string;
  group_symbols: boolean;
  exclude_dnp: boolean;
  include_excluded_from_bom: boolean;
  fields_ordered?: KelvinBomField[];
}
interface KelvinBomFormat { name: string; field_delimiter: string; string_delimiter: string; ref_delimiter: string; ref_range_delimiter: string; keep_tabs: boolean; keep_line_breaks: boolean }
interface KelvinFieldsTableRow { cells: string[]; inherited: boolean[]; symbols: { id: string; reference: string; unit: number; sheet: string }[]; resolved?: string[]; overridden?: boolean[]; populated?: number; dnp?: number; excluded?: number; defaults?: string[] }
interface KelvinFieldsTableReply {
  reference_column: string;
  preset: KelvinBomPreset;
  columns: KelvinBomField[];
  rows: (KelvinFieldsTableRow & { children?: KelvinFieldsTableRow[] })[];
  export?: string;
}
interface KelvinSchematicFindReply { matches: { document: string; sheet: string; item: string; kind: string; name: string | null; text: string }[] }
interface KelvinSchematicSearchReply { columns: string[]; rows: { id: string; sheet: string; cells: string[] }[] }
type KelvinDiffSymbolReply = { pages: { title: "Summary"; lines: string[] }[] };
interface KelvinBomGeneratorReply { ok: boolean; name: string; command: string; info: string; file: string; searched: string[] }
interface KelvinBomNetlistReply { xml: string; duplicate_sheet_names: boolean; base: string; project_dir: string }
/** driver_at is in units of 100 nm. */
interface KelvinBusMigrationsReply { migrations: { sheet: number; path: string; labels: { id: string; text: string }[]; proposals: string[]; driver_at: KelvinXY }[] }
interface KelvinDragCollisionReply { collisions: { at: KelvinXY; radius: number }[]; disconnections: { a: KelvinXY; b: KelvinXY; radius: number }[] }
interface KelvinExpandConnectionReply { stop: "junction" | "pin" | "never" | null; items: string[]; pins: { symbol: string; pin: string; uuid: string }[] }
/** at is in units of 100 nm. */
interface KelvinNetNavigatorReply {
  root: string;
  single_net: boolean;
  selection_net: string;
  nets: { name: string; net: string; expanded: boolean; sheets: { path: string; sheet: number; items: { text: string; id: string; parent: string | null; sheet: number; at: KelvinXY }[] }[] }[];
  error?: string;
}
/** body is [left, top, right, bottom] in units of 100 nm. */
interface KelvinDropTargetReply { sheet: string | null; body: KelvinQuad | null }
interface KelvinPinSyncReply {
  matched: { label: string; pin: string; text: string; shape: string }[];
  /** Labels with no pin. */
  labels: { id: string; text: string; shape: string }[];
  /** Pins with no label. */
  pins: { id: string; text: string; shape: string }[];
}
interface KelvinRescueReply { candidates: { symbol: string; new_symbol: string; action: string; instances: { reference: string; value: string }[] }[] }
interface KelvinCircuitReply { schematic: string; board: string; references: string[]; footprints: number; tracks: number; left_out: number }
interface KelvinNetclassAssignmentReply { patterns: string[]; pattern: string; netclasses: string[]; candidates: string[]; matching: string[] }

interface KelvinMarker { key: string; severity: "error" | "warning" | "exclusion"; text: string; items: { id: string; text: string }[]; comment?: string }
interface KelvinMarkerPage { title: string; markers: KelvinMarker[] }
interface KelvinIgnoredTests { title: string; tests: { code: string; text: string }[] }
interface KelvinDrcMarkersReply {
  /** Violations, unconnected items and schematic parity, in that order. */
  pages: [KelvinMarkerPage, KelvinMarkerPage, KelvinMarkerPage];
  errors: number;
  errors_overflowed: boolean;
  warnings: number;
  warnings_overflowed: boolean;
  exclusions: number;
  ignored: KelvinIgnoredTests;
  /** Present with refill. */
  zone_fill?: { refilled: true; complete: boolean; zones: number; filled: number; empty: string[]; refused: string[]; refill_converged: boolean; footprint_zones_as_filled: number; warnings?: string[] };
}
interface KelvinErcMarkersReply { pages: [KelvinMarkerPage]; errors: number; warnings: number; exclusions: number; ignored: KelvinIgnoredTests }
interface KelvinCheckReportReply { format: string; text: string }
interface KelvinDrcRulesReply { file: string | null; exists: boolean; modified: boolean; text: string }
interface KelvinDrcMatchesReply { rule: string; count: number; items: { id: string; description: string }[] }
interface KelvinRulesCheckReply { messages: { severity: "error" | "warning" | "info"; message: string; line?: number; offset?: number }[] }
interface KelvinInspectionReply { pages: { title: string; lines: string[]; layers?: { name: string; lines: string[] }[] }[] }
type KelvinAuditReply =
  | { check: "rail_mismatch"; net: string; rows: { ref: string; pin: string; schematic_net: string; board_net: string }[] }
  | { check: "missing_3d"; net?: undefined; rows: { ref: string; reason: string }[] };

interface KelvinAutorouteFailure {
  net: string;
  from?: string;
  to?: string;
  why?: string;
  blocker?: string;
  /** This and the fields below come from the router's diagnostics, which do not fix their types. */
  kind?: unknown;
  blocker_reason?: unknown;
  fix?: unknown;
  fix_reason?: unknown;
  gap_um?: unknown;
  need_um?: unknown;
  at_mm?: unknown;
  layer?: unknown;
}
/** Long rows lose or shorten the optional keys. */
interface KelvinAutorouteFailedReply { run_id: string; failed: KelvinAutorouteFailure[]; next_cursor: string | null; historical?: true }
type KelvinNetRole = "ground" | "power" | "diff_pair" | "clock" | "high_speed_bus" | "reset_strap" | "signal" | "analog_sensitive" | "switch_node" | "high_voltage" | "rf_protected";
interface KelvinAutorouteIntentReply {
  intent_rev: string;
  board_only: boolean;
  layers: string[];
  plane_layers: string[];
  total_nets: number;
  /** Only the roles that some net has. */
  role_counts: Partial<Record<KelvinNetRole, number>> & { Decoupling: number };
  blocking: { net: string; reason: string }[];
  warnings: string[];
  nets: {
    net: string;
    role: KelvinNetRole;
    confidence: number;
    evidence: { source: string; detail: string; weight: number }[];
    hard: boolean;
    tier: number;
    protect: boolean;
    skip: boolean;
    pair_mate: string | null;
    max_skew_mm: number | null;
    forbid_plane_split: boolean;
    current_a: number | null;
    min_vias_per_jump: number | null;
    preferred_width_mm: Record<string, number>;
    clearance_mm: number | null;
    voltage: number | null;
    width_mm: number | null;
    min_width_mm: number | null;
    layers: string[] | null;
  }[];
  decoupling: { ic_pad: string; cap_pad: string; rail: string; ground: string; distance_mm: number }[];
  next_cursor: string | null;
}
interface KelvinSelectBoxReply { ids: string[]; untested: string[] }
interface KelvinSelectLassoReply { ids: string[]; mode: "inside" | "touching"; untested: string[] }
interface KelvinSelectPointReply { ids: string[]; entered_group: string | null; untested: string[] }
interface KelvinExportTextReply { text: string; errors: string[] }
interface KelvinFieldRow {
  id: string;
  name: string;
  text: string;
  mandatory: boolean;
  shown: boolean;
  width: number;
  height: number;
  thickness: number;
  italic: boolean;
  layer: string;
  /** Degrees, relative to the footprint. */
  orientation: number;
  upright: boolean;
  x: number;
  y: number;
  knockout: boolean;
  mirrored: boolean;
}
interface KelvinGeneratorsReply { tables: { name: string; rows: { id: string; net: string; tuning: string }[] }[] }
interface KelvinImportLayersReply { format: string; layers: { name: string; auto: string; permitted: string[]; required: boolean }[] }
interface KelvinMeasureReply { x: number; y: number; r: number; angle: number }
type KelvinMissingModelsReply = { name: string; chosen: string | null; candidates: { path: string; display: string; score: number }[] }[];
interface KelvinModel3dReply {
  units: "mm";
  layers: {
    layer: "Board" | "TopCopper" | "TopPaste" | "TopSolderMask" | "BottomCopper" | "BottomPaste" | "BottomSolderMask" | "PlatedHoles" | "TopSilk" | "BottomSilk";
    shapes: {
      material: { diffuse: KelvinTriple; specular: KelvinTriple; emissive: KelvinTriple; ambient: number; shininess: number; transparency: number } | null;
      coords: KelvinTriple[];
      normals: KelvinTriple[];
      triangles: number[];
    }[];
  }[];
  models: {
    footprint: number;
    reference: string;
    filename: string;
    unspecified: boolean;
    dnp: boolean;
    rotation_axis: KelvinTriple;
    rotation_angle: number;
    translation: KelvinTriple;
    scale: KelvinTriple;
    opacity: number;
  }[];
  warnings: string[];
}
interface KelvinArea { id: string; name: string; source: "sheet" | "component_class" | "group"; components: string[] }
type KelvinAreaPreview =
  | { skip: string; id?: undefined; anchor?: undefined }
  | { id: string; skip: string; anchor?: undefined }
  | { id: string; anchor: string; old: KelvinXY; proposed: KelvinXY; skip?: string };
/** Without args.reference the reply holds areas; with it, reference and targets. preview, revision and move need source, anchor and after. */
type KelvinMultichannelReply =
  | { areas: KelvinArea[]; reference?: undefined; targets?: undefined; revision?: undefined; move?: undefined }
  | {
      areas?: undefined;
      reference: KelvinArea;
      targets: (KelvinArea & { ok: boolean; error: string; reasons: string[]; preview?: KelvinAreaPreview })[];
      revision?: number;
      move?: { source: string; anchor: string; before: KelvinXY; after: KelvinXY };
    };
interface KelvinRuleAreaSourcesReply { sources: { kind: "sheet" | "component_class" | "group"; key: string; sheet_file: string; components: string[]; exists: boolean }[] }
/** color is [r, g, b, a]. */
interface KelvinNetColorsReply { nets: { code: number; name: string; color: KelvinQuad; source: "net" | "netclass" }[] }
interface KelvinNetInspectorReply {
  nets: {
    code: number;
    name: string;
    netclass: string;
    pads: number;
    vias: number;
    via_length: number;
    track_length: number;
    die_length: number;
    total_length: number;
    layers: Record<string, number>;
    via_delay?: number;
    track_delay?: number;
    die_delay?: number;
    total_delay?: number;
    layer_delays?: Record<string, number>;
  }[];
  copper_layers: number;
}
interface KelvinNetItemsReply { net: string; items: { id: string; kind: "pad" | "segment" | "arc" | "via" | "zone" | "shape" }[] }
interface KelvinBoardNetsReply { nets: { code: number; name: string; pads: number; nodes: number; unconnected: number }[] }
interface KelvinCrosstalkSection { layer: string; plane: string; plane_net: string; aggressor: [KelvinXY, KelvinXY]; victim: [KelvinXY, KelvinXY]; length_mm: number; widths_mm: [number, number]; gap_mm: number; height_mm: number; epsilon_r: number }
/** The pairs are [aggressor, victim]. */
interface KelvinCrosstalkReply { noise_mv: number; noise_percent: number; receiver: string; length_mm: number; least_gap_mm: number; resistance_ohm: [number, number]; inductance_nh: [number, number]; mutual_inductance_nh: number; capacitance_pf: [number, number]; mutual_capacitance_pf: number; used: { volts: number; rise_ns: number; driver_ohm: number; victim_ohm: number; load_ohm: number; load_pf: number }; sections: KelvinCrosstalkSection[]; notes: string[]; spice?: string }
interface KelvinRatsnestEnd { id: string; at: KelvinXY; pad?: string }
interface KelvinRatsnestReply { total?: number; nets?: Record<string, number>; next_from?: number; edges: { net: string; source: KelvinRatsnestEnd; target: KelvinRatsnestEnd; visible: boolean }[] }
interface KelvinRouteAnchorsReply { anchors: { item: string; net: string; at: KelvinXY; other_item: string; other: KelvinXY }[] }
interface KelvinSnapReply {
  point: KelvinXY;
  snapped: "held" | "anchor" | "element" | "grid" | "none";
  items: string[];
  types: ("center" | "end" | "mid" | "quadrant" | "corner" | "intersection" | "on_element")[];
  untested: string[];
  /** Present when snapped is "anchor". */
  constructed?: boolean;
}
/** format "text" gives text alone; format "json", the default, gives the rest. Values are display strings in args.units. */
type KelvinStatisticsReply =
  | { text: string; metadata?: undefined; board?: undefined; pads?: undefined; vias?: undefined; components?: undefined; drill_holes?: undefined }
  | {
      text?: undefined;
      metadata: { date: string; generator: string; project: string; board_name: string };
      board: {
        has_outline: boolean;
        width: string | null;
        height: string | null;
        area: string | null;
        front_component_density: string | null;
        back_component_density: string | null;
        front_copper_area: string;
        back_copper_area: string;
        min_track_clearance: string;
        min_track_width: string;
        min_drill_diameter: string;
        board_thickness: string;
        front_footprint_area: string;
        back_footprint_area: string;
        front_footprint_density: string | null;
        back_footprint_density: string | null;
      };
      pads: Record<string, number>;
      vias: Record<string, number>;
      components: Record<string, { front: number; back: number; total: number }>;
      drill_holes: { count: number; shape: string; x_size: string; y_size: string; plated: boolean; source: "Pad" | "Via"; start_layer: string; stop_layer: string }[];
    };
/** On tab nets and ratsnest the id is a net code; members and keys are on tab drills. */
interface KelvinBoardSearchReply { columns: string[]; rows: { id: string; cells: string[]; members?: string[]; keys?: number[] }[] }
interface KelvinEditLine { origin: number; end: number; center: KelvinXY | null }
interface KelvinPointsReply { points: KelvinXY[]; lines: KelvinEditLine[] }
/** outline and constrainers are absent for pads, table cells, groups and tuning patterns. */
interface KelvinBoardEditPointsReply extends KelvinPointsReply { outline?: boolean; constrainers?: (KelvinXY | null)[] }
interface KelvinCourtyardReply { conflicts: { item: string; kind: "footprint" | "zone"; outlines: KelvinXY[][] }[] }
/** width comes with solve "width", diff_pair_gap with solve "diff_pair_gap". */
interface KelvinTuningCalculateReply { width?: number; diff_pair_gap?: number; delay: number }

type KelvinSymbolListing = {
  name: string;
  description: string;
  keywords: string;
  footprint_filters: string[];
  derived_from: string | null;
  sub_library?: string;
  power: boolean;
  units: number;
  body_styles: number;
  pins: number;
};
type KelvinFootprintListing = { name: string; description: string; keywords: string; pad_count: number; unique_pad_count: number; smd: boolean; through_hole: boolean };
type KelvinSymbolDetail = KelvinSymbolListing & {
  lib_id: string;
  datasheet: string;
  reference: string;
  value: string;
  default_footprint: string;
  fields: { name: string; value: string; visible: boolean }[];
  unit_names: { unit: number; name: string }[];
  body_style_names: string[];
  units_locked: boolean;
  exclude_from_bom: boolean;
  exclude_from_board: boolean;
  exclude_from_sim: boolean;
  pin_list: { unit: number; body_style: number; number: string; name: string; type: string; shape: string; visible: boolean; alternates: string[] }[];
};
type KelvinFootprintDetail = KelvinFootprintListing & {
  lib_id: string;
  reference: string;
  value: string;
  datasheet: string;
  attributes: string[];
  layers: string[];
  pads: { number: string; type: string; shape: string; x: number; y: number; width: number; height: number; drill_width: number; drill_height: number; layers: string[] }[];
  models_3d: string[];
};
interface KelvinLibraryListReply {
  kind: "symbol" | "footprint";
  libraries: { nickname: string; library_type: string; uri: string; path: string; options: string; description: string; disabled: boolean; hidden: boolean; scope: KelvinLibraryScope; table: string; exists: boolean }[];
  problems: { table: string; message: string }[];
}
type KelvinLibraryItemsReply = { library: string; total: number; offset: number; next_offset?: number } & (
  | { kind: "symbol"; items: KelvinSymbolListing[]; errors: [] }
  | { kind: "footprint"; items: KelvinFootprintListing[]; errors: { name: string; message: string }[] }
);
type KelvinLibraryItemReply = { kind: "symbol"; item: KelvinSymbolDetail } | { kind: "footprint"; item: KelvinFootprintDetail };
interface KelvinLibrarySearchReply {
  total: number;
  hits: { lib_id: string; library: string; name: string; description: string; keywords: string; score: number; exact: boolean; pins: number }[];
  problems: string[];
  offset: number;
  next_offset?: number;
}
interface KelvinPartSearchReply {
  total: number;
  exact: boolean;
  parts: { number: string; mpn: string; manufacturer: string; package: string; category: string; description: string; datasheet: string; stock: number; basic: boolean; price: number | null; url: string }[];
  stale: boolean;
}
interface KelvinDesignBlockLibrariesReply { libraries: { nickname: string; path: string; description: string; scope: KelvinLibraryScope; writable: boolean; blocks: number }[]; errors: string[] }
interface KelvinDesignBlock { id: string; library: string; name: string; description: string; keywords: string; has_schematic: boolean; has_board: boolean }
interface KelvinDesignBlockListReply { blocks: KelvinDesignBlock[]; errors: string[] }
interface KelvinDesignBlockInfoReply extends KelvinDesignBlock { fields: [string, string][]; schematic_file: string | null; board_file: string | null }
/** A box is [x, y, width, height]. */
interface KelvinDesignBlockLayoutReply { reference: KelvinXY | null; boxes: KelvinQuad[] }

interface KelvinSheetProperty {
  name: string;
  label: string;
  group: string;
  type: "string" | "length" | "angle" | "integer" | "bool" | "enum" | "colour";
  unit: "mm" | "deg" | null;
  choices: string[] | null;
  value: string | number | boolean | { r: number; g: number; b: number; a: number } | null;
  writable: boolean;
}
interface KelvinSheetItemReply { index: number; type: string; properties: KelvinSheetProperty[] }
interface KelvinSheetItemsReply {
  title: string;
  rows: ({ index: null; kind?: undefined; type: "Layout"; count: "-"; comment: string; text: string } | { index: number; kind: "line" | "rectangle" | "text" | "polygon" | "bitmap"; type: string; count: string; comment: string; text: string })[];
}
interface KelvinSheetPreviewReply { page: string; portrait: boolean; width_mm: number; height_mm: number; page_types: string[]; title: string; date: string; revision: string; company: string; comments: string[] }

interface KelvinFootprintCheckReply { document: string; markers: { code: string; title: string; severity: string; detail: string; items: string[]; descriptions: string[]; position: KelvinXY }[] }
interface KelvinPadTableReply {
  document: string;
  /** shape, size_x and size_y are null when the layers differ. */
  pads: {
    id: string;
    number: string;
    type: "aperture" | "through_hole" | "smd" | "connector" | "npth";
    shape: string | null;
    x: number;
    y: number;
    size_x: number | null;
    size_y: number | null;
    drill_x?: number;
    drill_y?: number;
    pad_to_die_length?: number;
    pad_to_die_delay?: number;
  }[];
}
interface KelvinWizardsReply {
  wizards: { name: string; description: string; pages: string[]; parameters: { key: string; page: string; name: string; unit: string; default: string; hint: string; designator: string; min: number | null; max: number | null }[] }[];
}
interface KelvinAssignmentsReply {
  components: { index: number; reference: string; value: string; footprint: string; library: string; part: string; footprint_filters: string[]; pin_count: number; ids: string[]; missing: boolean; pin_functions: { pin: string; function: string }[] }[];
  unassigned: number;
  libraries: { nickname: string; pinned: boolean; footprints: number }[];
  load_errors: string[];
}
interface KelvinAutoAssociateReply { equivalences_found: number; message: string; associations: { reference: string; footprint: string }[]; errors: string[]; load_errors: string[] }
interface KelvinCandidatesReply { total: number; offset: number; status: string; footprints: { library: string; name: string; id: string; pads: number; keywords: string; description: string }[]; next_offset?: number }
interface KelvinLegacyReply { components: { reference: string; legacy: string; footprint: string | null; problem: "not found" | "multiple" | null }[]; messages: string[] }

interface KelvinLibSymbolItemsReply {
  name: string;
  derived_from: string | null;
  unit_count: number;
  body_style_count: number;
  fields: { name: string; text: string; visible: boolean; at: KelvinXY }[];
  /** number to visible are on pins. */
  items: { id: string; kind: string; unit: number; body_style: number; at: KelvinXY; number?: string; name?: string; type?: string; shape?: string; orientation?: string; length?: number; visible?: boolean }[];
}
type KelvinPinRow = { number: string; name: string; type: string; shape: string; orientation: string; number_size: number; name_size: number; length: number; at: KelvinXY; visible: boolean; unit: number; body_style: number };
interface KelvinLibraryFieldsReply { columns: { name: string; label: string; show: boolean; check: boolean; generated: boolean }[]; rows: { symbol: string; values: Record<string, string> }[] }

interface KelvinTeardrop { max_length: number; max_width: number; length_ratio: number; width_ratio: number; width_to_size_filter_ratio: number; curved_edges: boolean; allow_two_tracks: boolean }
interface KelvinMeander { min_amplitude: number; max_amplitude: number; spacing: number; corner_radius_percentage: number; corner_style: "fillet" | "chamfer"; single_sided: boolean }
type KelvinSeverityRule = { heading: string | null; key: string; title: string; severity: "error" | "warning" | "ignore"; pin_map?: true };

interface KelvinSetupPages {
  text_variables: { variables: Record<string, string> };
  net_classes: {
    classes: {
      name: string;
      clearance: number | null;
      track_width: number | null;
      via_diameter: number | null;
      via_drill: number | null;
      microvia_diameter: number | null;
      microvia_drill: number | null;
      diff_pair_width: number | null;
      diff_pair_gap: number | null;
      tuning_profile: string;
      pcb_color: string;
      wire_width: number | null;
      bus_width: number | null;
      schematic_color: string;
      line_style: number | null;
    }[];
    patterns: { pattern: string; netclass: string }[];
  };
  board_severities: { rules: KelvinSeverityRule[] };
  schematic_severities: { rules: KelvinSeverityRule[] };
  constraints: {
    min_clearance: number;
    min_track_width: number;
    min_connection: number;
    min_via_annular_width: number;
    min_via_diameter: number;
    min_hole_clearance: number;
    min_copper_edge_clearance: number;
    min_groove_width: number;
    min_through_hole_diameter: number;
    min_hole_to_hole: number;
    min_microvia_diameter: number;
    min_microvia_drill: number;
    min_silk_clearance: number;
    min_text_height: number;
    min_text_thickness: number;
    max_error: number;
    min_resolved_spokes: number;
    zones_allow_external_fillets: boolean;
    use_height_for_length_calcs: boolean;
  };
  predefined_sizes: { track_widths: number[]; via_dimensions: { diameter: number; drill: number | null }[]; diff_pair_dimensions: { width: number; gap: number | null; via_gap: number | null }[] };
  teardrops: { round: KelvinTeardrop & { prefer_zone_connection: boolean }; rect: KelvinTeardrop & { prefer_zone_connection: boolean }; track: KelvinTeardrop & { prefer_zone_connection?: undefined } };
  tuning_patterns: { single_track: KelvinMeander; diff_pair: KelvinMeander; diff_pair_skew: KelvinMeander };
  mask_paste: {
    solder_mask_expansion: number;
    solder_mask_min_width: number;
    solder_mask_to_copper_clearance: number;
    solder_paste_margin: number;
    solder_paste_margin_ratio: number;
    tent_vias_front: boolean;
    tent_vias_back: boolean;
    allow_soldermask_bridges_in_fps: boolean;
  };
  board_formatting: { dash_ratio: number; gap_ratio: number; style_fp_fields: boolean; style_fp_text: boolean; style_fp_shapes: boolean; style_fp_dimensions: boolean; style_fp_barcodes: boolean };
  component_classes: { sheet_component_classes: boolean; assignments: { component_class: string; match_all: boolean; conditions: { type: string; primary: string; secondary: string }[] }[] };
  custom_rules: { text: string; exists: boolean };
  board_layers: { layers: { id: string; name: string; type: string | null; enabled: boolean; mandatory: boolean }[] };
  /** The keys are the arguments of board_defaults.set. */
  board_defaults: Record<string, number | boolean>;
  board_stackup:
    | { items: []; copper_layers?: undefined; impedance_controlled?: undefined }
    | {
        copper_layers: number;
        impedance_controlled: boolean;
        items: {
          type: string;
          layer: string | null;
          name: string;
          copper_index: number | null;
          dielectric_id: number | null;
          type_name: string;
          enabled: boolean;
          sublayers: { material: string; thickness: number; locked: boolean; color: string; epsilon_r: number; loss_tangent: number }[];
        }[];
      };
  board_finish: { finish?: undefined; edge_connector?: undefined; edge_plating?: undefined } | { finish: string; edge_connector: string; edge_plating: boolean };
  zone_hatch_offsets: { layers: { layer: string; name: string; offset: KelvinXY | null }[] };
  tuning_profiles: {
    layers: { layer: string; name: string }[];
    profiles: {
      name: string;
      type: "single" | "differential";
      target_impedance: number;
      enable_time_domain_tuning: boolean;
      via_prop_delay: number;
      tracks: { signal_layer: string | null; top_reference_layer: string | null; bottom_reference_layer: string | null; width: number; diff_pair_gap: number; delay: number }[];
      via_overrides: { signal_layer_from: string | null; signal_layer_to: string | null; via_layer_from: string | null; via_layer_to: string | null; delay: number }[];
    }[];
  };
  schematic_formatting: {
    default_text_size: number;
    default_line_thickness: number;
    pin_symbol_size: number;
    connection_grid_size: number;
    text_offset_ratio: number;
    label_size_ratio: number;
    overbar_offset_ratio: number;
    dashed_lines_dash_length_ratio: number;
    dashed_lines_gap_length_ratio: number;
    junction_size_choice: number;
    hop_over_size_choice: number;
    operating_point_overlay_v_precision: number;
    operating_point_overlay_i_precision: number;
    intersheets_ref_show: boolean;
    intersheets_ref_own_page: boolean;
    intersheets_ref_short: boolean;
    intersheets_ref_prefix: string;
    intersheets_ref_suffix: string;
    operating_point_overlay_v_range: string;
    operating_point_overlay_i_range: string;
  };
  schematic_annotation: { unit_notation: number; sort_order: number; method: number; start_number: number; reuse_designators: boolean };
  field_name_templates: { templates: { name: string; visible: boolean; url: boolean }[] };
  /** 12 rows of 12 levels: 0 none, 1 warning, 2 error, 3 unconnected. */
  pin_map: { pin_map: number[][] };
  bus_aliases: { aliases: { name: string; members: string[] }[] };
  bom_presets: { bom_presets: KelvinBomPreset[]; bom_fmt_presets: KelvinBomFormat[]; bom_fmt_settings: KelvinBomFormat; bom_export_filename: string };
  plot_settings:
    | { board_only: true; layers?: undefined }
    | {
        board_only?: undefined;
        format?: "gerber" | "post" | "svg" | "dxf" | "pdf";
        layers: string[];
        layers_to_include_on_all_layers: string[];
        output_directory: string;
        drill_shape: "none" | "small" | "full";
        scale_selection: number;
        dnp: "show" | "hide" | "crossout";
        black_and_white: boolean;
        gerber_precision: number;
        svg_precision: number;
        dxf_units: "in" | "mm";
        plot_drawing_sheet: boolean;
        subtract_solder_mask_from_silk: boolean;
        sketch_pads_on_fab_layers: boolean;
        plot_pad_numbers: boolean;
        use_drill_origin: boolean;
        mirror: boolean;
        negative: boolean;
        use_x2_format: boolean;
        include_netlist_attributes: boolean;
        use_protel_file_extension: boolean;
        create_gerber_job_file: boolean;
        disable_aperture_macros: boolean;
        fit_page_to_board: boolean;
        polygon_mode: boolean;
        single_file: boolean;
        pdf_metadata: boolean;
        front_fp_property_popups: boolean;
        back_fp_property_popups: boolean;
        force_a4: boolean;
      };
  layer_presets: { presets: { name: string; activeLayer: number; flipBoard: boolean; layers: number[]; renderLayers: string[] }[] };
  viewports: {
    viewports_2d: { name: string; x: number; y: number; w: number; h: number }[];
    viewports_3d: { name: string; xx: number; xy: number; xz: number; xw: number; yx: number; yy: number; yz: number; yw: number; zx: number; zy: number; zz: number; zw: number; wx: number; wy: number; wz: number; ww: number }[];
  };
  title_block:
    | { board_only: true; title?: undefined }
    | { board_only?: undefined; title: string; date: string; revision: string; company: string; comment1: string; comment2: string; comment3: string; comment4: string; comment5: string; comment6: string; comment7: string; comment8: string; comment9: string };
}

interface KelvinSimTrace {
  command: string;
  type: string;
  signal: string;
  vector: string;
  x_axis: string;
  y_unit: "rad" | "V" | "A" | "W" | "";
  sweeps: number;
  sweep_size: number | null;
  run_labels: string[];
  x: number[];
  y: number[];
}
interface KelvinSimRunReply {
  traces: KelvinSimTrace[];
  csv: string | null;
  measurements: { row: number; expr: string; units: string | null; value: number | null; format: string; text: string }[];
  problems: string[];
  tuner_messages: string[];
  command: string;
  type: string;
  analysis: string;
  plot: string;
  plot_name: string | null;
  points: number | null;
  x_axis: string;
  vectors: string[];
  signals: string[];
  operating_points: { signal: string; key: string; vector: string; value: number; text: string }[];
  integrated_noise: { vector: string; value: number }[];
  netlist: string;
  log: string;
}
type KelvinSimProbeReply = { kind: "current"; signal: string | null; reference: string } | { kind: "voltage"; signal: string | null; reference?: undefined };
interface KelvinSimSession {
  fields: { name: string; text: string }[];
  memory: { type: number; fields: { name: string; text: string }[] }[];
  stored: boolean;
  library: boolean;
  pins: string[] | null;
  embedded: { name: string; data: string; hash: string }[];
}
interface KelvinSimModelView {
  reference: string;
  source: "library" | "builtin";
  devices: { device: string; description: string; selected: boolean }[];
  types: { index: number; description: string; selected: boolean }[];
  groups: { title: string; expanded: boolean; params: { name: string; label: string; value: string; unit: string; default: string; kind: string; choices: string[] }[] }[];
  pins: { pin: string; name: string; label: string; model_pin: number | null }[];
  model_pins: string[];
  code: string;
  subckt: string;
  stored_in_value: boolean;
  store_label: string;
  store_enabled: boolean;
  library: { path: string; resolved: string; models: string[]; descriptions: (string | null)[]; model: string };
  ibis: null | {
    component: string;
    pins: { number: string; label: string; selected: boolean }[];
    models: string[];
    model: string;
    can_diff: boolean;
    diff: boolean;
    waveforms: { index: number; description: string; selected: boolean }[];
  };
  raw_spice: boolean;
  message: string;
}
interface KelvinSimModelReply { session: KelvinSimSession; view: KelvinSimModelView }
interface KelvinSimWorkbookReply {
  message: string | null;
  tabs: {
    tab: number;
    analysis: string;
    command: string;
    options: number;
    saved_cursors?: (number | null)[];
    saved_cursor_signals?: (string | null)[];
    traces?: { signal: string; vector: string; trace_type: number; x?: number[]; y?: number[] }[];
    measurements?: { expr: string; format: string; value?: string }[];
    plot_setup?: { dotted: boolean; grid: boolean; legend: boolean; margins: { top: number; right: number; bottom: number; left: number }; fixed: (KelvinXY | null)[] };
    /** x_axis, cursors and log come with run. */
    x_axis?: string;
    cursors?: { cursor: string; signal: string; x: string; y: string }[];
    log?: string;
  }[];
  user_defined_signals: string[];
  cursor_formats: { x: string; y: string }[];
  workbook: string;
}
interface KelvinSimSweep { scale: "dec" | "oct" | "lin"; points: string; start: string; stop: string }
interface KelvinSimFormReply {
  title: string;
  new_tab: boolean;
  types: { page: string; label: string }[];
  page: string;
  fields: {
    ac: KelvinSimSweep;
    sp: KelvinSimSweep & { noise: boolean };
    dc: { type1: string; source1: string; start1: string; stop1: string; incr1: string; enable2: boolean; type2: string; source2: string; start2: string; stop2: string; incr2: string };
    tran: { step: string; final: string; initial: string; max_step: string; uic: boolean };
    fft: { signals: string[]; linearize: boolean };
    pz: { function: "vol" | "cur"; input: string; input_ref: string; output: string; output_ref: string; find: "both" | "poles" | "zeros" };
    noise: KelvinSimSweep & { measured: string; reference: string; source: string; all: boolean };
    op: Record<string, never>;
    custom: { text: string };
  };
  nets: string[];
  sources: { V: string[]; I: string[]; R: string[]; TEMP: string[] };
  noise_sources: string[];
  directives: string;
}

interface KelvinRegulatorReply {
  r1_min_ohm: number;
  r1_typ_ohm: number;
  r1_max_ohm: number;
  r2_min_ohm: number;
  r2_typ_ohm: number;
  r2_max_ohm: number;
  vout_min_v: number;
  vout_typ_v: number;
  vout_max_v: number;
  tolerance_total_min_percent: number;
  tolerance_total_max_percent: number;
}
interface KelvinResistorChoice { resistance: { value_ohm: number; name: string; parts_ohm: number[] }; error_percent: number; error_text: string }
interface KelvinResistorReply { two_resistors: KelvinResistorChoice; three_resistors: KelvinResistorChoice | null; four_resistors: KelvinResistorChoice | null }
interface KelvinIpc2221Reply {
  minimum_spacing_m: {
    B1InternalConductors: number;
    B2ExternalUncoatedBelow3050m: number;
    B3ExternalUncoatedAbove3050m: number;
    B4ExternalPermanentPolymerCoating: number;
    A5ExternalConformalCoating: number;
    A6ComponentLeadUncoated: number;
    A7ComponentLeadConformalCoating: number;
  };
}
/** inputs.overvoltage_category gives the impulse voltage; without it the reply is the distances. */
type KelvinIec60664Reply =
  | { rated_impulse_withstand_voltage_v: number | null; clearance_mm?: undefined; creepage_mm?: undefined; min_groove_width_mm?: undefined }
  | { rated_impulse_withstand_voltage_v?: undefined; clearance_mm: number | null; creepage_mm: number | null; min_groove_width_mm: number | null };
interface KelvinViaSizeReply {
  resistance_ohm: number;
  voltage_drop_v: number;
  power_loss_w: number;
  estimated_ampacity_a: number;
  thermal_resistance_c_per_w: number;
  capacitance_pf: number;
  rise_time_degradation_ps: number;
  inductance_nh: number;
  reactance_ohm: number;
  clearance_not_larger_than_pad: boolean;
}
interface KelvinTrackLayer { width_m: number; area_m2: number; resistance_ohm: number; voltage_drop_v: number; power_loss_w: number }
interface KelvinTrackWidthReply { current_a: number; external: KelvinTrackLayer; internal: KelvinTrackLayer }
interface KelvinFusingReply { width_m: number; thickness_m: number; current_a: number; time_s: number; underestimated_for_long_fusing_time: boolean }
interface KelvinCableReply {
  diameter_m: number;
  area_m2: number;
  resistivity_at_temperature_ohm_m: number;
  linear_resistance_ohm_per_m: number;
  max_frequency_hz: number;
  ampacity_a: number;
  resistance_dc_ohm: number;
  voltage_drop_v: number;
  dissipated_power_w: number;
}
interface KelvinWavelengthReply { frequency_hz: number; period_s: number; wavelength_vacuum_m: number; wavelength_medium_m: number; speed_medium_m_per_s: number }
interface KelvinAttenuatorReply { error: boolean; attenuation_db: number; z_in_ohm: number; minimum_attenuation_db: number; r1_ohm: number | null; r2_ohm: number | null; r3_ohm: number | null }
type KelvinParamStatus = { param: string; status: "Ok" | "Warning" | "Error" };
/** microstrip and stripline. */
type KelvinLineResult = { z0_ohm: number; angle_rad: number; width_m: number; length_m: number; epsilon_eff: number; unit_prop_delay_ps_per_cm: number; conductor_loss_db: number; dielectric_loss_db: number; skin_depth_m: number; statuses: KelvinParamStatus[] };
/** coplanar and grounded_coplanar. */
type KelvinCoplanarResult = KelvinLineResult & { gap_m: number };
type KelvinCoupledResult = {
  z0_even_ohm: number;
  z0_odd_ohm: number;
  z_diff_ohm: number;
  angle_rad: number;
  width_m: number;
  spacing_m: number;
  length_m: number;
  epsilon_eff_even: number;
  epsilon_eff_odd: number;
  unit_prop_delay_even_ps_per_cm: number;
  unit_prop_delay_odd_ps_per_cm: number;
  skin_depth_m: number;
  statuses: KelvinParamStatus[];
};
type KelvinCoupledMicrostripResult = KelvinCoupledResult & { conductor_loss_even_db: number; conductor_loss_odd_db: number; dielectric_loss_even_db: number; dielectric_loss_odd_db: number };
type KelvinRoundResult = { z0_ohm: number; angle_rad: number; inner_diameter_m: number; outer_diameter_m: number; length_m: number; epsilon_eff: number; conductor_loss_db: number; dielectric_loss_db: number; statuses: KelvinParamStatus[] };
type KelvinTwistedPairResult = KelvinRoundResult & { skin_depth_m: number };
type KelvinCoaxResult = KelvinRoundResult & { te_modes: string; tm_modes: string };
type KelvinWaveguideResult = { z0_ohm: number; z_field_ohm: number; angle_rad: number; width_a_m: number; height_b_m: number; length_m: number; epsilon_eff: number; conductor_loss_db: number; dielectric_loss_db: number; te_modes: string; tm_modes: string; statuses: KelvinParamStatus[] };
/** result follows args.model. */
interface KelvinTranslineReply { converged: boolean; result: KelvinLineResult | KelvinCoplanarResult | KelvinCoupledResult | KelvinCoupledMicrostripResult | KelvinTwistedPairResult | KelvinCoaxResult | KelvinWaveguideResult }
interface KelvinBoardClassReply { classes: { class: number; min_line_width_m: number; min_clearance_m: number; min_via_diameter_over_hole_m: number | null; min_plated_pad_diameter_over_hole_m: number | null; min_unplated_pad_diameter_over_hole_m: number | null }[] }
interface KelvinGalvanicReply {
  entries: { name: string; symbol: string; potential_v: number }[];
  cells: { difference_mv: number; difference_mv_text: string; verdict: "SameMetal" | "WithinThreshold" | "RowIsMoreNoble" | "RowIsMoreAnodic"; shade: number }[][];
}

interface KelvinQueryResults {
  "summary": KelvinSummaryReply;
  "items": KelvinItemsReply;
  "item": KelvinItemReply;
  "item.properties": KelvinItemPropertiesReply;
  "history": KelvinHistoryReply;
  "components": KelvinComponentsReply;
  "nets": KelvinNetsReply;
  "layers": KelvinLayersReply;
  "variants": KelvinVariantsReply;
  "variant.item": KelvinVariantItemReply;
  "annotation.check": KelvinAnnotationReply;
  "grid.snap": KelvinGridSnapReply;
  "terminal.point": KelvinTerminalReply;
  "schematic.wire_label_name": KelvinWireLabelReply;
  "bus.members": { members: KelvinBusMember[] };
  "symbol.fields": KelvinSymbolFieldsReply;
  "symbol.fields_table": KelvinFieldsTableReply;
  "schematic.find": KelvinSchematicFindReply;
  "schematic.search": KelvinSchematicSearchReply;
  "board.search": KelvinBoardSearchReply;
  "drc.markers": KelvinDrcMarkersReply;
  "erc.markers": KelvinErcMarkersReply;
  "drc.report": KelvinCheckReportReply;
  "erc.report": KelvinCheckReportReply;
  "drc_rules": KelvinDrcRulesReply;
  "drc_rules.matches": KelvinDrcMatchesReply;
  "custom_rules.check": KelvinRulesCheckReply;
  "board.diff_footprint": KelvinInspectionReply;
  "board.inspect_clearance": KelvinInspectionReply;
  "board.inspect_constraints": KelvinInspectionReply;
  "board.inspect_violation": KelvinInspectionReply;
  "sch.diff_symbol": KelvinDiffSymbolReply;
  "design.audit": KelvinAuditReply;
  "board.autoroute_failed": KelvinAutorouteFailedReply;
  "board.autoroute_intent": KelvinAutorouteIntentReply;
  "board.expand_connection": KelvinIdsReply;
  "board.filter_selection": KelvinIdsReply;
  "board.select_net": KelvinIdsReply;
  "board.select_sheet": KelvinIdsReply;
  "board.sync_selection": KelvinIdsReply;
  "board.unroute_segment_remainder": KelvinIdsReply;
  "board.select_box": KelvinSelectBoxReply;
  "board.select_lasso": KelvinSelectLassoReply;
  "board.select_point": KelvinSelectPointReply;
  "board.grab_unconnected": KelvinItemIdsReply;
  "board.select_unconnected": KelvinItemIdsReply;
  "board.export_hyperlynx": KelvinExportTextReply;
  "board.export_specctra_dsn": KelvinExportTextReply;
  "board.export_idf": { emn: string; emp: string };
  "board.export_vrml": { text: string; messages: string[] };
  "board.footprint_field_table": { footprint: string; fields: KelvinFieldRow[] };
  "footprint.field_table": { document: string; fields: KelvinFieldRow[] };
  "board.generators": KelvinGeneratorsReply;
  "board.import_layers": KelvinImportLayersReply;
  "board.measure": KelvinMeasureReply;
  /** Nanometres. grid and drill are present when the call names no type. */
  "board.origin": { type: "grid" | "drill"; point: KelvinXY; grid?: KelvinXY; drill?: KelvinXY };
  /** Nanometres, not the millimetres of kelvin.find. Axis-aligned boxes. */
  "item.bounding_box": { items: { id: string; x: number; y: number; width: number; height: number }[]; missing: string[] };
  /** Nanometres. No solder mask or paste margin. */
  "pad.polygon": { pads: { id: string; layer: string; on_layer: boolean; outline_count: number; outline: KelvinXY[] }[] };
  /** Nanometres. */
  "text.extents": { x: number; y: number; width: number; height: number; font: string; font_substituted: boolean };
  "board.migrate_3d_models_missing": KelvinMissingModelsReply;
  "board.unresolved_wrl_references": { count: number; has_unresolved: boolean };
  "board.model3d": KelvinModel3dReply;
  "board.multichannel_areas": KelvinMultichannelReply;
  "board.rule_area_sources": KelvinRuleAreaSourcesReply;
  "board.net_colors": KelvinNetColorsReply;
  "board.net_inspector": KelvinNetInspectorReply;
  "board.net_items": KelvinNetItemsReply;
  "board.nets": KelvinBoardNetsReply;
  "board.ratsnest": KelvinRatsnestReply;
  "board.crosstalk": KelvinCrosstalkReply;
  "board.netclass_assignment": KelvinNetclassAssignmentReply;
  "schematic.netclass_assignment": KelvinNetclassAssignmentReply;
  "board.route_selected_anchors": KelvinRouteAnchorsReply;
  "board.snap": KelvinSnapReply;
  "board.statistics": KelvinStatisticsReply;
  "board_item.edit_points": KelvinBoardEditPointsReply;
  "sch_item.edit_points": KelvinPointsReply;
  "lib_shape.edit_points": KelvinPointsReply;
  "board_item.vertices": { vertices: KelvinXY[] };
  "board_stackup.report": { report: string };
  "pcb.courtyard_conflicts": KelvinCourtyardReply;
  "board.paste": { foil_mm: number; pads: { pads: string; copper_mm: string; coverage: number; openings: number; largest_mm2: number; area_ratio: number | null; side?: "front" | "back" }[]; too_small: string[]; off_pad?: number };
  "zone.auto_assigned_priorities": { changed: boolean; priorities: Record<string, number> };
  "tuning_profile.calculate": KelvinTuningCalculateReply;
  "calc.regulator": KelvinRegulatorReply;
  "calc.resistor_combination": KelvinResistorReply;
  "calc.spacing_ipc2221": KelvinIpc2221Reply;
  "calc.spacing_iec60664": KelvinIec60664Reply;
  "calc.via_size": KelvinViaSizeReply;
  "calc.track_width": KelvinTrackWidthReply;
  "calc.fusing_current": KelvinFusingReply;
  "calc.cable_size": KelvinCableReply;
  "calc.wavelength": KelvinWavelengthReply;
  "calc.attenuator": KelvinAttenuatorReply;
  "calc.transline": KelvinTranslineReply;
  "calc.eseries": { values_ohm: number[]; mantissas: number[] };
  "calc.color_code": { resistance_ohm: number; tolerance_percent: number };
  "calc.board_class": KelvinBoardClassReply;
  "calc.galvanic_corrosion": KelvinGalvanicReply;
  "library.list": KelvinLibraryListReply;
  "library.items": KelvinLibraryItemsReply;
  "library.item": KelvinLibraryItemReply;
  "library.search": KelvinLibrarySearchReply;
  "part.search": KelvinPartSearchReply;
  "design_block.libraries": KelvinDesignBlockLibrariesReply;
  "design_block.list": KelvinDesignBlockListReply;
  "design_block.info": KelvinDesignBlockInfoReply;
  "design_block.layout": KelvinDesignBlockLayoutReply;
  "ds_item": KelvinSheetItemReply;
  "ds_items": KelvinSheetItemsReply;
  "ds_settings": { properties: KelvinSheetProperty[] };
  "ds_preview": KelvinSheetPreviewReply;
  "footprint.check": KelvinFootprintCheckReply;
  "footprint.copy": { footprint: string; text: string };
  "footprint.export_file": { file_name: string; text: string };
  "footprint.pad_table": KelvinPadTableReply;
  "footprint.wizards": KelvinWizardsReply;
  "footprint.assignments": KelvinAssignmentsReply;
  "footprint.auto_associate": KelvinAutoAssociateReply;
  "footprint.candidates": KelvinCandidatesReply;
  "footprint.legacy": KelvinLegacyReply;
  "lib_symbol.check": { messages: string[] };
  "lib_symbol.file_symbols": { symbols: { name: string; derived: boolean; exists: boolean }[] };
  "lib_symbol.items": KelvinLibSymbolItemsReply;
  "lib_symbol.text": KelvinTextReply;
  "lib_item.copy": KelvinTextReply;
  "clipboard.copy": KelvinTextReply;
  "clipboard.copy_as_text": KelvinTextReply;
  "schematic.kicad_netlist": KelvinTextReply;
  "lib_symbol.pin_table": { csv: string; pins: (KelvinPinRow & { id: string })[] };
  "lib_pin.parse_table": { pins: (KelvinPinRow & { id: null })[]; messages: string[] };
  "lib_symbol.pin_table_text": { csv: string };
  "symbol.library_links": { rows: { lib_id: string; references: string; orphan: boolean; candidates: string[] }[] };
  "symbol_library.fields_table": KelvinLibraryFieldsReply;
  "circuit.copy": KelvinCircuitReply;
  "project.rescue_candidates": KelvinRescueReply;
  "sch.bom_generator": KelvinBomGeneratorReply;
  "sch.bom_netlist": KelvinBomNetlistReply;
  "schematic.bus_migrations": KelvinBusMigrationsReply;
  "schematic.connection_at": { net: string };
  "schematic.drag_net_collision": KelvinDragCollisionReply;
  "schematic.expand_connection": KelvinExpandConnectionReply;
  "schematic.item_name": { name: string | null };
  "schematic.net_navigator": KelvinNetNavigatorReply;
  "schematic.update_symbol_fields": { names: string[] };
  "sheet.drop_target": KelvinDropTargetReply;
  "sheet.pin_sync": KelvinPinSyncReply;
  "setup": KelvinSetupPages[keyof KelvinSetupPages];
  "sim.run": KelvinSimRunReply;
  "sim.trace": KelvinSimTrace;
  "sim.signals": { command: string; type: string; signals: string[] };
  "sim.probe": KelvinSimProbeReply;
  "sim.tuner": { reference: string; value: number; min: number; max: number };
  "sim.ngspice": { found: boolean; path: string | null; problem: string | null };
  "sim.model_editor": KelvinSimModelReply;
  "sim.library_model_editor": KelvinSimModelReply;
  "sim.workbook": KelvinSimWorkbookReply;
  "sim.workbook_text": { workbook: string };
  "sim.command_form": KelvinSimFormReply;
  "sim.command_build": { command: string; type: string };
}
