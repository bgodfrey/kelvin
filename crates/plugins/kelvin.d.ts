/**
 * The Kelvin script API for MCP `do`, `kelvin do` and JavaScript plugins.
 *
 * A script is the body of a function. `return` a value to see it (a lone expression or
 * arrow function also works). All calls are synchronous and return plain data, not promises:
 * await is accepted and not needed, and there is no .then or .catch. There are no imports, network
 * or timers. Check units at the call boundary. mm(1.5) gives 1500000 nm. toMm converts nm to mm.
 * The y axis points down. A run is one undo step. A throw rolls back design edits.
 * The facade calls (summary, find, near, measure, drc.local) take names and millimetres, as the MCP tools do,
 * or a string with its unit ("87.63mm"); use these values directly.
 * apply and query take names and ids. Unless the key ends in _mm, a length is a whole number of nanometres, mm(1.27),
 * or a string with its unit ("1.27mm"), on a sheet too, where it is a multiple of 100 nm. A
 * fraction is refused.
 * Limits of one run: 5 s of script time, 120 s in all, 256 MB of
 * script memory for the run and its nested plugins, 100,000 kelvin calls, 20,000 applied commands,
 * 32 KB of logs, and 20 warnings in 8 KB. A result comes back cut, with its size, when it is over 6 KB in the reply of the
 * execute tool or of a plugin run in the MCP server, or over 24 KB elsewhere.
 */

/** The type of params. The params.d.ts of a plugin adds the names of its manifest to it. */
interface KelvinParams { [name: string]: any }

/**
 * The values of a plugin's [[params]]. `kelvin plugin scaffold` writes params.d.ts beside the script to type them.
 * execute and do {code} have no plugin parameters, so this stays loose.
 */
declare const params: KelvinParams;

/**
 * The run's log, as kelvin.log. Values are shown as JSON, a line is cut at 2000 characters and a run keeps 32 KB of lines.
 * warn and error put "warning: " or "error: " before the line. The reply also lists them in warnings, a warn without the prefix,
 * at most 20 lines and 8 KB, and counts the rest in warnings_dropped. They are listed there also when the log is full.
 * Example: console.warn("R1 has no footprint")
 */
interface Console {
  log(...values: any[]): void;
  info(...values: any[]): void;
  debug(...values: any[]): void;
  warn(...values: any[]): void;
  error(...values: any[]): void;
}
declare var console: Console;

/**
 * Millimetres to whole nanometres, rounded. Throws KelvinError unless given a finite number, and when the result is beyond ±2147483647 nm. Same as kelvin.mm.
 * Example: return mm(1.27)
 */
declare function mm(millimetres: number): number;
/**
 * Thousandths of an inch to whole nanometres, rounded. Throws KelvinError unless given a finite number, and when the result is beyond ±2147483647 nm. Same as kelvin.mil.
 * Example: return mil(50)
 */
declare function mil(mils: number): number;
/**
 * Nanometres to millimetres, not rounded. Throws KelvinError unless given a whole number; round a computed length first. Same as kelvin.toMm.
 * Example: return toMm(kelvin.footprint("R1").x)
 */
declare function toMm(nanometres: number): number;
/**
 * Nanometres to thousandths of an inch, not rounded. Throws KelvinError unless given a whole number; round a computed length first. Same as kelvin.toMil.
 * Example: return toMil(1270000)
 */
declare function toMil(nanometres: number): number;

/** One footprint of the board. x and y are its anchor in nanometres (kelvin.find gives millimetres). selector and sheet_name appear when references repeat. */
interface Footprint {
  id: string;
  reference: string;
  value: string;
  footprint: string;
  layer: "F.Cu" | "B.Cu";
  x: number;
  y: number;
  path: string;
  selector?: string | null;
  sheet_name?: string;
}

/** One symbol instance of the schematic. x and y are in nanometres, multiples of 100. selector appears when references repeat. */
interface SchSymbol {
  id: string;
  document: string;
  sheet: string;
  page: string;
  reference: string;
  value: string;
  lib_id: string;
  x: number;
  y: number;
  path: string;
  selector?: string | null;
}

/** One item of a document. x and y are in nanometres, on a board and on a sheet. For tracks, vias and zones the label is the net name. */
interface Item {
  id: string;
  kind: string;
  document: string;
  x?: number;
  y?: number;
  label?: string;
}

interface Net { code: number; name: string; class: string; pads: number }

/** A command of the engine: kelvin.help(command) gives its arguments. */
interface Call { command: string; args?: object }

/** kelvin-operations.d.ts fills these two. Without that file they are empty, and apply and query take any name and object. */
interface KelvinCommandArgs {}
interface KelvinQueryArgs {}
/** kelvin-operations.d.ts fills these two with the replies of kelvin.query. Without that file a reply is any. */
interface KelvinQueryResults {}
interface KelvinSetupPages {}
type KelvinSetupName = [keyof KelvinSetupPages] extends [never] ? string : keyof KelvinSetupPages;
type KelvinSetupReads = Partial<Omit<KelvinSetupPages, "constraints" | "board_layers" | "title_block" | "board_stackup" | "net_classes" | "text_variables">>;
type KelvinReply<K, P> = K extends "setup" & keyof KelvinQueryResults ? ([P] extends [never] ? {pages:string[]} : P extends keyof KelvinSetupPages ? KelvinSetupPages[P] : KelvinQueryResults[K]) : K extends keyof KelvinQueryResults ? KelvinQueryResults[K] : any;
type KelvinLimit = number | [number | null, number | null];
type KelvinNetRule = { name?: string; between: [string | string[], string | string[]]; mm: number; creepage?: boolean } | { name?: string; nets: string | string[]; width_mm?: KelvinLimit; via_mm?: KelvinLimit; drill_mm?: KelvinLimit; edge_mm?: KelvinLimit; length_mm?: KelvinLimit; vias?: false | number; layers?: string | string[] };
type KelvinLibraryNeed = string | {ref: string} | {symbol: string; footprint?: string} | {symbol: string; footprint_query: string} | {pick: string; footprint?: string};
type KelvinAnyName = string & {};
type KelvinName<M, K> = string extends K ? unknown : [keyof M] extends [never] ? unknown : K extends keyof M ? unknown : never;
type KelvinArgs<M, K, T extends unknown[]> = K extends keyof M ? ({} extends M[K] ? [args?: M[K], ...rest: T] : [args: M[K], ...rest: T]) : [args?: object, ...rest: T];
type KelvinCommandName<K> = K & KelvinName<KelvinCommandArgs, K>;
type KelvinCommandRest<K> = KelvinArgs<KelvinCommandArgs, K, [options?: { preview?: boolean }]>;
type KelvinQueryName<K> = K & KelvinName<KelvinQueryArgs, K>;
type KelvinQueryRest<K, P> = K extends "setup" & keyof KelvinQueryArgs ? [args: KelvinQueryArgs[K] & { page: P }] | [args?: Record<string,never>] : KelvinArgs<KelvinQueryArgs, K, []>;
type KelvinCallOf<M, K extends keyof M> = {} extends M[K] ? { command: K; args?: M[K] } : { command: K; args: M[K] };
type KelvinCall<M> = { [K in keyof M]-?: KelvinCallOf<M, K> }[keyof M];
type KelvinScriptCall = [keyof KelvinCommandArgs] extends [never] ? Call : KelvinCall<KelvinCommandArgs>;
type KelvinDynamicCall<K> = { command: K & (string extends K ? unknown : never); args?: object };

interface ItemChange { document: string; id: string; kind: string }
interface Diff { added: ItemChange[]; removed: ItemChange[]; modified: ItemChange[] }
interface Applied { revision: number; description: string; diff: Diff; output?: any[]; warnings?: string[]; touched?: [number, number, number, number] }

interface Violation { n?: number; at?: [number, number]; rule: string; severity: "error" | "warning"; text: string; items: { id: string; text: string; reference?: string; pad?: string; net?: string; value?: string; layer?: string; at?: [number, number]; box?: [number, number, number, number]; from?: [number, number]; to?: [number, number]; width?: number }[] }
type InspectionExample = { rule: string; ids?: string[]; ids_more?: number; nets?: string[]; refs?: string[]; nets_omitted?: number; refs_omitted?: number; n?: number; text: string; at_mm?: [number, number]; box_mm?: number[]; items?: string };
type RelatedMarkers = { related?: {id:string; ref?:string; pad?:string; net?:string; rules:string[]}[]; related_more?:number; parity_examples?:string[] };
type InspectionLayout = {columns?: string[]; parts_mm?: (string | number | boolean)[][]; board_nets?: string[][]; select: string[]; parts_more?: number; pads_more?: number};
type InspectionLayoutDetails = {
  parts: {ref: string; value: string; x: number; y: number; side: "front" | "back"; angle: number; dnp: boolean; footprint: string; id: string}[];
  pads: {ref: string; pad: string; net: string; x: number; y: number; type: string; id: string}[];
  parts_more?: number;
  pads_more?: number;
};
type InspectionGroups = Record<string, unknown> & RelatedMarkers & { errors: number; warnings: number; ignored_rules: string[]; coverage?: Report["coverage"]; rules: (InspectionExample & { severity: string; count: number })[]; parity: InspectionExample[]; unconnected: InspectionExample[]; };
type InspectionCheck = RelatedMarkers & Pick<Report, "errors" | "warnings" | "coverage" | "library_checks" | "errors_overflowed" | "warnings_overflowed"> & { unconnected: number; parity: number; rules: (Partial<InspectionExample> & {rule: string; severity: string; count: number})[]; other_groups?: number; ignored_rules?: number; zone_fill?: { complete: boolean; zones: number; empty: number; refused: number; footprint_zones_as_filled: number; settings: string; warning?: string } };
interface Report {
  coverage?: { input: "live" | "saved"; parity?: "compared" | "compared_to_file" | "skipped" | "netlist_failed" | "no_schematic"; tracks?: "all" | "first_per_track"; refill?: "zone.fill_dirty"; zones?: "as_filled" | "may_be_stale" | "refilled" | "refill_incomplete" };
  zone_fill?: { refilled: boolean; complete: boolean; zones: number; filled: number; empty: string[]; refused: string[]; refill_converged: boolean; footprint_zones_as_filled: number; warnings?: string[] };
  library_checks?: string;
  errors_overflowed?: true; warnings_overflowed?: true; ignored_rules?: string[];
  errors: number; warnings: number; exclusions: number; rules: { rule: string; severity: "error" | "warning"; count: number; violations: Violation[] }[]; violations: Violation[]; unconnected: Violation[]; parity: Violation[];
}

interface RoutedNet { net: string; length_mm: number; vias: number; width_mm: [number, number] | null }
interface RoutingSummary {
  length_mm: number; layers_mm: Record<string,number>; vias: number; arcs: number; nets: number; off_45: number; shorter_than_width: number;
  examples: {id:string; net:string; layer:string; at_mm:[number,number]; length_mm:number; width_mm:number; off_45:boolean; shorter_than_width:boolean}[];
}

interface SilkText {
  text:string; layer:"F.SilkS"|"B.SilkS"; size?:[number,number]; thickness?:number; angle?:number; bold?:boolean; italic?:boolean; locked?:boolean;
}
interface LabelPlacement {
  labels:(SilkText & {positions_mm:[number,number][]})[];
  preview?:boolean;
}
interface LabelLayout {
  candidates:(SilkText & {at:[number,number]})[][];
  preview?:boolean;
}
interface BoardKeepout { name: string; circle_mm?: [number, number, number]; box_mm?: [number, number, number, number]; points_mm?: [number, number][]; layers?: string[]; forbids?: ("tracks" | "vias" | "pads" | "copperpour" | "footprints")[] }

interface BoardText { text: string; near?: string | [number, number]; at_mm?: [number, number]; layer?: string; size_mm?: number; angle?: number }
interface KelvinPatch {
  ref?: string | string[]; id?: string | string[];
  value?: string | number; footprint?: string; symbol?: string; fields?: Record<string, string | number | null>; pins?: Record<string | number, string | null>; dnp?: boolean; in_bom?: boolean; on_board?: boolean; pos?: [number, number]; angle?: number; layer?: string; net?: string; width?: number; locked?: boolean; text?: string; size?: number | [number, number]; drill?: number | [number, number];
  /** Pads: the sides where solder mask or paste is open, and the margin around the pad (null: the board's value). kelvin.find gives them with fields: ["mask", "paste", "mask_mm", "paste_mm"]. */
  mask?: "both" | "front" | "back" | "none"; paste?: "both" | "front" | "back" | "none"; mask_mm?: number | null; paste_mm?: number | null;
  label?: boolean | { field?: string; shown?: boolean; pos?: [number, number]; size?: number; angle?: number; layer?: string };
}
/**
 * One part with its schematic and board halves together. value, footprint, symbol, fields, pins, dnp, in_bom, on_board, x, y, rot, side and locked can be assigned;
 * the change goes to the sheet and the board. A new symbol keeps the part's nets by pin number, its value, footprint and fields. Set a field to "" to empty it and delete it to remove it. x to y2 are in mm and absent until the part is on the board.
 * A printed row leaves out what is ordinary: positions, sheet, symbol, units and flags at their usual value.
 */
interface KelvinPart {
  ref: string; value: string; footprint: string; fields: Record<string, string>; dnp: boolean; in_bom?: boolean; on_board?: boolean;
  symbol?: string; pins?: Record<string, string | null>; readonly sheet?: string; readonly units?: number; readonly placed: boolean;
  x?: number; y?: number; rot?: number; side?: string; locked?: boolean; readonly x1?: number; readonly y1?: number; readonly x2?: number; readonly y2?: number; readonly id?: string;
}
interface Polygon { outline: [number, number][]; holes: [number, number][][] }

/** Thrown by every kelvin call that fails. */
declare class KelvinError extends Error { error: string; target: string; cause: string; hint: string }

/** What a failed kelvin call says beyond error, target, cause and hint. A field is absent when the failure has no such fact. */
interface KelvinError {
  /** The kind of failure. */
  reason?: "bad_argument" | "unknown_name" | "not_found" | "ambiguous" | "refused" | "permission" | "approval" | "busy" | "deadline" | "cancelled" | "limit" | "io" | "script" | "internal";
  /** The call or operation that failed. */
  operation?: string;
  /** What the failed call may have changed: the open design, files on disk and export files. */
  effects?: { memory: "unchanged" | "none" | "written" | "unknown"; disk: "unchanged" | "none" | "written" | "unknown"; exports: "unchanged" | "none" | "written" | "unknown" };
  /** The bad arguments, at most 8 of them. */
  problems?: { path: string; reason: "unknown_key" | "missing" | "wrong_type" | "invalid_value"; got?: string; expected?: string; allowed?: string[] }[];
  /** How many bad arguments there are, also those left out of problems. */
  total?: number;
  /** Names that the call accepts or that the given name could mean, at most 8. */
  candidates?: string[];
  /** A call to run next. */
  next?: string;
  /** Why the same call will fail again, or who must act first. */
  stop?: string;
}

/** A part, pad or net name ("U1", "U1.3", "GND"), or [x, y] in mm. */
type Place = string | [number, number];

/** One row of kelvin.find or kelvin.near; the fields depend on the kind, such as ref, value, x, y, side for parts. Lengths and positions are in mm, angles in degrees. */
type Row = Record<string, string | number | boolean | number[] | null>;

/**
 * File outputs: fab, ibom, model, render3d and layers. Each writes inside the project folder, needs files.write, and writes nothing
 * in a preview. Paths are relative to the project folder, and a link must not lead out of it. No output replaces a KiCad design or library file. A run that writes files lists them in its reply.
 * Example: return kelvin.export.ibom()
 */
interface KelvinExport {
  /**
   * Gerbers, drill files, zip, BOM, placement file, preflight sheet (with a 3D view) and report for a board house: "jlcpcb", "pcbway" or "oshpark". Same call as kelvin.fab; with house "kicad" it writes the plain KiCad package instead. kelvin.export.fab cannot be stopped while it runs.
   * Defaults: drc, refill and view3d true, smd_only false, folder "fab/<house>" ("fab" for kicad). layers goes with house "kicad" only; that house ignores smd_only and view3d and returns no bom_lines, placements, problems or counts. In a preview the reply is only house and would_write.
   * Example: return kelvin.export.fab({house: "jlcpcb"})
   */
  fab(options: { house?: "kicad"; all_versions: true; zip?: boolean; refill?: boolean; folder?: string }): { folder: string; versions: { version: string; folder: string }[]; shared_gerbers: boolean; warnings: string[]; files: { path: string; bytes: number }[]; files_more?: number; would_write?: string };
  fab(options: { house: "kicad"; drc?: boolean; refill?: boolean; folder?: string; layers?: string[] }): { house: string; folder: string; files: { path: string; bytes: number }[]; files_more?: number; ready: boolean; preflight: { check: string; status: string; detail: string }[]; next: string[]; would_write?: string };
  fab(options: { house: string; smd_only?: boolean; drc?: boolean; refill?: boolean; view3d?: boolean; folder?: string; layers?: string[] }): { house: string; folder: string; files: { path: string; bytes: number }[]; files_more?: number; bom_lines: number; placements: number; passed: number; warnings: number; failed: number; problems: { level: "warn" | "fail"; check: string; detail: string }[]; note?: string; ready: boolean; preflight: { check: string; status: string; detail: string }[]; next: string[]; would_write?: string };
  /**
   * One offline HTML assembly view with its BOM.
   * Defaults: file "<board>-bom.html", tracks false. In a preview the reply is only would_write.
   * Example: return kelvin.export.ibom({tracks: true})
   */
  ibom(options?: { file?: string; tracks?: boolean }): { file: string; bytes: number; parts: number; bom_lines: number; would_write?: string };
  /**
   * A binary glTF (.glb) or a .pcb3d archive of the board. kelvin.export.model cannot be stopped while it runs.
   * Defaults: file "3d/<board>.<format>", components true, picture false. In a preview the reply is only would_write.
   * Example: return kelvin.export.model({format: "glb"})
   */
  model(options: { format: "glb" | "pcb3d"; file?: string; components?: boolean; picture?: boolean }): { file: string; bytes: number; would_write?: string; [fact: string]: any };
  /**
   * A PNG of board layers seen from the top, not mirrored: render copper, silkscreen or mask layers to png. layers are KiCad names such as ["F.Cu","Edge.Cuts"]; width 200 to 6000 px (default 2000); margin in mm around the outline (default 3 %), or box [x1,y1,x2,y2] in mm; file defaults to layers/<board>-<layers>.png.
   * A file named .gbr, .svg, .pdf or .dxf is a plot at 1:1 instead: {layers: "F.Paste", file: "paste_top.gbr"} writes one Gerber layer. The board in memory is plotted, saved or not.
   * picture true also shows the image (default false). In a preview the reply is only would_write.
   * Example: return kelvin.export.layers({layers: ["F.Cu", "Edge.Cuts"]})
   */
  layers(options: { layers: string[] | string; file?: string; width?: number; margin?: number; box?: [number, number, number, number]; picture?: boolean }): { file: string; layers: string[]; size?: [number, number]; bytes?: number; would_write?: string };
  /**
   * Studio writes a whole-board product PNG and a hero close-up at 1600 × 900 and 96 samples by default.
   * Set shot for one image or reference for a close-up of a visible part. Use side or angled for a manual view.
   * Width 200 to 4000, height 1 to 4000, samples 1 to 4096, fill 50 to 95 percent (default 78).
   * Set dress_parts to false to omit bevels, textures, bands and component labels. Set picture to show the primary PNG.
   * Preview returns would_write and, for a pair, would_write_hero.
   * Example: return kelvin.export.render3d({reference: "U3"})
   */
  render3d(options?: { finish?: "as-built" | "black"; glow?: boolean; reference?: string; shot?: "product" | "hero" | "rim" | "macro" | "diagonal" | "editorial"; preset?: "auto" | "black-glass" | "stone" | "sun" | "colour" | "porcelain" | "dark" | "warm" | "diagonal"; samples?: number; fill?: number; dress_parts?: boolean; chip_names?: boolean; side?: "top" | "bottom"; file?: string; width?: number; height?: number; angled?: boolean; picture?: boolean }): { file: string; hero?: string; would_write_hero?: string; side: string; size: [number, number]; would_write?: string };
}

