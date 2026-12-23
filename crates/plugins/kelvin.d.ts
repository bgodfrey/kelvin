/**
 * The Kelvin script API for MCP `do`, `kelvin do` and JavaScript plugins.
 *
 * A script is the body of a function. `return` a value to see it (a lone expression or
 * arrow function also works). All calls are synchronous and return plain data, not promises:
 * await is accepted and not needed, and there is no .then or .catch. There are no imports, files, network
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
interface KelvinPatch {
  ref?: string | string[]; id?: string | string[];
  value?: string | number; fields?: Record<string, string | number>; pos?: [number, number]; angle?: number; layer?: string; net?: string; width?: number; locked?: boolean;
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
   * picture true also shows the image (default false). In a preview the reply is only would_write.
   * Example: return kelvin.export.layers({layers: ["F.Cu", "Edge.Cuts"]})
   */
  layers(options: { layers: string[] | string; file?: string; width?: number; margin?: number; box?: [number, number, number, number]; picture?: boolean }): { file: string; layers: string[]; size: [number, number]; would_write?: string };
  /**
   * The studio picture of the board; for a plain 3D render use render {view: "3d"} instead (KiCad's renderer, with copper, mask and silkscreen). Seen from the top or the bottom, straight on (angled: true tilts it), width 200 to 4000 px; file defaults to 3d/<board>-<side>.png.
   * Defaults: side "top", width 1600, angled false, picture false. In a preview the reply is only would_write.
   * Example: return kelvin.export.render3d({side: "bottom"})
   */
  render3d(options?: { side?: "top" | "bottom"; file?: string; width?: number; angled?: boolean; picture?: boolean }): { file: string; side: string; size: [number, number]; would_write?: string };
}

/**
 * Parts into the project library libs/kelvin-parts: search, import, datasheet and create. The files are written at once, undo does
 * not remove them, and a preview writes nothing. A preview refuses kelvin.parts.import, which would download.
 * Example: return kelvin.parts.search("AMS1117-3.3")
 */
