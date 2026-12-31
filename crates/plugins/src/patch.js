"use strict";
((layouts, fields, library, rowsOfKind) => {
  const k = globalThis.kelvin;
  const FLAGS = { dnp: ["dnp", true], in_bom: ["exclude_from_bom", false], on_board: ["exclude_from_board", false], in_pos: ["exclude_from_pos_files", false], in_sim: ["exclude_from_sim", false] };
  const KEYS = ["ref", "id", "value", "footprint", "symbol", "fields", "pins", ...Object.keys(FLAGS), "pos", "angle", "x", "y", "rot", "side", "layer", "net", "width", "locked", "text", "size", "drill", "label", "unit", "models", "shape", "number", "type", "w", "h", "mask", "paste", "mask_mm", "paste_mm"];
  const TAKES = {
    symbol: ["symbol", "fields", "flags", "pos", "angle", "pins", "unit"],
    part: ["fields", "flags", "pos", "angle", "layer", "locked", "pins", "label", "models"],
    pad: ["net", "pos", "angle", "size", "drill", "shape", "number", "type", "w", "h", "mask", "paste", "mask_mm", "paste_mm"],
  };
  const SET = { shown: "Visible", text: "Text", size: ["Width", "Height"], angle: "Orientation", layer: "Layer", locked: "Locked" };
  const SIDES = { both: ["F", "B"], front: ["F"], back: ["B"], none: [] };
  const PAD = /^[^\s.:]+[.:][^\s.:]+$/;
  const ID = /^(id:)?(#[0-9a-fA-F]{4,}|[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12})$/;
  const own = (map, key) => Object.prototype.hasOwnProperty.call(map, key);
  const finite = (v) => typeof v === "number" && Number.isFinite(v);
  const matcher = (pattern) => new RegExp("^" + pattern.replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*").replace(/\?/g, ".") + "$");

  const refuse = (problems) => {
    const shown = problems.slice(0, 6).map(({ at, why }) => `${at}: ${why}`);
    if (problems.length > 6) shown.push(`${problems.length - 6} more`);
    return new KelvinError({
      error: "bad arguments",
      target: "kelvin.patch",
      cause: `${problems.length} problem${problems.length === 1 ? "" : "s"}, nothing was changed. ${shown.join("; ")}`,
      hint: 'kelvin.patch([{ref: "R1", value: "10k"}, {ref: "R2", value: "4k7", pos: [20, 30]}])',
      reason: "bad_argument",
      operation: "kelvin.patch",
      effects: { memory: "unchanged", disk: "unchanged", exports: "none" },
      problems,
      next: 'kelvin.help("kelvin.patch")',
    });
  };

  const separate = (wires) => {
    const pins = [...k.find({ kind: "pin", fields: ["ref", "number", "net", "sheet", "unit", "x", "y"], limit: 1000000 }).pins].filter((pin) => !pin.ref.startsWith("#"));
    const nameOf = (pin) => `${pin.ref}.${pin.number}`;
    const unitOf = (pin) => `${pin.sheet} ${pin.ref} ${pin.unit ?? ""}`;
    const seats = new Map(), units = new Map();
    for (const pin of pins) {
      (seats.get(seatOf(pin)) ?? seats.set(seatOf(pin), []).get(seatOf(pin))).push(pin);
      (units.get(unitOf(pin)) ?? units.set(unitOf(pin), []).get(unitOf(pin))).push(pin);
    }
    const moved = new Map();
    for (const crowd of seats.values()) {
      if (new Set(crowd.map(unitOf)).size < 2 || !crowd.some((pin) => own(wires, nameOf(pin)))) continue;
      const [least, ...others] = [...new Set(crowd.map(unitOf))].sort((a, b) => units.get(a).length - units.get(b).length);
      moved.set(least, units.get(least));
      for (const pin of [...units.get(least), ...crowd]) if (!own(wires, nameOf(pin))) wires[nameOf(pin)] = !pin.net || /^unconnected-\(/.test(pin.net) ? null : pin.net;
      others.slice(0, -1).forEach((other) => moved.set(other, units.get(other)));
    }
    if (!moved.size) return [];
    const taken = [...pins, ...["label", "power"].flatMap((kind) => [...k.find({ kind, fields: ["sheet", "x", "y"], limit: 1000000 })])];
    const calls = [];
    for (const [unit, own_pins] of moved) {
      const [{ ref, sheet }] = own_pins;
      const row = [...k.find({ kind: "symbol", ref, fields: ["id", "sheet", "unit", "x", "y"], limit: 1000 })].find((one) => one.sheet === sheet && `${one.unit ?? ""}` === `${own_pins[0].unit ?? ""}`) ?? k.find({ kind: "symbol", ref, fields: ["id", "sheet", "x", "y"] })[0];
      const clear = ([dx, dy]) => own_pins.every((pin) => pin.x + dx > 20 && pin.y + dy > 20) && !taken.some((other) => other.sheet === sheet && own_pins.some((pin) => Math.abs(other.x - pin.x - dx) < 15 && Math.abs(other.y - pin.y - dy) < 7.6));
      let shift;
      for (let ring = 1; !shift && ring < 40; ring++) for (let a = -ring; !shift && a <= ring; a++) shift = [[ring, a], [a, ring], [-ring, a], [a, -ring]].map(([x, y]) => [x * 12.7, y * 12.7]).find(clear);
      own_pins.forEach((pin) => taken.push({ sheet, x: pin.x + shift[0], y: pin.y + shift[1] }));
      ["X", "Y"].forEach((axis, at) => calls.push({ command: "item.set", args: { id: row.id, property: `Position ${axis}`, value: k.mm((at ? row.y : row.x) + shift[at]) } }));
    }
    k.apply(calls);
    return [...new Set([...moved.values()].map(([pin]) => pin.ref))];
  };

  const AUTOMATIC = /(^|\/)(Net|unconnected)-\(/;
  const rewired = (wires) => {
    const pins = [...k.find({ kind: "pin", fields: ["ref", "number", "net", "sheet", "x", "y"], limit: 1000000 }).pins].filter((pin) => !pin.ref.startsWith("#"));
    const nameOf = (pin) => `${pin.ref}.${pin.number}`;
    const turns = [];
    for (const ref of new Set(Object.keys(wires).map((pin) => pin.slice(0, pin.indexOf("."))))) {
      const own_pins = pins.filter((pin) => pin.ref === ref);
      const [a, b] = own_pins;
      if (own_pins.length !== 2 || a.net === b.net || wires[nameOf(a)] !== b.net || wires[nameOf(b)] !== a.net) continue;
      const rows = [...k.find({ kind: "symbol", ref, fields: ["id", "ref", "x", "y"] })].filter((row) => row.ref === ref);
      const near = (u, v) => Math.abs(u - v) < 0.001;
      const flip = near(a.y, b.y) ? "left_right" : near(a.x, b.x) ? "top_bottom" : undefined;
      if (rows.length !== 1 || !flip || !near(a.x + b.x, 2 * rows[0].x) || !near(a.y + b.y, 2 * rows[0].y)) continue;
      turns.push({ command: "item.mirror", args: { ids: [rows[0].id], flip } });
      own_pins.forEach((pin) => delete wires[nameOf(pin)]);
    }
    const names = new Map();
    for (const [pin, net] of Object.entries(wires)) {
      if (typeof net !== "string" || !AUTOMATIC.test(net)) continue;
      const mate = names.has(net) ? undefined : pins.find((one) => one.net === net && !own(wires, nameOf(one)));
      if (!names.has(net)) names.set(net, (mate ? nameOf(mate) : pin).replace(".", "_"));
      wires[pin] = mate ? nameOf(mate) : names.get(net);
    }
    return turns;
  };

  const seatOf = ({ sheet, x, y }) => `${sheet} ${x.toFixed(3)} ${y.toFixed(3)}`;
  const text = (v) => typeof v === "string" || finite(v) ? String(v) : undefined;

  const wanted = (entry, at, problems) => {
    const set = {};
    const note = (why) => problems.push({ at, why });
    for (const key of Object.keys(entry)) {
      if (!KEYS.includes(key)) note(`${key} is not a patch key; use ${KEYS.join(", ")}`);
    }
    const fields = {};
    if (entry.value !== undefined) {
      const t = text(entry.value);
      if (t === undefined) note("value is text or a number");
      else fields.Value = t;
    }
    if (entry.footprint !== undefined) {
      if (typeof entry.footprint !== "string") note('footprint is a library name such as "Resistor_SMD:R_0603_1608Metric"');
      else fields.Footprint = entry.footprint;
    }
    if (entry.symbol !== undefined) {
      if (typeof entry.symbol !== "string" || !entry.symbol.includes(":")) note('symbol is a library name such as "Device:C_Polarized"');
      else set.symbol = entry.symbol;
    }
    if (entry.fields !== undefined) {
      if (!entry.fields || typeof entry.fields !== "object" || Array.isArray(entry.fields)) note('fields is an object such as {MPN: "RC0603"}');
      else {
        for (const [name, v] of Object.entries(entry.fields)) {
          const t = v === null ? null : text(v);
          if (t === undefined) note(`fields.${name} is text, a number, or null to remove it`);
          else if (own(fields, name) && fields[name] !== t) note(`${name} is set twice`);
          else fields[name] = t;
        }
      }
    }
    if (Object.keys(fields).length) set.fields = fields;
    if (entry.pins !== undefined) {
      if (!entry.pins || typeof entry.pins !== "object" || Array.isArray(entry.pins) || !Object.values(entry.pins).every((net) => net === null || (typeof net === "string" && net.trim()))) note('pins is an object from pin number or name to net, such as {1: "GND", EN: "+3V3", 7: null}');
      else set.pins = entry.pins;
    }
    for (const [key, [attribute, sense]] of Object.entries(FLAGS)) {
      if (entry[key] === undefined) continue;
      if (typeof entry[key] !== "boolean") note(`${key} is true or false`);
      else (set.flags ??= {})[attribute] = entry[key] === sense;
    }
    const given = [entry.x, entry.y];
    if (given.filter((v) => v === undefined).length === 1 && typeof entry.ref === "string") {
      const [part] = k.parts(entry.ref);
      if (part) given.forEach((v, axis) => { if (v === undefined) given[axis] = part[["x", "y"][axis]]; });
    }
    const named = { pos: given.every((v) => v === undefined) ? undefined : given, angle: entry.rot, layer: entry.side && (entry.side === "back" ? "B.Cu" : "F.Cu") };
    for (const [key, value] of Object.entries(named)) {
      if (value === undefined) continue;
      if (entry[key] !== undefined) note(`${key} is set twice`);
      else entry = { ...entry, [key]: value };
    }
    if (entry.pos !== undefined) {
      if (!Array.isArray(entry.pos) || entry.pos.length !== 2 || !entry.pos.every(finite)) note("pos is [x, y] in mm");
      else set.pos = entry.pos.map(k.mm);
    }
    if (entry.angle !== undefined) {
      if (!finite(entry.angle)) note("angle is degrees");
      else set.angle = ((entry.angle % 360) + 360) % 360;
    }
    for (const key of ["layer", "net", "text"]) {
      if (entry[key] === undefined) continue;
      if (typeof entry[key] !== "string") note(`${key} is text`);
      else set[key] = entry[key];
    }
    if (entry.width !== undefined) {
      if (!finite(entry.width) || entry.width <= 0) note("width is a positive number in mm");
      else set.width = k.mm(entry.width);
    }
    if (entry.size !== undefined) {
      const given = [entry.size].flat();
      if (given.length > 2 || !given.every((v) => finite(v) && v > 0)) note("size is the letter height of a text, or the size of a pad as a number or [width, height], in mm");
      else set.size = Array.isArray(entry.size) ? entry.size.map(k.mm) : k.mm(entry.size);
    }
    if (entry.unit !== undefined) {
      if (!Number.isInteger(entry.unit) || entry.unit < 1) note("unit is 1, 2, ...");
      else set.unit = entry.unit;
    }
    if (entry.models !== undefined) set.models = [].concat(entry.models).filter(Boolean).map((one) => typeof one === "string" ? { filename: one } : one);
    for (const key of ["shape", "number", "type"]) {
      if (entry[key] === undefined) continue;
      if (typeof entry[key] !== "string") note(`${key} is text`);
      else set[key] = entry[key];
    }
    for (const key of ["w", "h"]) {
      if (entry[key] === undefined) continue;
      if (!finite(entry[key]) || entry[key] <= 0) note(`${key} is a positive number in mm`);
      else set[key] = entry[key];
    }
    for (const key of ["mask", "paste"]) {
      if (entry[key] === undefined) continue;
      if (!own(SIDES, entry[key])) note(`${key} is ${Object.keys(SIDES).join(", ")}: the sides where the solder ${key} is open`);
      else set[key] = entry[key];
    }
    for (const key of ["mask_mm", "paste_mm"]) {
      if (entry[key] === undefined) continue;
      if (entry[key] !== null && !finite(entry[key])) note(`${key} is the margin around the pad in mm, or null for the board's value`);
      else set[key] = entry[key];
    }
    if (entry.drill !== undefined) {
      const given = [entry.drill].flat();
      if (given.length > 2 || !given.every((v) => finite(v) && v > 0)) note("drill is a diameter, or [width, height] for a slot, in mm");
      else set.drill = given.map(k.mm);
    }
    if (entry.label !== undefined) {
      const given = typeof entry.label === "boolean" ? { shown: entry.label } : entry.label;
      const checks = { field: (v) => typeof v === "string", shown: (v) => typeof v === "boolean", pos: (v) => Array.isArray(v) && v.length === 2 && v.every(finite), angle: finite, size: (v) => finite(v) && v > 0, layer: (v) => typeof v === "string" };
      if (!given || typeof given !== "object" || !Object.keys(given).length || !Object.entries(given).every(([key, v]) => own(checks, key) && checks[key](v))) note('label is false to hide the printed reference, true to show it, or {pos: [x, y] in mm, size, angle, layer, shown, field: "Value"}');
      else set.label = { ...given, ...(given.pos ? { pos: given.pos.map(k.mm) } : {}), ...(given.size ? { size: k.mm(given.size) } : {}) };
    }
    if (entry.locked !== undefined) {
      if (typeof entry.locked !== "boolean") note("locked is true or false");
      else set.locked = entry.locked;
    }
    return set;
  };

  const SUPPLY = [[/^(V\+|VDD\d*|VCC\d*|AVDD|DVDD|VS\+?|VSUP|VIN)$/, "supply+"], [/^(V-|VSS\d*|VEE|GND\d*|AGND|DGND|VS-)$/, "supply-"]];
  const roleOf = ({ name, type }) => {
    const plain = (name ?? "").replace(/~?\{([^}]*)\}/g, "$1").replace(/^~$/, "").toUpperCase();
    if (!plain || plain === "OUT" || plain === "OUTPUT") return type === "output" ? "output" : "";
    if (/^(IN)?\+$|^\+IN$/.test(plain)) return "+";
    if (/^(IN)?-$|^-IN$/.test(plain)) return "-";
    return SUPPLY.find(([names]) => names.test(plain))?.[1] ?? plain;
  };
  const sameRole = (before, now) => {
    const pairs = new Map();
    for (const ref of new Set([...before.values()].map((pin) => pin.ref))) {
      const was = [...before].filter(([, pin]) => pin.ref === ref), is = [...now].filter(([, pin]) => pin.ref === ref);
      const only = (rows, role, unit) => {
        const found = rows.filter(([, pin]) => pin.role === role && (unit === undefined || pin.unit === unit));
        return role && found.length === 1 ? found[0][0] : undefined;
      };
      let moves = false;
      for (const [key, { role, unit }] of is) {
        const old = only(is, role) && (only(was, role, unit) ?? only(was, role));
        if (!old) continue;
        pairs.set(old, key);
        moves ||= old !== key;
      }
      for (const [key] of was) if (!pairs.has(key)) pairs.set(key, !moves && now.has(key) ? key : undefined);
    }
    return pairs;
  };

  const rowsOf = (found, plural) => found[plural] ?? Array.from(found);
  const find = (filter, plural, warnings) => {
    try {
      return rowsOf(k.find({ ...filter, quiet: true }), plural);
    } catch (error) {
      if (!(error instanceof KelvinError)) throw error;
      warnings.push(error.cause);
      return [];
    }
  };

  const targets = (entry, at, problems) => {
    const out = [];
    const warnings = [];
    const hasRef = entry.ref !== undefined;
    if (hasRef === (entry.id !== undefined)) {
      problems.push({ at, why: "give ref or id" });
      return out;
    }
    const names = [].concat(hasRef ? entry.ref : entry.id).flatMap((v) => typeof v === "string" ? (hasRef ? v.split(",").map((s) => s.trim()).filter(Boolean) : [v]) : [v]);
    const bad = names.filter((v) => typeof v !== "string");
    if (!names.length || bad.length) {
      problems.push({ at, why: `${hasRef ? "ref" : "id"} is a name or a list of names` });
      return out;
    }
    if (!hasRef) {
      for (const id of names) {
        let row;
        try {
          row = k.item(id);
        } catch (error) {
          if (!(error instanceof KelvinError)) throw error;
          problems.push({ at, why: `id ${id}: ${error.cause}` });
          continue;
        }
        const kind = row.kind === "gr_text" ? "text" : row.kind;
        if (own(TAKES, kind)) out.push({ kind, id: row.id, name: (kind === "pad" ? row.pad : row.ref) ?? id });
        else problems.push({ at, why: `id ${id} is a ${row.kind}; patch takes ${Object.keys(TAKES).join(", ")}` });
      }
      return out;
    }
    const pads = names.filter((v) => PAD.test(v));
    const plain = names.filter((v) => !PAD.test(v));
    const seen = new Set();
    const add = (kind, row, name) => {
      if (seen.has(row.id)) return;
      seen.add(row.id);
      out.push({ kind, id: row.id, name, unit: Number(row.unit) || 1 });
    };
    const hits = [];
    if (plain.length) {
      for (const row of find({ kind: "symbol", ref: plain, fields: ["ref", "id", "unit"] }, "symbols", warnings)) add("symbol", row, row.ref), hits.push(row.ref);
      for (const row of find({ kind: "part", ref: plain, fields: ["ref", "id"] }, "parts", warnings)) add("part", row, row.ref), hits.push(row.ref);
    }
    if (pads.length) {
      for (const row of find({ kind: "pad", ref: pads, fields: ["pad", "id"] }, "pads", warnings)) add("pad", row, row.name), hits.push(row.name);
    }
    for (const name of names) {
      const same = /[*?]/.test(name) ? matcher(name) : { test: (v) => v === name.replace(":", ".") };
      if (!hits.some((hit) => same.test(hit))) problems.push({ at, why: `${name} matches no symbol, footprint or pad${warnings.length ? ` (${warnings[0]})` : ""}` });
    }
    return out;
  };

  const sides = { f: "front", front: "front", b: "back", back: "back" };

  const warnSplitPads = (rows) => {
    const wired = new Map(rows.filter((row) => row.kind === "pad" && row.set.net !== undefined).map((row) => [row.id, row.name]));
    if (!wired.size) return;
    const refs = [...new Set([...wired.values()].map((name) => name.slice(0, name.lastIndexOf("."))))];
    const pads = k.find({ kind: "pad", ref: refs, fields: ["pad", "net", "id"], limit: 1000000 }).pads;
    const named = new Set(pads.filter((pad) => wired.has(pad.id)).map((pad) => pad.name));
    const nets = new Map();
    for (const pad of pads) {
      if (!named.has(pad.name) || own(pad, "selector")) continue;
      const net = /^unconnected-\(/.test(pad.net) ? "" : pad.net;
      (nets.get(pad.name) ?? nets.set(pad.name, new Set()).get(pad.name)).add(net);
    }
    for (const [name, held] of nets) if (held.size > 1) console.warn(`${name}: its pads are now on different nets (${[...held].map((net) => net || "no net").join(", ")}); a row or id changes one pad, "${name}" changes every pad of that number`);
  };

  const removed = (refs, options) => {
    const problems = [], gone = new Set(), ids = new Set();
    for (const target of targets({ ref: refs }, "remove", problems)) {
      if (target.kind === "pad") problems.push({ at: "remove", why: `${target.name} is a pad; name the part` });
      ids.add(target.id);
      gone.add(target.name);
    }
    if (problems.length) throw refuse(problems);
    const { board, schematic } = k.summary();
    const netsOfPins = () => new Map((schematic ? [...k.find({ kind: "pin", fields: ["ref", "number", "net"], limit: 1000000 })] : [])
      .filter((pin) => !pin.ref.startsWith("#") && !gone.has(pin.ref)).map((pin) => [`${pin.ref}.${pin.number}`, pin.net]));
    const dangling = () => new Set(board ? (k.apply("board.cleanup_tracks_and_vias", { dangling_tracks: true, dangling_vias: true, dry_run: true }).output?.[0]?.report ?? []).flatMap((row) => row.items) : []);
    const opens = () => (board ? k.board.opens({ limit: 0 }).nets : {});
    const before = dangling(), linked = opens(), named = netsOfPins();
    k.apply("item.delete", { ids: [...ids], tidy_wires: true });
    const renames = new Map();
    for (const [pin, net] of netsOfPins()) {
      const from = named.get(pin);
      if (from === undefined || from === net || /^(Net|unconnected)-\(/.test(from)) continue;
      const key = JSON.stringify([from, net]);
      if (!renames.has(key)) renames.set(key, { from, to: net, pins: [] });
      renames.get(key).pins.push(pin);
    }
    let copper = 0;
    for (let round = 0; board && round < 100; round++) {
      const fresh = [...dangling()].filter((id) => !before.has(id));
      if (!fresh.length) break;
      copper += fresh.length;
      k.apply("item.delete", { ids: fresh });
    }
    const cut = Object.entries(opens()).filter(([net, count]) => count > (linked[net] ?? 0)).map(([net]) => net);
    const joined = cut.length ? k.board.autoroute({ nets: cut }) : undefined;
    return { removed: [...gone], ...(renames.size ? { nets_renamed: [...renames.values()] } : {}), ...(joined ? { joined_again: cut } : {}), ...(copper ? { tracks_removed: copper } : {}) };
  };

  const patchParts = (first, second, third) => {
    const nulls = second === null ? [].concat(first) : first && typeof first === "object" && !Array.isArray(first) ? Object.keys(first).filter((ref) => first[ref] === null && !KEYS.includes(ref)) : [];
    if (nulls.length) {
      const rest = second === null ? {} : Object.fromEntries(Object.entries(first).filter(([, change]) => change !== null));
      const how = second === null ? third : second;
      if (how?.preview) throw refuse([{ at: nulls.join(", "), why: "a removal has no preview; use do with preview: true" }]);
      const done = removed(nulls);
      return Object.keys(rest).length ? { ...done, ...patchParts(rest, second) } : done;
    }
    const named = (typeof first === "string" || (Array.isArray(first) && first.length > 0 && first.every((one) => typeof one === "string"))) && second && typeof second === "object";
    const isMap = first && typeof first === "object" && !Array.isArray(first) && Object.keys(first).length > 0
      && Object.entries(first).every(([key, change]) => !KEYS.includes(key) && change && typeof change === "object" && !Array.isArray(change));
    const [edits, options] = named ? [{ ref: first, ...second }, third]
      : [isMap ? Object.entries(first).map(([key, change]) => ({ [ID.test(key) ? "id" : "ref"]: key, ...change })) : first, second];
    const list = Array.isArray(edits) ? edits : edits && typeof edits === "object" ? [edits] : undefined;
    if (!list || !list.length) throw refuse([{ at: "edits", why: "give one patch or a list of patches: {ref | id, value, fields, pos, angle, layer, net, width, locked}" }]);
    const problems = [];
    const plan = new Map();
    list.forEach((entry, index) => {
      const at = list.length === 1 && !Array.isArray(edits) ? "patch" : `edits[${index}]`;
      if (!entry || typeof entry !== "object" || Array.isArray(entry)) {
        problems.push({ at, why: "a patch is an object such as {ref: \"R1\", value: \"10k\"}" });
        return;
      }
      const set = wanted(entry, at, problems);
      if (!Object.keys(set).length && !problems.some((p) => p.at === at)) problems.push({ at, why: `nothing to change; add ${KEYS.slice(2).join(", ")}` });
      const hit = targets(entry, at, problems);
      const used = new Set();
      const seated = new Set(hit.filter((target) => target.kind === "part").map((target) => target.name));
      for (const target of hit) {
        const takes = TAKES[target.kind];
        let row = plan.get(target.id);
        if (!row) plan.set(target.id, row = { ...target, set: {}, at });
        for (const [key, value] of Object.entries(set)) {
          if (!takes.includes(key) || (target.kind === "symbol" && (key === "pos" || key === "angle") && seated.has(target.name))) continue;
          used.add(key);
          if (key === "fields" || key === "flags") {
            const held = row.set[key] ??= {};
            for (const [name, text] of Object.entries(value)) {
              if (own(held, name) && held[name] !== text) problems.push({ at, why: `${target.name} ${name} is set to "${held[name]}" by ${row.at} and "${text}" here` });
              held[name] = text;
            }
          } else {
            if (own(row.set, key) && JSON.stringify(row.set[key]) !== JSON.stringify(value)) problems.push({ at, why: `${target.name} ${key} is set twice with different values` });
            row.set[key] = value;
          }
        }
      }
      if (hit.length) {
        for (const key of Object.keys(set)) {
          if (!used.has(key)) {
            const kinds = [...new Set(hit.map((t) => t.kind))];
            problems.push({ at, why: `${key === "fields" ? "value and fields do" : key + " does"} not apply to ${kinds.map((kind) => kind === "part" ? "footprint" : kind).join(" or ")}; ${kinds.map((kind) => `${kind === "part" ? "footprint" : kind} takes ${TAKES[kind].map((key) => key === "fields" ? "value, fields" : key).join(", ")}`).join("; ")}` });
          }
        }
      }
    });

    const singles = [], renewed = [];
    const swaps = new Map();
    const symbols = [...plan.values()].filter((row) => row.kind === "symbol" && Object.keys(row.set).length);
    const drawn = new Set(symbols.map((row) => row.name));
    const known = symbols.some((row) => row.set.fields) ? new Map(k.query("symbol.fields").rows.map((row) => [row.id, row.fields])) : new Map();
    const follow = new Set();
    let swap = false;
    const wires = {};
    const touched = new Set();
    let tech;
    const techOf = (id) => {
      tech ??= new Map([...k.find({ kind: "pad", ref: [...new Set([...plan.values()].filter((one) => one.kind === "pad").map((one) => one.name.slice(0, one.name.lastIndexOf("."))))], fields: ["id", "tech"], limit: 1000000 })].map((pad) => [pad.id, pad.tech.split(" ").filter(Boolean)]));
      return tech.get(id) ?? [];
    };
    const groups = new Map();
    const group = (command, args, id) => {
      const key = command + JSON.stringify(args);
      if (!groups.has(key)) groups.set(key, { command, args, ids: [] });
      groups.get(key).ids.push(id);
    };
    for (const row of plan.values()) {
      const { fields, flags, pos, angle, layer, net, width, locked, pins, label } = row.set;
      const put = (id, values) => {
        for (const [key, property] of Object.entries(SET)) if (own(values, key)) for (const one of [property].flat()) singles.push({ command: "item.set", args: { id, property: one, value: values[key] } });
        if (values.pos) ["X", "Y"].forEach((axis, at) => singles.push({ command: "item.set", args: { id, property: `Position ${axis}`, value: values.pos[at] } }));
      };
      if (row.kind === "symbol") {
        const held = known.get(row.id);
        if (row.set.symbol) {
          try {
            row.extra = row.unit > k.lib.symbol(row.set.symbol).units;
            (swaps.get(row.set.symbol) ?? swaps.set(row.set.symbol, []).get(row.set.symbol)).push(row);
          } catch (error) {
            if (!(error instanceof KelvinError)) throw error;
            problems.push({ at: row.at, why: `${row.name} symbol ${row.set.symbol}: ${error.cause}${error.hint ? `; ${error.hint}` : ""}` });
          }
        }
        for (const [number, wired] of Object.entries(pins ?? {})) wires[`${row.name}.${number}`] = wired;
        if (row.extra) continue;
        if (row.set.unit !== undefined) singles.push({ command: "symbol.set_unit", args: { id: row.id, unit: row.set.unit } });
        for (const [name, t] of Object.entries(fields ?? {})) {
          if (t === null) {
            if (held && own(held, name)) singles.push({ command: "symbol.field_delete", args: { id: row.id, field: name } });
          } else if (held && !own(held, name)) group("symbol.set_fields", {}, { reference: row.name, field: name, value: t });
          else singles.push({ command: "field.set", args: { id: row.id, field: name, text: t } });
        }
        for (const [attribute, value] of Object.entries(flags ?? {})) group("item.set_attribute", { attribute, value }, row.id);
        if (pos) {
          singles.push({ command: "item.set", args: { id: row.id, property: "Position X", value: pos[0] } });
          singles.push({ command: "item.set", args: { id: row.id, property: "Position Y", value: pos[1] } });
        }
        if (angle !== undefined) {
          if (![0, 90, 180, 270].includes(angle)) problems.push({ at: row.at, why: `${row.name} angle ${angle} is not 0, 90, 180 or 270` });
          else singles.push({ command: "item.set", args: { id: row.id, property: "Orientation", value: String(angle) } });
        }
      } else if (row.kind === "part") {
        if (pins) {
          const own_pads = k.find({ kind: "pad", ref: row.name, fields: ["pad", "id"], limit: 100000 }).pads;
          for (const [number, wired] of Object.entries(pins)) {
            const same = own_pads.filter((pad) => pad.pad === number);
            if (same.length) same.forEach((pad) => touched.add(pad.name));
            else if (drawn.has(row.name)) touched.add(row.name);
            else problems.push({ at: row.at, why: `${row.name} has no pad ${number}; it has ${own_pads.map((pad) => pad.pad).join(", ")}` });
            if (!drawn.has(row.name)) same.forEach((pad) => group("board.set_pad_properties", { net: wired ?? "" }, pad.id));
          }
          if (drawn.has(row.name)) follow.add(row.name);
        }
        if (fields) {
          let table;
          try {
            table = k.query("board.footprint_field_table", { footprint: row.id }).fields;
          } catch (error) {
            if (!(error instanceof KelvinError)) throw error;
            problems.push({ at: row.at, why: `${row.name}: ${error.cause}` });
          }
          if (table) {
            let changed = false;
            for (const [name, t] of Object.entries(fields)) {
              const field = table.find((one) => one.name === name);
              if (name === "Footprint") {
                {
                  try {
                    k.lib.footprint(t);
                    if (!drawn.has(row.name)) renewed.push({ command: "board.exchange_footprints", args: { mode: "change", match: "selected", selection: [row.id], footprint: t, reset_text_effects: false, reset_fabrication_attributes: false } });
                    else [swap] = [true, follow.add(row.name)];
                  } catch (error) {
                    if (!(error instanceof KelvinError)) throw error;
                    problems.push({ at: row.at, why: `${row.name} footprint ${t}: ${error.cause}${error.hint ? `; ${error.hint}` : ""}` });
                  }
                }
              } else if (t === null) {
                if (field) table.splice(table.indexOf(field), 1), changed = true;
              } else if (field) {
                changed ||= field.text !== t;
                field.text = t;
              } else if (drawn.has(row.name)) follow.add(row.name);
              else {
                const { id, ...shape } = table.find((one) => one.name === "Datasheet") ?? table.at(-1);
                table.push({ ...shape, name, text: t, shown: false });
                changed = true;
              }
            }
            if (changed) singles.push({ command: "board.edit_footprint_fields", args: { footprint: row.id, rows: table } });
          }
        }
        const args = {};
        for (const [attribute, value] of Object.entries(flags ?? {})) if (attribute !== "exclude_from_board" && attribute !== "exclude_from_sim") args[attribute] = value;
        if (pos) [args.x, args.y] = pos;
        if (angle !== undefined) args.orientation = angle;
        if (layer !== undefined) {
          const side = sides[layer.toLowerCase().replace(/\.cu$/, "")];
          if (side) args.side = side;
          else problems.push({ at: row.at, why: `${row.name} layer ${layer} is not F.Cu or B.Cu` });
        }
        if (locked !== undefined) args.locked = locked;
        if (Object.keys(args).length) singles.push({ command: "board.set_footprint_properties", args: { selection: [row.id], ...args } });
        if (row.set.models) singles.push({ command: "board.set_footprint_models", args: { footprint: row.id, models: row.set.models } });
        if (label) {
          const name = label.field ?? "Reference";
          const field = k.query("board.footprint_field_table", { footprint: row.id }).fields.find((one) => one.name === name);
          if (field) put(field.id, label);
          else problems.push({ at: row.at, why: `${row.name} has no field ${name}` });
        }
      } else if (row.kind === "pad") {
        const args = {};
        if (pos) [args.x, args.y] = pos;
        if (angle !== undefined) args.orientation = angle;
        if (net !== undefined) args.net = net;
        if (net !== undefined || pos) touched.add(row.name);
        if (row.set.size !== undefined) [args.size_x, args.size_y = args.size_x] = [row.set.size].flat();
        if (row.set.w !== undefined || row.set.h !== undefined) {
          const held = new Map(k.query("item.properties", { id: row.id }).properties.map((one) => [one.name, one.value]));
          const sideways = Math.round(held.get("Orientation") ?? 0) % 180 === 90;
          for (const [key, axis] of [["w", sideways ? "size_y" : "size_x"], ["h", sideways ? "size_x" : "size_y"]]) if (row.set[key] !== undefined) args[axis] = k.mm(row.set[key]);
        }
        for (const key of ["shape", "number", "type"]) if (row.set[key] !== undefined) args[key] = key === "type" ? PAD_TYPES[row.set.type] ?? row.set.type : row.set[key];
        if (row.set.drill) Object.assign(args, { hole_x: row.set.drill[0], hole_shape: row.set.drill.length > 1 ? "oblong" : "round" }, row.set.drill.length > 1 ? { hole_y: row.set.drill[1] } : {});
        for (const [key, name] of [["mask_mm", "solder_mask_margin"], ["paste_mm", "solder_paste_margin"]]) if (row.set[key] !== undefined) args[name] = row.set[key] === null ? null : k.mm(row.set[key]);
        if (row.set.mask !== undefined || row.set.paste !== undefined) {
          const other = techOf(row.id).filter((layer) => !(row.set.mask !== undefined && layer.endsWith(".Mask")) && !(row.set.paste !== undefined && layer.endsWith(".Paste")));
          args.technical_layers = [...other, ...SIDES[row.set.mask ?? "none"].map((side) => `${side}.Mask`), ...SIDES[row.set.paste ?? "none"].map((side) => `${side}.Paste`)];
        }
        group("board.set_pad_properties", args, row.id);
      }
    }
    if (problems.length) throw refuse(problems);
    const { reroute = true, ...how } = options ?? {};
    const lost = {}, moved = {};
    if (swaps.size) {
      const refs = [...new Set([...swaps.values()].flat().map((row) => row.name))];
      const pinsOf = () => new Map(k.find({ kind: "pin", ref: refs, fields: ["ref", "number", "name", "type", "unit", "net", "sheet", "x", "y"], limit: 1000000 }).pins.map((pin) => [`${pin.ref}.${pin.number}`, { ref: pin.ref, unit: Number(pin.unit) || 1, role: roleOf(pin), net: pin.net ?? null, seat: seatOf(pin) }]));
      const before = pinsOf();
      const change = [...swaps].map(([lib, rows]) => ({ command: "symbol.update", args: { new_lib_id: lib, ids: rows.filter((row) => !row.extra).map((row) => row.id), fields: ["Description"], reset_visibility: false, reset_effects: false, reset_positions: false, reset_attributes: false } }));
      if (how.preview) singles.push(...change);
      else {
        const extra = [...swaps.values()].flat().filter((row) => row.extra);
        if (extra.length) k.apply("item.delete", { ids: extra.map((row) => row.id) });
        k.apply(change);
        const now = pinsOf();
        for (const [pin, from] of sameRole(before, now)) {
          const net = before.get(pin).net;
          if (!net || /^unconnected-\(/.test(net)) continue;
          if (!from) lost[pin] = net;
          else if (!own(wires, from) && (now.get(from).net !== net || pin !== from)) wires[from] = net;
          if (from && pin !== from) moved[pin] = from;
        }
        const met = new Set([...k.find({ kind: "pin", fields: ["ref", "sheet", "x", "y"], limit: 1000000 }).pins].filter((pin) => !pin.ref.startsWith("#")).map(seatOf));
        for (const wire of k.find({ kind: "wire", fields: ["sheet", "x1", "y1", "x2", "y2"], limit: 1000000 })) met.add(seatOf({ sheet: wire.sheet, x: wire.x1, y: wire.y1 })).add(seatOf({ sheet: wire.sheet, x: wire.x2, y: wire.y2 }));
        const left = new Set([...before.values()].map((pin) => pin.seat).filter((seat) => !met.has(seat)));
        const loose = left.size ? ["label", "power"].flatMap((kind) => [...k.find({ kind, fields: ["id", "sheet", "x", "y"], limit: 1000000 })]).filter((row) => left.has(seatOf(row))).map((row) => row.id) : [];
        if (loose.length) k.apply("item.delete", { ids: loose });
      }
      refs.filter((ref) => [...plan.values()].some((row) => row.kind === "part" && row.name === ref)).forEach((ref) => follow.add(ref));
    }
    const calls = [...renewed, ...singles];
    const listed = { "symbol.set_fields": "edits", "item.set_attribute": "ids" };
    for (const { command, args, ids } of groups.values()) calls.push({ command, args: { [listed[command] ?? "selection"]: ids, ...args } });
    if (Object.keys(wires).length) calls.push(...rewired(wires));
    const apart = Object.keys(wires).length && !how.preview ? separate(wires) : [];
    if (Object.keys(wires).length) calls.push({ command: "pin.connect", args: { pins: wires } });
    const twins = [];
    if (symbols.length) {
      const shared = new Set(symbols.map((row) => row.id));
      const rows = [...k.find({ kind: "symbol", fields: ["ref", "id"], limit: 1000000 })].filter((row) => shared.has(row.id) && !drawn.has(row.ref));
      const seated = new Set(rows.length ? k.find({ kind: "part", fields: ["ref"], limit: 1000000 }).map((row) => row.ref) : []);
      twins.push(...new Set(rows.map((row) => row.ref).filter((ref) => seated.has(ref))));
      twins.forEach((ref) => follow.add(ref));
    }
    if (follow.size) calls.push({ command: "board.update_from_schematic", args: { references: [...follow], replace_footprints: swap } });
    if (!calls.length && !swaps.size) return { patched: 0, names: [] };
    const whole = [...plan.values()].filter((row) => row.kind === "part" && (["pos", "angle", "layer"].some((key) => own(row.set, key)) || row.set.fields?.Footprint !== undefined)).map((row) => row.name);
    const shifted = reroute && !how.preview ? [...whole, ...[...touched].filter((name) => !whole.some((ref) => name === ref || name.startsWith(`${ref}.`)))] : [];
    const seats = shifted.length ? layouts().padRows(shifted) : [];
    const reply = calls.length && k.apply(calls, options === undefined ? undefined : how);
    const routes = shifted.length ? layouts().follow(shifted, seats) : undefined;
    if (!how.preview) warnSplitPads([...plan.values()]);
    const names = [...new Set([...plan.values()].map((row) => row.name))];
    return { patched: plan.size, names: names.length > 24 ? [...names.slice(0, 24), `${names.length - 24} more`] : names, ...(twins.length ? { same_symbol_also: twins } : {}), ...(apart.length ? { symbols_moved_apart: apart } : {}), ...(routes ? { routes } : {}), ...(Object.keys(moved).length ? { pins_moved: moved } : {}), ...(Object.keys(lost).length ? { pins_gone: lost } : {}), ...(options?.preview ? { preview: reply } : {}) };
  };

  const PAD_TYPES = { pth: "through_hole", conn: "connector" };
  const COMPUTED = {
    part: { pads: "it counts the footprint's pads", x1: "set x and y", y1: "set x and y", x2: "set x and y", y2: "set x and y", id: "a part keeps its id", sheet_path: "move the symbol to the other sheet", courtyard: "change the footprint" },
    symbol: { id: "a symbol keeps its id", sheet: "move it with kelvin.apply(\"item.move_to_sheet\", ...)" },
    pad: { pad: "set number", ref: "a pad stays on its footprint", side: "set side of the part", layers: "set type or change the footprint in the library", id: "a pad keeps its id" },
    pin: {},
    hole: { plated: "set type of the pad", layers: "set type of the pad", type: "set type of the pad", pad: "set number of the pad", ref: "it stays on its footprint", id: "it keeps its id" },
  };
  const alias = (change) => {
    if (!change || typeof change !== "object" || Array.isArray(change)) return change;
    const out = {};
    for (let [key, value] of Object.entries(change)) {
      if (key === "position" || key === "at") key = "pos";
      else if (key === "rotation" || key === "orientation") key = "angle";
      else if (key === "width_mm") key = "width";
      else if (key === "size_mm") key = "size";
      else if (key === "lib") key = "symbol";
      else if (key === "netname") key = "net";
      if (key === "pos" && value && !Array.isArray(value)) value = [value.x, value.y];
      out[key] = value;
    }
    return out;
  };

  const whole = (row, change) => (change.x === undefined) === (change.y === undefined) ? change : { x: row.x, y: row.y, ...change };

  const all = (kind, ref) => rowsOfKind(kind, ref);
  const keyOf = (row) => row.kind === "net" ? row.net : row.kind === "field" ? `${row.id} ${row.on} ${row.field} ${row.sheet}` : `${row.id}`;
  const drawnBy = (kind, ref) => kind === "shape" && typeof ref === "string" ? ref : undefined;
  const ownerOf = (id) => {
    try {
      return drawnBy("shape", k.item(id).ref);
    } catch (error) {
      if (!(error instanceof KelvinError)) throw error;
      return undefined;
    }
  };
  const fresh = (row, cache) => {
    const search = (owner) => {
      const name = owner === undefined ? row.kind : `${row.kind} ${owner}`;
      let table = cache.get(name);
      if (!table) cache.set(name, table = new Map(all(row.kind, owner).map((one) => [keyOf({ ...one, kind: row.kind, id: one.id, on: one.on, field: one.field, sheet: one.sheet, net: one.net }), one])));
      return table.get(keyOf(row));
    };
    let found = search(drawnBy(row.kind, row.ref || undefined));
    if (!found && row.kind === "shape" && !row.ref) {
      const owner = ownerOf(row.id);
      if (owner !== undefined) found = search(owner);
    }
    return found && { ...found, ...{ kind: row.kind, id: found.id ?? row.id, on: found.on, field: found.field, sheet: found.sheet, net: found.net, ref: found.ref, name: found.name } };
  };
  const snapshot = (row) => ({ kind: row.__kind, id: row.id, on: row.on, field: row.field, sheet: row.sheet, net: row.net, ref: row.ref, number: row.number, source: row.source, document: row.__document, x: row.x, y: row.y });

  const SCH_KINDS = { global_label: "label", hierarchical_label: "label", netclass_flag: "label", bus: "wire", text_box: "text", gr_text: "text", gr_text_box: "text", gr_line: "shape", segment: "track", arc: "track", footprint: "part", rule_area: "zone" };
  const idIndex = () => {
    const rows = new Map(), loaded = new Set();
    const load = (kind, ref) => {
      const name = ref === undefined ? kind : `${kind} ${ref}`;
      if (loaded.has(name)) return;
      loaded.add(name);
      for (const one of all(kind, ref)) if (!rows.has(one.id)) rows.set(one.id, { ...one, kind });
    };
    return { rows, load };
  };
  const byId = (id, at, problems, { rows, load }) => {
    const plain = id.replace(/^id:/, "");
    if (rows.has(plain)) return rows.get(plain);
    let kind, owner, error;
    try {
      const found = k.item(plain);
      kind = SCH_KINDS[found.kind] ?? found.kind;
      owner = drawnBy(kind, found.ref);
    } catch (failed) {
      if (!(failed instanceof KelvinError)) throw failed;
      error = failed.cause;
    }
    if (kind === "symbol") load("power");
    for (const one of kind ? [kind] : ["sheet_pin", "junction", "wire", "label", "group", "field"]) {
      load(one, owner);
      if (rows.has(plain)) return rows.get(plain);
    }
    problems.push({ at, why: `id ${id}: ${error ?? (kind ? `a ${kind} cannot be changed` : "patch cannot change this item by id; for a library item patch the rows of kelvin.find({kind, document: \"Lib:Name\"})")}` });
    return undefined;
  };

  const classify = (first, second) => {
    const isRow = (one) => one && typeof one === "object" && typeof one.__kind === "string";
    const list = Array.isArray(first) ? first : [first];
    if (list.length && list.every(isRow)) return list.map((row, at) => ({ row, change: second, at: list.length > 1 ? `rows[${at}]` : "patch" }));
    if (list.length && list.every((one) => typeof one === "string" && (ID.test(one) || one.startsWith("#"))) && (second === null || typeof second === "object")) return list.map((id) => ({ id, change: second, at: id }));
    if (Array.isArray(first) && first.every((one) => one && typeof one === "object" && typeof one.id === "string")) return first.map(({ id, ...change }, at) => ({ id, change, at: `edits[${at}]` }));
    if (first && typeof first === "object" && !Array.isArray(first)) {
      if (typeof first.id === "string") {
        const { id, ...change } = first;
        return [{ id, change, at: "patch" }];
      }
      const keys = Object.keys(first);
      if (keys.length && keys.every((key) => ID.test(key) || key.startsWith("#"))) return keys.map((id) => ({ id, change: first[id], at: id }));
    }
    return undefined;
  };

  const assign = (entries, options) => {
    if (options?.preview) throw refuse([{ at: "patch", why: "use do with preview: true to preview these edits" }]);
    const problems = [], cache = new Map(), index = idIndex(), legacy = [], renames = {}, table = [];
    for (const { row: given, id, change, at, taken } of entries) {
      let row = taken ?? (given ? snapshot(given) : byId(id, at, problems, index));
      if (!row) continue;
      if (change === undefined || (change !== null && (typeof change !== "object" || Array.isArray(change)))) {
        problems.push({ at, why: "say what to change, such as {layer: \"B.Cu\"}, or null to remove" });
        continue;
      }
      let wanted = change === null ? null : { ...change };
      for (const [key, why] of Object.entries(COMPUTED[row.kind] ?? {})) {
        if (wanted && wanted[key] !== undefined) problems.push({ at, why: `${key} of a ${row.kind} is computed: ${why}` });
      }
      if (row.kind === "hole") row = { ...row, kind: row.source === "via" || row.source === undefined && !row.ref ? "via" : "pad" };
      if (row.kind === "symbol" && wanted && !row.ref?.startsWith("#")) {
        const placed = Object.fromEntries(Object.entries(alias(wanted)).filter(([key]) => ["x", "y", "rot", "angle", "pos"].includes(key)));
        if (placed.pos) [placed.x, placed.y] = placed.pos;
        if (placed.rot !== undefined) placed.angle = placed.rot;
        delete placed.pos;
        delete placed.rot;
        if (Object.keys(placed).length) {
          const now = fresh(row, cache);
          if (now) table.push({ row: now, change: placed, at });
          for (const key of ["x", "y", "rot", "angle", "pos", "position", "at", "rotation", "orientation"]) delete wanted[key];
          if (!Object.keys(wanted).length) continue;
        }
      }
      if (["part", "symbol"].includes(row.kind) && !row.ref?.startsWith("#")) {
        if (wanted && wanted.ref !== undefined) {
          if (wanted.ref !== row.ref) renames[row.ref] = wanted.ref;
          delete wanted.ref;
        }
        if (wanted === null) legacy.push([row.ref, null]);
        else if (Object.keys(wanted).length) legacy.push([row.ref, whole(row, alias(wanted))]);
        continue;
      }
      if (row.kind === "pad") {
        if (wanted === null) problems.push({ at, why: "a pad leaves with its footprint; change the footprint in the library" });
        else legacy.push([row.id, whole(row, alias(wanted))]);
        continue;
      }
      if (row.kind === "pin") {
        const { net, ...rest } = wanted ?? {};
        if (!wanted || Object.keys(rest).length) problems.push({ at, why: `only net of a pin changes here (null frees it); name, type and place come from the symbol: kelvin.patch(rows, {name}, {document: "Lib:Name"})` });
        else legacy.push([row.ref, { pins: { [row.number]: net } }]);
        continue;
      }
      const now = fresh(row, cache);
      if (!now) problems.push({ at, why: `the ${row.kind} is no longer there; find it again` });
      else if (wanted === null && drawnBy(row.kind, now.ref) !== undefined) problems.push({ at, why: "a footprint shape leaves with its footprint; change the footprint in the library" });
      else table.push({ row: now, change: wanted === null ? null : wanted, at });
    }
    const calls = [], done = [];
    const out = k.attempt(() => {
      for (const { row, change, at } of table) {
        try {
          calls.push(...fields.calls(row, change));
          done.push(row.ref || row.text || row.name || row.net || row.id);
        } catch (error) {
          if (!(error instanceof fields.Refusal) && !(error instanceof KelvinError)) throw error;
          problems.push({ at, why: error instanceof fields.Refusal ? error.message : error.cause });
        }
      }
      if (problems.length) throw refuse(problems);
      const merged = {};
      for (const [ref, change] of legacy) merged[ref] = change === null ? null : { ...merged[ref], ...change };
      const parts = Object.keys(merged).length ? patchParts(merged) : undefined;
      if (calls.length) k.apply(calls);
      if (Object.keys(renames).length) k.rename(renames);
      return parts;
    });
    if (!out.ok) throw out.error;
    const parts = out.value;
    const names = [...(parts?.names ?? []), ...done, ...Object.keys(renames)];
    return { ...(parts ?? {}), patched: (parts?.patched ?? 0) + done.length, names: names.length > 24 ? [...names.slice(0, 24), `${names.length - 24} more`] : names };
  };

  const REFERENCE = /^([^:\s]+:.+) (pad|pin) (\S+)$/;
  const reference = (first, second, third) => {
    const named = typeof first === "string" && REFERENCE.exec(first);
    return named ? library().patch(named[3], second, { document: named[1] }) : library().patch(first, second, third);
  };

  const patch = (first, second, third) => {
    const named = typeof second === "object" && second !== null && !Array.isArray(second);
    if (second?.document !== undefined && third === undefined && !Array.isArray(first) && typeof first === "object" && first?.__kind === undefined) return library().patch(first, second);
    if (third?.document !== undefined || [].concat(first).some((one) => one?.__document !== undefined) || typeof first === "string" && REFERENCE.test(first)) return reference(first, second, third);
    const entries = classify(first, second);
    if (entries) return assign(entries, second === null || named ? third : second);
    if (typeof second === "object" && second && !Array.isArray(second)) {
      const changed = alias(second);
      if (changed.ref !== undefined && typeof first === "string") {
        const { ref, ...rest } = changed;
        const renamed = k.rename({ [first]: ref });
        return Object.keys(rest).length ? patchParts(ref, rest, third) : renamed;
      }
      return patchParts(first, changed, third);
    }
    if (Array.isArray(first)) return patchParts(first.map((one) => alias(one)), second, third);
    if (first && typeof first === "object") {
      const map = Object.entries(first).every(([key, change]) => !KEYS.includes(key) && (change === null || typeof change === "object" && !Array.isArray(change)));
      return patchParts(map ? Object.fromEntries(Object.entries(first).map(([key, change]) => [key, alias(change)])) : alias(first), second, third);
    }
    return patchParts(first, second, third);
  };

  return { patch, separate, held: (entries) => {
    const inLibrary = entries.filter((entry) => entry.taken?.document !== undefined);
    if (inLibrary.length) library().held(inLibrary);
    const rest = entries.filter((entry) => !inLibrary.includes(entry));
    return rest.length ? assign(rest) : undefined;
  }, snapshot: (row) => snapshot(row) };
})