/**
 * Parts into the project library libs/kelvin-parts: search, import, part ZIPs, datasheet and create. The files are written at once, undo does
 * not remove them, and a preview writes nothing. A preview refuses kelvin.parts.import, which would download.
 * Example: return kelvin.parts.search("AMS1117-3.3")
 */
interface KelvinParts {
  (filter?: string | string[] | Partial<Record<string, string | string[] | boolean | number>>): KelvinPart[];
  /**
   * LCSC search, exact part numbers first. Needs network.
   * limit is 1 to 50 (default 10). price is USD, null when unknown.
   * Example: return kelvin.parts.search("AMS1117-3.3", 5)
   */
  search(query: string, limit?: number): { total: number; exact: boolean; parts: { number: string; mpn: string; manufacturer: string; package: string; category: string; description: string; datasheet: string; stock: number; basic: boolean; price: number | null; url: string }[]; stale: boolean };
  /**
   * Symbol, footprint and 3D model of one LCSC part. Needs network and files.write.
   * replace defaults to false.
   * Example: return kelvin.parts.import({number: "C6186"})
   */
  import(options: { number: string; replace?: boolean }): { number: string; mpn: string; manufacturer: string; package: string; description: string; datasheet: string; supply: Record<string, any> | null; data_is_old: boolean; symbol_id: string; footprint_id: string; already_present: boolean; units: number; model: string | null; verification: { pins: number; pads: number; pins_without_pad: string[]; pads_without_pin: string[]; symbol_messages: string[]; footprint_messages: string[] }; notes: string[]; written: string[] };
  /**
   * Symbol, footprint and 3D model from a part ZIP of SnapEDA, Ultra Librarian, Samacsys or EasyEDA. Needs files.read and files.write.
   * part names one part when the ZIP holds several; footprint and name are optional. replace defaults to false.
   * Example: return kelvin.parts.importZip({file: "LIB_776276-1.zip"})
   */
  importZip(options: { file: string; part?: string; footprint?: string; name?: string; replace?: boolean }): { name: string; symbol_id: string; footprint_id: string; model: string | null; already_present: boolean; units: number; verification: { pins: number; pads: number; pins_without_pad: string[]; pads_without_pin: string[]; symbol_messages: string[]; footprint_messages: string[] } | null; notes: string[]; written: string[] };
  /**
   * The pin table and land pattern of a datasheet PDF as a part spec: SOIC and SOT-23 packages, from TI
   * board layouts, Microchip land pattern tables and suggested pad layout tables. Needs files.read. Check
   * spec.pins before create.
   * package picks a package column (default: none named); mpn defaults to the file name in capitals.
   * Example: return kelvin.parts.specFromDatasheet({file: "sensor.pdf"})
   */
  specFromDatasheet(options: { file: string; package?: string; mpn?: string }): { spec: { pins: Record<string, any>[]; [field: string]: any }; package: string; pin_table_page: number; land_pattern_page: number; body_page: number | null; notes: string[] };
  /**
   * Draws a part spec into the project library. kelvin.help("kelvin.parts.create").spec and `kelvin lib create-part --help` list the fields. replace defaults to false. Needs files.write.
   * Example: return kelvin.parts.create({spec: kelvin.parts.specFromDatasheet({file: "sensor.pdf"}).spec})
   */
  create(options: { spec: any; replace?: boolean; picture?: boolean; brief?: boolean }): { name: string; symbol_id: string; footprint_id: string; units: number; verification: { pins: number; pads: number; pins_without_pad: string[]; pads_without_pin: string[]; symbol_messages: string[]; footprint_messages: string[] }; notes: string[]; written: string[] };
}

/** A panel of boards in grid order. Sizes and places are in internal units (nm), whole numbers. */
interface KelvinPanelOptions {
  /**
   * Defaults: rows 1, columns 2, separation "tabs", rails "top-bottom", rail 5000000, gap 2000000, tabs 2 per side, tabWidth 3000000, biteDrill 500000, bitePitch 800000, fiducials true, tooling (drill) 2000000, quarters 0, alternate false, house "jlcpcb" (or "pcbway", "oshpark"), drc true.
   * also is a second board file of the project (default none), alsoCopies its count (at least 1), output the panel file (default "<board>-panel.kicad_pcb").
   */
  rows?: number; columns?: number; separation?: "tabs" | "v-score"; rails?: "none" | "top-bottom" | "left-right" | "frame";
  rail?: number; gap?: number; tabs?: number; tabWidth?: number; biteDrill?: number; bitePitch?: number;
  fiducials?: boolean; tooling?: number; quarters?: number; alternate?: boolean; house?: string;
  also?: string; alsoCopies?: number; output?: string; drc?: boolean;
}

/**
 * Check the design against the datasheets of its chips. Findings are kept in the project's review file; the design does
 * not change.
 * Example: return kelvin.check.design()
 */
interface KelvinCheck {
  /**
   * The parts list to read: every part with its value, footprint, fields and fitted flag, then every net with its pins.
   * Pass next_from as from for the rest.
   * Example: return kelvin.check.design()
   */
  design(options?: { from?: number }): { text: string; next_from?: number; incomplete?: string };
  /**
   * Report one mistake, as soon as it is found. Refused when a part or pin (reference.number) is not in the design.
   * claim is one plain sentence. datasheet is a file from datasheets() and quote the exact words on its page: a finding
   * whose quote is not found there is kept and shown as not proven. A finding on the same parts and pins replaces the
   * earlier one, and one the user dismissed stays dismissed until the circuit around it changes.
   * Example: return kelvin.check.report({pins: ["U1.3"], claim: "The reset pin floats.", why: "It needs a pull-up.", fix: "Add 10k to 3V3.", datasheet: ".kelvin/datasheets/mcu.pdf", page: 12, quote: "a pull-up resistor is required"})
   */
  report(finding: { parts?: string[]; pins?: string[]; claim: string; why: string; fix: string; datasheet?: string; page?: number; quote?: string; confidence?: number }): { id: number; proven: boolean; not_proven_because?: string; dismissed_by_user?: string };
  /**
   * Take back a finding of yours that turned out wrong. Only one first reported in this run and not dismissed by the user.
   * Example: return kelvin.check.withdraw({id: 3})
   */
  withdraw(options: { id: number }): { withdrawn: number };
  /**
   * The findings already kept, with the reason of each dismissed one.
   * Example: return kelvin.check.findings()
   */
  findings(options?: { from?: number }): { findings: { id: number; parts: string[]; pins: string[]; claim: string; dismissed?: string; out_of_date?: boolean; not_proven_because?: string }[]; total: number; next_from?: number; incomplete?: string };
  /**
   * Without urls, the stored datasheets and whether the user allows downloads. With urls (at most 8 PDF addresses), downloads
   * them into .kelvin/datasheets; refused until the user has allowed downloads for this project.
   * Example: return kelvin.check.datasheets({urls: ["https://www.ti.com/lit/ds/symlink/tlv755p.pdf"]})
   */
  datasheets(options?: { urls?: string[] }): { downloads_allowed: boolean; stored: { file: string; url: string }[] } | { downloaded: { url: string; file?: string; error?: string }[] };
  /**
   * Say which parts this check could not look at, each with one plain reason. Replaces the earlier list; an empty list
   * says that nothing was left out. The user sees it under the findings. Returns the number of parts named.
   * Example: return kelvin.check.unchecked({items: [{parts: ["J1", "J2"], why: "Their pinout depends on the cable."}]})
   */
  unchecked(options: { items: { parts: string[]; why: string }[] }): { parts: number };
}

/**
 * Check the parts of the board before an order: LCSC stock and prices for a number of boards, and replacements to
 * offer. Kept beside the design; the design does not change and the user picks.
 * Example: return kelvin.order.check({boards: 30})
 */
interface KelvinOrder {
  /**
   * Looks up every fitted part with an LCSC number for this many boards. lines puts short and missing parts first, then
   * the costliest. Prices are USD for the quantity needed; parts_cost adds JLCPCB's $3 for each part type that is not
   * basic. no_number names the parts without an LCSC number. Refused until the user has allowed lookups for this project.
   * Example: return kelvin.order.check({boards: 30})
   */
  check(options: { boards: number }): { boards: number; parts_cost: number; lines: { parts: string[]; value: string; number: string; need: number; mpn?: string; package?: string; stock?: number; each?: number | null; cost?: number; basic?: boolean; short?: true; not_at_lcsc?: true }[]; no_number: string[]; swaps: { parts: string[]; to: string }[]; next: string; cheaper_lines_left_out?: number };
  /**
   * Offer one replacement: parts that share a part number now, to as the LCSC number of the new part, why in one plain
   * sentence. Kelvin looks the part up and works out the saving. Refused when LCSC has fewer than the boards need. A new
   * offer for the same parts replaces the earlier one.
   * Example: return kelvin.order.swap({parts: ["U3"], to: "C2837", why: "Same pins, and LCSC has plenty."})
   */
  swap(options: { parts: string[]; to: string; why: string }): { offered: string; package: string; stock: number; saves: number; check?: string };
}

/**
 * A place in the case, in mm. The origin is the middle of the board outline, x to the right, y to the back, z = 0 at the
 * top face of the board. A height is a number or a level with an offset: "top", "rim" (where lid and base meet), "board",
 * "seat" (board underside), "floor" (inside floor), "bottom", such as "rim-2".
 */
type CaseHeight = number | string;

/**
 * One solid. on: a shape on an outside face; at is [along, height] on left, right, front, back and [x, y] on top, bottom;
 * a cut goes through the wall unless depth is given, an add stands out by depth. rect, slot and circle are sizes across,
 * hex is across flats, text is letters of height size (depth 0.6 when not given). A cut through the case gets a softened rim.
 * box is two corners, r rounds its upright edges. cyl is [x, y] with diameter d (d2 at the upper end makes a cone).
 * A flat outline with z stands up from z[0] to z[1], taper in degrees leans its sides in. ball is a centre, d per axis
 * makes an egg or a pebble. hull is the solid around points: any faceted body. path draws the outline along points: tubes,
 * rims, rings, springs, handles. loft joins outlines at rising heights: wings, keycaps, bodies that swell and narrow. spin
 * turns [radius, z] points around the upright axis: knobs, wheels, domes. smooth makes the line through the points flow.
 * piece is a copy of another piece. outline is the board outline grown by that much. mirror flips across x, y or z = 0,
 * then rotate turns in degrees about the shape's own middle or about, then move shifts.
 */
type CaseShape = (CaseFlat & { on: "left" | "right" | "front" | "back" | "top" | "bottom"; at: [number, CaseHeight]; depth?: number }
  | CaseFlat & { z: [CaseHeight, CaseHeight]; at?: [number, number]; taper?: number }
  | { box: [number, number, CaseHeight, number, number, CaseHeight]; r?: number }
  | { cyl: [number, number]; d: number; d2?: number; z: [CaseHeight, CaseHeight] }
  | { ball: CasePoint; d: number | [number, number, number] }
  | { hull: CasePoint[] }
  | CaseFlat & { path: CasePoint[]; smooth?: boolean; closed?: boolean }
  | { loft: (CaseFlat & { z: CaseHeight; at?: [number, number] })[]; smooth?: boolean }
  | { spin: [number, CaseHeight][]; smooth?: boolean; angle?: number; at?: [number, number] }
  | { piece: string }
  | { outline: number; z: [CaseHeight, CaseHeight] }) & { mirror?: "x" | "y" | "z"; rotate?: [number, number, number]; about?: CasePoint; move?: [number, number, number] };
type CasePoint = [number, number, CaseHeight];
/** A flat outline: one of circle, slot, rect, hex, text, poly or curve (a smooth closed line through the points). */
type CaseFlat = { circle?: number; slot?: [number, number]; rect?: [number, number]; hex?: number; text?: string; poly?: [number, number][]; curve?: [number, number][]; size?: number; r?: number; turn?: number };

/** One step on a piece, done in order. round and bevel take the edges of a face, the upright corners, all edges, or the edges inside a box. hollow leaves a wall of that thickness; open takes the roof or floor away. */
type CaseStep = { add: CaseShape[] } | { cut: CaseShape[] } | { keep: CaseShape[] } | { hollow: number; open?: "top" | "bottom" } | ({ round: number } | { bevel: number }) & { where: "top" | "bottom" | "upright" | "all" | [number, number, CaseHeight, number, number, CaseHeight] };

/**
 * How a piece is made. Pick per piece from quantity, look, use and money; none is the default.
 * fdm: cheap, at home, shows layers; wall 1.2 or more, air 0.3, no wide roofs. resin (SLA): smooth, fine detail, takes paint
 * best; wall 1, air 0.2, no closed hollows, more brittle. nylon (MJF, SLS): strong, even matte grain, any shape without
 * supports; wall 1, air 0.4, large flats can warp. cnc: solid plastic or metal, sharp and exact; wall 1 (metal 0.8), inside
 * corners r 1.5 or more, pockets no deeper than 4 cutter widths, no closed hollows. metal-print (SLM): metal shapes no cutter reaches, rough until
 * finished. cast: 10 to 50 copies from a silicone mold; even wall 1.5 or more, taper 1. molded: hundreds and up, the real
 * product look; even wall 1.5 to 3, taper 1 to 2 on every upright face, round inside corners, ribs half as thick as the wall.
 */
type CaseProcess = "fdm" | "resin" | "nylon" | "cnc" | "metal-print" | "cast" | "molded";

type CaseMaterial = "plastic" | "satin" | "gloss" | "clear" | "frosted" | "rubber" | "aluminium" | "aluminium-brushed" | "aluminium-polished" | "anodised" | "anodised-gloss" | "brass" | "brass-polished" | "copper" | "copper-polished" | "steel" | "steel-polished";

/**
 * An opening for a part: its reference, or the reference with changes. Kelvin takes position, plug size and side from the
 * board. Without part, side, at and size make a free opening. size is [width, height], margin the air around the plug.
 */
type CaseOpening = string | { part?: string; side?: "left" | "right" | "front" | "back" | "top"; at?: [number, number]; size?: [number, number]; margin?: number; r?: number };

/** Everything about a case. Each field has a working default; {} builds a base and lid that fit the board. */
interface CaseRequest {
  /** Wall thickness (default 2), floor and lid thickness (wall), air between board and wall (1 to 1.8, to suit the corners), air above the tallest part (2), board height above the floor. */
  wall?: number; floor?: number; gap?: number; headroom?: number; standoff?: number;
  /** Radius of the outside corners seen from above (default suits the size) and of the top edge (2.2). */
  corner?: number; edge?: number;
  /** "#rrggbb" for each piece, in the pictures and the STEP file. Default is a dark base and a light lid. */
  colors?: Record<string, string>;
  /** What each piece is made of (default plastic). It sets the look and the weight. anodised, satin, gloss, clear and plastic take colors; the other metals have their own. Metal needs shell with screws, or free pieces. */
  materials?: Record<string, CaseMaterial>;
  /** How each piece is made. The reply says in make how to order it. */
  process?: Record<string, CaseProcess>;
  /** Where a piece stands, once for each copy: turned about the origin, then moved. One file is printed several times. */
  place?: Record<string, { rotate?: [number, number, number]; move?: [number, number, number] }[] | null>;
  /** Pieces that are bought (screws, motors, switches, bearings): shown and checked for overlap, not printed. */
  bought?: string[];
  /** Pieces to lift off in the open view. Default is the lid. */
  apart?: string[];
  /** Screws enter from below. Snap hooks need FDM, nylon or molded plastic. Existing board screws can stay under a snap lid. */
  join?: "screws" | "snap";
  /** Omit hook release windows. */
  permanent?: boolean;
  /** Defaults to the assembly openings or each edge connector on a single board. */
  openings?: CaseOpening[];
  /** Real heights in mm for parts whose 3D model is missing or wrong, by reference. */
  heights?: Record<string, number>;
  /** Steps on "base" and "lid" after the shell is made, or new pieces such as a button or a stand. */
  pieces?: Record<string, CaseStep[] | null>;
  /** false leaves the base and lid out: pieces make the whole design. */
  shell?: boolean;
  /** Start from the saved request; the given fields replace its fields, pieces and heights by name. */
  keep?: boolean;
}

/** Parts without a 3D model: their height is only a guess, height_guess mm. more counts flat ones such as resistors. */
type CaseGuess = { parts: string[]; more: number; height_guess: number };

type AssemblyPoint = [number, number, number];
type AssemblyPose = {at: AssemblyPoint; turn?: AssemblyPoint};
type AssemblyBoard = AssemblyPose & {id: string; project: string; origin: [number, number]};
type AssemblyLink = {id: string; kind: "mate"|"cable"|"wires"; pins: [string,string][]; unused?: string[]; thing?: string};
type AssemblyShape = {step: {file: string}} | {block: {size: AssemblyPoint}} | {tube: {outer: number; inner: number; length: number}} | {screw: {thread: number; length: number; head: number; head_height: number}};
type AssemblyThing = {id: string; name: string; role: "case"|"screw"|"standoff"|"insert"|"nut"|"washer"|"cable"|"battery"|"label"|"other"; shape?: AssemblyShape; places?: AssemblyPose[]; quantity?: number; holes?: string[]; grips?: string[]; supply?: {maker?: string; number?: string; note?: string}};
type AssemblyOpening = {part: string; face: "left"|"right"|"front"|"back"|"top"|"bottom"; plug?: [number,number]};
type AssemblyFinding = {kind: string; severity: "error"|"warning"|"unchecked"; message: string; places: Record<string,string>[]; at?: AssemblyPoint};

