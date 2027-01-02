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
  const TIDY_PARTS = 250;
  const SECTION_PARTS = 8;
  const PAPERS = [["A4", 297, 210], ["A3", 420, 297], ["A2", 594, 420], ["A1", 841, 594], ["A0", 1189, 841]];
  const textMm = (text) => String(text).length * 1.1;
  const grid = (mm) => mm100(Math.round(mm / 1.27) * 1.27);
  const powerAngle = (name, side) => (/GND|VSS|VEE|Earth|^-/i.test(name) ? { left: 270, right: 90, top: 180, bottom: 0 } : { left: 90, right: 270, top: 0, bottom: 180 })[side];
  const shelve = (boxes, top) => {
    const wide = Math.ceil(Math.sqrt(boxes.reduce((area, [w, h]) => area + (w + 5) * (h + 5), 0) * 1.6));
    let found;
    for (const [paper, width, height] of [...PAPERS, ["A0", Math.max(PAPERS.at(-1)[1], wide), Infinity]]) {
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
      if (!found.length) {
        const other = pins.filter((pin) => sameWord(lower, (pin.name || "").toLowerCase()));
        if (other.length && isOnePin(other)) found = other;
      }
    }
    return found;
  };
  const sameWords = [["vin", "vi", "in"], ["vout", "vo", "out"], ["vcc", "vdd"], ["gnd", "vss"], ["a", "anode"], ["k", "cathode"], ["en", "enable"], ["d+", "dp"], ["d-", "dn", "dm"]];
  const sameWord = (one, two) => sameWords.some((words) => words.includes(one) && words.includes(two));
  const isOnePin = (found) => {
    const [first] = found;
    return !!first.name && !/^(~|n\.?c\.?|dnc|dnu)$/i.test(first.name) && found.every((pin) => pin.name === first.name && pin.unit === first.unit && pin.kind !== "no_connect");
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
    .map(pin => ({n:pin.number, name:pin.name === "~" ? "" : pin.name, kind:pin.type, unit:pin.unit, side:pin.side}));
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

  const KIND_OF = { R: "resistor", C: "capacitor", L: "inductor", D: "diode", LED: "led", F: "fuse", FB: "ferrite", Y: "crystal", X: "crystal", RV: "potentiometer", TP: "test point", H: "mounting", SW: "switch", TH: "thermistor" };
  const HOLE_SYMBOL = "Mechanical:MountingHole";
  const BOARD_KEYS = ["place", "size_mm", "origin_mm", "radius_mm", "holes", "labels", "title", "anchors_mm", "preferred_mm", "preferred_max_shift_mm", "keepouts"];
  const BOARD_ADVICE = [
    [/width|height|^size|dimension/i, "write size_mm: [width, height]"],
    [/origin|offset|top.?left/i, "write origin_mm: [x, y], the board point of the top left corner"],
    [/radius|round|corner/i, "write radius_mm: 3 for rounded corners"],
    [/label|silk|text|legend/i, 'write labels: {"J1.1": "5V", J1: "DC IN"}'],
    [/outline|shape|polygon/i, "draw it with kelvin.board.setOutline before build"],
    [/keep.?out|rule.?area|antenna/i, "write keepouts: [{name, box_mm, layers, forbids}]"],
    [/prefer|near|approx|close/i, "write preferred_mm: {U1: [x, y]} for a soft point, or anchors_mm for an exact one"],
    [/anchor|position|fixed/i, "write anchors_mm: {J1: [x, y]}"],
    [/hole/i, 'write holes: 4, or holes: {count: 4, size: "M2.5", inset_mm: 3.5}'],
    [/place/i, 'write place: "auto"'],
    [/pour|zone|ground/i, "use the top-level finish: {pour: {net, layers}}"],
    [/route|finish/i, "use the top-level finish: true"],
    [/layer|stackup|thick/i, "set up the board before build"],
  ];
  const CORNER_MM = 2;
  const FAR_MM = 5;
  const STRAY_MM = 3;
  const STITCH_MM = 6;
  const POUR_GAP_MM = 0.25;
  const FRONT_VIA_MM = 25;
  const TWINS = [[/P$/, "N"], [/P$/, "M"], [/\+$/, "-"], [/H$/, "L"]];
  const RAIL_MM = 0.25;
  const HEAT_PAD_MM = 2.2;
  const ROUTE_TRIALS = [[true, { shove: false, retry: false }], ["again"], [true, { shove: false }], ["again"], [false, { shove: true }], ["again"], ["front", { shove: false }]];
  const HEAT_TAB_MM = 1.5;
  const HEAT_REACH_MM = 6;
  const HEAT_PITCH_MM = 1;
  const RETURN_MM = 1.2;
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
        const found = same.length === 1 ? ruleAreas(k.query("item", { document: "board", id: same[0].id }).text, copper)[0] : null;
        if (same.length > 1) wrong(`names ${shown(name)}, which ${same.length} rule areas on the board already have`, "rename or delete the extra rule areas first");
        else if (found && !(isRectangle(found, corners) && sameSet(found.layers, layers) && sameSet(found.forbids, forbids))) {
          const xs = found.corners.map(([x]) => x / 1e6), ys = found.corners.map(([, y]) => y / 1e6);
          wrong(`differs from the rule area ${shown(name)} already on the board (bounds ${shown([Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)])}, ${found.corners.length} corners, layers ${shown(found.layers)}, forbids ${shown(found.forbids)})`, "build never edits a rule area: give its present values, use another name, or delete it first");
        } else keepouts.push({ name, corners, layers, forbids, kept: Boolean(found) });
      }
    }
    return keepouts;
  };

  const movePart = move => ({
    command: "board.set_footprint_properties",
    args: { selection: [move.ref], x: Math.round(move.x * 1e6), y: Math.round(move.y * 1e6), orientation: move.angle },
  });

  const build = (spec, pourForBuild, copperState, layouts, showReferences, traced) => {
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
    checkKeys(spec, "spec", "spec", ["parts", "nets", "rails", "ignore", "unused", "sheet", "board", "finish", "dry_run", "sections", "notes"]);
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
    const wantedParts = isObject(spec.parts)
      ? Object.entries(spec.parts).map(([ref, given]) => (typeof given === "string" ? { ref, pick: given } : isObject(given) ? { ref, ...given } : given))
      : Array.isArray(spec.parts) ? spec.parts : [];
    const assumed = [];
    const railsNamed = Array.isArray(spec.rails) ? spec.rails.map(String) : [];
    if (!wantedParts.length) {
      problem({ part: "spec", why: "parts is missing or empty", fix: 'give parts: {R1: "10k 0805", U1: "NE555 DIP-8", J1: "screw terminal 2"} or [{ref: "U1", symbol: "Timer:NE555P"}]' });
    }
    const existingByRef = new Map();
    for (const row of k.find({ kind: "symbol", fields: ["ref", "lib", "value", "footprint", "sheet"], limit: 1000000 })) {
      if (!existingByRef.has(row.ref)) existingByRef.set(row.ref, []);
      existingByRef.get(row.ref).push(row);
    }
    const documents = k.query("summary").sheets;
    const top = { sheet: "/", document: (documents.find((sheet) => sheet.path.split("/").length === 2) || documents[0])?.document, uses: ["/"] };
    const sheets = [...k.find({ kind: "sheet", fields: ["sheet"], limit: 1000 })].map(({ sheet }, index) => ({ sheet, document: documents[index]?.document })).filter(({ sheet }) => sheet !== "/");
    for (const one of sheets) one.uses = sheets.filter((other) => other.document === one.document).map((other) => other.sheet);
    const sheetNamed = (name) => {
      const want = `/${String(name).replace(/^\/+|\/+$/g, "")}/`.toLowerCase();
      if (want === "//" || String(name) === top.document) return top;
      return sheets.find(({ sheet }) => sheet.toLowerCase() === want) ?? sheets.find(({ sheet }) => sheet.toLowerCase().endsWith(want)) ?? sheets.find(({ document }) => document === name);
    };
    const sheetOf = (name, part) => {
      const found = typeof name === "string" ? sheetNamed(name) : undefined;
      if (!found) {
        const bare = String(name).replace(/^\/+|\/+$/g, "");
        const add = bare && !bare.includes("/") ? `add it first with kelvin.add({kind: "sheet", name: ${JSON.stringify(bare)}, file: ${JSON.stringify(`${bare.toLowerCase().replace(/[^a-z0-9_-]+/g, "_")}.kicad_sch`)}, x: 25.4, y: 25.4, w: 25.4, h: 20.32}), or ` : "";
        problem({ part, field: "sheet", why: `sheet ${shown(name)} is not a sheet of this design`, fix: `${add}use one of ${["/", ...sheets.map(({ sheet }) => sheet)].slice(0, 12).join(", ")}` });
      }
      return found ?? top;
    };
    const design = new Map();
    let wantedNets = isObject(spec.nets) ? spec.nets : {};
    const pinNumber = (row) => String(row.pin).slice(String(row.pin).lastIndexOf(".") + 1);
    const lastName = (net) => net.slice(net.lastIndexOf("/") + 1);
    const placeOf = (name) => sheets.find(({ sheet }) => sheet === name) ?? top;
    const refOf = (entry) => (typeof entry === "string" ? entry.trim().split(".")[0] : undefined);
    const ports = [];
    let home = spec.sheet == null ? top : sheetOf(spec.sheet, "spec");
    if (existingByRef.size) {
      for (const row of k.find({ kind: "pin", fields: ["*"], limit: 1000000 })) {
        if (!row.net) continue;
        if (!design.has(row.net)) design.set(row.net, []);
        design.get(row.net).push(row);
      }
      if (spec.sheet == null && sheets.length) {
        const near = new Map();
        for (const [name, entries] of Object.entries(wantedNets)) {
          if (railByName(name) || railsNamed.includes(name) || !Array.isArray(entries) || !entries.some((entry) => refOf(entry) && !existingByRef.has(refOf(entry)))) continue;
          for (const row of entries.flatMap((entry) => existingByRef.get(refOf(entry)) ?? []).slice(0, 64)) near.set(row.sheet, (near.get(row.sheet) ?? 0) + 1);
        }
        const [busiest] = [...near].sort((a, b) => b[1] - a[1] || b[0].length - a[0].length);
        if (busiest) home = placeOf(busiest[0]);
      }
      wantedNets = Object.fromEntries(Object.entries(wantedNets).map(([name, entries]) => {
        const leaving = Array.isArray(entries) ? entries.find(isObject) : undefined;
        if (!leaving) return [name, entries];
        const from = sheets.find(({ uses }) => uses.length === Object.keys(leaving).length && Object.keys(leaving).every((use) => uses.includes(sheetNamed(use)?.sheet)));
        const inside = entries.filter((entry) => entry !== leaving);
        if (!from || !inside.length || !Object.values(leaving).every((to) => typeof to === "string" && to.trim())) {
          problem({ net: name, why: `${shown(leaving)} does not say where net ${name} leaves each use of a sheet`, fix: `name every use of the sheet once, each with a pin or a net outside, such as ${name}: ["R101.1", ${shown(Object.fromEntries((sheets.find(({ sheet }) => sheet === home.sheet) ?? sheets[0])?.uses.map((use, index) => [use.split("/").at(-2), `J4.${index + 1}`]) ?? []))}]` });
          return [name, inside];
        }
        ports.push({ name, from, entries: inside, leaving: Object.fromEntries(Object.entries(leaving).map(([use, to]) => [sheetNamed(use).sheet, to.trim()])) });
        return [name, inside];
      }));
      for (const port of ports) {
        const uses = Object.keys(port.leaving).map((use) => use.split("/").at(-2));
        const shared = uses.length > 1 ? uses[0].slice(0, [...uses[0]].findIndex((_, at) => uses.some((use) => use[at] !== uses[0][at]))) : "";
        port.outside = Object.entries(port.leaving).map(([use, to]) => {
          const parent = use.replace(/[^/]+\/$/, "");
          const pin = /^[A-Za-z][A-Za-z0-9_]*\.[^.]+$/.test(to);
          const [listed] = Object.entries(wantedNets).find(([, entries]) => pin && Array.isArray(entries) && entries.includes(to)) ?? [];
          const [held] = [...design].find(([, rows]) => pin && rows.some((row) => `${row.ref}.${pinNumber(row)}` === to || `${row.ref}.${row.name}` === to)) ?? [];
          const net = listed ?? (!pin ? to.replace(/^\/+/, "") : held && !held.startsWith("Net-(") && !held.startsWith("unconnected-") ? lastName(held)
            : `${port.name}_${use.split("/").at(-2).slice(shared.length).replace(/[^A-Za-z0-9]+/g, "_")}`);
          if (!listed) wantedNets[net] = [...(wantedNets[net] ?? []), ...(pin ? [to] : [])];
          return { use, parent, net };
        });
      }
      wantedNets = Object.fromEntries(Object.entries(wantedNets).map(([name, pins]) => {
        const [row] = name.startsWith("Net-(") && Array.isArray(pins) ? design.get(name) ?? [] : [];
        return row ? [`${row.ref}_${pinNumber(row)}`, [...new Set([...pins, `${row.ref}.${pinNumber(row)}`])]] : [name, pins];
      }));
      for (const entry of Object.values(wantedNets).flat()) {
        const ref = refOf(entry);
        const [row] = existingByRef.get(ref) ?? [];
        if (!row || partsByRef.has(ref) || wantedParts.some((part) => part?.ref === ref)) continue;
        const pins = [...k.find({ kind: "pin", ref, fields: ["*"], limit: 1000000 })].map((pin) => ({ n: pinNumber(pin), name: pin.name || "", kind: pin.type || "", unit: Number(pin.unit) || 1 }));
        const part = { ref, symbol: row.lib, footprint: row.footprint || "", value: row.value || "", card: { pins }, kept: true, blocked: false, implied: true, home: placeOf(row.sheet) };
        partsByRef.set(ref, part);
        parts.push(part);
      }
    }
    const heldNet = (name) => [`${home.sheet}${name}`, `/${name}`, name].find((one) => design.has(one)) ?? (([only, ...more]) => more.length ? undefined : only)([...design.keys()].filter((one) => !one.startsWith("Net-(") && lastName(one) === name));
    for (const [index, raw] of wantedParts.entries()) {
      const at = `parts[${index}]`;
      if (!isObject(raw)) {
        problem({ part: at, why: `expected an object with ref and symbol or pick, found ${shown(raw)}`, fix: '{ref: "R1", pick: "res 10k 0603"}' });
        continue;
      }
      const ref = raw.ref;
      checkKeys(raw, at, typeof ref === "string" && ref || at, ["ref", "pick", "symbol", "value", "footprint", "sheet", "at_mm"]);
      if (typeof ref !== "string" || (!traced && !/^[A-Za-z][A-Za-z0-9_]*$/.test(ref))) {
        problem({ part: typeof ref === "string" && ref ? ref : at, why: `${shown(ref)} is not a reference such as R1`, fix: 'write ref: "R1"' });
        continue;
      }
      if (partsByRef.has(ref)) {
        problem({ part: ref, why: `${ref} is listed twice in parts`, fix: "give each part its own ref" });
        continue;
      }
      const part = { ref, symbol: null, footprint: "", value: "", card: null, kept: false, blocked: false, home: raw.sheet == null ? home : sheetOf(raw.sheet, ref) };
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
          const kind = KIND_OF[ref.match(/^[A-Za-z]+/)[0].toUpperCase()];
          const lib = /^[^\s:]+:[^\s:]+$/.test(raw.pick);
          picked = lib ? { symbol: raw.pick } : k.lib.pick(kind ? `${raw.pick} ${kind}` : raw.pick);
          if (picked.assumed && raw.footprint == null) assumed.push(`${ref} ${picked.note?.startsWith("took ") ? `${picked.symbol} ` : ""}${picked.footprint}`);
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
          part.home = placeOf(existing[0].sheet);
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
      if (traced && isObject(entry)) return entry;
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
    const sectionOf = new Map();
    const partOf = (name) => partsByRef.has(name) ? name : String(name).replace(/(\d)[A-Z]$/, "$1");
    const sections = [];
    if (spec.sections !== undefined && spec.sections !== null) {
      const fix = 'write sections: {"3.3 V supply": ["U2", "C1", "C2"], "Indicators": {at: {R7: [0, 0, 90], D1: [8, 0, 180]}}}';
      if (!isObject(spec.sections)) problem({ part: "spec", field: "sections", why: `sections is ${shown(spec.sections)}`, fix });
      else for (const [title, held] of Object.entries(spec.sections)) {
        const drawn = isObject(held) && isObject(held.at) && Object.keys(held).every((key) => key === "at" || key === "wires");
        if (!title.trim() || !Array.isArray(held) && !drawn) {
          problem({ part: "spec", field: "sections", why: `section ${shown(title)} is ${shown(held)}`, fix });
          continue;
        }
        const refs = drawn ? Object.keys(held.at) : held;
        sections.push({ title, refs, ...(drawn ? held : {}) });
        for (const ref of refs) {
          if (!partsByRef.has(partOf(ref))) problem({ part: "spec", field: "sections", why: `${shown(ref)} in section ${shown(title)} is not one of the parts`, fix: "list references of this spec" });
          else if (sectionOf.has(ref)) problem({ part: "spec", field: "sections", why: `${ref} is in the sections ${shown(sectionOf.get(ref))} and ${shown(title)}`, fix: `keep ${ref} in one section` });
          else sectionOf.set(ref, title);
        }
      }
    }
    if (spec.notes !== undefined && spec.notes !== null && !(Array.isArray(spec.notes) && spec.notes.every((note) => typeof note === "string" && note.trim()))) {
      problem({ part: "spec", field: "notes", why: `notes is ${shown(spec.notes)}`, fix: 'write notes: ["The sensor answers at I2C address 0x44."]' });
    }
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
          if (found.length === 1 || found.length > 1 && isOnePin(found)) for (const pin of found) ignoreResolved.add(`${part.ref}.${pin.n}#${pin.unit}`);
          else if (found.length > 1) problem({ part: part.ref, why: `${parsed.ref}.${parsed.token} in ignore matches pins ${pinsShown(found, parsed.token)}`, fix: `write the pin number in ignore, such as "${part.ref}.${found[0].n}"` });
          else problem({ part: part.ref, why: `${part.ref} has no pin ${shown(parsed.token)} for ignore`, fix: pinFix(part, parsed.token) });
        }
      }
    }

    const nets = [];
    const together = [];
    const visited = new Map();
    const pads = new Map();
    if (spec.nets !== undefined && spec.nets !== null && !isObject(spec.nets)) {
      problem({ part: "spec", why: `nets is ${shown(spec.nets)}`, fix: 'write nets: {"EN": ["U1.45", "R1.2"]}' });
    }
    for (const [rawName, rawPins] of Object.entries(wantedNets)) {
      const given = traced?.get(rawName);
      const asked = given ? given.label : rawName.replace(/^\/+/, "");
      const name = !given && asked.includes("/") && design.has(`/${asked}`) ? lastName(asked) : asked;
      if (!name) {
        problem({ net: rawName, why: "a net has no name", fix: 'write nets: {"EN": ["U1.45", "R1.2"]}' });
        continue;
      }
      const held = given ? undefined : asked === name ? heldNet(name) : `/${asked}`;
      const port = ports.some((one) => one.outside.some(({ net }) => net === name) || one.name === name);
      const rail = given ? Boolean(given.power) : railsGiven?.has(name) || (held ? !held.startsWith("/") && !held.startsWith("Net-(") : !railsGiven && railByName(name));
      const net = { name, rail, pins: [], held, wide: Boolean(given?.global) };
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
        if (found.length > 1 && !group && !traced && !isOnePin(found)) {
          problem({ net: name, why: `${part.ref}.${parsed.token} matches pins ${pinsShown(found, parsed.token)} of ${part.symbol}`, fix: `write a pin number such as "${part.ref}.${(found.find((pin) => pin.n !== parsed.token) || found[0]).n}"` + (found.every(pin => pin.name === parsed.token) ? `, or "${entry}[*]" for all of them` : "") });
          continue;
        }
        if (found.length > 1 && !group) together.push(`${part.ref}.${found[0].name} ${found.map((pin) => pin.n).join(",")}`);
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
      if (!rawPins.length && !port) problem({ net: name, why: `net ${name} has no pins`, fix: `connect at least two pins to ${name}, or remove the net` });
      else if (rawPins.length - aliases === 1 && net.pins.length === 1 && !traced && !rail && !held && !port) problem({ net: name, why: `net ${name} has one pin, ${net.pins[0].ref}.${net.pins[0].number}`, fix: "connect at least two pins, or list the net in rails to allow one pin" });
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
        if (pin.kind === "power_in" && !part.implied && !traced) {
          problem({ part: part.ref, why: `${part.ref}.${pin.n} (${pin.name || pin.n}) is power_in and in no net`, fix: `connect ${part.ref}.${pin.n}, or add "${part.ref}.${pin.n}" to ignore` });
        }
      }
      if (!part.kept && nets.length && !connected && unchecked && terminals.size > 1) unwired.push(part.ref);
    }

    if (spec.dry_run !== undefined && spec.dry_run !== null && typeof spec.dry_run !== "boolean") {
      problem({ part: "spec", why: `dry_run is ${shown(spec.dry_run)}`, fix: "write dry_run: true or leave it out" });
    }

    const seated = wantedParts.filter((part) => isObject(part) && typeof part.ref === "string" && part.at_mm != null).map((part) => [part.ref, part.at_mm]);
    const boardSpec = !seated.length ? spec.board ?? null : spec.board == null || isObject(spec.board) ? { ...spec.board, anchors_mm: { ...spec.board?.anchors_mm, ...Object.fromEntries(seated) } } : spec.board;
    if (boardSpec !== null && !isObject(boardSpec)) {
      problem({ part: "board", why: `board is ${shown(boardSpec)}`, fix: 'write board: {place: "auto", size_mm: [30, 45], holes: 4}' });
    }
    const boardPlace = !isObject(boardSpec) ? undefined
      : boardSpec.place === undefined && ["size_mm", "holes", "anchors_mm", "preferred_mm", "keepouts", "radius_mm"].some((key) => boardSpec[key] != null) ? "auto" : boardSpec.place;
    const boardSize = isObject(boardSpec) ? boardSpec.size_mm : undefined;
    const boardOrigin = isObject(boardSpec) ? boardSpec.origin_mm ?? undefined : undefined;
    const holeSpec = isObject(boardSpec) && isObject(boardSpec.holes) ? boardSpec.holes : {};
    const holePoints = Array.isArray(holeSpec.at_mm) ? holeSpec.at_mm : null;
    const holeNeed = `hole ${typeof holeSpec.size === "number" ? `M${holeSpec.size}` : holeSpec.size ?? "M2"}`;
    const holeInset = holeSpec.inset_mm ?? 3.5;
    const boardHoles = !isObject(boardSpec) ? 0 : isObject(boardSpec.holes) ? holePoints?.length ?? holeSpec.count ?? 4 : boardSpec.holes ?? 0;
    const boardLabels = isObject(boardSpec) ? isObject(boardSpec.labels) ? Object.entries(boardSpec.labels).map(([near, text]) => ({ text, near })) : boardSpec.labels ?? [] : [];
    const anchors = new Map();
    const preferred = new Map();
    let preferredLimit = Infinity;
    let outlineMm = null;
    let keepouts = [];
    const drawn = isObject(boardSpec) ? k.board.outline() : null;
    const polygons = (drawn?.polygons || []).filter(one => one.outline?.length >= 3);
    const boardRadius = !isObject(boardSpec) ? 0 : boardSpec.radius_mm ?? (polygons.length || !Array.isArray(boardSize) ? 0 : Math.min(CORNER_MM, Math.min(...boardSize) / 10));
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
      const originValid = boardOrigin === undefined || (Array.isArray(boardOrigin) && boardOrigin.length === 2 && boardOrigin.every(Number.isFinite));
      if (!originValid || (boardOrigin !== undefined && (polygons.length || !boardSize))) {
        problem({ part: "board", why: `board.origin_mm is ${shown(boardOrigin)}${polygons.length ? " and the board already has an outline" : ""}`, fix: polygons.length ? "leave origin_mm out" : "give origin_mm as [x, y] of the top left corner in millimetres, with size_mm" });
      }
      if (!Number.isInteger(boardHoles) || boardHoles < 0 || boardHoles > 8) {
        problem({ part: "board", why: `board.holes is ${shown(boardSpec.holes)}`, fix: "give holes as a count from 0 to 8, such as holes: 4" });
      } else if (Object.keys(holeSpec).some((key) => !["count", "size", "inset_mm", "at_mm"].includes(key)) || typeof holeInset !== "number" || !(holeInset > 0)
          || (holeSpec.at_mm !== undefined && !(holePoints ?? [null]).every((at) => Array.isArray(at) && at.length === 2 && at.every(Number.isFinite)))) {
        problem({ part: "board", why: `board.holes is ${shown(boardSpec.holes)}`, fix: 'write holes: {count: 4, size: "M2.5", inset_mm: 3.5}, or {size: "M3", at_mm: [[105, 105], [135, 105]]}' });
      } else if (boardHoles > 0) {
        try {
          k.lib.pick(holeNeed);
          const missing = cardOf(HOLE_SYMBOL).failed;
          if (missing) throw new Error(missing);
        } catch (error) {
          problem({ part: "board", why: `holes: ${causeOf(error)}`, fix: "remove holes, or place mounting holes with board.place_footprint" });
        }
      }
      if (typeof boardRadius !== "number" || !(boardRadius >= 0) || (Array.isArray(boardSize) && boardRadius * 2 > Math.min(...boardSize))) {
        problem({ part: "board", why: `board.radius_mm is ${shown(boardRadius)}`, fix: "give the corner radius in millimetres, at most half of the shorter side, such as 3" });
      } else if (boardRadius && polygons.length) {
        problem({ part: "board", why: "board.radius_mm does nothing: the board already has an outline", fix: "leave radius_mm out, or draw the outline with kelvin.board.setOutline({rect, radius})" });
      }
      const pinNamed = (near) => typeof near === "string" && partsByRef.get(near.split(".")[0])?.footprint;
      if (!Array.isArray(boardLabels) || !boardLabels.every((label) => isObject(label) && typeof label.text === "string" && label.text && pinNamed(label.near) && Object.keys(label).every((key) => ["text", "near", "size_mm"].includes(key)))) {
        problem({ part: "board", why: `board.labels is ${shown(boardLabels)}`, fix: 'write labels: {"J1.1": "5V", "J1.2": "GND", J1: "DC IN"}: a part of this spec, with its pad number or alone' });
      }
      if (boardSpec.title !== undefined && (typeof boardSpec.title !== "string" || !boardSpec.title.trim())) {
        problem({ part: "board", why: `board.title is ${shown(boardSpec.title)}`, fix: 'write title: "FAN CONTROLLER REV A"' });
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
        if (Array.isArray(boardSize) && boardSize.length === 2) {
          const [left, top] = originValid && boardOrigin ? boardOrigin : [100, 100];
          outlineMm = [left, top, left + boardSize[0], top + boardSize[1]];
        }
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
            problem({part:ref, why:"invalid board anchor", fix:`give [x,y] in mm within ${shown(outlineMm)}${polygons.length || boardOrigin ? "" : ", or set board.origin_mm: [x,y] of the top left corner to use another board's coordinates"}, optionally followed for parts by a multiple of 90 degrees from -360 to 360`});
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

    const homeOf = (net) => partsByRef.get(net.pins[0]?.ref)?.home ?? top;
    const drawnIn = (pin) => sectionOf.get(`${pin.ref}${String.fromCharCode(64 + Number(pin.unit))}`) ?? sectionOf.get(pin.ref);
    for (const net of nets) {
      if (net.rail || net.held || ports.some((one) => one.name === net.name)) continue;
      const seen = new Set(net.pins.map(drawnIn));
      if (seen.size > 1 && net.pins.every((pin) => !partsByRef.get(pin.ref).kept && partsByRef.get(pin.ref).home.document === top.document)) net.wide = true;
    }
    const targetNet = (net) => net.wide ? net.name : net.held ?? (net.rail ? net.name : `${homeOf(net).sheet}${net.name}`);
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
    const rowsByRef = new WeakMap();
    const rowsOf = (rows, ref) => {
      let held = rowsByRef.get(rows);
      if (!held) {
        held = new Map();
        for (const row of rows) {
          if (!held.has(row.ref)) held.set(row.ref, []);
          held.get(row.ref).push(row);
        }
        rowsByRef.set(rows, held);
      }
      return held.get(ref) ?? [];
    };
    const rowFor = (rows, pin) => {
      const byNumber = rowsOf(rows, pin.ref).filter((row) => String(row.pin).slice(row.pin.lastIndexOf(".") + 1) === String(pin.number));
      if (byNumber.length === 1) return byNumber[0];
      const byUnit = byNumber.filter((row) => Number(row.unit) === Number(pin.unit));
      if (byUnit.length === 1) return byUnit[0];
      const byName = byNumber.filter((row) => row.name === pin.name);
      return byName.length === 1 ? byName[0] : byUnit[0] || byNumber[0] || null;
    };
    const rewire = [];
    const splits = [];
    const keptRefs = parts.filter((part) => part.kept).map((part) => part.ref);
    if (keptRefs.length) {
      const existing = pinRowsOf(keptRefs);
      for (const net of nets) {
        const target = targetNet(net);
        for (const pin of net.pins) {
          if (!partsByRef.get(pin.ref).kept) continue;
          const row = rowFor(existing, pin);
          if (!row || row.net === target) continue;
          const joined = row.net?.startsWith("Net-(") ?? false;
          rewire.push({ net, pin: `${pin.ref}.${pin.number}`, from: row.net, keep: joined, sheet: row.sheet });
        }
      }
      for (const from of new Set(rewire.filter((one) => one.keep).map((one) => one.from))) {
        const halves = Map.groupBy(rewire.filter((one) => one.from === from), (one) => one.net);
        if (halves.size < 2) continue;
        const [stays] = [...halves].reduce((best, half) => half[1].length > best[1].length ? half : best);
        const named = new Set(nets.flatMap((net) => net.pins.map((pin) => `${pin.ref}.${pin.number}`)));
        const rest = (design.get(from) ?? []).map((row) => `${row.ref}.${pinNumber(row)}`).filter((pin) => !named.has(pin));
        for (const one of rewire) if (one.from === from) one.keep = one.net === stays;
        if (rest.length) splits.push(`${from} is split into ${[...halves.keys()].map((net) => net.name).join(" and ")}; ${rest.join(", ")} stayed on ${stays.name} because no net of the spec names ${rest.length > 1 ? "them" : "it"}`);
      }
    }
    for (const net of nets) {
      const rows = rewire.filter((one) => one.net === net);
      const crossed = new Set([...rows.map((one) => one.sheet), ...(design.get(net.held) ?? []).map((row) => row.sheet), ...net.pins.map((pin) => partsByRef.get(pin.ref).home.sheet), ...ports.flatMap((port) => port.outside.filter((one) => one.net === net.name).map((one) => one.parent))]);
      const joining = [...rows.map((one) => one.sheet), ...net.pins.map((pin) => partsByRef.get(pin.ref)).filter((part) => !part.kept).map((part) => part.home.sheet)];
      const named = net.held && joining.every((sheet) => `${sheet}${net.name}` === net.held) && !ports.some((port) => port.outside.some((one) => one.net === net.name));
      if (net.rail || crossed.size < 2 || named) continue;
      const repeated = sheets.find(({ sheet, uses }) => crossed.has(sheet) && uses.length > 1);
      if (repeated && !ports.some((port) => port.outside.some((one) => one.net === net.name))) {
        const inside = net.pins.find((pin) => partsByRef.get(pin.ref).home.sheet === repeated.sheet) ?? net.pins[0];
        problem({ net: net.name, why: `${net.name} joins ${[...crossed].join(" and ")}, but ${repeated.document} is drawn once and used as ${repeated.uses.join(", ")}`,
          fix: `say where the net leaves each use: ${net.name}: ["${inside.ref}.${inside.number}", ${shown(Object.fromEntries(repeated.uses.map((use, index) => [use.split("/").at(-2), `J4.${index + 1}`])))}]` });
        continue;
      }
      net.wide = true;
      const [row] = design.get(net.held) ?? [];
      if (row) rewire.push({ net, pin: `${row.ref}.${pinNumber(row)}`, from: net.held, keep: true, named: true });
    }
    if (problems.length) return { error: "spec", problems: problems.slice(0, 20) };

    const hasBoard = k.documents().some((one) => one.kind === "board");
    const partRefs = () => new Set(!hasBoard ? [] : k.find({ kind: "part", fields: ["ref"], limit: 1000000 }).map((row) => row.ref));
    let holeFootprint = null;
    const holeSymbols = new Set();
    if (boardHoles > 0) {
      holeFootprint = k.lib.pick(holeNeed).footprint;
      const onBoardNow = partRefs();
      for (let i = 1; i <= boardHoles; i += 1) {
        const ref = `H${i}`;
        if (partsByRef.has(ref) || existingByRef.has(ref) || onBoardNow.has(ref)) continue;
        const part = { ref, symbol: HOLE_SYMBOL, footprint: holeFootprint, value: "", card: cardOf(HOLE_SYMBOL), kept: false, blocked: false, hole: true, home: top };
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
    let laid = null;
    const NUDGE_MM = 6;
    const nudged = (conflicts) => {
      const moves = [];
      const pairs = conflicts.map((row) => row.parts.map((name) => name.split(" ")[0]));
      for (const ref of laid.anchored) {
        if (!pairs.some((pair) => pair.includes(ref) && pair.every((one) => laid.fixed.has(one)))) continue;
        const own = laid.fixed.get(ref);
        const others = [...laid.fixed.values()].filter((one) => one.ref !== ref);
        const touches = (at) => others.some((one) => at.x1 < one.x2 && one.x1 < at.x2 && at.y1 < one.y2 && one.y1 < at.y2);
        if (!touches(own)) continue;
        const [ox1, oy1, ox2, oy2] = outlineMm;
        const over = (r) => [ox1 - r.x1, oy1 - r.y1, r.x2 - ox2, r.y2 - oy2].map((by) => Math.max(0, by));
        const allowed = over(own);
        const steps = (low, high) => [0, ...others.flatMap((one) => [one[low] - own[high] - 0.05, one[high] - own[low] + 0.05])].filter((by) => Math.abs(by) <= NUDGE_MM);
        let best = null;
        for (const dx of steps("x1", "x2")) for (const dy of steps("y1", "y2")) {
          const shift = Math.hypot(dx, dy);
          if (!shift || shift > NUDGE_MM || (best && shift >= best.shift)) continue;
          const at = { x1: own.x1 + dx, y1: own.y1 + dy, x2: own.x2 + dx, y2: own.y2 + dy };
          if (touches(at)) continue;
          if (over(at).some((by, side) => by > allowed[side] + 1e-9)) continue;
          best = { shift, dx, dy, at };
        }
        if (!best) return [];
        const from = anchors.get(ref);
        const to = [from[0] + best.dx, from[1] + best.dy].map((v) => Math.round(v * 1000) / 1000);
        anchors.set(ref, [...to, ...from.slice(2)]);
        laid.fixed.set(ref, { ...own, ...best.at });
        moves.push({ ref, asked_mm: from.slice(0, 2), at_mm: to });
      }
      return moves;
    };

    const flagPin = (net) => net.pins.find((pin) => partsByRef.get(pin.ref).card.pins.length <= 2) || net.pins[0];
    const boxOf = ({ part, unit }, pins) => {
      const width = part.card.w_mm || 5;
      const height = part.card.h_mm || 5;
      const sides = pins.map(({ number, x, y }) => part.card.pins?.find((pin) => pin.n === number && (!pin.unit || pin.unit === unit))?.side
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
        const flagged = net.rail ? flagPin(net) : !net.held && net.pins.some((pin) => pin.kind === "power_in") && flagPin({ pins: net.pins.filter((pin) => !partsByRef.get(pin.ref).kept) });
        if (flagged && flagged.ref === part.ref && flagged.number === number) {
          if (side === "top" || side === "bottom") reach("left", 13, 4);
          else reach("top", 6, 6);
        }
      });
      const words = Math.max(textMm(part.ref), textMm(part.value || part.symbol.split(":").pop())) + 2;
      const free = ["right", "top", "left", "bottom"].find((side) => !has(side));
      if (free === "right") r += words;
      else if (free === "left") l -= words;
      else if (free === "bottom") { b += 6; r = Math.max(r, l + words); }
      else { t -= 6; r = Math.max(r, l + words); }
      return { l, t, r, b };
    };
    const sheetBottom = ({ sheet, document }) => {
      let low = 0;
      for (const ref of ["*", "#*"]) {
        for (const pin of k.find({ kind: "pin", ref, fields: ["sheet", "y"], limit: 1000000 })) if (pin.sheet === sheet) low = Math.max(low, pin.y + 8);
      }
      for (const item of k.items({ document })) low = Math.max(low, item.y / 1e6 + (item.kind === "sheet" ? 50 : 8));
      for (const label of k.find({ kind: "label", fields: ["sheet", "y", "text"], limit: 1000000 })) if (label.sheet === sheet) low = Math.max(low, label.y + textMm(label.text) + 4);
      return low;
    };
    const pages = new Map();
    const drawnIds = () => new Set(["label", "symbol", "power", "sheet"].flatMap((kind) => [...k.find({ kind, fields: ["id"], limit: 1000000 })].map((row) => row.id)));
    const layout = (fresh, { sheet, document }) => {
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
        .filter((row) => row.sheet === sheet && row.ref === one.part.ref && (!Number(row.unit) || Number(row.unit) === one.unit))
        .map((row) => ({ number: String(row.pin).slice(String(row.pin).lastIndexOf(".") + 1), x: row.x - probeAt[0] / 1e6, y: row.y - probeAt[1] / 1e6 }))));
      const low = sheetBottom({ sheet, document });
      const { paper, spots } = shelve(boxes.map(({ l, t, r, b }) => [r - l, b - t]), low ? low + 8 : 15);
      if (paper !== "A4") pages.set(document, paper);
      const calls = [];
      units.forEach((one, index) => calls.push(commandAt(one, [grid(spots[index][0] - boxes[index].l + 0.635), grid(spots[index][1] - boxes[index].t + 0.635)])));
      return calls;
    };

    const run = () => {
      const fresh = parts.filter((part) => !part.kept && part.card).sort(byClass);
      const had = drawnIds();
      for (const place of new Set(fresh.map((part) => part.home))) k.apply(layout(fresh.filter((part) => part.home === place), place));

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
      const supplied = (net) => net.rail || net.pins.some((pin) => pin.kind === "power_in");
      const flags = [];
      if (existingByRef.size && nets.some(supplied)) {
        for (const pin of k.find({ kind: "pin", ref: "#*", fields: ["net", "type"], limit: 1000000 })) {
          if (pin.type === "power_out") drivers.add(pin.net);
        }
      }
      let powerSymbols = 0;
      for (const net of nets) {
        const target = targetNet(net);
        const named = net.rail ? powerOf(net.name) : null;
        const powerId = named ?? (net.rail ? powerOf(/GND|VSS/i.test(net.name) ? "GND" : /^-|VEE/i.test(net.name) ? "VEE" : "VCC") : null);
        const powered = new Set();
        const unflagged = supplied(net) && !net.held && !drivers.has(target) && !net.pins.some((pin) => pin.kind === "power_out" || pin.kind === "output" || rowFor(rows, pin)?.net === target);
        const first = net.rail ? flagPin(net) : unflagged && net.pins.filter((pin) => !partsByRef.get(pin.ref).kept).find((pin, _, own) => pin === flagPin({ pins: own }));
        for (const pin of first ? [first, ...net.pins.filter((one) => one !== first)] : net.pins) {
          const { row, at } = anchorOf(pin);
          if ((row && row.net === target) || partsByRef.get(pin.ref).kept) continue;
          const { document, sheet } = partsByRef.get(pin.ref).home;
          if (!powerId) {
            const leaves = ports.find((port) => port.name === net.name && port.from.document === document && !port.drawn);
            if (leaves) leaves.drawn = true;
            connect.push({ command: "label.add", args: { document, kind: leaves ? "hierarchical_label" : net.rail || net.wide ? "global_label" : "label", ...(leaves ? { shape: "passive" } : {}), text: net.name, at, auto_rotate: true } });
            labels += 1;
          }
          if (!net.rail && !unflagged || !row) continue;
          const point = [mm100(row.x), mm100(row.y)];
          if (powered.has(`${document}:${point}`)) continue;
          const card = partsByRef.get(pin.ref).card;
          const side = card.pins?.find((one) => one.n === pin.number && (!one.unit || one.unit === pin.unit))?.side;
          if (powerId) {
            connect.push({ command: "symbol.place", args: { document, lib_id: powerId, ...(named ? {} : { value: net.name }), at: point, angle: powerAngle(net.name, side) ?? 0 } });
            powerSymbols += 1;
          }
          if (unflagged && !powered.size) {
            const flag = powerOf("PWR_FLAG");
            if (flag) {
              connect.push({ command: "symbol.place", args: { document, lib_id: flag, at: point, angle: side === "top" || side === "bottom" ? 90 : 0 } });
              flags.push(net.name);
              powerSymbols += 1;
            }
          }
          powered.add(`${document}:${point}`);
        }
      }
      let noConnects = 0;
      if ((spec.unused || "no_connect") === "no_connect") {
        const spot = (document, x, y) => `${document}:${Math.round(x / 100)},${Math.round(y / 100)}`;
        const taken = new Set();
        for (const document of new Set([top, ...sheets].map((one) => one.document))) {
          for (const item of k.items({ kind: "no_connect", document })) {
            if (typeof item.x === "number" && typeof item.y === "number") taken.add(spot(document, item.x, item.y));
          }
        }
        for (const net of nets) {
          for (const pin of net.pins) {
            const row = rowFor(rows, pin);
            if (row) taken.add(spot(partsByRef.get(pin.ref).home.document, mm100(row.x), mm100(row.y)));
          }
        }
        for (const part of fresh) {
          for (const pin of part.card.pins || []) {
            const key = `${part.ref}.${pin.n}#${pin.unit}`;
            if (visited.has(key) || ignoreResolved.has(key) || (pin.kind === "power_in" && !traced)) continue;
            const resolved = { ref: part.ref, number: pin.n, unit: pin.unit, name: pin.name || "", kind: pin.kind || "" };
            const { row, at } = anchorOf(resolved);
            if (row) {
              const here = spot(part.home.document, mm100(row.x), mm100(row.y));
              if (taken.has(here)) continue;
              taken.add(here);
            }
            connect.push({ command: "no_connect.add", args: { document: part.home.document, at } });
            noConnects += 1;
          }
        }
      }
      const sheetPins = (port) => port.outside.map(({ use, parent, net }) => {
        const frame = k.items({ kind: "sheet", document: placeOf(parent).document }).find((item) => item.label === use.split("/").at(-2));
        const outer = nets.find((one) => one.name === net);
        return { command: "sheet_pin.add", args: { sheet: frame.id, name: port.name, side: "right", shape: "passive", net, global: Boolean(outer?.wide || outer?.rail) } };
      });
      for (const port of ports) {
        const inner = nets.find((one) => one.name === port.name);
        if (!port.drawn) connect.push({ command: "label.add", args: { document: port.from.document, kind: "hierarchical_label", shape: "passive", text: port.name, at: `${inner.pins[0].ref}:${inner.pins[0].number}`, auto_rotate: true } });
        connect.push(...sheetPins(port));
      }
      if (connect.length) k.apply(connect);
      if (rewire.length) k.apply("pin.connect", { pins: Object.fromEntries(rewire.map(({ net, pin, keep }) => [pin, { net: net.name, keep, global: Boolean(net.rail || net.wide) }])) });
      const added = new Set(fresh.map((part) => part.ref));
      const symbolRows = [...k.find({ kind: "symbol", fields: ["id", "ref", "sheet"], limit: 1000000 })];
      const addedRows = symbolRows.filter((row) => added.has(row.ref));
      const repeats = {};
      for (const { id, ref } of addedRows) {
        const twins = symbolRows.filter((row) => row.id === id && row.ref !== ref).map((row) => row.ref);
        if (twins.length) repeats[ref] = twins;
      }
      const undrawn = [];
      const drawingFaults = [];
      const seatedAt = {};
      const drawing = (refs, plain) => {
        if (plain || refs.size < SECTION_PARTS && !spec.sections) return {};
        const titled = sections.map((one) => ({ ...one, refs: one.refs.filter((ref) => refs.has(partOf(ref))) })).filter((one) => one.refs.length);
        return { sections: titled.length ? titled : "auto", ...(spec.notes?.length ? { notes: spec.notes } : {}) };
      };
      const fromBuild = [...drawnIds()].filter((id) => !had.has(id));
      for (const sheet of new Set(addedRows.map((row) => row.sheet))) {
        const rows = addedRows.filter((row) => row.sheet === sheet);
        const document = placeOf(sheet).document;
        const tidied = traced && rows.length > TIDY_PARTS
          ? { error: new Error(`${rows.length} parts are more than the ${TIDY_PARTS} that are laid out from a board`) }
          : k.attempt(() => k.apply("schematic.tidy", { document, refs: [...new Set(rows.map((row) => row.ref))], added: fromBuild, ...drawing(new Set(rows.map((row) => row.ref)), traced) }));
        if (tidied.error) {
          if (pages.has(document)) k.apply("schematic.set_page_settings", { document, paper: pages.get(document) });
          undrawn.push(`The new parts on ${sheet} stay in rows with labels: ${causeOf(tidied.error)}`);
          k.apply("item.autoplace_fields", { ids: rows.map((row) => row.id) });
          k.attempt(() => k.apply("schematic.tidy", { document, refs: [], added: fromBuild }));
        } else if (spec.sections && tidied.value?.output.at(-1).no_sections) undrawn.push(`${sheet} has no titled sections: ${tidied.value.output.at(-1).no_sections}`);
        drawingFaults.push(...(tidied.value?.output.at(-1).look ?? []));
        Object.assign(seatedAt, tidied.value?.output.at(-1).at);
      }
      const holeIds = addedRows.filter((row) => holeSymbols.has(row.ref)).map((row) => row.id);
      if (holeIds.length) k.apply("item.set_attribute", { ids: holeIds, attribute: "exclude_from_pos_files", value: true });

      const netChanges = () => {
        const was = new Map([...design].flatMap(([net, held]) => held.map((row) => [`${row.ref}.${pinNumber(row)}`, net])));
        const changed = [];
        for (const row of k.find({ kind: "pin", fields: ["*"], limit: 1000000 })) {
          const pin = `${row.ref}.${pinNumber(row)}`;
          if (existingByRef.has(row.ref) && (was.get(pin) ?? "") !== (row.net ?? "")) changed.push({ ref: row.ref, pin, left: rewire.some((one) => !one.keep && one.from === was.get(pin)) });
        }
        return { changed, references: [...new Set(changed.map((one) => one.ref))] };
      };
      const unresolved = parts.filter((part) => !part.footprint).map((part) => part.ref);
      const ignored = [...splits, ...undrawn];
      if (unwired.length) ignored.push(`No pins connected on ${unwired.slice(0, 12).join(", ")}${unwired.length > 12 ? " and " + (unwired.length - 12) + " more" : ""}. Check nets before routing.`);
      const refused = [];
      const refuse = (part, why, fix) => refused.push({ part, why, fix });
      let boardReport = null;
      if (boardSpec) {
        if (boardPlace === "auto" && !polygons.length) k.board.setOutline({ rect: outlineMm, radius: boardRadius });
        const boardBefore = partRefs();
        before = { refs: boardBefore, overlaps: finishing && boardBefore.size ? courtyardOverlaps() : {count: 0, conflicts: []} };
        const rewired = netChanges();
        const cut = [...new Set(rewired.changed.filter((one) => one.left).map((one) => one.ref))].filter((ref) => boardBefore.has(ref));
        const joins = !finishing && spec.dry_run !== true && boardBefore.size && !noCopper();
        const seats = joins && cut.length ? layouts().padRows(cut) : [];
        k.apply("board.update_from_schematic", boardBefore.size ? { references: [...new Set([...addedRows.map((row) => row.ref), ...Object.values(repeats).flat(), ...rewired.references])] } : {});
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
          const text = k.query("item", { document: "board", id: row.id }).text;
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
          const areas = ruleAreaRows().flatMap((zone) => barring(ruleAreas(k.query("item", { document: "board", id: zone.id }).text, copper), `keepout ${zone.name || "(unnamed)"}`));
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
            const given = isObject(boardSpec.holes);
            const [hx1, hy1, hx2, hy2] = [ox1 + holeInset, oy1 + holeInset, ox2 - holeInset, oy2 - holeInset];
            const [mx, my] = [(ox1 + ox2) / 2, (oy1 + oy2) / 2];
            const centers = holePoints ?? [[hx1, hy1], [hx2, hy1], [hx1, hy2], [hx2, hy2], [hx1, my], [hx2, my], [mx, hy1], [mx, hy2]];
            const free = (ref, [x, y]) => !clash(ref, rectAt(holeSize[0], holeSize[1], x, y), x, y, 0, true);
            for (let i = 0; i < boardHoles; i += 1) through.add(`H${i + 1}`);
            const spare = given ? [] : centers.slice(boardHoles).filter((center) => free("H1", center));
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
          laid = { anchored: onBoard.filter((part) => !boardBefore.has(part.ref) && anchors.has(part.ref)).map((part) => part.ref), fixed: new Map(rects.map((rect) => [rect.ref, rect])) };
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
          const released = [];
          const footprintArea = ({ ref }) => bounds.get(ref).w * bounds.get(ref).h;
          for (const part of wishing.sort((a, b) => footprintArea(b) - footprintArea(a) || byClass(a, b))) {
            const want = preferred.get(part.ref);
            const slot = slotFor(part.ref, want);
            if (!slot) {
              refuse(part.ref, `no clear slot for ${part.ref} near its preferred point ${shown(want.slice(0, 2))}: the board has no room that clears the courtyards, keepouts and outline`, "raise board.size_mm, remove a keepout, or drop it from board.preferred_mm");
            } else if (slot.shift > preferredLimit + 1e-9) {
              refuse(part.ref, `no clear slot for ${part.ref} within ${preferredLimit} mm of its preferred point ${shown(want.slice(0, 2))}: the nearest is ${slot.shift.toFixed(2)} mm away at ${shown(slot.origin.map((v) => Math.round(v * 100) / 100))}`, "raise board.preferred_max_shift_mm, move the blocking part, or use a different point");
            } else if (preferredLimit === Infinity && slot.shift > STRAY_MM && part.card?.pins?.length === 2 && slot.w * slot.h < STRAY_MM ** 2 * 2) released.push(part);
            else {
              placeAt(part, slot.x, slot.y, slot.w, slot.h, 0);
              settled.push({ ref: part.ref, wanted_mm: want.slice(0, 2), at_mm: slot.origin.map((v) => Math.round(v * 100) / 100), shift_mm: Math.round(slot.shift * 100) / 100 });
            }
          }
          if (refused.length) return { error: "spec", problems: refused.slice(0, 20) };
          arriving.push(...released);
          if (preferred.size) {
            const worst = settled.filter((row) => row.shift_mm > 0.005).sort((a, b) => b.shift_mm - a.shift_mm);
            boardReport.preferred = { placed: settled.length, exact: settled.length - worst.length };
            if (worst.length) boardReport.preferred.shifted = worst.slice(0, 8);
            if (released.length) boardReport.preferred.auto = released.map((part) => part.ref);
            if (worst.length > 8) boardReport.preferred.shifted_more = worst.length - 8;
            const kept = [...preferred.keys()].filter((ref) => boardBefore.has(ref));
            if (kept.length) boardReport.preferred.kept = kept;
          }
          const moveCalls = [];
          if (holeCalls.length) {
            k.apply(holeCalls);
            const selection = holeCalls.map(call => call.args.reference);
            moveCalls.push({ command: "board.set_footprint_properties", args: { selection, board_only: true, exclude_from_position_files: true, exclude_from_bom: true } });
          }
          const newHoles = [...holeCalls.map((call) => call.args.reference), ...[...holeSymbols].filter((ref) => !boardBefore.has(ref) && boardByRef.has(ref))];
          if (newHoles.length) moveCalls.push(showReferences(newHoles, false));
          moveCalls.push(...moves.map(movePart));
          if (moveCalls.length) k.apply(moveCalls);
          if (arriving.length) {
            const words = (row) => String(row.text).length * (row.size_mm ?? 1) * 0.95 + 0.4;
            const rooms = [...new Set(boardLabels.map((row) => row.near.split(".")[0]))].filter((ref) => boardByRef.has(ref)).map((ref) => {
              const pins = boardLabels.filter((row) => row.near.startsWith(`${ref}.`));
              const name = boardLabels.some((row) => row.near === ref);
              const wide = Math.max(0, ...(pins.length ? pins : boardLabels.filter((row) => row.near === ref)).map(words));
              return `${ref}:${wide.toFixed(2)}x${((pins.length ? 1.4 : 0) + (name ? 1.4 : 0)).toFixed(2)}`;
            });
            const arranged = k.apply("board.arrange", { refs: arriving.map(({ ref }) => ref), ...(rooms.length ? { rooms } : {}), ...(sections.length ? { groups: sections.map(({ refs }) => [...new Set(refs.map(partOf))].join(",")) } : {}), poured: finishing?.pour ? [finishing.pour.net] : [] }).output[0];
            outside.push(...(arranged.no_room ?? []));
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
          const fresh = [...partRefs()].filter((ref) => !boardBefore.has(ref));
          if (joins && (fresh.length || cut.length)) Object.assign(boardReport, layouts().follow([...fresh, ...cut], seats));
        }
      }

      const boardNetNames = {};
      for (const net of nets) {
        const boardName = targetNet(net);
        if (boardName !== net.name && Object.keys(boardNetNames).length < 10) boardNetNames[net.name] = boardName;
      }
      const onBoard = boardSpec || traced ? new Set() : partRefs();
      if (onBoard.size) {
        const added = fresh.filter((part) => part.footprint).flatMap((part) => [part.ref, ...(repeats[part.ref] ?? [])]);
        const { references, changed } = netChanges();
        const moved = [...new Set(changed.filter((one) => one.left).map((one) => one.ref))].filter((ref) => onBoard.has(ref));
        const expected = new Set(rewire.flatMap((one) => [one.pin, ...(one.keep ? design.get(one.from) ?? [] : []).concat(design.get(targetNet(one.net)) ?? []).map((row) => `${row.ref}.${pinNumber(row)}`), ...one.net.pins.map((pin) => `${pin.ref}.${pin.number}`)]));
        const twins = home.uses.length > 1 ? [] : changed.map((one) => one.pin).filter((pin) => !expected.has(pin));
        const seats = moved.length ? layouts().padRows(moved) : [];
        const copper = !noCopper();
        if (added.length || references.length) k.apply("board.update_from_schematic", { references: [...new Set([...added, ...references])] });
        if (added.length) layouts().arrange({ parts: added }, false);
        const routes = copper ? layouts().follow([...added, ...moved], seats) : undefined;
        const at = added.length ? Object.fromEntries([...k.find({ kind: "part", ref: added, fields: ["ref", "x", "y"], limit: 1000000 })].map((row) => [row.ref, [row.x, row.y]])) : {};
        if (twins.length) ignored.push(`${[...new Set(rewire.map((one) => one.pin.split(".")[0]))].join(", ")} is on a sheet that the design uses more than once, so ${twins.join(", ")} joined too. Use other nets, or give each use its own sheet file.`);
        boardReport = { placed: at, ...(routes ?? {}) };
      }
      const report = {
        parts: parts.filter((part) => !part.hole).length,
        placed: fresh.filter((part) => !part.hole).length,
        kept: parts.filter((part) => part.kept).length,
        labels,
        power_symbols: powerSymbols,
        ...(Object.keys(seatedAt).length ? { schematic_at: seatedAt } : {}),
        ...(drawingFaults.length ? { drawing: drawingFaults } : {}),
        no_connects: noConnects,
        nets: nets.length,
        rails: nets.filter((net) => net.rail).map((net) => net.name),
        unresolved,
        board_net_names: boardNetNames,
        next: ignored,
      };
      if (flags.length) report.power_flags = flags;
      if (home !== top) report.sheet = home.sheet;
      if (Object.keys(repeats).length) report.other_uses = repeats;
      if (rewire.length) report.rewired = Object.fromEntries(rewire.map(({ net, pin, from, keep }) => [pin, keep ? `${from} is now ${net.name}` : `${from ?? "no net"} to ${net.name}`]));
      if (together.length) report.joined_pins = together.join("; ");
      if (assumed.length) report.assumed_footprints = assumed;
      if (boardReport) report.board = boardReport;
      if (unresolved.length) report.next.push("Check the footprint assignments of the unresolved references before routing.");
      if (boardReport?.outside_outline?.length) {
        report.next.unshift('Some parts did not fit. Check courtyard and keepouts. In a dry run set board.anchors_mm by reference. For placed parts use board.set_footprint_properties with selection, x and y in nm.');
      }
      return report;
    };

    const placeLabels = (style) => {
      const held = new Set(k.find({ kind: "text", fields: ["text", "layer"], limit: 1000000 }).filter((row) => /^F\.Silk/.test(row.layer)).map((row) => row.text));
      const names = [...k.find({ kind: "field", fields: ["on", "shown", "layer", "text", "size", "angle", "x", "y"], limit: 1000000 })]
        .filter((row) => row.on === "board" && row.shown && /^F\.Silk/.test(row.layer))
        .map(({ text, size, angle, x, y }) => ({ x, y, w: size * (angle % 180 ? 1.2 : text.length * 0.95), h: size * (angle % 180 ? text.length * 0.95 : 1.2) }));
      const bodies = [...k.find({ kind: "part", fields: ["ref", "x1", "y1", "x2", "y2", "side"], limit: 1000000 })].filter((row) => row.side === "front")
        .map((row) => ({ ref: row.ref, x: (row.x1 + row.x2) / 2, y: (row.y1 + row.y2) / 2, w: row.x2 - row.x1, h: row.y2 - row.y1 }));
      const apart = (a, [ax, ay], b, [bx, by], gap) => Math.abs(ax - bx) > (a.w + b.w) / 2 + gap || Math.abs(ay - by) > (a.h + b.h) / 2 + gap;
      const left = [];
      const groups = new Map();
      for (const { text, near, size_mm: size = 1 } of boardLabels) {
        if (held.has(text)) continue;
        const [ref] = near.split("."), number = near.slice(ref.length + 1);
        const pads = k.pads([ref]).filter((one) => !number || String(one.number) === number);
        const middle = (key) => (Math.min(...pads.map((pad) => pad[key])) + Math.max(...pads.map((pad) => pad[key]))) / 2e6;
        if (!pads.length) left.push({ text, why: `no pad ${near} on the board` });
        else {
          const group = number ? ref : `${ref}.`;
          const width = Math.max(style.width, k.mm(size)), height = Math.max(style.height, k.mm(size));
          groups.set(group, [...(groups.get(group) ?? []), { text, near, width, height, x: number ? pads[0].x / 1e6 : middle("x"), y: number ? pads[0].y / 1e6 : middle("y"), w: text.length * width / 1e6 * 0.95, h: height / 1e6 * 1.2 }]);
        }
      }
      const at = (x, y) => [Math.round(x * 100) / 100, Math.round(y * 100) / 100];
      for (const [name, group] of [...groups].sort(([a], [b]) => a.endsWith(".") - b.endsWith("."))) {
        const [ref] = name.split(".");
        const [part] = k.find({ kind: "part", ref, fields: ["ref", "x1", "y1", "x2", "y2", "courtyard"], limit: 1000000 });
        const [x1, y1, x2, y2] = part.courtyard ? part.courtyard.split(",").map(Number) : [part.x1, part.y1, part.x2, part.y2];
        const sidesOf = (rows) => [0.2, 0.6, 1.1, 1.8, 2.6].flatMap((gap) => {
          const [w, h] = [Math.max(...rows.map((row) => row.w)), Math.max(...rows.map((row) => row.h))];
          return [
            rows.map((row) => at(row.x, y1 - gap - h / 2)), rows.map((row) => at(row.x, y2 + gap + h / 2)),
            rows.map((row) => at(x1 - gap - w / 2, row.y)), rows.map((row) => at(x2 + gap + w / 2, row.y)),
            ...(rows.length > 2 ? [rows.map((row, i) => at(row.x, y1 - gap - h / 2 - (i % 2) * h * 1.25)), rows.map((row, i) => at(row.x, y2 + gap + h / 2 + (i % 2) * h * 1.25))] : []),
          ];
        }).filter((spots) => !outlineMm || rows.every((a, i) => spots[i][0] - a.w / 2 > outlineMm[0] + 0.4 && spots[i][0] + a.w / 2 < outlineMm[2] - 0.4 && spots[i][1] - a.h / 2 > outlineMm[1] + 0.4 && spots[i][1] + a.h / 2 < outlineMm[3] - 0.4))
          .filter((spots) => rows.every((a, i) => rows.every((b, j) => j <= i || apart(a, spots[i], b, spots[j], 0)) && names.every((name) => apart(a, spots[i], name, [name.x, name.y], 0.25))));
        const settle = (rows, fits = () => true) => {
          const covered = (row, spot) => bodies.some((body) => body.ref !== ref && !apart(row, spot, body, [body.x, body.y], 0));
          const away = (spots) => spots.reduce((sum, [x, y], i) => sum + Math.hypot(x - rows[i].x, y - rows[i].y) + (covered(rows[i], [x, y]) ? 100 : 0), 0);
          const layouts = sidesOf(rows).filter((spots) => rows.every((row, i) => fits(row, spots[i]))).sort((a, b) => away(a) - away(b));
          for (let from = 0; from < layouts.length; from += 8) {
            const candidates = layouts.slice(from, from + 8).map((spots) => spots.map((spot, i) => ({ text: rows[i].text, centered: true, layer: "F.SilkS", size: [rows[i].width, rows[i].height], thickness: style.thickness, at: spot.map(k.mm) })));
            const { accepted } = k.tryLabels({ candidates });
            if (accepted == null) continue;
            names.push(...rows.map(({ w, h }, i) => ({ x: layouts[from + accepted][i][0], y: layouts[from + accepted][i][1], w, h })));
            return true;
          }
          return false;
        };
        if (group.length <= 64 && settle(group)) continue;
        const others = k.pads([ref]).map((pad) => [pad.x / 1e6, pad.y / 1e6]);
        const nearest = (row, [x, y]) => group.length < 2 || others.every(([px, py]) => Math.hypot(x - px, y - py) > Math.hypot(x - row.x, y - row.y) - 0.01);
        for (const row of group) if (group.length < 2 || !settle([row], nearest)) left.push({ text: row.text, why: `no free silkscreen within reach of ${row.near}` });
      }
      return left;
    };

    const placeTitle = (style) => {
      for (const size of [1.8, 1.4, 1]) {
        if (!layouts().text({ text: boardSpec.title, size_mm: size }, style).left) return [];
      }
      return [{ text: boardSpec.title, why: "no free silkscreen wide enough" }];
    };

    const frontNets = (open) => {
      const rails = new Set([...nets.filter((net) => net.rail).map(targetNet), finishing.pour?.net]);
      const twin = (net) => TWINS.map(([end, other]) => end.test(net) && net.replace(end, other)).find((name) => name && open.includes(name));
      const tuned = k.pads([...partRefs()].filter((ref) => /^[LY]\d/.test(ref))).map((pad) => pad.net);
      const paired = open.flatMap((net) => (twin(net) ? [net, twin(net)] : []));
      return [...new Set([...paired, ...tuned])].filter((net) => open.includes(net) && !rails.has(net));
    };

    const stitch = (net) => {
      const [zone] = k.find({ kind: "zone", fields: ["id", "net", "layers", "keepout", "teardrop"], limit: 1000000 }).filter((one) => one.net === net && !one.keepout && !one.teardrop);
      const count = () => k.find({ kind: "via", fields: ["id"], limit: 1 }).matches;
      const before = count();
      return zone && k.attempt(() => k.apply("board.stitch_vias", { net, along: "area", zone: zone.id, spacing: k.mm(STITCH_MM) })).ok ? count() - before : 0;
    };

    const heatVias = (net, refs) => {
      const pads = [...k.find({ kind: "pad", fields: ["ref", "pad", "net", "x", "y", "w", "h", "drill"], limit: 1000000 })];
      let made = 0;
      for (const pad of pads.filter((one) => refs.has(one.ref) && one.net === net && !one.drill && Math.min(one.w, one.h) >= HEAT_PAD_MM)) {
        if (pads.some((one) => one.ref === pad.ref && one.drill && Math.abs(one.x - pad.x) < pad.w / 2 && Math.abs(one.y - pad.y) < pad.h / 2)) continue;
        const along = (length) => Array.from({ length: Math.min(3, Math.floor(length / HEAT_PITCH_MM)) }, (_, i, count = Math.min(3, Math.floor(length / HEAT_PITCH_MM))) => (i - (count - 1) / 2) * HEAT_PITCH_MM);
        for (const dx of along(pad.w)) for (const dy of along(pad.h)) {
          if (k.attempt(() => { k.apply("board.add_via", { at: [k.mm(pad.x + dx), k.mm(pad.y + dy)], net }); return true; }).ok) made += 1;
        }
      }
      return made;
    };

    const heatPours = (ground, refs) => {
      const pads = [...k.find({ kind: "pad", fields: ["ref", "net", "x", "y", "w", "h", "drill"], limit: 1000000 })];
      const makes = (ref, net) => partsByRef.get(ref)?.card?.pins?.some((pin) => pin.kind === "power_out") && nets.some((one) => one.rail && targetNet(one) === net);
      const tabs = pads.filter((pad) => refs.has(pad.ref) && !pad.drill && pad.net !== ground && Math.min(pad.w, pad.h) >= HEAT_TAB_MM && pad.w * pad.h >= HEAT_TAB_MM * 4 && makes(pad.ref, pad.net));
      let before = tabs.length && copperState();
      return tabs.filter((pad) => k.attempt(() => {
        const inside = (value, least, most) => Math.min(most - 1, Math.max(least + 1, value));
        const [x1, y1, x2, y2] = outlineMm ?? [-Infinity, -Infinity, Infinity, Infinity];
        const [left, right] = [-1, 1].map((way) => k.mm(inside(pad.x + way * HEAT_REACH_MM, x1, x2)));
        const [top, bottom] = [-1, 1].map((way) => k.mm(inside(pad.y + way * HEAT_REACH_MM, y1, y2)));
        k.apply("board.add_zone", { net: pad.net, layer: "F.Cu", points: [[left, top], [right, top], [right, bottom], [left, bottom]], settings: { pad_connection: "solid" } });
        const fill = k.apply("zone.fill", {}).output[0];
        if (fill.refused.length || !fill.refill_converged) return false;
        const now = copperState();
        if (!before.accepts(now)) return false;
        before = now;
        return true;
      }).ok).length;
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

    const inHalves = (rows, seconds, act) => {
      const faults = k.drc().errors;
      const until = Date.now() + Math.min(seconds, 20) * 1000;
      const queue = rows.length ? [rows] : [];
      let longest = 0;
      let made = 0;
      for (let tries = 0; queue.length && tries < 48 && Date.now() + longest < until; tries += 1) {
        const began = Date.now();
        const group = queue.shift();
        let count = 0;
        const trial = k.attempt(() => {
          count = act(group);
          if (finishing.pour) k.apply("zone.fill", {});
          return k.drc().errors <= faults;
        });
        if (trial.ok) made += count;
        else if (group.length > 1) queue.push(group.slice(0, group.length >> 1), group.slice(group.length >> 1));
        longest = Math.max(longest, Date.now() - began);
      }
      return made;
    };

    const widen = (kept, seconds) => {
      const classes = new Map(k.rules().classes.map((one) => [one.name, one.track_mm]));
      const wide = new Map([...k.find({ kind: "net", fields: ["net", "class"], limit: 1000000 })].map((row) => [row.net, String(row.class).split(",").map((name) => classes.get(name)).find((width) => width > 0) ?? 0]));
      const thin = [...k.find({ kind: "track", fields: ["id", "net", "width"], limit: 1000000 })].filter((row) => !kept.has(row.id) && row.net !== finishing.pour?.net && row.width < wide.get(row.net) - 0.001);
      if (!thin.length) return 0;
      return inHalves(thin, seconds, (group) => {
        k.apply(group.map((row) => ({ command: "item.set", args: { id: row.id, property: "Width", value: Math.round(wide.get(row.net) * 1e6) } })));
        return group.length;
      });
    };

    const groundCaps = (net, refs, seconds) => {
      const vias = [...k.find({ kind: "via", fields: ["net", "x", "y"], limit: 1000000 })].filter((row) => row.net === net);
      const pads = [...k.find({ kind: "pad", fields: ["ref", "net", "x", "y"], limit: 1000000 })].filter((pad) => pad.net === net && /^C\d/.test(pad.ref) && refs.has(pad.ref));
      const far = pads.filter((pad) => !vias.some((via) => Math.hypot(via.x - pad.x, via.y - pad.y) < RETURN_MM)).map((pad) => pad.ref);
      return inHalves(far, seconds, (group) => layouts().fanout(group).made.length);
    };

    const placement = () => {
      const near = (v) => String(Math.round(v * 100) / 100);
      const rows = [...k.find({ kind: "part", fields: ["ref", "x", "y", "angle", "side"], limit: 1000000 })];
      return rows.length > 60 ? undefined : rows.map(({ ref, x, y, angle, side }) => `${ref} ${near(x)},${near(y)}${angle ? ` ${near(angle)}deg` : ""}${side === "back" ? " back" : ""}`).join("; ");
    };

    const measured = () => {
      const mm = (value) => Math.round(value * 100) / 100;
      const pads = [...k.find({ kind: "pad", fields: ["ref", "pad", "net", "x", "y"], limit: 1000000 })];
      const tracks = [...k.find({ kind: "track", fields: ["net", "layer", "width", "x1", "y1", "x2", "y2"], limit: 1000000 })];
      const long = (rows) => Math.round(rows.reduce((sum, row) => sum + Math.hypot(row.x2 - row.x1, row.y2 - row.y1), 0));
      const chips = new Set(parts.filter((part) => part.card?.pins?.some((pin) => pin.kind === "power_in")).map((part) => part.ref));
      const grounds = new Set(nets.filter((net) => /GND|VSS/i.test(net.name)).map(targetNet));
      const far = [];
      for (const ref of new Set(pads.map((pad) => pad.ref).filter((name) => /^C\d/.test(name) && !/:CP_/.test(partsByRef.get(name)?.footprint)))) {
        const own = pads.filter((pad) => pad.ref === ref);
        const live = own.filter((pad) => !grounds.has(pad.net));
        if (own.length !== 2 || live.length !== 1) continue;
        const [near] = pads.filter((pad) => pad.net === live[0].net && pad.ref !== ref && (chips.has(pad.ref) || /^L\d/.test(pad.ref)))
          .map((pad) => ({ pin: pad.pad, mm: mm(Math.hypot(pad.x - live[0].x, pad.y - live[0].y)) })).sort((a, b) => a.mm - b.mm);
        if (near && near.mm > FAR_MM) far.push(`${ref} ${near.mm} mm from ${near.pin}`);
      }
      const thin = nets.filter((net) => net.rail && !grounds.has(targetNet(net))).flatMap((net) => {
        const narrow = tracks.filter((row) => row.net === targetNet(net) && row.width < RAIL_MM);
        return long(narrow) > 5 ? [`${net.name} ${long(narrow)} mm under ${RAIL_MM} mm wide`] : [];
      });
      return { track_mm: long(tracks), back_mm: long(tracks.filter((row) => row.layer === "B.Cu" && !grounds.has(row.net))), far_capacitors: far, thin_rails: thin };
    };

    const finish = (report, seconds) => {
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
      const fitted = added.length ? k.apply("constraints.set", { fit_parts: true }).output[0] : [];
      if (fitted.length) done.rules_fitted = fitted.map((row) => `${row.rule} ${row.from_mm} to ${row.to_mm} mm for ${row.for_parts.join(", ")}`);
      const blank = noCopper();
      const laidOut = new Set(blank ? onBoard : added);
      if (spec.dry_run !== true && finishing.pour && finishing.pour.layers.length > 1) {
        const made = heatVias(finishing.pour.net, laidOut);
        if (made) done.heat_vias = made;
      }
      const classed = k.query("setup", { page: "net_classes" }).patterns;
      const local = classed.flatMap(({ pattern, netclass }) => nets.filter((net) => net.name === pattern && targetNet(net) !== pattern && !classed.some((one) => one.pattern === targetNet(net))).map((net) => ({ pattern: targetNet(net), netclass })));
      if (local.length) k.setup({ net_classes: { patterns: local } });
      const wanted = new Set(nets.map(targetNet));
      const open = Object.keys(k.board.opens({ limit: 0 }).nets).filter((net) => wanted.has(net));
      let routed = 0;
      let poured = false;
      let zones;
      const zonesBefore = new Set(k.find({ kind: "zone", fields: ["id"], limit: 1000000 }).map((zone) => zone.id));
      const front = blank ? frontNets(open) : [];
      const routeLength = () => {
        const rows = copperRows(true).filter((row) => row.net !== finishing.pour?.net);
        const jumps = rows.filter((row) => row.x1 === undefined && front.includes(row.net)).length;
        const long = (some) => some.reduce((sum, row) => sum + (row.x1 === undefined ? 0 : Math.hypot(row.x2 - row.x1, row.y2 - row.y1)), 0);
        return long(rows) + 2 * long(rows.filter((row) => row.layer !== "F.Cu")) + 3 * rows.filter((row) => row.x1 === undefined).length + FRONT_VIA_MM * jumps;
      };
      const standing = new Set(copperRows().map((row) => row.id));
      const spared = layouts().planesLeftOut(finishing.pour);
      const lay = (planeFirst, { shove, ...extra } = {}, most = Infinity, early = []) => {
        const held = finishing.pour && standing;
        const vias = planeFirst ? layouts().plane_vias(finishing.pour.net, finishing.pour.layers) : 0;
        const signals = planeFirst ? open.filter((net) => net !== finishing.pour.net) : open;
        routed = 0;
        poured = false;
        if (signals.length && spec.dry_run !== true) {
          const options = { nets: signals, retry: true, shove, check: "fast", ...(spared.layers ? { layers: spared.layers } : {}), ...extra };
          const ahead = early.length ? layouts().autoroute({ ...options, nets: early, layers: ["F.Cu"], vias: false }, {}) : { routed: 0, vias: 0 };
          const result = layouts().autoroute(options, {});
          if (ahead.routed) Object.assign(result, { routed: result.routed + ahead.routed, connections: result.connections + ahead.routed });
          routed = result.routed;
          done.route = { routed, of: result.connections, vias: result.vias + vias, shove };
          if (routed < result.connections && spared.note) done.route.planes_left_out = spared.note;
          if (result.connections - result.routed > most) {
            done.route.beaten = true;
            return;
          }
          if (result.high_voltage) done.route.high_voltage = result.high_voltage;
          if (result.stopped) done.route.stopped = result.stopped;
          if (result.open_by?.next && !done.route.planes_left_out) done.route.next = result.open_by.next;
        }
        const unfinished = blank && done.route && done.route.routed < done.route.of;
        zones = k.find({ kind: "zone", fields: ["net", "layers", "keepout", "teardrop"], limit: 1000000 }).filter((zone) => !zone.teardrop && !zone.keepout);
        if (!finishing.pour) return;
        const { net, layers, settings } = finishing.pour;
        const kept = layers.filter((layer) => zones.some((zone) => zone.net === net && zone.layers.split(" ").includes(layer)));
        const missingLayers = layers.filter((layer) => !kept.includes(layer));
        const routedHere = held && copperRows(true).filter((row) => row.net === net && !held.has(row.id));
        done.pour = { net, added: missingLayers, kept };
        if (vias) done.pour.plane_vias = vias;
        if (missingLayers.length) {
          const result = pourForBuild({ bridge: true, ...(settings.thermal ? {} : { thermal: "auto" }), ...(blank ? { clearance_mm: POUR_GAP_MM } : {}), ...settings, net, layers: missingLayers }, undefined, !unfinished);
          if (result.plane_vias) done.pour.plane_vias = vias + result.plane_vias;
          if (result.bridges) done.pour.bridges = result.bridges;
          if (result.starved_thermal) done.pour.starved_thermal = result.starved_thermal;
          poured = true;
        } else if (planeFirst) layouts().join_plane(net);
        if (!planeFirst && routedHere?.length) {
          const live = poured && new Set(copperRows().map(row => row.id));
          const removed = leaveToPour(net, live ? routedHere.filter(row => live.has(row.id)) : routedHere);
          const gone = removed.filter((row) => row.x1 === undefined).length;
          if (removed.length) done.pour.replaced = { tracks: removed.length - gone, vias: gone };
          if (done.route) done.route.vias -= gone;
        }
      };
      if (spec.dry_run === true) {
        if (open.length) done.route = { nets: open.length, run: false };
        lay(false);
      } else {
        const gaps = () => {
          const nets = k.board.opens({ limit: 0 }).nets;
          return Object.keys(nets).reduce((sum, net) => sum + (wanted.has(net) ? nets[net] : 0), 0);
        };
        const again = () => {
          delete done.route;
          delete done.pour;
        };
        const plane = finishing.pour && open.includes(finishing.pour.net) && k.board.opens({ limit: 0 }).total <= layouts().PLANE_FIRST_MOST;
        const until = Date.now() + seconds * 1000;
        const faultsBefore = k.drc().errors - gaps();
        const mine = (kinds = copperRows()) => kinds.filter((row) => !standing.has(row.id));
        const jumps = (rows, net) => rows.some((row) => row.net === net && (row.x1 === undefined || row.layer !== "F.Cu"));
        const smooth = (left, held = []) => {
          const rows = copperRows(true);
          const settled = held.filter((net) => rows.some((row) => row.net === net) && !jumps(rows, net));
          const loose = [...new Set([...rows.map((row) => row.net), ...open])].filter((net) => net && !settled.includes(net));
          if (layouts().reroute({ ...(settled.length ? { nets: loose } : { all: true }), max_seconds: left }, { copperState }).rolled_back) return false;
          const { net, layers } = finishing.pour ?? {};
          if (net) {
            if (layers.length > 1) heatVias(net, laidOut);
            leaveToPour(net, mine(copperRows(true)).filter((row) => row.net === net && row.x1 !== undefined));
            layouts().join_plane(net);
          }
          done.route = { ...done.route, routed: done.route.of, vias: mine(copperRows(true)).filter((row) => row.x1 === undefined).length };
          return true;
        };
        let best;
        let longest = 0;
        for (const [first, extra] of open.length ? ROUTE_TRIALS : [[false, {}]]) {
          const started = Date.now();
          const refine = first === "again";
          const ahead = first === "front";
          if (ahead && (!best || !front.some((net) => jumps(copperRows(true), net)) || started + longest > until)) continue;
          if (first === true && !plane || refine && (!blank || !best)) continue;
          if (best && !ahead && ((refine ? best.refined : best.faults <= faultsBefore) || started + (refine && best.faults > faultsBefore ? 0 : longest) > until)) continue;
          const left = Math.max(refine ? 30 : 1, Math.ceil((until - started) / 1000));
          const before = [{ ...done }, routed, poured, zones];
          const trial = k.attempt(() => {
            if (refine) {
              if (!smooth(left)) return false;
            } else {
              const poursHere = k.find({ kind: "zone", fields: ["id", "keepout"], limit: 1000000 }).filter((zone) => !zone.keepout && !zonesBefore.has(zone.id));
              const ids = [...mine(), ...poursHere].map((row) => row.id);
              if (ids.length) k.apply("item.delete", { ids });
              again();
              lay(first, { ...extra, ...(blank ? {} : { shove: false, retry: true }), max_seconds: left }, best?.faults, ahead ? front : []);
              if (done.route?.beaten || ahead && !smooth(left, front)) return false;
            }
            const faults = k.drc().errors;
            const cost = 1000 * faults + routeLength();
            if (best && (done.route?.stopped && !refine || (refine ? cost > best.cost : cost >= best.cost))) return false;
            best = { faults, cost, refined: refine || ahead };
            return true;
          });
          if (refine && best && !trial.ok) best.refined = true;
          longest = Math.max(longest, Date.now() - started);
          if (trial.error && !best) throw trial.error;
          if (!trial.ok) {
            again();
            Object.assign(done, before[0]);
            [, routed, poured, zones] = before;
          }
        }
      }
      if (routed && spec.dry_run !== true) {
        const made = widen(standing, seconds);
        if (made) done.widened = made;
      }
      if (poured && spec.dry_run !== true && finishing.pour.layers.includes("F.Cu")) {
        const made = heatPours(finishing.pour.net, laidOut);
        if (made) done.heat_pours = made;
      }
      if (blank && spec.dry_run !== true && finishing.pour?.layers.length > 1) {
        const near = groundCaps(finishing.pour.net, laidOut, seconds);
        if (near) done.capacitor_vias = near;
        const made = stitch(finishing.pour.net);
        if (made) done.stitched = made;
      }
      if (!poured && !routed && added.length && zones.length) {
        const fill = k.apply("zone.fill", {}).output[0];
        if (fill.refused.length || !fill.refill_converged) {
          throw new Error("Build rolled back. " + (fill.warnings?.join(" ") || "Zone refill did not converge. Check pour priorities and spacing."));
        }
      }
      if (added.length) {
        const style = layouts().silkStyle();
        k.apply([{ command: "board.edit_text_and_graphics", args: { ...showReferences(added, true).args, visible: undefined, text_width: style.width, text_height: style.height, thickness: style.thickness } }]);
        const tidyUp = () => k.apply("board.tidy_silkscreen", { refs: added, rotate: true, clear_of_parts: true, hide_crowded: true, apply: true }).output[0];
        if (boardLabels.length || boardSpec?.title && outlineMm) {
          const named = k.find({ kind: "field", fields: ["on", "ref", "field", "shown"], limit: 1000000 }).filter((row) => row.on === "board" && row.shown && row.field === "Reference" && added.includes(row.ref)).map((row) => row.ref);
          if (named.length) k.apply([showReferences(named, false)]);
          const left = [...placeLabels(style), ...(boardSpec.title && outlineMm ? placeTitle(style) : [])];
          done.labels = { placed: boardLabels.length + (boardSpec.title && outlineMm ? 1 : 0) - left.length, ...(left.length ? { left } : {}) };
          if (named.length) k.apply([showReferences(named, true)]);
        }
        const tidy = tidyUp();
        const crowded = tidy.stays.filter((row) => row.why === "no free place").map((row) => row.reference);
        done.silk = { moved: tidy.moves.length, ...(crowded.length ? { hidden: crowded.join(", ") } : {}), left: tidy.stays.filter((row) => !crowded.includes(row.reference)).slice(0, 8) };
        if (tidy.stays.length - crowded.length > done.silk.left.length) done.silk.left_more = tidy.stays.length - crowded.length - done.silk.left.length;
        const turned = tidy.moves.filter(m => m.turn_degrees).length;
        if (turned) done.silk.turned = turned;
      }
      const { total, nets: byNet } = k.board.opens({ limit: 0 });
      done.unconnected = { total, nets: Object.keys(byNet).slice(0, 8) };
      if (done.route?.routed) done.measured = measured();
      if (spec.dry_run === true) report.next.push("Run the same build without dry_run to route it.");
      else if (total && !done.route?.next) report.next.push("Inspect the remaining endpoints with kelvin.board.opens(). Keep the connected tracks.");
      return done;
    };

    if (spec.dry_run !== true && !finishing && !boardSpec) return run();
    let report = null;
    let shifted = [];
    const once = () => k.attempt(() => {
      report = run();
      if (report.error) return false;
      if (shifted.length) report.board.anchors_moved = shifted;
      if (finishing) {
        report.finish = finish(report, finishing.seconds);
        if (report.finish.applied) report.board.at = placement();
      } else if (report.board?.placed === "auto") {
        const added = [...partRefs()].filter((ref) => !before.refs.has(ref));
        if (added.length) k.attempt(() => k.apply("board.tidy_silkscreen", { refs: added, rotate: true, clear_of_parts: true, apply: true }));
      }
      return spec.dry_run !== true && report.finish?.applied !== false;
    });
    let tried = once();
    if (!tried.error && laid && report.finish?.applied === false && report.board.conflicts?.length) {
      shifted = nudged(report.board.conflicts);
      if (shifted.length) tried = once();
    }
    if (tried.error) throw tried.error;
    return report;
  };

  return { build, resolve, logicalNumbers };
})();
