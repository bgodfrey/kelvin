"use strict";
(() => {
  const k = globalThis.kelvin;
  const GAP = 10160000;
  const GRID = 1270000;
  const FOOT = 180340000;
  const MARGIN = 0.5;
  const OWN = ["refs", "pins", "offset_mm"];
  const POWER = /^#/;

  return ({ bad }) => {
    const fail = (cause, hint) => bad("kelvin.repeat", cause, hint ?? 'kelvin.repeat("Tomatoes", {Seedlings: {refs: 200, pins: {DRIVE: "J1:5"}}})');
    const bare = (net) => net.replace(/^\//, "");
    const loose = (net) => !net || net.startsWith("unconnected-");
    const automatic = (net) => net.startsWith("Net-(");
    const sheets = () => k.find({ kind: "sheet" });
    const everySymbol = () => [...k.find({ kind: "symbol", fields: ["ref", "id", "sheet", "unit", "x", "y", "value", "footprint", "dnp"], limit: 100000 }), ...k.find({ kind: "power", fields: ["ref", "id", "sheet", "unit", "x", "y"], limit: 100000 })];
    const symbols = () => everySymbol().filter((row) => !POWER.test(row.ref));
    const pins = () => k.find({ kind: "pin", fields: ["ref", "pin", "name", "net", "x", "y"], limit: 100000 });
    const nm = (value) => Math.round(value * 1e4) * 100;
    const parts = (ref) => /^(.*?)(\d+)$/.exec(ref) ?? [ref, ref, "0"];
    const slug = (text) => text.toLowerCase().replace(/[^a-z0-9]+/g, "_").replace(/^_|_$/g, "") || "sheet";
    const added = (reply, kind) => reply.diff.added.find((one) => one.kind === kind)?.id;
    const sheetRow = (given) => {
      const rows = sheets();
      const wanted = String(given).replace(/^\/|\/$/g, "").toLowerCase();
      const found = rows.filter((row) => row.sheet !== "/" && [row.sheet.replace(/^\/|\/$/g, ""), row.sheet.replace(/\/$/, "").split("/").pop()].some((name) => name.toLowerCase() === wanted));
      return found.length === 1 ? found[0] : undefined;
    };
    const above = (path) => path.replace(/[^/]+\/$/, "");
    const boxOn = (file) => {
      let low = 25400000, right = 25400000, top;
      for (const row of k.items({ document: file })) {
        if (row.x === undefined) continue;
        const size = row.kind === "sheet" ? k.query("sheet.pin_sync", { id: row.id }).size : [0, 0];
        low = Math.max(low, row.y + size[1]);
        right = Math.max(right, row.x + size[0]);
        top = top === undefined ? row.y : Math.min(top, row.y);
      }
      const snap = (value) => Math.ceil(value / GRID) * GRID;
      return { low: snap(low), right: snap(right), top: snap(top ?? 25400000) };
    };
    const sheetId = (file, name) => k.items({ document: file, kind: "sheet" }).find((row) => row.label === name).id;

    const dropFlags = (file, at) => {
      const ids = k.items({ document: file, kind: "no_connect" }).filter((row) => at.some(([x, y]) => row.x === x && row.y === y)).map((row) => row.id);
      if (ids.length) k.apply("item.delete", { ids });
    };

    const label = (document, kind, text, at, extra) => k.apply("label.add", { document, kind, text, at, ...(extra ?? {}) });

    const makeSheet = (refs, name, rails) => {
      const all = symbols();
      const rowsAll = all;
      const group = new Set(refs);
      for (const ref of group) if (!all.some((row) => row.ref === ref)) throw fail(`no symbol is called ${ref}`, "name the references of the loose parts, such as [\"R1\", \"C1\"]");
      const rows = all.filter((row) => group.has(row.ref));
      if (rows.some((row) => row.sheet !== "/")) throw fail("the loose parts are not all on the root sheet", "repeat their sheet instead: kelvin.repeat(\"Name\", copies)");
      const root = sheets().find((row) => row.sheet === "/").file;
      const before = pins();
      const inside = before.filter((pin) => group.has(pin.ref));
      const nets = new Set(inside.filter((pin) => !loose(pin.net)).map((pin) => pin.net));
      const power = new Set(k.find({ kind: "power", limit: 100000 }).map((row) => row.value));
      const shared = (net) => power.has(bare(net)) || rails.has(bare(net));
      const outside = before.filter((pin) => !group.has(pin.ref) && nets.has(pin.net) && !POWER.test(pin.ref.replace(/^#FLG/, "")));
      const text = new Map();
      let count = 0;
      for (const net of nets) text.set(net, automatic(net) ? (outside.some((pin) => pin.net === net) ? `${name}_${inside.find((pin) => pin.net === net).pin}_${++count}` : `N${++count}`) : bare(net));
      let ids = rows.map((row) => row.id);
      for (let step = 0; step < 50; step += 1) {
        const found = k.query("schematic.expand_connection", { ids });
        const next = [...new Set([...ids, ...found.items, ...found.pins.map((pin) => pin.uuid)])];
        if (next.length === ids.length) break;
        ids = next;
      }
      const flagged = [];
      for (const flag of k.find({ kind: "power", fields: ["ref", "id", "x", "y"], limit: 100000 }).filter((row) => row.ref.startsWith("#FLG"))) {
        const reached = k.query("schematic.expand_connection", { ids: [flag.id] }).pins;
        const net = before.find((pin) => inside.concat(outside).includes(pin) && reached.some((one) => one.symbol !== flag.id && one.pin === pin.pin && rowsAll.some((row) => row.id === one.symbol && row.ref === pin.ref)))?.net;
        if (net) flagged.push([text.get(net), [nm(flag.x), nm(flag.y)]]);
      }
      const drawn = k.items({ document: root });
      const held = new Set(ids);
      const powerPins = new Set(k.find({ kind: "power", limit: 100000 }).map((row) => row.id));
      const gone = drawn.filter((row) => held.has(row.id) && row.kind !== "symbol").map((row) => row.id);
      const flags = drawn.filter((row) => row.kind === "symbol" && powerPins.has(row.id) && String(row.label).startsWith("#PWR")).map((row) => row.id);
      const touched = new Set(inside.concat(outside).map((pin) => pin.net));
      const doomed = flags.filter((id) => k.query("schematic.expand_connection", { ids: [id] }).pins.length > 0);
      if (gone.length || doomed.length) k.apply("item.delete", { ids: [...gone, ...doomed.filter((id) => held.has(id) || drawn.some((row) => row.id === id))] });
      const unused = inside.filter((pin) => loose(pin.net));
      dropFlags(root, unused.map((pin) => [nm(pin.x), nm(pin.y)]));
      const spot = boxOn(root);
      const file = `${slug(name)}.kicad_sch`;
      const size = [25400000, Math.max(10160000, 2540000 * (nets.size + 2))];
      k.apply("sheet.add", { document: root, name, file, at: [spot.right + GAP, spot.top], size });
      const id = sheetId(root, name);
      k.apply("item.move_to_sheet", { ids: rows.map((row) => row.id), sheet: id, dx: 0, dy: 0 });
      const here = sheets().find((row) => row.sheet === `/${name}/`);
      const moved = symbols().filter((row) => row.sheet === here.sheet);
      const off = (value) => 20 * GRID + ((GRID - (nm(value) % GRID)) % GRID);
      k.apply("item.move", { ids: rows.map((row) => row.id), dx: off(moved[0].x), dy: off(moved[0].y) });
      k.apply(rows.map((row) => ({ command: "field.set", args: { id: row.id, field: "Reference", text: row.ref, page: here.page } })));
      const crossing = [...nets].filter((net) => !shared(net) && outside.some((pin) => pin.net === net));
      for (const [net, at] of flagged) label(root, "global_label", net, at);
      const exported = new Set();
      for (const pin of inside) {
        const at = `${pin.ref}:${pin.pin}`;
        if (loose(pin.net)) k.apply("no_connect.add", { document: file, at });
        else if (crossing.includes(pin.net) && !exported.has(pin.net)) {
          exported.add(pin.net);
          label(file, "hierarchical_label", text.get(pin.net), at, { shape: "bidirectional" });
        } else label(file, shared(pin.net) ? "global_label" : "label", text.get(pin.net), at);
      }
      for (const pin of before.filter((pin) => !group.has(pin.ref) && touched.has(pin.net))) {
        if (!k.items({ document: root }).some((row) => row.kind.endsWith("label") && row.x === nm(pin.x) && row.y === nm(pin.y))) label(root, shared(pin.net) ? "global_label" : "label", text.get(pin.net), `${pin.ref}:${pin.pin}`);
      }
      if (crossing.length) {
        k.apply("sheet.autoplace_pins", { id });
        for (const pin of k.query("sheet.pin_sync", { id }).matched) label(root, "label", pin.text, pin.at, { orientation: "left" });
      }
      return { pins: crossing.map((net) => text.get(net)), relink: true };
    };

    const numbering = (rows, taken) => {
      const refs = [...new Set(rows.map((row) => row.ref))];
      const blocks = new Set(refs.map((ref) => Math.floor(Number(parts(ref)[2]) / 100)));
      return (given) => {
        const made = new Map();
        const put = (ref, next) => {
          if (taken.has(next)) throw fail(`${next} is taken already`, "give other numbers, such as refs: 500, or leave refs out for the next free ones");
          taken.add(next);
          made.set(ref, next);
        };
        const hundred = (base) => refs.every((ref) => !taken.has(parts(ref)[1] + (base + (Number(parts(ref)[2]) % 100))));
        let base;
        if (typeof given === "number") base = Math.floor(given / 100) * 100;
        else if (given === undefined && blocks.size === 1 && !blocks.has(0)) {
          base = [...blocks][0] * 100 + 100;
          while (!hundred(base)) base += 100;
        }
        for (const ref of refs) {
          const [, letters, digits] = parts(ref);
          if (typeof given === "string") put(ref, given + ref);
          else if (base !== undefined) put(ref, letters + (base + (Number(digits) % 100)));
          else {
            let next = 1;
            while (taken.has(letters + next)) next += 1;
            put(ref, letters + next);
          }
        }
        return made;
      };
    };

    const copiesOf = (given, source) => {
      if (typeof given === "number") return Array.from({ length: given }, (_, at) => [`${source}${at + 2}`, {}]);
      if (Array.isArray(given)) return given.map((name) => [name, {}]);
      if (typeof given === "object" && given !== null) return Object.entries(given).map(([name, spec]) => [name, spec ?? {}]);
      throw fail("copies is an object of sheet names, a list of names or a number");
    };

    const overlap = (a, b) => a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3];
    const footprints = () => k.find({ kind: "part", fields: ["ref", "x1", "y1", "x2", "y2"], limit: 100000 }).parts;

    const layout = (source, sourceRefs, made, options) => {
      const before = footprints();
      if (!before.length) return { board: "the board has no parts yet and was left alone: kelvin.apply(\"board.update_from_schematic\", {}) adds them" };
      const placed = before.filter((row) => sourceRefs.has(row.ref));
      const hadLayout = placed.length === sourceRefs.size && placed.length > 0;
      k.apply("board.update_from_schematic", options.relink ? { relink_footprints: true } : {});
      if (!hadLayout) return { board: placed.length ? "the original is only partly on the board: the copies are added and not placed" : "footprints added, not placed" };
      const pads = k.find({ kind: "pad", fields: ["ref", "net"], limit: 100000 });
      const owned = new Map();
      for (const pad of pads) if (pad.net) owned.set(pad.net, (owned.get(pad.net) ?? true) && sourceRefs.has(pad.ref));
      const box = [Infinity, Infinity, -Infinity, -Infinity];
      const cover = (x1, y1, x2, y2) => {
        box[0] = Math.min(box[0], x1); box[1] = Math.min(box[1], y1); box[2] = Math.max(box[2], x2); box[3] = Math.max(box[3], y2);
      };
      for (const row of placed) cover(row.x1, row.y1, row.x2, row.y2);
      let copper = 0;
      for (const kind of ["track", "via"]) {
        for (const row of k.find({ kind, limit: 100000 })) {
          if (!owned.get(row.net)) continue;
          copper += 1;
          if (kind === "via") cover(row.x - row.size / 2, row.y - row.size / 2, row.x + row.size / 2, row.y + row.size / 2);
          else cover(Math.min(row.x1, row.x2) - row.width / 2, Math.min(row.y1, row.y2) - row.width / 2, Math.max(row.x1, row.x2) + row.width / 2, Math.max(row.y1, row.y2) + row.width / 2);
        }
      }
      const area = [box[0] - MARGIN, box[1] - MARGIN, box[2] + MARGIN, box[3] + MARGIN];
      const [width, height] = [area[2] - area[0], area[3] - area[1]];
      const moving = new Set(made.flatMap((copy) => [...copy.refs.values()]));
      const busy = footprints().filter((row) => !moving.has(row.ref)).map((row) => [row.x1, row.y1, row.x2, row.y2]);
      const shifted = (by) => [area[0] + by[0], area[1] + by[1], area[2] + by[0], area[3] + by[1]];
      const edge = k.summary().board.outline_mm;
      const inside = ([x1, y1, x2, y2]) => !edge || (x1 >= edge[0] - 2 * MARGIN && y1 >= edge[1] - 2 * MARGIN && x2 <= edge[2] + 2 * MARGIN && y2 <= edge[3] + 2 * MARGIN);
      const free = (next) => !busy.some((one) => overlap(shifted(next), one));
      const beside = () => {
        const tenth = (value) => Math.round(value * 10) / 10;
        for (let step = 1; step <= 40; step += 1) {
          const tries = [[0, tenth(step * (height + 1))], [tenth(step * (width + 1)), 0], [0, -tenth(step * (height + 1))], [-tenth(step * (width + 1)), 0]];
          const found = tries.find((next) => free(next) && inside(shifted(next)));
          if (found) return found;
        }
        let step = 1;
        while (!free([0, tenth(step * (height + 1))])) step += 1;
        return [0, tenth(step * (height + 1))];
      };
      const offsets = made.map((copy, at) => {
        const by = copy.spec.offset_mm ?? (options.offset_mm && options.offset_mm.map((value) => value * (at + 1))) ?? beside();
        busy.push(shifted(by));
        return by;
      });
      const rect = ([x1, y1, x2, y2]) => [[x1, y1], [x2, y1], [x2, y2], [x1, y2]].map(([x, y]) => [nm(x), nm(y)]);
      const rule = (path, points) => {
        const id = added(k.apply("board.add_rule_area", { layer: "F.Cu", points: rect(points), name: `repeat ${path}` }), "zone");
        k.apply("board.edit_zone", { selection: [id], placement: "sheet", placement_source: path });
        return id;
      };
      const from = rule(source.sheet, area);
      const targets = made.map((copy, at) => rule(copy.path, shifted(offsets[at])));
      const done = k.apply("board.repeat_layout", { reference: from, targets, connected_routing_only: true, copy_other_items: false }).output[0];
      k.apply("item.delete", { ids: [from, ...targets] });
      const skipped = (done.targets ?? []).filter((row) => row.skipped || row.reason || row.error).map((row) => `${row.name}: ${row.skipped ?? row.reason ?? row.error}`);
      const out = made.filter((_, at) => !inside(shifted(offsets[at]))).map((copy) => copy.name);
      const open = k.summary().board.unrouted;
      return {
        board: `placement${copper ? ` and ${copper} tracks and vias` : ""} copied`,
        offsets_mm: Object.fromEntries(made.map((copy, at) => [copy.name, offsets[at]])),
        ...(skipped.length ? { not_copied: skipped } : {}),
        ...(out.length ? { outside_outline: out } : {}),
        ...(open ? { unrouted: open, finish: "kelvin.apply(\"board.autoroute\", {}) routes what joins the copies to the rest" } : {}),
      };
    };

    return (given, copies, options = {}) => {
      let name = given, extra = {};
      if (Array.isArray(given)) {
        name = options.sheet ?? "Channel1";
        const rails = new Set([...(options.rails ?? []), "GND", "VCC", "VDD", "+3V3", "+5V", "+12V"]);
        extra = makeSheet(given, name, rails);
      }
      const source = sheetRow(name);
      if (!source) throw fail(`no one sheet is called ${JSON.stringify(name)}`, `the sheets are ${sheets().map((row) => row.sheet).join(", ")}; loose parts are given as a list of references`);
      if (sheets().some((row) => row.sheet !== source.sheet && row.sheet.startsWith(source.sheet))) throw fail(`${source.sheet} holds sheets of its own, which this call does not repeat`, "add each with kelvin.apply(\"sheet.add\", ...)");
      const list = copiesOf(copies, source.sheet.replace(/\/$/, "").split("/").pop());
      const parentPath = above(source.sheet);
      const parent = sheets().find((row) => row.sheet === parentPath).file;
      const sourceName = source.sheet.slice(parentPath.length, -1);
      const sync = k.query("sheet.pin_sync", { id: sheetId(parent, sourceName) });
      const all = symbols();
      const rows = all.filter((row) => row.sheet === source.sheet);
      if (!rows.length) throw fail(`${source.sheet} has no parts`);
      const renumber = numbering(rows, new Set(all.map((row) => row.ref)));
      const made = [];
      const report = [];
      let column;
      const swaps = {};
      for (const [copy, spec] of list) {
        if (sheets().some((row) => row.sheet === `${parentPath}${copy}/`)) throw fail(`the sheet ${copy} is there already`, "give the copy another name");
        const refs = renumber(spec.refs);
        const overrides = {};
        for (const [key, change] of Object.entries(spec)) {
          if (OWN.includes(key)) continue;
          const sourceRef = refs.has(key) ? key : [...refs].find(([, next]) => next === key)?.[0];
          if (!sourceRef) throw fail(`${key} is no part of the copy ${copy}: it has ${[...refs.values()].join(", ")}`);
          const now = rows.find((row) => row.ref === sourceRef);
          if (Object.entries(change).some(([field, value]) => now[field] !== value)) overrides[refs.get(sourceRef)] = change;
        }
        const own = Object.keys(overrides).length > 0;
        const file = own ? `${source.file.replace(/\.kicad_sch$/, "")}_${slug(copy)}.kicad_sch` : source.file;
        if (column === undefined) {
          const row = k.items({ document: parent, kind: "sheet" }).find((one) => one.label === sourceName);
          column = { x: row.x, top: row.y, y: boxOn(parent).low + GAP };
        }
        if (column.y + sync.size[1] > FOOT && column.y > column.top) column = { x: column.x + sync.size[0] + 3 * GAP, top: column.top, y: column.top };
        k.apply("sheet.add", { document: parent, name: copy, file, at: [column.x, column.y], size: sync.size });
        column.y += sync.size[1] + GAP;
        const id = sheetId(parent, copy);
        if (own) {
          const text = k.query("clipboard.copy", { ids: k.items({ document: source.file }).map((row) => row.id) }).text;
          k.apply("clipboard.paste", { document: file, text });
        }
        const path = `${parentPath}${copy}/`;
        const page = sheets().find((row) => row.sheet === path).page;
        const here = symbols().filter((row) => row.sheet === path);
        const renames = here.map((row) => {
          const from = own ? rows.find((one) => one.unit === row.unit && one.x === row.x && one.y === row.y) : rows.find((one) => one.id === row.id && one.unit === row.unit);
          if (!from) throw fail(`a symbol of ${copy} has no counterpart on ${source.sheet}`);
          return { command: "field.set", args: { id: row.id, field: "Reference", text: refs.get(from.ref), page } };
        });
        const used = new Set(everySymbol().filter((row) => row.sheet !== path).map((row) => row.ref));
        for (const row of everySymbol().filter((one) => one.sheet === path && POWER.test(one.ref))) {
          const [, letters] = parts(row.ref);
          let next = 1;
          while (used.has(`${letters}${String(next).padStart(2, "0")}`)) next += 1;
          used.add(`${letters}${String(next).padStart(2, "0")}`);
          renames.push({ command: "field.set", args: { id: row.id, field: "Reference", text: `${letters}${String(next).padStart(2, "0")}`, page } });
        }
        k.apply(renames);
        if (own) {
          const now = {};
          for (const [ref, change] of Object.entries(overrides)) {
            const { footprint, ...rest } = change;
            if (footprint) swaps[ref] = { footprint };
            if (Object.keys(rest).length) now[ref] = rest;
          }
          if (Object.keys(now).length) k.patch(now);
        }
        const connected = {};
        const open = [];
        if (sync.matched.length) {
          k.apply("sheet.autoplace_pins", { id });
          const now = k.query("sheet.pin_sync", { id });
          for (const name of Object.keys(spec.pins ?? {})) if (!now.matched.some((pin) => pin.text === name)) throw fail(`${source.sheet} has no pin ${name}: its pins are ${now.matched.map((pin) => pin.text).join(", ")}`);
          for (const pin of now.matched) {
            let target = spec.pins?.[pin.text];
            if (target === undefined) { open.push(pin.text); continue; }
            const onPart = /^([^:.]+)[:.]([^:.]+)$/.exec(target);
            const part = onPart && pins().find((row) => row.ref === onPart[1] && (row.pin === onPart[2] || row.name === onPart[2]));
            const left = pin.at[0] === now.at[0];
            let net = part ? part.net : String(target);
            const fresh = part && (loose(net) || automatic(net));
            if (fresh) net = `${copy}_${pin.text}`;
            const powered = k.find({ kind: "power", limit: 100000 }).some((row) => row.value === bare(net)) || (part && !fresh && !net.startsWith("/"));
            const kind = powered ? "global_label" : "label";
            if (fresh) {
              dropFlags(parent, [[nm(part.x), nm(part.y)]]);
              label(parent, kind, bare(net), `${part.ref}:${part.pin}`);
            }
            label(parent, kind, bare(net), pin.at, { orientation: left ? "left" : "right" });
            connected[pin.text] = part ? `${target} (${bare(net)})` : target;
          }
        }
        made.push({ name: copy, path, refs, spec });
        report.push({ sheet: copy, ...(own ? { file } : {}), refs: [...refs.values()].join(" "), ...(Object.keys(connected).length ? { pins: connected } : {}), ...(open.length ? { unconnected_pins: open } : {}) });
      }
      const result = { source: source.sheet, ...(extra.pins ? { made_sheet: { pins: extra.pins } } : {}), copies: report };
      if (options.board !== false && k.summary().board) Object.assign(result, layout(source, new Set(rows.map((row) => row.ref)), made, { ...options, ...extra }));
      if (Object.keys(swaps).length) {
        k.patch(swaps);
        if (result.offsets_mm) {
          k.apply("board.update_from_schematic", { replace_footprints: true, references: Object.keys(swaps) });
          result.swapped_in_place = Object.keys(swaps);
        }
      }
      const erc = k.erc();
      result.erc = { errors: erc.errors, warnings: erc.warnings, ...(erc.errors ? { first: (erc.violations ?? []).filter((one) => one.severity === "error").slice(0, 4).map((one) => `${one.message}: ${(one.items ?? []).map((item) => item.text).join("; ")}`) } : {}) };
      return result;
    };
  };
})();