/** Boards, wiring, case pieces and checks for the open product. */
interface KelvinAssembly {
  /** Only requested sections. Connectors give [part, [[pin, net], ...]]. Example: return kelvin.assembly.read({show:["connectors"], board:"main"}) */
  read(options: {file?: string; show: ("boards"|"connectors"|"links"|"things"|"openings")[]; board?: string}): {boards?: AssemblyBoard[]; connectors?: [string,[string,string][]][]; links?: AssemblyLink[]; things?: AssemblyThing[]; openings?: AssemblyOpening[]};
  /** Positions in mm, turns in degrees about x then y then z. Link and thing replace by id, opening by part. Example: return kelvin.assembly.change({move:[{id:"main",at:[0,12,3]}]}) */
  change(patch: {add?: AssemblyBoard[]; move?: {id:string; at?:AssemblyPoint; turn?:AssemblyPoint}[]; link?: AssemblyLink[]; unlink?: string[]; thing?: AssemblyThing[]; opening?: AssemblyOpening[]}, file?: string): {caused: AssemblyFinding[]; cleared: AssemblyFinding[]};
  /** Wiring, fit and changes since acceptance. Example: return kelvin.assembly.check({severity:"unchecked"}) */
  check(options?: {file?: string; scope?: "wiring"|"fit"|"changes"; severity?: AssemblyFinding["severity"]; kind?: string}): AssemblyFinding[];
  /** Follow a pin or net across boards. Example: return kelvin.assembly.trace("main:J1.3") */
  trace(query: string, file?: string): {nets: [string,string][]; pins: string[]; links: string[]}[];
  /** Write a PDF, HTML and two CSV files under build/. Example: return kelvin.assembly.guide({units:10}) */
  guide(options?: {file?:string; units?:number; letter?:boolean}): {steps:number; files?:string[]; would_write?:string[]};
  /** Check the product and write build/box-build.zip locally. Example: return kelvin.assembly.package({units:10}) */
  package(options?: {file?:string; units?:number; letter?:boolean}): {steps:number; files?:string[]; would_write?:string[]};
  /** Parts for one or more products. Example: return kelvin.assembly.bom(10) */
  bom(units?: number, file?: string): {name:string; role:AssemblyThing["role"]|null; maker:string; number:string; note:string; used:string[]; per_unit:number; total:number}[];
}

type CaseBoards = Record<string, { box: number[]; z: number[]; above: number; below: number; holes: number; missing: string[] }>;
type CaseHook = { side: string; at: [number, number]; used_pct: number; close_n: number; locking: true; gap: number };

/**
 * Build around the open board or assembly. Files go to case/ as STEP and STL. An assembly gains case pieces and hardware.
 * Use board:ref for assembly parts. Measurements and STEP files use assembly coordinates. Subtract origin for case shapes.
 * Example: return kelvin.case.build({join: "snap", corner: 6})
 */
interface KelvinCase {
  /**
   * What has to fit: size [w, d, t], holes [x, y, d], the space above and below the board, connectors with their side,
   * and parts as [ref, x0, y0, z0, x1, y1, z1]. refs asks for certain parts. past_edge names other parts that reach over
   * the board edge. saved.changed lists what moved on the board since the case was built.
   * Example: return kelvin.case.measure()
   */
  measure(options?: { refs?: string | string[] }): { size: [number, number, number] | null; outline: unknown; holes: number[][]; above: number; below: number; connectors: { part: string; side: string; sticks_out: number; plug?: number[] }[] | { part: string; side: string }[]; boards?: CaseBoards; origin?: number[]; parts: (string | number)[][]; past_edge?: string[]; more_parts?: number; no_model?: CaseGuess; saved?: { request: CaseRequest; changed: string[] } };
  /**
   * Builds the case and checks it: closed solids, no overlap, free plugs, the board can be put in, no part touches the
   * case. problems must be empty before the case is ready. closed lists connectors without an opening. The first case
   * downloads the tools once. A call replaces the earlier case. Hook at is [along wall, z] in case mm. used_pct is
   * the share of the strain limit. close_n estimates closing force in newtons. Square shoulders lock on a straight pull. gap is the closed stop clearance in mm.
   * Example: return kelvin.case.build({openings: ["J1", {part: "D1", side: "top", size: [3, 3]}], pieces: {lid: [{cut: [-10, -5, 0, 5, 10].map(x => ({on: "top", at: [x, 12], slot: [2.5, 14]}))}, {add: [{on: "top", at: [0, -15], text: "SENSOR", size: 5, depth: 0.6}]}]}})
   * Example of a free design: return kelvin.case.build({shell: false, materials: {ring: "brass-polished"}, pieces: {body: [{add: [{ball: [0, 0, 4], d: [96, 70, 40]}]}, {keep: [{box: [-60, -60, -20, 60, 60, 3]}]}, {hollow: 2.2, open: "top"}], ring: [{add: [{path: [[40, 0, 3], [0, 30, 3], [-40, 0, 3], [0, -30, 3]], smooth: true, closed: true, circle: 3}]}], foot: [{add: [{cyl: [0, 0], d: 9, z: [-18, -14]}]}]}, place: {foot: [{move: [20, 10, 0]}, {move: [-20, 10, 0]}, {move: [0, -14, 0]}]}})
   * Example after the board changed: return kelvin.case.build({keep: true})
   */
  build(request: CaseRequest): { boards?: CaseBoards; origin?: number[]; things?: string[]; hooks?: CaseHook[]; pieces: Record<string, { box: number[]; grams: number; copies?: number; make?: string }>; problems: string[]; outside?: number[]; join?: string; levels?: Record<string, number>; openings?: string[]; closed?: string[]; screws?: string[]; notes?: string[]; no_model?: CaseGuess; files?: string[]; would_write?: string[] };
  /**
   * Compares STEP files with the board: hits names the parts that touch the case. Without files it checks the case in
   * case/ and lists what changed on the board since. For a bought case, box shows where it lies; move [x, y, z] and turn
   * (degrees, first) bring it to the board. The files keep KiCad's STEP position: x, -y, z = 0 in the middle of the board.
   * Example: return kelvin.case.check({files: ["bought/case.step"], move: [100, -80, 0]})
   */
  check(options?: { files?: string[]; move?: [number, number, number]; turn?: number }): { boards?: CaseBoards; origin?: number[]; files: { file: string; box: number[]; hits: string[] }[]; changed?: string[]; no_model?: CaseGuess };
}

/**
 * ngspice simulation of the open schematic or of netlist text: no shell and no file.
 * Level project runs only text that cannot read files outside the project or run programs; the refusal names the line. Other sim.* operations need level all.
 * A run never changes the design. The reply is bounded: at most 3 KB by default, 12 KB with detail: true, numbers rounded to
 * 6 significant digits, each trace cut to points evenly spaced points, with the first, last, minimum and maximum kept.
 * A run that outlives the call's wait is a job; stopping it returns ok: false with cancelled: true and the points taken so far.
 * Example: return kelvin.sim.run({command: ".tran 1u 5m", signals: ["V(out)"], measure: ["max V(out)"]})
 * Example without a schematic: return kelvin.sim.run({netlist: "rc\nV1 in 0 AC 1\nR1 in out 1k\nC1 out 0 100n", command: ".ac dec 20 10 1meg", signals: ["V(out)"], measure: ["find vdb(out) at=1k"]})
 */
interface KelvinSim {
  /**
   * netlist is SPICE text whose first line is the title; it replaces the schematic. One analysis such as ".op", ".tran 1u 5m" or ".ac dec 10 1 1meg". Omit command when the schematic has one analysis. Choose one explicitly when it has several. signals are names as the reply lists them (such as "V(/out)"); an unknown signal is named in problems with the nearest names. measure holds simulator measurements such as "MAX V(/out)". tune maps a reference to a value such as {R1: "4.7k"}. fourier holds "SIGNAL=FUNDAMENTAL" entries such as "V(/out)=1k". Keep at least one period in a .tran run. Harmonic 0 is DC. brief omits phase. timeout is seconds (default 30, at most 300); points is per trace (default 64, at most 256); detail raises the reply cap to 12 KB; ngspice names the shared library to load.
   * Defaults: command is the schematic's own simulation directive, timeout 30, points 64, brief false, detail false. With brief:true, traces give extremes and their positions or an AC peak and half-power band. Read problems even on success.
   * A missing signal, measurement or Fourier result or a solver failure sets ok:false. With brief:true the signals list appears only if no signals, measurements or Fourier results were requested.
   * Example: return kelvin.sim.run({command: ".op"})
   */
  run(options: { netlist?: string; command?: string; signals?: string[]; measure?: string[]; tune?: Record<string, string | number>; fourier?: string[]; timeout?: number; points?: number; brief?: boolean; detail?: boolean; ngspice?: string }): { type: string; command: string; ok: boolean; cancelled?: boolean; signals?: string[]; operating_points: { name: string; value: number; unit: string }[]; measurements: { expr: string; value: number | null; unit: string | null; text: string }[]; fourier?: {signal:string; unit:string; fundamental_hz:number; thd_percent:number|null; magnitude:(number|null)[]; phase_deg?:(number|null)[]}[]; integrated_noise?: {name:string; value:number|null; unit:string}[]; traces: ({signal:string; unit:string} & ({min:number|null; max:number|null; final:number|null; points:[number,number][]} | {x_unit:string; sweeps?:number; min?:number|null; min_at?:number|null; max?:number|null; max_at?:number|null; final?:number|null; final_at?:number|null; peak?:number|null; peak_at?:number|null; width?:number|null; half_power_rising?:number[]; half_power_falling?:number[]; crossings_omitted?:number; note?:string}))[]; problems: string[] };
  /**
   * Draws the schematic of a SPICE deck: a .cir file of the project or its text, first line the title. Every element becomes a symbol with its reference, value and simulation model, every node a net (node 0 is GND), and models, subcircuits, parameters and analysis commands become text that the simulator reads. A name without a number gets one (renamed); left_out holds lines that KiCad's simulator does not take from a schematic. Use it with create: true, then compare kelvin.sim.run() with kelvin.sim.run({netlist}).
   * Example: return kelvin.sim.schematic("amp.cir")
   */
  schematic(deck: string): { parts: number; nets: string[]; directives: string[]; renamed?: Record<string, string>; left_out?: string[]; warnings?: any[] };
}

declare namespace kelvin {
  /**
   * Millimetres to whole nanometres, rounded. Throws KelvinError unless given a finite number, and when the result is beyond ±2147483647 nm.
   * Example: return kelvin.mm(1.27)
   */
  function mm(millimetres: number): number;
  /**
   * Thousandths of an inch to whole nanometres, rounded. Throws KelvinError unless given a finite number, and when the result is beyond ±2147483647 nm.
   * Example: return kelvin.mil(50)
   */
  function mil(mils: number): number;
  /**
   * Nanometres to millimetres, not rounded. Throws KelvinError unless given a whole number; round a computed length first.
   * Example: return kelvin.toMm(kelvin.footprint("R1").x)
   */
  function toMm(nanometres: number): number;
  /**
   * Nanometres to thousandths of an inch, not rounded. Throws KelvinError unless given a whole number; round a computed length first.
   * Example: return kelvin.toMil(1270000)
   */
  function toMil(nanometres: number): number;

  /**
   * The design in brief: board size (mm), copper layers, counts of parts, nets, tracks, vias, unrouted connections, DRC and ERC state, sheets. With of, one part, pad, net or symbol in detail.
   * Without of, the whole design; a document the run may not read is left out. Positions (x, y, box_mm) are in mm, unlike kelvin.pads and kelvin.footprints.
   * Example: return kelvin.summary()
   * Example: return kelvin.summary("R1")
   */
  function summary(of?: string): { project?: string; revision?: number; unsaved?: string[]; board?: { file: string; size_mm: [number, number] | null; outline_mm: [number, number, number, number] | null; thickness_mm: number; copper: string[]; parts: number; nets: number; tracks: number; vias: number; zones: number; unrouted: number; [field: string]: any }; schematic?: { symbols: number; sheets: { page: string; path: string; symbols: number }[]; [field: string]: any }; load_errors?: string[]; kind?: "part" | "pad" | "net" | "symbol" | "item"; id?: string; x?: number; y?: number; [field: string]: any };

  /**
   * Review a design in one call. Live board DRC with all track errors, parity when both documents are readable, ERC, board and schematic counts, heuristic review and unchecked areas. Use refill:true to recheck board pours on a copy with live project settings. Return the object directly for a summary and snapshot. In scripts read the same counts on inspect().drc or .erc, and grouped markers under .details.
   * To run a subset, pass checks:["erc"] or checks:["drc","review"]. Only drc supports refill. An overflow flag means the count is a lower bound. For ignored rule names select "/ignored_rules/drc" or "/ignored_rules/erc" when the corresponding count appears.
   * layout:true adds placement in mm and board net assignments by pad, independent of routing. Read layout.columns for parts_mm and [net,...pads] for board_nets. Tables appear only if they fit. Select /layout/parts (up to 64) and /layout/pads (up to 192) for IDs, coordinates and unassigned pads. parts_more or pads_more counts remaining rows. Page with find from the number shown.
   * The default summary can also show ignored_rules by check, extra parity_examples and drc.related. Each related row groups different rules citing the same item id. An omission means the examples did not fit or did not apply. Use details for all reported markers.
   * rules focuses the summary on those DRC and ERC groups, with affected nets and references for board examples. other_groups counts hidden groups. Totals and the retained rule list cover all groups.
   * per_rule (1 to 199) caps each marker list. omitted counts the rest. When more is present, read the remaining rows at "/more/drc/<rule>" or "/more/erc/<rule>". Counts stay unchanged. samples limits example groups per check (default 6). Larger requests run with samples capped at 20 and per_rule at 199. Read limits for the applied values. For one example per rule, use do {job:"r1",select:"/drc/rules"} with the returned result_id, omitting code. Use "/drc/parity" and "/drc/unconnected" for compact rows. For full markers select "/drc/<rule>", "/erc/<rule>", "/review/findings" or "/summary". Pass review.next_from to kelvin.review({from: offset}) or inspect({checks:["review"],from: offset}) to continue after the last example shown.
   * Add "routing" to checks for track lengths by layer, via and arc counts, longest nets and examples of straight segments off the 45° grid or shorter than their width. These observations are not DRC errors. Lengths include arcs and exclude via depth. Read details.routing.by_net for all routed nets. width_mm is [min,max] across segments and arcs or null for vias alone.
   * Defaults: drc, erc and review, refill false, samples 6, from 0, per_rule without a cap.
   * Example: return kelvin.inspect()
   */
  function inspect(options?: {layout?: boolean; rules?: string[]; from?: number; checks?: ("drc" | "erc" | "review" | "routing")[]; samples?: number; per_rule?: number; refill?: boolean}): {layout?: InspectionLayout | "no readable board"; revision: number; ignored_rules?: {drc?: string[]; erc?: string[]}; limits?: {samples: number; per_rule?: number}; routing?: RoutingSummary & {longest: RoutedNet[]} | "no readable board"; drc?: InspectionCheck | "no readable board"; erc?: InspectionCheck | "no readable schematic"; summary: {revision: number; [field: string]: any}; details: {summary: ReturnType<typeof summary>; layout?: InspectionLayoutDetails | "no readable board"; routing?: RoutingSummary & {by_net: RoutedNet[]}; more?: Record<string,Record<string,unknown[]>>; ignored_rules?: {drc?: string[]; erc?: string[]}; zone_fill?: Report["zone_fill"]; drc?: InspectionGroups; erc?: InspectionGroups; review?: ReturnType<typeof review>}};

  /**
   * Return only a summary in do and keep up to 1 MiB of details for later. Use do {snapshot:"r1",code:"return params.snapshot.items.length"} to process the details or {job:"r1",select:"/items/0"} to read a field. The snapshot stays unchanged after edits. Only the last eight results in the current project are kept.
   * Example: const items = kelvin.find({kind: "part"}); return kelvin.brief(items.length, {items})
   */
  function brief(summary: unknown, details: unknown): {summary: unknown; details: unknown};

  /**
   * One item by id, #handle or name ("R1"), or one row per entry of a list.
   * A list gives one result per entry. A board part, pad, track, via, zone or shape is a row in mm like kelvin.find; any other item has properties_nm, in nanometres.
   * Example: return kelvin.item("R1")
   */
  function item(id: string): { id: string; kind?: string; properties_nm?: Record<string, any>; [field: string]: any };
  function item(id: string[]): { id: string; kind?: string; properties_nm?: Record<string, any>; [field: string]: any }[];
  function item(id: string | string[]): { id: string; kind?: string; properties_nm?: Record<string, any>; [field: string]: any } | { id: string; kind?: string; properties_nm?: Record<string, any>; [field: string]: any }[];

  /**
   * Parts, symbols, power symbols, pads, nets, tracks, vias, zones, shapes, pins, labels, sheets or fields that match every filter, nearest first with near.
   * The result is an array of rows that also carries matches, showing and the plural of the kind.
   * Globs in ref, value, net, name and text (R*, U1?, /USB*). Returns every match unless limit is given.
   * Pins take ref, net, name, near and box; labels net, near and box; sheets none; fields ref, text and field. Use kind "text" for board text and text boxes by layer or text glob, excluding footprint and schematic fields.
   * Defaults: kind "part", all matches, from 0, radius 5 with near, and a few fields per kind (fields: ["*"] gives all). Positions, sizes, box and radius are in mm.
   * For kind "field", request fields:["on","field","id","part_id"]. On the board, id now targets the label itself. Scripts that used it to move or query the footprint must use part_id instead.
   * Standalone text has no part_id. Schematic fields keep the symbol id. Pass the whole row to kelvin.patch to edit a schematic field.
   * find({kind:"hole"}) lists pad and via drills in mm. x and y are drill centres. Slots have drill width, length and two end centres. Use fields:["*"] for ids, plating and layer span. A ref filter omits vias.
   * find("graphic","Edge.Cuts") gives board shapes. Open paths have optional ends [x1,y1,x2,y2]. On Edge.Cuts, loose lists unpaired ends within the 0.01 mm joining tolerance and gap gives the nearest other end's distance in mm. Footprint graphics are excluded.
   * Zones filter by net, layer, near and box; shapes by layer, near and box; symbols and power by ref, value, near and box. Use find("power","GND") for supply symbols with sheet, position and id. A second string selects a net for zone, label or net and a reference for track or via. A UUID or #handle as the first argument returns that one item, as kelvin.item does.
   * Pin searches skip power symbols unless ref starts with #. Use {kind:"pin", ref:"#*"} to see power pins with their nets.
   * Example: return kelvin.find({kind: "part", ref: "R*"})
   */
  function find(query?: string | { document?: string; id?: string | string[]; kind?: "part" | "symbol" | "power" | "pad" | "hole" | "net" | "track" | "via" | "zone" | "shape" | "graphic" | "pin" | "label" | "sheet" | "sheet_pin" | "field" | "text" | "wire" | "junction" | "group" | "keepout"; ref?: string | string[]; value?: string | string[]; net?: string | string[]; name?: string; text?: string; field?: string; layer?: string; near?: Place; radius?: number; box?: [number, number, number, number]; fields?: string[] | string | boolean; from?: number; limit?: number }, second?: string | Record<string, any>): Row[] & { matches: number; next_from?: number; showing?: string; parts?: Row[]; symbols?: Row[]; powers?: Row[]; pads?: Row[]; holes?: Row[]; nets?: Row[]; tracks?: Row[]; vias?: Row[]; zones?: Row[]; shapes?: Row[]; pins?: Row[]; labels?: Row[]; sheets?: Row[]; wires?: Row[]; texts?: Row[]; fields?: Row[] };

