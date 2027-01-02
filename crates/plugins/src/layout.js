"use strict";
(() => {
  const k = globalThis.kelvin;
  const SIDES = { n: "N", s: "S", e: "E", w: "W", north: "N", south: "S", east: "E", west: "W", top: "N", bottom: "S", right: "E", left: "W" };
  const isObject = (value) => typeof value === "object" && value !== null && !Array.isArray(value);
  const shown = (value) => (typeof value === "string" ? value : JSON.stringify(value) ?? String(value));
  const refuse = (target, cause, hint) => new KelvinError({ error: "bad arguments", target, cause, hint, reason: "bad_argument", operation: target, effects: { memory: "unchanged", disk: "unchanged", exports: "none" }, next: `kelvin.help(${JSON.stringify(target)})` });
  const options = (target, value, known, hint) => {
    if (value === undefined) value = {};
    if (!isObject(value)) throw refuse(target, `expected an object, found ${shown(value)}`, hint);
    const unknown = Object.keys(value).filter((key) => !known.includes(key));
    if (unknown.length) throw refuse(target, `${unknown.join(", ")} ${unknown.length === 1 ? "is" : "are"} not an option; the options are ${known.join(", ")}`, hint);
    return value;
  };
  const names = (target, key, value, hint) => {
    const list = typeof value === "string" ? value.split(",").map((name) => name.trim()).filter(Boolean) : value;
    if (!Array.isArray(list) || !list.length || !list.every((name) => typeof name === "string" && name)) throw refuse(target, `${key} is ${shown(value)}; expected a list of names such as ["C1","C2"]`, hint);
    return list;
  };
  const side = (target, key, value, hint) => {
    const found = SIDES[String(value).toLowerCase()];
    if (!found) throw refuse(target, `${key} is ${shown(value)}; expected N, S, E or W (or top, bottom, right, left)`, hint);
    return found;
  };
  const number = (target, key, value, hint) => {
    if (typeof value !== "number" || !Number.isFinite(value)) throw refuse(target, `${key} is ${shown(value)}; expected a number`, hint);
    return value;
  };
  const point = (target, key, value, hint) => {
    if (!Array.isArray(value) || value.length !== 2 || !value.every((n) => typeof n === "number" && Number.isFinite(n))) throw refuse(target, `${key} is ${shown(value)}; expected [x, y] in mm`, hint);
    return value;
  };
  const glob = (pattern) => {
    const test = new RegExp("^" + pattern.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*") + "$");
    return (name) => test.test(name) || test.test(name.replace(/^.*\//, ""));
  };
  const expand = (target, patterns, hint) => {
    const rows = [...k.find({ kind: "net", fields: ["net", "class"], limit: 1000000 })].map((row) => row.net);
    const found = new Set();
    for (const pattern of patterns) {
      const ok = glob(pattern);
      const hits = rows.filter(ok);
      if (!hits.length) throw refuse(target, `no net matches ${JSON.stringify(pattern)}; nets include ${rows.slice(0, 8).join(", ")}`, hint);
      for (const hit of hits) found.add(hit);
    }
    return [...found];
  };
  const sum = (values) => values.reduce((total, n) => total + n, 0);

  const measure = (deps) => {
    const state = deps.copperState();
    const errors = {};
    for (const row of state.rules) {
      if (row.severity === "error" && row.rule !== "unconnected_items") errors[row.rule] = (errors[row.rule] ?? 0) + row.count;
    }
    return { state, opens: sum(Object.values(state.nets)), errors, total: sum(Object.values(errors)), complete: state.complete };
  };
  const added = (before, after) => Object.fromEntries(Object.entries(after.errors).filter(([rule, n]) => n > (before.errors[rule] ?? 0)).map(([rule, n]) => [rule, n - (before.errors[rule] ?? 0)]));
  const score = (state) => state.opens * 1000 + state.total;

  const guarded = (deps, may, body) => {
    const before = measure(deps);
    let verdict;
    const tried = k.attempt(() => {
      const value = body(before);
      const after = measure(deps);
      const fresh = added(before, after);
      const opened = Math.max(0, after.opens - before.opens);
      if (Object.keys(fresh).length || (!may.opens && opened)) {
        verdict = { rolled_back: true, new_errors: Object.keys(fresh).length ? fresh : undefined, opens_added: opened || undefined };
        return false;
      }
      verdict = { value, before, after, verified: before.complete && after.complete };
      return true;
    });
    if (tried.error) throw tried.error;
    return verdict;
  };

  const finish = (verdict, name) => {
    if (verdict.rolled_back) return { applied: false, ...verdict, hint: `${name} was rolled back: it would add DRC errors. Nothing changed.` };
    const { value, before, after, verified } = verdict;
    const reply = { ...value };
    if (after.opens !== before.opens) reply.opens = after.opens;
    if (!verified) reply.unchecked = "the DRC could not be read completely, so new errors were not ruled out";
    return reply;
  };

  const unroute = (refs) => {
    const ids = [...k.find({ kind: "part", ref: refs, fields: ["id"], limit: 1000 })].map((row) => row.id);
    if (!ids.length) return 0;
    const done = k.attempt(() => k.apply("board.unroute_selected", { ids }).diff?.removed?.length ?? 0);
    return done.ok ? done.value : 0;
  };

  const PLACE_HINT = 'kelvin.layout.place_group({parts: ["C1", "C2"], edge: "S"})';
  const place_group = (given, deps) => {
    const target = "kelvin.layout.place_group";
    const o = options(target, given, ["parts", "edge", "anchor", "side", "at", "spacing_mm", "align", "rotate", "order", "unroute"], PLACE_HINT);
    const args = { parts: names(target, "parts", o.parts, PLACE_HINT) };
    if (o.edge !== undefined) args.edge = side(target, "edge", o.edge, PLACE_HINT);
    if (o.anchor !== undefined) args.anchor = String(o.anchor);
    if (o.side !== undefined) args.side = side(target, "side", o.side, PLACE_HINT);
    if (o.at !== undefined) args.at_mm = point(target, "at", o.at, PLACE_HINT);
    for (const key of ["spacing_mm", "rotate"]) if (o[key] !== undefined) args[key] = number(target, key, o[key], PLACE_HINT);
    for (const [key, allowed] of [["align", ["start", "center", "end"]], ["order", ["ratsnest", "given"]]]) {
      if (o[key] === undefined) continue;
      if (!allowed.includes(o[key])) throw refuse(target, `${key} is ${shown(o[key])}; expected ${allowed.join(" or ")}`, PLACE_HINT);
      args[key] = o[key];
    }
    if (o.unroute !== undefined && typeof o.unroute !== "boolean") throw refuse(target, `unroute is ${shown(o.unroute)}; expected true or false`, PLACE_HINT);
    return finish(guarded(deps, { opens: true }, () => {
      const unrouted = o.unroute === false ? 0 : unroute(args.parts);
      const placed = k.apply("board.place_group", args).output[0];
      return unrouted ? { ...placed, unrouted } : placed;
    }), target);
  };

  const fanout = (refs) => {
    const made = [];
    const left = [];
    for (const ref of refs) {
      const pads = [...k.find({ kind: "pad", ref, fields: ["pad", "net", "x", "y", "w", "h", "layers"], limit: 8 })];
      const ground = pads.find((pad) => /GND|VSS|VEE|EARTH|GROUND/i.test(pad.net ?? ""));
      const other = pads.find((pad) => pad !== ground);
      if (!ground || !other) continue;
      const along = Math.abs(ground.x - other.x) >= Math.abs(ground.y - other.y);
      const sign = (along ? ground.x - other.x : ground.y - other.y) >= 0 ? 1 : -1;
      const reach = (along ? ground.w : ground.h) / 2 + 0.6;
      const beside = (along ? ground.h : ground.w) / 2 + 0.6;
      const spots = [[sign * reach, 0], [0, beside], [0, -beside], [sign * (reach + 0.4), 0], [0, beside + 0.4], [0, -beside - 0.4]].map(([ahead, aside]) => (along ? [ground.x + ahead, ground.y + aside] : [ground.x + aside, ground.y + ahead]));
      const layer = String(ground.layers).split(" ")[0];
      let done;
      let at;
      for (at of spots) {
        done = k.attempt(() => {
          k.apply("board.add_via", { at: at.map(mm), net: ground.net });
          k.apply("board.add_track", { layer, start: [mm(ground.x), mm(ground.y)], end: at.map(mm) });
          return true;
        });
        if (done.ok) break;
      }
      (done.ok ? made : left).push(done.ok ? { cap: ref, at_mm: at } : { cap: ref, why: String(done.error?.cause ?? "a via does not fit beside the ground pad") });
    }
    return { made, left };
  };

  const DECOUPLE_HINT = 'kelvin.layout.decouple({ic: "U1", caps: ["C1", "C2"], max_dist_mm: 2.5})';
  const decouple = (given, deps) => {
    const target = "kelvin.layout.decouple";
    const o = options(target, given, ["ic", "caps", "max_dist_mm", "via_fanout", "unroute"], DECOUPLE_HINT);
    if (typeof o.ic !== "string" || !o.ic) throw refuse(target, `ic is ${shown(o.ic)}; expected a reference such as "U1"`, DECOUPLE_HINT);
    const args = { ic: o.ic, caps: names(target, "caps", o.caps, DECOUPLE_HINT) };
    if (o.max_dist_mm !== undefined) args.max_dist_mm = number(target, "max_dist_mm", o.max_dist_mm, DECOUPLE_HINT);
    for (const key of ["via_fanout", "unroute"]) if (o[key] !== undefined && typeof o[key] !== "boolean") throw refuse(target, `${key} is ${shown(o[key])}; expected true or false`, DECOUPLE_HINT);
    return finish(guarded(deps, { opens: true }, () => {
      const stood = new Map(o.unroute === false ? [] : args.caps.map((ref) => [ref, [...padRows([ref])]]));
      const placed = k.apply("board.decouple", args).output[0];
      const moved = placed.placed.map((row) => row.ref);
      const routed = moved.length && stood.size ? follow(moved, moved.flatMap((ref) => stood.get(ref) ?? [])) : undefined;
      const reply = routed ? { ...placed, ...routed } : placed;
      if (o.via_fanout !== true) return reply;
      const vias = fanout(args.caps);
      return { ...reply, vias: vias.made, ...(vias.left.length ? { vias_left: vias.left } : {}) };
    }), target);
  };

  const ARRANGE_HINT = 'kelvin.layout.arrange() or {parts: ["U1", "C1"]}, {parts: "all", fixed: ["U1"], areas: [{parts: ["U2", "C2"], box: [x1, y1, x2, y2]}], together: [["U2", "C2"]], nets: {CLK: 3}}, {parts: "all", tries: 6}';
  const MOST_TRIES = 20;
  const PLACED_AT_ONCE = 4;
  const arrangeRules = (target, o) => {
    const rules = {};
    const lists = (key) => {
      if (!Array.isArray(o[key])) throw refuse(target, `${key} is ${shown(o[key])}; expected a list`, ARRANGE_HINT);
      return o[key];
    };
    if (o.areas !== undefined) rules.areas = lists("areas").map((area) => {
      const { parts, box } = options(target, area, ["parts", "box"], ARRANGE_HINT);
      if (!Array.isArray(box) || box.length !== 4 || !box.every(Number.isFinite)) throw refuse(target, `box is ${shown(box)}; expected [x1, y1, x2, y2] in mm`, ARRANGE_HINT);
      return { refs: names(target, "parts", parts, ARRANGE_HINT), box };
    });
    if (o.together !== undefined) rules.together = lists("together").map((group) => names(target, "together", group, ARRANGE_HINT));
    if (o.nets !== undefined) {
      if (!isObject(o.nets)) throw refuse(target, `nets is ${shown(o.nets)}; expected {CLK: 3}`, ARRANGE_HINT);
      rules.nets = o.nets;
    }
    return Object.keys(rules).length ? { rules } : {};
  };
  const arrange = (given = {}, rewire = true) => {
    const target = "kelvin.layout.arrange";
    if (!isObject(given) || ["tries", "from", "route_seconds", "max_seconds"].every((key) => given[key] === undefined)) return arrangeOnce(given, rewire);
    const { tries = 1, from = 0, max_seconds = 100, route_seconds = Math.min(40, Math.max(5, Math.floor(max_seconds / (tries + 1)))), ...o } = given;
    for (const [key, value, least, most] of [["tries", tries, 1, MOST_TRIES], ["from", from, 0, 99], ["max_seconds", max_seconds, 1, 86400], ["route_seconds", route_seconds, 1, 86400]]) {
      if (!Number.isInteger(value) || value < least || value > most) throw refuse(target, `${key} is ${shown(value)}; expected a whole number from ${least} to ${most}`, ARRANGE_HINT);
    }
    if (from + tries > 100) throw refuse(target, `from ${from} and tries ${tries} go past the last try, 99`, ARRANGE_HINT);
    const began = Date.now();
    const route = (attempt, place) => {
      let row;
      const trial = k.attempt(() => {
        const done = place();
        const routed = autoroute({ max_seconds: route_seconds, check: "fast" });
        row = { attempt, open: routed.board_opens ?? 0, no_room: done?.no_room?.length ?? 0, vias: routed.vias ?? 0, ...(done ? { wire_mm: done.wire_mm[1], crossings: done.crossings[1] } : {}) };
        return false;
      });
      if (trial.error) throw trial.error;
      return row;
    };
    const tried = from ? [route("now", () => undefined)] : [];
    const longest = [0, route_seconds * 1000];
    const kind = (attempt) => Number(attempt % PLACED_AT_ONCE !== 0);
    let next = from;
    while (next < from + tries && (next === from || Date.now() - began + longest[kind(next)] < max_seconds * 1000)) {
      const start = Date.now();
      const attempt = next;
      tried.push(route(attempt, () => arrangeOnce(o, rewire, attempt)));
      const group = attempt === from ? 0 : kind(attempt);
      longest[group] = Math.max(longest[group], Date.now() - start);
      next += 1;
    }
    const [best] = [...tried].sort((a, b) => a.no_room - b.no_room || a.open - b.open || a.vias - b.vias);
    const more = next < from + tries ? { stopped: "max_seconds", continue: `the same call with from: ${next}, tries: ${from + tries - next}; the placement that is there now takes part` } : {};
    return { ...(best.attempt === "now" ? { placed: 0 } : arrangeOnce(o, rewire, best.attempt)), chosen: best.attempt, tried, ...more };
  };
  const arrangeOnce = (given, rewire, attempt) => {
    const target = "kelvin.layout.arrange";
    const o = options(target, given, ["parts", "gap_mm", "fixed", "areas", "together", "nets"], ARRANGE_HINT);
    const args = { ...arrangeRules(target, o), ...(attempt === undefined ? {} : { attempt }) };
    const fixed = o.fixed === undefined ? [] : names(target, "fixed", o.fixed, ARRANGE_HINT);
    if (fixed.length && o.parts === undefined) throw refuse(target, 'fixed needs parts: name the parts to place, or "all"', ARRANGE_HINT);
    if (o.gap_mm !== undefined) args.gap = mm(number(target, "gap_mm", o.gap_mm, ARRANGE_HINT));
    if (o.parts === "all") {
      const wired = new Set([...k.find({ kind: "pad", fields: ["ref", "net"], limit: 1000000 })].filter((pad) => pad.net).map((pad) => pad.ref));
      args.refs = [...k.find({ kind: "part", fields: ["ref", "locked"], limit: 1000000 })].filter((part) => !part.locked && wired.has(part.ref)).map((part) => part.ref);
    }
    else if (o.parts !== undefined) args.refs = names(target, "parts", o.parts, ARRANGE_HINT);
    if (fixed.length) args.refs = args.refs.filter((ref) => !fixed.includes(ref));
    const spot = () => new Map([...k.find({ kind: "part", fields: ["ref", "x", "y", "angle"], limit: 1000000 })].map((part) => [part.ref, `${part.x},${part.y},${part.angle}`]));
    const before = spot();
    const some = o.parts !== undefined && o.parts !== "all";
    const seats = some ? [...padRows(args.refs)] : [];
    const done = k.apply("board.arrange", args).output[0];
    const moved = [...spot()].filter(([ref, at]) => before.get(ref) !== at).map(([ref]) => ref);
    if (!moved.length) return done;
    if (some) return { ...done, ...(rewire ? follow(moved, seats.filter((pad) => moved.includes(pad.ref))) : {}) };
    const ids = copperOf([...new Set([...k.find({ kind: "pad", ref: moved, fields: ["net"], limit: 1000000 })].map((pad) => pad.net).filter(Boolean))]);
    if (ids.length) k.apply("item.delete", { ids });
    k.attempt(() => k.apply("board.tidy_silkscreen", { refs: moved, rotate: true, apply: true }));
    return { ...done, ...(ids.length ? { unrouted: ids.length, next: "route all" } : {}) };
  };

  const copperOf = (nets) => {
    const wanted = nets && new Set(nets);
    const rows = ["track", "via"].flatMap((kind) => [...k.find({ kind, fields: ["id", "net"], limit: 1000000 })]);
    return rows.filter((row) => !wanted || wanted.has(row.net)).map((row) => row.id);
  };

  const PLANE_FIRST_MOST = 150;
  const REROUTE_HINT = 'kelvin.board.reroute({nets: ["VM", "OUT*"]}) or {parts: ["R5"]}, {classes: ["Power"]}, {box: [x1, y1, x2, y2]}, {all: true}';
  const autoroute = (args, widths) => {
    const given = (args.intent_overrides ?? []).map((row) => [row.net, row]);
    const laid = widths ?? (args.continue_id ? {} : widthsOf());
    const rows = new Map([...Object.entries(laid).map(([net, width_mm]) => [net, { net, width_mm }]), ...given]);
    const run = () => k.apply("board.autoroute", rows.size ? { ...args, intent_overrides: [...rows.values()] } : args).output[0] ?? {};
    try {
      const done = run();
      return done.connections !== 0 ? done : { connections: 0, routed: 0, failed: [], board_opens: done.board_opens, ...(done.skipped?.length ? { skipped: done.skipped } : {}), note: done.board_opens ? "nothing is open on these nets" : "every connection is already routed" };
    } catch (error) {
      const asked = /possible high-voltage nets: ([^;\n]+)/.exec(error.cause ?? "")?.[1].split(", ");
      if (!asked) throw error;
      for (const net of asked) rows.set(net, { ...rows.get(net), net, soft: true });
      const done = run();
      const rules = k.query("drc_rules", {}).text ?? "";
      const open = asked.filter((net) => !rules.includes(`'${net}'`));
      return !open.length ? done : { ...done, high_voltage: `${open.join(", ")} kept only the spacing of the project's rules; kelvin.spacing sets a larger one` };
    }
  };
  const OTHER_END = { "+": "-", "-": "+", P: "N", N: "P", p: "n", n: "p" };
  const paired = (net, netNames) => {
    const [, base, end, tail] = /^(.*)([+\-PNpn])([\d_]*)$/.exec(net) ?? [];
    return end !== undefined && netNames.has(base + OTHER_END[end] + tail);
  };
  const widthsOf = (names_) => {
    const wanted = names_ && new Set(names_);
    const laid = new Map();
    for (const { net, width, x1, y1, x2, y2 } of k.find({ kind: "track", fields: ["net", "width", "x1", "y1", "x2", "y2"], limit: 1000000 })) {
      if (!net || wanted && !wanted.has(net)) continue;
      const lengths = laid.get(net) ?? laid.set(net, new Map()).get(net);
      lengths.set(width, (lengths.get(width) ?? 0) + Math.hypot(x2 - x1, y2 - y1));
    }
    const classes = new Map(k.rules().classes.map((one) => [one.name, one]));
    const nets = [...k.find({ kind: "net", fields: ["net", "class"], limit: 1000000 })];
    const netNames = new Set(nets.map((row) => row.net));
    const usual = new Map(nets.map((row) => {
      const sizes = String(row.class).split(",").map((name) => classes.get(name));
      if (paired(row.net, netNames) && sizes.some((one) => one?.name !== "Default" && one?.diff_width_mm > 0)) return [row.net, Infinity];
      return [row.net, sizes.find((one) => one?.track_mm > 0)?.track_mm];
    }));
    const wide = [...laid].map(([net, lengths]) => [net, [...lengths].sort((a, b) => b[1] - a[1])[0][0]]);
    if (!wanted) {
      const habits = new Map();
      const classOf = new Map(nets.map((row) => [row.net, row.class]));
      for (const [net, width] of wide) (habits.get(classOf.get(net)) ?? habits.set(classOf.get(net), []).get(classOf.get(net))).push(width);
      for (const row of nets) {
        const widths = laid.has(row.net) ? [] : habits.get(row.class) ?? [];
        const width = Math.min(...widths);
        if (widths.length >= 3 && widths.filter((one) => one === width).length >= widths.length * 0.8) wide.push([row.net, width]);
      }
    }
    return Object.fromEntries(wide.filter(([net, width]) => width > (usual.get(net) ?? Infinity)));
  };
  const sidesOf = (names_) => {
    const wanted = names_ && new Set(names_);
    const on = new Map();
    for (const { net, layer } of k.find({ kind: "track", fields: ["net", "layer"], limit: 1000000 })) if (net && (!wanted || wanted.has(net))) on.set(net, on.has(net) && on.get(net) !== layer ? null : layer);
    return new Map([...on].filter(([, layer]) => layer));
  };
  const failedRow = (row) => Object.fromEntries([["net", row.net], ["from", row.from], ["to", row.to], ["kind", row.kind ?? "open"], ["why", row.why], ["blocker", row.blocker], ["fix", row.fix]].filter(([, value]) => value != null));
  const named = (row) => ({
    net: row.net, from: row.from_name, to: row.to_name, kind: row.kind, why: row.reason, blocker: row.blocker, fix: row.fix,
    ends: [row.at, row.to].map((at) => at.map((nm) => nm / 1e6)),
  });
  const planesLeftOut = (planned) => {
    const copper = k.layers().layers.filter((layer) => layer.copper && !layer.power).map((layer) => layer.name);
    const points = (k.board.outline().polygons ?? []).flatMap((polygon) => polygon.outline ?? []);
    const span = (all) => Math.max(...all) - Math.min(...all);
    const half = points.length ? span(points.map((p) => p[0] / 1e6)) * span(points.map((p) => p[1] / 1e6)) / 2 : 0;
    const zones = [...k.find({ kind: "zone", fields: ["net", "layers", "keepout", "teardrop", "area_mm2"], limit: 1000 })].filter((zone) => zone.net && !zone.keepout && !zone.teardrop);
    const tracks = [...k.find({ kind: "track", fields: ["net", "layer"], limit: 1000000 })];
    const left = copper.filter((layer) => {
      if (layer === "F.Cu" || layer === "B.Cu") return false;
      const here = zones.filter((zone) => String(zone.layers).split(" ").includes(layer));
      const later = planned?.layers.includes(layer);
      const covered = later || half > 0 && here.some((zone) => zone.area_mm2 >= half);
      const poured = new Set([...here.map((zone) => zone.net), ...(later ? [planned.net] : [])]);
      return covered && !tracks.some((track) => track.layer === layer && !poured.has(track.net));
    });
    if (!left.length) return {};
    const note = `tracks were kept off ${left.join(", ")}, which pours cover as planes; board.autoroute with layers: ${JSON.stringify(copper)} can use ${left.length > 1 ? "them" : "it"}`;
    return { layers: copper.filter((layer) => !left.includes(layer)), note };
  };
  const reroute_nets = (names_, seconds, region, widths = {}, sides = new Map(), layers) => {
    const args = { retry: true, max_seconds: Math.max(1, Math.round(seconds)), ...(layers ? { layers } : {}) };
    if (region?.items) Object.assign(args, region);
    else if (region) args.region_mm = region;
    else if (names_) args.nets = names_;
    const kept = (names_ ?? [...sides.keys()]).filter((net) => sides.has(net)).map((net) => ({ net, layers: [sides.get(net)], ...(widths[net] ? { width_mm: widths[net] } : {}) }));
    let done = autoroute(kept.length ? { ...args, intent_overrides: kept } : args, widths);
    if (kept.length && done.failed?.length) {
      const more = autoroute(args, widths);
      done = { ...more, routed: (done.routed ?? 0) + (more.routed ?? 0), vias: (done.vias ?? 0) + (more.vias ?? 0) };
    }
    return { routed: done.routed ?? 0, vias: done.vias ?? 0, failed: (done.failed ?? []).map(named), opens: done.board_opens, high_voltage: done.high_voltage };
  };

  const pourNets = () => {
    const zones = [...k.find({ kind: "zone", fields: ["id", "net", "layers", "keepout", "teardrop"], limit: 1000 })].filter((zone) => zone.net && !zone.keepout && !zone.teardrop);
    const byNet = new Map();
    for (const zone of zones) byNet.set(zone.net, [...new Set([...(byNet.get(zone.net) ?? []), ...String(zone.layers).split(" ")])]);
    return [...byNet].map(([net, layers]) => ({ net, layers }));
  };

  const FINISH = "kelvin.converge({budget_s: 300}) nudges parts out of the way, or lays all unlocked copper again when that closes more";
  const suspended = (body) => {
    const zones = [...k.find({ kind: "zone", fields: ["id", "net", "keepout", "teardrop"], limit: 1000 })].filter((zone) => zone.net && !zone.keepout && !zone.teardrop);
    const items = zones.map((zone) => k.query("item", { document: "board", id: zone.id }));
    if (zones.length) k.apply("item.delete", { ids: zones.map((zone) => zone.id) });
    const value = body();
    if (items.length) k.apply(items.map(({ document, text }) => ({ command: "item.add", args: { document, text } })));
    if (zones.length) k.apply("zone.fill", {});
    return { value, again: [...new Set(zones.map((zone) => zone.net))] };
  };

  const fanout_net = (net) => {
    const done = k.attempt(() => k.apply("board.fanout", { nets: [net], preview: false }).output[0]);
    return done.ok ? done.value.added_count : 0;
  };

  const plane_vias = (net, layers) => {
    const held = pourNets().find((pour) => pour.net === net)?.layers ?? [];
    const outline = k.board.outline().polygons?.[0]?.outline;
    const temporary = (outline ? layers.filter((layer) => !held.includes(layer)) : [])
      .map((layer) => k.apply("board.add_zone", { net, layer, points: outline }).diff.added.find((item) => item.id).id);
    k.apply("zone.fill", {});
    const vias = fanout_net(net);
    if (temporary.length) k.apply("item.delete", { ids: temporary });
    return vias;
  };

  const join_plane = (net, layers) => {
    const vias = fanout_net(net);
    const apart = () => k.board.opens({ nets: [net], limit: 100 }).edges.length;
    let open = apart();
    for (const aside of [false, true]) {
      if (!open) break;
      k.attempt(() => {
        const route = () => reroute_nets([net], 20, undefined, {}, new Map(), layers);
        if (aside) suspended(route);
        else {
          route();
          k.apply("zone.fill", {});
        }
        const left = apart();
        if (left >= open) return false;
        open = left;
        return true;
      });
    }
    return { vias, open };
  };

  const solidify = (deps) => {
    const zones = new Set([...k.find({ kind: "zone", fields: ["id"], limit: 1000 })].map((zone) => zone.id));
    const rows = deps.copperState().rules.filter((row) => row.rule === "starved_thermal").flatMap((row) => row.violations);
    const pads = [...new Set(rows.flatMap((row) => row.uuids ?? []).filter((id) => !zones.has(id)))];
    if (!pads.length) return [];
    k.apply("board.set_pad_properties", { selection: pads, zone_connection: "solid" });
    k.apply("zone.fill", {});
    return [...new Set(rows.map((row) => String(row.items).split(", ").pop()))];
  };

  const resolve = (target, o) => {
    const given = ["nets", "parts", "classes", "box", "all"].filter((key) => o[key] !== undefined && o[key] !== false);
    if (given.length !== 1 && !(o.class && !given.length)) throw refuse(target, `give exactly one of nets, parts, classes, box and all; got ${given.join(", ") || "none"}`, REROUTE_HINT);
    if (o.nets !== undefined) return { names: expand(target, names(target, "nets", o.nets, REROUTE_HINT), REROUTE_HINT), what: "nets" };
    if (o.parts !== undefined) {
      const poured = new Set(pourNets().map((row) => row.net));
      const pads = padRows(names(target, "parts", o.parts, REROUTE_HINT));
      const copper = ["track", "via"].flatMap((kind) => [...k.find({ kind, fields: kind === "via" ? ["net", "x", "y", "size"] : ["net", "layer", "x1", "y1", "x2", "y2", "width"], limit: 1000000 })]);
      const under = copper.filter((row) => pads.some((pad) => row.net !== pad.net && (!row.layer || pad.layers.split(" ").includes(row.layer)) && passes(pad, row, 0.2 + (row.width ?? row.size) / 2))).map((row) => row.net);
      const all = [...new Set([...pads.map((pad) => pad.net), ...under].filter(Boolean))];
      return { names: all.filter((net) => !poured.has(net)), joined: all, what: "parts" };
    }
    if (o.classes !== undefined) {
      const wanted = names(target, "classes", o.classes, REROUTE_HINT);
      const rows = [...k.find({ kind: "net", fields: ["net", "class"], limit: 1000000 })];
      const held = (row) => String(row.class).split(",").some((name) => wanted.includes(name));
      return { names: rows.filter(held).map((row) => row.net), what: "classes" };
    }
    if (o.box !== undefined) {
      if (!Array.isArray(o.box) || o.box.length !== 4 || !o.box.every((n) => typeof n === "number")) throw refuse(target, `box is ${shown(o.box)}; expected [x1, y1, x2, y2] in mm`, REROUTE_HINT);
      const nets = new Set(["track", "via"].flatMap((kind) => [...k.find({ kind, box: o.box, fields: ["net"], limit: 1000000 })].map((row) => row.net)));
      return { names: [...nets], what: "box", box: o.box };
    }
    if (o.all === true) return { names: null, what: "all" };
    return { names: expand(target, (o.class.nets ?? []).map(String), REROUTE_HINT), what: "class" };
  };

  const reroute = (given, deps) => {
    const target = "kelvin.board.reroute";
    const o = options(target, given, ["nets", "parts", "classes", "box", "all", "class", "width_mm", "suspend_zones", "refill", "fix_thermals", "max_seconds"], REROUTE_HINT);
    for (const key of ["suspend_zones", "refill", "fix_thermals", "all"]) if (o[key] !== undefined && typeof o[key] !== "boolean") throw refuse(target, `${key} is ${shown(o[key])}; expected true or false`, REROUTE_HINT);
    if (o.class !== undefined && (!isObject(o.class) || typeof o.class.name !== "string")) throw refuse(target, `class is ${shown(o.class)}; expected {name, track_mm, clearance_mm, via_mm, via_drill_mm, nets: [patterns]}`, REROUTE_HINT);
    const seconds = o.max_seconds === undefined ? 60 : number(target, "max_seconds", o.max_seconds, REROUTE_HINT);
    const picked = resolve(target, o);
    const spared = planesLeftOut();
    const done = guarded(deps, { opens: false }, (before) => {
      if (o.class) {
        const { nets: _, name, ...sizes } = o.class;
        k.setup({ net_classes: { classes: [{ name, ...sizes }], patterns: picked.names.map((pattern) => ({ pattern, netclass: name })) } });
      }
      const width = o.width_mm === undefined ? undefined : number(target, "width_mm", o.width_mm, REROUTE_HINT);
      const widths = width ? Object.fromEntries((picked.names ?? expand(target, ["*"], REROUTE_HINT)).map((net) => [net, width])) : o.class ? {} : widthsOf(picked.names);
      const sides = sidesOf(picked.names);
      const ids = copperOf(picked.names);
      if (ids.length) k.apply("item.delete", { ids });
      const pours = pourNets();
      const quiet = o.suspend_zones !== false && pours.length > 0;
      const whole = (planes) => {
        const vias = planes.reduce((sum, plane) => sum + plane_vias(plane.net, plane.layers), 0);
        const names = planes.length
          ? (picked.names ?? Object.keys(k.board.opens({ limit: 0 }).nets)).filter((net) => !planes.some((plane) => plane.net === net))
          : picked.names;
        const route = () => names && !names.length ? { routed: 0, vias: 0, failed: [] } : reroute_nets(names, seconds, picked.box, widths, sides, spared.layers);
        const done = quiet ? suspended(route) : { value: route(), again: [] };
        for (const plane of planes) join_plane(plane.net, spared.layers);
        return { routed: { ...done.value, vias: done.value.vias + vias }, again: done.again };
      };
      const planes = quiet && !picked.box && k.board.opens({ limit: 0 }).total <= PLANE_FIRST_MOST ? pours.filter((pour) => !picked.names || picked.names.includes(pour.net)) : [];
      let kept;
      if (planes.length) k.attempt(() => {
        const done = whole(planes);
        if (k.board.opens({ limit: 0 }).total) return false;
        kept = done;
        return true;
      });
      const { routed, again } = kept ?? whole([]);
      if (o.refill !== false && !quiet) k.apply("zone.fill", {});
      const cut = picked.joined ? Object.keys(k.board.opens({ limit: 0 }).nets).filter((net) => picked.joined.includes(net)) : [];
      if (cut.length) {
        const more = reroute_nets(cut, 20, undefined, widths, sides, spared.layers);
        routed.vias += more.vias;
        routed.failed = [...routed.failed, ...more.failed];
        k.apply("zone.fill", {});
      }
      const reply = { ripped: ids.length, routed: routed.routed, vias: routed.vias };
      if (again.length) reply.refilled = again;
      if (Object.keys(widths).length) reply.widths_mm = widths;
      if (routed.high_voltage) reply.high_voltage = routed.high_voltage;
      if (routed.failed.length) {
        reply.failed = routed.failed.slice(0, 8).map(failedRow);
        reply.finish = FINISH;
      }
      if (routed.failed.length && spared.note) reply.planes_left_out = spared.note;
      if (o.fix_thermals !== false && pours.length) {
        const solid = solidify(deps);
        if (solid.length) reply.solid_pads = solid;
      }
      reply.opens_before = before.opens;
      return reply;
    });
    return finish(done.rolled_back && spared.note ? { ...done, planes_left_out: spared.note } : done, target);
  };

  const SPACING_HINT = 'kelvin.rules([{name: "isolation", between: [["GND", "+5V"], ["HV*", "MOTOR"]], mm: 6.4}, {name: "mains to the rest", between: ["MAINS_*", "!MAINS_*"], mm: 6}, {name: "mains", nets: ["MAINS_*"], vias: false, layers: ["F.Cu", "B.Cu"], edge_mm: 5, width_mm: 1.5}])';
  const SPACING_RULE = /^\(rule "[^"]*"\n  \(constraint [^\n]*\)\n  \(condition "[^"\n]*"\)\)/;
  const NET_RULES = {
    width_mm: "track_width", via_mm: "via_diameter", drill_mm: "hole_size", edge_mm: "edge_clearance", length_mm: "length",
    vias: "via_count", layers: "disallow",
  };
  const netGroup = (target, key, value) => {
    const list = names(target, key, [].concat(value), SPACING_HINT);
    const [not, yes] = [list.filter((one) => one.startsWith("!")).map((one) => one.slice(1)), list.filter((one) => !one.startsWith("!"))];
    const out = not.map(glob);
    const nets = (yes.length ? expand(target, yes, SPACING_HINT) : [...k.find({ kind: "net", fields: ["net"], limit: 1000000 })].map((row) => row.net)).filter((net) => !out.some((has) => has(net)));
    const forms = (patterns) => [...new Set(patterns.flatMap((one) => (!one.includes("*") ? expand(target, [one], SPACING_HINT) : one.includes("/") || one.startsWith("*") ? [one] : [one, `*/${one}`])))].map((one) => one.replace(/'/g, "\\'"));
    const test = (item) => [
      ...(yes.length ? [`(${forms(yes).map((one) => `${item}.NetName == '${one}'`).join(" || ")})`] : []),
      ...forms(not).map((one) => `${item}.NetName != '${one}'`),
    ].join(" && ");
    return { list: [...list].sort().join(), nets, test };
  };
  const few = (nets) => (nets.length > 6 ? `${nets.slice(0, 5).join(", ")} and ${nets.length - 5} more` : nets.join(", "));
  const probe = (name, lay) => {
    let hits = [];
    k.attempt(() => {
      lay((net, y, wide, layer = "F.Cu") => {
        const { added } = k.apply("board.add_track", { layer, start: [k.mm(1000), k.mm(y)], end: [k.mm(1002), k.mm(y)], width: k.mm(wide) }).diff;
        k.apply("board_item.set_track_via_properties", { selection: added.map(({ id }) => id), net });
      });
      hits = k.drc.local({ box: [900, 900, 1100, 1100] }).rules.flatMap((row) => row.violations).filter((one) => one.detail.includes(`'${name}'`));
      return false;
    });
    return hits.length > 0;
  };
  const UNTESTED = "a trial track did not trip this rule; another rule of the project may be stricter";
  const tried = ({ name, kind, size, creepage, other, sides: [a, b] }, rivals) => {
    const from = a.nets[0];
    const others = (b?.nets ?? []).filter((net) => net !== from);
    const claimed = rivals.filter((one) => one.name !== name).flatMap(({ sides: [c, d] }) => (d.nets.length < c.nets.length ? d : c).nets);
    const to = others.find((net) => !claimed.includes(net)) ?? others[0];
    if (creepage || !from || (b && !to)) return {};
    if (kind === "layers") return probe(name, (lay) => lay(from, 1000, 4, other[0])) ? { tested: `a trial track on ${other[0]} is reported` } : { untested: UNTESTED };
    if (kind === "vias" && size === 0) {
      const via = (lay) => {
        const { added } = k.apply("board.add_via", { at: [k.mm(1000), k.mm(1000)], allow_drc_violations: true }).diff;
        k.apply("board_item.set_track_via_properties", { selection: added.map(({ id }) => id), net: from });
      };
      return probe(name, via) ? { tested: "a trial via is reported" } : { untested: UNTESTED };
    }
    const width = kind === "width_mm";
    if (!width && kind !== "mm" || !(size > 0)) return {};
    const caught = (step) => probe(name, (lay) => {
      lay(from, 1000, width ? size + step : 4);
      if (b) lay(to, 1000 + 4 + size + step, 4);
    });
    const [under, over] = [Math.round(size * 1000 - 10) / 1000, Math.round(size * 1000 + 10) / 1000];
    return caught(-0.01) && !caught(0.01) ? { tested: `a trial track ${width ? "" : "at "}${under} mm is reported, one ${width ? "of" : "at"} ${over} mm is not` } : { untested: UNTESTED };
  };
  const within = (inner, outer) => inner.every((net) => outer.includes(net));
  const exceptionOf = (one, wide) => {
    const [[a, b], [c, d]] = [one, wide].map((rule) => rule.sides.map((side) => side.nets));
    return within(a, c) && within(b, d) || within(a, d) && within(b, c);
  };
  const strictestLast = (rules) => {
    const order = [];
    for (const rule of [...rules].sort((one, two) => one.kind === "mm" && two.kind === "mm" ? one.size - two.size : 0)) {
      const wider = rule.kind === "mm" ? order.findIndex((held) => held.kind === "mm" && held.size < rule.size && exceptionOf(held, rule)) : -1;
      if (wider < 0) order.push(rule);
      else order.splice(wider, 0, rule);
    }
    return order;
  };
  const spacing = (given, more, keepPours) => {
    const target = "kelvin.rules";
    const { refill = true } = options(target, more, ["refill"], SPACING_HINT);
    let text = k.query("drc_rules", {}).text || "(version 1)\n";
    const taken = (name) => {
      if (/["\\\n]/.test(name)) throw refuse(target, "name takes no quotes, backslashes or line breaks", SPACING_HINT);
      const from = text.indexOf(`(rule "${name}"`);
      const own = from < 0 ? null : SPACING_RULE.exec(text.slice(from));
      if (own) text = `${text.slice(0, from).trimEnd()}\n${text.slice(from + own[0].length)}`;
      if (text.includes(`(rule "${name}"`)) throw refuse(target, `the rules file already has another rule named ${name}`, "give another name, or change the text with drc_rules.set");
      return name;
    };
    const copper = k.layers().layers.filter((layer) => layer.copper).map((layer) => layer.name);
    const limit = (key, value) => {
      const pair = Array.isArray(value);
      const [low, high] = pair ? value : [value];
      if (pair && value.length !== 2) throw refuse(target, `${key} is a least value or [least, most]`, SPACING_HINT);
      for (const one of [low, high]) if (one !== undefined && one !== null && !(number(target, key, one, SPACING_HINT) > 0)) throw refuse(target, "a distance must be above 0", SPACING_HINT);
      return { size: low, limits: [low == null ? "" : ` (min ${low}mm)`, high == null ? "" : ` (max ${high}mm)`].join("") };
    };
    const ofNets = (one, name) => {
      const { nets, name: _, ...asked } = options(target, one, ["name", "nets", ...Object.keys(NET_RULES)], SPACING_HINT);
      const keys = Object.keys(asked).filter((key) => asked[key] !== undefined);
      if (nets === undefined || !keys.length) throw refuse(target, `nets goes with one or more of ${Object.keys(NET_RULES).join(", ")}`, SPACING_HINT);
      const side = netGroup(target, "nets", nets);
      return keys.map((key) => {
        const row = { name: taken(keys.length > 1 ? `${name} ${key.replace(/_mm$/, "")}` : name), kind: key, sides: [side] };
        const value = asked[key];
        if (key === "layers") {
          const allowed = names(target, key, [].concat(value), SPACING_HINT);
          const unknown = allowed.find((layer) => !copper.includes(layer));
          if (unknown) throw refuse(target, `${unknown} is not a copper layer of this board`, `layers lists the copper layers these nets may use: ${copper.join(", ")}`);
          const other = copper.filter((layer) => !allowed.includes(layer));
          if (!other.length) throw refuse(target, "layers names every copper layer, so nothing is forbidden", "leave layers out");
          return { ...row, size: allowed, other, constraint: "disallow track zone graphic", also: ` && (${other.map((layer) => `A.existsOnLayer('${layer}')`).join(" || ")})` };
        }
        if (key === "vias") {
          const most = value === false ? 0 : value;
          if (!Number.isInteger(most) || most < 0) throw refuse(target, "vias is false for none, or the most vias a net may have", SPACING_HINT);
          return { ...row, size: most, constraint: most ? `via_count (max ${most})` : "disallow via" };
        }
        const { size, limits } = limit(key, value);
        return { ...row, size, value, constraint: `${NET_RULES[key]}${limits}` };
      });
    };
    const wanted = strictestLast([].concat(given ?? []).flatMap((one, at) => {
      const name = one?.name ?? `rule ${at + 1}`;
      if (one?.between === undefined) return ofNets(one, name);
      const { between, mm, creepage = false } = options(target, one, ["name", "between", "mm", "creepage"], SPACING_HINT);
      if (!Array.isArray(between) || between.length !== 2) throw refuse(target, `between is ${shown(between)}; expected two nets or two lists of nets`, SPACING_HINT);
      if (!(number(target, "mm", mm, SPACING_HINT) > 0)) throw refuse(target, "a distance must be above 0", SPACING_HINT);
      return [{ name: taken(name), kind: "mm", size: mm, creepage, constraint: `${creepage ? "creepage" : "clearance"} (min ${mm}mm)`, sides: between.map((side) => netGroup(target, "between", side)) }];
    }));
    if (!wanted.length) throw refuse(target, "give one or more rules", SPACING_HINT);
    for (const { name, sides: [a, b] } of wanted) {
      const both = b && a.list !== b.list && a.nets.find((net) => b.nets.includes(net));
      if (both) throw refuse(target, `${both} is on both sides of ${name}`, SPACING_HINT);
    }
    if (refill === false) keepPours();
    const rules = wanted.map(({ name, constraint, also = "", sides }) => `(rule "${name}"\n  (constraint ${constraint})\n  (condition "${sides.map((side, at) => side.test("AB"[at])).join(" && ")}${also}"))\n`);
    k.apply("drc_rules.set", { text: `${text.trimEnd()}\n\n${rules.join("\n")}` });
    const broken = k.drc.local({}).rules.flatMap((row) => row.violations).filter((one) => wanted.some(({ name }) => one.detail.includes(`'${name}'`)));
    const now = wanted.map((rule) => {
      const { name, kind, size, value = size, sides: [a, b] } = rule;
      let least;
      for (const from of b ? a.nets : []) for (const to of a.nets.length * b.nets.length > 400 ? [] : b.nets) {
        if (from === to) continue;
        const found = k.attempt(() => k.measure(from, to));
        if (found.ok && (!least || found.value.gap_mm < least.gap_mm)) least = found.value;
      }
      const violations = broken.filter((one) => one.detail.includes(`'${name}'`)).length;
      const patterns = `${a.list}${b?.list ?? ""}`.includes("*");
      return { name, [kind]: value, ok: !violations, violations, nets: b ? [a.nets, b.nets].map((nets) => few(nets)) : few(a.nets), ...(patterns ? { new_nets: "covered by name" } : {}), ...(least ? { smallest_mm: least.gap_mm, between: `${least.a.text} | ${least.b.text}`, at: least.from } : {}), ...tried(rule, wanted.filter((one) => one.kind === "mm")) };
    });
    if (!broken.length) return { rules: now };
    const reroute = new Set();
    const seats = new Map();
    for (const { items, detail } of broken) {
      const copper = [...items.matchAll(/(?:track|via|arc) ([^\s,]+)/g)].map((hit) => hit[1]);
      for (const net of copper) reroute.add(net);
      const pads = [...items.matchAll(/([^\s,]+)\.[^\s,.]+(?=,|$)/g)].map((hit) => hit[1]);
      const mm = Number(/actual (-?[\d.]+) mm/.exec(detail)?.[1]);
      const pair = pads.sort().join(" and ");
      if (!copper.length && pads.length === 2 && !(seats.get(pair) <= mm)) seats.set(pair, mm);
    }
    const steps = [seats.size && "move the parts that stand on the wrong side", reroute.size && `kelvin.board.reroute({nets: ${JSON.stringify([...reroute])}}) lays that copper again with these spacings and its present widths`].filter(Boolean);
    return {
      rules: now,
      ...(seats.size ? { parts_too_close: [...seats].map(([pair, mm]) => `${pair}: ${mm} mm`) } : {}),
      next: steps.join(", then "),
    };
  };

  const padRows = (refs) => k.find({ kind: "pad", ...(refs ? { ref: refs } : {}), fields: ["pad", "net", "x", "y", "w", "h", "drill", "layers"], limit: 1000000 }).pads;
  const reaches = (pad, x, y, margin) => Math.abs(x - pad.x) <= Math.max(pad.w, pad.h) / 2 + margin && Math.abs(y - pad.y) <= Math.max(pad.w, pad.h) / 2 + margin;
  const passes = (pad, row, margin) => {
    const [x1, y1, x2, y2] = row.x1 === undefined ? [row.x, row.y, row.x, row.y] : [row.x1, row.y1, row.x2, row.y2];
    const steps = Math.max(1, Math.ceil(Math.hypot(x2 - x1, y2 - y1) / 0.1));
    for (let i = 0; i <= steps; i += 1) if (reaches(pad, x1 + (x2 - x1) * i / steps, y1 + (y2 - y1) * i / steps, margin)) return true;
    return false;
  };
  const edgesOf = (nets) => {
    const found = [];
    for (let from = 0; from !== undefined;) {
      const page = k.board.opens({ nets, limit: 100, from });
      found.push(...page.edges);
      from = page.next_from;
    }
    return found;
  };
  const dangling = () => (k.apply("board.cleanup_tracks_and_vias", { dangling_tracks: true, dangling_vias: true, dry_run: true }).output?.[0]?.report ?? []).flatMap((row) => row.items);
  const trim = (stood, failed) => {
    const spared = new Set(failed);
    for (let round = 0; round < 100; round++) {
      const rows = new Map(["track", "via"].flatMap((kind) => [...k.find({ kind, fields: ["id", "net"], limit: 1000000 })]).map((row) => [row.id, row.net]));
      const fresh = dangling().filter((id) => !stood.has(id) && !spared.has(rows.get(id)));
      if (!fresh.length) return;
      k.apply("item.delete", { ids: fresh });
    }
  };

  const follow = (refs, before) => {
    const copper =["track", "via"].flatMap((kind) => [...k.find({ kind, fields: kind === "via" ? ["id", "net", "x", "y", "size", "layers"] : ["id", "net", "layer", "x1", "y1", "x2", "y2", "width"], limit: 1000000 })]);
    if (!copper.length) return undefined;
    const pads = padRows();
    const moved = new Set(padRows(refs).map((pad) => pad.name));
    const ends = (row) => row.x1 === undefined ? [[row.x, row.y]] : [[row.x1, row.y1], [row.x2, row.y2]];
    const same = ([x, y], row) => ends(row).some(([a, b]) => Math.hypot(a - x, b - y) < 0.001);
    const shares = (pad, row) => row.layer ? pad.layers.split(" ").includes(row.layer) : true;
    const byNet = new Map();
    for (const row of copper) byNet.set(row.net, [...(byNet.get(row.net) ?? []), row]);
    const gone = new Set();
    const peel = (point, net) => {
      const queue = [point];
      while (queue.length) {
        const here = queue.pop();
        if (pads.some((pad) => pad.net === net && !moved.has(pad.name) && reaches(pad, ...here, 0))) continue;
        const rows = byNet.get(net).filter((row) => !gone.has(row) && same(here, row));
        if (rows.length !== 1) continue;
        gone.add(rows[0]);
        queue.push(...ends(rows[0]));
      }
    };
    for (const pad of before) {
      const starts = (byNet.get(pad.net) ?? []).filter((row) => shares(pad, row) && ends(row).some((end) => reaches(pad, ...end, 0)));
      for (const row of starts) {
        gone.add(row);
        ends(row).forEach((end) => peel(end, pad.net));
      }
    }
    for (const pad of pads.filter((pad) => moved.has(pad.name))) {
      for (const row of copper) if (!gone.has(row) && row.net !== pad.net && shares(pad, row) && passes(pad, row, 0.2 + (row.width ?? row.size) / 2)) gone.add(row);
    }
    const nets = [...new Set([...before.map((pad) => pad.net), ...padRows(refs).map((pad) => pad.net), ...[...gone].map((row) => row.net)].filter(Boolean))];
    const widths = widthsOf(nets);
    const parted = new Set(nets.length ? edgesOf(nets).filter((edge) => ![edge.source, edge.target].some((end) => moved.has(end.pad))).map((edge) => edge.net) : []);
    const cuts = [...gone].flatMap(ends);
    const mine = (edge) => !parted.has(edge.net) || [edge.source, edge.target].some((end) => moved.has(end.pad) || cuts.some(([x, y]) => Math.hypot(x - end.at_mm[0], y - end.at_mm[1]) < 0.01));
    const route = (names_, seconds) => {
      const whole = names_.filter((net) => !parted.has(net));
      const rest = names_.filter((net) => parted.has(net));
      const left = (nets) => {
        const edges = edgesOf(nets).filter(mine);
        if (!edges.length) return [];
        const zones = new Set(k.find({ kind: "zone", fields: ["id"], limit: 1000000 }).map((zone) => zone.id));
        const items = new Set();
        for (const { source, target } of edges) {
          const ends = moved.has(source.pad) ? [source, target] : [target, source];
          const end = ends.find((item) => item.pad !== undefined || !zones.has(item.id));
          if (end) items.add(end.pad ?? end.id);
        }
        return [...items];
      };
      const items = rest.length ? left(rest) : [];
      const runs = [whole.length && reroute_nets(whole, seconds, undefined, widths, new Map(), spared.layers), items.length && reroute_nets(undefined, seconds, { items }, widths, new Map(), spared.layers)].filter(Boolean);
      let failed = runs.flatMap((run) => run.failed);
      for (const shove of [false, true]) {
        const again = failed.length ? left([...new Set(failed.map((row) => row.net))]) : [];
        if (again.length) failed = reroute_nets(undefined, 15, { items: again, shove }, {}, new Map(), spared.layers).failed;
      }
      return { failed, high_voltage: runs.map((run) => run.high_voltage).find(Boolean) };
    };
    const stood = k.board.opens({ limit: 0 }).nets;
    const loose = new Set(dangling());
    const spared = planesLeftOut();
    if (gone.size) k.apply("item.delete", { ids: [...gone].map((row) => row.id) });
    const poured = new Set(pourNets().map((row) => row.net));
    const signals = nets.filter((net) => !poured.has(net));
    let routed = { failed: [] };
    if (signals.length) routed = poured.size ? suspended(() => route(signals, 30)).value : route(signals, 30);
    else if (poured.size) k.apply("zone.fill", {});
    const split = Object.entries(k.board.opens({ limit: 0 }).nets).filter(([net, count]) => !nets.includes(net) && count > (stood[net] ?? 0)).map(([net]) => net);
    const apart = [...new Set([...(nets.length ? edgesOf(nets).filter(mine).map((row) => row.net) : []), ...split])].filter((net) => !routed.failed.some((row) => row.net === net));
    if (apart.length && poured.size) {
      const again = route(apart, 20);
      routed = { ...again, ...routed, failed: [...routed.failed, ...again.failed] };
      k.apply("zone.fill", {});
    }
    trim(loose, routed.failed.map((row) => row.net));
    k.apply("board.tidy_silkscreen", { refs: [...new Set(padRows(refs).map((pad) => pad.ref))], rotate: true, apply: true });
    const open = routed.failed.map((row) => ({ net: row.net, from: row.from, to: row.to, why: row.why }));
    return { rerouted: nets, ...(open.length ? { open, ...(spared.note ? { planes_left_out: spared.note } : {}) } : {}), ...(routed.high_voltage ? { high_voltage: routed.high_voltage } : {}) };
  };

  const CONVERGE_HINT = 'kelvin.converge({budget_s: 60, max_iters: 6, lock: ["J1", "USB_*"]})';

  const start_over = (keeps, left, deps, first) => {
    const widths = widthsOf();
    const loose = () => ["track", "via"].flatMap((kind) => [...k.find({ kind, fields: ["id", "net", "locked"], limit: 1000000 })].filter((item) => !item.locked && !keeps(item.net, kind)));
    const route = () => autoroute({ retry: true, pairs: true, max_seconds: Math.max(1, Math.round(left())) }, widths);
    const illegal = () => {
      const now = measure(deps);
      const fresh = added(first, now);
      const hit = new Set(now.state.rules.filter((row) => row.severity === "error" && fresh[row.rule]).flatMap((row) => row.violations).flatMap((row) => row.uuids ?? []));
      return hit.size ? loose().filter((item) => hit.has(item.id)).map((item) => item.id) : [];
    };
    const old = loose();
    if (!old.length) return false;
    k.apply("item.delete", { ids: old.map((item) => item.id) });
    let last = route();
    for (const again of [true, false]) {
      const ids = illegal();
      if (!ids.length) break;
      k.apply("item.delete", { ids });
      if (again) last = route();
    }
    return (last.failed ?? []).map(named);
  };

  const converge = (given, deps) => {
    const target = "kelvin.converge";
    const o = options(target, given, ["budget_s", "max_iters", "lock"], CONVERGE_HINT);
    const budget = o.budget_s === undefined ? 60 : number(target, "budget_s", o.budget_s, CONVERGE_HINT);
    const limit = o.max_iters === undefined ? 8 : number(target, "max_iters", o.max_iters, CONVERGE_HINT);
    const locked = o.lock === undefined ? [] : names(target, "lock", o.lock, CONVERGE_HINT);
    const refs = new Set([...k.find({ kind: "part", fields: ["ref"], limit: 1000000 })].map((row) => row.ref));
    const lock = locked.filter((name) => refs.has(name));
    const heldNets = new Set(expand(target, locked.filter((name) => !refs.has(name)), CONVERGE_HINT));
    const pouredNets = new Set(pourNets().map((pour) => pour.net));
    const netNames = new Set([...k.find({ kind: "net", fields: ["net"], limit: 1000000 })].map((row) => row.net));
    const keeps = (net, kind) => heldNets.has(net) || kind === "via" && pouredNets.has(net) || paired(net, netNames);
    const deadline = Date.now() + budget * 1000;
    const left = () => Math.max(1, (deadline - Date.now()) / 1000);
    const report = { iterations: [], moved: [] };
    let failed = [];
    let start;
    const verdict = guarded(deps, { opens: true }, (first) => {
      start = first;
      let now = first;
      for (let iter = 1; iter <= limit && Date.now() < deadline; iter++) {
        if (now.opens === 0 && now.total === 0) break;
        const step = { iter, opens: now.opens, errors: now.total, did: [] };
        const keep = (label, body) => {
          const before = now;
          const done = k.attempt(() => {
            const result = body();
            const next = measure(deps);
            if (result === false || !(score(next) < score(before)) || Object.keys(added(first, next)).length) return false;
            now = next;
            step.did.push(label);
            return result ?? true;
          });
          if (done.error) step.did.push(`${label} failed: ${done.error.cause}`);
          return done.ok && done.value;
        };
        const openNets = Object.keys(now.state.nets);
        if (openNets.length) {
          keep("reroute", () => {
            const route = () => reroute_nets(openNets, Math.min(left(), 30));
            const routed = pourNets().length ? suspended(route).value : route();
            step.failed = failed = routed.failed;
          });
          for (const row of (step.failed ?? []).slice(0, 4)) {
            if (now.opens === 0 || Date.now() >= deadline) break;
            if (!now.state.nets[row.net]) continue;
            const moved = keep(`channel ${row.from} to ${row.to}`, () => {
              const [from_mm, to_mm] = row.ends;
              const opened = k.apply("board.open_channel", { from_mm, to_mm, lock }).output[0];
              if (!opened.moved.length) return false;
              const torn = padRows(opened.moved.map((part) => part.ref)).map((pad) => pad.net).filter((net) => net && !pouredNets.has(net));
              const nets = [...new Set([row.net, ...torn])];
              const route = () => reroute_nets(nets, Math.min(left(), 15));
              const routed = pourNets().length ? suspended(route).value : route();
              return { parts: opened.moved, nets, failed: routed.failed };
            });
            if (moved) {
              report.moved.push(...moved.parts);
              failed = failed.filter((old) => !moved.nets.includes(old.net)).concat(moved.failed);
            }
          }
          if (now.opens && !report.started_over && Date.now() < deadline) {
            report.started_over = true;
            const open = keep("start over", () => start_over(keeps, left, deps, first));
            if (open) failed = open;
          }
        }
        if (now.errors.starved_thermal && Date.now() < deadline) keep("thermal", () => solidify(deps).length > 0);
        if (now.total && Date.now() < deadline) {
          keep("silk", () => {
            const tidy = k.apply("board.tidy_silkscreen", { apply: true, rotate: true }).output[0];
            return tidy.moves?.length ? true : false;
          });
        }
        step.after = { opens: now.opens, errors: now.total };
        report.iterations.push(step);
        if (!step.did.length) break;
      }
      report.final = { opens: now.opens, errors: now.errors };
      return { ...report };
    });
    if (verdict.rolled_back) return finish(verdict, target);
    const final = verdict.after;
    const reply = { converged: final.opens === 0 && final.total === 0, iterations: report.iterations.length, opens: [start.opens, final.opens], errors: [start.total, final.total] };
    if (report.moved.length) reply.moved = report.moved.map((row) => ({ ref: row.ref, from_mm: row.from_mm, to_mm: row.to_mm }));
    reply.steps = report.iterations.map((step) => ({ iter: step.iter, did: step.did, opens: step.after.opens, errors: step.after.errors }));
    if (!reply.converged) {
      reply.blocked = {
        opens: Object.entries(final.state.nets).map(([net, count]) => ({ net, count })).slice(0, 8),
        failed: failed.filter((row) => final.state.nets[row.net]).slice(0, 8).map(failedRow),
        errors: final.errors,
        at_mm: final.state.rules.filter((row) => row.severity === "error" && row.rule !== "unconnected_items").flatMap((row) => row.violations.slice(0, 2).map((v) => ({ rule: row.rule, at: [v.x, v.y], detail: v.detail }))).slice(0, 6),
        why: Date.now() >= deadline ? "the time budget ended" : "no repair of the loop lowered opens or errors any further",
      };
    }
    if (!verdict.verified) reply.unchecked = "the DRC could not be read completely, so new errors were not ruled out";
    return reply;
  };

  const TEXT_HINT = 'kelvin.board.text({text: "REV B"}) or {text: "5V", near: "J1.1"}, {text: "TOP", at_mm: [105, 103]}';
  const nearby = (rows, box, w, h, reach) => {
    const cells = new Map();
    const scale = Math.max(2, w, h);
    const cell = (v) => Math.floor(v / scale);
    for (const row of rows) {
      const last = [cell(Math.min(box[2], row.x2 + w / 2 + reach)), cell(Math.min(box[3], row.y2 + h / 2 + reach))];
      for (let i = cell(Math.max(box[0], row.x1 - w / 2 - reach)); i <= last[0]; i++) for (let j = cell(Math.max(box[1], row.y1 - h / 2 - reach)); j <= last[1]; j++) {
        const key = `${i},${j}`;
        if (!cells.has(key)) cells.set(key, []);
        cells.get(key).push(row);
      }
    }
    return (x, y) => {
      let gap = reach;
      for (const row of cells.get(`${cell(x)},${cell(y)}`) ?? []) gap = Math.min(gap, Math.max(row.x1 - x - w / 2, x - w / 2 - row.x2, row.y1 - y - h / 2, y - h / 2 - row.y2));
      return gap;
    };
  };
  const around = (x, y, w, h) => ({ x1: x - w / 2, x2: x + w / 2, y1: y - h / 2, y2: y + h / 2 });
  const silkStyle = () => {
    const defaults = k.query("setup", { page: "board_defaults" });
    const rules = k.query("setup", { page: "constraints" });
    return {
      width: Math.max(1000000, defaults.silk_text_size_h),
      height: Math.max(1000000, defaults.silk_text_size_v, rules.min_text_height),
      thickness: Math.max(150000, defaults.silk_text_thickness, rules.min_text_thickness),
    };
  };
  const text = (given, style) => {
    const target = "kelvin.board.text";
    const wanted = Array.isArray(given) ? given : [given];
    const [area] = k.board.outline().polygons ?? [];
    const edge = area?.outline.map(([x, y]) => [x / 1e6, y / 1e6]);
    const placed = [];
    const left = [];
    const sides = {}, printed = Object.create(null);
    const silk = (layer) => layer.replace(/\.Silkscreen$/, ".SilkS");
    const partsOf = (side) => sides[side] ??= [...k.find({ kind: "part", fields: ["id", "x1", "y1", "x2", "y2", "side"], limit: 1000000 })].filter((part) => part.side === side);
    let pads;
    const padsOf = (back) => (pads ??= [...k.find({ kind: "pad", fields: ["x", "y", "w", "h", "drill", "layers"], limit: 1000000 })]
      .map(({ x, y, w, h, drill, layers }) => ({ drill, layers, ...around(x, y, Math.max(w, h), Math.max(w, h)) }))).filter((pad) => pad.drill || pad.layers.includes(back ? "B.Cu" : "F.Cu"));
    const notes = (layer) => {
      const fields = ["id", "on", "layer", "shown"];
      try {
        return k.find({ kind: "field", field: "text", fields, limit: 1000000 });
      } catch (error) {
        if (!(error instanceof KelvinError) || error.reason !== "permission") throw error;
        return k.find({ kind: "text", layer, fields, limit: 1000000 });
      }
    };
    const printedOn = (layer, side) => printed[layer] ??= (() => {
      const ids = partsOf(side).flatMap((part) => k.query("board.footprint_field_table", { footprint: part.id }).fields).filter((field) => field.shown && field.layer === layer).map((field) => field.id);
      for (const note of notes(layer)) if (note.on === "board" && note.shown && silk(note.layer) === layer) ids.push(note.id);
      return ids.length ? k.query("item.bounding_box", { ids }).items.map(({ x, y, width, height }) => ({ x1: x / 1e6, y1: y / 1e6, x2: (x + width) / 1e6, y2: (y + height) / 1e6 })) : [];
    })();
    for (const one of wanted) {
      const o = options(target, one, ["text", "near", "at_mm", "layer", "size_mm", "angle"], TEXT_HINT);
      if (typeof o.text !== "string" || !o.text.trim()) throw refuse(target, `text is ${shown(o.text)}; expected the words to print`, TEXT_HINT);
      const layer = silk(o.layer ?? "F.SilkS");
      const ink = style ?? (o.size_mm === undefined && layer.endsWith(".SilkS") && k.query("summary").project !== null ? silkStyle() : undefined);
      const size = o.size_mm === undefined ? 1 : number(target, "size_mm", o.size_mm, TEXT_HINT);
      const width = Math.max(mm(size), ink?.width ?? 0);
      const height = Math.max(mm(size), ink?.height ?? 0);
      const back = layer.startsWith("B.");
      const make = ([x, y]) => ({ text: o.text, layer, size: [width, height], thickness: Math.max(mm(size * 0.15), ink?.thickness ?? 0), centered: true, at: [mm(x), mm(y)], ...(o.angle ? { angle: number(target, "angle", o.angle, TEXT_HINT) } : {}) });
      if (o.at_mm !== undefined) {
        k.apply("board.add_text", make(point(target, "at_mm", o.at_mm, TEXT_HINT)));
        placed.push({ text: o.text, at_mm: o.at_mm });
        delete printed[layer];
        continue;
      }
      if (!edge) throw refuse(target, "the board has no closed outline to search", "give at_mm, or draw the outline first");
      const lines = o.text.split("\n");
      const long = Math.max(...lines.map((line) => line.length)) * width / 1e6 * 0.95;
      const tall = lines.length * height / 1e6 * 1.4;
      const [w, h] = (o.angle ?? 0) % 180 === 90 ? [tall, long] : [long, tall];
      const hub = o.near === undefined ? undefined : Array.isArray(o.near) ? point(target, "near", o.near, TEXT_HINT) : placeOf(target, o.near);
      const xs = edge.map(([x]) => x);
      const ys = edge.map(([, y]) => y);
      const box = [Math.min(...xs) + 0.5 + w / 2, Math.min(...ys) + 0.5 + h / 2, Math.max(...xs) - 0.5 - w / 2, Math.max(...ys) - 0.5 - h / 2];
      const side = back ? "back" : "front";
      const skipped = { text: o.text, why: `no clean spot for ${long.toFixed(1)} x ${tall.toFixed(1)} mm on ${layer}; try a smaller size_mm, angle: 90 or another layer` };
      if (box[0] > box[2] || box[1] > box[3]) {
        left.push(skipped);
        continue;
      }
      const partsNear = nearby(partsOf(side), box, w, h, 2);
      const padsNear = nearby(padsOf(back), box, w, h, 0.2);
      const printNear = nearby(printedOn(layer, side), box, w, h, 0);
      const step = Math.max(0.5, Math.sqrt(Math.max(0, box[2] - box[0]) * Math.max(0, box[3] - box[1]) / 4000));
      const spots = [];
      for (let y = box[1]; y <= box[3]; y += step) for (let x = box[0]; x <= box[2]; x += step) {
        if (padsNear(x, y) < 0.2) continue;
        const part = partsNear(x, y);
        spots.push({ at: [Math.round(x * 100) / 100, Math.round(y * 100) / 100], cost: (part < 0.1 ? 100 : 0) + (printNear(x, y) < 0 ? 50 : 0) + (hub ? Math.hypot(x - hub[0], y - hub[1]) : -part + Math.abs(y - box[3]) / 100) });
      }
      spots.sort((a, b) => a.cost - b.cost);
      let at;
      for (let from = 0; !at && from < Math.min(spots.length, 160); from += 8) {
        const batch = spots.slice(from, from + 8);
        const { accepted } = k.tryLabels({ candidates: batch.map((spot) => [make(spot.at)]) });
        if (accepted != null) at = batch[accepted].at;
      }
      if (at) {
        placed.push({ text: o.text, at_mm: at });
        printed[layer].push(around(...at, w, h));
      } else left.push(skipped);
    }
    return { placed, ...(left.length ? { left } : {}) };
  };

  const placeOf = (target, name) => {
    const [row] = String(name).includes(".") ? k.find({ kind: "pad", ref: name, fields: ["pad", "x", "y"], limit: 1 }).pads : k.find({ kind: "part", ref: name, fields: ["ref", "x1", "y1", "x2", "y2"], limit: 1 }).parts;
    if (!row) throw refuse(target, `near ${shown(name)} is no part or pad of this board`, TEXT_HINT);
    return row.x1 === undefined ? [row.x, row.y] : [(row.x1 + row.x2) / 2, (row.y1 + row.y2) / 2];
  };

  const round = (n) => String(Math.round(n * 100) / 100);
  const read = () => {
    const outline = k.board.outline();
    const points = (outline.polygons ?? []).flatMap((polygon) => polygon.outline ?? []);
    const xs = points.map((p) => p[0] / 1e6);
    const ys = points.map((p) => p[1] / 1e6);
    const size = points.length ? `${round(Math.max(...xs) - Math.min(...xs))}x${round(Math.max(...ys) - Math.min(...ys))}mm` : "no outline";
    const copper = k.summary().board?.copper ?? [];
    const parts = [...k.find({ kind: "part", fields: ["ref", "footprint", "x", "y", "angle", "side", "locked"], limit: 100000 })];
    const classes = k.rules().classes ?? [];
    const rows = [...k.find({ kind: "net", fields: ["net", "class"], limit: 100000 })];
    const members = (name) => rows.filter((row) => String(row.class).split(",").includes(name)).map((row) => row.net.replace(/^\//, ""));
    const zones = pourNets();
    const lines = [`board ${size} ${copper.length}L (${copper.join(",")}) opens=${k.board.opens({ limit: 0 }).total}`];
    lines.push(`parts: ${parts.map((part) => `${part.ref}(${String(part.footprint).split(":").pop().split("_").slice(0, 2).join("_").slice(0, 20)})@${round(part.x)},${round(part.y)}r${round(part.angle)}${part.side === "back" ? "B" : ""}${part.locked ? "*" : ""}`).join(" ")}`);
    const sizes = (cls) => [["w", cls.track_mm], ["clr", cls.clearance_mm]].filter(([, n]) => n != null).map(([key, n]) => `${key}=${round(n)}`).join(",");
    lines.push(`classes: ${classes.map((cls) => `${cls.name}(${sizes(cls)}${cls.name === "Default" || !members(cls.name).length ? "" : ":" + members(cls.name).join(",")})`).join(" ")}`);
    if (zones.length) lines.push(`zones: ${zones.map((zone) => `${zone.net}[${zone.layers.join(",")}]`).join(" ")}`);
    return lines.join("\n");
  };

  return { place_group, arrange, decouple, fanout, reroute, autoroute, spacing, converge, read, follow, padRows, text, silkStyle, plane_vias, join_plane, planesLeftOut, PLANE_FIRST_MOST };
})();
