"use strict";
(() => ({ bad, shown, finite, call, find, apply, hide, setHoles, addedId, withPoints }) => {
  const EVERY = 1000000;
  const nm = (value) => Math.round(value * 1e6);
  const round = (value) => Math.round(value * 1e4) / 1e4;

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

  const ringsOf = () => (call("outline").polygons ?? []).map((one) => one.outline).filter((ring) => ring?.length);

  const boxOf = (rings = ringsOf()) => {
    if (!rings.length) return null;
    const xs = rings.flat().map((point) => point[0]);
    const ys = rings.flat().map((point) => point[1]);
    return [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)];
  };

  const everyMm = (ring) => {
    const out = [ring[0]];
    for (const [x2, y2] of [...ring.slice(1), ring[0]]) {
      const [x1, y1] = out.at(-1);
      const parts = Math.ceil(Math.hypot(x2 - x1, y2 - y1));
      for (let part = 1; part <= parts; part++) out.push([x1 + ((x2 - x1) * part) / parts, y1 + ((y2 - y1) * part) / parts]);
    }
    return out;
  };

  const within2mm = (points) => {
    const cell = (x, y) => `${Math.floor(x / 2)} ${Math.floor(y / 2)}`;
    const cells = Map.groupBy(points, ([x, y]) => cell(x, y));
    const steps = [-2, 0, 2];
    return ([x, y]) => steps.some((dx) => steps.some((dy) => cells.get(cell(x + dx, y + dy))?.some(([u, v]) => (x - u) ** 2 + (y - v) ** 2 <= 4)));
  };

  const alongEdge = (rings) => {
    const edge = rings.flatMap(everyMm);
    const nearEdge = within2mm(edge);
    return (pour) => {
      const ring = pour.filter(([x, y], i) => {
        const [u, v] = pour.at(i - 1);
        return x !== u || y !== v;
      });
      let turn = 0;
      for (const [i, [x, y]] of ring.entries()) {
        const [a, b] = ring.at(i - 1);
        const [c, d] = ring[(i + 1) % ring.length];
        const cross = (x - a) * (d - y) - (y - b) * (c - x);
        if (cross * turn < 0) return false;
        if (cross) turn = cross;
      }
      if (!turn) return false;
      const own = everyMm(ring);
      const nearPour = within2mm(own);
      return own.every((point) => nearEdge(point) || !rings.some((ring) => inPolygon(point, ring))) && edge.every((point) => nearPour(point) || inPolygon(point, pour));
    };
  };

  const followingPours = (drawn) => {
    if (!drawn.length) return {};
    const inMm = (ring) => ring.map(([x, y]) => [x / 1e6, y / 1e6]);
    const rings = drawn.map(inMm);
    const [left, top, right, bottom] = boxOf(rings);
    const full = (zone) => (Math.min(zone.x2, right) - Math.max(zone.x1, left)) * (Math.min(zone.y2, bottom) - Math.max(zone.y1, top)) >= 0.8 * (right - left) * (bottom - top);
    const zones = find({ kind: "zone", fields: ["id", "net", "layers", "keepout", "teardrop", "x1", "y1", "x2", "y2", "points"], limit: EVERY })
      .filter((zone) => zone.net && !zone.keepout && !zone.teardrop && zone.x2 > left && zone.x1 < right && zone.y2 > top && zone.y1 < bottom && full(zone));
    const { closed, polygons } = call("outline");
    if (!zones.length || !closed || polygons.length !== 1) return {};
    const now = inMm(polygons[0].outline);
    const along = alongEdge(rings);
    const pours = { pours_follow: [], pours_kept: [] };
    for (const { id, net, layers, points } of zones) {
      const { text } = call("query", { name: "item", args: { id } });
      const cutouts = text.split("(filled_polygon")[0].split("(polygon").slice(2).map((part) => [...part.matchAll(/\((?:xy|start|mid|end) (-?[\d.]+) (-?[\d.]+)\)/g)].map((match) => [Number(match[1]), Number(match[2])]));
      const follows = along(points.flatMap((x, at) => (at % 2 ? [] : [[x, points[at + 1]]]))) && cutouts.flatMap(everyMm).every((point) => inPolygon(point, now));
      if (follows) apply("item.replace", { id, text: withPoints(text, "poly", polygons[0].outline) });
      pours[follows ? "pours_follow" : "pours_kept"].push(`${net} ${layers}`);
    }
    const stale = call("stale_pours");
    if (stale.length) apply("zone.fill_selected", { zones: stale });
    return Object.fromEntries(Object.entries(pours).filter(([, names]) => names.length));
  };

  const DXF_MM = { 1: 25.4, 2: 304.8, 4: 1, 5: 10, 6: 1000, 8: 2.54e-5, 9: 0.0254, 10: 914.4, 11: 1e-7, 12: 1e-6, 13: 1e-3, 14: 100 };
  const drawnMarks = (spec, origin) => {
    const lines = call("file_read", { path: spec.dxf }).split(/\r\n|\r|\n/);
    const unit = lines.findIndex((line) => line.trim() === "$INSUNITS");
    const scale = (unit < 0 ? undefined : DXF_MM[Number(lines[unit + 2])]) ?? { Inches: 25.4, Mils: 0.0254 }[spec.units] ?? 1;
    const start = lines.findIndex((line, at) => at % 2 === 1 && line.trim() === "ENTITIES");
    const marks = {};
    let one = null;
    let rows = 0;
    const close = () => {
      if (!one || one[8] === spec.layer || one[8] === spec.holes) return;
      const at = [round(origin[0] / 1e6 + Number(one[10]) * scale), round(origin[1] / 1e6 - Number(one[20]) * scale)];
      const row = one[0] === "CIRCLE" ? { circle: [...at, round(Number(one[40]) * scale)] } : one[0] === "POINT" ? { point: at } : one[0] === "TEXT" || one[0] === "MTEXT" ? { text: one[1], at } : null;
      if (row && at.every(Number.isFinite) && (rows += 1) <= 40) (marks[one[8] ?? "0"] ??= []).push(row);
    };
    for (let at = start + 1; start >= 0 && at + 1 < lines.length; at += 2) {
      const code = Number(lines[at]);
      const value = lines[at + 1].trim();
      if (code === 0) {
        close();
        if (value === "ENDSEC") break;
        one = { 0: value };
      } else if (one && !(code in one)) one[code] = value;
    }
    return rows ? { marks_mm: marks, ...(rows > 40 ? { marks_more: rows - 40 } : {}) } : {};
  };

  const drawnOutline = (spec) => {
    const target = "kelvin.board.setOutline";
    const hint = 'kelvin.board.setOutline({dxf: "case.dxf", layer: "OUTLINE", holes: "HOLES"})';
    const wrong = Object.keys(spec).find((key) => !["dxf", "layer", "holes", "at_mm", "units", "width"].includes(key));
    if (wrong) throw bad(target, `with dxf it has no option ${wrong}`, hint);
    if (typeof spec.dxf !== "string") throw bad(target, `dxf is ${shown(spec.dxf)}; expected a file name`, hint);
    const drawn = ringsOf();
    const old = boxOf(drawn);
    const corner = spec.at_mm ? cornerPair(spec.at_mm, "at_mm").map((value) => Math.round(value * 1e6)) : old ? [old[0], old[1]] : [100000000, 100000000];
    const width = spec.width ?? 0.1;
    const edges = () => find({ kind: "shape", layer: "Edge.Cuts", fields: ["id"], limit: 1000000 }).map((row) => row.id);
    const clear = () => { const ids = edges(); if (ids.length) apply("item.delete", { ids }); return ids.length; };
    const draw = (origin, layer, onto) => apply("board.import_graphics", { file: spec.dxf, layer: onto, origin, units: spec.units ?? "Millimeters", line_width: Math.round(width * 1e6), group: false, ...(layer === undefined ? {} : { source_layer: layer }) });
    const removed = clear();
    draw([0, 0], spec.layer, "Edge.Cuts");
    const raw = boxOf();
    if (!raw) throw bad(target, `the shapes of ${shown(spec.dxf)}${spec.layer === undefined ? "" : ` on layer ${shown(spec.layer)}`} do not close to an outline`, "name the layer that holds the board edge: layer: \"OUTLINE\"");
    const origin = [corner[0] - raw[0], corner[1] - raw[1]];
    clear();
    draw(origin, spec.layer, "Edge.Cuts");
    let holes;
    if (spec.holes !== undefined) {
      const known = new Set(find({ kind: "shape", layer: "Dwgs.User", fields: ["id"], limit: 1000000 }).map((row) => row.id));
      draw(origin, spec.holes, "Dwgs.User");
      const drawn = [...find({ kind: "shape", layer: "Dwgs.User", fields: ["id", "shape", "x1", "y1", "x2", "y2", "width"], limit: 1000000 })].filter((row) => !known.has(row.id));
      apply("item.delete", { ids: drawn.map((row) => row.id) });
      const circles = drawn.filter((row) => row.shape === "circle");
      if (!circles.length) throw bad(target, `layer ${shown(spec.holes)} of ${shown(spec.dxf)} has no circles`, hint);
      const drill = Math.max(...circles.map((row) => row.x2 - row.x1));
      holes = setHoles({ at_mm: circles.map((row) => [(row.x1 + row.x2) / 2, (row.y1 + row.y2) / 2]), drill_mm: Math.round(drill * 1000) / 1000 });
    }
    const pours = followingPours(drawn);
    const box = boxOf().map((value) => value / 1e6);
    const outside = find({ kind: "part", fields: ["ref", "x1", "y1", "x2", "y2"], limit: 1000000 }).filter((part) => part.x1 < box[0] || part.y1 < box[1] || part.x2 > box[2] || part.y2 > box[3]).map((part) => part.ref);
    return {
      outline_mm: box, size_mm: [box[2] - box[0], box[3] - box[1]].map((value) => Math.round(value * 1e4) / 1e4), removed, dxf_origin_mm: origin.map((value) => value / 1e6),
      ...(holes ? { holes } : {}), ...drawnMarks(spec, origin), ...pours, ...(outside.length ? { parts_outside: outside, next: "kelvin.layout.arrange() moves them in" } : {}),
    };
  };

  const partsOutside = (polygon) => find({ kind: "part", fields: ["ref", "x1", "y1", "x2", "y2", "courtyard"], limit: 1000000 }).filter((part) => {
    const court = typeof part.courtyard === "string" && part.courtyard ? part.courtyard.split(",").map(Number) : [];
    const [x1, y1, x2, y2] = court.length === 4 && court.every(Number.isFinite) ? court : [part.x1, part.y1, part.x2, part.y2];
    return typeof x1 === "number" && [[x1, y1], [x2, y1], [x2, y2], [x1, y2]].some((corner) => !inPolygon(corner, polygon));
  }).map((part) => part.ref);

  const setOutline = (given) => {
    const spec = typeof given === "object" && given !== null && !Array.isArray(given) ? { ...given } : given;
    for (const [long, name] of [["radius_mm", "radius"], ["width_mm", "width"], ["rect_mm", "rect"], ["points_mm", "points"]]) {
      if (spec?.[long] === undefined) continue;
      spec[name] ??= spec[long];
      delete spec[long];
    }
    if (spec?.dxf !== undefined) return drawnOutline(spec);
    if (typeof spec !== "object" || spec === null || Array.isArray(spec)) throw bad("kelvin.board.setOutline", `expected {rect: [x1, y1, x2, y2]} or {points: [[x, y], ...]}, found ${shown(spec)}`, "kelvin.board.setOutline({rect: [100, 100, 130, 145]})");
    const wrong = Object.keys(spec).find((key) => !["rect", "points", "width", "radius", "keep_cutouts"].includes(key));
    if (wrong) throw bad("kelvin.board.setOutline", `it has no option ${wrong}`, "kelvin.board.setOutline({rect: [100, 100, 130, 145], radius: 3})");
    const radius = spec.radius ?? 0;
    if (typeof radius !== "number" || !(radius >= 0)) throw bad("kelvin.board.setOutline", `radius is ${shown(radius)}; expected a corner radius in mm, 0 or more`, "kelvin.board.setOutline({rect: [100, 100, 130, 145], radius: 3})");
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
    const drawn = ringsOf();
    const applied = apply(calls);
    const outside = partsOutside(polygon);
    const left = outside.length ? { parts_outside: outside } : {};
    if (radius) {
      const before = new Set(shapes.map((shape) => shape.id));
      const fillet = apply("board_item.fillet_lines", { ids: [addedId(applied)], radius: Math.round(radius * 1e6) });
      const added = find({ kind: "shape", layer: "Edge.Cuts", fields: ["id"] }).map((row) => row.id).filter((id) => !before.has(id));
      if (!added.length) throw bad("kelvin.board.setOutline", `the corners did not take a radius of ${radius} mm`, `use a smaller radius${fillet.warnings?.length ? `: ${fillet.warnings[0]}` : ""}`);
      return hide({ outline_mm: box, radius_mm: radius, size_mm: [box[2] - box[0], box[3] - box[1]].map(round), removed: deleted.length, ...left, ...followingPours(drawn) }, { deleted: deleted.map((shape) => shape.id), added });
    }
    return hide({ outline_mm: box, size_mm: [box[2] - box[0], box[3] - box[1]].map(round), removed: deleted.length, ...left, ...followingPours(drawn) }, { deleted: deleted.map((shape) => shape.id), added: addedId(applied) });
  };

  const BLOCKS = { tracks: "keepout_tracks", vias: "keepout_vias", pads: "keepout_pads", copperpour: "keepout_zone_fills", footprints: "keepout_footprints" };
  const areasOf = (given, fail, target, usual, usualForbids = Object.keys(BLOCKS)) => (Array.isArray(given) ? given : [given]).map((one) => {
    const { name, circle_mm, box_mm, points_mm, layers = usual, forbids = usualForbids, ...rest } = one ?? {};
    if (Object.keys(rest).length) fail(`it has no option ${Object.keys(rest)[0]}`);
    if (typeof name !== "string" || !name.trim()) fail("name says what the area is for");
    const wrong = [...forbids].find((what) => !(what in BLOCKS));
    if (wrong !== undefined || !forbids.length) fail(`forbids is ${shown(forbids)}; choose from ${Object.keys(BLOCKS).join(", ")}`);
    const numbers = (list, count) => (Array.isArray(list) && list.length === count ? list.map((value) => finite(target, value)) : fail(`${shown(list)} needs ${count} numbers in mm`));
    let points;
    if (circle_mm !== undefined) {
      const [x, y, radius] = numbers(circle_mm, 3);
      if (!(radius > 0)) fail("circle_mm is [x, y, radius]");
      const reach = radius / Math.cos(Math.PI / 48);
      points = Array.from({ length: 48 }, (_, at) => [x + reach * Math.cos((at * Math.PI) / 24), y + reach * Math.sin((at * Math.PI) / 24)]);
    } else if (box_mm !== undefined) {
      const [x1, y1, x2, y2] = numbers(box_mm, 4);
      points = [[x1, y1], [x2, y1], [x2, y2], [x1, y2]];
    } else if (Array.isArray(points_mm) && points_mm.length > 2) points = points_mm.map((point) => numbers(point, 2));
    else fail("give circle_mm, box_mm or points_mm");
    return { name: name.trim(), layers, forbids, points_mm: points };
  });

  const keepout = (given) => {
    const target = "kelvin.board.keepout";
    const hint = 'kelvin.board.keepout({name: "POST", circle_mm: [147, 139, 4]}) or {name, box_mm: [x1, y1, x2, y2]} or {name, points_mm: [[x, y], ...]}';
    const fail = (why) => { throw bad(target, why, hint); };
    const copper = call("summary").board?.copper ?? fail("the project has no board");
    const held = find({ kind: "zone", fields: ["id", "name", "keepout"], limit: EVERY }).filter((zone) => zone.keepout);
    const areas = areasOf(given, fail, target, copper).map(({ points_mm, ...area }) => ({ ...area, points: points_mm.map(([x, y]) => [nm(x), nm(y)]) }));
    const old = held.filter((zone) => areas.some((area) => area.name === zone.name));
    if (old.length) apply("item.delete", { ids: old.map((zone) => zone.id) });
    apply(areas.map(({ name, layers, forbids, points }) => ({
      command: "board.add_rule_area",
      args: { layer: layers[0], points, name, settings: { layers, ...Object.fromEntries(Object.entries(BLOCKS).map(([what, key]) => [key, forbids.includes(what)])) } },
    })));
    return { keepouts: areas.map((area) => area.name), ...(old.length ? { replaced: old.length } : {}) };
  };

  const slotEdge = (path, width, fail) => {
    const reach = width / 2;
    const steps = path.slice(1).map(([x, y], at) => {
      const [dx, dy] = [x - path[at][0], y - path[at][1]];
      const length = Math.hypot(dx, dy);
      return length > 1e-6 ? { from: path[at], to: [x, y], length, d: [dx / length, dy / length] } : fail("two points of the path are the same");
    });
    const round_trip = [...steps, ...steps.toReversed().map(({ from, to, length, d }) => ({ from: to, to: from, length, d: [-d[0], -d[1]] }))];
    const beside = ([x, y], [dx, dy]) => [x + reach * dy, y - reach * dx];
    const corners = round_trip.map((a, at) => {
      const b = round_trip[(at + 1) % round_trip.length];
      const turn = a.d[0] * b.d[1] - a.d[1] * b.d[0];
      const along = a.d[0] * b.d[0] + a.d[1] * b.d[1];
      if (turn > -1e-9 && !(turn < 1e-9 && along > 0)) return { in: beside(a.to, a.d), out: beside(a.to, b.d), centre: a.to };
      const cut = reach * Math.abs(turn) / (1 + along);
      if (cut > Math.min(a.length, b.length)) fail(`the path turns too sharply at ${shown(a.to)} for a ${width} mm slot`);
      const inner = beside([a.to[0] - cut * a.d[0], a.to[1] - cut * a.d[1]], a.d);
      return { in: inner, out: inner };
    });
    return corners.map((corner, at) => ({ line: [corners.at(at - 1).out, corner.in], arc: corner.centre && corner }));
  };

  const cutout = (given) => {
    const target = "kelvin.board.cutout";
    const fail = (why) => { throw bad(target, why, "kelvin.board.cutout({path_mm: [[110, 95], [110, 90], [115, 90], [115, 95]], width_mm: 1}) mills a slot along that path, {trace: true} turns the wide Edge.Cuts lines of an imported board into slots, {points_mm} or {circle_mm: [x, y, radius]} cuts a shape"); };
    const { path_mm, width_mm, trace, points_mm, circle_mm, ...rest } = given ?? {};
    if (Object.keys(rest).length) fail(`it has no option ${Object.keys(rest)[0]}`);
    if ([path_mm, trace, points_mm, circle_mm].filter((one) => one !== undefined).length !== 1) fail("give exactly one of path_mm, trace, points_mm and circle_mm");
    const point = (at) => (Array.isArray(at) && at.length === 2 ? at.map((value) => finite(target, value)) : fail(`${shown(at)} is not [x, y] in mm`));
    const drawn = [...find({ kind: "shape", layer: "Edge.Cuts", fields: ["id", "shape", "width", "x1", "y1", "x2", "y2"], limit: EVERY })];
    const fine = Math.min(0.05, ...drawn.map((row) => row.width).filter((width) => width > 0));
    const edge = { layer: "Edge.Cuts", width: nm(fine) };
    const slots = [];
    let old = [];
    if (path_mm !== undefined) {
      if (!Array.isArray(path_mm) || path_mm.length < 2) fail("path_mm needs two or more [x, y] points along the middle of the slot");
      if (!(finite(target, width_mm) > 0)) fail("width_mm is the width of the slot");
      slots.push({ path: path_mm.map(point), width: width_mm });
    } else if (trace !== undefined) {
      const wanted = Array.isArray(trace) ? new Set(trace) : null;
      old = drawn.filter((row) => (wanted ? wanted.has(row.id) : row.width >= 0.3));
      if (!old.length) fail(wanted ? "no Edge.Cuts shape has these ids" : "no Edge.Cuts line is 0.3 mm wide or more");
      const other = old.find((row) => row.shape !== "line");
      if (other) fail(`${other.id} is a ${other.shape}; give the middle of the slot as path_mm`);
      const near = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1]) < 0.002;
      const left = old.map((row) => ({ ends: [[row.x1, row.y1], [row.x2, row.y2]], width: row.width }));
      while (left.length) {
        const free = (end, own) => !left.some((one) => one !== own && one.width === own.width && one.ends.some((other) => near(end, other)));
        const first = left.find((one) => one.ends.some((end) => free(end, one))) ?? fail("the wide lines close a ring, which would drop its middle out; give points_mm of the opening");
        const path = free(first.ends[0], first) ? [...first.ends] : first.ends.toReversed();
        left.splice(left.indexOf(first), 1);
        for (let next; (next = left.filter((one) => one.width === first.width && one.ends.some((end) => near(end, path.at(-1))))).length;) {
          if (next.length > 1) fail(`three wide lines meet at ${shown(path.at(-1))}; cut each arm with its own path_mm`);
          path.push(near(next[0].ends[0], path.at(-1)) ? next[0].ends[1] : next[0].ends[0]);
          left.splice(left.indexOf(next[0]), 1);
        }
        slots.push({ path, width: first.width });
      }
    }
    const inNm = ([x, y]) => [nm(x), nm(y)];
    const calls = old.length ? [{ command: "item.delete", args: { ids: old.map((row) => row.id) } }] : [];
    for (const { path, width } of slots) {
      for (const { line: [from, to], arc } of slotEdge(path, width, fail)) {
        if (Math.hypot(to[0] - from[0], to[1] - from[1]) > 1e-5) calls.push({ command: "board.add_line", args: { ...edge, start: inNm(from), end: inNm(to) } });
        if (arc) calls.push({ command: "board.add_arc", args: { ...edge, center: inNm(arc.centre), start: inNm(arc.in), end: inNm(arc.out), clockwise: true } });
      }
    }
    if (points_mm !== undefined) {
      if (!Array.isArray(points_mm) || points_mm.length < 3) fail("points_mm needs three or more [x, y] corners");
      calls.push({ command: "board.add_polygon", args: { ...edge, points: points_mm.map(point).map(inNm) } });
    } else if (circle_mm !== undefined) {
      const [x, y, radius] = Array.isArray(circle_mm) && circle_mm.length === 3 ? circle_mm.map((value) => finite(target, value)) : fail("circle_mm is [x, y, radius]");
      calls.push({ command: "board.add_circle", args: { ...edge, center: inNm([x, y]), point: inNm([x + radius, y]) } });
    }
    const holes = () => (call("outline").polygons ?? []).flatMap((one) => one.holes ?? []);
    const before = holes().length;
    apply(calls);
    const { closed } = call("outline");
    const now = holes();
    return {
      cutouts: now.length, ...(slots.length ? { slots: slots.map(({ path, width }) => ({ width_mm: round(width), path_mm: path.map((at) => at.map(round)) })) } : {}), ...(old.length ? { replaced_lines: old.length } : {}),
      ...(closed && now.length > before ? {} : { next: closed ? "no new opening inside the board: a cut that reaches the edge or leaves the board belongs in setOutline" : "the board edge is no longer closed; look at kelvin.drc()" }),
    };
  };

  return { setOutline, keepout, areasOf, cutout };
})();