  /**
   * Everything within radius mm (default 5) of a place, grouped by kind, nearest first.
   * Parts, pads, tracks, vias and zones. radius defaults to 5 mm; limit is per kind (default all).
   * Example: return kelvin.near("R1", {radius: 3})
   */
  function near(place: Place, options?: { radius?: number; limit?: number }): { near: Place; radius_mm: number; matches: number; parts: Row[]; pads: Row[]; tracks: Row[]; vias: Row[]; zones: Row[]; [showing: string]: any };

  /**
   * Documents with item counts per kind.
   * Example: return kelvin.documents()
   */
  function documents(): { document: string; kind: string; items: number; counts: Record<string, number>; modified: boolean }[];

  /**
   * Items of the board (the default; of the schematic when there is no board or kind is a schematic kind), of "schematic" (all sheets) or of one named document. kind defaults to all. x, y and box are whole nanometres (unlike kelvin.find); box [x1, y1, x2, y2] keeps the items whose position is inside.
   * Example: return kelvin.items({kind: "via"})
   */
  function items(filter?: { document?: string; kind?: string; box?: [number, number, number, number] }): Item[];

  /**
   * Footprints of the board, all by default. x and y are in nanometres. refs is "R1", "R1,R2", "C*" or a list; an exact reference that does not exist throws.
   * Example: return kelvin.footprints("R*")
   */
  function footprints(refs?: string | string[]): Footprint[];

  /**
   * The one footprint with this reference, x and y in nanometres. Throws unless exactly one matches.
   * Example: return kelvin.footprint("R1")
   */
  function footprint(reference: string): Footprint;

  /**
   * Symbols of the schematic once per sheet instance, all by default. x and y are in nanometres. refs takes the forms of kelvin.footprints.
   * Example: return kelvin.symbols("R*")
   */
  function symbols(refs?: string | string[]): SchSymbol[];

  /**
   * The nets of the board with code, name, effective net class and pad count. No coordinates; empty without a board.
   * Example: return kelvin.nets()
   */
  function nets(): Net[];

  /**
   * Trace the nets touching any requested part. Each net appears once with all its endpoints. ref and net accept a glob or a list of globs. Unassigned pins are omitted.
   * Schematic returns symbol pins, board returns footprint pads. Compare documents with drc({parity:true}).
   * source defaults to "schematic", or to "board" when no schematic is open. Omit ref and net for the whole design. A positive max_ends caps each net, puts requested endpoints first when capped and reports how many were omitted in more.
   * Example: return kelvin.connections({ref: ["U1","J*"], max_ends: 8})
   */
  function connections(options?: {source?: "schematic" | "board"; ref?: string | string[]; net?: string | string[]; max_ends?: number}): {net: string; ends: string[]; more?: number}[];

  /**
   * The pads of footprints, with their position, net and copper layers. tracks counts the track ends and vias on the pad.
   * refs takes the forms of kelvin.footprints (default all). x and y are in nanometres; kelvin.find({kind: "pad"}) gives millimetres.
   * Example: return kelvin.pads("R1")
   */
  function pads(refs?: string | string[]): { id: string; reference: string; number: string; net: string; x: number; y: number; layers: string[]; tracks: number }[];

  /**
   * The enabled layers of the board and the active one. Without a board only layers, empty.
   * Example: return kelvin.layers()
   */
  function layers(): { active: number; copper_layers: number; layers: { id: number; name: string; user_name: string; copper: boolean; power: boolean; visible: boolean }[]; high_contrast_mode?: number; visible_items?: string[]; opacity?: any };

  /**
   * The properties of one item by name, as the properties panel names them, such as "Position X", "Orientation", "Net", "Diameter".
   * Lengths and positions are in nanometres, angles in degrees, a choice is its name.
   * Example: return kelvin.properties("R1")
   */
  function properties(id: string): Record<string, any>;

  /**
   * Runs the whole DRC of the board; slow on a large board. kelvin.drc.local checks a region, much faster.
   * Each violation.at is the marker position in mm. errors_overflowed or warnings_overflowed means the respective count is a lower bound. ignored_rules lists disabled checks.
   * An MCP do that edits already replies with what got worse or better; call this for totals and earlier errors. kelvin.drc() compares the open schematic and lists every track error, as the check of an edit does. With options, set parity and all_track_errors yourself. With refill:true check zone_fill.complete. Footprint pours use existing fills.
   * Agent edits refill affected pours before this read. refill:false reads existing fills. refill:true checks a copy with all board pours refilled. Defaults: parity and all_track_errors false, severities ["error", "warning"]. units only sets the units in item texts (default "mm"); at and item coordinates are mm.
   * Example: return kelvin.drc()
   */
  function drc(options?: { parity?: boolean; all_track_errors?: boolean; parts?: string[]; refill?: boolean; units?: "mm" | "mils" | "in"; severities?: ("error" | "warning" | "exclusion")[] }): Report;
  namespace drc {
    /**
     * DRC of one area: box [x1, y1, x2, y2] in mm, the area around near, or the items of parts. Groups violations by rule, positions in mm.
     * Defaults: the whole board when no area is named, radius 5 mm with near, per_rule without a cap, from 0. unread or not_checked means that part was not checked.
     * Example: return kelvin.drc.local({near: "R1", radius: 3})
     */
    function local(area: { box?: [number, number, number, number]; near?: Place; radius?: number; parts?: string[]; per_rule?: number; from?: number }): { check: string; scope: string; coverage?: Report["coverage"]; revision: number; errors: number; warnings: number; rules_changed?: string[]; not_checked?: string; library_checks?: string; unread?: string; took_ms: number; next_from?: number; rules: { rule: string; severity: string; count: number; capped?: true; hint: string; violations: { n: number; x: number; y: number; sheet?: string; items: string; ids?: string; uuids?: string[]; detail: string }[] }[] };
  }

  /**
   * Edge-to-edge distance in mm between two things, as a DRC clearance would print it: a part (its pads), pad ("U1.3"),
   * net, track or via id, a zone, "C2:courtyard", "outline", or a point [x, y] in mm. gap_mm is negative when
   * they overlap; rule_mm is the clearance the DRC would apply on the layer of the closest pair (none on one
   * net), margin_mm is gap minus rule, and from and to are the two nearest points in mm.
   * Two pads of one net also give route: the length of the copper path between their centres, its vias and its layers; gap_mm is null when the pads share no layer.
   * layer defaults to whichever layer gives the closest pair. rule_mm and margin_mm are absent where no clearance applies.
   * Example: return kelvin.measure("R1", "outline")
   */
  function measure(a: Place, b: Place, options?: { layer?: string }): { gap_mm: number | null; layer?: string; a: { id?: string; text: string }; b: { id?: string; text: string }; from: [number, number]; to: [number, number]; rule_mm?: number; margin_mm?: number; note?: string; route?: { length_mm: number; vias: number; layers: string[] } };
  namespace measure {
    /**
     * The narrowest track width of a net in mm, and the narrowest via annulus where it changes layer. zones: "not measured" when the net has a pour.
     * layer defaults to all copper layers. at is in mm.
     * Example: return kelvin.measure.neck("GND")
     */
    function neck(net: string, options?: { layer?: string }): { neck_mm: number; at: [number, number]; layer: string; item: { id: string; text: string }; vias: number; track_mm: { min: number; max: number }; length_mm: number; zones?: string };
    /**
     * The fraction of a box (mm) or of a zone outline covered by filled copper of a net on a layer. A stale fill says fill: "stale" instead of a number.
     * Give box or zone, one of the two. net defaults to the net of the zone, or every net's zone fill in the box.
     * Example: return kelvin.measure.coverage({net: "GND", layer: "F.Cu", box: [100, 100, 130, 145]})
     */
    function coverage(options: { net?: string; layer: string; box?: [number, number, number, number]; zone?: string }): { coverage?: number; area_mm2?: number; covered_mm2?: number; islands?: number; largest_hole_mm2?: number; at_hole?: [number, number]; fill?: string; note?: string };
  }

  /**
   * Runs the whole ERC of the schematic.
   * Defaults: severities ["error", "warning"], units "mm" (in item texts), show_all_errors false. at is in mm.
   * Example: return kelvin.erc()
   */
  function erc(options?: { parts?: string[]; severities?: ("error" | "warning" | "exclusion")[]; units?: "mm" | "mils" | "in"; show_all_errors?: boolean }): Report;

  /**
   * The design rules of the open project in mm: board minima, net classes with the nets in each, the patterns that assign them,
   * the copper layer count, the stackup, the custom rules file and count, and the severities that differ from the defaults.
   * The command constraints.set takes each min_..._mm value back under the same name, in mm; its other names are in nm.
   * With a list, the same as kelvin.spacing: writes custom design rules for nets.
   * Example: return kelvin.rules()
   */
  function rules(): { min_track_mm: number; min_clearance_mm: number; min_via_diameter_mm: number; min_via_drill_mm: number; min_annular_mm: number; min_hole_to_hole_mm: number; min_copper_edge_mm: number; min_silk_clearance_mm: number; classes: { name: string; track_mm: number; clearance_mm: number; via_mm: number; via_drill_mm: number; nets: number; diff_width_mm?: number; diff_gap_mm?: number }[]; patterns: { pattern: string; class: string }[]; patterns_more?: number; classes_more?: number; layers: number; stackup: { layer: string; type: string; thickness_mm: number }[]; custom_rules: { file: string; rules: number } | "none"; severities_changed: string[] };
  function rules(wanted: KelvinNetRule[], options?: { refill?: boolean }): ReturnType<typeof kelvin.spacing>;

  /**
   * Without arguments, read the current constraints, enabled layers, board title, stackup, net classes and text variables.
   * A name or list reads selected pages. Extra pages from kelvin.query("setup",{}).pages retain their query format. An object patches the six editable pages atomically.
   * title_block: keys of board.set_title_block; "" clears. board_stackup: {copper_mm: [0.035, 0.035], dielectric_mm: [1.53]} front to back, one fewer dielectric than copper layers, or arguments of board_stackup.set. text_variables: name to value; null removes.
   * Read enabled layer IDs with setup(["board_layers"]). Add technical layers with setup({board_layers:{enable:["B.SilkS","F.Mask"]}}). This only enables layers. Change the copper count in board_stackup.
   * Or choose board_stackup: {preset: "jlcpcb-4-7628"} and impedance_targets: [{netclass: "Bus", ohms: 50}]. A differential target takes type: "differential" and gap in nm. Check impedance_report.warnings for assumed planes and explicit widths.
   * net_classes: classes are matched by name, a new name adds a class, null unsets a value, mm() or the _mm names of kelvin.rules() give lengths;
   * patterns replace the assignments of the patterns given. With replace: true Default and the patterns stay unless you list them; give the full pattern list to reassign nets. Omitted fields on retained classes stay unchanged.
   * To replace all variables use text_variables: {replace: true, variables: {REV: "B"}}.
   * Example: return kelvin.setup({title_block: {revision: "B"}, net_classes: {classes: [{name: "Power", track_mm: 0.5}], patterns: [{pattern: "+5V", netclass: "Power"}]}})
   * For constraint minima, pass constraints as constraints.set arguments. Reads use nm. Without a list or patch, omit board_layers and constraints.
   * Example: return kelvin.setup(["title_block", "text_variables"])
   */
  function setup(patch?: KelvinSetupName | readonly KelvinSetupName[] | { constraints?: Record<string,number | boolean>; board_layers?: {enable:string[]}; title_block?: object; board_stackup?: {preset?: string; copper_layers?: number; impedance_controlled?: boolean; copper_mm?: number[]; dielectric_mm?: number[]; items?: object[]}; impedance_targets?: {netclass: string; ohms: number; type?: "single" | "differential"; gap?: number}[]; net_classes?: { replace?: boolean; classes?: object[]; patterns?: "keep" | { pattern: string; netclass: string | null }[] }; text_variables?: Record<string, string | null> | { replace: true; variables: Record<string, string> } }): KelvinSetupReads & { constraints?: Record<string,number | boolean>; board_layers?: {enable:string[]}; impedance_report?: {planes: string[]; targets: {netclass: string; profile: string; widths_mm: Record<string, number>; gap_mm?: number; kept_own_width_mm?: number}[]; warnings: string[]}; title_block?: Record<string, string>; board_stackup?: { copper_layers: number; impedance_controlled: boolean; items: object[] }; net_classes?: { classes: object[]; patterns: { pattern: string; netclass: string }[] }; text_variables?: Record<string, string> };

  /**
   * Custom design rules (the .kicad_dru file) that named nets must hold from now on: a distance to other nets, no vias, allowed layers, distance to the board edge, track width. Each is written to the project's rules file, so that every later check and the router hold it, counted on the board of now, and tried with trial copper that is taken away again (tested).
   * between takes two nets, or two lists of nets, with mm; * matches any text and covers nets that come later; !name leaves nets out, so ["MAINS_*", "!MAINS_*"] is mains against everything else, and the same group twice is its nets against each other. creepage: true measures along the board surface, around slots. Where two distances meet, the larger one counts, except when the smaller one is for nets inside the larger rule's groups.
   * nets takes one or more of width_mm, via_mm, drill_mm, edge_mm (board edge), length_mm, each the least value or [least, most], vias (false, or the most a net may have) and layers (the copper layers these nets may use); several in one row become rules named "<name> <key>".
   * Calling it again with the same name replaces that rule. A board that breaks a new rule can be saved: the reply counts what breaks it and says what to move or reroute. Pours are filled again to follow the rules; {refill: false} as second argument leaves all copper as it is. smallest_mm compares copper on one layer.
   * Example: return kelvin.rules([{name: "isolation", between: [["GND", "+5V"], ["HV*", "MOTOR"]], mm: 6.4}, {name: "mains to the rest", between: ["MAINS_*", "!MAINS_*"], mm: 6}, {name: "mains", nets: ["MAINS_*"], vias: false, layers: ["F.Cu", "B.Cu"], edge_mm: 5, width_mm: 1.5}])
   */
  function spacing(rules: KelvinNetRule[], options?: { refill?: boolean }): { rules: { name: string; mm?: number; width_mm?: KelvinLimit; via_mm?: KelvinLimit; drill_mm?: KelvinLimit; edge_mm?: KelvinLimit; length_mm?: KelvinLimit; vias?: number; layers?: string[]; ok: boolean; violations: number; nets: string | string[]; new_nets?: string; smallest_mm?: number; between?: string; at?: [number, number]; tested?: string; untested?: string }[]; parts_too_close?: string[]; next?: string };

  /**
   * The design review: a rubric of what was checked, what was not and what does not apply, then findings with stable ids, evidence and a fix sentence.
   * Pass next_from as from for the next page. Omit limit for a short page or request 1 to 64 findings to filter in a script. left_undone counts the rest. A finding draws with render {finding: id}.
   * Defaults: every check, the whole board, from 0, a short page. box and at_mm are in mm.
   * Example: return kelvin.review({checks: ["power", "decoupling"]})
   */
  function review(options?: { box?: [number, number, number, number]; checks?: string[]; from?: number; limit?: number }): { rubric: { area: string; state: "checked" | "not checked" | "not applicable"; looked_at?: number; found?: number; not_judged?: number; why?: string }[]; findings: { id: string; n: number; check: string; severity: string; refs: string[]; nets: string[]; at_mm: [number, number]; what: string; evidence?: { measured: number; limit: number; unit: string }; fix: string }[]; total: number; left_undone: number; next_from?: number };

  namespace lib {
    /**
     * Makes a library symbol and its linked footprint together. register: true writes <library>.kicad_sym and <library>.pretty at once and adds them to the project's tables; with no project it writes them into this folder. An existing name is refused.
     * Pads: give each pin at_mm and size_mm (drill_mm makes it through-hole; [width, height] makes a slot), or give package with its dimensions in mm: connector rows, columns, pitch, body, pad, drill; dip pins, pitch, row_spacing, body, pad, drill; soic, sot and qfp pins, pitch, body, span, lead_length, lead_width; qfn the same without body; exposed_pad on soic, qfp and qfn; bga rows, columns, pitch, body, ball, depopulated; chip length, width, terminal. A size takes a number or [minimum, maximum]. pad sets the defaults for all pins; pads lists the pads apart from the pins; holes adds plain holes such as locating pegs.
     * A package numbers its pads from the top left, down and around; a connector across its rows, a BGA by its balls; the exposed pad comes last. Pin types: passive, input, output, bidirectional, tri_state, power_in, power_out, open_collector, open_emitter, no_connect; pin_type sets one for all. ~{NAME} draws a bar. side places a pin on the symbol.
     * body_mm [w, h] draws the body, courtyard_mm is the margin around body and pads (default 0.25), pin1_mark_mm puts a silkscreen dot. The reply lists the pads, body and courtyard as drawn and compares pins with pads. picture: true shows both.
     * paste on a pad sets its solder paste: {coverage: 60, windows: 6} is 60 % of the copper in at least 6 openings, for a ground pad; max_mm2 limits one opening. A no_connect pin is hidden on the symbol as in KiCad's libraries; visible: true shows it.
     * keepouts: areas inside the footprint that move with the part, such as an antenna area, in mm from its origin: [{name: "ANTENNA", box_mm: [-7.5, -10, 7.5, -5.5], layers: ["F.Cu", "B.Cu"]}]. Without layers, every copper layer; without forbids, no tracks, vias, pads or poured copper. They need register: true and library.
     * Defaults: reference "U", footprint_library and footprint_name follow library and name.
     * Example: return kelvin.lib.create({register: true, library: "Local", name: "Contact", reference: "J", body_mm: [4, 2], pins: [{number: 1, name: "SIG", type: "passive", side: "left", at_mm: [-1, 0], size_mm: [1, 1]}, {number: 2, name: "GND", type: "passive", side: "right", at_mm: [1, 0], size_mm: [1, 1]}]})
     */
    function create(spec: { library?: string; register?: boolean; brief?: boolean; picture?: boolean; body_mm?: [number, number]; courtyard_mm?: number; keepouts?: { name: string; box_mm?: [number, number, number, number]; circle_mm?: [number, number, number]; points_mm?: [number, number][]; layers?: string[]; forbids?: ("tracks" | "vias" | "pads" | "copperpour" | "footprints")[] }[]; symbol_file?: string; footprint_folder?: string; pin1_mark_mm?: [number,number]; package?: ({ type: "connector" | "dip" | "chip" | "soic" | "sot" | "qfp" | "qfn" | "bga"; kind?: never } | { kind: "connector" | "dip" | "chip" | "soic" | "sot" | "qfp" | "qfn" | "bga"; type?: never }) & { [dimension: string]: unknown }; pin_type?: string; name: string; reference?: string; description?: string; footprint_library?: string; footprint_name?: string; pad?: { size_mm?: [number,number]; drill_mm?: number | [number, number]; shape?: "rect" | "circle" | "oval" | "roundrect" }; pins: (string | { number?: string | number; name?: string; type?: string; side?: "left" | "right" | "top" | "bottom"; unit?: number; group?: string; visible?: boolean; at_mm?: [number,number]; size_mm?: [number,number]; drill_mm?: number | [number, number]; shape?: string; paste?: number | {coverage: number; windows?: number; max_mm2?: number} })[]; pads?: { number: string | number; at_mm: [number,number]; size_mm?: [number,number]; drill_mm?: number | [number, number]; shape?: string; paste?: number | {coverage: number; windows?: number; max_mm2?: number} }[]; holes?: { at_mm: [number,number]; drill_mm: number | [number, number] }[] }): { symbol: string; footprint: string; pins: number; picture?:string; pads?: number; outline?: string; courtyard_mm?: number; package?: string } | {symbol_id: string; footprint_id: string; verification: object; written: string[]; notes: string[]; library?: string; library_created?: boolean; symbol_file?: string; footprint_folder?: string; drawn?: string};

