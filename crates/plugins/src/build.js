"use strict";
(() => {
  const k = globalThis.kelvin;
  const shown = (value) => (typeof value === "string" ? value : JSON.stringify(value) ?? String(value));
  const causeOf = (error) => (error && typeof error === "object" ? error.cause || error.message || String(error) : String(error));
  const isObject = (value) => typeof value === "object" && value !== null && !Array.isArray(value);
  const round100 = (nm) => Math.round(nm / 100) * 100;
  const mm100 = (mm) => round100(Math.round(mm * 1e6));
  const railByName = (name) => name === "GND" || name === "VCC" || name === "VDD" || name === "VBUS" || name === "+5V" || name === "+3V3" || /^\+[0-9]+V[0-9]*$/.test(name);
  const prefixOf = (ref) => (String(ref).match(/^[A-Za-z]+/) || [""])[0].toUpperCase();
  const rankOf = (ref) => {
    const prefix = prefixOf(ref);
    if (String(ref).toUpperCase().startsWith("USB")) return 1;
    if (prefix === "U") return 0;
    if (prefix === "J" || prefix === "P") return 1;
    if (prefix === "R") return 2;
    if (prefix === "C") return 3;
    return 4;
  };
  const natural = (a, b) => {
    const pa = /^([A-Za-z]+)([0-9]+)$/.exec(a);
    const pb = /^([A-Za-z]+)([0-9]+)$/.exec(b);
    if (pa && pb && pa[1].toUpperCase() === pb[1].toUpperCase()) return Number(pa[2]) - Number(pb[2]) || a.localeCompare(b);
    return a.localeCompare(b);
  };
  const byClass = (a, b) => rankOf(a.ref) - rankOf(b.ref) || natural(a.ref, b.ref);
  const PAPERS = [["A4", 297, 210], ["A3", 420, 297], ["A2", 594, 420], ["A1", 841, 594], ["A0", 1189, 841]];
  const textMm = (text) => String(text).length * 1.1;
  const grid = (mm) => mm100(Math.round(mm / 1.27) * 1.27);
  const powerAngle = (name, side) => (/GND|VSS|VEE|Earth|^-/i.test(name) ? { left: 270, right: 90, top: 180, bottom: 0 } : { left: 90, right: 270, top: 0, bottom: 180 })[side];
  const shelve = (boxes, top) => {
    let found;
    for (const [paper, width, height] of PAPERS) {
      let x = 12, y = top, tall = 0, fits = true;
      const spots = boxes.map(([w, h]) => {
        const blocked = () => x + w > width - 12 || (x + w > width - 120 && y + h > height - 46);
        if (x > 12 && blocked()) {
          x = 12;
          y += tall + 5;
          tall = 0;
        }
        if (blocked() || y + h > height - 12) fits = false;
        const spot = [x, y];
        x += w + 5;
        tall = Math.max(tall, h);
        return spot;
      });
      found = { paper, spots };
      if (fits) break;
    }
    return found;
  };
  const logicalNumbers = (number) => {
    if (!number.startsWith("[") || !number.endsWith("]")) return [number];
    const logical = [];
    for (const piece of number.slice(1, -1).split(",")) {
      const part = piece.trim();
      if (!part) continue;
      const dash = part.indexOf("-");
      if (dash < 0) {
        logical.push(part);
        continue;
      }
      const from = /^(.*?)([0-9]+)$/.exec(part.slice(0, dash).trim());
      const to = /^(.*?)([0-9]+)$/.exec(part.slice(dash + 1).trim());
      if (!from || !to || from[1] !== to[1] || Number(from[2]) > Number(to[2]) || Number(to[2]) > 2147483647) return [number];
      for (let value = Number(from[2]); value <= Number(to[2]); value += 1) logical.push(`${from[1]}${value}`);
    }
    return logical.length ? logical : [number];
  };

  const segmentsOf = (name) => {
    const parts = [];
    let depth = 0;
    let from = 0;
    for (let at = 0; at < name.length; at += 1) {
      if (name[at] === "{") depth += 1;
      else if (name[at] === "}" && depth > 0) depth -= 1;
      else if (name[at] === "/" && depth === 0) {
        parts.push(name.slice(from, at));
        from = at + 1;
      }
    }
    parts.push(name.slice(from));
    const named = parts.filter((part) => part);
    return named.length > 1 ? named : [];
  };
  const bare = (text) => String(text).toLowerCase().replace(/~\{([^}]*)\}/g, "$1").replace(/^[~/]+/, "");
  const editDistance = (a, b) => {
    const row = Array.from({ length: b.length + 1 }, (_, i) => i);
    for (let i = 1; i <= a.length; i += 1) {
      let diagonal = row[0];
      row[0] = i;
      for (let j = 1; j <= b.length; j += 1) {
        const above = row[j];
        row[j] = Math.min(above + 1, row[j - 1] + 1, diagonal + (a[i - 1] === b[j - 1] ? 0 : 1));
        diagonal = above;
      }
    }
    return row[b.length];
  };
  const pinsForToken = (pins, token) => {
    let found = pins.filter((pin) => pin.n === token || logicalNumbers(pin.n).includes(token));
    if (!found.length) found = pins.filter((pin) => pin.name === token && token !== "");
    if (!found.length && token) {
      const lower = token.toLowerCase();
      found = pins.filter((pin) => (pin.name || "").toLowerCase() === lower);
      if (!found.length) found = pins.filter((pin) => segmentsOf(pin.name || "").some((segment) => segment.toLowerCase() === lower));
    }
    return found;
  };
  const pinLabel = (pin) => (pin.name ? `${pin.n} ${pin.name}` : String(pin.n));
  const pinsShown = (found, token) => {
    const named = found.some((pin) => pin.name !== token);
    return found.map((pin) => (named && pin.name ? `${pin.n} (${pin.name})` : pin.n)).join(", ");
  };
  const nearestPins = (pins, token, count = 3) => {
    const want = bare(token);
    if (!want) return [];
    const numeric = /^[0-9]+$/.test(want);
    const reach = Math.max(1, Math.floor(want.length / 3));
    const rate = (key) => {
      if (!key) return Infinity;
      if (key === want) return 0;
      if (want.length > 1 && key.length > 1 && (key.startsWith(want) || want.startsWith(key))) return 1;
      if (want.length > 2 && key.includes(want)) return 2;
      const distance = want.length > 2 ? editDistance(want, key) : Infinity;
      return distance <= reach ? 3 + distance : Infinity;
    };
    const scored = [];
    for (const pin of pins) {
      const numbers = logicalNumbers(pin.n).map(bare);
      const name = pin.name || "";
      let best = Infinity;
      if (numeric) {
        for (const key of numbers) {
          if (/^[0-9]+$/.test(key) && Math.abs(Number(key) - Number(want)) <= 3) best = Math.min(best, 20 + Math.abs(Number(key) - Number(want)));
        }
      } else {
        for (const key of [...numbers, bare(name), ...segmentsOf(name).map(bare)]) best = Math.min(best, rate(key));
      }
      if (best < Infinity) scored.push({ pin, best });
    }
    const order = (a, b) => a.best - b.best || String(a.pin.n).localeCompare(String(b.pin.n), undefined, { numeric: true });
    return scored.sort(order).slice(0, count).map((one) => one.pin);
  };
  const relaxedFind = (text, kind) => {
    let found = k.lib.find(text, { kind, limit: 5 });
    let searched = text;
    for (let tries = 0; !found.hits.length && tries < 2; tries += 1) {
      const cut = Math.max(searched.lastIndexOf("-"), searched.lastIndexOf("_"));
      if (cut < 4) break;
      searched = searched.slice(0, cut);
      found = k.lib.find(searched, { kind, limit: 5 });
    }
    if (searched !== text && found.hits.length) {
      const want = bare(text);
      const away = (hit) => editDistance(want, bare(hit.id.split(":").pop()));
      found = { ...found, hits: [...found.hits].sort((a, b) => away(a) - away(b)) };
    }
    return { found, searched };
  };
  const footprintFits = (symbol, text) => {
    let found = k.lib.find(text, { kind: "footprint", for: symbol, limit: 5 });
    let widened = false;
    if (!found.total && text && found.filters?.length) {
      found = k.lib.find("", { kind: "footprint", for: symbol, limit: 5 });
      widened = found.total > 0;
    }
    const fits = { candidates: found.hits.map((hit) => hit.id), total: found.total };
    if (found.filters?.length) fits.filters = found.filters;
    if (found.filter_pins) fits.pads = found.filter_pins;
    if (widened) fits.widened = `no footprint name contains ${JSON.stringify(text)}; these fit the symbol's footprint filters and pad count`;
    if (found.unread?.length) fits.unread = found.unread;
    if (found.note) fits.note = found.note;
    return fits;
  };

  const symbolPins = (symbol) => k.query("library.item", {kind:"symbol", lib_id:symbol}).item.pin_list
    .filter(pin => pin.body_style <= 1)
    .map(pin => ({n:pin.number, name:pin.name === "~" ? "" : pin.name, kind:pin.type, unit:pin.unit}));
  const copperPads = (id) => new Set(k.query("library.item", {kind:"footprint", lib_id:id}).item.pads
    .filter(p => p.number && p.type !== "np_thru_hole" && p.layers.some(layer => layer.endsWith(".Cu"))).map(p => p.number));

  const resolve = (needs, options = {}) => {
    if (!isObject(options) || Object.keys(options).some(key => key !== "pins")
        || (options.pins !== undefined && (!Array.isArray(options.pins) || !Array.from(options.pins).every(v => typeof v === "string" && v.trim())))) {
      throw new KelvinError({error:"bad arguments", target:"kelvin.lib.resolve", cause:"pins must list pin names or numbers as strings", hint:'Use {pins:["EN","1"]} or {pins:[]} for package checks only. A name may be one whole slash-separated part of a pin name, such as XTAL1 for XTAL1/PB6.'});
    }
    if (typeof needs === "string" || isObject(needs)) needs = [needs];
    if (!Array.isArray(needs) || !needs.length || needs.length > 32) {
      throw new KelvinError({error:"bad arguments", target:"kelvin.lib.resolve", cause:"expected 1 to 32 part requests", hint:'return kelvin.lib.resolve(["Device:R",{pick:"cap 1uF 0603"}])'});
    }
    return needs.map(need => {
      const row = {need};
      try {
        const word = s => typeof s === "string" && s.trim().length > 0;
        let request = typeof need === "string" ? {symbol:need} : need;
        const assigned = isObject(need) && Object.hasOwn(need, "ref");
        if (assigned) {
          if (Object.keys(need).length !== 1 || !word(need.ref) || /[*?]/.test(need.ref)) {
            return {...row, status:"error", error:'Use one exact schematic reference, e.g. {ref:"R1"}, without other keys.'};
          }
          const matches = k.find({kind:"symbol", ref:need.ref, fields:["ref","value","lib","unit","footprint"], limit:256});
          const one = matches[0];
          if (!one || one.ref !== need.ref) return {...row, status:"error", error:"No schematic part has reference " + need.ref};
          const units = new Set(matches.map(m => m.unit));
          if (matches.matches !== units.size || matches.some(m => m.ref !== one.ref || m.lib !== one.lib || m.footprint !== one.footprint || m.value !== one.value)) {
            return {...row, status:"error", error:need.ref + " is ambiguous. Check its instances with kelvin.find({kind:'symbol', fields:['*']})."};
          }
          request = {symbol:one.lib, ...(one.footprint ? {footprint:one.footprint} : {})};
          row.value = one.value;
        }
        if (!isObject(request) || Object.keys(request).some(key => !["symbol","footprint","pick","footprint_query"].includes(key) || !word(request[key]))
            || word(request.symbol) === word(request.pick) || (request.footprint_query && (request.footprint || request.pick))) {
          return {...row, status:"error", error:"Give symbol or pick with an optional footprint, or symbol with footprint_query to list choices."};
        }
        const picked = request.pick ? k.lib.pick(request.pick) : undefined;
        let id = request.symbol || picked.symbol;
        if (!id.includes(":")) {
          const {found, searched} = relaxedFind(id, "symbol");
          const exact = found.hits.filter(h => h.id.split(":").pop() === id);
          if (exact.length !== 1 || found.next_from !== undefined || found.unread?.length) {
            return {...row, status:"choose", candidates:found.hits.map(h => h.id), total:found.total, unread:found.unread, note:found.note, ...(searched !== id ? {searched_as:searched} : {})};
          }
          id = exact[0].id;
        }
        const card = k.lib.symbol(id);
        row.symbol = id;
        if (picked?.value) row.value = picked.value;
        const all = symbolPins(id);
        row.pins = all.map(({n, name, kind, unit}) => ({number:n, name, kind, ...(card.units > 1 ? {unit} : {})}));
        const numbers = row.pins.map(pin => logicalNumbers(pin.number));
        const pins = new Set(numbers.flat());
        if (options.pins !== undefined) {
          const wanted = new Set(options.pins);
          const missing = new Set(wanted);
          row.pin_count = row.pins.length;
          const kept = new Set();
          row.pins.forEach((pin, i) => {
            const matches = [pin.name, pin.number, ...numbers[i]].filter(key => wanted.has(key));
            for (const key of matches) missing.delete(key);
            if (matches.length) kept.add(i);
          });
          const closest = {};
          for (const key of [...missing]) {
            const found = pinsForToken(all, key);
            if (found.length === 1) {
              kept.add(all.indexOf(found[0]));
              missing.delete(key);
            } else {
              const near = found.length ? found : nearestPins(all, key);
              if (near.length) closest[key] = near.slice(0, 3).map(pinLabel);
            }
          }
          row.pins = row.pins.filter((pin, i) => kept.has(i));
          if (missing.size) {
            row.unmatched = [...missing];
            if (Object.keys(closest).length) row.unmatched_closest = closest;
          }
        }
        row.footprint = assigned ? request.footprint : request.footprint || picked?.footprint || card.footprint;
        if (request.footprint_query || !row.footprint) {
          delete row.footprint;
          return {...row, status:"needs_footprint", ...footprintFits(id, request.footprint_query || id.split(":").pop())};
        }
        let fp;
        try {
          fp = k.lib.footprint(row.footprint);
        } catch (e) {
          const fit = footprintFits(id, "");
          return {...row, status:"error", error:causeOf(e), hint:e.hint, ...(fit.filters ? {fit} : {})};
        }
        row.footprint_source = assigned ? "schematic" : request.footprint ? "request" : picked?.footprint ? "pick" : "symbol";
        row.courtyard_mm = fp.courtyard_mm;
        if (fp.notes?.length) row.notes = fp.notes;
        if (fp.guide_lines?.length) row.guide_lines = fp.guide_lines;
        if (fp.guide_lines_more) row.guide_lines_more = fp.guide_lines_more;
        if (fp.keepouts?.length) row.keepouts = fp.keepouts;
        if (fp.keepouts_more) row.keepouts_more = fp.keepouts_more;
        const pads = copperPads(row.footprint);
        row.missing_pads = [...pins].filter(n => !pads.has(n));
        row.extra_pads = [...pads].filter(n => !pins.has(n));
        row.status = !pins.size || !pads.size ? "unchecked" : row.missing_pads.length || row.extra_pads.length ? "mismatch" : "numbers_match";
        return row;
      } catch (e) {
        return {...row, status:"error", error:causeOf(e), hint:e.hint};
      }
    });
  };

  const HOLE_SYMBOL = "Mechanical:MountingHole";
  const BOARD_KEYS = ["place", "size_mm", "holes", "anchors_mm", "preferred_mm", "preferred_max_shift_mm", "keepouts"];
  const BOARD_ADVICE = [
    [/width|height|^size|dimension/i, "write size_mm: [width, height]"],
    [/outline|shape|polygon/i, "draw it with kelvin.board.setOutline before build"],
    [/keep.?out|rule.?area|antenna/i, "write keepouts: [{name, box_mm, layers, forbids}]"],
    [/prefer|near|approx|close/i, "write preferred_mm: {U1: [x, y]} for a soft point, or anchors_mm for an exact one"],
    [/anchor|position|fixed/i, "write anchors_mm: {J1: [x, y]}"],
    [/hole/i, "write holes: 4"],
    [/place/i, 'write place: "auto"'],
    [/pour|zone|ground/i, "use the top-level finish: {pour: {net, layers}}"],
    [/route|finish/i, "use the top-level finish: true"],
    [/layer|stackup|thick/i, "set up the board before build"],
  ];
  const KEEPOUT_KEYS = ["name", "box_mm", "layers", "forbids"];
  const FORBIDS = { tracks: "keepout_tracks", vias: "keepout_vias", pads: "keepout_pads", copperpour: "keepout_zone_fills", footprints: "keepout_footprints" };
  const sexpr = (text) => {
    const tokens = text.match(/[()]|"(?:[^"\\]|\\.)*"|[^\s()"]+/g) || [];
    let at = 0;
    const read = () => {
      const token = tokens[at++];
      if (token !== "(") return token;
      const list = [];
      while (at < tokens.length && tokens[at] !== ")") list.push(read());
      at += 1;
      return list;
    };
    return read();
  };
  const under = (node, tag) => node.filter((one) => Array.isArray(one) && one[0] === tag);
  const ruleAreas = (text, copper) => {
    const root = sexpr(text);
    return (root[0] === "zone" ? [root] : under(root, "zone")).flatMap((zone) => {
      const keepout = under(zone, "keepout")[0];
      if (!keepout) return [];
      const polygons = under(zone, "polygon");
      const corners = [];
      const visit = (node) => {
        if (!Array.isArray(node)) return;
        if (["xy", "start", "mid", "end"].includes(node[0])) corners.push([Math.round(node[1] * 1e6), Math.round(node[2] * 1e6)]);
        else node.forEach(visit);
      };
      polygons.forEach(visit);
      const layers = (under(zone, "layers")[0] || under(zone, "layer")[0] || []).slice(1)
        .map((name) => name.replace(/^"|"$/g, ""))
        .flatMap((name) => (name === "*.Cu" ? copper : name === "F&B.Cu" ? ["F.Cu", "B.Cu"] : [name]));
      const forbids = Object.keys(FORBIDS).filter((flag) => under(keepout, flag)[0]?.[1] === "not_allowed");
      return [{ layers, forbids, corners, polygons: polygons.length }];
    });
  };
  const barring = (areas, label) => areas
    .filter((area) => area.corners.length && ["footprints", "pads", "tracks"].some((flag) => area.forbids.includes(flag)))
    .map(({ layers, forbids, corners }) => ({
      label, layers, illegal: forbids.includes("footprints") || forbids.includes("pads"),
      x1: Math.min(...corners.map(([x]) => x)) / 1e6, y1: Math.min(...corners.map(([, y]) => y)) / 1e6,
      x2: Math.max(...corners.map(([x]) => x)) / 1e6, y2: Math.max(...corners.map(([, y]) => y)) / 1e6,
    }));
  const meets = (a, b) => a.x1 < b.x2 && b.x1 < a.x2 && a.y1 < b.y2 && b.y1 < a.y2;
  const bars = (area, held) => meets(area, held) && area.layers.some((layer) => held.through ? layer.endsWith(".Cu") : layer === held.layer);
  const sameSet = (a, b) => a.length === b.length && a.every((one) => b.includes(one));
  const isRectangle = (area, [x1, y1, x2, y2]) => area.polygons === 1 && area.corners.length === 4
    && [[x1, y1], [x2, y1], [x2, y2], [x1, y2]].every(([x, y]) => area.corners.some((corner) => corner[0] === x && corner[1] === y))
    && area.corners.every((corner, index) => {
      const next = area.corners[(index + 1) % 4];
      return (corner[0] === next[0]) !== (corner[1] === next[1]);
    });
  const ruleAreaRows = () => [...k.find({ kind: "zone", fields: ["id", "name", "keepout"], limit: 1000000 })].filter((zone) => zone.keepout);
  const keepoutsOf = (given, outlineMm, problem) => {
    if (given === undefined || given === null) return [];
    const example = '{name: "ANT", box_mm: [100, 100, 118, 106], layers: ["F.Cu", "B.Cu"], forbids: ["tracks", "vias", "copperpour"]}';
    if (!Array.isArray(given) || given.length > 32) {
      problem({ part: "board", why: `board.keepouts is ${Array.isArray(given) ? `${given.length} entries` : shown(given)}`, fix: `give a list of at most 32, such as [${example}]` });
      return [];
    }
    const copper = k.summary().board?.copper ?? [];
    const held = given.length ? ruleAreaRows() : [];
    const keepouts = [];
    for (const [index, raw] of given.entries()) {
      const wrong = (why, fix) => problem({ part: "board", why: `board.keepouts[${index}] ${why}`, fix });
      if (!isObject(raw)) {
        wrong(`is ${shown(raw)}`, `write ${example}`);
        continue;
      }
      const extra = Object.keys(raw).filter((key) => !KEEPOUT_KEYS.includes(key) && raw[key] !== undefined);
      if (extra.length) {
        wrong(`has unsupported ${extra.join(", ")}`, `a keepout takes only ${KEEPOUT_KEYS.join(", ")}; it is one rectangle and forbids lists what it blocks`);
        continue;
      }
      const { name, box_mm: box, layers, forbids } = raw;
      const listOf = (value, allowed) => Array.isArray(value) && value.length > 0 && new Set(value).size === value.length && Array.from(value).every((one) => allowed.includes(one));
      const corners = Array.isArray(box) && box.length === 4 && Array.from(box).every((v) => Number.isFinite(v) && Math.abs(v) <= 2000) ? box.map((v) => Math.round(v * 1e6)) : null;
      if (typeof name !== "string" || !name || name !== name.trim() || /[\u0000-\u001f]/.test(name)) wrong(`name is ${shown(name)}`, "give a name without outer spaces, such as \"ANT\"");
      else if (keepouts.some((one) => one.name === name)) wrong(`repeats the name ${shown(name)}`, "give each keepout its own name");
      else if (!corners || corners[0] >= corners[2] || corners[1] >= corners[3]) wrong(`box_mm is ${shown(box)}`, "give [left, top, right, bottom] in absolute board mm, with left < right and top < bottom");
      else if (!listOf(layers, copper)) wrong(`layers is ${shown(layers)}`, `choose distinct copper layers from ${copper.join(", ")}`);
      else if (!listOf(forbids, Object.keys(FORBIDS))) wrong(`forbids is ${shown(forbids)}`, `choose distinct values from ${Object.keys(FORBIDS).join(", ")}`);
      else if (outlineMm && !(box[0] < outlineMm[2] && box[2] > outlineMm[0] && box[1] < outlineMm[3] && box[3] > outlineMm[1])) wrong(`box_mm ${shown(box)} is wholly outside the board`, `box_mm is in absolute board mm; the outline spans ${shown(outlineMm)}`);
      else {
        const same = held.filter((zone) => zone.name === name);
        const found = same.length === 1 ? ruleAreas(k.query("item", { id: same[0].id }).text, copper)[0] : null;
        if (same.length > 1) wrong(`names ${shown(name)}, which ${same.length} rule areas on the board already have`, "rename or delete the extra rule areas first");
        else if (found && !(isRectangle(found, corners) && sameSet(found.layers, layers) && sameSet(found.forbids, forbids))) {
          const xs = found.corners.map(([x]) => x / 1e6), ys = found.corners.map(([, y]) => y / 1e6);
          wrong(`differs from the rule area ${shown(name)} already on the board (bounds ${shown([Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)])}, ${found.corners.length} corners, layers ${shown(found.layers)}, forbids ${shown(found.forbids)})`, "build never edits a rule area: give its present values, use another name, or delete it first");
        } else keepouts.push({ name, corners, layers, forbids, kept: Boolean(found) });
      }
    }
    return keepouts;
  };

  const connectedMoves = ({ free, moves, rects, rectAt, gap, fits, clash, poured, nearTarget }) => {
    const nets = new Map();
    const counts = new Map();
    const pins = new Map();
    for (const pad of k.pads()) {
      counts.set(pad.reference, (counts.get(pad.reference) ?? 0) + 1);
      if (!pad.net || pad.net === poured || pad.net.startsWith("unconnected-")) continue;
      if (!nets.has(pad.net)) nets.set(pad.net, []);
      if (!pins.has(pad.reference)) pins.set(pad.reference, []);
      const point = { ref: pad.reference, number: pad.number, x: pad.x / 1e6, y: pad.y / 1e6, net: nets.get(pad.net) };
      point.net.push(point);
      pins.get(point.ref).push(point);
    }
    const turn = (x, y, n) => n === 1 ? [y, -x] : n === 2 ? [-x, -y] : n === 3 ? [-y, x] : [x, y];
    const distance = (x, y) => Math.max(x, y) + (Math.SQRT2 - 1) * Math.min(x, y);
    const moved = new Map();
    let costBefore = 0, costAfter = 0;
    for (let pass = 0; pass < 2; pass++) {
      for (const { ref } of free) {
        if (counts.get(ref) !== 2) continue;
        const target = nearTarget.get(ref);
        const links = [];
        for (const from of pins.get(ref) ?? []) {
          const found = from.net.filter(p => p.ref !== ref);
          const d = p => Math.hypot(from.x - p.x, from.y - p.y);
          const must = target && found.find(p => p.ref === target.ref && String(p.number) === String(target.number));
          const to = must || found.reduce((a, b) => !a || d(b) < d(a) ? b : a, null);
          if (to) links.push({ from, to, weight: 1 / Math.sqrt(found.length), radius: must ? d(to) : Infinity });
        }
        if (!links.length) continue;
        const index = rects.findIndex(r => r.ref === ref);
        const [old] = rects.splice(index, 1);
        const w = old.x2 - old.x1, h = old.y2 - old.y1;
        const cx = old.x1 + w / 2, cy = old.y1 + h / 2;
        let chosen, initial, best;
        for (let n = 0; n < 4; n++) {
          const width = n % 2 ? h : w, height = n % 2 ? w : h;
          const edges = links.map(({ from, to, weight, radius }) => {
            const [dx, dy] = turn(from.x - cx, from.y - cy, n);
            return { x: to.x - dx, y: to.y - dy, weight, radius };
          });
          const cost = (x, y) => {
            let sum = 0;
            for (const e of edges) {
              const dx = Math.abs(x - e.x), dy = Math.abs(y - e.y);
              if (dx * dx + dy * dy > e.radius ** 2 + 1e-9) return Infinity;
              sum += e.weight * distance(dx, dy);
            }
            return sum;
          };
          if (n === 0) {
            initial = cost(cx, cy);
            best = initial - 0.3;
          }
          const axis = (key, center, span) => {
            const sites = new Set([center]);
            for (const e of edges) sites.add(e[key]);
            for (const r of rects) {
              sites.add(r[key + "1"] - span / 2 - gap - 0.01);
              sites.add(r[key + "2"] + span / 2 + gap + 0.01);
            }
            const score = v => edges.reduce((s, e) => s + e.weight * Math.abs(v - e[key]), 0);
            return [...sites].map(v => [v, score(v)]).sort((a, b) => a[1] - b[1]).slice(0, 12);
          };
          const xs = axis("x", cx, width), ys = axis("y", cy, height);
          for (const [x] of xs) for (const [y] of ys) {
            const score = cost(x, y);
            if (score >= best) continue;
            const padded = rectAt(width + 2 * gap, height + 2 * gap, x, y);
            if (!fits(padded) || clash(ref, padded, x, y)) continue;
            chosen = { x, y, n, width, height };
            best = score;
          }
        }
        costBefore += initial;
        costAfter += chosen ? best : initial;
        if (chosen) {
          const { x, y, n, width, height } = chosen;
          const rotate = p => {
            const [dx, dy] = turn(p.x - cx, p.y - cy, n);
            return { x: x + dx, y: y + dy };
          };
          for (const p of pins.get(ref)) Object.assign(p, rotate(p));
          const move = moved.get(ref) ?? moves.find(m => m.ref === ref);
          moved.set(ref, { ref, ...rotate(move), angle: (move.angle + n * 90) % 360 });
          Object.assign(old, rectAt(width, height, x, y));
        }
        rects.push(old);
      }
    }
    return costAfter < 0.9 * costBefore ? [...moved.values()].map(movePart) : [];
  };

  const movePart = move => ({
    command: "board.set_footprint_properties",
    args: { selection: [move.ref], x: Math.round(move.x * 1e6), y: Math.round(move.y * 1e6), orientation: move.angle },
  });

  const libraryRules = new Set(["lib_footprint_issues", "lib_footprint_mismatch"]);

  const build = (spec, pourForBuild, copperState) => {
    const problems = [];
    const problem = (entry) => {
      if (problems.length < 100) problems.push(entry);
    };
    if (!isObject(spec)) return { error: "spec", problems: [{ part: "spec", why: `expected an object of parts and nets, found ${shown(spec)}`, fix: 'kelvin.build({parts: [{ref: "R1", pick: "res 10k 0603"}], nets: {"+3V3": ["R1.1", "U1.3"]}})' }] };
    const checkKeys = (row, at, part, allowed) => {
      for (const field of Object.keys(row)) {
        if (row[field] === undefined || allowed.includes(field)) continue;
        if (row === spec && BOARD_KEYS.includes(field)) {
          problem({ part, field, why: `${field} is not a top-level key`, fix: `write board: {${field}: ...}` });
          continue;
        }
        const near = field.length > 16 ? [] : allowed.filter(key => editDistance(field.toLowerCase(), key) <= (field.length > 4 ? 2 : 1));
        const fix = near.length === 1 ? `Did you mean ${near[0]}?` : `${at} takes only ${allowed.join(", ")}`;
        problem({ part, field, why: `${at}.${field} is not supported`, fix });
      }
    };
    checkKeys(spec, "spec", "spec", ["parts", "nets", "rails", "ignore", "unused", "board", "finish", "dry_run"]);
    const cards = new Map();
    const cardOf = (symbol) => {
      if (cards.has(symbol)) return cards.get(symbol);
      let card = null;
      try {
        card = k.lib.symbol(symbol);
      } catch (error) {
        card = { failed: causeOf(error), choices: Array.isArray(error?.candidates) ? error.candidates.slice(0, 5) : [] };
      }
      if (!card.failed) {
        card.sides = card.pins;
        card.pins = symbolPins(symbol);
      }
      cards.set(symbol, card);
      return card;
    };
    const powerCards = new Map();
    const powerOf = (net) => {
      if (powerCards.has(net)) return powerCards.get(net);
      let found = null;
      try {
        found = k.lib.symbol(`power:${net}`).id;
      } catch {
        found = null;
      }
      powerCards.set(net, found);
      return found;
    };
    const parts = [];
    const partsByRef = new Map();
    if (!Array.isArray(spec.parts) || spec.parts.length === 0) {
      problem({ part: "spec", why: "parts is missing or empty", fix: 'give parts: [{ref: "U1", symbol: "Device:R"}] or {ref: "R1", pick: "res 10k 0603"}' });
    }
    const existingByRef = new Map();
    for (const row of k.find({ kind: "symbol", fields: ["ref", "lib", "value", "footprint"], limit: 1000000 })) {
      if (!existingByRef.has(row.ref)) existingByRef.set(row.ref, []);
      existingByRef.get(row.ref).push(row);
    }
    for (const [index, raw] of (Array.isArray(spec.parts) ? spec.parts : []).entries()) {
      const at = `parts[${index}]`;
      if (!isObject(raw)) {
        problem({ part: at, why: `expected an object with ref and symbol or pick, found ${shown(raw)}`, fix: '{ref: "R1", pick: "res 10k 0603"}' });
        continue;
      }
      const ref = raw.ref;
      checkKeys(raw, at, typeof ref === "string" && ref || at, ["ref", "pick", "symbol", "value", "footprint"]);
      if (typeof ref !== "string" || !/^[A-Za-z][A-Za-z0-9_]*$/.test(ref)) {
        problem({ part: typeof ref === "string" && ref ? ref : at, why: `${shown(ref)} is not a reference such as R1`, fix: 'write ref: "R1"' });
        continue;
      }
      if (partsByRef.has(ref)) {
        problem({ part: ref, why: `${ref} is listed twice in parts`, fix: "give each part its own ref" });
        continue;
      }
      const part = { ref, symbol: null, footprint: "", value: "", card: null, kept: false, blocked: false };
      partsByRef.set(ref, part);
      parts.push(part);
      for (const field of ["symbol", "footprint", "value"]) {
        if (raw[field] == null || typeof raw[field] === "string" || field === "value" && Number.isFinite(raw.value)) continue;
        const fix = field === "value" ? 'Set value to text such as "4.7k" or a finite number.' : `Give a ${field} identifier as text, Library:Name.`;
        problem({ part: ref, field, why: `${at}.${field} is ${shown(raw[field])}`, fix });
        part.blocked = true;
      }
      if (part.blocked) continue;
      let picked = null;
      if (raw.pick !== undefined && raw.pick !== null) {
        if (typeof raw.pick !== "string" || !raw.pick.trim()) {
          problem({ part: ref, why: `pick is ${shown(raw.pick)}`, fix: 'write a need such as "cap 100nF 0603", or give symbol instead' });
          part.blocked = true;
          continue;
        }
        try {
          picked = k.lib.pick(raw.pick);
        } catch (error) {
          problem({ part: ref, why: `pick ${shown(raw.pick)}: ${causeOf(error)}`, fix: `${Array.isArray(error?.candidates) && error.candidates.length ? `closest: ${error.candidates.slice(0, 5).join(", ")}; ` : ""}give symbol for ${ref} instead, such as {ref: "${ref}", symbol: "Device:R"}` });
          part.blocked = true;
          continue;
        }
      }
      const symbol = typeof raw.symbol === "string" && raw.symbol ? raw.symbol : picked && picked.symbol;
      if (!symbol) {
        problem({ part: ref, why: `${ref} has neither symbol nor pick`, fix: `{ref: "${ref}", symbol: "Device:R"} or {ref: "${ref}", pick: "res 10k 0603"}` });
        part.blocked = true;
        continue;
      }
      part.symbol = symbol;
      const card = cardOf(symbol);
      if (card.failed) {
        problem({ part: ref, why: `symbol ${symbol} is not in the libraries: ${card.failed}`, fix: card.choices.length ? `closest in the libraries: ${card.choices.join(", ")}; kelvin.lib.find(${JSON.stringify(symbol.split(":").pop())}, {kind: "symbol"}) lists more` : `kelvin.lib.find(${JSON.stringify(symbol.split(":").pop())}, {kind: "symbol"}) lists close names` });
        part.blocked = true;
        continue;
      }
      part.card = card;
      part.footprint = raw.footprint != null ? raw.footprint : picked ? picked.footprint || card.footprint || "" : card.footprint || "";
      part.value = raw.value != null ? String(raw.value) : picked ? picked.value || "" : "";
      const existing = existingByRef.get(ref) || [];
      if (existing.length) {
        const libs = [...new Set(existing.map(row => row.lib))];
        if (libs.length === 1 && libs[0] === symbol) {
          part.kept = true;
          for (const field of ["value", "footprint"]) {
            if (raw[field] == null && !picked?.[field]) continue;
            const requested = part[field];
            const mismatch = existing.find(row => (row[field] ?? "") !== requested);
            if (!mismatch) continue;
            const current = mismatch[field] ?? "";
            const change = field === "value"
              ? `kelvin.apply("symbol.set_fields",{edits:[{reference:"${ref}",field:"Value",value:${JSON.stringify(requested)}}]})`
              : `kelvin.apply("symbol.assign_footprints",{assignments:[{reference:"${ref}",footprint:${JSON.stringify(requested)}}]})`;
            problem({ part: ref, field, current, requested,
              why: `${ref} already has ${field} ${JSON.stringify(current)}, requested ${JSON.stringify(requested)}`,
              fix: `Match the schematic. To edit all units of ${ref}, review and run before build: ${change}` });
          }
        } else {
          problem({ part: ref, why: `${ref} already exists as ${libs.join(", ")} and the spec says ${symbol}`, fix: `delete the existing ${ref}, or change the spec ref or symbol for ${ref}` });
          part.blocked = true;
        }
      }
    }

    const resolvePin = (part, token) => pinsForToken(part.card.pins || [], token);
    const pinFix = (part, token) => {
      const pins = part.card.pins || [];
      const close = nearestPins(pins, token);
      const lists = `kelvin.lib.symbol(${JSON.stringify(part.symbol)}) lists them all`;
      if (close.length) return `the closest pins of ${part.symbol} are ${close.map((pin) => `${part.ref}.${pin.n}${pin.name ? ` (${pin.name})` : ""}`).join(", ")}; ${lists}`;
      if (!pins.length) return `${part.symbol} has no pins; ${lists}`;
      return `use a pin of ${part.symbol} such as ${part.ref}.${pins[0].n} (pins: ${pins.slice(0, 8).map(pinLabel).join(", ")}${pins.length > 8 ? `, ... ${pins.length} in all` : ""}); ${lists}`;
    };
    const parseRefPin = (entry) => {
      if (typeof entry !== "string") return null;
      const match = /^([A-Za-z][A-Za-z0-9_]*)\.(.+)$/.exec(entry.trim());
      return match ? { ref: match[1], token: match[2] } : null;
    };

    let railsGiven = null;
    if (spec.rails !== undefined && spec.rails !== null) {
      if (!Array.isArray(spec.rails) || spec.rails.some((name) => typeof name !== "string" || !name)) {
        problem({ part: "spec", why: `rails is ${shown(spec.rails)}`, fix: 'write rails: ["+3V3", "GND"], or leave it out for the usual rail names' });
      } else {
        railsGiven = new Set(spec.rails.map((name) => name.replace(/^\/+/, "")));
      }
    }
    if (spec.unused !== undefined && spec.unused !== null && spec.unused !== "no_connect" && spec.unused !== "leave") {
      problem({ part: "spec", why: `unused is ${shown(spec.unused)}`, fix: 'write unused: "no_connect" (the default) or unused: "leave"' });
    }
    const ignoreResolved = new Set();
    if (spec.ignore !== undefined && spec.ignore !== null) {
      if (!Array.isArray(spec.ignore)) {
        problem({ part: "spec", why: `ignore is ${shown(spec.ignore)}`, fix: 'write ignore: ["U1.12"]' });
      } else {
        for (const entry of spec.ignore) {
          const parsed = parseRefPin(entry);
          if (!parsed) {
            problem({ part: "spec", why: `${shown(entry)} in ignore is not REF.PIN`, fix: 'write ignore entries as "U1.12"' });
            continue;
          }
          const part = partsByRef.get(parsed.ref);
          if (!part || !part.card) continue;
          const found = resolvePin(part, parsed.token);
          if (found.length === 1) ignoreResolved.add(`${part.ref}.${found[0].n}#${found[0].unit}`);
          else if (found.length > 1) problem({ part: part.ref, why: `${parsed.ref}.${parsed.token} in ignore matches pins ${pinsShown(found, parsed.token)}`, fix: `write the pin number in ignore, such as "${part.ref}.${found[0].n}"` });
          else problem({ part: part.ref, why: `${part.ref} has no pin ${shown(parsed.token)} for ignore`, fix: pinFix(part, parsed.token) });
        }
      }
    }

    const nets = [];
    const visited = new Map();
    const pads = new Map();
    if (spec.nets !== undefined && spec.nets !== null && !isObject(spec.nets)) {
      problem({ part: "spec", why: `nets is ${shown(spec.nets)}`, fix: 'write nets: {"EN": ["U1.45", "R1.2"]}' });
    }
    for (const [rawName, rawPins] of Object.entries(isObject(spec.nets) ? spec.nets : {})) {
      const name = rawName.replace(/^\/+/, "");
      if (!name) {
        problem({ net: rawName, why: "a net has no name", fix: 'write nets: {"EN": ["U1.45", "R1.2"]}' });
        continue;
      }
      const rail = railsGiven ? railsGiven.has(name) : railByName(name);
      const net = { name, rail, pins: [] };
      nets.push(net);
      if (!Array.isArray(rawPins)) {
        problem({ net: name, why: `net ${name} is ${shown(rawPins)}`, fix: `write "${name}": ["U1.3", "R1.1"]` });
        continue;
      }
      const inNet = new Map();
      let aliases = 0;
      for (const entry of rawPins) {
        const parsed = parseRefPin(entry);
        if (!parsed) {
          problem({ net: name, why: `${shown(entry)} is not REF.PIN`, fix: 'write pins as "U1.3" or "U1.EN"' });
          continue;
        }
        const part = partsByRef.get(parsed.ref);
        if (!part) {
          problem({ net: name, why: `${parsed.ref} in ${entry} is not one of the parts`, fix: `add ${parsed.ref} to parts, or fix the pin name` });
          continue;
        }
        if (!part.card) continue;
        const group = parsed.token.endsWith("[*]") && parsed.token.length > 3;
        const found = group ? part.card.pins.filter(pin => pin.name === parsed.token.slice(0, -3)) : resolvePin(part, parsed.token);
        if (!found.length) {
          problem({ net: name, why: `${part.ref} has no pin ${shown(parsed.token)}`, fix: pinFix(part, group ? parsed.token.slice(0, -3) : parsed.token) });
          continue;
        }
        if (found.length > 1 && !group) {
          problem({ net: name, why: `${part.ref}.${parsed.token} matches pins ${pinsShown(found, parsed.token)} of ${part.symbol}`, fix: `write a pin number such as "${part.ref}.${(found.find((pin) => pin.n !== parsed.token) || found[0]).n}"` + (found.every(pin => pin.name === parsed.token) ? `, or "${entry}[*]" for all of them` : "") });
          continue;
        }
        for (const pin of found) {
          const key = `${part.ref}.${pin.n}#${pin.unit}`;
          const logical = logicalNumbers(pin.n);
          const same = inNet.get(key);
          if (same) {
            if (logical.length > 1 && !same.has(parsed.token)) {
              same.add(parsed.token);
              aliases += 1;
            } else problem({ net: name, why: `${part.ref}.${pin.n} is listed twice in net ${name}`, fix: `list ${part.ref}.${pin.n} once` });
            continue;
          }
          if (visited.has(key)) {
            const other = visited.get(key);
            problem({ net: name, why: `${part.ref}.${pin.n} is already in net ${other}`, fix: "a pin joins one net; remove it from one of the two nets" });
            continue;
          }
          const taken = logical.find((number) => pads.has(`${part.ref}.${number}`) && pads.get(`${part.ref}.${number}`) !== name);
          if (taken !== undefined) {
            problem({ net: name, why: `pad ${taken} of ${part.ref} is already in net ${pads.get(`${part.ref}.${taken}`)} and ${part.ref}.${pin.n} also reaches it`, fix: "a pad joins one net; remove one of the two pins" });
            continue;
          }
          for (const number of logical) pads.set(`${part.ref}.${number}`, name);
          visited.set(key, name);
          inNet.set(key, new Set([parsed.token]));
          net.pins.push({ ref: part.ref, number: pin.n, unit: pin.unit, name: pin.name || "", kind: pin.kind || "" });
        }
      }
      if (!rawPins.length) problem({ net: name, why: `net ${name} has no pins`, fix: `connect at least two pins to ${name}, or remove the net` });
      else if (rawPins.length - aliases === 1 && net.pins.length === 1 && !rail) problem({ net: name, why: `net ${name} has one pin, ${net.pins[0].ref}.${net.pins[0].number}`, fix: "connect at least two pins, or list the net in rails to allow one pin" });
    }

    const unwired = [];
    for (const part of parts) {
      if (!part.card) continue;
      const terminals = new Set();
      let connected = false;
      let unchecked = false;
      for (const pin of part.card.pins || []) {
        const key = `${part.ref}.${pin.n}#${pin.unit}`;
        if (visited.has(key)) {
          connected = true;
          continue;
        }
        if (pin.kind !== "no_connect" && pin.n) terminals.add(pin.n);
        if (ignoreResolved.has(key)) continue;
        if (pin.kind !== "no_connect") unchecked = true;
        if (pin.kind === "power_in") {
          problem({ part: part.ref, why: `${part.ref}.${pin.n} (${pin.name || pin.n}) is power_in and in no net`, fix: `connect ${part.ref}.${pin.n}, or add "${part.ref}.${pin.n}" to ignore` });
        }
      }
      if (!part.kept && nets.length && !connected && unchecked && terminals.size > 1) unwired.push(part.ref);
    }

    if (spec.dry_run !== undefined && spec.dry_run !== null && typeof spec.dry_run !== "boolean") {
      problem({ part: "spec", why: `dry_run is ${shown(spec.dry_run)}`, fix: "write dry_run: true or leave it out" });
    }

    const boardSpec = spec.board === undefined || spec.board === null ? null : spec.board;
    if (boardSpec !== null && !isObject(boardSpec)) {
      problem({ part: "board", why: `board is ${shown(boardSpec)}`, fix: 'write board: {place: "auto", size_mm: [30, 45], holes: 4}' });
    }
    const boardPlace = isObject(boardSpec) ? boardSpec.place : undefined;
    const boardSize = isObject(boardSpec) ? boardSpec.size_mm : undefined;
    const boardHoles = isObject(boardSpec) && boardSpec.holes !== undefined && boardSpec.holes !== null ? boardSpec.holes : 0;
    const anchors = new Map();
    const preferred = new Map();
    let preferredLimit = Infinity;
    let outlineMm = null;
    let keepouts = [];
    const drawn = isObject(boardSpec) ? k.board.outline() : null;
    const polygons = (drawn?.polygons || []).filter(one => one.outline?.length >= 3);
    if (isObject(boardSpec)) {
      const packages = new Map();
      for (const part of parts) {
        if (part.kept || !part.footprint || !part.card) continue;
        const id = part.footprint;
        if (!packages.has(id)) {
          try {
            packages.set(id, copperPads(id));
          } catch (error) {
            problem({part:part.ref, why:`cannot read ${id}: ${causeOf(error)}`, fix:error.candidates?.length ? `Check pad numbering and package fit before choosing from ${error.candidates.join(", ")}` : error.hint || `check the footprint with kelvin.lib.footprint(${JSON.stringify(id)})`});
            packages.set(id, null);
          }
        }
        const available = packages.get(id);
        if (!available) continue;
        for (const number of new Set(part.card.pins.flatMap(pin => logicalNumbers(pin.n)))) {
          const net = pads.get(`${part.ref}.${number}`);
          if (net && !available.has(number)) {
            problem({part:part.ref, net, missing_pad:number, why:`${id} has no copper pad ${number} for ${part.ref}.${number} on ${net}`,
              fix:`Check the pinout and choose a matching footprint. Compare with kelvin.lib.resolve([${JSON.stringify({symbol:part.symbol, footprint:id})}])`});
          }
        }
      }
      for (const key of Object.keys(boardSpec)) {
        if (BOARD_KEYS.includes(key) || boardSpec[key] === undefined) continue;
        const advice = BOARD_ADVICE.find(([pattern]) => pattern.test(key))?.[1];
        problem({ part: "board", why: `board.${key} is not supported`, fix: `${advice ? `${advice}; ` : ""}board takes only ${BOARD_KEYS.join(", ")}` });
      }
      if (boardPlace !== undefined && boardPlace !== null && boardPlace !== "auto") {
        problem({ part: "board", why: `board.place is ${shown(boardPlace)}`, fix: 'write board: {place: "auto", size_mm: [30, 45]}' });
      }
      for (const [key, given] of [["size_mm", boardSize !== undefined && boardSize !== null], ["holes", boardHoles !== 0]]) {
        if (given && boardPlace !== "auto") problem({ part: "board", why: `board.${key} does nothing without place "auto"`, fix: `add place: "auto", or remove ${key}` });
      }
      if (boardSize !== undefined && boardSize !== null && (!Array.isArray(boardSize) || boardSize.length !== 2 || boardSize.some((value) => typeof value !== "number" || !Number.isFinite(value) || value <= 0))) {
        problem({ part: "board", why: `board.size_mm is ${shown(boardSize)}`, fix: "give size_mm as [width, height] in millimetres, such as [30, 45]" });
      }
      if (!Number.isInteger(boardHoles) || boardHoles < 0 || boardHoles > 8) {
        problem({ part: "board", why: `board.holes is ${shown(boardSpec.holes)}`, fix: "give holes as a count from 0 to 8, such as holes: 4" });
      } else if (boardHoles > 0) {
        try {
          k.lib.pick("hole M2");
          const missing = cardOf(HOLE_SYMBOL).failed;
          if (missing) throw new Error(missing);
        } catch (error) {
          problem({ part: "board", why: `holes: ${causeOf(error)}`, fix: "remove holes, or place mounting holes with board.place_footprint" });
        }
      }
      if (polygons.length) {
        const limits = [Infinity, Infinity, -Infinity, -Infinity];
        for (const polygon of polygons) for (const [x, y] of polygon.outline) {
          limits[0] = Math.min(limits[0], x / 1e6);
          limits[1] = Math.min(limits[1], y / 1e6);
          limits[2] = Math.max(limits[2], x / 1e6);
          limits[3] = Math.max(limits[3], y / 1e6);
        }
        outlineMm = limits;
      } else if (boardPlace === "auto") {
        if (Array.isArray(boardSize) && boardSize.length === 2) outlineMm = [100, 100, 100 + boardSize[0], 100 + boardSize[1]];
        else problem({ part: "board", why: "board.place auto needs a board outline and board.size_mm is not given", fix: 'give board: {place: "auto", size_mm: [30, 45]}' });
      }
      keepouts = keepoutsOf(boardSpec.keepouts, outlineMm, problem);
      if (boardSpec.anchors_mm !== undefined) {
        if (!isObject(boardSpec.anchors_mm) || boardPlace !== "auto") {
          problem({part:"board", why:"anchors_mm needs a reference map and auto placement", fix:'use board: {place:"auto",anchors_mm:{J1:[110,115]}}'});
        } else for (const [ref, at] of Object.entries(boardSpec.anchors_mm)) {
          if (!partsByRef.get(ref)?.footprint && !(/^H[1-8]$/.test(ref) && Number(ref.slice(1)) <= boardHoles)) {
            problem({part:ref, why:"no footprint in parts for this anchor", fix:"use the reference of a part with a footprint"});
          } else if (!Array.isArray(at) || ![2,3].includes(at.length) || !Array.from(at).every(Number.isFinite)
              || (at.length === 3 && (!partsByRef.has(ref) || at[2] % 90 !== 0 || Math.abs(at[2]) > 360))
              || (outlineMm && at.slice(0,2).some((v, i) => v < outlineMm[i] || v > outlineMm[i+2]))) {
            problem({part:ref, why:"invalid board anchor", fix:`give [x,y] in mm within ${shown(outlineMm)}, optionally followed for parts by a multiple of 90 degrees from -360 to 360`});
          } else anchors.set(ref, at);
        }
      }
      const wished = boardSpec.preferred_mm;
      const limit = boardSpec.preferred_max_shift_mm;
      if (wished === undefined && limit !== undefined) problem({part:"board", why:"preferred_max_shift_mm does nothing without preferred_mm", fix:"add preferred_mm, or remove preferred_max_shift_mm"});
      if (limit !== undefined && (typeof limit !== "number" || !Number.isFinite(limit) || limit <= 0)) {
        problem({part:"board", why:`board.preferred_max_shift_mm is ${shown(limit)}`, fix:"give the most a part may move from its preferred point, in mm above 0, such as 5"});
      } else if (limit !== undefined) preferredLimit = limit;
      if (wished !== undefined) {
        if (!isObject(wished) || boardPlace !== "auto") {
          problem({part:"board", why:"preferred_mm needs a reference map and auto placement", fix:'use board: {place:"auto",preferred_mm:{U1:[110,115]}}'});
        } else for (const [ref, at] of Object.entries(wished)) {
          if (/^H[1-8]$/.test(ref) && !partsByRef.has(ref)) {
            problem({part:ref, why:"a mounting hole has no preferred point", fix:"place holes with board.anchors_mm, or give the part a reference in parts"});
          } else if (!partsByRef.get(ref)?.footprint) {
            problem({part:ref, why:"no footprint in parts for this preferred point", fix:"use the reference of a part with a footprint"});
          } else if (isObject(boardSpec.anchors_mm) && Object.hasOwn(boardSpec.anchors_mm, ref)) {
            problem({part:ref, why:"is in both anchors_mm and preferred_mm", fix:"keep it in anchors_mm for an exact point, or in preferred_mm for an approximate one"});
          } else if (!Array.isArray(at) || ![2,3].includes(at.length) || !Array.from(at).every(Number.isFinite)
              || (at.length === 3 && (at[2] % 90 !== 0 || Math.abs(at[2]) > 360))
              || (outlineMm && at.slice(0,2).some((v, i) => v < outlineMm[i] || v > outlineMm[i+2]))) {
            problem({part:ref, why:"invalid preferred point", fix:`give [x,y] in mm within ${shown(outlineMm)}, optionally followed by a multiple of 90 degrees from -360 to 360`});
          } else preferred.set(ref, at);
        }
      }
    }

    const targetNet = (net) => (net.rail ? net.name : `/${net.name}`);
    let finishing = null;
    if (spec.finish !== undefined && spec.finish !== null && spec.finish !== false) {
      const options = spec.finish === true ? {} : spec.finish;
      const wrong = (why, fix = 'write finish: true, or finish: {pour: {net: "GND", layers: ["F.Cu"]}, max_seconds: 60}') => problem({ part: "finish", why, fix });
      if (!isObject(options) || Object.keys(options).some((key) => !["pour", "max_seconds"].includes(key))) {
        wrong(`finish is ${shown(spec.finish)}`);
      } else {
        const { max_seconds: seconds = 60, pour } = options;
        finishing = { seconds, pour: null };
        if (boardPlace !== "auto") wrong('finish needs board.place "auto"', 'add board: {place: "auto", size_mm: [30, 45]}, or leave finish out');
        if (!Number.isInteger(seconds) || seconds < 1 || seconds > 600) wrong(`max_seconds is ${shown(seconds)}`, "give max_seconds as whole seconds from 1 to 600");
        if (pour !== undefined) {
          const { net: named, layers, ...settings } = isObject(pour) ? pour : {};
          const net = typeof named === "string" ? nets.find((one) => one.name === named.replace(/^\/+/, "")) : undefined;
          if (!net) wrong(`pour.net ${shown(named)} is not a net of this spec`, "name one of the nets, as written in nets");
          const copper = k.summary().board?.copper ?? [];
          if (!Array.isArray(layers) || !layers.length || new Set(layers).size !== layers.length || !layers.every((layer) => copper.includes(layer))) {
            wrong(`pour.layers is ${shown(layers)}`, `choose distinct copper layers from ${copper.join(", ")}`);
          } else if (net) finishing.pour = { net: targetNet(net), layers, settings };
          if (polygons.length && (!drawn.closed || polygons.length > 1)) wrong("pour needs one closed board outline", "close the outline, or leave pour out and use board.add_zone");
        }
      }
    }
    if (finishing && spec.unused == null) {
      for (const ref of unwired) {
        problem({ part: ref, why: `${ref} has no pin on any net. Auto-marking every pin as unused would hide an unwired part`, fix: `connect ${ref} in nets, or set unused: "no_connect" explicitly if all omitted pins are intentional` });
      }
    }
    const pinRowsOf = (refs) => {
      const rows = [];
      for (const ref of refs) {
        for (const row of k.find({ kind: "pin", ref, fields: ["*"], limit: 1000000 })) {
          if (row.ref === ref) rows.push({ ...row, pin: row.pin !== undefined ? row.pin : row.pad });
        }
      }
      return rows;
    };
    const rowFor = (rows, pin) => {
      const byNumber = rows.filter((row) => row.ref === pin.ref && String(row.pin).slice(row.pin.lastIndexOf(".") + 1) === String(pin.number));
      if (byNumber.length === 1) return byNumber[0];
      const byUnit = byNumber.filter((row) => Number(row.unit) === Number(pin.unit));
      if (byUnit.length === 1) return byUnit[0];
      const byName = byNumber.filter((row) => row.name === pin.name);
      return byName.length === 1 ? byName[0] : byUnit[0] || byNumber[0] || null;
    };
    const keptRefs = parts.filter((part) => part.kept).map((part) => part.ref);
    if (keptRefs.length) {
      const existing = pinRowsOf(keptRefs);
      for (const net of nets) {
        const target = targetNet(net);
        for (const pin of net.pins) {
          if (!partsByRef.get(pin.ref).kept) continue;
          const row = rowFor(existing, pin);
          if (row && row.net && row.net !== target) {
            problem({ net: net.name, why: `${pin.ref}.${pin.number} is already on net ${row.net}`, fix: `remove ${pin.ref}.${pin.number} from ${row.net} first, or change the spec net for it` });
          }
        }
      }
    }
    if (problems.length) return { error: "spec", problems: problems.slice(0, 20) };

    const partRefs = () => new Set(k.find({ kind: "part", fields: ["ref"], limit: 1000000 }).map((row) => row.ref));
    let holeFootprint = null;
    const holeSymbols = new Set();
    if (boardHoles > 0) {
      holeFootprint = k.lib.pick("hole M2").footprint || "MountingHole:MountingHole_2.2mm_M2";
      const onBoardNow = partRefs();
      for (let i = 1; i <= boardHoles; i += 1) {
        const ref = `H${i}`;
        if (partsByRef.has(ref) || existingByRef.has(ref) || onBoardNow.has(ref)) continue;
        const part = { ref, symbol: HOLE_SYMBOL, footprint: holeFootprint, value: "", card: cardOf(HOLE_SYMBOL), kept: false, blocked: false, hole: true };
        parts.push(part);
        partsByRef.set(ref, part);
        holeSymbols.add(ref);
      }
    }
    const courtyardOverlaps = () => {
      const rules = (k.drc.local({ box: outlineMm, per_rule: 8 }).rules || [])
        .filter(row => ["courtyards_overlap", "pth_inside_courtyard", "npth_inside_courtyard"].includes(row.rule));
      const conflicts = rules.flatMap(({rule, violations}) => violations.map(({items, x, y}) =>
        ({rule, parts: items.split(", ").sort(), at_mm: [x, y]})));
      return {count: rules.reduce((total, row) => total + row.count, 0), conflicts};
    };
    let before = null;
    let shorter = [];

    const flagPin = (net) => net.pins.find((pin) => partsByRef.get(pin.ref).card.pins.length <= 2) || net.pins[0];
    const boxOf = ({ part, unit }, pins) => {
      const width = part.card.w_mm || 5;
      const height = part.card.h_mm || 5;
      const sides = pins.map(({ number, x, y }) => part.card.sides?.find((pin) => pin.n === number && (!pin.unit || pin.unit === unit))?.side
        || (Math.abs(x) * height > Math.abs(y) * width ? (x < 0 ? "left" : "right") : (y < 0 ? "top" : "bottom")));
      let l = Math.min(0, ...pins.map((pin) => pin.x)), r = Math.max(0, ...pins.map((pin) => pin.x));
      let t = Math.min(0, ...pins.map((pin) => pin.y)), b = Math.max(0, ...pins.map((pin) => pin.y));
      const has = (side) => sides.includes(side);
      if (!has("left") && !has("right")) { l = Math.min(l, -width / 2); r = Math.max(r, width / 2); }
      else if (!has("right")) r = Math.max(r, l + width);
      else if (!has("left")) l = Math.min(l, r - width);
      if (!has("top") && !has("bottom")) { t = Math.min(t, -height / 2); b = Math.max(b, height / 2); }
      else if (!has("bottom")) b = Math.max(b, t + height);
      else if (!has("top")) t = Math.min(t, b - height);
      pins.forEach(({ number, x, y }, index) => {
        const reach = (side, long, across) => {
          const flat = side === "left" || side === "right";
          l = Math.min(l, side === "left" ? x - long : flat ? x : x - across);
          r = Math.max(r, side === "right" ? x + long : flat ? x : x + across);
          t = Math.min(t, side === "top" ? y - long : flat ? y - across : y);
          b = Math.max(b, side === "bottom" ? y + long : flat ? y + across : y);
        };
        const side = sides[index];
        const name = visited.get(`${part.ref}.${number}#${unit}`) ?? visited.get(`${part.ref}.${number}#0`);
        const net = nets.find((one) => one.name === name);
        if (!net) return reach(side, 2, 1);
        if (!net.rail || !powerOf(net.name)) reach(side, textMm(net.name) + 4, 1.5);
        else reach(side, textMm(net.name) + 4, side === "left" || side === "right" ? 2 : textMm(net.name) / 2 + 1);
        const flagged = net.rail && flagPin(net);
        if (flagged && flagged.ref === part.ref && flagged.number === number) {
          if (side === "top" || side === "bottom") reach("left", 13, 4);
          else reach("top", 6, 6);
        }
      });
      const words = Math.max(textMm(part.ref), textMm(part.value || part.symbol.split(":").pop())) + 2;
      if (!has("left") && !has("right")) r += words;
      else {
        t -= 6;
        r = Math.max(r, l + words);
      }
      return { l, t, r, b };
    };
    const sheetBottom = (document) => {
      let low = 0;
      for (const ref of ["*", "#*"]) {
        for (const pin of k.find({ kind: "pin", ref, fields: ["sheet", "y"], limit: 1000000 })) if (pin.sheet === "/") low = Math.max(low, pin.y + 8);
      }
      for (const item of k.items({ document })) low = Math.max(low, item.y / 1e6 + (item.kind === "sheet" ? 50 : 8));
      for (const label of k.find({ kind: "label", fields: ["sheet", "y", "text"], limit: 1000000 })) if (label.sheet === "/") low = Math.max(low, label.y + textMm(label.text) + 4);
      return low;
    };
    const layout = (fresh, document) => {
      const units = fresh.flatMap((part) => Array.from({ length: Math.max(1, part.card.units || 1) }, (_, index) => ({ part, unit: index + 1 })));
      const commandAt = ({ part, unit }, at) => {
        const args = { document, lib_id: part.symbol, at, reference: part.ref, annotate: false, unit };
        if (part.value) args.value = part.value;
        if (part.footprint) args.footprint = part.footprint;
        return { command: "symbol.place", args };
      };
      const probeAt = [grid(1000), grid(1000)];
      let placed = [];
      const probe = k.attempt(() => {
        k.apply(units.map((one) => commandAt(one, probeAt)));
        placed = [...k.find({ kind: "pin", fields: ["sheet", "ref", "unit", "pin", "x", "y"], limit: 1000000 })];
        return false;
      });
      if (probe.error) throw probe.error;
      const boxes = units.map((one) => boxOf(one, placed
        .filter((row) => row.sheet === "/" && row.ref === one.part.ref && (!Number(row.unit) || Number(row.unit) === one.unit))
        .map((row) => ({ number: String(row.pin).slice(String(row.pin).lastIndexOf(".") + 1), x: row.x - probeAt[0] / 1e6, y: row.y - probeAt[1] / 1e6 }))));
      const low = sheetBottom(document);
      const { paper, spots } = shelve(boxes.map(({ l, t, r, b }) => [r - l, b - t]), low ? low + 8 : 15);
      const calls = paper === "A4" ? [] : [{ command: "schematic.set_page_settings", args: { document, paper } }];
      units.forEach((one, index) => calls.push(commandAt(one, [grid(spots[index][0] - boxes[index].l + 0.635), grid(spots[index][1] - boxes[index].t + 0.635)])));
      return calls;
    };

    const run = () => {
      const fresh = parts.filter((part) => !part.kept && part.card).sort(byClass);
      const sheets = k.query("summary").sheets;
      const document = (sheets.find((sheet) => sheet.path.split("/").length === 2) || sheets[0])?.document;
      if (fresh.length) k.apply(layout(fresh, document));

      const rows = [...k.find({ kind: "pin", fields: ["*"], limit: 1000000 })].map((row) => ({ ...row, pin: row.pin !== undefined ? row.pin : row.pad }));
      const countByNumber = new Map();
      for (const row of rows) {
        const key = `${row.ref}.${String(row.pin).slice(String(row.pin).lastIndexOf(".") + 1)}`;
        countByNumber.set(key, (countByNumber.get(key) || 0) + 1);
      }
      const anchorOf = (pin) => {
        const row = rowFor(rows, pin);
        if (countByNumber.get(`${pin.ref}.${pin.number}`) === 1) return { row, at: `${pin.ref}:${pin.number}` };
        return { row, at: row ? [mm100(row.x), mm100(row.y)] : `${pin.ref}:${pin.number}` };
      };
      const connect = [];
      let labels = 0;
      const drivers = new Set(rows.filter(pin => pin.type === "power_out" || pin.type === "output").map(pin => pin.net));
      if (existingByRef.size && nets.some(net => net.rail)) {
        for (const pin of k.find({ kind: "pin", ref: "#*", fields: ["net", "type"], limit: 1000000 })) {
          if (pin.type === "power_out") drivers.add(pin.net);
        }
      }
      let powerSymbols = 0;
      for (const net of nets) {
        const target = targetNet(net);
        const powerId = net.rail ? powerOf(net.name) : null;
        const powered = new Set();
        const unflagged = net.rail && !drivers.has(target) && !net.pins.some((pin) => pin.kind === "power_out" || pin.kind === "output" || rowFor(rows, pin)?.net === target);
        const first = net.rail && flagPin(net);
        for (const pin of first ? [first, ...net.pins.filter((one) => one !== first)] : net.pins) {
          const { row, at } = anchorOf(pin);
          if (row && row.net === target) continue;
          if (!powerId) {
            connect.push({ command: "label.add", args: { document, kind: net.rail ? "global_label" : "label", text: net.name, at, auto_rotate: true } });
            labels += 1;
          }
          if (!net.rail || !row) continue;
          const point = [mm100(row.x), mm100(row.y)];
          if (powered.has(String(point))) continue;
          const card = partsByRef.get(pin.ref).card;
          const side = card.sides?.find((one) => one.n === pin.number && (!one.unit || one.unit === pin.unit))?.side;
          if (powerId) {
            connect.push({ command: "symbol.place", args: { document, lib_id: powerId, at: point, angle: powerAngle(net.name, side) ?? 0 } });
            powerSymbols += 1;
          }
          if (unflagged && !powered.size) {
            const flag = powerOf("PWR_FLAG");
            if (flag) {
              connect.push({ command: "symbol.place", args: { document, lib_id: flag, at: point, angle: side === "top" || side === "bottom" ? 90 : 0 } });
              powerSymbols += 1;
            }
          }
          powered.add(String(point));
        }
      }
      let noConnects = 0;
      if ((spec.unused || "no_connect") === "no_connect") {
        const spot = (x, y) => `${Math.round(x / 100)},${Math.round(y / 100)}`;
        const taken = new Set();
        for (const item of k.items({ kind: "no_connect" })) {
          if (typeof item.x === "number" && typeof item.y === "number") taken.add(spot(item.x, item.y));
        }
        for (const net of nets) {
          for (const pin of net.pins) {
            const row = rowFor(rows, pin);
            if (row) taken.add(spot(mm100(row.x), mm100(row.y)));
          }
        }
        for (const part of fresh) {
          for (const pin of part.card.pins || []) {
            const key = `${part.ref}.${pin.n}#${pin.unit}`;
            if (visited.has(key) || ignoreResolved.has(key) || pin.kind === "power_in") continue;
            const resolved = { ref: part.ref, number: pin.n, unit: pin.unit, name: pin.name || "", kind: pin.kind || "" };
            const { row, at } = anchorOf(resolved);
            if (row) {
              const here = spot(mm100(row.x), mm100(row.y));
              if (taken.has(here)) continue;
              taken.add(here);
            }
            connect.push({ command: "no_connect.add", args: { document, at } });
            noConnects += 1;
          }
        }
      }
      if (connect.length) k.apply(connect);
      const added = new Set(fresh.map((part) => part.ref));
      const addedRows = [...k.find({ kind: "symbol", fields: ["id", "ref", "sheet"], limit: 1000000 })].filter((row) => row.sheet === "/" && added.has(row.ref));
      const ids = addedRows.map((row) => row.id);
      if (ids.length) k.apply("item.autoplace_fields", { ids });
      const holeIds = addedRows.filter((row) => holeSymbols.has(row.ref)).map((row) => row.id);
      if (holeIds.length) k.apply("item.set_attribute", { ids: holeIds, attribute: "exclude_from_pos_files", value: true });

      const unresolved = parts.filter((part) => !part.footprint).map((part) => part.ref);
      const ignored = [];
      if (unwired.length) ignored.push(`No pins connected on ${unwired.slice(0, 12).join(", ")}${unwired.length > 12 ? " and " + (unwired.length - 12) + " more" : ""}. Check nets before routing.`);
      const refused = [];
      const refuse = (part, why, fix) => refused.push({ part, why, fix });
      let boardReport = null;
      if (boardSpec) {
        if (boardPlace === "auto" && !polygons.length) k.board.setOutline({ rect: outlineMm });
        const boardBefore = partRefs();
        before = { refs: boardBefore, overlaps: finishing && boardBefore.size ? courtyardOverlaps() : {count: 0, conflicts: []} };
        k.apply("board.update_from_schematic", {});
        const rotations = [];
        for (const [ref, at] of [...anchors, ...preferred]) {
          if (at.length === 3 && !boardBefore.has(ref)) {
            rotations.push({command:"board.set_footprint_properties", args:{selection:[ref], orientation:at[2]}});
          }
        }
        if (rotations.length) k.apply(rotations);
        const newKeepouts = keepouts.filter((one) => !one.kept);
        if (newKeepouts.length) {
          k.apply(newKeepouts.map(({ name, corners: [x1, y1, x2, y2], layers, forbids }) => ({
            command: "board.add_rule_area",
            args: {
              layer: layers[0], points: [[x1, y1], [x2, y1], [x2, y2], [x1, y2]], name,
              settings: { layers, ...Object.fromEntries(Object.entries(FORBIDS).map(([flag, key]) => [key, forbids.includes(flag)])) },
            },
          })));
        }
        const boardRows = [...k.find({ kind: "part", fields: ["ref", "x", "y", "angle", "courtyard", "x1", "y1", "x2", "y2", "id", "side"], limit: 1000000 })];
        const boardByRef = new Map(boardRows.map((row) => [row.ref, row]));
        for (const part of parts) {
          if (part.footprint && !boardByRef.has(part.ref) && !unresolved.includes(part.ref)) unresolved.push(part.ref);
        }
        const onBoard = parts.filter((part) => !part.hole && boardByRef.has(part.ref));
        boardReport = {
          footprints: onBoard.length,
          outline_mm: outlineMm,
          placed: boardPlace === "auto" ? "auto" : "none",
          outside_outline: [],
        };
        if (holeSymbols.size) boardReport.holes = { symbols: [...holeSymbols] };
        if (keepouts.length) boardReport.keepouts = { added: newKeepouts.map((one) => one.name), kept: keepouts.filter((one) => one.kept).map((one) => one.name) };
        if (polygons.length && Array.isArray(boardSize) && (Math.abs(outlineMm[2] - outlineMm[0] - boardSize[0]) > 0.01 || Math.abs(outlineMm[3] - outlineMm[1] - boardSize[1]) > 0.01)) {
          ignored.push(`board.size_mm ${shown(boardSize)} was not applied: the board keeps its outline ${shown(outlineMm)}.`);
        }
        const moved = [...anchors].filter(([ref, at]) => boardBefore.has(ref) && boardByRef.has(ref)
          && Math.hypot(boardByRef.get(ref).x - at[0], boardByRef.get(ref).y - at[1]) > 0.001).map(([ref]) => ref);
        if (moved.length) ignored.push(`board.anchors_mm was not applied to ${moved.join(", ")}: already on the board. Move with board.set_footprint_properties.`);
        const strayed = [...preferred].filter(([ref, at]) => boardBefore.has(ref) && boardByRef.has(ref)
          && Math.hypot(boardByRef.get(ref).x - at[0], boardByRef.get(ref).y - at[1]) > 0.05)
          .map(([ref, at]) => `${ref} (at ${shown([boardByRef.get(ref).x, boardByRef.get(ref).y].map((v) => Math.round(v * 100) / 100))}, ${Math.hypot(boardByRef.get(ref).x - at[0], boardByRef.get(ref).y - at[1]).toFixed(2)} mm from its point)`);
        if (strayed.length) ignored.push(`board.preferred_mm did not move ${strayed.join(", ")}: already on the board. Move with board.set_footprint_properties.`);

        const bounds = new Map();
        for (const row of boardRows) {
          const [x1, y1, x2, y2] = row.courtyard ? row.courtyard.split(",").map(Number) : [row.x1, row.y1, row.x2, row.y2];
          bounds.set(row.ref, {
            w: Math.max(0.5, x2 - x1), h: Math.max(0.5, y2 - y1),
            dx: (x1 + x2) / 2 - row.x, dy: (y1 + y2) / 2 - row.y,
          });
        }
        const rectAt = (w, h, cx, cy) => ({ x1: cx - w / 2, y1: cy - h / 2, x2: cx + w / 2, y2: cy + h / 2 });
        const copper = k.summary().board?.copper ?? [];
        const through = new Set();
        const textOf = (row) => {
          const text = k.query("item", { id: row.id }).text;
          if (/\(pad "(?:[^"\\]|\\.)*" (?:np_)?thru_hole |\(layers "B\.Cu"/.test(text)) through.add(row.ref);
          return text;
        };
        const heldAt = (row) => {
          const { w, h, dx, dy } = bounds.get(row.ref);
          return { ...rectAt(w, h, row.x + dx, row.y + dy), ref: row.ref, through: through.has(row.ref), layer: row.side === "back" ? "B.Cu" : "F.Cu" };
        };
        const added = newKeepouts.flatMap(({ name, corners: [x1, y1, x2, y2], layers, forbids }) => barring([{ layers, forbids, corners: [[x1, y1], [x2, y2]] }], name)).filter((area) => area.illegal);
        const texts = new Map();
        if (added.length || (boardPlace === "auto" && outlineMm)) for (const row of boardRows) texts.set(row.ref, textOf(row));
        if (added.length) {
          for (const row of boardRows.filter((row) => boardBefore.has(row.ref))) {
            const area = added.find((one) => bars(one, heldAt(row)));
            if (area) refuse(row.ref, `${row.ref} already sits inside the new keepout ${area.label}`, `move ${row.ref} first, or change box_mm or forbids of ${area.label}`);
          }
          if (refused.length) return { error: "spec", problems: refused.slice(0, 20) };
        }

        if (boardPlace === "auto" && outlineMm) {
          const areas = ruleAreaRows().flatMap((zone) => barring(ruleAreas(k.query("item", { id: zone.id }).text, copper), `keepout ${zone.name || "(unnamed)"}`));
          const own = new Map();
          for (const row of boardRows) {
            const list = barring(ruleAreas(texts.get(row.ref), copper), `keepout of ${row.ref}`);
            if (boardBefore.has(row.ref)) areas.push(...list);
            else if (list.length) own.set(row.ref, list.map((area) => ({ ...area, x1: area.x1 - row.x, y1: area.y1 - row.y, x2: area.x2 - row.x, y2: area.y2 - row.y })));
          }
          const ownAt = (ref, cx, cy, angle) => {
            if (!own.has(ref)) return [];
            const { dx, dy } = bounds.get(ref);
            const x = cx - (angle ? dy : dx), y = cy - (angle ? -dx : dy);
            return own.get(ref).map((area) => {
              const [x1, y1, x2, y2] = angle ? [area.y1, -area.x2, area.y2, -area.x1] : [area.x1, area.y1, area.x2, area.y2];
              return { ...area, x1: x + x1, y1: y + y1, x2: x + x2, y2: y + y2 };
            });
          };
          const clash = (ref, rect, cx, cy, angle = 0, fixed = false) => {
            const here = { ...rect, through: through.has(ref), layer: "F.Cu" };
            const applies = (area) => area.illegal || !fixed;
            const area = areas.find((one) => applies(one) && bars(one, here));
            if (area) return `inside the ${area.label}`;
            for (const mine of ownAt(ref, cx, cy, angle).filter(applies)) {
              const other = rects.find((one) => bars(mine, one));
              if (other) return `placed with its ${mine.label} over ${other.ref}`;
            }
            return null;
          };
          const [ox1, oy1, ox2, oy2] = outlineMm;
          const inset = 2;
          const usable = [ox1 + inset, oy1 + inset, ox2 - inset, oy2 - inset];
          const rects = [];
          const moves = [];
          const holeCalls = [];
          const outside = [];
          const hits = (rect) => rects.some((held) => rect.x1 < held.x2 && held.x1 < rect.x2 && rect.y1 < held.y2 && held.y1 < rect.y2);
          const fits = (rect) => rect.x1 >= usable[0] - 1e-9 && rect.y1 >= usable[1] - 1e-9 && rect.x2 <= usable[2] + 1e-9 && rect.y2 <= usable[3] + 1e-9 && !hits(rect);
          const placeAt = (part, cx, cy, w, h, angle) => {
            const rect = rectAt(w, h, cx, cy);
            rects.push({ ...rect, ref: part.ref, through: through.has(part.ref), layer: "F.Cu" });
            areas.push(...ownAt(part.ref, cx, cy, angle));
            const { dx, dy } = bounds.get(part.ref);
            moves.push({
              ref: part.ref, x: cx - (angle ? dy : dx), y: cy - (angle ? -dx : dy),
              angle: boardByRef.get(part.ref).angle + angle,
            });
            return true;
          };
          if (boardHoles > 0) {
            const holeCard = k.lib.footprint(holeFootprint);
            const holeSize = holeCard && holeCard.size_mm[0] > 0 ? holeCard.size_mm : [5, 5];
            const centers = [
              [ox1 + 3.5, oy1 + 3.5],
              [ox2 - 3.5, oy1 + 3.5],
              [ox1 + 3.5, oy2 - 3.5],
              [ox2 - 3.5, oy2 - 3.5],
              [ox1 + 3.5, (oy1 + oy2) / 2],
              [ox2 - 3.5, (oy1 + oy2) / 2],
              [(ox1 + ox2) / 2, oy1 + 3.5],
              [(ox1 + ox2) / 2, oy2 - 3.5],
            ];
            const free = (ref, [x, y]) => !clash(ref, rectAt(holeSize[0], holeSize[1], x, y), x, y, 0, true);
            for (let i = 0; i < boardHoles; i += 1) through.add(`H${i + 1}`);
            const spare = centers.slice(boardHoles).filter((center) => free("H1", center));
            for (let i = 0; i < boardHoles; i += 1) {
              const href = `H${i + 1}`;
              if (holeSymbols.has(href) ? !boardByRef.has(href) : boardByRef.has(href)) continue;
              const anchored = anchors.get(href);
              const at = anchored ?? (free(href, centers[i]) ? centers[i] : spare.shift());
              if (!at || !free(href, at)) {
                refuse(href, anchored ? `${href} at its anchor is inside a keepout` : `no mounting hole position for ${href} is outside the keepouts`, "set board.anchors_mm for it, lower holes, or change the keepout");
                continue;
              }
              const [cx, cy] = at;
              rects.push({ ...rectAt(holeSize[0], holeSize[1], cx, cy), ref: href, through: true, layer: "F.Cu" });
              if (holeSymbols.has(href)) moves.push({ ref: href, x: cx, y: cy, angle: boardByRef.get(href).angle });
              else holeCalls.push({ command: "board.place_footprint", args: { footprint: holeFootprint, at: [Math.round(cx * 1e6), Math.round(cy * 1e6)], reference: href } });
            }
          }
          for (const row of boardRows) {
            if (boardBefore.has(row.ref)) rects.push(heldAt(row));
          }
          const arriving = [];
          for (const part of onBoard) {
            if (boardBefore.has(part.ref)) continue;
            const at = anchors.get(part.ref);
            if (!at) arriving.push(part);
            else {
              const { w, h, dx, dy } = bounds.get(part.ref);
              const why = clash(part.ref, rectAt(w, h, at[0] + dx, at[1] + dy), at[0] + dx, at[1] + dy, 0, true);
              if (why) refuse(part.ref, `${part.ref} at its anchor is ${why}`, "move its board.anchors_mm entry, or change the keepout");
              placeAt(part, at[0] + dx, at[1] + dy, w, h, 0);
            }
          }
          if (refused.length) return { error: "spec", problems: refused.slice(0, 20) };
          const relief = finishing?.pour?.settings;
          const thermalChannel = relief && !["full", "solid", "none"].includes(relief.pad_connection)
            ? 2 * (relief.thermal_gap_mm ?? 0.5) + (relief.spoke_width_mm ?? 0.5) : 0;
          const occupied = rects.reduce((sum, r) => sum +
            Math.max(0, Math.min(r.x2, usable[2]) - Math.max(r.x1, usable[0])) *
            Math.max(0, Math.min(r.y2, usable[3]) - Math.max(r.y1, usable[1])), 0);
          const paddedArea = gap => arriving.reduce((sum, {ref}) => {
            const {w, h} = bounds.get(ref);
            return sum + (w + 2 * gap) * (h + 2 * gap);
          }, 0);
          const available = (usable[2] - usable[0]) * (usable[3] - usable[1]) - occupied;
          const channel = thermalChannel > 1.27 && paddedArea(thermalChannel) <= available ? thermalChannel : 1.27;
          const spacious = paddedArea(channel) <= available;
          const shelf = (part, edge = false) => {
            const { w, h } = bounds.get(part.ref);
            const rotate = edge && w > 2 * h;
            const width = rotate ? h : w;
            const height = rotate ? w : h;
            const candidates = (low, high, ends) => [...new Set([low, ...ends.map(v => v + 0.1)])]
              .filter(v => v >= low && v <= high + 1e-9).sort((a, b) => a - b);
            const gaps = spacious ? [channel, 0] : [0];
            if (prefixOf(part.ref) === "U") gaps.unshift(3);
            const angle = rotate ? 90 : 0;
            const mine = ownAt(part.ref, 0, 0, angle);
            for (const gap of gaps) {
              const xs = candidates(usable[0], usable[2] - width - 2 * gap, [...rects, ...areas].map(r => r.x2)
                .concat(mine.flatMap(a => rects.map(r => r.x2 - a.x1 - gap - width / 2))));
              const ys = candidates(usable[1], usable[3] - height - 2 * gap, [...rects, ...areas].map(r => r.y2)
                .concat(mine.flatMap(a => rects.map(r => r.y2 - a.y1 - gap - height / 2))));
              for (const line of edge ? xs : ys) {
                for (const slot of edge ? ys : xs) {
                  const x = (edge ? line : slot) + gap + width / 2;
                  const y = (edge ? slot : line) + gap + height / 2;
                  const padded = rectAt(width + 2 * gap, height + 2 * gap, x, y);
                  if (!hits(padded) && !clash(part.ref, padded, x, y, angle)) return placeAt(part, x, y, width, height, angle);
                }
              }
            }
            outside.push(part.ref);
            return false;
          };
          const wishing = [];
          for (let i = arriving.length - 1; i >= 0; i -= 1) if (preferred.has(arriving[i].ref)) wishing.unshift(...arriving.splice(i, 1));
          const nearestSlot = (ref, [tx, ty], gap) => {
            const { w, h, dx, dy } = bounds.get(ref);
            const reach = 0.002;
            const mine = ownAt(ref, 0, 0, 0);
            const blocks = [...rects, ...areas];
            const axis = (target, low, high, half, spans, owns) => {
              const picks = [target, low + half, high - half];
              for (const [a, b] of spans) picks.push(a - half - reach, b + half + reach);
              for (const [lo, hi] of owns) for (const [a, b] of spans.slice(0, rects.length)) picks.push(a - hi - reach, b - lo + reach);
              return [...new Set(picks.map((v) => Math.min(high - half, Math.max(low + half, v))))];
            };
            const xs = axis(tx + dx, usable[0], usable[2], w / 2 + gap, blocks.map((r) => [r.x1, r.x2]), mine.map((a) => [a.x1, a.x2]));
            const ys = axis(ty + dy, usable[1], usable[3], h / 2 + gap, blocks.map((r) => [r.y1, r.y2]), mine.map((a) => [a.y1, a.y2]));
            ys.sort((a, b) => Math.abs(a - ty - dy) - Math.abs(b - ty - dy));
            let best = null;
            for (const x of xs) {
              if (best && Math.abs(x - tx - dx) >= best.shift) continue;
              for (const y of ys) {
                const shift = Math.hypot(x - tx - dx, y - ty - dy);
                if (best && shift >= best.shift) break;
                const padded = rectAt(w + 2 * gap, h + 2 * gap, x, y);
                if (fits(padded) && !clash(ref, padded, x, y)) {
                  best = { x, y, shift, w, h, origin: [x - dx, y - dy] };
                  break;
                }
              }
            }
            return best;
          };
          const slotFor = (ref, at) => {
            const tight = nearestSlot(ref, at, 0);
            if (tight && tight.shift < 0.005) return tight;
            const roomy = spacious ? nearestSlot(ref, at, channel) : null;
            const within = (slot) => slot && slot.shift <= preferredLimit + 1e-9;
            return roomy && (!tight || roomy.shift <= tight.shift + channel + 0.01) && (within(roomy) || !within(tight)) ? roomy : tight;
          };
          const settled = [];
          const footprintArea = ({ ref }) => bounds.get(ref).w * bounds.get(ref).h;
          for (const part of wishing.sort((a, b) => footprintArea(b) - footprintArea(a) || byClass(a, b))) {
            const want = preferred.get(part.ref);
            const slot = slotFor(part.ref, want);
            if (!slot) {
              refuse(part.ref, `no clear slot for ${part.ref} near its preferred point ${shown(want.slice(0, 2))}: the board has no room that clears the courtyards, keepouts and outline`, "raise board.size_mm, remove a keepout, or drop it from board.preferred_mm");
            } else if (slot.shift > preferredLimit + 1e-9) {
              refuse(part.ref, `no clear slot for ${part.ref} within ${preferredLimit} mm of its preferred point ${shown(want.slice(0, 2))}: the nearest is ${slot.shift.toFixed(2)} mm away at ${shown(slot.origin.map((v) => Math.round(v * 100) / 100))}`, "raise board.preferred_max_shift_mm, move the blocking part, or use a different point");
            } else {
              placeAt(part, slot.x, slot.y, slot.w, slot.h, 0);
              settled.push({ ref: part.ref, wanted_mm: want.slice(0, 2), at_mm: slot.origin.map((v) => Math.round(v * 100) / 100), shift_mm: Math.round(slot.shift * 100) / 100 });
            }
          }
          if (refused.length) return { error: "spec", problems: refused.slice(0, 20) };
          if (preferred.size) {
            const worst = settled.filter((row) => row.shift_mm > 0.005).sort((a, b) => b.shift_mm - a.shift_mm);
            boardReport.preferred = { placed: settled.length, exact: settled.length - worst.length };
            if (worst.length) boardReport.preferred.shifted = worst.slice(0, 8);
            if (worst.length > 8) boardReport.preferred.shifted_more = worst.length - 8;
            const kept = [...preferred.keys()].filter((ref) => boardBefore.has(ref));
            if (kept.length) boardReport.preferred.kept = kept;
          }
          for (const part of arriving.filter((part) => rankOf(part.ref) === 1).sort(byClass)) shelf(part, true);
          const nearPassives = [];
          const nearTarget = new Map();
          const preferredNets = nets.slice().sort((a, b) => Number(a.name === "GND") - Number(b.name === "GND"));
          for (const part of arriving) {
            const prefix = prefixOf(part.ref);
            if (!["R", "C", "L", "D"].includes(prefix)) continue;
            for (const net of preferredNets) {
              const mine = net.pins.find((pin) => pin.ref === part.ref);
              if (!mine) continue;
              const icPin = net.pins.find((pin) => prefixOf(pin.ref) === "U");
              if (icPin) {
                nearPassives.push(part);
                nearTarget.set(part.ref, icPin);
                break;
              }
            }
          }
          const nearSet = new Set(nearPassives.map((part) => part.ref));
          const area = ({ ref }) => bounds.get(ref).w * bounds.get(ref).h;
          const ics = arriving.filter((part) => prefixOf(part.ref) === "U").sort((a, b) => area(b) - area(a) || byClass(a, b));
          const rest = arriving.filter((part) => prefixOf(part.ref) !== "U" && rankOf(part.ref) !== 1 && !nearSet.has(part.ref)).sort(byClass);
          for (const part of ics) shelf(part);
          const centersByRef = new Map([...[...boardBefore].filter((ref) => boardByRef.has(ref)).map((ref) => [ref, boardByRef.get(ref)]), ...moves.map((move) => [move.ref, move])]);
          const padsByRef = new Map();
          for (const part of nearPassives) {
            const target = nearTarget.get(part.ref);
            if (!padsByRef.has(target.ref)) {
              padsByRef.set(target.ref, k.pads([target.ref]));
            }
            const numbers = logicalNumbers(String(target.number));
            const pad = padsByRef.get(target.ref).find((one) => numbers.includes(String(one.number)));
            const icMove = centersByRef.get(target.ref);
            const icRow = boardByRef.get(target.ref);
            const { w, h } = bounds.get(part.ref);
            let done = false;
            if (pad && icMove && icRow) {
              const px = icMove.x + (pad.x / 1e6 - icRow.x);
              const py = icMove.y + (pad.y / 1e6 - icRow.y);
              const base = Math.hypot(w, h) / 2 + 1.5;
              const away = Math.atan2(py - icMove.y, px - icMove.x);
              const dirs = [away, 0, Math.PI / 2, Math.PI, -Math.PI / 2, away + Math.PI / 4, away - Math.PI / 4, away + Math.PI / 2, away - Math.PI / 2, away + (3 * Math.PI) / 4, away - (3 * Math.PI) / 4, away + Math.PI];
              for (const extra of [0, 0.5, 1, 1.5, 2, 3, 4, 6, 9]) {
                if (done) break;
                for (const dir of dirs) {
                  const cx = px + Math.cos(dir) * (base + extra);
                  const cy = py + Math.sin(dir) * (base + extra);
                  const gap = spacious && extra < 3 ? channel / 2 : 0;
                  const padded = rectAt(w + 2 * gap, h + 2 * gap, cx, cy);
                  if (fits(padded) && !clash(part.ref, padded, cx, cy)) {
                    placeAt(part, cx, cy, w, h, 0);
                    done = true;
                    break;
                  }
                }
              }
            }
            if (!done) shelf(part);
          }
          for (const part of rest) shelf(part);
          const moveCalls = [];
          if (holeCalls.length) {
            k.apply(holeCalls);
            const selection = holeCalls.map(call => call.args.reference);
            moveCalls.push({ command: "board.set_footprint_properties", args: { selection, board_only: true, exclude_from_position_files: true, exclude_from_bom: true } });
          }
          moveCalls.push(...moves.map(movePart));
          if (moveCalls.length) k.apply(moveCalls);
          if (finishing && !spec.dry_run && finishing.seconds >= 10 && !outside.length && !boardBefore.size && boardRows.length <= 120) {
            const free = arriving.filter(({ ref }) => !preferred.has(ref) && ["R", "C", "L", "D"].includes(prefixOf(ref))
              && !own.has(ref) && !through.has(ref)).sort(byClass);
            if (free.length) {
              shorter = connectedMoves({ free, moves, rects, rectAt, gap: spacious ? channel : channel / 2, fits, clash, poured: finishing.pour?.net, nearTarget });
            }
          }
          boardReport.outside_outline = outside;
          if (outside.length) boardReport.unplaced = outside.slice(0, 8).map(ref => {
            const { w, h, dx, dy } = bounds.get(ref);
            return {ref, size_mm: [w, h], centre_from_anchor_mm: [dx, dy]};
          });
          const {count, conflicts} = courtyardOverlaps();
          boardReport.courtyard_overlaps = count;
          if (conflicts.length) {
            const known = new Set(before.overlaps.conflicts.map(row => JSON.stringify(row)));
            boardReport.conflicts = conflicts.filter(row => !known.has(JSON.stringify(row))).slice(0, 8);
          }
        }
      }

      const boardNetNames = {};
      for (const net of nets) {
        const boardName = targetNet(net);
        if (boardName !== net.name && Object.keys(boardNetNames).length < 10) boardNetNames[net.name] = boardName;
      }
      const report = {
        parts: parts.filter((part) => !part.hole).length,
        placed: fresh.filter((part) => !part.hole).length,
        kept: parts.filter((part) => part.kept).length,
        labels,
        power_symbols: powerSymbols,
        no_connects: noConnects,
        nets: nets.length,
        rails: nets.filter((net) => net.rail).map((net) => net.name),
        unresolved,
        board_net_names: boardNetNames,
        next: ignored,
      };
      if (boardReport) report.board = boardReport;
      if (unresolved.length) report.next.push("Check the footprint assignments of the unresolved references before routing.");
      if (boardReport?.outside_outline.length) {
        report.next.unshift('Some parts did not fit. Check courtyard and keepouts. In a dry run set board.anchors_mm by reference. For placed parts use board.set_footprint_properties with selection, x and y in nm.');
      }
      return report;
    };

    const noCopper = () => ["track", "via"].every(kind => !k.find({ kind, fields: ["id"], limit: 1 }).matches);
    const copperRows = (geometry = false) => ["track", "via"].flatMap(kind => {
      const fields = !geometry ? ["id"] : kind === "via" ? ["id", "net", "x", "y"] : ["id", "net", "layer", "x1", "y1", "x2", "y2"];
      return k.find({ kind, fields, limit: 1000000 });
    });
    const runsOf = (net, rows) => {
      const pads = [...k.find({ kind: "pad", fields: ["*"], limit: 1000000 })].filter((pad) => pad.net === net);
      const inPad = (x, y, layer) => pads.some((pad) => pad.layers.includes(layer) && Math.hypot(pad.x - x, pad.y - y) < Math.min(pad.w, pad.h) / 2);
      const endsOf = (row) => (row.x1 === undefined ? [[row.x, row.y]] : [[row.x1, row.y1], [row.x2, row.y2]]);
      const touches = (row, x, y) => {
        const [[x1, y1], [x2, y2] = [x1, y1]] = endsOf(row);
        const along = Math.max(0, Math.min(1, ((x - x1) * (x2 - x1) + (y - y1) * (y2 - y1)) / ((x2 - x1) ** 2 + (y2 - y1) ** 2 || 1)));
        return Math.hypot(x - x1 - along * (x2 - x1), y - y1 - along * (y2 - y1)) < 0.002;
      };
      const parent = rows.map((_, index) => index);
      const root = (index) => (parent[index] === index ? index : (parent[index] = root(parent[index])));
      rows.forEach((row, index) => {
        for (const [x, y] of endsOf(row)) {
          if (row.layer && inPad(x, y, row.layer)) continue;
          rows.forEach((other, at) => {
            if ((!row.layer || !other.layer || row.layer === other.layer) && touches(other, x, y)) parent[root(index)] = root(at);
          });
        }
      });
      const runs = new Map();
      rows.forEach((row, index) => runs.set(root(index), [...(runs.get(root(index)) ?? []), row]));
      return [...runs.values()];
    };
    const leaveToPour = (net, rows) => {
      const removed = [];
      if (!rows.length || rows.length > 400) return removed;
      let before = copperState();
      if (!before.complete || before.nets[net]) return removed;
      const queue = [runsOf(net, rows)];
      const until = Date.now() + Math.min(finishing.seconds, 20) * 1000;
      let longest = 0;
      for (let tries = 0; queue.length && tries < 48 && Date.now() + longest < until; tries += 1) {
        const began = Date.now();
        const group = queue.shift();
        const gone = group.flat();
        const trial = k.attempt(() => {
          k.apply("item.delete", { ids: gone.map((row) => row.id) });
          const fill = k.apply("zone.fill", {}).output[0];
          if (fill.refused.length || !fill.refill_converged) return false;
          const now = copperState();
          if (!before.accepts(now)) return false;
          before = now;
          return true;
        });
        if (trial.ok) removed.push(...gone);
        else if (group.length > 1) queue.push(group.slice(0, group.length >> 1), group.slice(group.length >> 1));
        longest = Math.max(longest, Date.now() - began);
      }
      return removed;
    };

    const finish = (report, seconds, note, viaCost) => {
      const onBoard = partRefs();
      const blocked = [];
      const missing = parts.filter((part) => !onBoard.has(part.ref)).map((part) => part.ref);
      if (missing.length) blocked.push(`not on the board: ${missing.slice(0, 8).join(", ")}`);
      const outside = report.board.outside_outline;
      if (outside.length) blocked.push(`did not fit: ${outside.slice(0, 8).join(", ")}`);
      const overlaps = report.board.courtyard_overlaps - before.overlaps.count;
      const clashes = report.board.conflicts ?? [];
      if (overlaps > 0 || clashes.length) {
        const pairs = clashes.map(row => row.parts.join(" / ")).join(", ");
        blocked.push("courtyard conflict" + (pairs ? ": " + pairs : " after placement"));
      }
      if (blocked.length) {
        report.next = ["Nothing was kept. Set board.anchors_mm or a larger board.size_mm, give each part a footprint, then run the same build again."];
        return { applied: false, blocked };
      }

      const done = { applied: spec.dry_run !== true };
      const added = [...onBoard].filter((ref) => !before.refs.has(ref));
      const wanted = new Set(nets.map(targetNet));
      const open = Object.keys(k.board.opens({ limit: 0 }).nets).filter((net) => wanted.has(net));
      let routed = 0;
      let held;
      if (open.length && spec.dry_run === true) {
        done.route = { nets: open.length, run: false };
      } else if (open.length) {
        const shove = noCopper();
        if (finishing.pour) held = new Set(shove ? [] : copperRows().map(row => row.id));
        const options = { nets: open, retry: true, shove, max_seconds: seconds, check: "fast" };
        if (viaCost !== undefined) options.via_cost = k.mm(viaCost);
        const result = k.apply("board.autoroute", options).output[0];
        routed = result.routed;
        done.route = { routed, of: result.connections, vias: result.vias, shove };
        if (viaCost !== undefined) done.route.via_cost_mm = viaCost;
        if (result.stopped) done.route.stopped = result.stopped;
        if (result.open_by?.next) done.route.next = result.open_by.next;
      }

      const zones = k.find({ kind: "zone", fields: ["net", "layers", "keepout", "teardrop"], limit: 1000000 }).filter((zone) => !zone.teardrop && !zone.keepout);
      let poured = false;
      if (finishing.pour) {
        const { net, layers, settings } = finishing.pour;
        const kept = layers.filter((layer) => zones.some((zone) => zone.net === net && zone.layers.split(" ").includes(layer)));
        const missingLayers = layers.filter((layer) => !kept.includes(layer));
        const routedHere = held && copperRows(true).filter((row) => row.net === net && !held.has(row.id));
        done.pour = { net, added: missingLayers, kept };
        if (missingLayers.length) {
          const result = pourForBuild({ bridge: true, ...settings, net, layers: missingLayers }, note);
          if (result.bridges) done.pour.bridges = result.bridges;
          if (result.starved_thermal) done.pour.starved_thermal = result.starved_thermal;
          poured = true;
        }
        if (routedHere?.length) {
          const live = poured && new Set(copperRows().map(row => row.id));
          const removed = leaveToPour(net, live ? routedHere.filter(row => live.has(row.id)) : routedHere);
          const vias = removed.filter((row) => row.x1 === undefined).length;
          if (removed.length) done.pour.replaced = { tracks: removed.length - vias, vias };
          if (done.route) done.route.vias -= vias;
        }
      }
      if (!poured && !routed && added.length && zones.length) {
        const fill = k.apply("zone.fill", {}).output[0];
        if (fill.refused.length || !fill.refill_converged) {
          throw new Error("Build rolled back. " + (fill.warnings?.join(" ") || "Zone refill did not converge. Check pour priorities and spacing."));
        }
      }
      if (added.length) {
        const tidy = k.apply("board.tidy_silkscreen", { refs: added, rotate: true, apply: true }).output[0];
        done.silk = { moved: tidy.moves.length, left: tidy.stays.slice(0, 8) };
        if (tidy.stays.length > done.silk.left.length) done.silk.left_more = tidy.stays.length - done.silk.left.length;
        const turned = tidy.moves.filter(m => m.turn_degrees).length;
        if (turned) done.silk.turned = turned;
      }
      const { total, nets: byNet } = k.board.opens({ limit: 0 });
      done.unconnected = { total, nets: Object.keys(byNet).slice(0, 8) };
      if (spec.dry_run === true) report.next.push("Run the same build without dry_run to route it.");
      else if (total && !done.route?.next) report.next.push("Inspect the remaining endpoints with kelvin.board.opens(). Keep the connected tracks.");
      return done;
    };

    if (spec.dry_run !== true && !finishing && !boardSpec) return run();
    let report = null;
    const tried = k.attempt(() => {
      report = run();
      if (report.error) return false;
      if (finishing) {
        let seconds = finishing.seconds;
        if (shorter.length && !report.board.courtyard_overlaps && !report.board.conflicts?.length && noCopper()) {
          const start = Date.now();
          const budget = Math.floor(seconds / 2);
          let remaining = budget;
          for (const viaCost of [undefined, 2]) {
            const notes = [];
            let blockedByCopper = false;
            const trial = k.attempt(() => {
              k.apply(shorter);
              if (courtyardOverlaps().count) return false;
              const candidate = { ...report, next: [...report.next] };
              const done = finish(candidate, remaining, text => notes.push(text), viaCost);
              if (!done.applied || done.route?.stopped) return false;
              if (done.unconnected.total || done.pour?.starved_thermal) {
                blockedByCopper = true;
                return false;
              }
              const drc = k.drc({ refill: true, parity: true });
              const libraryFindings = severity => drc.rules.filter(row => row.severity === severity && libraryRules.has(row.rule)).reduce((total, row) => total + row.count, 0);
              if (drc.errors > libraryFindings("error") || drc.warnings > libraryFindings("warning") || drc.unconnected.length || drc.parity.length || drc.coverage?.parity !== "compared" || drc.zone_fill?.complete !== true) return false;
              done.repositioned = shorter.length;
              return { ...candidate, finish: done };
            });
            if (trial.error) throw trial.error;
            if (trial.ok) {
              for (const text of notes) k.log(text);
              report = trial.value;
              break;
            }
            const spent = Math.ceil((Date.now() - start) / 1000);
            remaining = budget - spent;
            if (!blockedByCopper || remaining < Math.max(2, spent)) break;
          }
          seconds -= Math.min(budget, Math.ceil((Date.now() - start) / 1000));
        }
        if (!report.finish) report.finish = finish(report, seconds);
      }
      return spec.dry_run !== true && report.finish?.applied !== false;
    });
    if (tried.error) throw tried.error;
    return report;
  };

  return { build, resolve };
})();
