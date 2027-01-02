"use strict";
(({ bad, query, apply, attempt, holes, zone, find }) => {
  const own = (object, key) => Object.prototype.hasOwnProperty.call(object, key);
  const HINT = 'kelvin.add({kind:"text", text:"3V3", x:10, y:12, layer:"F.Silkscreen", size:1})';
  const DISPLAY = { Silkscreen: "SilkS", Adhesive: "Adhes", Courtyard: "CrtYd", "User.Drawings": "Dwgs.User", "User.Comments": "Cmts.User" };
  const layer = (name) => own(DISPLAY, name) ? DISPLAY[name] : String(name).replace(/\.(Silkscreen|Adhesive|Courtyard)$/, (all, word) => `.${DISPLAY[word]}`);
  const nm = (value) => Math.round(value * 1e6);
  const DIRECTIONS = { 0: "right", 90: "up", 180: "left", 270: "down" };
  const SCOPES = { local: "label", global: "global_label", hierarchical: "hierarchical_label" };
  const KEYS = {
    text: ["text", "x", "y", "layer", "size", "thickness", "angle", "bold", "italic", "locked", "sheet"],
    label: ["text", "x", "y", "scope", "angle", "shape", "bold", "italic", "sheet"],
    shape: ["shape", "layer", "width", "x1", "y1", "x2", "y2", "cx", "cy", "d", "points"],
    zone: ["layer", "net", "name", "priority", "points", "x1", "y1", "x2", "y2"],
    keepout: ["layer", "name", "points", "x1", "y1", "x2", "y2"],
    via: ["x", "y", "net", "size", "drill"],
    track: ["net", "layer", "width", "points", "x1", "y1", "x2", "y2"],
    hole: ["x", "y", "drill"],
    part: ["ref", "footprint", "x", "y", "angle", "side", "value", "nets"],
    sheet: ["name", "file", "x", "y", "w", "h", "page", "sheet"],
    wire: ["points", "x1", "y1", "x2", "y2", "sheet"],
    junction: ["x", "y", "sheet"],
    pad: ["number", "type", "shape", "x", "y", "angle", "w", "h", "drill", "layers"],
    pin: ["number", "name", "type", "shape", "x", "y", "orientation", "length", "unit"],
  };
  const NEED = {
    text: ["text", "x", "y"], label: ["text", "x", "y"], shape: ["shape", "layer"], zone: ["layer"], keepout: ["layer"], via: ["x", "y"], track: ["layer"], hole: ["x", "y", "drill"], part: ["ref", "footprint", "x", "y"], sheet: ["name", "file", "x", "y", "w", "h"], wire: [], junction: ["x", "y"], pad: ["number", "x", "y", "w", "h"], pin: ["number", "x", "y"],
  };
  const SYNONYMS = { rotation: "angle", rot: "angle", orientation: "angle", width_mm: "width", size_mm: "size", diameter: "size", netname: "net", net_name: "net", drill_mm: "drill" };

  const read = (spec) => {
    const out = {};
    for (const [key, given] of Object.entries(spec)) {
      if (key === "kind" || key === "document") continue;
      if (["position", "at", "pos", "at_mm"].includes(key)) [out.x, out.y] = given;
      else if (key === "orientation" && spec.kind === "pin") out.orientation = given;
      else out[own(SYNONYMS, key) ? SYNONYMS[key] : key] = given;
    }
    return out;
  };

  const point = (x, y) => [nm(x), nm(y)];
  const corners = (spec) => spec.points ?? (spec.x1 === undefined ? undefined : [[spec.x1, spec.y1], [spec.x2, spec.y1], [spec.x2, spec.y2], [spec.x1, spec.y2]]);
  const optional = (spec, names) => Object.fromEntries(names.filter((name) => spec[name] !== undefined).map((name) => [name, spec[name]]));
  const sized = (spec, ...names) => Object.fromEntries(names.filter((name) => spec[name] !== undefined).map((name) => [name, nm(spec[name])]));

  const laid = (net) => (args) => {
    const reply = apply("board.add_track", args);
    if (net !== undefined) apply("board_item.set_track_via_properties", { selection: reply.diff.added.map(({ id }) => id), net, connected_pads: "leave" });
    return reply;
  };

  const onBoard = {
    text: (spec) => [["board.add_text", { text: spec.text, at: point(spec.x, spec.y), layer: layer(spec.layer), ...(spec.size === undefined ? {} : { size: [].concat(spec.size, spec.size).slice(0, 2).map(nm) }), ...sized(spec, "thickness"), ...optional(spec, ["angle", "bold", "italic", "locked"]) }]],
    shape: (spec) => {
      const base = { layer: layer(spec.layer), ...sized(spec, "width") };
      const ends = () => ({ start: point(spec.x1, spec.y1), end: point(spec.x2, spec.y2) });
      if (spec.shape === "line") return [["board.add_line", { ...base, ...ends() }]];
      if (spec.shape === "rect") return [["board.add_rectangle", { ...base, ...ends() }]];
      if (spec.shape === "circle") return [["board.add_circle", { ...base, center: point(spec.cx, spec.cy), point: point(spec.cx + spec.d / 2, spec.cy) }]];
      if (spec.shape === "arc") return [["board.add_arc", { ...base, center: point(spec.cx, spec.cy), ...ends(), clockwise: true }]];
      if (spec.shape === "poly") return [["board.add_polygon", { ...base, points: spec.points.map((one) => point(...one)) }]];
      throw `shape is line, rect, circle, arc or poly, not ${JSON.stringify(spec.shape)}`;
    },
    zone: (spec) => [[zone, { layer: layer(spec.layer), points: corners(spec).map((one) => point(...one)), ...optional(spec, ["net", "name", "priority"]) }]],
    keepout: (spec) => [["board.add_rule_area", { layer: layer(spec.layer), points: corners(spec).map((one) => point(...one)), ...optional(spec, ["name"]) }]],
    via: (spec) => [["board.add_via", { at: point(spec.x, spec.y), ...optional(spec, ["net"]), ...(spec.size === undefined ? {} : { diameter: nm(spec.size) }), ...sized(spec, "drill") }]],
    track: (spec) => {
      const points = spec.points ?? [[spec.x1, spec.y1], [spec.x2, spec.y2]];
      return points.slice(1).map((end, at) => [laid(spec.net), { layer: layer(spec.layer), start: point(...points[at]), end: point(...end), ...sized(spec, "width") }]);
    },
    hole: (spec) => [[holes, [{ at_mm: [spec.x, spec.y], drill_mm: spec.drill }]]],
    part: (spec) => [["board.place_footprint", { footprint: spec.footprint, at: point(spec.x, spec.y), reference: spec.ref, ...optional(spec, ["value", "nets", "side"]), ...(spec.angle === undefined ? {} : { orientation: spec.angle }), ...(spec.nets ? { new_nets: true } : {}), board_only: true }]],
  };
  const direction = (angle) => {
    if (angle === undefined) return {};
    if (!own(DIRECTIONS, angle)) throw `angle is 0, 90, 180 or 270, not ${JSON.stringify(angle)}`;
    return { orientation: DIRECTIONS[angle] };
  };
  const onSheet = {
    text: (spec) => [["text.add", { text: spec.text, at: point(spec.x, spec.y), ...sized(spec, "size"), ...optional(spec, ["bold", "italic"]) }]],
    label: (spec) => {
      const scope = spec.scope ?? "local";
      if (!own(SCOPES, scope)) throw `scope is local, global or hierarchical, not ${JSON.stringify(scope)}`;
      return [["label.add", { text: spec.text, at: point(spec.x, spec.y), kind: SCOPES[scope], ...direction(spec.angle), ...optional(spec, ["shape", "bold", "italic"]) }]];
    },
    sheet: (spec) => [["sheet.add", { name: spec.name, file: spec.file, at: point(spec.x, spec.y), size: point(spec.w, spec.h), ...optional(spec, ["page"]) }]],
    wire: (spec) => [["wire.add", { points: (spec.points ?? [[spec.x1, spec.y1], [spec.x2, spec.y2]]).map((one) => point(...one)) }]],
    junction: (spec) => [["junction.add", { at: point(spec.x, spec.y) }]],
  };

  const PAD_TYPES = { through_hole: "thru_hole", smd: "smd", connector: "connect", npth: "np_thru_hole" };
  const quote = (value) => JSON.stringify(String(value));
  const font = (spec) => {
    const [w, h] = [].concat(spec.size ?? [1, 1], spec.size ?? [1, 1]);
    return `(effects (font (size ${w} ${h}) (thickness ${spec.thickness ?? 0.15})${spec.bold ? " (bold yes)" : ""}${spec.italic ? " (italic yes)" : ""}))`;
  };
  const stroke = (spec) => `(stroke (width ${spec.width ?? 0.12}) (type solid))`;
  const inFootprint = {
    pad: (spec) => {
      const type = spec.type ?? (spec.drill === undefined ? "smd" : "through_hole");
      if (!own(PAD_TYPES, type)) throw `type is one of ${Object.keys(PAD_TYPES).join(", ")}, not ${JSON.stringify(type)}`;
      const layers = spec.layers ?? (type === "smd" ? ["F.Cu", "F.Mask", "F.Paste"] : ["*.Cu", "*.Mask"]);
      const drill = spec.drill === undefined ? "" : ` (drill ${[].concat(spec.drill).length === 2 ? `oval ${spec.drill.join(" ")}` : spec.drill})`;
      return `(pad ${quote(spec.number)} ${PAD_TYPES[type]} ${spec.shape ?? "rect"} (at ${spec.x} ${spec.y} ${spec.angle ?? 0}) (size ${spec.w} ${spec.h})${drill} (layers ${layers.map((one) => quote(layer(one))).join(" ")}))`;
    },
    text: (spec) => `(fp_text user ${quote(spec.text)} (at ${spec.x} ${spec.y} ${spec.angle ?? 0}) (layer ${quote(layer(spec.layer ?? "F.Fab"))}) ${font(spec)})`,
    shape: (spec) => {
      const on = `(layer ${quote(layer(spec.layer))})`;
      if (spec.shape === "line" || spec.shape === "rect") return `(fp_${spec.shape} (start ${spec.x1} ${spec.y1}) (end ${spec.x2} ${spec.y2}) ${stroke(spec)}${spec.shape === "rect" ? " (fill no)" : ""} ${on})`;
      if (spec.shape === "circle") return `(fp_circle (center ${spec.cx} ${spec.cy}) (end ${spec.cx + spec.d / 2} ${spec.cy}) ${stroke(spec)} (fill no) ${on})`;
      if (spec.shape === "poly") return `(fp_poly (pts ${spec.points.map((one) => `(xy ${one.join(" ")})`).join(" ")}) ${stroke(spec)} (fill no) ${on})`;
      throw `shape is line, rect, circle or poly, not ${JSON.stringify(spec.shape)}`;
    },
  };
  const inSymbol = {
    pin: (spec, document) => {
      const at = document.indexOf(":");
      return ["lib_pin.add", { library: document.slice(0, at), symbol: document.slice(at + 1), at: point(spec.x, spec.y), number: String(spec.number), ...optional(spec, ["name", "type", "shape", "orientation", "unit"]), ...sized(spec, "length") }];
    },
  };

  const documentOf = (sheet) => {
    const pages = query("summary").sheets ?? [];
    if (sheet === undefined && new Set(pages.map((page) => page.document)).size < 2) return undefined;
    const path = (name) => `/${String(name).replace(/^\/+|\/+$/g, "")}`;
    const named = new Map([["/", pages[0]?.document]]);
    for (const row of find({ kind: "sheet", fields: ["*"] }).rows) if (row.file) named.set(path(row.sheet), row.file);
    const found = sheet === undefined ? undefined : named.get(path(sheet)) ?? pages.find((page) => page.document === sheet || page.document === `${sheet}.kicad_sch`)?.document;
    if (!found) throw `give sheet, one of ${[...named.keys()].join(", ")}`;
    return found;
  };

  const plan = (spec) => {
    const { kind, document } = spec ?? {};
    const inPart = typeof document === "string" && document.includes(":");
    const table = inPart ? { ...inFootprint, ...inSymbol } : undefined;
    const kinds = inPart ? Object.keys(table) : [...new Set([...Object.keys(onBoard), ...Object.keys(onSheet)])];
    if (!kinds.includes(kind)) throw `kind is one of ${kinds.join(", ")}${inPart ? " in a library part" : ""}, not ${JSON.stringify(kind)}`;
    const given = read(spec);
    const unknown = Object.keys(given).filter((key) => !KEYS[kind].includes(key));
    if (unknown.length) throw `${unknown.join(", ")} is not a key of a new ${kind}; it takes ${KEYS[kind].join(", ")}`;
    const missing = NEED[kind].filter((key) => given[key] === undefined);
    if (missing.length) throw `a new ${kind} needs ${missing.join(", ")}`;
    if ((kind === "zone" || kind === "keepout") && !corners(given)) throw `a new ${kind} needs points [[x,y],…] or x1, y1, x2, y2`;
    if (kind === "track" && !(given.points?.length > 1) && given.x2 === undefined) throw "a new track needs points [[x,y],…] or x1, y1, x2, y2";
    if (kind === "wire" && !given.points && given.x1 === undefined) throw "a new wire needs points [[x,y],…] or x1, y1, x2, y2";
    if (inPart) {
      if (kind === "pin") return { calls: [inSymbol.pin(given, document)] };
      return { document, text: inFootprint[kind](given) };
    }
    const board = own(onBoard, kind) && (given.layer !== undefined || !own(onSheet, kind));
    const sheet = own(onSheet, kind) && !board;
    if (!sheet && !board) throw `a new ${kind} needs a layer on the board`;
    if (board) return { calls: onBoard[kind](given) };
    const on = documentOf(given.sheet ?? (kind === "sheet" ? "/" : undefined));
    return { calls: onSheet[kind](given).map(([command, args]) => [command, on === undefined ? args : { ...args, document: on }]) };
  };

  const add = (specs, ...more) => {
    if (more.length || !specs || typeof specs !== "object") throw bad("kelvin.add", "give one object, or a list of them", HINT);
    const problems = [], plans = [];
    [].concat(specs).forEach((spec, at) => {
      try {
        plans.push(plan(spec));
      } catch (error) {
        if (typeof error !== "string") throw error;
        problems.push(`${Array.isArray(specs) ? `items[${at}]: ` : ""}${error}`);
      }
    });
    if (problems.length) throw bad("kelvin.add", `${problems.length} problem${problems.length === 1 ? "" : "s"}, nothing was added: ${problems.join("; ")}`, HINT);
    const ids = [];
    const out = attempt(() => {
      const open = new Set(query("summary").documents.map((one) => one.document));
      for (const one of plans) {
        if (one.text !== undefined) {
          if (!open.has(one.document)) apply("footprint.edit", { footprint: one.document });
          open.add(one.document);
          ids.push(...(apply("footprint_item.add", { document: one.document, text: one.text }).diff?.added ?? []).map((made) => made.id));
          continue;
        }
        for (const [command, args] of one.calls) {
          const reply = typeof command === "function" ? command(args) : apply(command, args);
          ids.push(...(reply.diff?.added ?? []).map((made) => made.id));
        }
      }
    });
    if (!out.ok) throw out.error;
    return { added: plans.length, ids };
  };

  return { add };
})