    /**
     * Library symbols or footprints that match text, best first, with total and hits (id, description, pins or pads, footprint).
     * Set library to an exact nickname to search only that library. Check unread when total is zero.
     * Defaults: kind "symbol", limit 5 (at most 10), from 0, every library. for names a symbol whose footprint filters narrow a footprint search.
     * Example: return kelvin.lib.find("usb c", {kind: "footprint"})
     */
    function find(text: string, options?: { kind?: "symbol" | "footprint"; limit?: number; from?: number; library?: string; for?: string }): { total: number; next_from?: number; unread?: string[]; unread_more?: number; note?: string; hits: { id: string; project?: boolean; footprint_missing?: boolean; description?: string; pins?: number; pads?: number; footprint?: string }[] };

    /**
     * Resolve one library part or a list of 1–32. Always returns an array in request order. Give symbol IDs, names, a stock pick, or {ref:"R1"} for the schematic's assigned library IDs. Choose among candidates explicitly. Stacked pins retain their bracketed numbers. Extra pads may be thermal contacts. numbers_match checks numbered copper pads only. Check dimensions, pin functions and orientation separately.
     * footprint_source identifies an override, pick, symbol default or schematic field. Pin and pad checks use library definitions. Keepout boxes are bounds in local footprint mm, before placement and rotation.
     * Pass {pins:["EN","65"]} to keep pins by number, full name or unique slash-separated segment. An empty list requests package checks only. pin_count counts all rows and unmatched lists missed keys. Pad checks always use all pins.
     * Missing footprints return up to five choices filtered by the symbol. Use {symbol, footprint_query} to narrow them. Choose one and pass footprint to check the pads. pins defaults to every pin. On a miss, see unmatched_closest, filters and the widened query.
     * Example: return kelvin.lib.resolve(["Device:R", {pick: "cap 100nF 0603"}])
     */
    function resolve(needs: KelvinLibraryNeed | KelvinLibraryNeed[], options?: {pins:string[]}): {pin_count?: number; unmatched?: string[]; unmatched_closest?: Record<string, string[]>; searched_as?: string; filters?: string[]; pads?: number; widened?: string; fit?: {candidates: string[]; total: number; filters: string[]; pads?: number}; need: string | object; status: "numbers_match" | "mismatch" | "choose" | "needs_footprint" | "unchecked" | "error"; symbol?: string; footprint?: string; value?: string; pins?: {number: string; name: string; kind: string; unit?: number}[]; missing_pads?: string[]; extra_pads?: string[]; courtyard_mm?: [number,number]; footprint_source?: "request" | "pick" | "symbol" | "schematic"; notes?: string[]; keepouts?: {layers: string[]; box_mm: [number, number, number, number]; forbids: string[]}[]; keepouts_more?: number; guide_lines?: {layer: string; start_mm: [number,number]; end_mm: [number,number]}[]; guide_lines_more?: number; candidates?: string[]; total?: number; unread?: string[]; note?: string; error?: string; hint?: string}[];

    /**
     * One library symbol: description, keywords, datasheet, default footprint, units, pins (n, name, kind, unit, side) capped at 60 with pins_more, and size in mm.
     * pins is a pattern over pin names and numbers, alternatives separated by |.
     * x_mm, y_mm is the connection end of a pin and length_mm its length, in library file coordinates (y up): a symbol at (X, Y) on a sheet, not rotated or mirrored, has that end at (X + x_mm, Y - y_mm). pins defaults to all.
     * Example: return kelvin.lib.symbol("Device:R")
     * Example: return kelvin.lib.symbol("RF_Module:ESP32-S3-MINI-1", {pins: "EN|IO*|3V3"})
     */
    function symbol(id: string, options?: { pins?: string }): { id: string; project?: boolean; description?: string; keywords?: string; datasheet?: string; footprint?: string; footprint_missing?: boolean; units: number; unit_names?: string[]; pins: { n: string; name: string; kind: string; unit: number; side: string; x_mm: number; y_mm: number; length_mm: number; readonly at_mm: [number, number] }[]; pins_more?: number; w_mm: number; h_mm: number };

    /**
     * One library footprint: description, pads collapsed by number and size (at most 40 rows, pads_more past them), size and courtyard in mm, up to 3 user notes and 3D models with presence.
     * Pad x, y, w, h and drill are in mm. guide_lines gives up to four straight segments on the drawings and comments layers in local mm. Check notes for their meaning.
     * Example: return kelvin.lib.footprint("Capacitor_SMD:C_0603_1608Metric")
     */
    function footprint(id: string): { id: string; project?: boolean; description?: string; pads: { n: string; kind: string; shape: string; x: number; y: number; w: number; h: number; drill?: number; count?: number }[]; pads_more?: number; size_mm: [number, number]; courtyard_mm: [number, number]; keepouts?: {layers: string[]; box_mm: [number, number, number, number]; forbids: string[]}[]; keepouts_more?: number; guide_lines?: {layer: string; start_mm: [number,number]; end_mm: [number,number]}[]; guide_lines_more?: number; notes?: string[]; models?: { name: string; present: boolean }[] };

    /**
     * The stock symbol and footprint for a need such as "cap 100nF 0603", with its value, whether the footprint has a 3D model, and a note.
     * alternatives names up to 3 other choices with why each lost; absent when there is none.
     * Example: return kelvin.lib.pick("cap 100nF 0603")
     */
    function pick(need: string): { symbol: string; footprint: string; value: string; model: boolean; note: string; alternatives?: { symbol: string; footprint: string; reason: string }[] };

    /**
     * List visible libraries. Use counts:false for fast discovery without opening catalogs. Otherwise each row has count or an unread reason.
     * match filters nicknames before paging. Pass next_from as from for the next page. limit is 1 to 40.
     * Defaults: every name and both kinds, counts true, from 0, limit 40. A string is match.
     * Example: return kelvin.lib.libraries({match: "device", counts: false})
     */
    function libraries(options?: string | { match?: string; kind?: "symbol" | "footprint"; counts?: boolean; from?: number; limit?: number }): { libraries: { name: string; kind: string; count?: number; unread?: string }[]; note?: string; more?: number; next_from?: number };
  }

  /**
   * Runs engine commands in order as part of this run. Later reads see the changes.
   * If one call of the list fails, none of the list applies and a KelvinError is thrown.
   * With preview the diff is returned and nothing changes.
   * apply("item.move", {ids: [id], dx: mm(1)}) is short for one call.
   * Hide a label and keep its text: kelvin.apply("board.patch_fields", {changes: [{footprint: "pcb:R1", field: "Reference", shown: false}]})
   * Route two nets with a time budget: kelvin.apply("board.autoroute", {nets: ["/SDA", "/SCL"], max_seconds: 60})
   * Arguments are read as in the edit tool: ids or names (U1, U1.3, id:<uuid>), lengths as whole nanometres or with a unit ("10mil").
   * board.route takes pad names for from and to: {from: "R4.1", to: "U7.3"}.
   * board.add_track also takes net, checked against the net at its start.
   * board.route also takes waypoints [[x,y],...] in nm, laid as straight segments with no router.
   * symbol.assign_footprints also takes assignments as a map {"R1": "Lib:Name"}.
   * preview defaults to false, args to {}. touched is [x1, y1, x2, y2] in mm.
   * Example: return kelvin.apply("item.move", {ids: ["R1"], dx: mm(1)}, {preview: true})
   */
  function apply<K extends keyof KelvinCommandArgs | KelvinAnyName>(command: KelvinCommandName<K>, ...args: KelvinCommandRest<K>): Applied;
  function apply(calls: KelvinScriptCall | KelvinScriptCall[], options?: { preview?: boolean }): Applied;
  function apply<K extends string>(calls: KelvinDynamicCall<K> | KelvinDynamicCall<K>[], options?: { preview?: boolean }): Applied;

  /**
   * Changes anything that find returns, many items in one step with one undo, by the field names find returned; null removes. Name each by its row, id, ref ("R1", "R*", ["R1","R2"]), pad ("U1.3", or "Library:Name pad 3"), or a map from id to change. Rows are also assignable: row.x = 12.
   * Kinds: part, symbol, power, pad, pin (net), track, via, zone, shape, text, label, sheet, sheet_pin, field, wire, junction, hole, group, net (name); in a library part (find({kind, document: "Library:Name"})): pad, pin, shape, text, field, zone. A computed field (length, area) says what to set instead.
   * Nothing is applied unless every patch is valid: one KelvinError names every problem and the field that would be right.
   * Example: return kelvin.patch(kelvin.find({kind: "text", text: "REV*"}), {layer: "B.Silkscreen"})
   * Example: return kelvin.patch("Device:R pad 1", {w: 1.6})
   * A ref sets the symbol and the footprint that carry it, so the board agrees with the sheet and nothing else changes. With a footprint on the board, pos and angle move the footprint, not the symbol, and its tracks are routed again (reroute: false leaves them); name the symbol by id to move it. A footprint also takes layer (F.Cu or B.Cu), locked and label, its printed reference: false hides it, {pos: [x, y], size, angle, layer, shown} moves or resizes it, field: "Value" names another field; a track width, layer, net, locked; a via width, net, locked, pos; a zone net, layer, locked; a pad net, pos, angle, with its tracks routed again; a board text, by id, takes text, pos, angle, size (letter height in mm), layer, locked.
   * A pad named as U1.3 takes size, a number or [width, height] in mm, and drill, a diameter or [width, height] of a slot: kelvin.patch("H1.1,H2.1", {size: 5, drill: 3.2}).
   * A pad row or id changes that one pad; "U1.3" changes every pad numbered 3 of U1, such as the parts of a thermal or shield pad. A net given to only some of them is warned about.
   * pins rewires a part on the schematic, the board follows and the changed nets are routed; without a schematic it rewires the pads. A net name connects the pin, null leaves it unconnected.
   * symbol: "Library:Name" swaps the part's symbol: each net follows the pin of the same name or function (output, +, -, supply), else of the same number. pins_moved and pins_gone say what moved and which nets have no pin now; a unit that the new symbol lacks is removed.
   * null removes a part from the schematic and the board, with the labels, wire stubs and tracks that then end nowhere: kelvin.patch({R9: null}). The reply lists as nets_renamed ({from, to, pins}) each named net that the remaining pins no longer carry.
   * Example: return kelvin.patch({J2: {pins: {1: "GND", 2: "+5V"}}})
   * Example: return kelvin.patch(["R1","R2","R3"].map(ref => ({ref, value: "4k7"})))
   * Example: return kelvin.patch("R1,R2", {fields: {MPN: "RC0603FR-0710KL"}, dnp: true})
   */
  function patch(edits: KelvinPatch | KelvinPatch[], options?: { preview?: boolean; reroute?: boolean }): { patched: number; names: string[]; pins_moved?: Record<string, string>; pins_gone?: Record<string, string>; symbols_moved_apart?: string[]; routes?: Record<string, unknown>; preview?: Applied; removed?: string[]; nets_renamed?: {from: string; to: string; pins: string[]}[] };
  function patch(ref: string | string[], change: Omit<KelvinPatch, "ref" | "id">, options?: { preview?: boolean; reroute?: boolean }): { patched: number; names: string[]; pins_moved?: Record<string, string>; pins_gone?: Record<string, string>; symbols_moved_apart?: string[]; routes?: Record<string, unknown>; preview?: Applied };
  function patch(target: object | object[] | string, change: Record<string, unknown> | null, options?: { document?: string }): { patched: number; names: string[]; removed?: string[]; nets_renamed?: {from: string; to: string; pins: string[]}[] };

  /**
   * Adds things that stand alone, one object or a list, checked together as one undo step, in mm: text {text, x, y, layer? (schematic without), size}, label {text, x, y, scope?: "local"|"global"|"hierarchical"}, shape {shape: "line"|"rect"|"circle"|"arc"|"poly", layer, x1, y1, x2, y2 or cx, cy, d or points}, zone and keepout {layer, points or x1..y2, net?, name?}, a zone also priority? (without it a zone drawn inside a zone of another net goes above that one), via {x, y, net?, size?, drill?}, track {layer, points or x1..y2, net?, width?} (laid as given; kelvin.layout.route finds a path itself), hole {x, y, drill}, part {ref, footprint, x, y, angle?, side?, value?, nets?: {"1": "GND"}} (on the board alone, with no symbol, for a jig, adapter or test board; net names stay exactly as given and new ones are made; not in the BOM until kelvin.patch sets in_bom), sheet {name, file, x, y, w, h}, wire {points or x1..y2}, junction {x, y}. On a schematic with several sheets give sheet: "/name". With document: "Library:Name": pad, text, shape (footprint) or pin (symbol).
   * Example: return kelvin.add({kind: "text", text: "3V3", x: 10, y: 12, layer: "F.Silkscreen", size: 1})
   */
  function add(items: Record<string, unknown> | Record<string, unknown>[]): { added: number; ids: string[] };

  /**
   * Every part of the design as a plain array, sheet and board together, in reference order. Give a reference pattern or an object of row values to narrow it.
   * Assign to a row to change the part everywhere: p.value = "10k", p.fields.MPN = "...", p.dnp = true, p.x = 20.
   * Example: for (const p of kelvin.parts({value: "10k"})) p.fields.MPN = "RC0603FR-0710KL"
   * Example: return kelvin.parts("U*").map(p => [p.ref, p.x, p.y])
   */
  const parts: KelvinParts;

  /**
   * The bill of materials: one row per part type, without parts that are not fitted or not in the BOM. Columns are Reference, Value, Footprint, Quantity and Symbol, or any field name. With path the rows are also written there.
   * Defaults: columns Reference, Value, Footprint, Quantity; group_by value and footprint; dnp false. variant gives the list of one build variant.
   * Example: return kelvin.bom({columns: ["Reference", "Value", "Quantity", "MPN"], path: "bom.csv"})
   */
  function bom(options?: string[] | { columns?: string[]; group_by?: string[]; dnp?: boolean; variant?: string; path?: string }): Record<string, string | number>[] | { file: string; lines: number; rows: Record<string, string | number>[] };

  /**
   * Build variants of the schematic: which parts are not fitted and which values differ, per variant. Missing variants are made. Parts are named by reference or pattern; each takes value, footprint, fields, dnp, in_bom, on_board, in_pos. The reply lists what each variant changes from the base design. With no argument it returns the variant names.
   * Example: return kelvin.variants({Lite: {"M1,Q1": {dnp: true}, R1: {value: "1k5", fields: {MPN: "RC0402FR-071K5L"}}}})
   * Example: return kelvin.bom({variant: "Lite", columns: ["Reference", "Value", "MPN", "Quantity"], path: "bom-lite.csv"})
   */
  function variants(): string[];
  function variants(changes: Record<string, Record<string, { value?: string; footprint?: string; fields?: Record<string, string>; dnp?: boolean; in_bom?: boolean; on_board?: boolean; in_pos?: boolean; in_sim?: boolean }>>): Record<string, Record<string, "not fitted" | Record<string, string | boolean>>>;

  /**
   * Repeats a circuit as more sheets in one call. source is a sheet by name, or a list of loose references on the root sheet, which first move to a new sheet (options.sheet names it, rails names supply nets besides GND and the usual +V names). copies is {Name: spec}, a list of names or a count.
   * Each copy is a sheet beside the original with the same pins, sharing its file unless a part differs: {D401: {value: "SS54"}} (value, footprint, fields, dnp) gives that copy a file of its own. refs is a number that starts a block of hundreds or a prefix; without it the next free block or numbers. pins connects each sheet pin to "REF:PIN" or a net name; unlisted pins are reported.
   * When every part of the original is on the board, each copy gets its placement and its own copper, at offset_mm per copy or [dx, dy] steps from options.offset_mm, else at a free spot. unrouted counts what still joins the copies to the rest. board: false leaves the board alone. Sheets that hold sheets are refused.
   * Example: return kelvin.repeat("Valve", {Seedlings: {refs: 200, pins: {DRIVE: "J1:5"}}, Misters: {pins: {DRIVE: "J1:6"}, D101: {value: "SS54"}}})
   * Example: return kelvin.repeat(["J2", "R1", "C1"], 7, {sheet: "Input1"})
   */
  function repeat(source: string | string[], copies: number | string[] | Record<string, { refs?: number | string; pins?: Record<string, string>; offset_mm?: [number, number]; [ref: string]: unknown }>, options?: { sheet?: string; rails?: string[]; offset_mm?: [number, number]; board?: boolean }): { source: string; copies: { sheet: string; file?: string; refs: string; pins?: Record<string, string>; unconnected_pins?: string[] }[]; made_sheet?: { pins: string[] }; board?: string; offsets_mm?: Record<string, [number, number]>; not_copied?: string[]; swapped_in_place?: string[]; outside_outline?: string[]; unrouted?: number; finish?: string; erc: { errors: number; warnings: number; first?: string[] } };

  /**
   * Rename nets, parts or both, on every sheet and the board in one call; all names change at once, so two can swap. A part keeps its place and tracks, every unit and board footprint follows, and a net keeps its tracks, zones and net class. An automatic net such as Net-(U1-CAP) gets a label with its new name. The reply gives the nets whose names changed, also those named after a renamed part (the first 8 of a long list), and the parts, or their count above 12.
   * Example: return kelvin.rename({SDA: "I2C_SDA", R14: "R1", R1: "R14"})
   */
  function rename(names: Record<string, string>): { parts?: Record<string, string> | number; nets?: Record<string, string>; nets_more?: number; kept_class?: Record<string, string> };