interface KelvinParts {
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
 * ngspice simulation of the open schematic, in-process: no shell and no file.
 * Needs schematic.read and programs.open: SPICE text can run programs, so a session needs level all, as for every sim.* operation.
 * A run never changes the design. The reply is bounded: at most 3 KB by default, 12 KB with detail: true, numbers rounded to
 * 6 significant digits, each trace cut to points evenly spaced points, with the first, last, minimum and maximum kept.
 * A run that outlives the call's wait is a job; stopping it returns ok: false with cancelled: true and the points taken so far.
 * Example: return kelvin.sim.run({command: ".tran 1u 5m", signals: ["V(out)"], measure: ["max V(out)"]})
 */
interface KelvinSim {
  /**
   * One analysis such as ".op", ".tran 1u 5m" or ".ac dec 10 1 1meg". Omit command when the schematic has one analysis. Choose one explicitly when it has several. signals are names as the reply lists them (such as "V(/out)"); an unknown signal is named in problems with the nearest names. measure holds simulator measurements such as "MAX V(/out)". tune maps a reference to a value such as {R1: "4.7k"}. fourier holds "SIGNAL=FUNDAMENTAL" entries such as "V(/out)=1k". Keep at least one period in a .tran run. Harmonic 0 is DC. brief omits phase. timeout is seconds (default 30, at most 300); points is per trace (default 64, at most 256); detail raises the reply cap to 12 KB; ngspice names the shared library to load.
   * Defaults: command is the schematic's own simulation directive, timeout 30, points 64, brief false, detail false. With brief:true, traces give extremes and their positions or an AC peak and half-power band. Read problems even on success.
   * A missing signal, measurement or Fourier result or a solver failure sets ok:false. With brief:true the signals list appears only if no signals, measurements or Fourier results were requested.
   * Example: return kelvin.sim.run({command: ".op"})
   */
  run(options: { command?: string; signals?: string[]; measure?: string[]; tune?: Record<string, string | number>; fourier?: string[]; timeout?: number; points?: number; brief?: boolean; detail?: boolean; ngspice?: string }): { type: string; command: string; ok: boolean; cancelled?: boolean; signals?: string[]; operating_points: { name: string; value: number; unit: string }[]; measurements: { expr: string; value: number | null; unit: string | null; text: string }[]; fourier?: {signal:string; unit:string; fundamental_hz:number; thd_percent:number|null; magnitude:(number|null)[]; phase_deg?:(number|null)[]}[]; integrated_noise?: {name:string; value:number|null; unit:string}[]; traces: ({signal:string; unit:string} & ({min:number|null; max:number|null; final:number|null; points:[number,number][]} | {x_unit:string; sweeps?:number; min?:number|null; min_at?:number|null; max?:number|null; max_at?:number|null; final?:number|null; final_at?:number|null; peak?:number|null; peak_at?:number|null; width?:number|null; half_power_rising?:number[]; half_power_falling?:number[]; crossings_omitted?:number; note?:string}))[]; problems: string[] };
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
   * find({kind:"hole"}) lists pad and via drills in mm. x and y are drill centres. Slots have drill width, length and two end centres. Use fields:["*"] for ids, plating and layer span. A ref filter omits vias.
   * find("graphic","Edge.Cuts") gives board shapes. Open paths have optional ends [x1,y1,x2,y2]. On Edge.Cuts, loose lists unpaired ends within the 0.01 mm joining tolerance and gap gives the nearest other end's distance in mm. Footprint graphics are excluded.
   * Zones filter by net, layer, near and box; shapes by layer, near and box; symbols and power by ref, value, near and box. Use find("power","GND") for supply symbols with sheet, position and id. A second string selects a net for zone, label or net and a reference for track or via. A UUID or #handle as the first argument returns that one item, as kelvin.item does.
   * Pin searches skip power symbols unless ref starts with #. Use {kind:"pin", ref:"#*"} to see power pins with their nets.
   * Example: return kelvin.find({kind: "part", ref: "R*"})
   */
  function find(query?: string | { document?: string; id?: string | string[]; kind?: "part" | "symbol" | "power" | "pad" | "hole" | "net" | "track" | "via" | "zone" | "shape" | "graphic" | "pin" | "label" | "sheet" | "field" | "text" | "wire"; ref?: string | string[]; value?: string | string[]; net?: string | string[]; name?: string; text?: string; field?: string; layer?: string; near?: Place; radius?: number; box?: [number, number, number, number]; fields?: string[] | string | boolean; from?: number; limit?: number }, second?: string | Record<string, any>): Row[] & { matches: number; next_from?: number; showing?: string; parts?: Row[]; symbols?: Row[]; powers?: Row[]; pads?: Row[]; holes?: Row[]; nets?: Row[]; tracks?: Row[]; vias?: Row[]; zones?: Row[]; shapes?: Row[]; pins?: Row[]; labels?: Row[]; sheets?: Row[]; wires?: Row[]; texts?: Row[]; fields?: Row[] };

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
   * source defaults to "schematic". Omit ref and net for the whole design. A positive max_ends caps each net, puts requested endpoints first when capped and reports how many were omitted in more.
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
  function layers(): { active: number; copper_layers: number; layers: { id: number; name: string; user_name: string; copper: boolean; visible: boolean }[]; high_contrast_mode?: number; visible_items?: string[]; opacity?: any };

  /**
   * The properties of one item by name, as the properties panel names them, such as "Position X", "Orientation", "Net", "Diameter".
   * Lengths and positions are in nanometres, angles in degrees, a choice is its name.
   * Example: return kelvin.properties("R1")
   */
  function properties(id: string): Record<string, any>;

