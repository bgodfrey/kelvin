"use strict";
(({ bad, addedId }) => {
  const k = globalThis.kelvin;
  const own = (map, key) => Object.prototype.hasOwnProperty.call(map, key);
  const finite = (v) => typeof v === "number" && Number.isFinite(v);
  const fail = (why) => { throw new Refusal(why); };
  class Refusal extends Error {}

  const number = (v, name) => finite(v) ? v : fail(`${name} is a number in mm`);
  const positive = (v, name) => finite(v) && v > 0 ? v : fail(`${name} is a number above 0 in mm`);
  const degrees = (v) => finite(v) ? ((v % 360) + 360) % 360 : fail("angle is degrees");
  const string = (v, name) => typeof v === "string" ? v : fail(`${name} is text`);
  const flag = (v, name) => typeof v === "boolean" ? v : fail(`${name} is true or false`);
  const count = (v, name) => Number.isInteger(v) && v >= 0 ? v : fail(`${name} is a whole number, 0 or more`);
  const points = (v) => {
    const flat = Array.isArray(v) && v.length && v.every(finite) ? v.reduce((pairs, one, at) => (at % 2 ? pairs[pairs.length - 1].push(one) : pairs.push([one]), pairs), []) : v;
    return Array.isArray(flat) && flat.length > 1 && flat.every((one) => Array.isArray(one) && one.length === 2 && one.every(finite)) ? flat : fail("points is [[x, y], ...] in mm");
  };
  const nm = (v) => k.mm(v);

  const prop = (row, property, value, id = row.id) => ({ command: "item.set", args: { id, property, value } });
  const set = (property, check) => (row, value, out, name) => out.push(prop(row, property, check(value, name)));
  const DISPLAY = { Silkscreen: "SilkS", Adhesive: "Adhes", Courtyard: "CrtYd", "User.Drawings": "Dwgs.User", "User.Comments": "Cmts.User", "User.Eco1": "Eco1.User", "User.Eco2": "Eco2.User" };
  const layerName = (v) => own(DISPLAY, v) ? DISPLAY[v] : string(v, "layer").replace(/\.(Silkscreen|Adhesive|Courtyard)$/, (all, word) => `.${DISPLAY[word]}`);
  const onLayer = (row, value, out) => out.push(prop(row, "Layer", layerName(value)));
  const PADS = ["change", "leave"];
  const wire = (args) => (row, value, out, name) => (out.wire ??= {}, Object.assign(out.wire, args(value, name)));
  const sendWire = (row, out) => out.wire && out.push({ command: "board_item.set_track_via_properties", args: { selection: [row.id], ...out.wire } });
  const connected = wire((value) => ({ connected_pads: PADS.includes(value) ? value : fail("connected_pads is change (the pads on this copper take the net too) or leave") }));
  const length = (property, check = number) => (row, value, out, name) => out.push(prop(row, property, nm(check(value, name))));
  const gone = (row) => [{ command: "item.delete", args: { ids: [row.id] } }];
  const both = (row, value, out, name) => ["Width", "Height"].forEach((property) => out.push(prop(row, property, nm(positive(value, name)))));
  const shift = (ids, dx, dy, out) => out.push({ command: "item.move", args: { ids, dx: Math.round(dx * 1e4) * 100, dy: Math.round(dy * 1e4) * 100 } });
  const turned = (row, value, out) => {
    const steps = (degrees(value) - (row.angle ?? 0) + 360) % 360 / 90;
    if (!Number.isInteger(steps)) fail("angle turns in steps of 90 here");
    for (let at = 0; at < steps; at++) out.push({ command: "item.rotate", args: { ids: [row.id], center: [nm(row.x), nm(row.y)], clockwise: false } });
  };
  const moved = (row, value, out, name, change) => {
    if (out.moved) return;
    out.moved = true;
    shift([row.id], (change.x === undefined ? row.x : number(change.x, "x")) - row.x, (change.y === undefined ? row.y : number(change.y, "y")) - row.y, out);
  };
  const resized = (row, value, out, name, change) => {
    if (out.resized) return;
    out.resized = true;
    const found = k.query("item", { id: row.id });
    const size = `(size ${positive(change.w ?? row.w, "w")} ${positive(change.h ?? row.h, "h")})`;
    out.unshift({ command: "item.replace", args: { id: row.id, text: found.text.replace(/\(size [^)]*\)/, size) } });
  };
  const SHAPES = ["input", "output", "bidirectional", "tri_state", "passive"];
  const pinned = (row, value, out, name, change) => {
    if (out.pinned) return;
    out.pinned = true;
    const owner = k.items({ document: "schematic", kind: "sheet" }).map((one) => k.query("item", { id: one.id, document: one.document })).find((one) => one.text.includes(`(uuid "${row.id}")`)) ?? fail("the sheet of this pin is not found");
    const end = owner.text.indexOf(`(uuid "${row.id}")`), start = owner.text.lastIndexOf("(pin ", end);
    let block = owner.text.slice(start, end);
    if (change.shape !== undefined && !SHAPES.includes(change.shape)) fail(`shape is ${SHAPES.join(", ")}`);
    block = block.replace(/^\(pin "((?:[^"\\]|\\.)*)" (\S+)/, (all, text, shape) => `(pin ${JSON.stringify(string(change.text ?? row.text, "text"))} ${change.shape ?? shape}`)
      .replace(/\(at (\S+) (\S+)/, (all) => `(at ${number(change.x ?? row.x, "x")} ${number(change.y ?? row.y, "y")}`);
    out.unshift({ command: "item.replace", args: { id: owner.id, text: owner.text.slice(0, start) + block + owner.text.slice(end) } });
  };
  const replaced = (row, out, edit) => {
    const found = k.query("item", { document: "board", id: row.id });
    out.push({ command: "item.replace", args: { id: row.id, text: edit(found.text) } });
  };
  const spot = (tag, x, y) => `(${tag} ${x.toFixed(6)} ${y.toFixed(6)})`;
  const circle = (row, value, out, name, change) => {
    if (row.shape !== "circle") fail(`${name} is of a circle; set ${row.shape === "rect" || row.shape === "line" ? "x1, y1, x2, y2" : "points"} on a ${row.shape}`);
    if (out.circled) return;
    out.circled = true;
    const cx = number(change.cx ?? row.cx, "cx"), cy = number(change.cy ?? row.cy, "cy"), d = positive(change.d ?? row.d, "d");
    replaced(row, out, (text) => text.replace(/\(center [^)]*\)/, spot("center", cx, cy)).replace(/\(end [^)]*\)/, spot("end", cx + d / 2, cy)));
  };
  const corner = (row, value, out, name, change) => {
    if (!["line", "rect", "arc", "bezier"].includes(row.shape)) fail(`${name} is of a line or rect; set ${row.shape === "circle" ? "cx, cy, d" : "points"} on a ${row.shape}`);
    const axis = name[0] === "x" ? "X" : "Y";
    out.push(prop(row, `${name.endsWith("1") ? "Start" : "End"} ${axis}`, nm(number(value, name))));
  };
  const outline = (row, value, out) => {
    const list = points(value);
    if (row.shape === "poly" || row.shape === "line") {
      k.shape.setPoints(row.id, list);
      out.done = true;
    } else fail(`points are of a poly or line; set ${row.shape === "circle" ? "cx, cy, d" : "x1, y1, x2, y2"} on a ${row.shape}`);
  };
  const stack = (row, value, out) => {
    const layers = String(value).split(/[ ,]+/).filter(Boolean);
    if (layers.length < 2) fail('layers is the via span, such as "F.Cu B.Cu"');
    out.push(prop(row, "Layer Top", layers[0]), prop(row, "Layer Bottom", layers[layers.length - 1]));
  };
  const zoneLayers = (row, value, out) => {
    const layers = [].concat(value).flatMap((one) => String(one).split(/[ ,]+/)).filter(Boolean);
    out.push({ command: "board.edit_zone", args: { selection: [row.id], layers } });
  };
  const vertices = (row, value, out) => {
    const corners = points(value);
    const { text } = k.query("item", { id: row.id });
    const from = text.indexOf("(pts");
    let to = from;
    for (let depth = 0; to < text.length;) {
      const next = text[to++];
      if (next === "(") depth += 1;
      else if (next === ")" && --depth === 0) break;
    }
    const pts = `(pts ${corners.map(([x, y]) => `(xy ${x} ${y})`).join(" ")})`;
    out.unshift({ command: "item.replace", args: { id: row.id, text: text.slice(0, from) + pts + text.slice(to) } });
  };

  const footprintField = (row) => k.query("board.footprint_field_table", { footprint: row.id }).fields.find((one) => one.name === row.field);
  const boardField = (writer) => (row, value, out, name, change) => {
    const field = footprintField(row) ?? fail(`${row.ref} has no field ${row.field}`);
    writer({ ...row, id: field.id }, value, out, name, change);
  };
  const sheetField = (args) => (row, value, out, name, change) => {
    out.field ??= {};
    Object.assign(out.field, args(value, row, name, change));
  };
  const place = (value, row, name, change) => ({ at: [nm(number(change.x ?? row.x, "x")), nm(number(change.y ?? row.y, "y"))], autoplace_fields: false });
  const MANDATORY = ["Reference", "Value", "Footprint", "Datasheet", "Description", "Sheetname", "Sheetfile"];

  const SCOPES = { local: "label", global: "global_label", hier: "hierarchical_label", hierarchical: "hierarchical_label", directive: "netclass_flag" };

  const TABLE = {
    track: {
      set: { net: wire((value) => ({ net: string(value, "net") })), connected_pads: connected, layer: onLayer, width: length("Width", positive), locked: set("Locked", flag), x1: length("Start X"), y1: length("Start Y"), x2: length("End X"), y2: length("End Y") },
      finish: sendWire,
      computed: { length: "set x1, y1, x2, y2", xm: "move an arc's middle with kelvin.apply(\"board_item.move_point\", ...)", ym: "move an arc's middle with kelvin.apply(\"board_item.move_point\", ...)" },
      remove: gone,
    },
    via: {
      set: { net: wire((value) => ({ net: string(value, "net") })), connected_pads: connected, locked: set("Locked", flag), x: length("Position X"), y: length("Position Y"), size: length("Diameter", positive), drill: length("Hole", positive), layers: stack },
      finish: sendWire,
      computed: {},
      remove: gone,
    },
    zone: {
      set: { net: set("Net", string), priority: set("Priority", count), name: set("Name", string), locked: set("Locked", flag), layers: zoneLayers, layer: zoneLayers, points: vertices },
      computed: { x1: "set points", y1: "set points", x2: "set points", y2: "set points", keepout: "remove it and kelvin.add({kind: \"keepout\", ...}) or {kind: \"zone\", ...}", teardrop: "teardrops follow board.edit_teardrops" },
      remove: gone,
    },
    shape: {
      set: { layer: onLayer, width: length("Line Width", number), locked: set("Locked", flag), x1: corner, y1: corner, x2: corner, y2: corner, cx: circle, cy: circle, d: circle, points: outline },
      computed: { shape: "add a shape of the other form and remove this one", closed: "set points", ends: "set x1, y1, x2, y2 or points", loose: "move an end onto its neighbour with x1, y1, x2, y2", gap: "move an end onto its neighbour", filled: "set it in the file with kelvin.apply(\"item.replace\", ...)", name: "it names the layer and form" },
      remove: gone,
    },
    text: {
      set: {
        text: set("Text", string), x: (row, value, out, name, change) => row.on === "schematic" ? moved(row, value, out, name, change) : out.push(prop(row, "Position X", nm(number(value, name)))),
        y: (row, value, out, name, change) => row.on === "schematic" ? moved(row, value, out, name, change) : out.push(prop(row, "Position Y", nm(number(value, name)))),
        layer: onLayer, size: (row, value, out, name) => row.on === "schematic" ? out.push(prop(row, "Text Size", nm(positive(value, name)))) : both(row, value, out, name),
        angle: (row, value, out) => row.on === "schematic" ? turned(row, value, out) : out.push(prop(row, "Orientation", degrees(value))),
        locked: set("Locked", flag), bold: set("Bold", flag), italic: set("Italic", flag), thickness: (row, value, out, name) => out.push(prop(row, "Thickness", nm(number(value, name)))),
      },
      computed: { shown: "a note is removed with null; a field is hidden with shown: false" },
      remove: gone,
    },
    boardfield: {
      set: {
        text: boardField(set("Text", string)), shown: boardField(set("Visible", flag)), x: boardField(length("Position X")), y: boardField(length("Position Y")), layer: boardField(onLayer),
        size: boardField(both), angle: boardField((row, value, out) => out.push(prop(row, "Orientation", degrees(value)))), bold: boardField(set("Bold", flag)), italic: boardField(set("Italic", flag)),
        thickness: boardField(length("Thickness")),
      },
      computed: { field: "add the new name and remove this one", on: "it says where the field is", ref: "rename the part with kelvin.rename", sheet: "it follows the footprint", locked: "lock the footprint" },
      remove: (row) => {
        const rows = k.query("board.footprint_field_table", { footprint: row.id }).fields;
        const field = rows.find((one) => one.name === row.field) ?? fail(`${row.ref} has no field ${row.field}`);
        if (MANDATORY.includes(row.field)) return [prop(row, "Visible", false, field.id)];
        return [{ command: "board.edit_footprint_fields", args: { footprint: row.id, rows: rows.filter((one) => one !== field) } }];
      },
    },
    schfield: {
      set: {
        text: sheetField((value) => ({ text: string(value, "text") })), shown: sheetField((value) => ({ visible: flag(value, "shown") })), size: sheetField((value) => ({ size: nm(positive(value, "size")) })),
        x: sheetField(place), y: sheetField(place), angle: sheetField((value) => ({ orientation: degrees(value) === 90 ? "vertical" : degrees(value) === 0 ? "horizontal" : fail("a schematic field's angle is 0 or 90") })),
        bold: sheetField((value) => ({ bold: flag(value, "bold") })), italic: sheetField((value) => ({ italic: flag(value, "italic") })),
      },
      computed: { field: "add the new name and remove this one", on: "it says where the field is", ref: "rename the part with kelvin.rename", sheet: "it follows the symbol", layer: "a schematic field has no layer" },
      finish: (row, out) => out.field && out.push({ command: "field.set", args: { id: row.id, field: row.field, ...out.field } }),
      remove: (row) => MANDATORY.includes(row.field)
        ? [{ command: "field.set", args: { id: row.id, field: row.field, visible: false } }]
        : [{ command: "symbol.field_delete", args: { id: row.id, field: row.field } }],
    },
    label: {
      set: {
        text: set("Text", string), x: moved, y: moved, size: length("Text Size", positive), angle: turned,
        scope: (row, value, out) => out.push({ command: "label.convert", args: { ids: [row.id], kind: SCOPES[value] ?? fail("scope is local, global, hier or directive") } }),
      },
      computed: { net: "set text; labels of one name are one net", sheet: "cut and paste it onto the other sheet" },
      remove: gone,
    },
    sheet: {
      set: {
        sheet: (row, value, out) => out.push(prop(row, "Sheet Name", string(value, "sheet").replace(/^.*\/(?=.)|\/$/g, ""))), x: moved, y: moved, w: resized, h: resized,
        page: (row, value, out) => out.push({ command: "sheet.set_page_number", args: { id: row.id, page: String(value) } }),
      },
      computed: { file: "add a sheet with the other file and remove this one", parts: "it counts the parts on the sheet", labels: "it counts the labels on the sheet" },
      remove: gone,
    },
    sheet_pin: {
      set: { text: pinned, x: pinned, y: pinned, shape: pinned },
      computed: { sheet: "a sheet pin stays on its sheet" },
      remove: gone,
    },
    wire: {
      set: { x1: length("Start X"), y1: length("Start Y"), x2: length("End X"), y2: length("End Y") },
      computed: { net: "name it with a label: kelvin.add({kind: \"label\", text, x, y})", length: "set x1, y1, x2, y2", sheet: "a wire stays on its sheet" },
      remove: gone,
    },
    junction: { set: {}, computed: { x: "a junction sits where wires meet: move the wires (x1, y1, x2, y2)", y: "a junction sits where wires meet: move the wires (x1, y1, x2, y2)", sheet: "a junction stays on its sheet" }, remove: gone },
    group: {
      set: { name: set("Name", string), locked: set("Locked", flag) },
      computed: { members: "add or remove with kelvin.apply(\"board_item.add_to_group\", {ids})", on: "it says where the group is", sheet: "it says where the group is" },
      remove: (row) => [row.on === "board" ? { command: "board_item.ungroup", args: { ids: [row.id] } } : { command: "item.delete", args: { ids: [row.id] } }],
    },
    power: {
      set: { value: set("Value", string), x: length("Position X"), y: length("Position Y"), angle: (row, value, out) => out.push(prop(row, "Orientation", String(degrees(value)))), dnp: set("Do not Populate", flag) },
      computed: { lib: "swap the symbol with kelvin.patch(row, {symbol})", sheet: "a power symbol stays on its sheet", footprint: "a power symbol has no footprint", unit: "a power symbol has one unit", ref: "the reference of a power symbol is its own" },
      remove: gone,
    },
    symbol: {
      set: { x: length("Position X"), y: length("Position Y"), angle: (row, value, out) => out.push(prop(row, "Orientation", String(degrees(value)))) },
      computed: {},
    },
    net: {
      set: {
        net: (row, value, out) => {
          k.rename({ [row.net]: string(value, "net") });
          out.done = true;
        },
        class: (row, value, out) => {
          k.setup({ net_classes: { patterns: [{ pattern: row.net, netclass: string(value, "class") }] } });
          out.done = true;
        },
      },
      computed: { pads: "connect pins with p.pins[n] = net", tracks: "route with kelvin.board.reroute", vias: "route with kelvin.board.reroute", length: "it sums the tracks", unrouted: "route with kelvin.board.reroute" },
      remove: () => fail("a net goes when no pin names it: free its pins with p.pins[n] = null"),
    },
  };

  const SYNONYMS = { rotation: "angle", orientation: "angle", rot: "angle", width_mm: "width", size_mm: "size", diameter: "size", netname: "net", net_name: "net", visible: "shown" };
  const tableOf = (row) => row.kind === "field" ? (row.on === "board" ? "boardfield" : "schfield") : row.kind;

  const canonical = (kind, change) => {
    const out = {};
    for (let [key, value] of Object.entries(change)) {
      if (["position", "at", "pos", "at_mm"].includes(key)) {
        const pair = Array.isArray(value) ? value : [value?.x, value?.y];
        if (pair.length !== 2 || !pair.every(finite)) fail(`${key} is [x, y] in mm`);
        [out.x, out.y] = pair;
        continue;
      }
      const known = TABLE[kind].set;
      if (!own(known, key) && own(SYNONYMS, key)) key = SYNONYMS[key];
      if (!own(known, key) && kind === "sheet" && key === "name") key = "sheet";
      if (!own(known, key) && kind === "group" && key === "text") key = "name";
      if (!own(known, key) && key === "width" && kind === "via") key = "size";
      if (own(out, key)) fail(`${key} is set twice`);
      out[key] = value;
    }
    return out;
  };

  const calls = (row, change) => {
    if (row.kind === "sheet" && row.x == null) fail("the root sheet is the design itself: it has no name or box");
    const kind = tableOf(row), table = TABLE[kind];
    if (!table) fail(`a ${row.kind} cannot be changed here`);
    if (change === null) return table.remove(row);
    const wanted = canonical(kind, change);
    const out = [];
    const late = ([name, value]) => name === "locked" ? (value === false ? -1 : 1) : 0;
    for (const [name, value] of Object.entries(wanted).sort((a, b) => late(a) - late(b))) {
      if (own(table.computed, name)) {
        if (JSON.stringify(value) === JSON.stringify(row[name])) continue;
        fail(`${name} of a ${row.kind} is computed: ${table.computed[name]}`);
      }
      if (!own(table.set, name)) fail(`a ${row.kind} has no field ${name}; it takes ${Object.keys(table.set).join(", ")}`);
      if (value === null) {
        fail(`${name} cannot be null; null removes the whole ${row.kind}`);
      }
      table.set[name](row, value, out, name, wanted);
    }
    table.finish?.(row, out);
    return out;
  };

  const writable = (kind, row) => {
    const table = TABLE[tableOf({ ...row, kind })];
    return table ? [...Object.keys(table.set), ...Object.keys(table.computed)] : [];
  };

  return { calls, Refusal, writable, TABLE, SCOPES, nm, points };
})