  /**
   * Compare the net of every pin and pad with a wanted list: a CSV file of the project with the columns ref, pin, net, rows [ref, pin, net], or an object. The reply names each pin on another net, each missing pin and each connected pin that the list leaves out.
   * fix: true puts the wrong pins on their nets, removes the tracks that would short and routes the changed nets again.
   * wiring("board", {fix: true}) makes the schematic follow the nets of the board and leaves the board as it is.
   * Symbols drawn on top of each other are moved apart. fix defaults to false.
   * Example: return kelvin.wiring("pins.csv", {fix: true})
   * Example: return kelvin.wiring({"U1.3": "SDA", "C4.1": "+5V"})
   */
  function wiring(want: string | [string, string | number, string | null][] | Record<string, any>[] | Record<string, any>, options?: { fix?: boolean }): { checked: number; wrong: { pin: string; has: string; want: string; on?: "board" | "schematic" }[]; missing?: string[]; unlisted?: string[] | string; symbols_moved_apart?: string[]; fixed?: ({ pin: string; has: string; want: string; on?: "board" | "schematic" } | { ref: string; field: string; has: string; want: string })[]; fields?: { ref: string; field: string; has: string; want: string }[]; routes?: Record<string, unknown> };

  /**
   * Draw a sheet the way an engineer does: signals run left to right, parts stand beside the pins they serve, supplies and grounds are power symbols, near pins are wired and far ones labelled. Every pin keeps its net; if one could not, nothing changes. With refs only those symbols move. sheet is left out on a design of one sheet. build already does this for the parts it adds. sections (whole sheet only) draws each titled group in its own frame and notes prints a numbered list; "auto" makes the groups. A section may be {at, wires} as in build, and look lists what to correct. For a title already on the sheet, at names only the parts that move, in the coordinates of the last schematic_at or at: all other parts and wires stay, and the moved parts are wired again.
   * Example: return kelvin.tidy_schematic({sections: {"3.3 V supply": {at: {C4: [30, 12], R2: [18, 20, 270]}}}})
   * Example: return kelvin.tidy_schematic()
   * Example: return kelvin.tidy_schematic({sheet: "/Power/", refs: ["U1", "C3", "C4"]})
   */
  function tidy_schematic(options?: { sheet?: string; refs?: string[]; sections?: "auto" | Record<string, string[] | { at: Record<string, [number, number] | [number, number, 0 | 90 | 180 | 270] | [number, number, 0 | 90 | 180 | 270, "x" | "y"]>; wires?: (string | [number, number])[][] }>; notes?: string[] }): { arranged: number; wires?: number; labels?: number; power_symbols?: number; paper?: string; left: string[]; sections?: string[]; look?: string[]; at?: Record<string, string>; no_sections?: string };

  /**
   * Write a data file in the project folder: text as given, a list of rows as CSV or TSV by the name, anything else as JSON. Folders are made. The text of a .kicad_sym library or of a .kicad_mod footprint in a .pretty folder is checked and written as KiCad writes it, and the reply lists its pins or pads. Boards and schematics are refused.
   * Example: return kelvin.write("answer.json", {tracks: kelvin.find("track").length})
   * Example: return kelvin.write("out/nets.csv", kelvin.find("net"))
   */
  function write(path: string, data: unknown): { file: string; lines: number; replaced?: true };

  /**
   * Read a text file of the project folder, up to 4 MB, or the text of a PDF as kelvin.datasheet gives it.
   * Example: return JSON.parse(kelvin.read("limits.json"))
   */
  function read(path: string): string;

  /**
   * The rows of a CSV or TSV file of the project folder as objects by column name; every cell is text. The separator (comma, semicolon or tab) and quotes are read from the file.
   * Example: return kelvin.csv("stock.csv").filter(row => Number(row.stock) >= 210)
   */
  function csv(path: string): Record<string, string>[];

  /**
   * The number that a component value means: "4k7" 4700, "6,8uF" 0.0000068, "2R2" 2.2, "1Meg" 1000000. null when the text starts with no number.
   * Example: return kelvin.parts("R*").filter(part => kelvin.value(part.value) > 1e5).map(part => part.ref)
   */
  function value(text: string | number): number | null;

  /**
   * The files of the project folder, or of one folder in it, up to 200. Hidden files are left out.
   * Example: return kelvin.files()
   */
  function files(path?: string): string[];

  /**
   * What changed between two versions, as short lines: parts, pads, nets, copper per net, zones, outline, drills, texts, stackup, rules. A shift or turn of the whole drawing is said once and removed. A version is a file or folder of the project, or a commit, branch or tag; without to, from is compared with the open design, unsaved edits included; without any version the saved files are, or with nothing unsaved the same as "opened". "opened" compares with the files as this session found them, so it shows all that the session changed, saves included; no copy of the originals is needed. A .kicad_sch against a .kicad_pcb checks board against schematic. {detail: true} lists every item instead, in changes[].
   * Example: return kelvin.diff("rev-a/board.kicad_pcb", "rev-b/board.kicad_pcb")
   * Example: return kelvin.diff("opened")
   * Example: return kelvin.diff("HEAD~1", {detail: true}).board.changes
   */
  function diff(from?: string | { detail?: boolean }, to?: string | { detail?: boolean }, options?: { detail?: boolean }): Record<string, any>;

  /**
   * Voltage drop (IR drop): voltage lost in the copper, crowded copper and warm spots, solved on the board's real copper. power names where power comes in, with volts. The text says what was assumed; fields such as pins, vias, paths, worst and hottest hold the numbers.
   * heat defaults to false.
   * Example: return kelvin.xray({power: {J1: 12}, heat: true}).text
   */
  function xray(options?: { power?: Record<string, number | null> | string | string[]; heat?: boolean }): { text: string; readonly [field: string]: unknown };

  /**
   * Try 1–8 copper alternatives in order. Keep the first that passes refill, connectivity and DRC checks. Each takes 1–64 calls to board.add_track, board.add_via or item.delete on unlocked copper. preview keeps nothing. accepted is a zero-based index or null.
   * preview defaults to false.
   * Example: return kelvin.tryCopper({candidates: [[{command: "board.add_via", args: {at: [mm(10), mm(10)]}}]], preview: true})
   */
  function tryCopper(request: { candidates: { command: "board.add_track" | "board.add_via" | "item.delete"; args: object }[][]; preview?: boolean }): { accepted: number | null; applied: boolean; tried: { candidate: number; ok: boolean; reason?: string; [detail: string]: any }[]; diff?: Diff };

  /**
   * Place free silkscreen text. Give 1 to 8 layouts in preference order, each with 1 to 64 board.add_text arguments in nm. The first layout adding no DRC findings stays in the draft. Other layouts leave no edits. Checks use existing fills. accepted is zero-based or null.
   * preview defaults to false.
   * Or give labels, each with 1 to 8 positions_mm instead of at. Up to 8 labels, placed in order at the first clean position. No backtracking. Returns the chosen indices or blocked_label, zero-based. If any label fails, none stay.
   * Example: return kelvin.tryLabels({labels:[{text:"OUT",layer:"F.SilkS",positions_mm:[[10,5],[10,8]]}]})
   * Example: return kelvin.tryLabels({candidates:[10,12].map(y=>[{text:"IN",layer:"F.SilkS",at:[mm(5),mm(y)]}])})
   */
  function tryLabels<T extends LabelPlacement | LabelLayout>(request: T): T extends LabelPlacement ? {accepted:number[]|null; applied:boolean; blocked_label?:number; tried?:object[]} : {accepted:number|null; applied:boolean; tried:{candidate:number; ok:boolean; reason?:string; [detail:string]:unknown}[]; diff?:Diff};

  /**
   * Runs body; takes its changes back if it throws a KelvinError or returns false. For try-and-keep-if-valid loops.
   * Example: return kelvin.attempt(() => kelvin.apply("item.move", {ids: ["R1"], dx: mm(1)}))
   */
  function attempt<T>(body: () => T): { ok: true; value: T } | { ok: false; value?: T; error?: KelvinError };

  /**
   * Names this point. do {undo: "to:NAME"} takes back everything after it; changes(NAME) compares with it.
   * Example: kelvin.checkpoint("before"); return kelvin.changes("before")
   */
  function checkpoint(name: string): void;

  /**
   * The project's intent, kept in .kelvin/intent.toml beside the project (never in a KiCad file): fab target, power rails, critical and high-speed nets, locked parts, notes. open shows it when a session starts. With a patch, replaces the keys it names and writes the file; with none, reads it.
   * Example: return kelvin.intent({rails: ["+5V", "+3V3"], locked_parts: ["J1"]})
   */
  function intent(patch?: { fab?: string; rails?: string[]; critical_nets?: string[]; high_speed_nets?: string[]; locked_parts?: string[]; notes?: string }): { fab?: string; rails?: string[]; critical_nets?: string[]; high_speed_nets?: string[]; locked_parts?: string[]; notes?: string };

  /**
   * What differs from the saved files, or from a checkpoint: items added, removed and changed, at most 2.5 KB.
   * since defaults to "disk". Rows of a document are under "board" or "schematic".
   * Example: return kelvin.changes()
   */
  function changes(since?: "disk" | string): { compared: string; differences: number; summary?: string; documents?: { view: string; file: string; added: number; removed: number; moved: number; changed: number }[]; project?: string; [view: string]: any };

  /**
   * Runs one engine query by name, such as query("item", {id}) for the KiCad text of an item. For items, library.items and footprint.candidates, use limit and offset in rows. Pass next_offset back as offset with the same filters until it is absent.
   * args defaults to {}. query("setup") lists page names. kelvin.help(name).guide.returns gives the reply shape.
   * Example: return kelvin.query("board.statistics")
   */
  function query<K extends keyof KelvinQueryArgs | KelvinAnyName, P extends keyof KelvinSetupPages | KelvinAnyName = never>(name: KelvinQueryName<K>, ...args: KelvinQueryRest<K, P>): KelvinReply<K, P>;

  /**
   * Without words, the counts and the largest groups of the engine commands and queries.
   * Example: return kelvin.commands()
   */
  function commands(): { commands: number; queries: number; groups: string; hint: string };
  /**
   * Git merge conflicts of a schematic, board or project file. With file, lists each conflict: the part or item it sits in and the text of both sides. With take, "ours" or "theirs" for all or one entry per conflict in the order of the list, writes the resolved file after checking that it reads. An entry {text} puts other text there. The next call reads the file again.
   * Example: return kelvin.conflicts({file: "amp.kicad_sch", take: ["ours", "theirs", {text: '(property "Value" "47k"'}]})
   */
  function conflicts(file: string, options: { take: any }): any;
  function conflicts(options: string | { file: string; take?: "ours" | "theirs" | ("ours" | "theirs" | { text: string })[] }): { file: string; conflicts?: number | { in: string; ours: string; theirs: string }[]; ours?: string; theirs?: string; resolved?: number; next?: string };

  /**
   * The calls for a need in your own words, best first; the first three carry their arguments in use.
   * Example: return kelvin.commands("keep copper out of an area")
   */
  function commands(filter: string): { name: string; kind: "command" | "query" | "api"; title: string; use?: string }[];

  /**
   * Read a command or query schema, a script signature such as "kelvin.footprints", or its result type such as "type:Footprint".
   * spec is the part spec fields, for kelvin.parts.create.
   * Example: return kelvin.help("kelvin.find")
   */
  function help(name: string): ({ name: string; kind: "command" | "query"; title: string; description: string; args: object; refused?: string } | { name: string; kind: "script api" | "type"; about: string; signature?: string; spec?: string } | {name: string; kind: "plan" | "full" | "shell" | "ipc"; about: string; args: object[]; refused: string }) & { guide?: { read?: string; example?: string; effect?: string; call?: string; returns?: string } };

  /**
   * The references of the parts the user has selected in the app. Empty outside the app.
   * Example: return kelvin.selection()
   */
  function selection(): string[];

  /**
   * The plugins that mount mcp, with their parameters.
   * Example: return kelvin.plugins()
   */
  function plugins(): { id: string; name: string; description: string; params: { name: string; kind: string; label?: string; description?: string; default?: unknown; min?: number; max?: number; choices?: string[]; extensions?: string[] }[] }[];

  /**
   * Runs a JavaScript plugin as part of this run and returns its result.
   * params defaults to the plugin's own defaults. The result is whatever the plugin returns.
   * Example: return kelvin.plugin("via-stitch", {net: "GND"})
   */
  function plugin<T = any>(id: string, params?: Record<string, any>): T;

  namespace board {
    /**
     * Open connections in the current ratsnest, including hidden edges. Uses existing fills. Get counts by net with limit:0 or page through pad names, other endpoint IDs and coordinates in mm. Use drc({refill:true}) for a fresh fill check.
     * Defaults: every net, from 0, limit 12 (0 to 100). Filter by one net or by nets with an array of exact names.
     * Example: return kelvin.board.opens({net: "GND", limit: 10})
     */
    function opens(options?: {net?:string | string[]; nets?:string[]; from?:number; limit?:number}): {total:number; nets:Record<string,number>; edges:{net:string; source:{pad?:string; id?:string; at_mm:[number,number]}; target:{pad?:string; id?:string; at_mm:[number,number]}}[]; next_from?:number};

    /**
     * The board outline from Edge.Cuts: polygons with their holes (cutouts). closed is false when the edges do not close.
     * Coordinates are in nanometres. Throws without a board.
     * Example: return kelvin.board.outline()
     */
    function outline(): { closed: boolean; polygons: Polygon[] };

    /**
     * Add a ground plane or power pour on each selected copper layer of one closed board and refill all zones. Board cutouts apply during fill. Set thermal_gap_mm and spoke_width_mm to keep fixed relief dimensions. Otherwise the helper can try smaller dimensions for a starved pad and log the change. With bridge:true it may also add checked tracks or vias. This defaults to false for pour and true for build.finish. thermal:"auto" checks every repair against DRC, in order: smaller reliefs, a checked track or via, then a solid connection of only the starved pads (reply solid_pads); "relief" keeps thermal spokes, "solid" and "none" set the whole zone. A layer that already has a zone of the net keeps it and takes the sizes given, so a second call is safe; the reply lists `added` and `kept` layers. A new pour takes a priority below the smaller zones of other nets inside it, raising theirs where needed, so they keep their copper. A fill refusal rolls back the whole call. Inspect DRC for islands and open connections.
     * Example: return kelvin.board.pour({net:"GND",layers:["F.Cu","B.Cu"],clearance_mm:0.2})
     */
    function pour(spec: {mode?:"upsert"; thermal?:"auto"|"relief"|"solid"|"none"; bridge?:boolean; net:string; layers:string[]; clearance_mm?:number; min_width_mm?:number; thermal_gap_mm?:number; spoke_width_mm?:number; pad_connection?:"full"|"solid"|"thermal"|"tht_thermal"|"none"}): {net:string; zones:{layer:string;id:string}[]; refilled:number; bridges?: {kind:"track"|"via";pad:string;layer:string}[]; solid_pads?: string[]; starved_thermal?: {pad:string;layer:string;at_mm:[number,number];cause:string}[]};

    /**
     * Routes the open connections, with the arguments and the reply of the board.autoroute command. Nets whose names look like high voltage keep the spacing of the project's own rules, and high_voltage in the reply names those that have no rule yet: kelvin.spacing sets one. confirm_hv: [names] keeps IEC 60664 spacing instead.
     * Example: return kelvin.board.autoroute({nets: ["GND"], retry: true})
     */
    function autoroute(options?: { nets?: string[]; scope?: string; retry?: boolean; max_seconds?: number; region_mm?: [number, number, number, number]; layers?: string[]; confirm_hv?: string[]; [option: string]: any }): any;

    /**
     * Rips up the copper of chosen nets, routes them again, puts the pours back unchanged and sets starved pads to a solid connection, in one undo step. Pick the nets with nets (names or globs such as "OUT*"), classes (net class names), box ([x1, y1, x2, y2] in mm: nets with copper there) or all:true. class {name, track_mm, clearance_mm, via_mm, via_drill_mm, nets} sets that net class first, so one call widens power nets and routes them. Without class each net keeps the track width it has when that is wider than its class; width_mm sets one. suspend_zones (default true) takes the net pours out while routing, because the router fails to finish with a pour in place, and puts each back as the same zone with every setting unchanged, then fills them; with false the pours stay and refill (default true) fills them again; fix_thermals (default true) sets only the starved pads to a solid pour connection; max_seconds bounds the router (default 60).
     * The result is DRC checked: a call that would add an error of any rule or leave more open connections than before is rolled back and says what it would have added (applied: false, new_errors, opens_added). On success: ripped, routed, vias, failed (the connections the router gave up, with kind, why, blocker and fix), refilled (nets whose pours went out and came back), solid_pads (pads set to a solid connection).
     * Example: return kelvin.board.reroute({classes: ["Power"]})
     */
    function reroute(options: { nets?: string[]; classes?: string[]; box?: [number, number, number, number]; all?: boolean; class?: { name: string; track_mm?: number; clearance_mm?: number; via_mm?: number; via_drill_mm?: number; nets?: string[] }; width_mm?: number; suspend_zones?: boolean; refill?: boolean; fix_thermals?: boolean; max_seconds?: number }): { ripped: number; routed: number; vias: number; failed?: { net: string; from?: string; to?: string; kind: string; why?: string; blocker?: string; fix?: string }[]; finish?: string; refilled?: string[]; widths_mm?: Record<string, number>; high_voltage?: string; solid_pads?: string[]; opens_before: number; opens?: number } | { applied: false; rolled_back: true; new_errors?: Record<string, number>; opens_added?: number; hint: string };

    /**
     * Puts mounting holes at these centres in mm: a mounting hole already at a centre takes the new size, and missing ones are added. Nothing moves; other mounting holes are named in not_in_the_list. move: true first moves mounting holes that are not listed to the new centres, nearest first, reports them in moved, then adds the rest. A wired or locked hole is never moved or resized and fills the centre it stands at; wired_not_resized and locked_kept name the ones left as they are. Only footprints named like MountingHole are mounting holes, so a cut Hole_ or Slot_ stays, and a centre that has one is refused. size is M2, M2.5, M3, M4, M5 or M6 (default M3); the courtyard keeps parts clear of the screw head.
     * A list of holes, or a drill_mm that is no screw size, makes plain non-plated holes and slots of exactly that size, each centred on its at_mm; a hole already at that centre is replaced. slot_mm is [length, width], turned by angle.
     * Example: return kelvin.board.holes({at_mm: [[103.5, 103.5], [136.5, 103.5]], size: "M3"})
     * Example: return kelvin.board.holes({at_mm: [[104, 104], [136, 104]], move: true})
     * Example: return kelvin.board.holes([{at_mm: [20, 30], drill_mm: 7.2}, {at_mm: [40, 3], slot_mm: [5.2, 3.2]}])
     */
    function holes(spec: { at_mm: [number, number]; drill_mm?: number; slot_mm?: [number, number]; size?: string | number; angle?: number }[]): { holes: number; replaced?: number };
    function holes(spec: { at_mm: [number, number][]; size?: string | number; drill_mm?: number; move?: boolean } | [number, number][]): { holes: number; footprint: string; refs: string[]; moved?: { ref: string; from: [number, number]; to: [number, number] }[]; wired_not_resized?: string[]; locked_kept?: string[]; not_in_the_list?: string[] };