  /**
   * Runs the whole DRC of the board; slow on a large board. kelvin.drc.local checks a region, much faster.
   * Each violation.at is the marker position in mm. errors_overflowed or warnings_overflowed means the respective count is a lower bound. ignored_rules lists disabled checks.
   * An MCP do that edits already replies with what got worse or better; call this for totals and earlier errors. Set parity to compare against the open schematic or, if closed, its file. By default parity is skipped and only the first error per track is reported. With refill:true check zone_fill.complete. Footprint pours use existing fills.
   * Agent edits refill affected pours before this read. refill:false reads existing fills. refill:true checks a copy with all board pours refilled. Defaults: parity and all_track_errors false, severities ["error", "warning"]. units only sets the units in item texts (default "mm"); at and item coordinates are mm.
   * Example: return kelvin.drc()
   */
  function drc(options?: { parity?: boolean; all_track_errors?: boolean; refill?: boolean; units?: "mm" | "mils" | "in"; severities?: ("error" | "warning" | "exclusion")[] }): Report;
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
   * layer defaults to whichever layer gives the closest pair. rule_mm and margin_mm are absent where no clearance applies.
   * Example: return kelvin.measure("R1", "outline")
   */
  function measure(a: Place, b: Place, options?: { layer?: string }): { gap_mm: number; layer?: string; a: { id?: string; text: string }; b: { id?: string; text: string }; from: [number, number]; to: [number, number]; rule_mm?: number; margin_mm?: number; note?: string };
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
  function erc(options?: { severities?: ("error" | "warning" | "exclusion")[]; units?: "mm" | "mils" | "in"; show_all_errors?: boolean }): Report;

  /**
   * The design rules of the open project in mm: board minima, net classes with the nets in each, the patterns that assign them,
   * the copper layer count, the stackup, the custom rules file and count, and the severities that differ from the defaults.
   * The command constraints.set takes each min_..._mm value back under the same name, in mm; its other names are in nm.
   * Example: return kelvin.rules()
   */
  function rules(): { min_track_mm: number; min_clearance_mm: number; min_via_diameter_mm: number; min_via_drill_mm: number; min_annular_mm: number; min_hole_to_hole_mm: number; min_copper_edge_mm: number; min_silk_clearance_mm: number; classes: { name: string; track_mm: number; clearance_mm: number; via_mm: number; via_drill_mm: number; nets: number; diff_width_mm?: number; diff_gap_mm?: number }[]; patterns: { pattern: string; class: string }[]; patterns_more?: number; classes_more?: number; layers: number; stackup: { layer: string; type: string; thickness_mm: number }[]; custom_rules: { file: string; rules: number } | "none"; severities_changed: string[] };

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
  function setup(patch?: KelvinSetupName | readonly KelvinSetupName[] | { constraints?: Record<string,number | boolean>; board_layers?: {enable:string[]}; title_block?: object; board_stackup?: {preset?: string; copper_layers?: number; impedance_controlled?: boolean; copper_mm?: number[]; dielectric_mm?: number[]; items?: object[]}; impedance_targets?: {netclass: string; ohms: number; type?: "single" | "differential"; gap?: number}[]; net_classes?: { replace?: boolean; classes?: object[]; patterns?: "keep" | { pattern: string; netclass: string }[] }; text_variables?: Record<string, string | null> | { replace: true; variables: Record<string, string> } }): KelvinSetupReads & { constraints?: Record<string,number | boolean>; board_layers?: {enable:string[]}; impedance_report?: {planes: string[]; targets: {netclass: string; profile: string; widths_mm: Record<string, number>; gap_mm?: number; kept_own_width_mm?: number}[]; warnings: string[]}; title_block?: Record<string, string>; board_stackup?: { copper_layers: number; impedance_controlled: boolean; items: object[] }; net_classes?: { classes: object[]; patterns: { pattern: string; netclass: string }[] }; text_variables?: Record<string, string> };

