"use strict";
(({ bad, query, apply, attempt }) => {
  const own = (object, key) => Object.prototype.hasOwnProperty.call(object, key);
  const HINT = 'kelvin.patch(kelvin.find({kind:"pad", document:"Local:Header", ref:"1"}), {w:1.6})';
  const refuse = (problems) => bad("kelvin.patch", `${problems.length} problem${problems.length === 1 ? "" : "s"}, nothing was changed: ${problems.join("; ")}`, HINT);
  const nm = (value) => Math.round(value * 1e6);
  const mm = (value) => value / 1e6;
  const DISPLAY = { Silkscreen: "SilkS", Adhesive: "Adhes", Courtyard: "CrtYd", "User.Drawings": "Dwgs.User", "User.Comments": "Cmts.User" };
  const layer = (name) => own(DISPLAY, name) ? DISPLAY[name] : String(name).replace(/\.(Silkscreen|Adhesive|Courtyard)$/, (all, word) => `.${DISPLAY[word]}`);

  const parse = (text) => {
    let at = 0;
    const space = () => { while (/\s/.test(text[at])) at += 1; };
    const atom = () => {
      const start = at;
      if (text[at] === '"') {
        at += 1;
        while (text[at] !== '"') at += text[at] === "\\" ? 2 : 1;
        at += 1;
        return { start, end: at, value: JSON.parse(text.slice(start, at)) };
      }
      while (at < text.length && !/[\s()]/.test(text[at])) at += 1;
      return { start, end: at, value: text.slice(start, at) };
    };
    const list = () => {
      const start = at;
      at += 1;
      space();
      const node = { start, head: atom().value, items: [] };
      for (;;) {
        space();
        if (text[at] === ")") break;
        node.items.push(text[at] === "(" ? list() : atom());
      }
      at += 1;
      node.end = at;
      return node;
    };
    space();
    return list();
  };
  const kids = (node, head) => node.items.filter((item) => item.head === head);
  const kid = (node, head) => kids(node, head)[0];
  const atoms = (node) => node ? node.items.filter((item) => item.head === undefined).map((item) => item.value) : [];
  const numbers = (node) => atoms(node).map(Number);
  const first = (node, head) => atoms(kid(node, head))[0];
  const number = (node, head) => { const value = first(node, head); return value === undefined ? undefined : Number(value); };

  const splice = (text, path, body) => {
    let node = parse(text);
    for (const head of path.slice(0, -1)) {
      if (!kid(node, head)) text = `${text.slice(0, node.end - 1)} (${head})${text.slice(node.end - 1)}`;
      node = kid(parse(text), path[0]);
    }
    const found = kid(node, path[path.length - 1]);
    const made = body === null ? "" : `(${path[path.length - 1]} ${body})`;
    if (found) return text.slice(0, found.start) + made + text.slice(found.end);
    return `${text.slice(0, node.end - 1)} ${made}${text.slice(node.end - 1)}`;
  };
  const argument = (text, index, made) => {
    const found = parse(text).items.filter((item) => item.head === undefined)[index];
    return text.slice(0, found.start) + made + text.slice(found.end);
  };

  const opened = (document) => query("summary").documents.some((one) => one.document === document);
  const open = (document) => {
    if (!opened(document)) apply("footprint.edit", { footprint: document });
  };
  const footprintText = (document) => {
    const rows = query("items", { document, limit: 1 }).items;
    try {
      return query("item", { document, id: rows[0].id }).text;
    } catch (error) {
      const parent = /inside the item ([0-9a-f-]{36})/.exec(error.cause ?? error.message)?.[1];
      if (!parent) throw error;
      return query("item", { document, id: parent }).text;
    }
  };

  const SHAPES = { fp_line: "line", fp_rect: "rect", fp_circle: "circle", fp_arc: "arc", fp_poly: "poly", fp_curve: "bezier" };
  const xy = (node, head) => numbers(kid(node, head));
  const effects = (node) => {
    const font = kid(kid(node, "effects") ?? { items: [] }, "font") ?? { items: [] };
    return { size: numbers(kid(font, "size"))[1], thickness: number(font, "thickness"), bold: first(font, "bold") === "yes", italic: first(font, "italic") === "yes" };
  };
  const place = (node) => { const [x, y, angle = 0] = xy(node, "at"); return { x, y, angle }; };
  const readers = {
    pad: (node) => {
      const [name, type, shape] = atoms(node);
      const [w, h] = xy(node, "size");
      const drill = kid(node, "drill");
      const holes = drill ? numbers(drill).filter((one) => !Number.isNaN(one)) : [];
      const extra = {};
      for (const key of ["solder_mask_margin", "solder_paste_margin", "solder_paste_margin_ratio", "clearance", "zone_connect"]) if (kid(node, key)) extra[key] = number(node, key);
      return { number: name, type: type === "thru_hole" ? "through_hole" : type === "np_thru_hole" ? "npth" : type === "connect" ? "connector" : type, shape, ...place(node), w, h, ...(holes.length ? { drill: holes.length === 1 ? holes[0] : holes } : {}), layers: atoms(kid(node, "layers")), ...(kid(node, "roundrect_rratio") ? { roundness: number(node, "roundrect_rratio") } : {}), ...extra };
    },
    shape: (node) => {
      const base = { shape: SHAPES[node.head], layer: first(node, "layer"), width: Number(atoms(kid(kid(node, "stroke") ?? { items: [] }, "width"))[0] ?? 0), filled: ["yes", "solid"].includes(first(node, "fill")) };
      if (node.head === "fp_circle") {
        const [cx, cy] = xy(node, "center"), [ex, ey] = xy(node, "end");
        return { ...base, cx, cy, d: Math.round(2e6 * Math.hypot(ex - cx, ey - cy)) / 1e6 };
      }
      if (node.head === "fp_poly" || node.head === "fp_curve") return { ...base, points: kids(kid(node, "pts"), "xy").map(numbers) };
      const [x1, y1] = xy(node, "start"), [x2, y2] = xy(node, "end");
      return { ...base, x1, y1, x2, y2 };
    },
    text: (node) => ({ text: atoms(node)[1], ...place(node), layer: first(node, "layer"), ...effects(node), shown: first(node, "hide") !== "yes" }),
    field: (node) => ({ field: atoms(node)[0], text: atoms(node)[1], ...place(node), layer: first(node, "layer"), ...effects(node), shown: first(node, "hide") !== "yes" }),
    zone: (node) => ({ name: first(node, "name") ?? "", layers: atoms(kid(node, "layers") ?? kid(node, "layer")), points: kids(kid(kid(node, "polygon") ?? { items: [] }, "pts") ?? { items: [] }, "xy").map(numbers), keepout: Boolean(kid(node, "keepout")) }),
  };
  const kindOf = (node) => node.head === "pad" ? "pad" : node.head === "property" ? "field" : node.head === "fp_text" ? "text" : SHAPES[node.head] ? "shape" : node.head === "zone" ? "zone" : undefined;

  const footprintRows = (document) => {
    open(document);
    const text = footprintText(document);
    return parse(text).items.flatMap((node) => {
      const kind = kindOf(node);
      const id = kind && first(node, "uuid");
      if (!id) return [];
      return [{ id, kind, ...readers[kind](node), source: text.slice(node.start, node.end) }];
    });
  };

  const parts = (document) => {
    const at = document.indexOf(":");
    return { library: document.slice(0, at), symbol: document.slice(at + 1) };
  };
  const symbolRows = (document) => query("lib_symbol.items", parts(document));
  const fromSymbol = (reply) => [
    ...reply.fields.map((one) => ({ id: one.name, kind: "field", field: one.name, text: one.text, x: mm(one.at[0]), y: mm(one.at[1]), shown: one.visible })),
    ...reply.items.map((one) => one.kind === "pin"
      ? { id: one.id, kind: "pin", number: one.number, name: one.name, type: one.type, shape: one.shape, x: mm(one.at[0]), y: mm(one.at[1]), orientation: one.orientation, length: mm(one.length), shown: one.visible, unit: one.unit }
      : { id: one.id, kind: one.kind === "shape" ? "shape" : "text", x: mm(one.at[0]), y: mm(one.at[1]), unit: one.unit }),
  ];

  const load = (document, kind, caller) => {
    if (typeof document !== "string" || !document.includes(":")) throw bad(caller, `${JSON.stringify(document)} is not a library part; write it as Nickname:Name`, 'document:"Device:R"');
    if (kind !== "pin") {
      try {
        return { document, footprint: true, rows: footprintRows(document) };
      } catch (error) {
        try {
          return { document, footprint: false, rows: fromSymbol(symbolRows(document)) };
        } catch {
          throw error;
        }
      }
    }
    return { document, footprint: false, rows: fromSymbol(symbolRows(document)) };
  };

  const KINDS = ["pad", "pin", "shape", "text", "field", "zone", "keepout"];
  const FILTERS = ["ref", "pad", "number", "name", "id", "layer", "shape", "text", "field", "from", "limit", "fields"];
  const hand = (row, document) => {
    const { source, kind, ...shown } = row;
    Object.defineProperty(shown, "__kind", { value: kind, writable: true, configurable: true });
    Object.defineProperty(shown, "__document", { value: document, writable: true, configurable: true });
    if (kind === "pad") Object.defineProperty(shown, "pad", { value: row.number, writable: true, configurable: true });
    return shown;
  };
  const find = ({ document, kind, ...filter }) => {
    if (!KINDS.includes(kind)) throw bad("kelvin.find", `a library part has ${KINDS.join(", ")}, not ${kind}`, `kelvin.find({kind:"pad", document:${JSON.stringify(document)}})`);
    const unknown = Object.keys(filter).filter((key) => !FILTERS.includes(key));
    if (unknown.length) throw bad("kelvin.find", `a library part is filtered by ${FILTERS.join(", ")}, not ${unknown.join(", ")}`, `kelvin.find({kind:${JSON.stringify(kind)}, document:${JSON.stringify(document)}})`);
    const { from = 0, limit = Number.MAX_SAFE_INTEGER, pad, ref = kind === "pad" ? pad : undefined, fields, ...rest } = filter;
    const wanted = ref === undefined ? rest : { ...rest, [kind === "field" ? "field" : "number"]: ref };
    const rows = load(document, kind, "kelvin.find").rows.filter((row) => (kind === "keepout" ? row.kind === "zone" && row.keepout : row.kind === kind)
      && Object.entries(wanted).every(([key, value]) => [].concat(value).map(String).includes(String(row[key]))));
    const page = rows.slice(from, from + limit).map((row) => hand(row, document));
    return { matches: rows.length, ...(from + limit < rows.length ? { next_from: from + limit } : {}), rows: page };
  };

  const value = (key, given, allowed) => {
    if (allowed === "number") {
      if (typeof given !== "number" || !Number.isFinite(given)) throw `${key} is a number in mm, not ${JSON.stringify(given)}`;
    } else if (allowed === "flag") {
      if (typeof given !== "boolean") throw `${key} is true or false`;
    } else if (typeof given !== "string") throw `${key} is text`;
    return given;
  };
  const size = (given) => typeof given === "number" ? [given, given] : given;
  const xys = (points) => points.map((one) => `(xy ${value("points", one[0], "number")} ${value("points", one[1], "number")})`).join(" ");
  const moved = (text, key, given) => {
    const node = parse(text);
    const [x, y, angle] = xy(node, "at");
    const next = { x, y, angle: angle ?? 0, [key]: value(key, given, "number") };
    return splice(text, ["at"], `${next.x} ${next.y} ${next.angle}`);
  };
  const corner = (head, index) => (text, given, key) => {
    const node = parse(text);
    const now = xy(node, head);
    now[index] = value(key, given, "number");
    return splice(text, [head], now.join(" "));
  };
  const fontText = (text, head, body) => {
    const node = parse(text);
    const effect = kid(node, "effects");
    const inner = effect && kid(effect, "font");
    if (!inner) return splice(text, ["effects"], `(font (${head} ${body}))`);
    const old = text.slice(inner.start, inner.end);
    return text.slice(0, inner.start) + splice(old, [head], body) + text.slice(inner.end);
  };
  const lettering = {
    x: (text, given) => moved(text, "x", given),
    y: (text, given) => moved(text, "y", given),
    angle: (text, given) => moved(text, "angle", given),
    layer: (text, given) => splice(text, ["layer"], JSON.stringify(layer(value("layer", given)))),
    size: (text, given) => { const [w, h] = size(given); return fontText(text, "size", `${value("size", w, "number")} ${value("size", h, "number")}`); },
    thickness: (text, given) => fontText(text, "thickness", value("thickness", given, "number")),
    bold: (text, given) => fontText(text, "bold", value("bold", given, "flag") ? "yes" : "no"),
    italic: (text, given) => fontText(text, "italic", value("italic", given, "flag") ? "yes" : "no"),
    shown: (text, given) => splice(text, ["hide"], value("shown", given, "flag") ? null : "yes"),
  };
  const margin = (head) => (text, given) => splice(text, [head], given === null ? null : value(head, given, "number"));
  const TYPES = { through_hole: "thru_hole", thru_hole: "thru_hole", smd: "smd", connector: "connect", connect: "connect", npth: "np_thru_hole", np_thru_hole: "np_thru_hole" };
  const WRITERS = {
    pad: {
      number: (text, given) => argument(text, 0, JSON.stringify(String(given))),
      type: (text, given) => {
        if (!own(TYPES, given)) throw `type is one of through_hole, smd, connector, npth, not ${JSON.stringify(given)}`;
        return argument(text, 1, TYPES[given]);
      },
      shape: (text, given) => argument(text, 2, value("shape", given)),
      x: lettering.x, y: lettering.y, angle: lettering.angle,
      w: (text, given) => splice(text, ["size"], `${value("w", given, "number")} ${xy(parse(text), "size")[1]}`),
      h: (text, given) => splice(text, ["size"], `${xy(parse(text), "size")[0]} ${value("h", given, "number")}`),
      drill: (text, given) => {
        if (given === null) return splice(text, ["drill"], null);
        const [w, h] = size(given);
        return splice(text, ["drill"], w === h ? `${value("drill", w, "number")}` : `oval ${value("drill", w, "number")} ${value("drill", h, "number")}`);
      },
      layers: (text, given) => splice(text, ["layers"], [].concat(given).map((one) => JSON.stringify(layer(value("layers", one)))).join(" ")),
      roundness: margin("roundrect_rratio"),
      solder_mask_margin: margin("solder_mask_margin"), solder_paste_margin: margin("solder_paste_margin"), solder_paste_margin_ratio: margin("solder_paste_margin_ratio"),
      clearance: margin("clearance"), zone_connect: margin("zone_connect"),
    },
    shape: {
      layer: lettering.layer,
      width: (text, given) => {
        const node = kid(parse(text), "stroke");
        const old = text.slice(node.start, node.end);
        return text.slice(0, node.start) + splice(old, ["width"], value("width", given, "number")) + text.slice(node.end);
      },
      filled: (text, given) => splice(text, ["fill"], value("filled", given, "flag") ? "yes" : "no"),
      x1: corner("start", 0), y1: corner("start", 1), x2: corner("end", 0), y2: corner("end", 1),
      cx: (text, given) => corner("center", 0)(corner("end", 0)(text, xy(parse(text), "end")[0] + given - xy(parse(text), "center")[0], "cx"), given, "cx"),
      cy: (text, given) => corner("center", 1)(corner("end", 1)(text, xy(parse(text), "end")[1] + given - xy(parse(text), "center")[1], "cy"), given, "cy"),
      d: (text, given) => { const [cx, cy] = xy(parse(text), "center"); return splice(text, ["end"], `${mm(nm(cx + value("d", given, "number") / 2))} ${cy}`); },
      points: (text, given) => splice(text, ["pts"], xys(given)),
    },
    text: { text: (text, given) => argument(text, 1, JSON.stringify(value("text", given))), ...lettering },
    field: { text: (text, given) => argument(text, 1, JSON.stringify(value("text", given))), ...lettering },
    zone: {
      name: (text, given) => splice(text, ["name"], JSON.stringify(value("name", given))),
      layers: (text, given) => splice(splice(text, ["layer"], null), ["layers"], [].concat(given).map((one) => JSON.stringify(layer(value("layers", one)))).join(" ")),
      points: (text, given) => {
        const node = kid(parse(text), "polygon");
        return text.slice(0, node.start) + `(polygon (pts ${xys(given)}))` + text.slice(node.end);
      },
    },
  };

  const SYNONYMS = { rotation: "angle", rot: "angle", width_mm: "w", size_x: "w", size_y: "h", drill_mm: "drill", netname: "net", visible: "shown", pinnumber: "number", pin_name: "name", electrical_type: "type" };
  const named = (kind, change) => {
    const out = {};
    for (const [key, given] of Object.entries(change)) {
      if (["position", "at", "pos", "at_mm"].includes(key)) [out.x, out.y] = given;
      else if (key === "size" && kind === "pad") [out.w, out.h] = size(given);
      else if (key === "width" && kind === "pad") out.w = given;
      else if (key === "hide" || key === "hidden") out.shown = !given;
      else out[own(SYNONYMS, key) ? SYNONYMS[key] : key] = given;
    }
    return out;
  };

  const PIN = { number: "number", name: "name", type: "type", shape: "shape", orientation: "orientation", length: "length", shown: "visible", unit: "unit" };
  const SYMBOL_KEYS = {
    pin: [...Object.keys(PIN), "x", "y"],
    field: ["text", "x", "y", "shown", "size", "bold", "italic"],
    shape: ["x", "y", "width", "fill", "unit"],
    text: ["x", "y"],
  };
  const symbolCalls = (document, row, change) => {
    const target = parts(document);
    if (change === null) {
      if (row.kind === "field") return [["lib_field.remove", { ...target, field: row.field }]];
      return [["lib_item.delete", { ...target, ids: [row.id] }]];
    }
    const allowed = SYMBOL_KEYS[row.kind];
    const unknown = Object.keys(change).filter((key) => !allowed.includes(key));
    if (unknown.length) throw `${unknown.join(", ")} is not a key of a symbol ${row.kind}; it takes ${allowed.join(", ")}`;
    const { x, y, ...rest } = change;
    const at = x === undefined && y === undefined ? undefined : [nm(x ?? row.x), nm(y ?? row.y)];
    if (row.kind === "pin") {
      const args = { ...target, id: row.id, ...(at ? { at } : {}) };
      for (const [key, given] of Object.entries(rest)) args[PIN[key]] = key === "length" ? nm(value(key, given, "number")) : key === "number" ? String(given) : given;
      return [["lib_pin.set", args]];
    }
    if (row.kind === "field") {
      const args = { ...target, field: row.field, ...(at ? { at } : {}) };
      for (const [key, given] of Object.entries(rest)) args[key === "shown" ? "visible" : key] = key === "size" ? nm(value(key, given, "number")) : given;
      return [["lib_field.set", args]];
    }
    const calls = [];
    if (at) calls.push(["lib_item.move", { ...target, ids: [row.id], dx: at[0] - nm(row.x), dy: at[1] - nm(row.y) }]);
    if (Object.keys(rest).length) {
      const args = { ...target, id: row.id };
      for (const [key, given] of Object.entries(rest)) args[key === "width" ? "stroke_width" : key] = key === "width" ? nm(value(key, given, "number")) : given;
      calls.push(["lib_shape.set", args]);
    }
    return calls;
  };

  const entriesOf = (first, second, third) => {
    const options = third?.document !== undefined ? third : second?.document !== undefined && third === undefined ? second : {};
    const change = options === second ? undefined : second;
    const list = [].concat(first);
    if (list.every((one) => one?.__document !== undefined)) return list.map((row) => ({ document: row.__document, kind: row.__kind, row, change }));
    const document = options.document;
    const found = (key, change) => ({ document, key: String(key), change });
    if (list.every((one) => typeof one === "string" || typeof one === "number")) return list.map((key) => found(key, change));
    if (change === undefined && first && typeof first === "object" && !Array.isArray(first)) return Object.entries(first).map(([key, one]) => found(key, one));
    throw bad("kelvin.patch", "give rows from kelvin.find, pad or pin numbers, or a map from number to change", HINT);
  };

  const run = (entries) => {
    const problems = [], loaded = new Map(), texts = new Map(), removed = new Map(), calls = [], done = [];
    for (const { document, kind, row, key, change } of entries) {
      const at = `${document} ${row ? `${kind} ${row.number ?? row.field ?? row.id}` : key}`;
      if (change === undefined || change !== null && (typeof change !== "object" || Array.isArray(change))) {
        problems.push(`${at}: say what to change, such as {w:1.6}, or null to remove`);
        continue;
      }
      if (!loaded.has(document)) loaded.set(document, load(document, kind, "kelvin.patch"));
      const part = loaded.get(document);
      const matches = part.rows.filter((one) => row ? one.id === row.id : one.id === key || (one.number ?? one.field) === key);
      if (!matches.length) {
        problems.push(`${at}: no such item; kelvin.find({kind:"${part.footprint ? "pad" : "pin"}", document:"${document}"}) lists them`);
        continue;
      }
      for (const now of matches) {
        try {
          const wanted = change === null ? null : named(now.kind, change);
          if (!part.footprint) {
            calls.push(...symbolCalls(document, now, wanted));
          } else if (wanted === null) {
            removed.set(document, [...(removed.get(document) ?? []), now.id]);
          } else {
            const writers = WRITERS[now.kind];
            const unknown = Object.keys(wanted).filter((name) => !own(writers, name));
            if (unknown.length) throw `${unknown.join(", ")} is not a key of a footprint ${now.kind}; it takes ${Object.keys(writers).join(", ")}`;
            let text = texts.get(now.id)?.text ?? now.source;
            for (const [name, given] of Object.entries(wanted)) text = writers[name](text, given, name);
            texts.set(now.id, { text });
          }
          done.push(now.number ?? now.field ?? now.text ?? now.id);
        } catch (error) {
          if (typeof error !== "string") throw error;
          problems.push(`${at}: ${error}`);
        }
      }
    }
    if (problems.length) throw refuse(problems);
    const out = attempt(() => {
      for (const [id, { text }] of texts) apply("footprint_item.replace", { id, text });
      for (const [, ids] of removed) apply("footprint_item.delete", { ids });
      for (const [command, args] of calls) apply(command, args);
    });
    if (!out.ok) throw out.error;
    return { patched: done.length, names: done.slice(0, 24) };
  };

  const patch = (first, second, third) => run(entriesOf(first, second, third));
  const held = (entries) => run(entries.map(({ row, taken, change }) => ({ document: taken.document, kind: taken.kind, row: taken, change })));

  return { find, patch, held };
})
