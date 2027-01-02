"use strict";
(() => {
  const host = globalThis.__kelvinHost;
  const write = globalThis.__kelvinLog;
  delete globalThis.__kelvinHost;
  delete globalThis.__kelvinLog;

  const lazy = (load) => {
    let api;
    return () => api ??= load();
  };
  const builder = lazy(globalThis.__loadBuild);
  const loadFromBoard = globalThis.__loadFromBoard;
  const fromBoard = lazy(() => loadFromBoard()({ bad, logicalNumbers: builder().logicalNumbers }));
  let building = false;
  const build = (spec) => {
    const outer = building;
    building = true;
    try {
      return drawn(spec);
    } finally {
      building = outer;
    }
  };
  const drawn = (spec) => {
    if (spec && typeof spec === "object" && spec.from !== undefined) return fromBoard()(spec, (circuit, traced) => builder().build(circuit, pour, copperState, layouts, showReferences, new Map(traced)));
    const result = builder().build(spec, pour, copperState, layouts, showReferences);
    if (result.error === "spec" || result.finish?.blocked?.length) {
      const problem = result.problems?.[0];
      const reason = problem ? [problem.why, problem.fix].join(". ") : "Placement rolled back: " + result.finish.blocked.join(", ");
      let saved;
      if (spec && typeof spec === "object" && !Array.isArray(spec)) {
        try {
          const text = JSON.stringify(spec, (_, v) => {
            if (v === null || typeof v === "object" || typeof v === "string" || typeof v === "boolean" || Number.isFinite(v)) return v;
            throw new TypeError("not a JSON spec");
          });
          if (text.length <= 65536) saved = text;
        } catch {
          saved = undefined;
        }
      }
      call("build_failure", {reason:reason.slice(0, 500), spec:saved});
    }
    return result;
  };
  const settings = lazy(globalThis.__loadSetup);
  const inspection = lazy(globalThis.__loadInspect);
  const layouts = lazy(globalThis.__loadLayout);
  const loadPatch = globalThis.__loadPatch;
  const rowsOfKind = (kind, ref) => call("find", { kind, ref, fields: ["*"], limit: 1000000 })[plural[kind]].map((one) => {
    const numbered = kind === "pin" ? "pin" : kind === "pad" || kind === "hole" ? "pad" : undefined;
    if (!numbered || typeof one[numbered] !== "string") return one;
    const ref = one.ref ?? one[numbered].slice(0, one[numbered].lastIndexOf("."));
    return { ...one, ref, number: one[numbered].slice(ref.length + 1) };
  });
  const patcher = lazy(() => loadPatch()(layouts, fields(), libraries, rowsOfKind));
  const assigned = new Map();
  const loadAssign = globalThis.__loadAssign;
  const fields = lazy(() => loadAssign()({ bad, addedId }));
  const loadLibrary = globalThis.__loadLibrary;
  const libraries = lazy(() => loadLibrary()({ bad, query, apply, attempt: (body) => attempt(body) }));
  const loadAdd = globalThis.__loadAdd;
  const adder = lazy(() => loadAdd()({ bad, query, apply, attempt: (body) => attempt(body), holes: (list) => kelvin.board.holes(list), zone: (args) => placeZone(args), find: (filter) => find(filter) }));
  const designer = lazy(globalThis.__loadDesign);
  const loadTune = globalThis.__loadTune;
  const tuner = lazy(() => loadTune()({ bad, copperState }));
  const loadOutline = globalThis.__loadOutline;
  const edges = lazy(() => loadOutline()({ bad, shown, finite, call, find, apply, hide, setHoles, addedId, withPoints }));
  const loadDeck = globalThis.__loadDeck;
  const deck = lazy(() => loadDeck()({ bad }));
  const loadRepeat = globalThis.__loadRepeat;
  const repeater = lazy(() => loadRepeat()({ bad }));
  const resultBytes = globalThis.__kelvinScriptBytes;
  delete globalThis.__kelvinScriptBytes;
  delete globalThis.__loadBuild;
  delete globalThis.__loadSetup;
  delete globalThis.__loadInspect;
  delete globalThis.__loadLayout;
  delete globalThis.__loadPatch;
  delete globalThis.__loadAssign;
  delete globalThis.__loadLibrary;
  delete globalThis.__loadAdd;
  delete globalThis.__loadDesign;
  delete globalThis.__loadTune;
  delete globalThis.__loadOutline;
  delete globalThis.__loadDeck;
  delete globalThis.__loadRepeat;
  delete globalThis.__loadFromBoard;

  class KelvinError extends Error {
    constructor(failure) {
      const target = failure.target ? ` (${failure.target})` : "";
      super(`${failure.error}${target}: ${failure.cause}`);
      this.name = "KelvinError";
      this.error = failure.error;
      this.target = failure.target || "";
      this.cause = failure.cause;
      this.hint = failure.hint || "";
      for (const key of ["reason", "operation", "effects", "problems", "total", "candidates", "next", "stop"]) {
        if (failure[key] !== undefined) this[key] = failure[key];
      }
    }
  }

  let waiting = [];
  const edit = (change) => {
    const at = waiting.find((one) => one.ref === change.ref && one.id === change.id);
    if (at) for (const [key, value] of Object.entries(change)) at[key] = ["fields", "pins"].includes(key) ? { ...at[key], ...value } : value;
    else waiting.push(change);
  };
  let renaming = new Map();
  const relabel = (old, to, done) => renaming.set(old, { to, done });
  const settle = () => {
    if (assigned.size) {
      const entries = [...assigned.values()];
      assigned.clear();
      patcher().held(entries);
    }
    if (!waiting.length && !renaming.size) return;
    const edits = waiting;
    const names = renaming;
    waiting = [];
    renaming = new Map();
    if (edits.length) patcher().patch(edits);
    if (names.size) designs().rename(Object.fromEntries([...names].map(([old, { to }]) => [old, to])));
    for (const { done } of names.values()) done();
  };
  const designs = lazy(() => designer()({ call, bad, edit, relabel, hide, logicalNumbers: (number) => builder().logicalNumbers(number), separate: (wires) => patcher().separate(wires) }));

  const call = (op, args) => {
    settle();
    const reply = JSON.parse(host(op, JSON.stringify(args ?? {})));
    if (reply.err) throw new KelvinError(reply.err);
    return reply.ok;
  };

  const setRules = (wanted, options) => layouts().spacing(wanted, options, () => call("keep_pours"));

  const bad = (target, cause, hint, memory = "unchanged") =>
    new KelvinError({ error: "bad arguments", target, cause, hint, reason: "bad_argument", operation: target, effects: { memory, disk: "unchanged", exports: "none" }, next: `kelvin.help(${JSON.stringify(target)})` });

  const plain = (_, value) => {
    if (typeof value === "bigint") return Number.isSafeInteger(Number(value)) ? Number(value) : String(value);
    if (value instanceof Map) return Object.fromEntries(value);
    if (value instanceof Set) return Array.from(value);
    return value;
  };
  const stringify = (value) => (value === undefined ? "" : (JSON.stringify(value, plain) ?? ""));

  const shown = (value) => {
    if (typeof value === "string") return value;
    if (value instanceof Error) return `${value.name}: ${value.message}`;
    try {
      return stringify(value) || String(value);
    } catch {
      return String(value);
    }
  };
  const cut = (line) => (line.length > 2000 ? `${line.slice(0, 2000)}… (${line.length} characters)` : line);
  const logger = (prefix, warned) => (...values) => {
    const text = values.map(shown).join(" ");
    write(cut(prefix + text), warned === undefined ? null : cut(warned + text));
  };
  const log = logger("");
  globalThis.console = Object.freeze({ log, info: log, debug: log, warn: logger("warning: ", ""), error: logger("error: ", "error: ") });

  const finite = (name, value, hint = `${name}(1.27) takes a number of millimetres`) => {
    if (typeof value !== "number" || !Number.isFinite(value)) throw bad(name, `expected a number, found ${shown(value)}`, hint);
    return value;
  };
  const length = (name, value, unit, takes, scale) => {
    const hint = `${name} takes ${takes}`;
    const nm = Math.round(finite(name, value, hint) * scale);
    if (Math.abs(nm) > 2147483647) throw bad(name, `${value} ${unit} is outside the coordinate range of ±2147483647 nm`, `${hint}; ${value} ${unit} is beyond a board`);
    return nm;
  };
  const nanometres = (name, value, looks) => {
    const hint = `${name} takes nanometres`;
    if (!Number.isInteger(finite(name, value, hint))) throw bad(name, `${value} is not a whole number of nanometres`, `${hint}; this looks like ${looks} already. Round a computed length with Math.round`);
    return value;
  };
  const units = {
    mm: (value) => length("mm", value, "mm", "millimetres", 1e6),
    mil: (value) => length("mil", value, "mil", "thousandths of an inch", 25400),
    toMm: (value) => nanometres("toMm", value, "millimetres") / 1e6,
    toMil: (value) => nanometres("toMil", value, "mil or millimetres") / 25400,
  };

  const query = (name, args) => {
    try {
      return call("query", { name, args: args ?? {} });
    } catch (error) {
      if (error instanceof KelvinError && error.error === "unknown query") {
        const instead = guessed_call(name, args ?? {});
        if (instead !== undefined) {
          error.hint = `did you mean ${instead}? use it directly`;
          error.next = instead;
        }
      }
      throw error;
    }
  };

  const guessed_call = (name, args) => {
    const word = String(name).toLowerCase().replace(/[._](get|check|run|find|list|info|report)$/, "").replace(/^(board|pcb|check)[._]/, "");
    const ids = args.ids ?? args.id ?? args.uuid ?? args.handle;
    const ref = args.reference ?? args.ref ?? args.refs ?? args.name;
    const text = (value) => JSON.stringify(value);
    if (/^items?$/.test(word) && ids !== undefined) return `kelvin.item(${text(ids)})`;
    if (/^(footprint|part|component)s?$/.test(word)) {
      if (ids !== undefined) return `kelvin.item(${text(ids)})`;
      if (ref !== undefined) return `kelvin.find({kind: "part", ref: ${text(ref)}})`;
    }
    if (/^(footprint|part|component)s$/.test(word)) return "kelvin.footprints()";
    if (word === "symbols" && ref === undefined) return "kelvin.symbols()";
    if (/^symbols?$/.test(word) && ref !== undefined) return `kelvin.find({kind: "symbol", ref: ${text(ref)}})`;
    if (/^(tracks?|vias?|pads?|zones?|nets?|wires?)$/.test(word) && ids === undefined) {
      const kind = kinds[word] ?? word;
      const extra = args.net !== undefined ? `, net: ${text(args.net)}` : args.ref !== undefined ? `, ref: ${text(args.ref)}` : "";
      return `kelvin.find({kind: "${kind}"${extra}})`;
    }
    if (word === "layers") return "kelvin.layers()";
    if (word === "drc" || word === "erc") return `kelvin.${word}()`;
    return undefined;
  };

  const showReferences = (selection, visible) => ({ command: "board.edit_text_and_graphics", args: {
    selection, visible, values: false, other_fields: false, footprint_graphics: false, footprint_text: false, footprint_dimensions: false,
    board_graphics: false, board_text: false, board_dimensions: false,
  } });
  const PREVIEWS_FIRST = ["board.tidy_silkscreen", "fab.apply_house"];
  const apply = (first, second, third) => {
    let calls = first;
    let options = second;
    if (typeof first === "string") {
      calls = [{ command: first, args: second ?? {} }];
      options = third;
    } else if (first && !Array.isArray(first)) {
      calls = [first];
    }
    if (!Array.isArray(calls)) throw bad("kelvin.apply", "expected a call or a list of calls", 'kelvin.apply([{command: "item.move", args: {...}}])');
    const direct = calls.map((one) => PREVIEWS_FIRST.includes(one?.command) && one.args?.apply === undefined ? { ...one, args: { ...one.args, apply: true } } : one);
    return call("apply", { calls: direct, preview: Boolean(options && options.preview) });
  };

  const packageKinds = {
    chip: { need: ["length", "width", "terminal"], may: ["code", "polarized", "density"] },
    soic: { need: ["pins", "pitch", "body"], unless_land: ["span", "lead_length", "lead_width"], may: ["family", "exposed_pad", "thermal_vias", "land", "density"] },
    sot: { need: ["pins", "pitch", "body"], unless_land: ["span", "lead_length", "lead_width"], may: ["family", "land", "density"] },
    qfp: { need: ["pins", "pitch", "span", "body", "lead_length", "lead_width"], may: ["family", "pins_x", "span_y", "exposed_pad", "thermal_vias", "density"] },
    qfn: { need: ["pins", "pitch", "span", "lead_length", "lead_width"], may: ["family", "pins_x", "span_y", "exposed_pad", "thermal_vias", "density"] },
    bga: { need: ["rows", "columns", "pitch", "body", "ball"], may: ["pad", "depopulated", "density"] },
    dip: { need: ["pins", "pitch", "row_spacing", "body", "pad", "drill"], may: [] },
    connector: { need: ["rows", "columns", "pitch", "body", "pad"], may: ["row_pitch", "drill"] },
  };
  const packageSizes = new Set(["length", "width", "terminal", "pitch", "span", "span_y", "body", "lead_length", "lead_width", "exposed_pad", "row_spacing", "pad", "drill", "ball", "row_pitch"]);
  const packageKeys = (shape) => [...shape.need, ...(shape.unless_land ?? []), ...shape.may];

  const packaged = (raw, problems, path = "package") => {
    const flag = (at, why, reason, allowed) => problems.push({ path: at, reason, why, allowed });
    if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
      flag(path, `${path} is an object: {type: "soic", pins: 8, pitch: 1.27, ...} with sizes in mm`, "wrong_type");
      return undefined;
    }
    const kind = raw.type !== undefined ? raw.type : raw.kind;
    if (raw.type !== undefined && raw.kind !== undefined) flag(`${path}.kind`, `${path}.type and ${path}.kind both name the package type; keep ${path}.type`, "invalid_value");
    const shape = own(packageKinds, kind) ? packageKinds[kind] : undefined;
    if (kind === undefined) flag(`${path}.type`, `${path}.type is missing, use one of ${Object.keys(packageKinds).join(", ")}`, "missing", Object.keys(packageKinds));
    else if (!shape) flag(`${path}.type`, `${path}.type ${shown(kind)} is not a package type, use one of ${Object.keys(packageKinds).join(", ")}`, "invalid_value", Object.keys(packageKinds));
    const known = shape ? packageKeys(shape) : [];
    const made = { type: shape ? kind : undefined };
    const given = new Map();
    for (const [key, value] of Object.entries(raw)) {
      if (key === "type" || key === "kind" || value === undefined) continue;
      const base = key.endsWith("_mm") ? key.slice(0, -3) : undefined;
      const name = shape && known.includes(key) ? key : shape && base !== undefined && packageSizes.has(base) && known.includes(base) ? base : undefined;
      if (name === undefined) {
        if (shape) flag(`${path}.${key}`, `${path}.${key} is not a ${kind} package field${base !== undefined && known.includes(base) ? `, ${base} is not a size so drop the _mm` : ""}`, "unknown_key", known);
        continue;
      }
      if (given.has(name)) flag(`${path}.${name}`, `${path}.${given.get(name)} and ${path}.${key} both set ${name}, give it once as ${name}_mm or ${name}`, "invalid_value");
      else {
        given.set(name, key);
        made[name] = value;
      }
    }
    if (shape) {
      const land = given.has("land");
      for (const key of [...shape.need, ...(land ? [] : (shape.unless_land ?? []))]) {
        if (!given.has(key)) flag(`${path}.${key}`, `${path}.${key} is required${shape.unless_land?.includes(key) ? " without land" : ""} (${packageSizes.has(key) ? `${key}_mm or ${key}` : key})`, "missing");
      }
    }
    return shape ? made : undefined;
  };

  const packageNote = (kind) => {
    const shape = own(packageKinds, kind) ? packageKinds[kind] : undefined;
    if (!shape) return `package.type is one of ${Object.keys(packageKinds).join(", ")}`;
    const need = [...shape.need, ...(shape.unless_land ? [shape.unless_land.join(", ") + " (or land)"] : [])].join(", ");
    return `a ${kind} package takes ${need}${shape.may.length ? `, and optionally ${shape.may.join(", ")}` : ""}. Sizes are mm, as name or name_mm`;
  };

  const refuse = (target, problems, hint) => {
    if (!problems.length) return;
    const said = problems.map((problem) => problem.why);
    const lists = [];
    for (const { path, allowed } of problems) {
      const scope = path.includes(".") ? path.slice(0, path.indexOf(".")) : "part";
      if (allowed && scope === "part" && !lists.length) lists.push([scope, allowed]);
    }
    const known = lists.map(([scope, allowed]) => `${scope} fields: ${allowed.join(", ")}`).join(". ");
    const error = bad(target, said.length === 1 ? said[0] : `${said.length} problems: ${said.map((text, i) => `(${i + 1}) ${text}`).join(" ")}`, known ? `${hint}. ${known}` : hint);
    error.problems = problems.map(({ path, reason, allowed }) => (allowed ? { path, reason, allowed } : { path, reason }));
    error.total = problems.length;
    throw error;
  };

  const createPart = (spec) => {
    const manual = 'kelvin.lib.create({library:"Local",name:"Header",reference:"J",pad:{size_mm:[1.6,1.6],drill_mm:0.8},pins:[{number:1,type:"passive",at_mm:[0,0]}]})';
    const registered = 'kelvin.lib.create({register:true,name:"Probe",reference:"J",package:{type:"connector",rows:2,columns:2,pitch:2.54,body:[5.08,5.08],pad:[1.7,1.7],drill:1},pin_type:"passive",pins:["GND","SDA","SCL","VCC"]})';
    const namedManual = 'kelvin.lib.create({library:"Local",register:true,name:"Header",reference:"J",pad:{size_mm:[1.6,1.6],drill_mm:0.8},pins:[{number:1,type:"passive",at_mm:[0,0]}]})';
    const namedPackage = 'kelvin.lib.create({library:"Local",register:true,name:"Probe",reference:"J",package:{type:"connector",rows:1,columns:2,pitch:2.54,body:[5.08,2.54],pad:[1.7,1.7],drill:1},pin_type:"passive",pins:["A","B"]})';
    if (!spec || typeof spec !== "object" || Array.isArray(spec)) throw bad("kelvin.lib.create", "expected a part object", manual);
    const { library, name, description = "", reference = "U", footprint_library = library, footprint_name = name, pad = {}, pins, pads, package: dimensions, pin_type, register = false, picture, brief, pin1_mark_mm, body_mm, courtyard_mm, symbol_file, footprint_folder, holes = [], keepouts, ...extra } = spec;
    const allowed = ["library", "name", "description", "reference", "footprint_library", "footprint_name", "pad", "pins", "pads", "package", "pin_type", "register", "picture", "brief", "pin1_mark_mm", "body_mm", "courtyard_mm", "symbol_file", "footprint_folder", "holes", "keepouts"];
    const problems = [];
    const flag = (at, why, reason = "invalid_value", options) => problems.push({ path: at, reason, why, allowed: options });
    for (const key of Object.keys(extra)) flag(key, `unknown part field ${key}`, "unknown_key", allowed);
    if (typeof register !== "boolean") flag("register", "register takes true or false");
    if (picture !== undefined && typeof picture !== "boolean") flag("picture", "picture takes true or false");
    if (brief !== undefined && typeof brief !== "boolean") flag("brief", "brief takes true or false");
    let body = dimensions;
    if (dimensions !== undefined) body = packaged(dimensions, problems);
    const named = register === true && library !== undefined;
    if (named) {
      if (typeof library === "string" && !/^[A-Za-z0-9_-]{1,64}$/.test(library)) flag("library", "library names libs/<library>.kicad_sym and libs/<library>.pretty, so it takes 1 to 64 letters, digits, - or _");
      else if (typeof library === "string" && library.toLowerCase() === "kelvin-parts") flag("library", "kelvin-parts belongs to register:true without library. Name another library, or omit library");
      if (spec.footprint_library !== undefined && spec.footprint_library !== library) flag("footprint_library", "register:true with library writes the symbol and the footprint into one library. Omit footprint_library, or give the same name");
    } else if (register === true) {
      if (dimensions === undefined) flag("package", "register:true needs a package, and writes to the project's kelvin-parts library. To write manual pads, name a library: register:true with library", "missing");
      if (spec.footprint_library !== undefined) flag("footprint_library", "footprint_library is not used with register:true, which writes to the project's kelvin-parts library. Omit it");
      if (footprint_name !== name) flag("footprint_name", "footprint_name is not used with register:true, the footprint is named from the package. Omit it");
    }
    if (dimensions !== undefined && (body_mm !== undefined || courtyard_mm !== undefined)) flag("body_mm", "body_mm and courtyard_mm go with manual pads; a package has its own body");
    if (!named && (symbol_file !== undefined || footprint_folder !== undefined)) flag("symbol_file", "symbol_file and footprint_folder go with register:true and library");
    if (!named && keepouts !== undefined) flag("keepouts", "keepouts go with register:true and library");
    const areas = named && keepouts !== undefined ? edges().areasOf(keepouts, (why) => { throw bad("kelvin.lib.create", `keepouts: ${why}`, 'keepouts: [{name:"ANTENNA", box_mm:[-7.5,-10,7.5,-5.5], layers:["F.Cu","B.Cu"]}], in mm from the footprint origin'); }, "kelvin.lib.create", ["*.Cu"], ["tracks", "vias", "pads", "copperpour"]) : undefined;
    const names = register === true && !named ? { name } : { library, name, ...(spec.footprint_library === undefined ? {} : { footprint_library }), ...(spec.footprint_name === undefined ? {} : { footprint_name }) };
    for (const [key, text] of Object.entries(names)) {
      if (typeof text !== "string" || !text.trim() || text.includes(":")) flag(key, key + " must be a nonempty name without a library prefix");
    }
    if (!Array.isArray(pins) || !pins.length) flag("pins", "pins must list the symbol pins");
    if (!pad || typeof pad !== "object" || Array.isArray(pad) || Object.keys(pad).some((key) => !["size_mm", "drill_mm", "shape"].includes(key))) flag("pad", "pad sets defaults for size_mm, drill_mm and shape");
    if (pads !== undefined && !Array.isArray(pads)) flag("pads", "pads must be a list of numbered pads");
    if (dimensions !== undefined && (pads !== undefined || spec.pad !== undefined)) flag("package", "package generates all pads. Omit pad and pads.");
    const positive = (size) => Number.isFinite(size) && size > 0;
    const validDrill = (size) => Array.isArray(size) ? size.length === 2 && size.every(positive) : positive(size);
    if (!Array.isArray(holes) || holes.some((hole) => !Array.isArray(hole?.at_mm) || !validDrill(hole.drill_mm))) flag("holes", "holes lists the plain holes, such as locating pegs: [{at_mm:[3,0],drill_mm:1.1}]; a slot has drill_mm:[width,height]");
    if (dimensions !== undefined && holes.length) flag("holes", "holes go with manual pads: give at_mm and size_mm on each pin instead of package");
    if (dimensions !== undefined && pin1_mark_mm !== undefined) flag("pin1_mark_mm", "pin1_mark_mm goes with manual pads; a package draws its own pin 1 mark");
    if (pin_type !== undefined && (typeof pin_type !== "string" || !pin_type.trim())) flag("pin_type", "pin_type must be an electrical pin type such as passive");
    const layout = [];
    const contacts = [];
    const logical = ["number", "name", "type", "side", "group", "unit", "visible"];
    const physical = ["at_mm", "size_mm", "drill_mm", "shape", "paste"];
    const combined = pads === undefined && dimensions === undefined;
    if (Array.isArray(pins)) {
      pins.forEach((pin, i) => {
        if (dimensions !== undefined && typeof pin === "string") pin = { name: pin };
        const path = `pins[${i}]`;
        if (!pin || typeof pin !== "object" || Array.isArray(pin)) return flag(path, path + " needs a pin object", "wrong_type");
        for (const key of Object.keys(pin)) {
          if (logical.includes(key) || combined && physical.includes(key)) continue;
          const why = physical.includes(key)
            ? (dimensions === undefined ? "put pad geometry in pads only, or omit pads and give it on pins" : "package generates pad geometry")
            : "pin fields are " + logical.join(", ") + (combined ? ", " + physical.join(", ") : "");
          flag(path + "." + key, path + "." + key + ": " + why, "unknown_key");
        }
        if (dimensions === undefined && pin.number === undefined) flag(path + ".number", path + " needs a number when supplying manual pads", "missing");
        if (pin.type === undefined && pin_type !== undefined) pin = { ...pin, type: pin_type };
        if (!pin.type) flag(path + ".type", "give " + path + ".type or set pin_type", "missing");
        if (!combined) return contacts.push(pin);
        const { at_mm, size_mm = pad?.size_mm, drill_mm = pad?.drill_mm, shape = pad?.shape, paste, ...contact } = pin;
        layout.push({ number: contact.number, at_mm, size_mm, drill_mm, shape, paste });
        contacts.push(contact);
      });
    }
    const wantsPackage = register === true || dimensions !== undefined;
    const example = named ? (dimensions === undefined ? namedManual : namedPackage) : registered;
    refuse("kelvin.lib.create", problems, named && dimensions === undefined ? namedManual : wantsPackage ? `${example}. ${packageNote(body?.type ?? dimensions?.type ?? dimensions?.kind)}` : manual);
    if (pads !== undefined) {
      for (const row of pads) layout.push({ ...pad, ...row });
    }
    layout.push(...holes.map(({ at_mm, drill_mm }) => ({ at_mm, drill_mm })));
    if (body?.type === "chip" && (reference === "LED" || reference === "D")) body = { ...body, polarized: true };
    if (body?.type === "dip" && contacts.length === body.pins && contacts.every((p) => p.side === undefined && !p.group && (p.unit ?? 1) === 1 && p.number === undefined)) {
      const half = contacts.length / 2;
      contacts.forEach((pin, i) => { pin.number = String(i + 1); pin.side = i < half ? "left" : "right"; });
      contacts.push(...contacts.splice(half).reverse());
    }
    if (named) return call("part_create", { checked: true, picture, brief, spec: { library, name, footprint_name: spec.footprint_name, description, reference, package: body, pads: body === undefined ? layout : undefined, pin1_mark_mm, body_mm, courtyard_mm, keepouts: areas, symbol_file, footprint_folder, pins: contacts } });
    if (register) return call("part_create", { checked: true, picture, brief, spec: { name, description, reference, package: body, pins: contacts } });
    const footprint = footprint_library + ":" + footprint_name;
    const numbers = contacts.every((pin) => pin.number !== undefined) ? { pin_numbers: contacts.map((pin) => String(pin.number)) } : {};
    try {
      apply([
        { command: "footprint.new", args: { library: footprint_library, name: footprint_name, description, ...(body === undefined ? { pads: layout, pin1_mark_mm, body_mm, courtyard_mm } : { package: body, ...numbers }) } },
        { command: "lib_symbol.from_pins", args: { library, name, reference, description, pins: contacts, footprint } },
      ]);
    } catch (error) {
      const unknown = error instanceof KelvinError && (/^no footprint library table names the library "(.*)"/.exec(error.cause) ?? /^no symbol library is named "(.*)"/.exec(error.cause));
      if (!unknown) throw error;
      const own = `to create the library "${unknown[1]}" in this project and add this part, repeat the call with register:true and keep library: "${unknown[1]}"; that writes libs/${unknown[1]}.kicad_sym and libs/${unknown[1]}.pretty and adds both library table rows, and nothing is written until you do`;
      const note = body === undefined
        ? `${own}; or name a library the project already registers (kelvin.lib.libraries() lists them)`
        : `${own}. To register kelvin-parts instead, repeat the call with register:true and without library, footprint_library and footprint_name`;
      throw bad("kelvin.lib.create", `the project does not register a library named "${unknown[1]}", so nothing was created`, note);
    }
    const part = { symbol: library + ":" + name, footprint, pins: contacts.length };
    if (picture) part.picture = call("editor_sheet", [part.symbol, footprint]);
    if (body !== undefined) return { ...part, package: body.type };
    return brief ? { ...part, pads: layout.length } : { ...part, pads: layout.length, outline: body_mm === undefined ? "pad bounds" : "body", courtyard_mm: courtyard_mm ?? 0.25 };
  };

  const createSpec = (options) => {
    const spec = options?.spec;
    if (!spec || typeof spec !== "object" || Array.isArray(spec) || spec.package === undefined) return options ?? {};
    const problems = [];
    const body = packaged(spec.package, problems);
    refuse("kelvin.parts.create", problems, packageNote(spec.package?.type ?? spec.package?.kind));
    return { ...options, spec: { ...spec, package: body } };
  };

  const attempt = (body) => {
    const mark = call("mark");
    let value;
    try {
      value = body();
      if (value && typeof value.then === "function") throw new TypeError("kelvin.attempt takes a function that is not async");
    } catch (error) {
      call("rewind", { mark });
      if (error instanceof KelvinError) return { ok: false, error };
      throw error;
    }
    if (value === false) {
      call("rewind", { mark });
      return { ok: false, value };
    }
    call("release", { mark });
    return { ok: true, value };
  };

  const own = (map, key) => typeof key === "string" && Object.prototype.hasOwnProperty.call(map, key);
  const hide = (target, values) => {
    for (const [name, value] of Object.entries(values)) Object.defineProperty(target, name, { value, writable: true, configurable: true, enumerable: false });
    return target;
  };

  const kinds = { part: "part", symbol: "symbol", power: "power", powers: "power", pad: "pad", net: "net", track: "track", via: "via", zone: "zone", shape: "shape", graphic: "shape", graphics: "shape", text: "text", texts: "text", footprint: "part", footprints: "part", parts: "part", component: "part", components: "part", symbols: "symbol", pads: "pad", pin: "pin", pins: "pin", label: "label", labels: "label", sheet: "sheet", sheets: "sheet", field: "field", fields: "field", nets: "net", tracks: "track", segment: "track", segments: "track", vias: "via", hole: "hole", holes: "hole", zones: "zone", keepout: "zone", keepouts: "zone", shapes: "shape", wire: "wire", wires: "wire", junction: "junction", junctions: "junction", sheet_pin: "sheet_pin", sheet_pins: "sheet_pin", sheetpin: "sheet_pin", group: "group", groups: "group" };
  const plural = { part: "parts", symbol: "symbols", power: "powers", pad: "pads", net: "nets", track: "tracks", via: "vias", hole: "holes", zone: "zones", shape: "shapes", text: "texts", pin: "pins", label: "labels", sheet: "sheets", field: "fields", wire: "wires", junction: "junctions", sheet_pin: "sheet_pins", group: "groups" };
  const columns = { rotation: "rot", orientation: "rot", reference: "ref", position: "at", pos: "at", width_mm: "width", diameter: "size", netname: "net" };
  const refAliases = ["reference", "refs", "part", "component", "parts"];
  const padPattern = /^[A-Za-z]+[0-9]+[.:][A-Za-z0-9]+$/;
  const idPattern = /^(id:)?(#[0-9a-fA-F]{4,}|[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12})$/;

  const inNm = (point) => {
    const pair = Array.isArray(point) ? point : [point?.x, point?.y];
    return pair.map((v) => {
      if (!Number.isInteger(v)) throw bad("kelvin.board.zonesAt", `${v} is not a whole number of nanometres`, "board coordinates are whole nanometres; write 12.5 mm as 12500000, or round");
      if (v !== 0 && Math.abs(v) < 1000) throw bad("kelvin.board.zonesAt", `${v} looks like millimetres`, "this looks like millimetres; zonesAt takes nanometres, write 50 mm as 50000000");
      return v;
    });
  };

  const item = (id) => (Array.isArray(id) ? id.map(item) : call("item", { id }));

  const filterKey = (kind) => {
    if (["net", "zone", "label", "wire"].includes(kind)) return "net";
    if (kind === "power") return "value";
    if (kind === "shape") return "layer";
    if (kind === "text" || kind === "sheet_pin") return "text";
    if (kind === "group") return "name";
    return "ref";
  };

  const noRatsnest = () => bad("kelvin.find", "ratsnest is not a kind of row; the open connections of a net come from kelvin.board.opens()", 'kelvin.board.opens({net: "GND"}) lists each open connection with both ends; kelvin.board.opens() covers every net');

  const filterOf = (first, second) => {
    const shape = 'kelvin.find({kind: "pad", ref: "U1"}), kelvin.find("track", {net: "GND"})';
    let given = first ?? {};
    if (typeof given === "string") {
      if (own(kinds, given)) {
        const rest = typeof second === "string" ? { [filterKey(kinds[given])]: second } : (second ?? {});
        given = { ...rest, kind: given };
      } else if (/^[A-Za-z]+[0-9*?]/.test(given)) {
        given = { ...(second ?? {}), ref: given };
      } else if (given === "ratsnest" || given === "ratsnests") {
        throw noRatsnest();
      } else {
        throw bad("kelvin.find", `${shown(given)} is neither a kind nor a reference`, shape);
      }
    }
    if (typeof given !== "object" || Array.isArray(given)) throw bad("kelvin.find", `expected an object of filters, got ${shown(given)}`, shape);
    const filter = { ...given };
    const take = (name) => {
      const value = filter[name];
      delete filter[name];
      return value;
    };
    const into = (name, from) => {
      if (filter[from] === undefined) return;
      if (filter[name] !== undefined) throw bad("kelvin.find", `${from} and ${name} both say which ${name}`, `pass ${name} alone`);
      filter[name] = take(from);
    };
    into("kind", "type");
    for (const alias of refAliases) into("ref", alias);
    for (const alias of ["pad", "pin"]) {
      if (filter.kind === "pin" || filter.kind === "pins") break;
      const drilled = kinds[filter.kind] === "hole";
      const value = take(alias);
      if (value === undefined) continue;
      const text = String(value);
      const name = text.includes(".") || text.includes(":") || filter.ref === undefined ? text : `${filter.ref}.${text}`;
      if (filter.ref !== undefined && !name.startsWith(`${filter.ref}.`) && !name.startsWith(`${filter.ref}:`)) throw bad("kelvin.find", `ref ${shown(filter.ref)} and ${alias} ${shown(value)} name different parts`, 'kelvin.find({kind: "pad", ref: "U1.14"})');
      filter.ref = name;
      if (!drilled) filter.kind = "pad";
    }
    if (own(kinds, filter.kind)) filter.kind = kinds[filter.kind];
    if (filter.name !== undefined && filter.kind !== "pin") into(filterKey(filter.kind), "name");
    if (filter.kind === "label") into("net", "text");
    if (typeof filter.ref === "string" && padPattern.test(filter.ref) && (filter.kind === undefined || filter.kind === "pad" || filter.kind === "hole")) {
      filter.kind ??= "pad";
      filter.ref = filter.ref.replace(":", ".");
    }
    const every = ["detail", "all", "full"].map(take).includes(true) || filter.fields === true || filter.fields === "all" || filter.fields === "*";
    if (typeof filter.fields === "boolean") delete filter.fields;
    if (every) filter.fields = ["*"];
    if (filter.near && typeof filter.near === "object" && !Array.isArray(filter.near) && typeof filter.near.x === "number" && typeof filter.near.y === "number") filter.near = [filter.near.x, filter.near.y];
    if (typeof filter.fields === "string") filter.fields = filter.fields.split(/[ ,]+/).filter(Boolean);
    if (Array.isArray(filter.fields)) {
      const kind = filter.kind ?? "part";
      const names = filter.fields.map((name) => (own(columns, name) ? columns[name] : name));
      filter.fields = names.flatMap((name) => {
        if (kind === "pad" && (name === "pin" || name === "number")) return ["pad"];
        if (["pad", "via", "zone", "hole"].includes(kind) && name === "layer") return ["layers"];
        if (kind === "hole" && ["size", "width", "diameter", "dia"].includes(name)) return ["drill"];
        if (kind === "pad" && name === "size") return ["w", "h"];
        if (kind === "part" && name === "layer") return ["side"];
        if (kind === "net" && name === "name") return ["net"];
        return [name];
      });
      if (kind === "pad" && !filter.fields.includes("pad") && !filter.fields.includes("*")) filter.fields.unshift("pad");
    }
    return filter;
  };

  const known = new Set(["id", "ref", "value", "footprint", "fields", "x", "y", "rot", "side", "x1", "y1", "x2", "y2", "xm", "ym", "w", "h", "courtyard", "locked", "dnp", "in_bom", "on_board", "in_pos", "in_sim", "sheet", "symbol", "pad", "net", "layer", "layers", "size", "width", "drill", "type", "shape", "class", "pads", "unrouted", "priority", "text", "scope", "page", "file", "parts", "labels", "field", "on", "shown", "name", "number", "pin", "unit", "dist", "selector", "loose", "gap", "points", "closed", "filled", "reference", "kind", "length", "mid", "keepout", "members", "thickness", "bold", "italic", "uuid", "toJSON", "__kind", "__document", "source", "number", "on", "sheet", "net", "field", "ref", "x", "y", "then", "constructor", "at", "rule", "severity", "items", "n", "pages", "polarity", "roundness", "thickness", "angle"]);
  const middle = (row) => (typeof row.x === "number" ? [row.x, row.y] : typeof row.x1 === "number" ? [(row.x1 + row.x2) / 2, (row.y1 + row.y2) / 2] : undefined);
  const spelled = {
    name: (row, kind) => ({ net: row.net, zone: row.net, track: row.net, via: row.net, label: row.text, text: row.text, sheet: row.sheet, pad: row.pad, hole: row.pad })[kind] ?? row.ref,
    netname: (row) => row.net, net_name: (row) => row.net, designator: (row) => row.ref, refdes: (row) => row.ref,
    angle: (row) => row.rot, rotation: (row) => row.rot, orientation: (row) => row.rot, uuid: (row) => row.id,
    at: middle, pos: middle, position: middle, at_mm: middle, diameter: (row) => row.size, diameter_mm: (row) => row.size, drill_mm: (row) => row.drill, width_mm: (row) => row.width, size_mm: (row) => row.size,
  };
  const flawSpelled = {
    on: (row) => (row.items ?? []).map((one) => one.text).filter(Boolean).join(" | "),
    message: (row) => row.text, description: (row) => row.text, detail: (row) => row.text, type: (row) => row.rule, code: (row) => row.rule, pos: (row) => row.at, position: (row) => row.at, at_mm: (row) => row.at, x: (row) => row.at?.[0], y: (row) => row.at?.[1],
    refs: (row) => [...new Set((row.items ?? []).map((one) => one.reference).filter(Boolean))], nets: (row) => [...new Set((row.items ?? []).map((one) => one.net).filter(Boolean))],
  };
  const BOARD_ROWS = {
    part: ["ref", "value", "footprint", "x", "y", "rot", "angle", "side", "layer", "locked", "dnp", "pads", "x1", "y1", "x2", "y2", "id", "sheet_path", "models", "courtyard"],
    symbol: ["ref", "value", "footprint", "x", "y", "rot", "angle", "dnp", "unit", "lib", "id", "sheet"],
    pad: ["net", "x", "y", "w", "h", "drill", "shape", "type", "number", "pad", "ref", "side", "layers", "id"],
    pin: ["net", "name", "type", "x", "y", "unit", "ref", "pin", "number", "id", "sheet"],
    hole: ["x", "y", "drill", "shape", "net", "type", "pad", "ref", "plated", "layers", "id"],
  };
  const HELD = Symbol("held");
  const accessors = new Map();
  const accessor = (kind, name) => {
    const key = `${kind} ${name}`;
    let made = accessors.get(key);
    if (!made) accessors.set(key, made = {
      enumerable: true, configurable: true,
      get() { return this[HELD][name]; },
      set(next) {
        if (next === this[HELD][name]) return;
        let entry = assigned.get(this);
        if (!entry) assigned.set(this, entry = { taken: patcher().snapshot(this), change: {}, at: `${kind} ${this.ref ?? this.text ?? this.name ?? this.id}` });
        entry.change[name] = next;
        this[HELD][name] = next;
      },
    });
    return made;
  };
  const settable = (kind, value) => {
    const names = value.__document !== undefined ? Object.keys(value).filter((name) => name !== "id") : BOARD_ROWS[kind] ?? fields().writable(kind, value);
    const held = Object.getOwnPropertyDescriptor(value, HELD)?.value ?? {};
    if (!Object.hasOwn(value, HELD)) Object.defineProperty(value, HELD, { value: held });
    for (const name of names) {
      const slot = Object.getOwnPropertyDescriptor(value, name);
      if (!slot || !("value" in slot) || !slot.enumerable) continue;
      held[name] = slot.value;
      Object.defineProperty(value, name, accessor(kind, name));
    }
  };
  const told = new Set();
  const shapes = new Map();
  const forgiving = (kind, names) => {
    if (!shapes.has(kind)) {
      shapes.set(kind, new Proxy(Object.prototype, {
        get(base, key, row) {
          if (typeof key !== "string" || key in base) return Reflect.get(base, key, row);
          if (own(names, key)) return names[key](row, kind);
          if (!known.has(key) && !told.has(kind + key)) {
            told.add(kind + key);
            log(`a ${kind} row has no "${key}"; it has ${Object.getOwnPropertyNames(row).slice(0, 30).join(", ")}`);
          }
          return undefined;
        },
        set(base, key, value, row) {
          Object.defineProperty(row, key, { value, writable: true, enumerable: true, configurable: true });
          return true;
        },
      }));
    }
    return shapes.get(kind);
  };

  const row = (kind, value) => {
    const numbered = kind === "pin" ? "pin" : kind === "pad" || kind === "hole" ? "pad" : undefined;
    if (numbered && typeof value[numbered] === "string" && value[numbered].includes(".")) {
      const { [numbered]: name, ref: given, ...rest } = value;
      const ref = given ?? name.slice(0, name.lastIndexOf("."));
      const number = name.slice(ref.length + 1);
      for (const old of ["ref", ...Object.keys(value)]) delete value[old];
      Object.assign(value, { ref, [numbered]: number }, rest);
      hide(value, { ...(kind === "pin" ? {} : { name }), number, [numbered === "pin" ? "pad" : "pin"]: number, reference: ref });
    }
    if ((kind === "part" || kind === "symbol" || kind === "power") && value.ref !== undefined) hide(value, { reference: value.ref });
    if (kind === "net" && value.net !== undefined) hide(value, { name: value.net });
    hide(value, { __kind: kind });
    if (!building) settable(kind, value);
    return Object.setPrototypeOf(value, forgiving(kind, spelled));
  };

  const found = (reply, kind, name) => {
    const rows = reply[name].map((value) => row(kind, value));
    const plain = rows.slice();
    const body = { ...reply, [name]: plain };
    return hide(rows, {
      kind,
      matches: reply.matches,
      showing: reply.showing,
      next_from: reply.next_from,
      [name]: plain,
      items: plain,
      rows: plain,
      toJSON: () => reply.matches === rows.length ? rows.slice() : { ...body, [name]: rows.slice() },
    });
  };

  const defaults = { part: ["ref", "value", "x", "y", "side"], pad: ["pad", "net", "x", "y"], symbol: ["ref", "value", "sheet", "x", "y"], pin: ["pin", "name", "net", "type"], label: ["text", "scope", "sheet"], sheet: ["sheet", "page", "file", "parts", "labels"], field: ["ref", "field", "text", "sheet"] };

  const shownColumns = {
    ...defaults, net: ["net", "pads", "unrouted"], track: ["net", "layer", "width", "x1", "y1", "x2", "y2", "xm", "ym"], via: ["net", "x", "y", "size", "drill"],
    hole: ["type", "pad", "net", "x", "y", "drill", "shape"], zone: ["net", "layers", "priority"], shape: ["layer", "shape", "width", "x1", "y1", "x2", "y2", "loose", "gap"], text: ["text", "layer", "x", "y", "size"],
    wire: ["sheet", "x1", "y1", "x2", "y2"], junction: ["sheet", "x", "y"], sheet_pin: ["sheet", "text", "shape", "x", "y"], group: ["name", "members", "on"], power: ["ref", "value", "sheet", "x", "y"], field: ["on", "ref", "field", "text", "sheet", "shown", "x", "y"],
  };

  const identityFields = kind => {
    if (kind === "net") return ["net"];
    if (kind === "field") return ["id", "sheet", "field"];
    if (["symbol", "power", "label", "wire", "junction", "sheet_pin", "group"].includes(kind)) return ["id", "sheet"];
    if (kind === "pin") return ["id", "ref"];
    return ["id"];
  };

  const words = new Set(["ref", "pad", "net", "value", "footprint", "name", "text", "layer", "side", "sheet", "type", "shape", "class"]);
  const worded = (rows) => {
    for (const row of rows) for (const key of words) if (row[key] === null) row[key] = "";
    return rows;
  };
  const findOne = (filter, merging) => {
    const wanted = filter.kind ?? "part";
    const asked = Array.isArray(filter.fields) ? filter.fields : null;
    if (!asked?.length && own(shownColumns, wanted)) {
      const reply = call("find", { ...filter, fields: ["*"] });
      const name = plural[wanted];
      worded(reply[name]);
      const arcs = reply[name].some((one) => one.xm != null);
      const loose = reply[name].some((one) => one.loose != null);
      const kept = shownColumns[wanted].filter((key) => (arcs || (key !== "xm" && key !== "ym")) && (loose || (key !== "loose" && key !== "gap")));
      for (const one of reply[name]) {
        const visible = one.on === "board" && (wanted === "text" || wanted === "field") ? [...kept, "thickness"] : kept;
        for (const [key, value] of Object.entries(one)) if (!visible.includes(key) && key !== "dist" && key !== "selector") hide(one, { [key]: value });
      }
      return found(reply, wanted, name);
    }
    const identity = merging ? identityFields(wanted) : own(defaults, wanted) ? ["id"] : [];
    const fields = asked?.length ? asked : defaults[wanted];
    const quiet = fields && !fields.includes("*") ? identity.filter(key => !fields.includes(key)) : [];
    const sent = quiet.length ? { ...filter, fields: [...fields, ...quiet] } : filter;
    const reply = call("find", sent);
    const name = plural[wanted] ?? "parts";
    worded(reply[name]);
    if (quiet.length) {
      for (const one of reply[name]) {
        for (const key of quiet) hide(one, { [key]: one[key] });
      }
    }
    return found(reply, wanted, name);
  };

  const find = (first, second) => {
    if (typeof first === "string" && idPattern.test(first)) return item(first);
    const filter = filterOf(first, second);
    const schematic = ["symbol", "pin", "wire", "label", "sheet", "power", "junction", "sheet_pin"];
    const board = ["part", "via", "hole", "track", "pad", "net", "zone", "shape"];
    if ((filter.document === "schematic" && schematic.includes(filter.kind)) ||
        (filter.document === "board" && board.includes(filter.kind))) delete filter.document;
    if (filter.kind === "ratsnest" || filter.kind === "ratsnests") throw noRatsnest();
    if (filter.kind === "violation" || filter.kind === "violations") {
      throw bad("kelvin.find", "Use kelvin.drc() for board violations or kelvin.erc() for schematic violations.", "For a full review return kelvin.inspect({refill:true}).");
    }
    if (typeof filter.document === "string" && !filter.document.includes(":") && ["text", "field", "group"].includes(filter.kind)) delete filter.document;
    if (filter.document !== undefined) {
      const reply = libraries().find(filter);
      return found(reply, filter.kind === "keepout" ? "zone" : filter.kind, "rows");
    }
    const ids = filter.id ?? filter.ids ?? (typeof filter.ref === "string" && idPattern.test(filter.ref) ? filter.ref : undefined);
    if (ids !== undefined) {
      const list = (Array.isArray(ids) ? ids : [ids]).map(item);
      return hide(list, { matches: list.length, items: list, rows: list });
    }
    return findFiltered(filter);
  };

  const findFiltered = ({ quiet, ...filter }, nested = false) => {
    for (const name of ["ref", "net", "value"]) {
      const many = Array.isArray(filter[name]) ? filter[name] : name === "ref" && typeof filter[name] === "string" && filter[name].includes(",") ? filter[name].split(",").map((part) => part.trim()).filter(Boolean) : null;
      if (!many) continue;
      const { from = 0, limit = Number.MAX_SAFE_INTEGER, ...rest } = filter;
      if (!Number.isSafeInteger(from) || from < 0 || !Number.isSafeInteger(limit) || limit < 1) {
        throw bad("kelvin.find", "from must be a nonnegative integer and limit a positive integer", "kelvin.find({from: 0, limit: 10})");
      }
      const kind = filter.kind ?? "part";
      const keys = identityFields(kind);
      const seen = new Set();
      const merged = [];
      for (const one of many) {
        for (const item of findFiltered({ ...rest, [name]: one, quiet }, true)) {
          const key = keys.length === 1 ? item[keys[0]] : JSON.stringify(keys.map(key => item[key]));
          if (seen.has(key)) continue;
          seen.add(key);
          merged.push(item);
        }
      }
      if (merged.every(item => typeof item.dist === "number")) merged.sort((a, b) => a.dist - b.dist);
      const rows = merged.slice(from, from + limit);
      const matches = merged.length;
      const reply = { kind, matches, [plural[kind]]: rows };
      if (rows.length < matches) reply.showing = `${rows.length} of ${matches}`;
      if (from + rows.length < matches) reply.next_from = from + rows.length;
      return found(reply, kind, plural[kind]);
    }
    const reply = findOne(filter, nested);
    if (reply.matches === 0 && typeof filter.ref === "string" && filter.net === undefined && ["net", "track", "via"].includes(filter.kind)) {
      const { ref, ...rest } = filter;
      const byName = findOne({ ...rest, net: ref }, nested);
      if (byName.matches > 0) return byName;
    }
    if (reply.matches === 0 && !quiet) {
      const asked = ["ref", "net", "value"].filter((name) => typeof filter[name] === "string" && !/[*?]/.test(filter[name])).map((name) => `${name} ${shown(filter[name])}`);
      const owned = ["pad", "pin", "hole"].includes(filter.kind) && typeof filter.ref === "string" && filter.net === undefined && findOne({ kind: filter.kind === "pin" ? "symbol" : "part", ref: filter.ref, fields: ["ref"] }, nested).matches > 0;
      if (asked.length && !owned) log(`kelvin.find: no ${filter.kind ?? "part"} matches ${asked.join(", ")}; check the spelling with kelvin.find({kind: "net"}) or {kind: "part"}`);
    }
    return reply;
  };
  const connections = (options = {}) => call("connections", options);
  const documents = () => query("summary").documents;
  const items = (filter) => call("items", filter ?? {});
  const parts = (kind) => (refs) => call("parts", { kind, refs: refs ?? null });
  const footprints = parts("footprint");
  const symbols = parts("symbol");
  const footprint = (ref) => {
    const hits = footprints(ref);
    if (hits.length !== 1) throw bad("kelvin.footprint", `${shown(ref)} names ${hits.length} footprints`, "use kelvin.footprints for lists");
    return hits[0];
  };
  const properties = (id) => call("properties", { id });
  const pads = (refs) => call("pads", { refs: refs ?? null });
  const report = (check) => (options) => {
    const { parts, ...rest } = options ?? {};
    const reply = call("report", { check, options: rest });
    if (parts) {
      const named = new RegExp(`(?:\\bof|\\bFootprint|\\bSymbol) (?:${[parts].flat().map((ref) => String(ref).replace(/[^\w]/g, "\\$&")).join("|")})(?![\\w-])`);
      for (const list of ["violations", "unconnected", "parity"]) reply[list] = reply[list]?.filter((one) => (one.items ?? []).some((item) => named.test(item.text)));
      const of = (severity) => [...reply.violations, ...reply.unconnected, ...reply.parity].filter((one) => one.severity === severity).length;
      [reply.errors, reply.warnings, reply.exclusions] = [of("error"), of("warning"), of("exclusion")];
    }
    const groups = new Map();
    for (const violation of [...reply.violations, ...reply.unconnected, ...reply.parity]) {
      Object.setPrototypeOf(violation, forgiving("violation", flawSpelled));
      const key = `${violation.severity} ${violation.rule}`;
      let group = groups.get(key);
      if (!group) {
        group = hide({ rule: violation.rule, severity: violation.severity, count: 0 }, { violations: [] });
        groups.set(key, group);
      }
      group.count += 1;
      group.violations.push(violation);
    }
    const { errors, warnings, exclusions, ...lists } = reply;
    return { errors, warnings, exclusions, rules: [...groups.values()], ...lists };
  };
  const drc = Object.freeze(Object.assign(report("drc"), { local: (options) => call("drc_local", options ?? {}) }));

  const copperState = () => {
    const { rules, not_checked, next_from, incomplete } = call("drc_local", { identities: true, every: true });
    const nets = opens({ limit: 0 }).nets;
    const issues = new Map();
    for (const { severity, rule, violations } of rules) {
      for (const { uuids, x, y, detail } of violations) {
        const key = JSON.stringify([severity, rule, uuids, x, y, detail]);
        issues.set(key, (issues.get(key) ?? 0) + 1);
      }
    }
    const limited = rules.filter(row => row.capped || row.violations.length !== row.count);
    const blocked = not_checked || incomplete
      || (limited.length ? "DRC report limit reached for " + limited.map(row => row.rule).join(", ") : next_from != null ? "DRC results continue at " + next_from : undefined);
    const regression = next => {
      if (blocked || next.blocked) return blocked || next.blocked;
      for (const [name, count] of Object.entries(next.nets)) {
        if (count > (nets[name] ?? 0)) return "new open on " + name;
      }
      for (const [key, count] of next.issues) {
        if (count > (issues.get(key) ?? 0)) return "new DRC finding for " + JSON.parse(key)[1];
      }
    };
    return { rules, complete: !blocked, blocked, issues, nets, regression, accepts: next => !regression(next) };
  };

  const relievePour = (net, ids, given, layers, bridge, note, auto = false) => {
    const zoneText = query("item", { document: "board", id: ids[0] }).text;
    const current = tag => Number(zoneText.match(new RegExp(`\\(${tag} ([\\d.]+)\\)`))?.[1]);
    const gap = current("thermal_gap");
    const width = current("thermal_bridge_width");
    const owner = violation => ids.findIndex(id => violation.uuids?.includes(id));
    const ours = violation => owner(violation) >= 0;
    const measure = (initial = false) => {
      const copper = copperState();
      const rules = copper.rules;
      const rows = rules.filter(row => row.rule === "starved_thermal").flatMap(row => row.violations).filter(ours)
        .map(row => ({ ...row, zone: owner(row), pad: String(row.items).split(", ").pop() }));
      if (initial && !rows.length) return;
      const pads = [...find({ kind: "pad", fields: ["pad", "net", "layers", "x", "y", "w", "h"], limit: 1000000 })].filter(pad => pad.net === net);
      const reached = call("zones_at", { points: pads.map(pad => [units.mm(pad.x), units.mm(pad.y)]) })
        .flatMap((hits, at) => hits.filter(hit => hit.net === net && pads[at].layers.split(" ").includes(hit.layer)).map(hit => `${at} ${hit.layer}`));
      return {
        starved: rows.length,
        rows,
        pads,
        copper,
        reached,
      };
    };
    const base = measure(true);
    if (!base) return;
    const noWorse = next => {
      const reached = new Set(next.reached);
      return base.copper.accepts(next.copper)
        && base.reached.every(pad => reached.has(pad));
    };
    const safe = next => !next.starved && noWorse(next);
    const tighter = (value, key, floor) => given[key] !== undefined ? [value]
      : [...new Set([1, 0.7, 0.5].map(factor => Math.max(units.mm(value * factor), units.mm(Math.min(value, floor)))))].map(units.toMm);
    const gaps = tighter(gap, "thermal_gap", 0.25);
    const widths = tighter(width, "spoke_width", current("min_thickness"));
    const choices = gaps.flatMap((g, i) => widths.map((w, j) => ({ g, w, step: i + j }))).filter(choice => choice.step).sort((a, b) => a.step - b.step);
    const refill = () => {
      const fill = apply("zone.fill", {}).output?.[0];
      return fill?.refused?.length === 0 && fill.refill_converged === true;
    };
    const tune = ({ g, w }) => {
      apply("board.edit_zone", { selection: ids, thermal_gap: units.mm(g), spoke_width: units.mm(w) });
      return refill();
    };
    const until = Date.now() + 20000;
    for (const choice of choices) {
      if (!base.copper.complete || Date.now() > until) break;
      if (!attempt(() => tune(choice) && safe(measure())).ok) continue;
      note(`kelvin.board.pour: ${net} thermal reliefs use gap ${choice.g} mm and spokes ${choice.w} mm, not ${gap} and ${width}, to clear ${base.starved} starved_thermal. DRC checked.`);
      return;
    }
    const zones = ids.map((id, i) => {
      const text = query("item", { document: "board", id }).text;
      const pieces = text.split("(filled_polygon").slice(1).map(part => [...part.matchAll(/\(xy (-?[\d.]+) (-?[\d.]+)\)/g)].map(match => [Number(match[1]), Number(match[2])]));
      return { layer: layers[i], text, pieces, main: pieces.reduce((best, piece) => area(piece) > area(best) ? piece : best, []) };
    });
    const added = bridge && base.copper.complete && bridgePads(net, base, zones, measure, noWorse, refill, until);
    if (added) {
      note(`kelvin.board.pour: added ${added.map(link => `a ${link.kind} at ${link.pad} ${link.layer}`).join(", ")} to clear ${base.starved} starved_thermal on ${net}; thermal settings are unchanged. DRC checked.`);
      return { bridges: added.map(({ kind, pad, layer }) => ({ kind, pad, layer })) };
    }
    const solid = (auto || (bridge && base.rows.every(onIsland))) && base.copper.complete ? solidPads(base, ids, measure, noWorse, refill) : null;
    if (solid) {
      note(`kelvin.board.pour: ${net} pads ${solid.join(", ")} connect solid, not by thermal spokes, to clear ${base.starved} starved_thermal. DRC checked.`);
      return { solid_pads: solid };
    }
    const held = base.rows.map(row => ({ pad: row.pad, layer: zones[row.zone].layer, at_mm: [row.x, row.y], cause: String(row.detail).match(/\(layer [^;)]+; (.*)\)$/)?.[1] ?? row.detail }));
    note(`kelvin.board.pour: ${base.starved} starved_thermal remain on ${net}: ${held.slice(0, 8).map(one => `${one.pad} ${one.layer} (${one.cause})`).join(", ")}. ${bridge ? "No checked adjustment cleared them all." : "Set bridge:true to try checked tracks or vias."}${held.some(onIsland) ? " An isolated island needs a second ground connection: a via from that pour piece to another pour of the net." : ""}${held.every(onIsland) ? "" : " A short spoke count needs another open side: move that footprint or the copper beside it."}`);
    return { starved_thermal: held };
  };

  const inside = ([x, y], outline) => outline.reduce((odd, [xi, yi], i) => {
    const [xj, yj] = outline.at(i - 1);
    return yi > y !== yj > y && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi ? !odd : odd;
  }, false);
  const area = outline => Math.abs(outline.reduce((sum, [x, y], i) => sum + outline.at(i - 1)[0] * y - x * outline.at(i - 1)[1], 0));
  const boxDistance = ([x, y], pad) => Math.hypot(Math.max(Math.abs(x - pad.x) - pad.w / 2, 0), Math.max(Math.abs(y - pad.y) - pad.h / 2, 0));

  const onTrack = ([x, y], track) => {
    const [dx, dy] = [track.x2 - track.x1, track.y2 - track.y1];
    const along = Math.max(0, Math.min(1, ((x - track.x1) * dx + (y - track.y1) * dy) / (dx * dx + dy * dy || 1)));
    return Math.hypot(x - track.x1 - along * dx, y - track.y1 - along * dy) <= track.width / 2;
  };

  const onIsland = violation => String(violation.detail ?? violation.cause).includes("isolated island");

  const spokeLinks = (row, pad, zone, others, pads, routed) => {
    const value = tag => Number(zone.text.match(new RegExp(`\\(${tag} ([\\d.]+)\\)`))?.[1]);
    const gap = value("thermal_gap");
    const centre = [pad.x, pad.y];
    const rays = [0, 90, 180, 270, 45, 135, 225, 315].map(degrees => {
      const u = [Math.cos(degrees * Math.PI / 180), Math.sin(degrees * Math.PI / 180)];
      const edge = Math.min(pad.w / 2 / Math.abs(u[0]), pad.h / 2 / Math.abs(u[1]));
      return distance => [pad.x + u[0] * (edge + distance), pad.y + u[1] * (edge + distance)];
    });
    const covered = point => zone.pieces.some(piece => inside(point, piece)) || routed.some(track => track.layer === zone.layer && onTrack(point, track));
    const nm = point => point.map(units.mm);
    const tracks = onIsland(row) ? [] : [value("thermal_bridge_width"), value("min_thickness")].flatMap(width => rays.flatMap(at => {
      if (covered(at(gap / 2))) return [];
      const end = [0.25, 0.6, 1.2].map(past => at(gap + past)).find(point => inside(point, zone.main));
      if (!end) return [];
      return [{ kind: "track", pad: row.pad, layer: zone.layer, clear: () => true, command: "board.add_track", args: { layer: zone.layer, start: nm(centre), end: nm(end), width: units.mm(width) } }];
    }));
    const touched = zone.pieces.filter(piece => rays.some(at => inside(at(gap + 0.1), piece)));
    const grid = [];
    for (let dx = -4; dx <= 4; dx += 0.25) {
      for (let dy = -4; dy <= 4; dy += 0.25) {
        const point = [pad.x + dx, pad.y + dy];
        if (pads.every(other => boxDistance(point, other) >= 0.5)) grid.push(point);
      }
    }
    grid.sort((a, b) => Math.hypot(a[0] - pad.x, a[1] - pad.y) - Math.hypot(b[0] - pad.x, b[1] - pad.y));
    const hits = call("zones_at", { points: grid.map(nm) });
    const apart = [];
    for (const [i, spot] of grid.entries()) {
      if (apart.length === 8) break;
      const layered = layer => hits[i].some(hit => hit.net === pad.net && (hit.layer === zone.layer) === layer);
      if (layered(true) && layered(false) && apart.every(([x, y]) => Math.hypot(spot[0] - x, spot[1] - y) >= 0.75)
        && touched.some(piece => inside(spot, piece)) && others.some(other => inside(spot, other.main))) apart.push(spot);
    }
    const vias = apart.map(spot => {
      const at = nm(spot);
      const clear = () => {
        const via = [...find({ kind: "via", fields: ["x", "y", "size"], limit: 1000000 })].find(one => units.mm(one.x) === at[0] && units.mm(one.y) === at[1]);
        return via !== undefined && pads.every(other => boxDistance(spot, other) >= via.size / 2 + 0.15);
      };
      return { kind: "via", pad: row.pad, layer: zone.layer, clear, command: "board.add_via", args: { at } };
    });
    return [...tracks, ...vias];
  };

  const solidPads = (base, ids, measure, noWorse, refill) => {
    const pads = new Set();
    const names = new Set();
    const done = attempt(() => {
      let after = base;
      for (let round = 0; after.starved && round < 4; round += 1) {
        const found = after.rows.flatMap(row => (row.uuids ?? []).filter(uuid => !ids.includes(uuid) && !pads.has(uuid)));
        if (!found.length) return false;
        for (const uuid of found) pads.add(uuid);
        for (const row of after.rows) names.add(row.pad);
        apply("board.set_pad_properties", { selection: [...pads], zone_connection: "solid" });
        if (!refill()) return false;
        after = measure();
      }
      return after.starved === 0 && noWorse(after);
    });
    return done.ok ? [...names] : null;
  };

  const bridgePads = (net, base, zones, measure, noWorse, refill, until) => {
    const links = row => {
      const routed = [...find({ kind: "track", fields: ["net", "layer", "x1", "y1", "x2", "y2", "width"], limit: 1000000 })].filter(track => track.net === net);
      const zone = zones[row.zone];
      const pad = base.pads.filter(pad => pad.name === row.pad).sort((a, b) => Math.hypot(a.x - row.x, a.y - row.y) - Math.hypot(b.x - row.x, b.y - row.y))[0];
      return pad && zone?.layer ? spokeLinks(row, pad, zone, zones.filter(other => other !== zone), base.pads, routed) : [];
    };
    if (base.starved > 8 || Date.now() > until || !base.rows.some(row => links(row).length)) return null;
    let added = [];
    const done = attempt(() => {
      let now = base;
      added = [];
      while (now.starved) {
        const next = [...now.rows].sort((a, b) => onIsland(b) - onIsland(a)).some(row => Date.now() <= until && links(row).some(link => Date.now() <= until && attempt(() => {
          apply(link.command, link.args);
          if (!refill()) return false;
          const after = measure();
          if (after.starved >= now.starved || !noWorse(after) || !link.clear()) return false;
          now = after;
          added.push(link);
          return true;
        }).ok));
        if (!next) return false;
      }
      return true;
    });
    return done.ok ? added : null;
  };

  const copperZones = () => [...find({ kind: "zone", fields: ["id", "net", "layers", "priority", "keepout", "teardrop", "area_mm2", "points"], limit: 1000000 })].filter((zone) => !zone.keepout && !zone.teardrop);
  const sharesLayer = (a, b) => a.layers.split(" ").some((layer) => b.layers.split(" ").includes(layer));
  const corners = (zone) => zone.points.flatMap((x, i) => (i % 2 ? [] : [[x, zone.points[i + 1]]]));
  const covers = (outer, inner) => {
    const [around, within] = [corners(outer), corners(inner)];
    const onEdge = (point) => around.some(([x2, y2], i) => onTrack(point, { x1: around.at(i - 1)[0], y1: around.at(i - 1)[1], x2, y2, width: 0.002 }));
    return around.length >= 3 && within.length >= 3 && outer.area_mm2 >= inner.area_mm2 && within.every((point) => inside(point, around) || onEdge(point));
  };
  const takePriority = (zones, made, priority) => {
    const changes = [];
    let next = [made];
    for (let rank = priority; next.length; rank++) {
      if (rank > 4294967295) return false;
      for (const zone of next) changes.push({ id: zone.id, property: "Priority", value: rank });
      const tied = new Set(zones.filter((zone) => zone !== made && zone.priority === rank));
      const group = [...next];
      for (const mover of group) {
        for (const zone of tied) {
          if (sharesLayer(zone, mover)) {
            tied.delete(zone);
            group.push(zone);
          }
        }
      }
      next = group.slice(next.length);
    }
    for (const change of changes.reverse()) apply("item.set", change);
    return true;
  };
  const goBelowSmallerZones = (id, note) => {
    const zones = copperZones();
    const whole = zones.find((zone) => zone.id === id);
    const smaller = zones.filter((zone) => zone.net !== whole.net && sharesLayer(zone, whole) && !covers(zone, whole));
    const lowest = Math.min(...smaller.map((zone) => zone.priority));
    if (whole.priority <= lowest) return;
    if (!takePriority(zones, whole, lowest)) throw bad("kelvin.board.pour", "No higher zone priority is available.", "Lower the highest overlapping zone priority before pouring.");
    note(`kelvin.board.pour: the ${whole.net} pour on ${whole.layers} has priority ${lowest}, below the smaller zones of ${[...new Set(smaller.map((zone) => zone.net || "no net"))].join(", ")} inside it, so they keep their copper.`);
  };
  const placeZone = ({ priority, ...args }) => {
    const reply = apply("board.add_zone", args);
    const id = addedId(reply);
    if (priority !== undefined) {
      apply("item.set", { id, property: "Priority", value: priority });
      return reply;
    }
    const zones = copperZones();
    const made = zones.find((zone) => zone.id === id);
    if (!made) return reply;
    const around = zones.filter((zone) => zone.id !== id && zone.net !== made.net && sharesLayer(zone, made) && covers(zone, made));
    const highest = Math.max(-1, ...around.map((zone) => zone.priority));
    if (highest < made.priority) return reply;
    const raised = attempt(() => takePriority(zones, made, highest + 1));
    if (!raised.ok) log(`kelvin.add: the ${made.net || "no net"} zone on ${made.layers} lies inside a zone of another net with a higher priority and may stay empty: ${raised.error?.message ?? "no higher priority is available"}`);
    return reply;
  };
  const pour = (spec, note = log, relieve = true) => {
    const hint = 'kelvin.board.pour({net:"GND",layers:["F.Cu","B.Cu"],clearance_mm:0.2})';
    const fail = cause => { throw bad("kelvin.board.pour", cause, hint); };
    if (!spec || typeof spec !== "object" || Array.isArray(spec)) fail("Supply a net and copper layers");
    const {net, layers, pad_connection: connection, bridge: asked, thermal, mode, ...sizes} = spec;
    if (asked !== undefined && typeof asked !== "boolean") fail("Set bridge to true to try adding a checked track or via, or false to leave tracks and vias alone");
    if (mode !== undefined && mode !== "upsert") fail('mode takes "upsert": the pour keeps the zones it finds and adds only the missing layers');
    if (thermal !== undefined && !["auto", "relief", "solid", "none"].includes(thermal)) fail('thermal takes "auto", "relief", "solid" or "none"');
    if (thermal !== undefined && thermal !== "auto" && connection !== undefined) fail("Give thermal or pad_connection, not both");
    const pad_connection = { solid: "solid", none: "none", relief: "thermal" }[thermal] ?? connection;
    const auto = thermal === "auto";
    const bridge = asked ?? auto;
    if (typeof net !== "string" || !net.trim()) fail("Name a copper net");
    const copper = call("summary").board?.copper ?? [];
    if (!Array.isArray(layers) || !layers.length || new Set(layers).size !== layers.length || ![...layers].every(layer => copper.includes(layer))) {
      fail("Choose distinct enabled copper layers from " + copper.join(", "));
    }
    const settings = {};
    if (pad_connection !== undefined) settings.pad_connection = pad_connection;
    for (const [key, value] of Object.entries(sizes)) {
      if (!["clearance_mm", "min_width_mm", "thermal_gap_mm", "spoke_width_mm"].includes(key)) fail("Unknown pour option " + key);
      if (typeof value !== "number" || value < 0) fail(key + " must be a nonnegative length in millimetres");
      settings[key.slice(0, -3)] = units.mm(value);
    }
    const {closed, polygons} = call("outline");
    if (!closed || polygons.length !== 1) fail("A full-board pour needs one closed outline. Use board.add_zone for a selected region.");
    const zones = find({kind:"zone", fields:["id","net","layers","keepout","teardrop"]});
    const reused = zones.filter(z => !z.teardrop && !z.keepout && z.net === net && z.layers.split(" ").some(layer => layers.includes(layer)));
    const kept = layers.filter(layer => reused.some(z => z.layers.split(" ").includes(layer)));
    const missing = layers.filter(layer => !kept.includes(layer));
    const change = attempt(() => {
      if (reused.length && Object.keys(settings).length) apply("board.edit_zone", {selection: reused.map(z => z.id), ...settings});
      const added = missing.map(layer => {
        const id = addedId(apply("board.add_zone", {net, layer, points: polygons[0].outline, settings}));
        if (!id) fail("No zone was added on " + layer);
        return {layer, id};
      });
      for (const zone of added) goBelowSmallerZones(zone.id, note);
      const fill = apply("zone.fill", {}).output?.[0];
      if (!Array.isArray(fill?.refused) || fill.refused.length) fail("Zone fill failed. " + (fill?.warnings ?? []).join(" "));
      if (fill.refill_converged !== true) fail("Zone refill did not converge. Check the pour priorities and spacing.");
      const poured = [...reused.map(z => ({layer: z.layers, id: z.id})), ...added];
      const plane = asked !== false && pad_connection !== "none" ? layouts().join_plane(net) : undefined;
      const repair = relieve && !["full", "solid", "none"].includes(pad_connection) ? relievePour(net, poured.map(zone => zone.id), settings, layers, bridge, note, auto) : undefined;
      return {net, zones: poured, added: missing, kept, refilled:fill.zones, ...(plane?.vias ? {plane_vias: plane.vias} : {}), ...(plane?.open ? {unreached: plane.open} : {}), ...repair};
    });
    if (!change.ok) throw change.error;
    return change.value;
  };

  const layoutDeps = () => ({ copperState });

  const addedId = (applied) => applied?.diff?.added?.find((one) => one && typeof one.id === "string")?.id;

  const drillOf = { "M2": 2.2, "M2.5": 2.7, "M3": 3.2, "M4": 4.3, "M5": 5.3, "M6": 6.4 };
  const cutHoles = (list) => {
    const target = "kelvin.board.holes";
    const hint = 'kelvin.board.holes([{at_mm: [20, 30], drill_mm: 7.2}, {at_mm: [40, 5], slot_mm: [5.2, 3.2], angle: 0}])';
    const pair = (value, name) => {
      if (!Array.isArray(value) || value.length !== 2) throw bad(target, `${name} is ${shown(value)}; expected two numbers in mm`, hint);
      return value.map((one) => finite(target, one));
    };
    const cuts = list.map((one) => {
      const { at_mm, drill_mm, slot_mm, size, angle = 0, ...rest } = Array.isArray(one) ? { at_mm: one, size: "M3" } : (one ?? {});
      if (Object.keys(rest).length) throw bad(target, `a hole has no option ${Object.keys(rest)[0]}`, hint);
      const [x, y] = pair(at_mm, "at_mm");
      const drill = drill_mm ?? drillOf[typeof size === "number" ? `M${size}` : size];
      if (slot_mm === undefined && !(drill > 0)) throw bad(target, `the hole at ${x}, ${y} needs drill_mm, slot_mm or size (${Object.keys(drillOf).join(", ")})`, hint);
      const [w, h] = slot_mm === undefined ? [drill, drill].map((one) => finite(target, one)) : pair(slot_mm, "slot_mm");
      return { x, y, w, h, angle: finite(target, angle) };
    });
    const centres = new Map(find({ kind: "part", fields: ["ref", "id", "x", "y"], limit: 1000000 }).map((part) => [part.ref, part]));
    const wired = new Set();
    const pads = new Map();
    for (const pad of find({ kind: "pad", fields: ["ref", "net"], limit: 1000000 })) {
      pads.set(pad.ref, (pads.get(pad.ref) ?? 0) + 1);
      if (pad.net && !pad.net.startsWith("unconnected-(")) wired.add(pad.ref);
    }
    const old = cuts.flatMap(({ x, y }) => [...centres.values()].filter((part) => pads.get(part.ref) === 1 && !wired.has(part.ref) && Math.hypot(part.x - x, part.y - y) < 0.001));
    if (old.length) apply("item.delete", { ids: [...new Set(old.map((part) => part.id))] });
    const free = new Set(old.map((part) => part.ref));
    let number = 0;
    const text = cuts.map(({ x, y, w, h, angle }) => {
      do number += 1; while (centres.has(`H${number}`) && !free.has(`H${number}`));
      const round = w === h;
      const name = round ? `Hole_${w}mm` : `Slot_${w}x${h}mm`;
      const field = (key, value, dy) => `(property "${key}" "${value}" (at 0 ${dy} 0) (layer "${key === "Reference" ? "F.SilkS" : "F.Fab"}") (hide yes) (effects (font (size 1 1) (thickness 0.15))))`;
      return `(footprint "${name}" (layer "F.Cu") (at ${x} ${y} ${angle}) (attr exclude_from_pos_files exclude_from_bom board_only) ${field("Reference", `H${number}`, -(h / 2 + 1))} ${field("Value", name, h / 2 + 1)} (pad "" np_thru_hole ${round ? "circle" : "oval"} (at 0 0 ${angle}) (size ${w} ${h}) (drill ${round ? w : `oval ${w} ${h}`}) (layers "*.Cu" "*.Mask")))`;
    });
    apply("item.add", { document: documents().find((one) => one.kind === "board").document, text: text.join("\n") });
    return { holes: cuts.length, ...(old.length ? { replaced: old.length } : {}) };
  };
  const setHoles = (given) => {
    const target = "kelvin.board.holes";
    const hint = 'kelvin.board.holes({at_mm: [[103.5, 103.5], [136.5, 103.5]], size: "M3"})';
    const spec = Array.isArray(given) ? { at_mm: given } : given;
    if (typeof spec !== "object" || spec === null || !Array.isArray(spec.at_mm)) throw bad(target, "at_mm says where the hole centres are", hint);
    if (Array.isArray(given) ? given.some((one) => !Array.isArray(one)) : spec.slot_mm !== undefined || (spec.drill_mm !== undefined && !Object.values(drillOf).some((drill) => Math.abs(drill - spec.drill_mm) < 0.051))) {
      const { at_mm, ...all } = spec;
      return cutHoles(Array.isArray(given) ? given : at_mm.map((at) => ({ at_mm: at, ...all })));
    }
    const wrong = Object.keys(spec).find((key) => !["at_mm", "size", "drill_mm", "move"].includes(key));
    if (wrong) throw bad(target, `it has no option ${wrong}`, hint);
    const { move = false } = spec;
    if (typeof move !== "boolean") throw bad(target, `move is ${shown(move)}; expected true or false`, hint);
    const points = spec.at_mm.map((point) => {
      if (!Array.isArray(point) || point.length !== 2) throw bad(target, `a centre is ${shown(point)}; expected [x, y] in mm`, hint);
      return [finite(target, point[0]), finite(target, point[1])];
    });
    const drill = spec.drill_mm === undefined ? undefined : finite(target, spec.drill_mm);
    const size = spec.size !== undefined ? (typeof spec.size === "number" ? `M${spec.size}` : String(spec.size))
      : drill === undefined ? "M3" : Object.keys(drillOf).find((name) => drillOf[name] >= drill - 0.05) ?? "M6";
    if (!own(drillOf, size)) throw bad(target, `size ${shown(size)} is not one of ${Object.keys(drillOf).join(", ")}`, hint);
    const footprint = call("lib_pick", { need: `hole ${size}` }).footprint;
    const parts = [...find({ kind: "part", fields: ["ref", "id", "x", "y", "footprint", "locked"], limit: 1000000 })];
    const symbols = documents().some((one) => one.kind === "schematic") ? [...find({ kind: "symbol", fields: ["ref"], limit: 1000000 })] : [];
    const taken = new Set([...parts, ...symbols].map((part) => part.ref));
    const bores = new Map();
    const wired = new Set([...find({ kind: "pad", fields: ["ref", "net"], limit: 1000000 })].filter((pad) => pad.net && !pad.net.startsWith("unconnected-(")).map((pad) => pad.ref));
    for (const hole of find({ kind: "hole", fields: ["ref", "drill"], limit: 1000000 })) bores.set(hole.ref, [...(bores.get(hole.ref) ?? []), hole.drill]);
    for (const list of bores.values()) list.sort((a, b) => b - a);
    const groups = new Map([...find({ kind: "group", fields: ["id", "on", "locked"], limit: 1000000 })].filter((group) => group.on === "board").map((group) => [group.id, group.locked]));
    const grouped = new Set([...groups].filter(([, locked]) => locked).map(([id]) => id));
    for (const id of grouped) if (groups.has(id)) for (const member of query("item", { id }).text.match(/[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}/g) ?? []) grouped.add(member);
    const locked = new Set(parts.filter((part) => part.locked || grouped.has(part.id)).map((part) => part.ref));
    const mounting = parts.filter((part) => /mounting_?hole/i.test(part.footprint) && bores.has(part.ref));
    const stands = (part, [x, y]) => Math.hypot(part.x * 1e6 - x, part.y * 1e6 - y) < 1000;
    const at = points.map(([x, y]) => [Math.round(x * 1e6), Math.round(y * 1e6)]).filter(([x, y], index, all) => all.findIndex(([otherX, otherY]) => Math.hypot(otherX - x, otherY - y) < 1000) === index);
    const listed = (part) => at.some((point) => stands(part, point));
    const fresh = at.filter((point) => !mounting.some((part) => stands(part, point)));
    const mounts = new Set(mounting.map((part) => part.ref));
    const cut = parts.find((part) => bores.has(part.ref) && !mounts.has(part.ref) && fresh.some((point) => stands(part, point)));
    if (cut) throw bad(target, `${cut.ref} (${cut.footprint}) already has a hole at ${cut.x}, ${cut.y}, and a second hole there fails DRC`, `kelvin.patch({"${cut.ref}": null}) removes it first`);
    const fixed = (ref) => wired.has(ref) || locked.has(ref);
    const movable = move ? mounting.filter((part) => !listed(part) && !fixed(part.ref)) : [];
    const moved = [];
    const holes = [];
    const moves = [];
    const places = [];
    const otherSize = (ref) => Math.abs(bores.get(ref)[0] - (drill ?? drillOf[size])) > 0.3;
    const misfits = mounting.filter((part) => listed(part) && otherSize(part.ref)).map((part) => part.ref);
    const resized = misfits.filter((ref) => !fixed(ref));
    const wiredKept = misfits.filter((ref) => wired.has(ref));
    const lockedKept = mounting.filter((part) => locked.has(part.ref) && !wired.has(part.ref) && (listed(part) ? otherSize(part.ref) : move)).map((part) => part.ref);
    holes.push(...resized);
    let number = 1;
    for (const [x, y] of fresh) {
      movable.sort((a, b) => Math.hypot(a.x * 1e6 - x, a.y * 1e6 - y) - Math.hypot(b.x * 1e6 - x, b.y * 1e6 - y));
      if (movable.length) {
        const { ref, x: fromX, y: fromY } = movable.shift();
        if (otherSize(ref)) resized.push(ref);
        moved.push({ ref, from: [fromX, fromY], to: [x / 1e6, y / 1e6] });
        moves.push({ command: "board.set_footprint_properties", args: { selection: [ref], x, y } });
        holes.push(ref);
        continue;
      }
      while (taken.has(`H${number}`)) number += 1;
      const ref = `H${number}`;
      taken.add(ref);
      holes.push(ref);
      places.push({ command: "board.place_footprint", args: { footprint, at: [x, y], reference: ref } });
    }
    if (places.length) {
      apply(places);
      apply("board.set_footprint_properties", { selection: places.map((call) => call.args.reference), board_only: true, exclude_from_position_files: true, exclude_from_bom: true });
      apply(showReferences(places.map((call) => call.args.reference), false));
    }
    if (moves.length) apply(moves);
    if (resized.length) patcher().patch(resized, { footprint }, { reroute: false });
    const unlisted = mounting.filter((part) => !listed(part) && !moved.some((one) => one.ref === part.ref)).map((part) => part.ref);
    return { holes: holes.length, footprint, refs: holes, ...(moved.length ? { moved } : {}), ...(wiredKept.length ? { wired_not_resized: wiredKept } : {}), ...(lockedKept.length ? { locked_kept: lockedKept } : {}), ...(unlisted.length ? { not_in_the_list: unlisted } : {}) };
  };

  const withPoints = (text, shape, points) => {
    const xy = ([x, y]) => `${(x / 1e6).toFixed(6)} ${(y / 1e6).toFixed(6)}`;
    if (shape === "line") return text.replace(/\(start [^)]*\)/, `(start ${xy(points[0])})`).replace(/\(end [^)]*\)/, `(end ${xy(points[1])})`);
    const from = text.indexOf("(pts");
    let to = from;
    for (let depth = 0; to < text.length;) {
      const next = text[to++];
      if (next === "(") depth += 1;
      else if (next === ")" && --depth === 0) break;
    }
    return `${text.slice(0, from)}(pts ${points.map((point) => `(xy ${xy(point)})`).join(" ")})${text.slice(to)}`;
  };

  const setPoints = (id, points) => {
    if (!Array.isArray(points) || points.length === 0) throw bad("kelvin.shape.setPoints", `points is ${shown(points)}; expected a list of [x, y] corners in mm`, "kelvin.shape.setPoints(id, [[100, 100], [130, 100], [130, 145]])");
    const corners = points.map((point) => {
      if (!Array.isArray(point) || point.length !== 2) throw bad("kelvin.shape.setPoints", `a corner is ${shown(point)}; expected [x, y] in mm`, "kelvin.shape.setPoints(id, [[100, 100], [130, 100], [130, 145]])");
      return [finite("kelvin.shape.setPoints", point[0]), finite("kelvin.shape.setPoints", point[1])];
    });
    const row = item(id);
    if (!row || row.kind !== "shape") throw bad("kelvin.shape.setPoints", `${shown(id)} is not a shape`, 'kelvin.find({kind: "shape"}) lists shapes with ids');
    if (typeof row.ref === "string") throw bad("kelvin.shape.setPoints", `${shown(id)} is part of footprint ${shown(row.ref)}`, "change the footprint in the library");
    if (row.shape !== "poly" && row.shape !== "line") throw bad("kelvin.shape.setPoints", `a ${row.shape} has no point list to set`, row.shape === "rect" || row.shape === "circle" ? 'edit it with kelvin.apply("item.set", {id, property: "Start X", value: mm(100)})' : "only a poly or a line takes new corners");
    if (row.shape === "line" && corners.length !== 2) throw bad("kelvin.shape.setPoints", `a line takes exactly two points, not ${corners.length}`, "kelvin.shape.setPoints(id, [[100, 100], [130, 145]])");
    const nm = corners.map(([x, y]) => [Math.round(x * 1e6), Math.round(y * 1e6)]);
    if (nm.some((point) => point.some((value) => Math.abs(value) > 2147000000))) throw bad("kelvin.shape.setPoints", "a corner is outside the board's coordinate range", "give corners in mm");
    const same = (a, b) => a[0] === b[0] && a[1] === b[1];
    const distinct = nm.filter((point, at) => at === 0 || !same(point, nm[at - 1]));
    if (distinct.length > 1 && same(distinct[0], distinct[distinct.length - 1])) distinct.pop();
    if (row.shape === "poly" && distinct.length < 3) throw bad("kelvin.shape.setPoints", "a polygon needs three different corners", "kelvin.shape.setPoints(id, [[100, 100], [130, 100], [130, 145]])");
    if (row.shape === "line" && distinct.length < 2) throw bad("kelvin.shape.setPoints", "a line of length 0 is not drawn", "kelvin.shape.setPoints(id, [[100, 100], [130, 145]])");
    apply("item.replace", { id: row.id, text: withPoints(query("item", { document: "board", id: row.id }).text, row.shape, distinct) });
    return { id: row.id, old_id: row.id, id_changed: false, layer: row.layer, shape: row.shape, width: row.width, filled: Boolean(row.filled) };
  };

  const specFromDatasheet = (options) => call("datasheet", options ?? {});
  const opens = (options = {}) => {
    const {net, nets, from = 0, limit = 12} = options ?? {};
    const names = Array.isArray(net) ? net : nets;
    if (!options || typeof options !== "object" || Array.isArray(options)
        || Object.keys(options).some(key => !["net","nets","from","limit"].includes(key))
        || (net !== undefined && nets !== undefined)
        || (names !== undefined && (!Array.isArray(names) || !names.length || names.some(n => typeof n !== "string" || !n.trim())))
        || (net !== undefined && names === undefined && (typeof net !== "string" || !net.trim()))
        || !Number.isSafeInteger(from) || from < 0 || !Number.isInteger(limit) || limit < 0 || limit > 100) {
      throw bad("kelvin.board.opens", "expected net or nets, nonnegative from and limit 0 to 100", 'kelvin.board.opens({nets:["GND","SDA"],limit:10})');
    }
    const filter = names ? {nets:names} : net === undefined ? {} : {net};
    const out = query("board.ratsnest", {...filter, from, limit});
    const end = ({id, pad, at}) => ({...(pad ? {pad} : {id}), at_mm:at.map(v => v / 1e6)});
    return {...out, edges:out.edges.map(({net,source,target}) => ({net,source:end(source),target:end(target)}))};
  };
  const measure = Object.freeze(Object.assign(
    (a, b, options) => {
      const gap = attempt(() => call("measure", { a, b, ...(options ?? {}) }));
      const pads = [a, b].map((end) => (typeof end === "string" ? /^([^.:]+)[.:](.+)$/.exec(end) : null)).map((end) => end && call("find", { kind: "pad", ref: end[1], fields: ["ref", "pad", "net", "x", "y", "w", "h", "drill", "side"], limit: 1000000 }).pads.find((pad) => pad.pad === `${end[1]}.${end[2]}`));
      const route = pads[0]?.net && pads[0].net === pads[1]?.net ? tuner().route(pads) : undefined;
      if (!gap.ok && route === undefined) throw gap.error;
      return { ...(gap.ok ? gap.value : { gap_mm: null }), ...(route === undefined ? {} : { route }) };
    },
    {
      neck: (net, options) => call("measure_neck", { net, ...(options ?? {}) }),
      coverage: (options) => call("measure_coverage", options ?? {}),
    },
  ));

  const kelvin = Object.freeze({
    query,
    apply,
    attempt,
    add: (...given) => adder().add(...given),
    patch: (...given) => patcher().patch(...given),
    repeat: (...given) => repeater()(...given),
    write: (path, data) => designs().write(path, data),
    read: path => designs().read(path),
    files: path => designs().files(path),
    csv: path => designs().csv(path),
    value: text => designs().value(text),
    bom: options => designs().bom(options),
    variants: (...given) => designs().variants(...given),
    wiring: (...given) => designs().wiring(...given),
    rename: (...given) => designs().rename(...given),
    tidy_schematic: options => designs().tidy_schematic(options),
    diff: (from, to, options) => {
      if (typeof from === "object" && from !== null) return call("diff", from);
      const [other, given] = typeof to === "object" && to !== null ? [undefined, to] : [to, options];
      return call("diff", {from, ...(other === undefined ? {} : {to: other}), ...(given?.detail ? {detail: true} : {})});
    },
    xray: options => {
      const {power = {}, ...rest} = options ?? {};
      const pairs = typeof power === "string" ? [power] : power;
      const found = call("xray", {...rest, power: Array.isArray(pairs) ? Object.fromEntries(pairs.map(one => { const [place, volts] = String(one).split("="); return [place, volts === undefined ? null : Number(volts)]; })) : pairs});
      return hide({text: found.text}, found.report);
    },
    tryLabels: request => {
      const {candidates, labels, ...rest} = request ?? {};
      if (labels !== undefined) {
        const fail = why => { throw bad("kelvin.tryLabels", why, 'Use {labels:[{text:"OUT",layer:"F.SilkS",positions_mm:[[10,5],[10,8]]}]}'); };
        if (candidates !== undefined || !Array.isArray(labels) || !labels.length || labels.length > 8) fail("Give 1 to 8 labels or a list of complete candidate layouts");
        const choices = labels.map((label, i) => {
          const {positions_mm, ...args} = label ?? {};
          if (own(args,"at") || !Array.isArray(positions_mm) || !positions_mm.length || positions_mm.length > 8) fail("labels[" + i + "] needs 1 to 8 positions_mm instead of at");
          return positions_mm.map(at => {
            if (!Array.isArray(at) || at.length !== 2) fail("Each position needs [x,y] in mm");
            return {command:"board.add_text",args:{...args,at:at.map(units.mm)}};
          });
        });
        return call("label_positions", {...rest, candidates:choices});
      }
      if (!Array.isArray(candidates) || !candidates.every(Array.isArray))
        throw bad("kelvin.tryLabels", "Expected a list of layouts", 'Use {candidates:[[{layer:"F.SilkS",text:"IN",at:[mm(1),mm(2)]}]]}');
      return call("try_labels", {...rest, candidates:candidates.map(layout => layout.map(args => ({command:"board.add_text",args})))});
    },
    tryCopper: (request) => call("try_copper", request ?? {}),
    checkpoint: (name) => call("checkpoint", { name }),
    intent: (patch) => call("intent", patch ?? {}),
    changes: (since) => call("changes", since === undefined || since === "disk" ? {} : { since }),
    brief: (summary, details) => {
      if (summary === undefined || details === undefined) throw bad("kelvin.brief", "give a summary and details", "return kelvin.brief(rows.length, rows)");
      return {$kelvin: "brief", summary, details};
    },
    inspect: (options) => {
      const report = inspection()(options, samples => call("routing", samples), resultBytes);
      return hide(report, report.summary);
    },
    summary: (of) => call("summary", of === undefined ? {} : { of }),
    find,
    connections,
    item,
    near: (place, options) => call("near", { ...(options ?? {}), place }),
    documents,
    items,
    footprints,
    footprint,
    symbols,
    nets: () => query("nets").nets,
    layers: () => query("layers"),
    properties,
    pads,
    drc,
    rules: (wanted, options) => wanted === undefined ? call("rules", {}) : setRules(wanted, options),
    review: (options) => call("review", options ?? {}),
    lib: Object.freeze({
      create: createPart,
      resolve: (needs, options) => builder().resolve(needs, options),
      find: (text, options) => call("lib_find", { text, ...(options ?? {}) }),
      symbol: (id, options) => {
        const card = call("lib_symbol", { id, ...(options ?? {}) });
        for (const pin of card.pins) hide(pin, { at_mm: [pin.x_mm, pin.y_mm] });
        return card;
      },
      footprint: (id) => call("lib_footprint", { id }),
      pick: (need) => call("lib_pick", { need }),
      libraries: (options) => call("lib_libraries", typeof options === "string" ? { match: options } : (options ?? {})),
    }),
    measure,
    erc: report("erc"),
    board: Object.freeze({
      opens,
      outline: () => call("outline"),
      pour: spec => pour(spec),
      autoroute: options => layouts().autoroute(options ?? {}),
      reroute: options => layouts().reroute(options, layoutDeps()),
      setOutline: spec => edges().setOutline(spec),
      keepout: given => edges().keepout(given),
      cutout: given => edges().cutout(given),
      holes: setHoles,
      tune: options => tuner().tune(options),
      paste: (pads, options) => {
        const { foil_mm = 0.12, ...wanted } = { ...pads, ...options };
        if (Object.keys(wanted).length) apply("board.set_paste", { pads: wanted });
        return call("query", { name: "board.paste", args: { foil: units.mm(foil_mm) } });
      },
      text: given => layouts().text(given),
      zonesAt: (points) => call("zones_at", { points: (typeof points?.[0] === "number" ? [points] : [...(points ?? [])]).map(inNm) }),
      stitchPlan: (options) => call("stitch_plan", options ?? {}),
      tracePlan: (options) => call("trace_plan", options ?? {}),
      pours: (net) => call("pours", { net }),
    }),
    layout: Object.freeze({
      place_group: options => layouts().place_group(options, layoutDeps()),
      arrange: options => layouts().arrange(options),
      decouple: options => layouts().decouple(options, layoutDeps()),
      read: () => layouts().read(),
    }),
    converge: options => layouts().converge(options, layoutDeps()),
    panel: Object.freeze({
      plan: (options) => call("panel_plan", options ?? {}),
      write: (options) => call("panel_write", options ?? {}),
    }),
    parts: Object.freeze(Object.defineProperty(Object.assign(filter => designs().parts(filter), {
      search: (query, limit) => call("query", { name: "part.search", args: limit === undefined ? { query } : { query, limit } }),
      import: (options) => call("part_import", options ?? {}),
      importZip: (options) => call("part_zip", options ?? {}),
      specFromDatasheet,
      create: (options) => call("part_create", createSpec(options)),
    }), "datasheet", { value: specFromDatasheet })),
    datasheet: (options) => call("datasheet_read", typeof options === "string" ? { file: options } : options ?? {}),
    check: Object.freeze({
      design: (options) => call("check_design", options ?? {}),
      report: (finding) => call("check_report", finding ?? {}),
      withdraw: (options) => call("check_withdraw", options ?? {}),
      findings: (options) => call("check_findings", options ?? {}),
      datasheets: (options) => call("check_datasheets", options ?? {}),
      unchecked: (options) => call("check_unchecked", options ?? {}),
    }),
    order: Object.freeze({
      check: (options) => call("order_check", options ?? {}),
      swap: (options) => call("order_swap", options ?? {}),
    }),
    assembly: Object.freeze({
      read: (options) => call("assembly_read", options ?? {}),
      change: (patch, file) => call("assembly_change", {patch, file}),
      check: (options) => call("assembly_check", options ?? {}),
      trace: (query, file) => call("assembly_trace", {query, file}),
      guide: (options) => call("assembly_guide", options ?? {}),
      package: (options) => call("assembly_package", options ?? {}),
      bom: (units, file) => call("assembly_bom", {units, file}),
    }),
    case: Object.freeze({
      measure: (options) => call("case_measure", Array.isArray(options) || typeof options === "string" ? { refs: options } : options ?? {}),
      build: (options) => call("case_build", options ?? {}),
      check: (options) => call("case_check", typeof options === "string" ? { files: [options] } : options ?? {}),
    }),
    export: Object.freeze({
      fab: (options) => call("export_fab", options ?? {}),
      ibom: (options) => call("export_ibom", options ?? {}),
      model: (options) => call("export_model", options ?? {}),
      render3d: (options) => call("export_render3d", options ?? {}),
      layers: (options) => call("export_layers", typeof options?.layers === "string" ? { ...options, layers: [options.layers] } : (options ?? {})),
    }),
    fab: Object.assign((options) => call("export_fab", { house: "kicad", ...(options ?? {}) }), Object.freeze({
      check: (options) => call("fab_check", typeof options === "string" ? { folder: options } : options ?? {}),
      read: (options) => call("fab_read", typeof options === "string" ? { folder: options } : options ?? {}),
    })),
    blender: Object.freeze({ open: (options) => call("blender_open", options ?? {}) }),
    sim: Object.freeze({
      run: (options) => call("sim_run", options ?? {}),
      schematic: (given) => deck()(given),
    }),
    shape: Object.freeze({
      setPoints,
    }),
    selection: () => call("selection"),
    plugins: () => call("plugins"),
    plugin: (id, params) => call("plugin", { id, params: params ?? null }),
    commands: (filter) => call("commands", { filter: filter ?? "", api: true }),
    help: (name) => call("help", { name }),
    import: (options) => call("import", options ?? {}),
    conflicts: (options, more) => call("conflicts", typeof options === "string" ? { file: options, ...more } : options ?? {}),
    log,
    build,
    setup: (patch) => settings().setup(patch),
    spacing: setRules,
    ...units,
  });

  Object.defineProperties(globalThis, {
    kelvin: { value: kelvin, enumerable: true },
    __kelvinMissing: { value: (line) => missing(line) },
    KelvinError: { value: KelvinError },
    __kelvinSetupBrief: { value: (patch) => settings().brief(patch) },
    __kelvinRun: {
      value: async (body) => {
        const given = globalThis.params;
        let value = await body(kelvin, given);
        if (typeof value === "function") value = await value(kelvin, given);
        settle();
        return stringify(value);
      },
    },
  });
  const missing = (line) => {
    for (const [path] of line.matchAll(/\bkelvin(?:\.\w+)+(?=\s*\()/g)) {
      const names = path.split(".").slice(1);
      let at = kelvin;
      for (const [depth, name] of names.entries()) {
        if (at[name] === undefined) {
          const owner = ["kelvin", ...names.slice(0, depth)].join(".");
          const words = names.join(" ").replace(/([a-z])([A-Z])|_/g, "$1 $2").toLowerCase();
          const has = Object.keys(at);
          let close = [];
          try {
            const found = [...kelvin.commands(`add ${words}`).slice(0, 2), ...kelvin.commands(words).slice(0, 3)];
            close = found.filter((row, at) => found.findIndex((other) => other.name === row.name) === at).map((row) => (row.use?.length < 160 ? row.use : `${row.name} (${row.title})`));
          } catch {}
          return [
            `${path} does not exist; ${owner} ${has.length ? `has ${has.join(", ")}` : "is a function"}`,
            `${close.length ? `closest: ${close.join(" | ")}. ` : ""}kelvin.commands("words") finds more`,
          ];
        }
        at = at[name];
      }
    }
    return [];
  };

  for (const [name, value] of Object.entries(units)) Object.defineProperty(globalThis, name, { value });
})();