  /**
   * The design review: a rubric of what was checked, what was not and what does not apply, then findings with stable ids, evidence and a fix sentence.
   * Pass next_from as from for the next page. Omit limit for a short page or request 1 to 64 findings to filter in a script. left_undone counts the rest. A finding draws with render {finding: id}.
   * Defaults: every check, the whole board, from 0, a short page. box and at_mm are in mm.
   * Example: return kelvin.review({checks: ["power", "decoupling"]})
   */
  function review(options?: { box?: [number, number, number, number]; checks?: string[]; from?: number; limit?: number }): { rubric: { area: string; state: "checked" | "not checked" | "not applicable"; looked_at?: number; found?: number; not_judged?: number; why?: string }[]; findings: { id: string; n: number; check: string; severity: string; refs: string[]; nets: string[]; at_mm: [number, number]; what: string; evidence?: { measured: number; limit: number; unit: string }; fix: string }[]; total: number; left_undone: number; next_from?: number };

  namespace lib {
    /**
     * Create a library symbol and linked footprint together in registered project libraries. Existing names are refused. Supply one pin per pad or separate numbered pads. Pin types include passive, input, output, power_in and power_out. Front SMD unless drill_mm is set. Pad defaults can be overridden per pin. Shape defaults to rect for SMD and circle or oval for drilled pads. Fab outline and courtyard follow pad bounds. Compare to the mechanical drawing.
     * Instead of pad coordinates, use package in mm (connector, dip, chip, soic, sot, qfp, qfn, bga). Sizes accept an optional _mm suffix. Use type or kind once. Connector counts across rows. For dual in-line use dip with pins, pitch, row_spacing, body, pad and drill. Pin 1 is top left, last pin top right. Number every pin or supply them in package order, including the exposed pad last. Use pin_type for a list of names. BGA skips missing balls.
     * register:true checks the pair and writes files immediately. Give library:"Local" for manual pads or package dimensions in libs/Local.kicad_sym and libs/Local.pretty. The two nicknames must match. Omit library for a package in kelvin-parts. Use brief:true for project-relative paths and picture:true for a preview image. A do preview shows the pair without writing unless picture:false.
     * When giving a separate pads list, put all pad geometry there. Use side on pins for the symbol layout. pin_type defaults the electrical type of pins without a type. With existing libraries, brief:true keeps the counts and ids. picture:true shows symbol unit 1 and the linked footprint from the open editors in the same call.
     * Defaults: reference "U", description "", footprint_library and footprint_name follow library and name, register false.
     * Example: return kelvin.lib.create({register: true, library: "Local", name: "Contact", reference: "J", pins: [{number: 1, name: "SIG", type: "passive", at_mm: [0, 0], size_mm: [2, 1]}]})
     */
    function create(spec: { library?: string; register?: boolean; brief?: boolean; picture?: boolean; pin1_mark_mm?: [number,number]; package?: ({ type: "connector" | "dip" | "chip" | "soic" | "sot" | "qfp" | "qfn" | "bga"; kind?: never } | { kind: "connector" | "dip" | "chip" | "soic" | "sot" | "qfp" | "qfn" | "bga"; type?: never }) & { [dimension: string]: unknown }; pin_type?: string; name: string; reference?: string; description?: string; footprint_library?: string; footprint_name?: string; pad?: { size_mm?: [number,number]; drill_mm?: number; shape?: "rect" | "circle" | "oval" | "roundrect" }; pins: (string | { number?: string | number; name?: string; type?: string; side?: "left" | "right" | "top" | "bottom"; unit?: number; group?: string; at_mm?: [number,number]; size_mm?: [number,number]; drill_mm?: number; shape?: string })[]; pads?: { number: string | number; at_mm: [number,number]; size_mm?: [number,number]; drill_mm?: number; shape?: string }[] }): { symbol: string; footprint: string; pins: number; picture?:string; pads?: number; outline?: string; courtyard_mm?: number; package?: string } | {symbol_id: string; footprint_id: string; verification: object; written: string[]; notes: string[]; library?: string; library_created?: boolean; symbol_file?: string; footprint_folder?: string};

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
   * Changes many items in one step with one undo. Each patch names its target by ref ("R1", "R*", ["R1","R2"], "U1.3") or by id (one or a list), then sets any of value, fields {Name: text}, pos [x, y] in mm, angle, layer, net, width in mm, locked.
   * Nothing is applied unless every patch is valid: a ref or id that matches nothing, a key the item does not take or a bad value throws one KelvinError that names every problem.
   * A ref sets the symbol and the footprint that carry it. A symbol takes value, fields, pos, angle; a footprint also layer (F.Cu or B.Cu) and locked; a track width, layer, net, locked; a via width, net, locked, pos; a zone net, layer, locked; a pad net, pos, angle.
   * Example: return kelvin.patch(["R1","R2","R3"].map(ref => ({ref, value: "4k7"})))
   */
  function patch(edits: KelvinPatch | KelvinPatch[], options?: { preview?: boolean }): { patched: number; names: string[]; preview?: Applied };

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
   * Names and titles of the engine commands and queries whose name or text holds all words.
   * Example: return kelvin.commands("via")
   */
  function commands(filter: string): { name: string; kind: "command" | "query"; title: string }[];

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
     * Add a ground plane or power pour on each selected copper layer of one closed board and refill all zones. Board cutouts apply during fill. Set thermal_gap_mm and spoke_width_mm to keep fixed relief dimensions. Otherwise the helper can try smaller dimensions for a starved pad and log the change. With bridge:true it may also add checked tracks or vias. This defaults to false for pour and true for build.finish. thermal:"auto" checks every repair against DRC, in order: smaller reliefs, a checked track or via, then a solid connection of only the starved pads (reply solid_pads); "relief" keeps thermal spokes, "solid" and "none" set the whole zone. A layer that already has a zone of the net keeps it and takes the sizes given, so a second call is safe; the reply lists `added` and `kept` layers. A fill refusal rolls back the whole call. Inspect DRC for islands and open connections.
     * Example: return kelvin.board.pour({net:"GND",layers:["F.Cu","B.Cu"],clearance_mm:0.2})
     */
    function pour(spec: {mode?:"upsert"; thermal?:"auto"|"relief"|"solid"|"none"; bridge?:boolean; net:string; layers:string[]; clearance_mm?:number; min_width_mm?:number; thermal_gap_mm?:number; spoke_width_mm?:number; pad_connection?:"full"|"solid"|"thermal"|"tht_thermal"|"none"}): {net:string; zones:{layer:string;id:string}[]; refilled:number; bridges?: {kind:"track"|"via";pad:string;layer:string}[]; solid_pads?: string[]; starved_thermal?: {pad:string;layer:string;at_mm:[number,number];cause:string}[]};