    /**
     * Measures and sets the solder paste of pads (the stencil openings). pads maps a pad ("U2.33"), a part, a pattern ("TP*") or "*" (every other pad that has paste now) to the share of its copper in percent; the closest name wins. 0 means no paste. {coverage, windows, max_mm2} splits a large pad into at least `windows` separate openings of at most max_mm2 each. Copper and solder mask do not change.
     * The reply is measured on the paste layers after the change, for the foil thickness foil_mm: per group of pads the coverage of the copper in percent, the openings, the largest opening and the lowest area ratio (opening area over opening wall area). too_small names pads with an area ratio under 0.66. Without pads it only measures.
     * Defaults: foil_mm 0.12.
     * Example: return kelvin.board.paste({"U2.33": {coverage: 60, windows: 4, max_mm2: 6}, "TP*": 0, "*": 90}, {foil_mm: 0.1})
     */
    function paste(pads?: Record<string, number | { coverage: number; windows?: number; max_mm2?: number }>, options?: { foil_mm?: number }): { foil_mm: number; pads: { pads: string; copper_mm: string; coverage: number; openings: number; largest_mm2: number; area_ratio: number | null; side?: "front" | "back" }[]; too_small: string[]; off_pad?: number };

    /**
     * Matches track lengths: folds are added to the shorter nets until every net is as long as the longest, measured along the track from pad centre to pad centre. target_mm sets the length instead. Nets named as a pair (+/-, P/N) that are both in the list are folded together. On a branched net the longest connected path wins. For a branched pair, both legs must reach the same two parts. The tuner picks the parts with the greatest combined path length. Use between to choose the parts or pins explicitly. The folds keep the clearance rules and gap_mm between themselves (default two track widths).
     * lengths_mm gives the length, or [before, after] where it changed. fold_gap_mm is the bare board between folds. not_matched lists nets outside the requested tolerance. dry_run only measures.
     * For a detour, reroute:true tries replacing only the longer leg of one pair on its existing layers. The shorter leg stays in place and may be locked. Omit target_mm and gap_mm. A replacement must reduce mismatch without adding vias, narrowing the trace, losing sampled ground coverage or introducing opens or DRC findings. rerouted reports whether the trial was kept.
     * Defaults: within_mm 0.1, dry_run false, reroute false.
     * Example: return kelvin.board.tune({nets: ["MCLK", "BCLK", "DATA"], within_mm: 0.25, gap_mm: 0.25})
     * Example: return kelvin.board.tune({nets: ["DQ0", "DQ1"], between: ["U1", "U2"], dry_run: true}).lengths_mm
     */
    function tune(options: { nets: string[]; reroute?: boolean; within_mm?: number; target_mm?: number; between?: [string | string[], string | string[]]; gap_mm?: number; dry_run?: boolean }): { rerouted?: boolean; target_mm: number; lengths_mm: Record<string, number | [number, number]>; fold_gap_mm?: number; measured?: Record<string, string>; not_matched?: string[]; why?: string };

    /**
     * Cuts an opening inside the board, drawn as a closed edge on Edge.Cuts. path_mm with width_mm mills a slot of that width along the path, with rounded ends and outer corners as a milling bit leaves them. trace: true turns every Edge.Cuts line that is 0.3 mm wide or more into such a slot and removes the line: boards from Eagle and other programs draw milled slots that way, and a board house may ignore them. trace also takes a list of ids.
     * points_mm or circle_mm: [x, y, radius] cuts a plain shape. cutouts counts the openings of the board after the cut.
     * Example: return kelvin.board.cutout({path_mm: [[110, 95], [110, 90], [115, 90], [115, 95]], width_mm: 1})
     * Example: return kelvin.board.cutout({trace: true})
     */
    function cutout(spec: { path_mm: [number, number][]; width_mm: number } | { trace: true | string[] } | { points_mm: [number, number][] } | { circle_mm: [number, number, number] }): { cutouts: number; slots?: { width_mm: number; path_mm: [number, number][] }[]; replaced_lines?: number; next?: string };

    /**
     * Replaces the board outline (the Edge.Cuts shapes on the board) with one rectangle or polygon in mm, in one undo step:
     * {rect: [x1, y1, x2, y2]} or {points: [[x, y], ...]}, optional width in mm (default: the current Edge.Cuts width).
     * Cutouts inside the new outline are deleted too, unless keep_cutouts: true keeps them. parts_outside names the
     * footprints that the new outline cuts or leaves outside; kelvin.layout.arrange({parts: parts_outside}) brings them in.
     * Defaults: keep_cutouts false, radius 0.
     * With dxf the edge comes from that layer of a DXF file, arcs and cutouts included, and holes names the layer whose circles become mounting holes. The outline keeps the present top left corner unless at_mm gives one; dxf_origin_mm is where the file's 0,0 landed (its y axis points up). marks_mm lists the circles, points and texts on the other layers of the file in board mm. Parts left outside are listed.
     * A ground or power pour that covered the old board gets the new outline and keeps its settings and cutouts (pours_follow). A pour stays as drawn if it has an inward notch, leaves a strip wider than about 2 mm along the old edge or has a cutout that reaches past the new edge (pours_kept).
     * Example: return kelvin.board.setOutline({rect: [100, 100, 130, 145]})
     * Example: return kelvin.board.setOutline({dxf: "case.dxf", layer: "OUTLINE", holes: "HOLES"})
     */
    function setOutline(spec: { dxf: string; layer?: string; holes?: string; at_mm?: [number, number]; units?: "Millimeters" | "Inches" | "Mils"; width?: number }): { outline_mm: [number, number, number, number]; size_mm: [number, number]; removed: number; dxf_origin_mm: [number, number]; marks_mm?: Record<string, ({ circle: [number, number, number] } | { point: [number, number] } | { text: string; at: [number, number] })[]>; pours_follow?: string[]; pours_kept?: string[]; holes?: { holes: number; footprint: string; refs: string[]; not_in_the_list?: string[] }; parts_outside?: string[]; next?: string };
    function setOutline(spec: { rect?: [number, number, number, number]; points?: [number, number][]; width?: number; radius?: number; keep_cutouts?: boolean }): { outline_mm: [number, number, number, number]; size_mm: [number, number]; removed: number; deleted: string[]; added: string | string[]; radius_mm?: number; parts_outside?: string[]; pours_follow?: string[]; pours_kept?: string[] };

    /**
     * Rule areas that keep things out: a circle [x, y, radius], a box or a polygon in mm, on the copper layers named (default all). forbids defaults to everything: tracks, vias, pads, copperpour, footprints. An area of the same name is replaced. Takes one area or a list.
     * Example: return kelvin.board.keepout([{name: "POST", circle_mm: [147, 139, 4]}, {name: "ANT", box_mm: [100, 100, 118, 106], forbids: ["tracks", "vias", "copperpour"]}])
     */
    function keepout(area: BoardKeepout | BoardKeepout[]): { keepouts: string[]; replaced?: number };

    /**
     * Prints text on the board where it causes no design-rule finding: near a pad, a part or a point, or anywhere free when near is left out. at_mm sets the centre exactly. Takes one text or a list.
     * Defaults: layer "F.SilkS", size_mm 1, angle 0. left names each text without a clean spot.
     * Example: return kelvin.board.text([{text: "REV E"}, {text: "5V", near: "J1.1"}])
     */
    function text(spec: BoardText | BoardText[]): { placed: { text: string; at_mm: [number, number] }[]; left?: { text: string; why: string }[] };

    /**
     * For each point, the filled copper zones that cover it, one entry per net and layer. Points are [x, y] or {x, y} in whole nanometres.
     * Also takes one point.
     * Example: return kelvin.board.zonesAt([[mm(110), mm(120)]])
     */
    function zonesAt(points: [number, number] | ([number, number] | { x: number; y: number })[]): { net: string; layer: string }[][];

    /**
     * The copper zones of a net, one per distinct outline.
     * Throws when the net has no zone.
     * Example: return kelvin.board.pours("GND")
     */
    function pours(net: string): { id: string; name: string; layers: string[] }[];

    /**
     * Where board.stitch_vias would try a via, without running DRC: places are [x, y, fits] in nm.
     * Along the board edge for net, or along the outline of the zone id.
     * Give net or zone (a zone id). spacing defaults to 2000000; diameter and drill come from the net class. All lengths are nanometres.
     * Example: return kelvin.board.stitchPlan({net: "GND"})
     */
    function stitchPlan(options: { trace?: string; net?: string; zone?: string; spacing?: number; offset?: number; diameter?: number; drill?: number }): { places: [number, number, boolean][]; blocked: { at: [number, number]; reason: string }[]; diameter: number; drill: number; offset: number; clearance: number };

    /**
     * What board_item.shape_traces would make of tracks, with the same arguments and nothing changed: the copper outlines, or the path of the new tracks, in nm.
     * Example: return kelvin.board.tracePlan({ids: kelvin.find("track", "RF").map((row) => row.id), ends: "truncate", corners: "miter"})
     */
    function tracePlan(options: { ids: string[]; whole?: boolean; ends?: "round" | "square" | "truncate"; corners?: "round" | "square" | "miter" | "adaptive" | "curve"; miter?: number; radius?: number; height?: number; taper_width?: number; taper_length?: number; from_other_end?: boolean }): { net: string; width: number; length: number; limited: number; cut_percent: number[]; outlines: [number, number][][]; path: [number, number][] }[];
  }

  namespace shape {
    /**
     * Replaces the corners of one polygon or line shape with points [[x, y], ...] in mm; a line takes exactly two. The shape keeps its id (id_changed: false), layer, width and fill. width in the reply is in mm.
     * Rectangles and circles need no verb: kelvin.apply("item.set", ...) edits them by property, such as "Start X", "End Y" or "Radius".
     * Example: const [shape] = kelvin.find({kind: "shape", layer: "Edge.Cuts", fields: ["id", "shape"]}).filter((row) => row.shape === "poly"); return kelvin.shape.setPoints(String(shape.id), [[100, 100], [130, 100], [130, 145]])
     */
    function setPoints(id: string, points: [number, number][]): { id: string; old_id: string; id_changed: false; layer: string; shape: string; width: number; filled: boolean };
  }

  /** Prepare a Blender scene from a model. Use kelvin.blender.open for output and permission details. */
  const blender: {
    /**
     * Writes a studio lighting and camera script beside a model and, when Blender is installed, renders it in
     * the background (render) or opens Blender with it (open). Needs files.write and programs.open.
     * Defaults: look "porcelain", open and render false, samples 32, resolution [1600, 1000] pixels, elevation 38 and azimuth -24 degrees. In a preview the reply is only would_open.
     * Example: return kelvin.blender.open({model: "3d/board.glb"})
     */
    open(options: { model: string; look?: "porcelain" | "dark" | "warm"; open?: boolean; render?: boolean; samples?: number; resolution?: [number, number]; elevation?: number; azimuth?: number }): { script: string; blender: string | null; picture?: string; rendered?: string; opened?: boolean; note?: string; would_open?: string };
  };

  /**
   * Reads a datasheet PDF in the project folder: with neither page nor find, the outline (headings with page numbers);
   * with find, for each phrase the pages holding it and a snippet of each hit (at most max hits per phrase, default 5);
   * with page, the text of one page in reading order, where a table row joins its cells with " | ". A page text over
   * 3 KB is cut at a line boundary; pass next_from back as from with the same page for the rest. Needs files.read;
   * a file outside the project folder needs level all.
   * max defaults to 5, from to 0.
   * Example: return kelvin.datasheet({file: "sensor.pdf", find: ["thermal resistance", "pin configuration"]})
   */
  function datasheet(options: string | { file: string; find?: string[]; page?: number; max?: number; from?: number }): { file: string; pages: number; text: string[] } | { file: string; pages: number; outline: { page: number; title: string }[] } | { file: string; pages: number; found: { phrase: string; hits: { page: number; snippet: string }[]; total: number }[]; note?: string } | { file: string; page: number; pages: number; text: string; next_from?: number };

  /** The datasheet check of the open design; see KelvinCheck. */
  const check: KelvinCheck;

  /** Stock, prices and replacements for an order of the open board; see KelvinOrder. */
  const order: KelvinOrder;

  /** ngspice simulation of the open schematic; see KelvinSim. */
  const sim: KelvinSim;

  /** Panels: plan returns the geometry and the mechanical problems; write saves <board>-panel.kicad_pcb with its project, runs DRC and compares it with the boards it holds. */
  const panel: {
    /**
     * The panel geometry and its problems, without writing. Every place and size is in nanometres.
     * Example: return kelvin.panel.plan({rows: 2, columns: 2})
     */
    plan(options?: KelvinPanelOptions): { panel: [number, number, number, number]; size: [number, number]; boards: { source: number; rings: [number, number][][]; box: [number, number, number, number] }[]; rails: [number, number, number, number][]; tabs: { box: [number, number, number, number]; bites: [number, number][] }[]; material: [number, number][][]; scores: [number, number][][]; fiducials: [number, number][]; tooling: [number, number][]; biteDrill: number; toolingDrill: number; problems: { level: "error" | "warn"; text: string; at?: [number, number] }[] };
    /**
     * Writes the panel board and its project; drc defaults to true. The reply counts boards, rails, tabs, scores and material instead of listing them. A preview lists them and writes nothing.
     * Example: return kelvin.panel.write({rows: 2, columns: 2, output: "board-panel.kicad_pcb"})
     */
    write(options: KelvinPanelOptions): { board: string; files: string[]; panel: [number, number, number, number]; size: [number, number]; boardsCount?: number; railsCount?: number; tabsCount?: number; scoresCount?: number; materialCount?: number; notes: string[]; dropped: string[]; drc?: { panel: number; inherited: number; new: number; added: { title: string; count: number; example: string }[]; lost: number; missing: { title: string; count: number; example: string }[] }; problems: { level: "error" | "warn"; text: string; at?: [number, number] }[] };
  };

  /** Placement by intent: parts are named by reference and every length is in mm; the courtyards, pads, copper clearance and board edge are legalized in Rust. Each call is one undo step and DRC checked. */
  const layout: {
    /**
     * Places named parts as one block: in a row along a board edge (edge: "N"|"S"|"E"|"W", also top, bottom, left, right), beside an anchor part (anchor and side), or from a point (at: [x, y] in mm). The row is ordered by where each part's other connections lie so the ratsnest stays short (order: "given" keeps the order of parts). Each part takes the nearest free spot of its slot. Parts outside the group never move and a locked part is refused. Routed copper on a moved part is removed first (unroute:false keeps it).
     * The reply lists the parts that moved (ref, from_mm, to_mm) and in left each part that could not take its slot. A call that would add a DRC error is rolled back (applied: false, new_errors).
     * Defaults: spacing_mm 0.5, align "center", order "ratsnest". rotate sets every part's orientation in degrees first.
     * Example: return kelvin.layout.place_group({parts: ["J1"], edge: "W"})
     */
    place_group(options: { parts: string[]; edge?: "N" | "S" | "E" | "W" | "top" | "bottom" | "left" | "right"; anchor?: string; side?: "N" | "S" | "E" | "W" | "top" | "bottom" | "left" | "right"; at?: [number, number]; spacing_mm?: number; align?: "start" | "center" | "end"; rotate?: number; order?: "ratsnest" | "given"; unroute?: boolean }): { placed: { ref: string; from_mm: [number, number]; to_mm: [number, number]; orientation: number }[]; left?: { what: string; why: string; at: [number, number]; fix: string }[]; unrouted?: number; opens?: number; warning?: string; unchecked?: string } | { applied: false; rolled_back: true; new_errors?: Record<string, number>; hint: string };
    /**
     * Finds good positions and angles for parts: connectors at the board edge, bypass capacitors at their supply pin, short wires, few crossings, room to route. Without parts it takes the ones outside the outline, or all unlocked ones when none is outside; parts: "all" takes every unlocked part. The others stay. With parts named, only the copper at those parts goes and their connections are routed again at once (rerouted, open). With "all" the tracks and vias of moved parts are removed: route afterwards.
     * What it has to keep: fixed names parts that stay, areas keep parts inside a box in mm (a part without room there is in no_room and stays put), together keeps the parts of a group close, nets sets how much the length of a net counts (1 is usual, 0 to 20).
     * Placements that look equally good can route very differently. tries: 6 makes six of them, routes each briefly, takes the tracks away again and keeps the one with the fewest open connections; tried lists what each gave. All tries share max_seconds (default 100); route_seconds is the time to route one, by default an even share of at most 40. When the time ends first, continue names the call that goes on: from is the number of the next try, and the placement that is there now competes as "now".
     * Example: return kelvin.layout.arrange({parts: ["U1", "C1", "C2"]})
     */
    arrange(options?: { parts?: string[] | "all"; gap_mm?: number; fixed?: string[]; areas?: { parts: string[]; box: [number, number, number, number] }[]; together?: string[][]; nets?: Record<string, number>; tries?: number; from?: number; route_seconds?: number; max_seconds?: number }): { placed: number; wire_mm?: [number, number]; crossings?: [number, number]; no_room?: string[]; rerouted?: string[]; open?: { net: string; from: string; to: string; why: string }[]; unrouted?: number; next?: string; chosen?: number | "now"; tried?: { attempt: number | "now"; open: number; no_room: number; vias: number; wire_mm?: number; crossings?: number }[]; stopped?: "max_seconds"; continue?: string };
    /**
     * Moves decoupling capacitors beside the power pins of one part. Each capacitor takes the net it shares with the part that is not ground, goes to the nearest free spot beside the nearest pin of that net that no earlier capacitor took, and turns so its pads face the part's power and ground pins. Capacitors on the back stay on the back. via_fanout:true also adds a ground via and a short track beside each capacitor's ground pad when one fits without a new DRC error.
     * The reply lists the capacitors that moved (ref, pin, from_mm, to_mm, dist_mm) and in left each one farther than max_dist_mm (default 3) from its pin. A call that would add a DRC error is rolled back.
     * Example: return kelvin.layout.decouple({ic: "U1", caps: ["C1", "C2"], max_dist_mm: 2.5})
     */
    decouple(options: { ic: string; caps: string[]; max_dist_mm?: number; via_fanout?: boolean; unroute?: boolean }): { ic: string; placed: { ref: string; pin: string; from_mm: [number, number]; to_mm: [number, number]; dist_mm: number; orientation: number }[]; left?: { what: string; why: string; at: [number, number]; fix: string }[]; vias?: { cap: string; at_mm: [number, number] }[]; vias_left?: { cap: string; why: string }[]; unrouted?: number; opens?: number; unchecked?: string } | { applied: false; rolled_back: true; new_errors?: Record<string, number>; hint: string };
    /**
     * The board in the lines that do {dsl} writes: size, layers and open connections; every part as REF(package)@x,yr<angle> in mm and degrees, B after it on the back, * when locked; the net classes with their nets; the pours. Read a board with this, change it with the same words. Returns text.
     * Example: return kelvin.layout.read()
     */
    read(): string;
  };

