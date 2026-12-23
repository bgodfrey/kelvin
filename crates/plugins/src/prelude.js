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
  const build = (spec) => {
    const result = builder().build(spec, pour, copperState);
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
  const patcher = lazy(globalThis.__loadPatch);
  const resultBytes = globalThis.__kelvinScriptBytes;
  delete globalThis.__kelvinScriptBytes;
  delete globalThis.__loadBuild;
  delete globalThis.__loadSetup;
  delete globalThis.__loadInspect;
  delete globalThis.__loadLayout;
  delete globalThis.__loadPatch;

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

  const call = (op, args) => {
    const reply = JSON.parse(host(op, JSON.stringify(args ?? {})));
    if (reply.err) throw new KelvinError(reply.err);
    return reply.ok;
  };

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
    return call("apply", { calls, preview: Boolean(options && options.preview) });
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
    const { library, name, description = "", reference = "U", footprint_library = library, footprint_name = name, pad = {}, pins, pads, package: dimensions, pin_type, register = false, picture, brief, pin1_mark_mm, ...extra } = spec;
    const allowed = ["library", "name", "description", "reference", "footprint_library", "footprint_name", "pad", "pins", "pads", "package", "pin_type", "register", "picture", "brief", "pin1_mark_mm"];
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
    const names = register === true && !named ? { name } : { library, name, ...(spec.footprint_library === undefined ? {} : { footprint_library }), ...(spec.footprint_name === undefined ? {} : { footprint_name }) };
    for (const [key, text] of Object.entries(names)) {
      if (typeof text !== "string" || !text.trim() || text.includes(":")) flag(key, key + " must be a nonempty name without a library prefix");
    }
    if (!Array.isArray(pins) || !pins.length) flag("pins", "pins must list the symbol pins");
    if (!pad || typeof pad !== "object" || Array.isArray(pad) || Object.keys(pad).some((key) => !["size_mm", "drill_mm", "shape"].includes(key))) flag("pad", "pad sets defaults for size_mm, drill_mm and shape");
    if (pads !== undefined && !Array.isArray(pads)) flag("pads", "pads must be a list of numbered pads");
    if (dimensions !== undefined && (pads !== undefined || spec.pad !== undefined)) flag("package", "package generates all pads. Omit pad and pads.");
    if (dimensions !== undefined && pin1_mark_mm !== undefined) flag("pin1_mark_mm", "pin1_mark_mm goes with manual pads; a package draws its own pin 1 mark");
    if (pin_type !== undefined && (typeof pin_type !== "string" || !pin_type.trim())) flag("pin_type", "pin_type must be an electrical pin type such as passive");
    const layout = [];
    const contacts = [];
    const logical = ["number", "name", "type", "side", "group", "unit"];
    const physical = ["at_mm", "size_mm", "drill_mm", "shape"];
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
        const { at_mm, size_mm = pad?.size_mm, drill_mm = pad?.drill_mm, shape = pad?.shape, ...contact } = pin;
        layout.push({ number: contact.number, at_mm, size_mm, drill_mm, shape });
        contacts.push(contact);
      });
    }
    const wantsPackage = register === true || dimensions !== undefined;
    const example = named ? (dimensions === undefined ? namedManual : namedPackage) : registered;
    refuse("kelvin.lib.create", problems, named && dimensions === undefined ? namedManual : wantsPackage ? `${example}. ${packageNote(body?.type ?? dimensions?.type ?? dimensions?.kind)}` : manual);
    if (pads !== undefined) {
      for (const row of pads) layout.push({ ...pad, ...row });
    }
    if (body?.type === "chip" && (reference === "LED" || reference === "D")) body = { ...body, polarized: true };
    if (body?.type === "dip" && contacts.length === body.pins && contacts.every((p) => p.side === undefined && !p.group && (p.unit ?? 1) === 1 && p.number === undefined)) {
      const half = contacts.length / 2;
      contacts.forEach((pin, i) => { pin.number = String(i + 1); pin.side = i < half ? "left" : "right"; });
      contacts.push(...contacts.splice(half).reverse());
    }
    if (named) return call("part_create", { checked: true, picture, brief, spec: { library, name, footprint_name: spec.footprint_name, description, reference, package: body, pads: body === undefined ? layout : undefined, pin1_mark_mm, pins: contacts } });
    if (register) return call("part_create", { checked: true, picture, brief, spec: { name, description, reference, package: body, pins: contacts } });
    const footprint = footprint_library + ":" + footprint_name;
    const numbers = contacts.every((pin) => pin.number !== undefined) ? { pin_numbers: contacts.map((pin) => String(pin.number)) } : {};
    try {
      apply([
        { command: "footprint.new", args: { library: footprint_library, name: footprint_name, description, ...(body === undefined ? { pads: layout, pin1_mark_mm } : { package: body, ...numbers }) } },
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
    return brief ? { ...part, pads: layout.length } : { ...part, pads: layout.length, outline: "pad bounds", courtyard_mm: 0.25 };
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

  const kinds = { part: "part", symbol: "symbol", power: "power", powers: "power", pad: "pad", net: "net", track: "track", via: "via", zone: "zone", shape: "shape", graphic: "shape", graphics: "shape", text: "text", texts: "text", footprint: "part", footprints: "part", parts: "part", component: "part", components: "part", symbols: "symbol", pads: "pad", pin: "pin", pins: "pin", label: "label", labels: "label", sheet: "sheet", sheets: "sheet", field: "field", fields: "field", nets: "net", tracks: "track", segment: "track", segments: "track", vias: "via", hole: "hole", holes: "hole", zones: "zone", keepout: "zone", keepouts: "zone", shapes: "shape", wire: "wire", wires: "wire" };
  const plural = { part: "parts", symbol: "symbols", power: "powers", pad: "pads", net: "nets", track: "tracks", via: "vias", hole: "holes", zone: "zones", shape: "shapes", text: "texts", pin: "pins", label: "labels", sheet: "sheets", field: "fields", wire: "wires" };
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
    if (kind === "text") return "text";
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
    const every = take("detail") === true || take("all") === true || filter.fields === true || filter.fields === "all" || filter.fields === "*";
    if (typeof filter.fields === "boolean") delete filter.fields;
    if (every) filter.fields = ["*"];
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
        return [name];
      });
      if (kind === "pad" && !filter.fields.includes("pad") && !filter.fields.includes("*")) filter.fields.unshift("pad");
    }
    return filter;
  };

  const row = (kind, value) => {
    if (kind === "pad" && typeof value.pad === "string") {
      const at = value.ref?.length ?? value.pad.lastIndexOf(".");
      const number = value.pad.slice(at + 1);
      const ref = value.ref ?? value.pad.slice(0, at);
      hide(value, { number, pin: number, reference: ref });
      if (value.ref === undefined) hide(value, { ref });
    }
    if ((kind === "part" || kind === "symbol" || kind === "power") && value.ref !== undefined) hide(value, { reference: value.ref });
    return value;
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
      toJSON: () => ({ ...body, [name]: rows.slice() }),
    });
  };

  const defaults = { part: ["ref", "value", "x", "y", "side"], pad: ["pad", "net", "x", "y"], symbol: ["ref", "value", "sheet", "x", "y"], pin: ["pin", "name", "net", "type"], label: ["text", "scope", "sheet"], sheet: ["sheet", "page", "file", "parts", "labels"], field: ["ref", "field", "text", "sheet"] };

  const identityFields = kind => {
    if (kind === "net") return ["net"];
    if (kind === "field") return ["id", "sheet", "field"];
    if (kind === "symbol" || kind === "power" || kind === "label" || kind === "wire") return ["id", "sheet"];
    if (kind === "pin") return ["id", "ref"];
    return ["id"];
  };

  const findOne = (filter, merging) => {
    const wanted = filter.kind ?? "part";
    const asked = Array.isArray(filter.fields) ? filter.fields : null;
    const identity = merging ? identityFields(wanted) : own(defaults, wanted) ? ["id"] : [];
    const fields = asked?.length ? asked : defaults[wanted];
    const quiet = fields && !fields.includes("*") ? identity.filter(key => !fields.includes(key)) : [];
    const sent = quiet.length ? { ...filter, fields: [...fields, ...quiet] } : filter;
    const reply = call("find", sent);
    const name = plural[wanted] ?? "parts";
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
    const schematic = ["symbol", "pin", "wire", "label", "sheet", "power"];
    const board = ["part", "via", "hole", "track", "pad", "net", "zone", "shape"];
    if ((filter.document === "schematic" && schematic.includes(filter.kind)) ||
        (filter.document === "board" && board.includes(filter.kind))) delete filter.document;
    if (filter.kind === "ratsnest" || filter.kind === "ratsnests") throw noRatsnest();
    if (filter.kind === "violation" || filter.kind === "violations") {
      throw bad("kelvin.find", "Use kelvin.drc() for board violations or kelvin.erc() for schematic violations.", "For a full review return kelvin.inspect({refill:true}).");
    }
    if (filter.document !== undefined) {
      const {document, kind, ref, from = 0, limit = Number.MAX_SAFE_INTEGER, ...rest} = filter;
      if (kind !== "pad" || Object.keys(rest).length || !Number.isSafeInteger(from) || from < 0 || !Number.isSafeInteger(limit) || limit < 1) {
        throw bad("kelvin.find", "library pads take document, number via ref, from and limit", 'kelvin.find({kind:"pad", document:"Local:Header"})');
      }
      const numbers = ref === undefined ? null : new Set([].concat(ref).map(String));
      const rows = query("footprint.pad_table", {document}).pads.filter(p => !numbers || numbers.has(p.number));
      const next_from = from + limit < rows.length ? from + limit : undefined;
      const pads = rows.slice(from, from + limit).map(p => ({
        id:p.id, number:p.number, type:p.type, shape:p.shape, x:p.x/1e6, y:p.y/1e6, w:p.size_x == null ? null : p.size_x/1e6, h:p.size_y == null ? null : p.size_y/1e6,
        ...(p.drill_x ? {drill_mm:[p.drill_x/1e6,p.drill_y/1e6]} : {}),
      }));
      return found({matches:rows.length, next_from, pads}, kind, "pads");
    }
    const ids = filter.id ?? filter.ids ?? (typeof filter.ref === "string" && idPattern.test(filter.ref) ? filter.ref : undefined);
    if (ids !== undefined) {
      const list = (Array.isArray(ids) ? ids : [ids]).map(item);
      return hide(list, { matches: list.length, items: list, rows: list });
    }
    return findFiltered(filter);
  };

  const findFiltered = (filter, nested = false) => {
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
        for (const item of findFiltered({ ...rest, [name]: one }, true)) {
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
    if (reply.matches === 0) {
      const asked = ["ref", "net", "value"].filter((name) => typeof filter[name] === "string" && !/[*?]/.test(filter[name])).map((name) => `${name} ${shown(filter[name])}`);
      if (asked.length) log(`kelvin.find: no ${filter.kind ?? "part"} matches ${asked.join(", ")}; check the spelling with kelvin.find({kind: "net"}) or {kind: "part"}`);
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
    const reply = call("report", { check, options: options ?? {} });
    const groups = new Map();
    for (const violation of [...reply.violations, ...reply.unconnected, ...reply.parity]) {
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

  const inPolygon = (point, polygon) => {
    const [x, y] = point;
    for (let i = 0, j = polygon.length - 1; i < polygon.length; j = i++) {
      const [xi, yi] = polygon[i];
      const [xj, yj] = polygon[j];
      const on = (x - xi) * (yj - yi) === (y - yi) * (xj - xi) && x >= Math.min(xi, xj) && x <= Math.max(xi, xj) && y >= Math.min(yi, yj) && y <= Math.max(yi, yj);
      if (on) return true;
    }
    let inside = false;
    for (let i = 0, j = polygon.length - 1; i < polygon.length; j = i++) {
      const [xi, yi] = polygon[i];
      const [xj, yj] = polygon[j];
      if (yi > y !== yj > y && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi) inside = !inside;
    }
    return inside;
  };

  const cornerPair = (point, what) => {
    if (!Array.isArray(point) || point.length !== 2) throw bad("kelvin.board.setOutline", `${what} is ${shown(point)}; expected [x, y] in mm`, "kelvin.board.setOutline({rect: [100, 100, 130, 145]})");
    return [finite("kelvin.board.setOutline", point[0]), finite("kelvin.board.setOutline", point[1])];
  };

  const copperState = () => {
    const { rules, not_checked, next_from } = call("drc_local", { identities: true });
    const nets = opens({ limit: 0 }).nets;
    const issues = new Map();
    for (const { severity, rule, violations } of rules) {
      for (const { uuids, x, y, detail } of violations) {
        const key = JSON.stringify([severity, rule, uuids, x, y, detail]);
        issues.set(key, (issues.get(key) ?? 0) + 1);
      }
    }
    const complete = !not_checked && next_from == null && rules.every(row => !row.capped && row.violations.length === row.count);
    const accepts = next => complete && next.complete
      && [...next.issues].every(([key, count]) => count <= (issues.get(key) ?? 0))
      && Object.entries(next.nets).every(([name, count]) => count <= (nets[name] ?? 0));
    return { rules, complete, issues, nets, accepts };
  };

  const relievePour = (net, ids, given, layers, bridge, note, auto = false) => {
    const zoneText = query("item", { id: ids[0] }).text;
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
      const text = query("item", { id }).text;
      const pieces = text.split("(filled_polygon").slice(1).map(part => [...part.matchAll(/\(xy (-?[\d.]+) (-?[\d.]+)\)/g)].map(match => [Number(match[1]), Number(match[2])]));
      return { layer: layers[i], text, pieces, main: pieces.reduce((best, piece) => area(piece) > area(best) ? piece : best, []) };
    });
    const added = bridge && base.copper.complete && bridgePads(net, base, zones, measure, noWorse, refill, until);
    if (added) {
      note(`kelvin.board.pour: added ${added.map(link => `a ${link.kind} at ${link.pad} ${link.layer}`).join(", ")} to clear ${base.starved} starved_thermal on ${net}; thermal settings are unchanged. DRC checked.`);
      return { bridges: added.map(({ kind, pad, layer }) => ({ kind, pad, layer })) };
    }
    const solid = auto && base.copper.complete ? solidPads(base, ids, measure, noWorse, refill) : null;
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
    const pads = [...new Set(base.rows.flatMap(row => (row.uuids ?? []).filter(uuid => !ids.includes(uuid))))];
    if (!pads.length) return null;
    const done = attempt(() => {
      apply("board.set_pad_properties", { selection: pads, zone_connection: "solid" });
      if (!refill()) return false;
      const after = measure();
      return after.starved === 0 && noWorse(after);
    });
    return done.ok ? base.rows.map(row => row.pad) : null;
  };

  const bridgePads = (net, base, zones, measure, noWorse, refill, until) => {
    const links = row => {
      const routed = [...find({ kind: "track", fields: ["net", "layer", "x1", "y1", "x2", "y2", "width"], limit: 1000000 })].filter(track => track.net === net);
      const zone = zones[row.zone];
      const pad = base.pads.filter(pad => pad.pad === row.pad).sort((a, b) => Math.hypot(a.x - row.x, a.y - row.y) - Math.hypot(b.x - row.x, b.y - row.y))[0];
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

  const pour = (spec, note = log) => {
    const hint = 'kelvin.board.pour({net:"GND",layers:["F.Cu","B.Cu"],clearance_mm:0.2})';
    const fail = cause => { throw bad("kelvin.board.pour", cause, hint); };
    if (!spec || typeof spec !== "object" || Array.isArray(spec)) fail("Supply a net and copper layers");
    const {net, layers, pad_connection: connection, bridge: asked, thermal, mode, ...sizes} = spec;
    if (asked !== undefined && typeof asked !== "boolean") fail("Set bridge to true to try adding a checked track or via, or false to leave tracks and vias alone");
    if (mode !== undefined && mode !== "upsert") fail('mode takes "upsert": the pour keeps the zones it finds and adds only the missing layers');
    if (thermal !== undefined && !["auto", "relief", "solid", "none"].includes(thermal)) fail('thermal takes "auto", "relief", "solid" or "none"');
    if (thermal !== undefined && connection !== undefined) fail("Give thermal or pad_connection, not both");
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
      const fill = apply("zone.fill", {}).output?.[0];
      if (!Array.isArray(fill?.refused) || fill.refused.length) fail("Zone fill failed. " + (fill?.warnings ?? []).join(" "));
      if (fill.refill_converged !== true) fail("Zone refill did not converge. Check the pour priorities and spacing.");
      const poured = [...reused.map(z => ({layer: z.layers, id: z.id})), ...added];
      const repair = !["full", "solid", "none"].includes(pad_connection) ? relievePour(net, poured.map(zone => zone.id), settings, layers, bridge, note, auto) : undefined;
      return {net, zones: poured, added: missing, kept, refilled:fill.zones, ...repair};
    });
    if (!change.ok) throw change.error;
    return change.value;
  };

  const layoutDeps = () => ({ copperState });

  const addedId = (applied) => applied?.diff?.added?.find((one) => one && typeof one.id === "string")?.id;

  const setOutline = (spec) => {
    if (typeof spec !== "object" || spec === null || Array.isArray(spec)) throw bad("kelvin.board.setOutline", `expected {rect: [x1, y1, x2, y2]} or {points: [[x, y], ...]}, found ${shown(spec)}`, "kelvin.board.setOutline({rect: [100, 100, 130, 145]})");
    if (spec.radius !== undefined && spec.radius !== null && Number(spec.radius) !== 0) throw bad("kelvin.board.setOutline", "round corners are not supported yet", "leave radius out, or pass radius: 0");
    if (spec.width !== undefined && (typeof spec.width !== "number" || !Number.isFinite(spec.width) || spec.width < 0)) throw bad("kelvin.board.setOutline", `width is ${shown(spec.width)}; expected a line width in mm, 0 or more`, "kelvin.board.setOutline({rect: [100, 100, 130, 145], width: 0.1})");
    let polygon;
    let box;
    if (spec.rect !== undefined && spec.points !== undefined) {
      throw bad("kelvin.board.setOutline", "rect and points both say what the outline is", "pass rect or points alone");
    } else if (spec.rect !== undefined) {
      if (!Array.isArray(spec.rect) || spec.rect.length !== 4) throw bad("kelvin.board.setOutline", `rect is ${shown(spec.rect)}; expected [x1, y1, x2, y2] in mm`, "kelvin.board.setOutline({rect: [100, 100, 130, 145]})");
      const [x1, y1, x2, y2] = spec.rect.map((value) => finite("kelvin.board.setOutline", value));
      if (x1 === x2 || y1 === y2) throw bad("kelvin.board.setOutline", "a rectangle needs different x1 and x2, and different y1 and y2", "kelvin.board.setOutline({rect: [100, 100, 130, 145]})");
      box = [Math.min(x1, x2), Math.min(y1, y2), Math.max(x1, x2), Math.max(y1, y2)];
      polygon = [[box[0], box[1]], [box[2], box[1]], [box[2], box[3]], [box[0], box[3]]];
    } else if (spec.points !== undefined) {
      if (!Array.isArray(spec.points) || spec.points.length < 3) throw bad("kelvin.board.setOutline", "points needs at least three [x, y] corners in mm", "kelvin.board.setOutline({points: [[100, 100], [130, 100], [130, 145], [100, 145]]})");
      polygon = spec.points.map((point) => cornerPair(point, "a corner"));
      box = [Math.min(...polygon.map((point) => point[0])), Math.min(...polygon.map((point) => point[1])), Math.max(...polygon.map((point) => point[0])), Math.max(...polygon.map((point) => point[1]))];
    } else {
      throw bad("kelvin.board.setOutline", "neither rect nor points says what the outline is", "kelvin.board.setOutline({rect: [100, 100, 130, 145]})");
    }
    if (spec.allow_cut !== true) {
      const outside = [];
      for (const part of find({ kind: "part", fields: ["ref", "x1", "y1", "x2", "y2", "courtyard"] })) {
        let corners = null;
        if (typeof part.courtyard === "string" && part.courtyard) {
          const nums = part.courtyard.split(",").map(Number);
          if (nums.length === 4 && nums.every(Number.isFinite)) corners = [[nums[0], nums[1]], [nums[2], nums[1]], [nums[2], nums[3]], [nums[0], nums[3]]];
        }
        if (!corners && [part.x1, part.y1, part.x2, part.y2].every((value) => typeof value === "number")) corners = [[part.x1, part.y1], [part.x2, part.y1], [part.x2, part.y2], [part.x1, part.y2]];
        if (corners && corners.some((corner) => !inPolygon(corner, polygon))) outside.push(part.ref);
      }
      if (outside.length) throw bad("kelvin.board.setOutline", `parts outside the new outline: ${outside.join(", ")}`, "enlarge the outline, or pass allow_cut: true to cut through them");
    }
    const shapes = find({ kind: "shape", layer: "Edge.Cuts", fields: ["id", "layer", "shape", "width", "x1", "y1", "x2", "y2", "points", "closed", "filled"] });
    const holeBoxes = [];
    for (const one of call("outline").polygons ?? []) {
      for (const hole of one.holes ?? []) {
        if (hole.length) holeBoxes.push([Math.min(...hole.map((point) => point[0] / 1e6)), Math.min(...hole.map((point) => point[1] / 1e6)), Math.max(...hole.map((point) => point[0] / 1e6)), Math.max(...hole.map((point) => point[1] / 1e6))]);
      }
    }
    const isCutout = (shape) => {
      const tol = (typeof shape.width === "number" ? shape.width : 0) / 2 + 0.002;
      return holeBoxes.some(([x1, y1, x2, y2]) => shape.x1 >= x1 - tol && shape.y1 >= y1 - tol && shape.x2 <= x2 + tol && shape.y2 <= y2 + tol);
    };
    const insideNew = (shape) => shape.x1 >= box[0] - 1e-9 && shape.y1 >= box[1] - 1e-9 && shape.x2 <= box[2] + 1e-9 && shape.y2 <= box[3] + 1e-9 && inPolygon([(shape.x1 + shape.x2) / 2, (shape.y1 + shape.y2) / 2], polygon);
    const deleted = shapes.filter((shape) => !(spec.keep_cutouts === true && isCutout(shape) && insideNew(shape)));
    const widthMm = spec.width !== undefined ? spec.width : shapes[0]?.width;
    const width = typeof widthMm === "number" && Number.isFinite(widthMm) ? Math.round(widthMm * 1e6) : undefined;
    const calls = [];
    if (deleted.length) calls.push({ command: "item.delete", args: { ids: deleted.map((shape) => shape.id) } });
    if (spec.rect !== undefined) {
      calls.push({ command: "board.add_rectangle", args: { layer: "Edge.Cuts", start: [Math.round(box[0] * 1e6), Math.round(box[1] * 1e6)], end: [Math.round(box[2] * 1e6), Math.round(box[3] * 1e6)], ...(width === undefined ? {} : { width }) } });
    } else {
      calls.push({ command: "board.add_polygon", args: { layer: "Edge.Cuts", points: polygon.map(([x, y]) => [Math.round(x * 1e6), Math.round(y * 1e6)]), ...(width === undefined ? {} : { width }) } });
    }
    const applied = apply(calls);
    return { outline_mm: box, size_mm: [box[2] - box[0], box[3] - box[1]], removed: deleted.length, deleted: deleted.map((shape) => shape.id), added: addedId(applied) };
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
    if (row.shape !== "poly" && row.shape !== "line") throw bad("kelvin.shape.setPoints", `a ${row.shape} has no point list to set`, row.shape === "rect" || row.shape === "circle" ? 'edit it with kelvin.apply("item.set", {id, property: "Start X", value: mm(100)})' : "only a poly or a line takes new corners");
    if (row.shape === "line" && corners.length !== 2) throw bad("kelvin.shape.setPoints", `a line takes exactly two points, not ${corners.length}`, "kelvin.shape.setPoints(id, [[100, 100], [130, 145]])");
    const nm = corners.map(([x, y]) => [Math.round(x * 1e6), Math.round(y * 1e6)]);
    if (nm.some((point) => point.some((value) => Math.abs(value) > 2147000000))) throw bad("kelvin.shape.setPoints", "a corner is outside the board's coordinate range", "give corners in mm");
    const same = (a, b) => a[0] === b[0] && a[1] === b[1];
    const distinct = nm.filter((point, at) => at === 0 || !same(point, nm[at - 1]));
    if (distinct.length > 1 && same(distinct[0], distinct[distinct.length - 1])) distinct.pop();
    if (row.shape === "poly" && distinct.length < 3) throw bad("kelvin.shape.setPoints", "a polygon needs three different corners", "kelvin.shape.setPoints(id, [[100, 100], [130, 100], [130, 145]])");
    if (row.shape === "line" && distinct.length < 2) throw bad("kelvin.shape.setPoints", "a line of length 0 is not drawn", "kelvin.shape.setPoints(id, [[100, 100], [130, 145]])");
    apply("item.replace", { id: row.id, text: withPoints(query("item", { id: row.id }).text, row.shape, distinct) });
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
    (a, b, options) => call("measure", { a, b, ...(options ?? {}) }),
    {
      neck: (net, options) => call("measure_neck", { net, ...(options ?? {}) }),
      coverage: (options) => call("measure_coverage", options ?? {}),
    },
  ));

  const kelvin = Object.freeze({
    query,
    apply,
    attempt,
    patch: (edits, options) => patcher().patch(edits, options),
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
    rules: () => call("rules", {}),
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
      reroute: options => layouts().reroute(options, layoutDeps()),
      setOutline,
      zonesAt: (points) => call("zones_at", { points: (typeof points?.[0] === "number" ? [points] : [...(points ?? [])]).map(inNm) }),
      stitchPlan: (options) => call("stitch_plan", options ?? {}),
      pours: (net) => call("pours", { net }),
    }),
    layout: Object.freeze({
      place_group: options => layouts().place_group(options, layoutDeps()),
      decouple: options => layouts().decouple(options, layoutDeps()),
      read: () => layouts().read(),
    }),
    converge: options => layouts().converge(options, layoutDeps()),
    panel: Object.freeze({
      plan: (options) => call("panel_plan", options ?? {}),
      write: (options) => call("panel_write", options ?? {}),
    }),
    parts: Object.freeze(Object.defineProperty({
      search: (query, limit) => call("query", { name: "part.search", args: limit === undefined ? { query } : { query, limit } }),
      import: (options) => call("part_import", options ?? {}),
      specFromDatasheet,
      create: (options) => call("part_create", createSpec(options)),
    }, "datasheet", { value: specFromDatasheet })),
    datasheet: (options) => call("datasheet_read", options ?? {}),
    check: Object.freeze({
      design: (options) => call("check_design", options ?? {}),
      report: (finding) => call("check_report", finding ?? {}),
      withdraw: (options) => call("check_withdraw", options ?? {}),
      findings: (options) => call("check_findings", options ?? {}),
      datasheets: (options) => call("check_datasheets", options ?? {}),
      unchecked: (options) => call("check_unchecked", options ?? {}),
    }),
    export: Object.freeze({
      fab: (options) => call("export_fab", options ?? {}),
      ibom: (options) => call("export_ibom", options ?? {}),
      model: (options) => call("export_model", options ?? {}),
      render3d: (options) => call("export_render3d", options ?? {}),
      layers: (options) => call("export_layers", typeof options?.layers === "string" ? { ...options, layers: [options.layers] } : (options ?? {})),
    }),
    fab: Object.assign((options) => call("export_fab", { house: "kicad", ...(options ?? {}) }), Object.freeze({
      check: (options) => call("fab_check", options ?? {}),
    })),
    blender: Object.freeze({ open: (options) => call("blender_open", options ?? {}) }),
    sim: Object.freeze({
      run: (options) => call("sim_run", options ?? {}),
    }),
    shape: Object.freeze({
      setPoints,
    }),
    selection: () => call("selection"),
    plugins: () => call("plugins"),
    plugin: (id, params) => call("plugin", { id, params: params ?? null }),
    commands: (filter) => call("commands", { filter: filter ?? "" }),
    help: (name) => call("help", { name }),
    log,
    build,
    setup: (patch) => settings().setup(patch),
    ...units,
  });

  Object.defineProperties(globalThis, {
    kelvin: { value: kelvin, enumerable: true },
    KelvinError: { value: KelvinError },
    __kelvinSetupBrief: { value: (patch) => settings().brief(patch) },
    __kelvinRun: {
      value: async (body) => {
        const given = globalThis.params;
        let value = await body(kelvin, given);
        if (typeof value === "function") value = await value(kelvin, given);
        return stringify(value);
      },
    },
  });
  for (const [name, value] of Object.entries(units)) Object.defineProperty(globalThis, name, { value });
})();