    /**
     * Rips up the copper of chosen nets, routes them again, puts the pours back unchanged and sets starved pads to a solid connection, in one undo step. Pick the nets with nets (names or globs such as "OUT*"), classes (net class names), box ([x1, y1, x2, y2] in mm: nets with copper there) or all:true. class {name, track_mm, clearance_mm, via_mm, via_drill_mm, nets} sets that net class first, so one call widens power nets and routes them. suspend_zones (default true) takes the net pours out while routing, because the router fails to finish with a pour in place, and puts each back as the same zone with every setting unchanged, then fills them; with false the pours stay and refill (default true) fills them again; fix_thermals (default true) sets only the starved pads to a solid pour connection; max_seconds bounds the router (default 60).
     * The result is DRC checked: a call that would add an error of any rule or leave more open connections than before is rolled back and says what it would have added (applied: false, new_errors, opens_added). On success: ripped, routed, vias, failed (the connections the router gave up, with kind and why), refilled (nets whose pours went out and came back), solid_pads (pads set to a solid connection).
     * Example: return kelvin.board.reroute({classes: ["Power"]})
     */
    function reroute(options: { nets?: string[]; classes?: string[]; box?: [number, number, number, number]; all?: boolean; class?: { name: string; track_mm?: number; clearance_mm?: number; via_mm?: number; via_drill_mm?: number; nets?: string[] }; suspend_zones?: boolean; refill?: boolean; fix_thermals?: boolean; max_seconds?: number }): { ripped: number; routed: number; vias: number; failed?: { net: string; from?: string; to?: string; kind: string; why?: string }[]; refilled?: string[]; solid_pads?: string[]; opens_before: number; opens?: number } | { applied: false; rolled_back: true; new_errors?: Record<string, number>; opens_added?: number; hint: string };