  /**
   * Repairs a board toward zero open connections and zero DRC errors in one call and one undo step. Each iteration reroutes the open nets with the pours taken out and put back unchanged, opens a channel by nudging unlocked neighbours 0.5 to 2 mm when the router is blocked in a congested spot, once takes up all unlocked tracks and routes the whole board again when connections stay open, sets starved pads to a solid pour connection and tidies silk text; a repair stays only if it closes connections or errors and adds no error. It stops at opens 0 and errors 0, at max_iters (default 8) or at budget_s seconds (default 60; give a dense board 300, with do limit: 600). lock takes parts and nets. Locked tracks, differential pairs, vias of poured nets and nets in lock keep their copper. Locked parts, the parts in lock and connectors, mounting holes and fiducials (J, P, H, MH, FID) never move.
   * The reply gives converged, opens and errors as [before, after], the parts it moved (ref, from_mm, to_mm), and per iteration what it did. When it stops short, blocked names the open nets, in failed what blocks each and a fix, the remaining errors by rule, their positions in mm and why it stopped, so only a real design trade-off is left to the caller. A result that would add an error of any rule is rolled back.
   * Example: return kelvin.converge({budget_s: 60, lock: ["J1", "USB_*"]})
   */
  function converge(options?: { budget_s?: number; max_iters?: number; lock?: string[] }): { converged: boolean; iterations: number; opens: [number, number]; errors: [number, number]; moved?: { ref: string; from_mm: [number, number]; to_mm: [number, number] }[]; steps: { iter: number; did: string[]; opens: number; errors: number }[]; blocked?: { opens: { net: string; count: number }[]; failed: { net: string; from?: string; to?: string; kind: string; why?: string; blocker?: string; fix?: string }[]; errors: Record<string, number>; at_mm: { rule: string; at: [number, number]; detail: string }[]; why: string }; unchecked?: string } | { applied: false; rolled_back: true; new_errors?: Record<string, number>; hint: string };

  /**
   * The default house "kicad" writes plain KiCad files: Gerbers with a job file, Excellon PTH and NPTH drill files, bom.csv and cpl.csv.
   * A board house ("jlcpcb", "pcbway", "oshpark") writes that house's bundle instead, as kelvin.export.fab does.
   * This call cannot be stopped while it runs.
   * Writes a fab package and returns its files and a preflight verdict: ready is true only when no preflight row failed.
   * folder defaults to "fab" for house "kicad" and to "fab/<house>" for a board house; drc and refill default to true, smd_only to false, layers to copper, paste, silk, mask and Edge.Cuts. A preview returns only house and would_write.
   * all_versions: true writes factory files for the main version and every design variant, one folder or ZIP each (zip: true), with no preflight; folder defaults to "fab/versions".
   * Example: return kelvin.fab({folder: "fab"})
   */
  function fab(options: { house?: "kicad"; all_versions: true; zip?: boolean; refill?: boolean; folder?: string }): { folder: string; versions: { version: string; folder: string }[]; shared_gerbers: boolean; warnings: string[]; files: { path: string; bytes: number }[]; files_more?: number; would_write?: string };
  function fab(options?: { house?: "kicad" | "jlcpcb" | "pcbway" | "oshpark"; folder?: string; layers?: string[]; refill?: boolean; drc?: boolean; smd_only?: boolean }): { house: string; folder: string; files: { path: string; bytes: number }[]; files_more?: number; ready: boolean; preflight: { check: string; status: string; detail: string }[]; next: string[]; would_write?: string };

  namespace fab {
    /**
     * Use bare_board:true only if the order needs no stencil. A partial paste set and missing job files still fail.
     * Check an export against the open board. The folder defaults to "fab" and can include gerbers/. Unsaved design changes or different files on disk fail the check.
     * Inspect problems for the affected layer, file or drill and a suggested fix. Job paths must be unique and present. When both the job and file declare a layer function, they must agree. Only one Gerber may claim a given copper, mask, paste, silkscreen or outline layer. Copper layer numbers and sides must agree with the board stack. Drill coordinates use the board origin. Diameter and endpoint tolerance is 0.005 mm.
     * drawn_layers lists recognized Gerber layers with drawing items. By default files lists flagged files and other_files counts the rest. With all_files:true or compact:false each row gives the layer, bounds in mm, drawing counts and drill sizes where applicable. Files over 64 MB are marked skipped.
     * Check board_preflight, folder_check and zip_check separately. With delivery.json, Kelvin compares a fresh export of the saved design and reruns preflight. Loose files cannot prove a passing preflight.
     * With picture:true, write black-on-white Gerbers to <folder>-check/<file>.png (up to 1000 px per side) and show the first four. Use files to choose which to draw.
     * picture defaults to false. Read unverified for missing checks and not_checked_files for extra files.
     * Example: return kelvin.fab.check({folder: "fab"})
     */
    function check(options?: { folder?: string; picture?: boolean; files?: string[]; compact?: boolean; all_files?: boolean; bare_board?: boolean }): { folder: string; bare_board?: true; picture_folder?: string; ok: boolean; board_preflight: string; export_drc_run?: boolean; folder_check: string; zip_check: string; drawn_layers: string[]; other_files?: Record<string, number>; assembly_files?: {file:string; rows?:number; missing_smd?:string[]; more?:number; unchecked?:string}[]; not_checked_files?: string[]; not_checked_more?: number; unverified?: {what: string; why: string; fix: string}[]; problems: { check: string; detail: string; fix: string; files?: string[]; files_more?: number }[]; files: ({ file: string; kind?: string; checks: string[]; problems?: string[] } | { file: string; kind: string; bytes: number; skipped?: boolean; function: string | null; units: string | null; bbox_mm: [number, number, number, number] | null; flashes: number; draws: number; regions: number; apertures: number; problems: string[]; holes?: { diameter_mm: number; count: number; plated: boolean | null }[]; total?: number; job_files?: number })[]; pictures?: string[]; pictures_shown?: number; would_write?: string[] };

    /**
     * Reads a folder or zip of Gerbers and drill files as a circuit; no design needs to be open. Lengths are in mm, y down as on the board.
     * Copper clusters come from the drawn copper joined through plated holes. net numbers a cluster; name, ref and pin come from X2 attributes when the files have them.
     * detail:"summary" leaves out holes, nets and pads. kelvin.import({file: folder}) makes an editable board of the same files.
     * Example: const b = kelvin.fab.read("gerbers"); return b.nets.filter(n => n.pads.length > 1).length
     */
    function read(options: string | { folder: string; detail?: "full" | "summary" }): { size_mm?: [number, number]; outline?: { x1: number; y1: number; x2: number; y2: number }; copper: string[]; layers: Record<string, string>; drill_files: string[]; unknown: string[]; warnings?: string[]; counts: { holes: number; pads: number; vias: number; nets: number; copper_islands_without_pad: number }; drills: { drill: number; slot?: [number, number]; plated: boolean; count: number }[]; holes: { x: number; y: number; drill: number; plated: boolean; slot?: [number, number] }[]; nets: { net: number; name?: string; pads: number[]; pins?: string[] }[]; pads: { x: number; y: number; w: number; h: number; shape: "round" | "rect" | "oval" | "other"; side: "top" | "bottom" | "through" | "inner"; drill?: number; net: number; name?: string; ref?: string; pin?: string; via?: boolean }[] };
  }

  /**
   * Makes a connected schematic (and with board, a first board) from parts and nets in one call:
   * picks resolve through kelvin.lib.pick, symbols are placed on a grid, every pin of a signal net gets its label,
   * each rail pin gets the power symbol of its name, or a global label where the library has none (and the rail one PWR_FLAG when no pin drives it), unused pins on new parts get no-connects, footprints
   * come from the library card, and board.place "auto" sets an outline, mounting holes and a draft placement. Check outside_outline, keepouts and DRC before routing.
   * For new parts a connected pin with no copper pad stops the build before placement. board.anchors_mm pins new footprints by their library origin in absolute mm, e.g. {J1:[108,112,90]}. Use board.preferred_mm for approximate origins and board.preferred_max_shift_mm to bound the shift. board.preferred reports the largest shifts. The optional third value for parts sets absolute rotation in 90 degree steps. Existing footprints keep their positions.
   * A pin is "REF.PIN", by number, full name or a unique slash-separated segment. "U2.XTAL1" matches "XTAL1/PB6". "U1.GND[*]" joins all pins named exactly GND. A power_in pin in no net is refused unless listed in ignore.
   * A symbol pin numbered as a group, such as [1,15,38,39], is one pin on all those pads: any one of the numbers names it, and two numbers of the group in different nets are refused.
   * On an existing design, list only the new parts and name the pins of parts already there in nets: {parts: {R9: "10k 0603"}, nets: {EN: ["R9.1", "U1.3"], GND: ["R9.2"]}}. A net name of the design is joined, and an unnamed net takes the name given. A pin on another named net moves to the net given; rewired lists each such pin. Without board, the new parts are placed near what they connect to and the changed nets are routed. at_mm: [x, y, rotation] on a part puts it at that point instead.
   * Always give a new schematic of 8 parts or more sections, titled groups in reading order with each decoupling capacitor beside its chip, and notes, up to five short facts the circuit does not show: {sections: {"USB-C input": ["J1", "R1", "R2"], "3.3 V supply": ["U2", "C1", "C2"], "Indicators": ["R7", "D1"]}, notes: ["Hold BOOT and tap RESET to load firmware."]}. Each group gets its own frame.
   * A section may be your own drawing: {"Left gain": {at: {C1: [-10, 0, 90], U1A: [0, 1], R2: [0, -8, 90]}, wires: [["C1.2", "U1.3"], ["U1.1", [8, 1], [8, -8], "R2.2"]]}}. at is the symbol origin in 1.27 mm steps, x right, y down, then degrees counter-clockwise (0, 90, 180, 270) and a mirror axis. A unit of a multi-unit part is U1A, U1B. lib.symbol gives pins at x_mm, y_mm with y up, so a pin sits at [x_mm / 1.27, -y_mm / 1.27]. A wire is a path of "REF.PIN" and [x, y]. Wires left out are routed, rails get their symbols, parts left out go beside what they connect to, and nets that cross sections get labels. drawing lists what could not be drawn as asked. schematic_at gives where every part of each section stands, as "R1 6,3 R2 16,9,270". Correct either with tidy_schematic.
   * board.labels prints words beside a pin or a part, {"J1.1": "5V", J1: "DC IN", D1: "PWR"}; board.title prints the name of the board in a free spot. Corners are rounded by 2 mm unless radius_mm says otherwise.
   * With finish, exposed pads on the poured net get heat vias, a regulator's output tab gets a pour, and finish.measured gives the track length, the part of it on the back, capacitors over 5 mm from the pin they serve and rails with thin track.
   * Repeating the spec keeps existing parts. Unknown build or part keys and conflicting values or footprints stop the build. Compare current and requested before editing an existing part. A refused spec returns
   * {error: "spec", problems} with up to 20 problems. dry_run checks placement without keeping edits. It skips routing even with finish enabled.
   * With nets and finish, a new part with multiple terminals left entirely unwired stops the build. Check nets before explicitly setting unused to "no_connect" for intentional spares.
   * Defaults: nets {}, rails the usual supply names, unused "no_connect", ignore [], dry_run false, no board; board.holes 0.
   * kelvin.build({parts: [{ref: "J1", symbol: "Connector:USB_C_Receptacle_PowerOnly_6P", footprint: "Connector_USB:USB_C_Receptacle_GCT_USB4125-xx-x_6P_TopMnt_Horizontal"}, {ref: "SW1", pick: "button", footprint: "Button_Switch_SMD:SW_SPST_B3U-1000P"}, {ref: "R1", pick: "res 330 0603"}, {ref: "R2", pick: "res 10k 0603"}, {ref: "D1", pick: "led 0603"}, {ref: "C1", pick: "cap 100nF 0603"}], nets: {"+5V": ["J1.A9", "J1.B9", "C1.1", "R1.1", "R2.1"], "GND": ["J1.A12", "J1.B12", "C1.2", "SW1.2"], "LED_A": ["R1.2", "D1.A"], "LED_K": ["D1.K", "SW1.1", "R2.2"]}, board: {place: "auto", size_mm: [30, 45], holes: 4}})
   * With board.place "auto", finish:true also routes and tidies new labels. Pass finish:{pour:{net:"GND",layers:["F.Cu"]}} for copper. On an empty board, finish.repositioned counts parts moved to shorten connections after a checked trial. Anchored and preferred parts stay put. If routing blocks or a thermal is starved, a checked trial may use a lower cost for vias. The chosen route reports that cost in via_cost_mm. Inspect finish.unconnected before saving.
   */
  function build(spec: { parts: Record<string, string | { symbol?: string; pick?: string; footprint?: string; value?: string | number; at_mm?: [number, number] | [number, number, number] }> | { ref: string; symbol?: string; pick?: string; footprint?: string; value?: string | number; at_mm?: [number, number] | [number, number, number] }[]; nets?: Record<string, string[]>; rails?: string[]; sections?: Record<string, string[] | { at: Record<string, [number, number] | [number, number, 0 | 90 | 180 | 270] | [number, number, 0 | 90 | 180 | 270, "x" | "y"]>; wires?: (string | [number, number])[][] }>; notes?: string[]; unused?: "no_connect" | "leave"; ignore?: string[]; dry_run?: boolean; finish?: boolean | {max_seconds?: number; pour?: {bridge?: boolean; net: string; layers: string[]; clearance_mm?: number; min_width_mm?: number; thermal_gap_mm?: number; spoke_width_mm?: number; pad_connection?: "full" | "solid" | "thermal" | "tht_thermal" | "none"}}; board?: { place?: "auto"; size_mm?: [number, number]; origin_mm?: [number, number]; radius_mm?: number; holes?: number | {count?: number; size?: string; inset_mm?: number; at_mm?: [number, number][]}; labels?: Record<string, string> | {text: string; near: string; size_mm?: number}[]; title?: string; keepouts?: {name: string; box_mm: [number, number, number, number]; layers: string[]; forbids: ("tracks" | "vias" | "pads" | "copperpour" | "footprints")[]}[]; anchors_mm?: Record<string, [number, number] | [number, number, number]>; preferred_mm?: Record<string, [number, number] | [number, number, number]>; preferred_max_shift_mm?: number } }): { parts: number; placed: number; kept: number; labels: number; power_symbols: number; schematic_at?: Record<string, string>; drawing?: string[]; no_connects: number; nets: number; rails: string[]; unresolved: string[]; assumed_footprints?: string[]; board_net_names: Record<string, string>; finish?: {applied: boolean; repositioned?: number; blocked?: string[]; route?: {routed: number; of: number; vias: number; shove: boolean; via_cost_mm?: number; stopped?: string; next?: object} | {nets: number; run: false}; pour?: {net: string; added: string[]; kept: string[]; replaced?: {tracks: number; vias: number}; bridges?: {kind:"track"|"via";pad:string;layer:string}[]; starved_thermal?: {pad:string;layer:string;at_mm:[number,number];cause:string}[]}; labels?: {placed: number; left?: {text: string; why: string}[]}; heat_vias?: number; heat_pours?: number; capacitor_vias?: number; stitched?: number; widened?: number; measured?: {track_mm: number; back_mm: number; far_capacitors: string[]; thin_rails: string[]}; silk?: {moved: number; hidden?: string; turned?: number; left: {reference: string; why: string}[]; left_more?: number}; unconnected?: {total: number; nets: string[]}}; board?: { holes?: {symbols: string[]}; preferred?: {placed: number; exact: number; auto?: string[]; shifted?: {ref: string; wanted_mm: [number, number]; at_mm: [number, number]; shift_mm: number}[]; shifted_more?: number; kept?: string[]}; keepouts?: {added: string[]; kept: string[]}; footprints: number; outline_mm: [number, number, number, number] | null; placed: string; outside_outline: string[]; unplaced?: {ref:string; size_mm:[number,number]; centre_from_anchor_mm:[number,number]}[]; courtyard_overlaps?: number | null; conflicts?: {rule:string; parts:string[]; at_mm:[number,number]}[] }; next: string[] } | { error: "spec"; problems: { part?: string; net?: string; missing_pad?: string; field?: string; current?: string; requested?: string; why: string; fix: string }[] };

  /**
   * Draws the schematic of an open board that has none: a lost schematic, a reverse engineered or imported board (Gerber, Eagle, Altium). Every footprint that is a part gets a symbol with its reference, value, footprint, fields and DNP, and every pad is connected as on the board.
   * A symbol is the library symbol named like the value with the pad numbers as pins, else the usual one for the reference (R, C, L, D, connector), else a box in the project's own library. guessed lists those that are not read from the value, with why; parts: {J1: {symbol: "Lib:Name"}} chooses.
   * The board does not change. link: true writes the footprint to symbol links, so Update PCB from Schematic finds nothing to do; it keeps the automatic net names, and renames the nets whose sheet paths the new schematic cannot give (connections stay). A board of more than 250 parts is drawn on several sheets.
   * Example: return kelvin.build({from: "board", link: true})
   */
  function build(spec: { from: "board"; link?: boolean; parts?: Record<string, { symbol: string }>; dry_run?: boolean }): { applied?: false; schematic: string; parts: number; nets: number; power_symbols: number; no_connects: number; guessed: { ref: string; symbol: string; why: string }[]; guessed_more?: number; skipped?: { ref: string; why: string }[]; library?: string; plain_names?: string; linked?: number; renamed_nets?: string; sheets?: number; next?: string[] };

  /**
   * Adds a line to the run's log, values shown as JSON. A line is cut at 2000 characters.
   * Example: return kelvin.log("parts", kelvin.find({kind: "part"}).length)
   */
  function log(...values: any[]): void;
}

declare namespace kelvin {
  /**
   * Imports another tool's design (Eagle, Altium, CADSTAR, PADS, EasyEDA, gEDA, LTspice, Allegro, Fabmaster, P-Cad, legacy KiCad) into a new KiCad project and opens it; file can also be a folder or zip of Gerbers and drills, which gives a board only. No design needs to be open. file is the schematic or the board; the other one is found beside it. to is the new .kicad_pro, default the file's name. sch_id picks one schematic of an EasyEDA Pro project. Source layers with no KiCad layer go to user layers, and notes says which and what could not be carried over. Existing files are kept unless overwrite is true. The new design is open from the next call.
   * At level project the files must be inside the project folder; gEDA, LTspice and Altium schematics need level all.
   * Example: return kelvin.import({file: "sensor.brd", to: "sensor-rev-e.kicad_pro"})
   */
  function importDesign(options: { file: string; to?: string; sch_id?: string; overwrite?: boolean }): { project: string; files: string[]; notes: string[]; design: any; next: string };
  export { importDesign as import };
  const _export: KelvinExport;
  export { _export as export };
  const assembly: KelvinAssembly;
  const _case: KelvinCase;
  export { _case as case };
}