    /**
     * Replaces the board outline (the Edge.Cuts shapes on the board) with one rectangle or polygon in mm, in one undo step:
     * {rect: [x1, y1, x2, y2]} or {points: [[x, y], ...]}, optional width in mm (default: the current Edge.Cuts width).
     * Cutouts inside the new outline are deleted too, unless keep_cutouts: true keeps them. An outline that leaves a
     * footprint courtyard outside is refused unless allow_cut: true.
     * Defaults: keep_cutouts and allow_cut false. radius takes only 0; rounded corners are not supported yet.
     * Example: return kelvin.board.setOutline({rect: [100, 100, 130, 145]})
     */
    function setOutline(spec: { rect?: [number, number, number, number]; points?: [number, number][]; width?: number; radius?: 0; keep_cutouts?: boolean; allow_cut?: boolean }): { outline_mm: [number, number, number, number]; size_mm: [number, number]; removed: number; deleted: string[]; added: string };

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
    function stitchPlan(options: { net?: string; zone?: string; spacing?: number; offset?: number; diameter?: number; drill?: number }): { places: [number, number, boolean][]; diameter: number; drill: number; offset: number; clearance: number };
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

  const parts: KelvinParts;

  /**
   * Reads a datasheet PDF in the project folder: with neither page nor find, the outline (headings with page numbers);
   * with find, for each phrase the pages holding it and a snippet of each hit (at most max hits per phrase, default 5);
   * with page, the text of one page in reading order, where a table row joins its cells with " | ". A page text over
   * 3 KB is cut at a line boundary; pass next_from back as from with the same page for the rest. Needs files.read;
   * a file outside the project folder needs level all.
   * max defaults to 5, from to 0.
   * Example: return kelvin.datasheet({file: "sensor.pdf", find: ["thermal resistance", "pin configuration"]})
   */
  function datasheet(options: { file: string; find?: string[]; page?: number; max?: number; from?: number }): { file: string; pages: number; outline: { page: number; title: string }[] } | { file: string; pages: number; found: { phrase: string; hits: { page: number; snippet: string }[]; total: number }[]; note?: string } | { file: string; page: number; pages: number; text: string; next_from?: number };

  /** The datasheet check of the open design; see KelvinCheck. */
  const check: KelvinCheck;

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
   * Repairs a board toward zero open connections and zero DRC errors in one call and one undo step. Each iteration reroutes the open nets with the pours taken out and put back unchanged, opens a channel by nudging unlocked neighbours 0.5 to 2 mm when the router is blocked in a congested spot, sets starved pads to a solid pour connection and tidies silk text; a repair stays only if opens and errors both fall. It stops at opens 0 and errors 0, at max_iters (default 8) or at budget_s seconds (default 15). Locked parts, the parts in lock and connectors, mounting holes and fiducials (J, P, H, MH, FID) never move.
   * The reply gives converged, opens and errors as [before, after], the parts it moved (ref, from_mm, to_mm), and per iteration what it did. When it stops short, blocked names the open nets, the remaining errors by rule, their positions in mm and why it stopped, so only a real design trade-off is left to the caller. A result that would add an error of any rule is rolled back.
   * Example: return kelvin.converge({budget_s: 15, lock: ["J1"]})
   */
  function converge(options?: { budget_s?: number; max_iters?: number; lock?: string[] }): { converged: boolean; iterations: number; opens: [number, number]; errors: [number, number]; moved?: { ref: string; from_mm: [number, number]; to_mm: [number, number] }[]; steps: { iter: number; did: string[]; opens: number; errors: number }[]; blocked?: { opens: { net: string; count: number }[]; errors: Record<string, number>; at_mm: { rule: string; at: [number, number]; detail: string }[]; why: string }; unchecked?: string } | { applied: false; rolled_back: true; new_errors?: Record<string, number>; hint: string };

  /**
   * The default house "kicad" writes plain KiCad files: Gerbers with a job file, Excellon PTH and NPTH drill files, bom.csv and cpl.csv.
   * A board house ("jlcpcb", "pcbway", "oshpark") writes that house's bundle instead, as kelvin.export.fab does.
   * This call cannot be stopped while it runs.
   * Writes a fab package and returns its files and a preflight verdict: ready is true only when no preflight row failed.
   * folder defaults to "fab" for house "kicad" and to "fab/<house>" for a board house; drc and refill default to true, smd_only to false, layers to copper, paste, silk, mask and Edge.Cuts. A preview returns only house and would_write.
   * Example: return kelvin.fab({folder: "fab"})
   */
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
  }

  /**
   * Makes a connected schematic (and with board, a first board) from parts and nets in one call:
   * picks resolve through kelvin.lib.pick, symbols are placed on a grid, every pin of a signal net gets its label,
   * each rail pin gets the power symbol of its name, or a global label where the library has none (and the rail one PWR_FLAG when no pin drives it), unused pins on new parts get no-connects, footprints
   * come from the library card, and board.place "auto" sets an outline, mounting holes and a draft placement. Check outside_outline, keepouts and DRC before routing.
   * For new parts a connected pin with no copper pad stops the build before placement. board.anchors_mm pins new footprints by their library origin in absolute mm, e.g. {J1:[108,112,90]}. Use board.preferred_mm for approximate origins and board.preferred_max_shift_mm to bound the shift. board.preferred reports the largest shifts. The optional third value for parts sets absolute rotation in 90 degree steps. Existing footprints keep their positions.
   * A pin is "REF.PIN", by number, full name or a unique slash-separated segment. "U2.XTAL1" matches "XTAL1/PB6". "U1.GND[*]" joins all pins named exactly GND. A power_in pin in no net is refused unless listed in ignore.
   * A symbol pin numbered as a group, such as [1,15,38,39], is one pin on all those pads: any one of the numbers names it, and two numbers of the group in different nets are refused.
   * Repeating the spec keeps existing parts. Unknown build or part keys and conflicting values or footprints stop the build. Compare current and requested before editing an existing part. A refused spec returns
   * {error: "spec", problems} with up to 20 problems. dry_run checks placement without keeping edits. It skips routing even with finish enabled.
   * With nets and finish, a new part with multiple terminals left entirely unwired stops the build. Check nets before explicitly setting unused to "no_connect" for intentional spares.
   * Defaults: nets {}, rails the usual supply names, unused "no_connect", ignore [], dry_run false, no board; board.holes 0.
   * kelvin.build({parts: [{ref: "J1", symbol: "Connector:USB_C_Receptacle_PowerOnly_6P", footprint: "Connector_USB:USB_C_Receptacle_GCT_USB4125-xx-x_6P_TopMnt_Horizontal"}, {ref: "SW1", pick: "button", footprint: "Button_Switch_SMD:SW_SPST_B3U-1000P"}, {ref: "R1", pick: "res 330 0603"}, {ref: "R2", pick: "res 10k 0603"}, {ref: "D1", pick: "led 0603"}, {ref: "C1", pick: "cap 100nF 0603"}], nets: {"+5V": ["J1.A9", "J1.B9", "C1.1", "R1.1", "R2.1"], "GND": ["J1.A12", "J1.B12", "C1.2", "SW1.2"], "LED_A": ["R1.2", "D1.A"], "LED_K": ["D1.K", "SW1.1", "R2.2"]}, board: {place: "auto", size_mm: [30, 45], holes: 4}})
   * With board.place "auto", finish:true also routes and tidies new labels. Pass finish:{pour:{net:"GND",layers:["F.Cu"]}} for copper. On an empty board, finish.repositioned counts parts moved to shorten connections after a checked trial. Anchored and preferred parts stay put. If routing blocks or a thermal is starved, a checked trial may use a lower cost for vias. The chosen route reports that cost in via_cost_mm. Inspect finish.unconnected before saving.
   */
  function build(spec: { parts: { ref: string; symbol?: string; pick?: string; footprint?: string; value?: string | number }[]; nets?: Record<string, string[]>; rails?: string[]; unused?: "no_connect" | "leave"; ignore?: string[]; dry_run?: boolean; finish?: boolean | {max_seconds?: number; pour?: {bridge?: boolean; net: string; layers: string[]; clearance_mm?: number; min_width_mm?: number; thermal_gap_mm?: number; spoke_width_mm?: number; pad_connection?: "full" | "solid" | "thermal" | "tht_thermal" | "none"}}; board?: { place?: "auto"; size_mm?: [number, number]; holes?: number; keepouts?: {name: string; box_mm: [number, number, number, number]; layers: string[]; forbids: ("tracks" | "vias" | "pads" | "copperpour" | "footprints")[]}[]; anchors_mm?: Record<string, [number, number] | [number, number, number]>; preferred_mm?: Record<string, [number, number] | [number, number, number]>; preferred_max_shift_mm?: number } }): { parts: number; placed: number; kept: number; labels: number; power_symbols: number; no_connects: number; nets: number; rails: string[]; unresolved: string[]; board_net_names: Record<string, string>; finish?: {applied: boolean; repositioned?: number; blocked?: string[]; route?: {routed: number; of: number; vias: number; shove: boolean; via_cost_mm?: number; stopped?: string; next?: object} | {nets: number; run: false}; pour?: {net: string; added: string[]; kept: string[]; replaced?: {tracks: number; vias: number}; bridges?: {kind:"track"|"via";pad:string;layer:string}[]; starved_thermal?: {pad:string;layer:string;at_mm:[number,number];cause:string}[]}; silk?: {moved: number; turned?: number; left: {reference: string; why: string}[]; left_more?: number}; unconnected?: {total: number; nets: string[]}}; board?: { holes?: {symbols: string[]}; preferred?: {placed: number; exact: number; shifted?: {ref: string; wanted_mm: [number, number]; at_mm: [number, number]; shift_mm: number}[]; shifted_more?: number; kept?: string[]}; keepouts?: {added: string[]; kept: string[]}; footprints: number; outline_mm: [number, number, number, number] | null; placed: string; outside_outline: string[]; unplaced?: {ref:string; size_mm:[number,number]; centre_from_anchor_mm:[number,number]}[]; courtyard_overlaps?: number | null; conflicts?: {rule:string; parts:string[]; at_mm:[number,number]}[] }; next: string[] } | { error: "spec"; problems: { part?: string; net?: string; missing_pad?: string; field?: string; current?: string; requested?: string; why: string; fix: string }[] };

  /**
   * Adds a line to the run's log, values shown as JSON. A line is cut at 2000 characters.
   * Example: return kelvin.log("parts", kelvin.find({kind: "part"}).length)
   */
  function log(...values: any[]): void;
}

declare namespace kelvin {
  const _export: KelvinExport;
  export { _export as export };
}
