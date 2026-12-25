"use strict";
(({ bad, logicalNumbers }) => {
  const k = globalThis.kelvin;
  const USE = 'kelvin.build({from: "board"}), with link: true to also write the footprint links, parts: {J1: {symbol: "Connector_Generic:Conn_01x04"}} to choose a symbol';
  const NOT_A_PART = /fiducial|logo|mountinghole|^symbol:/i;
  const SKIPPED_LIBRARIES = /^(power|Simulation_SPICE|pspice|Graphic|Mechanical):/;
  const POLARIZED = /(^|[:_])(CP|C_Polarized|C_Tantalum)([_:]|$)|elec|tantal|polar/i;
  const LISTED = 60;
  const SPLIT_OVER = 250;
  const PER_SHEET = 150;

  const natural = (a, b) => String(a).localeCompare(String(b), undefined, { numeric: true });
  const prefixOf = (ref) => (/^[A-Za-z]+/.exec(ref) ?? [""])[0].toUpperCase();
  const itemName = (id) => id.slice(id.indexOf(":") + 1);
  const unconnected = (net) => net.startsWith("unconnected-(");

  const sharedNets = (rows) => {
    const pins = new Map();
    for (const row of rows) {
      for (const pad of row.pads) {
        if (pad.net) pins.set(pad.net, (pins.get(pad.net) ?? new Set()).add(`${row.ref} ${pad.number}`));
      }
    }
    return new Set([...pins].filter(([, held]) => held.size > 1).map(([net]) => net));
  };

  const symbolPins = new Map();
  const numbersOf = (symbol) => {
    if (!symbolPins.has(symbol)) {
      let types = null;
      try {
        const pins = k.query("library.item", { kind: "symbol", lib_id: symbol }).item.pin_list;
        types = new Map(pins.filter((pin) => pin.body_style <= 1).flatMap((pin) => logicalNumbers(pin.number).map((number) => [number, pin.type])));
      } catch {
        types = null;
      }
      symbolPins.set(symbol, types);
    }
    return symbolPins.get(symbol);
  };

  const misfits = (parts) => {
    const found = new Map();
    const drivers = new Map();
    for (const part of parts) {
      const types = numbersOf(part.symbol);
      if (!types) continue;
      for (const pad of part.pads.filter((one) => one.net)) {
        const type = types.get(pad.number);
        if (type === "no_connect") found.set(part, `the board wires pad ${pad.number}, which ${part.symbol} marks as not connected`);
        else if (type === "output" || type === "power_out") drivers.set(pad.net, (drivers.get(pad.net) ?? new Map()).set(`${part.ref} ${pad.number}`, part));
      }
    }
    for (const [net, held] of drivers) {
      if (held.size < 2) continue;
      for (const part of held.values()) found.set(part, `the board ties outputs together on ${net}, which ${part.symbol} would make an ERC error`);
    }
    return found;
  };
  const sameNumbers = (symbol, numbers) => {
    const held = numbersOf(symbol);
    return Boolean(held) && held.size === numbers.length && numbers.every((number) => held.has(number));
  };

  const named = new Map();
  const namedSymbols = (value) => {
    const name = value.trim();
    if (!/^[A-Za-z][A-Za-z0-9._+-]{2,}$|^[0-9]+[A-Za-z][A-Za-z0-9._+-]{2,}$/.test(name)) return [];
    const want = name.toLowerCase();
    if (!named.has(want)) {
      const hits = k.lib.find(name, { kind: "symbol", limit: 20 }).hits.map((hit) => hit.id);
      named.set(want, hits.filter((id) => itemName(id).toLowerCase() === want && !SKIPPED_LIBRARIES.test(id)));
    }
    return named.get(want);
  };

  const generic = (part) => {
    const { ref, value, footprint, numbers } = part;
    const prefix = prefixOf(ref);
    const two = numbers.length === 2 && numbers[0] === "1" && numbers[1] === "2";
    const inOrder = numbers.every((number, at) => number === String(at + 1));
    const words = `${value} ${footprint}`;
    const polarity = part.pads.some((pad) => /^(a|k|anode|cathode|\+|-)$/i.test(pad.name)) ? undefined : "pad 1 is taken as the cathode, as KiCad's footprints have it";
    if (two) {
      if (prefix === "R" || prefix === "TH") return { symbol: "Device:R" };
      if (prefix === "C") return POLARIZED.test(footprint) ? { symbol: "Device:C_Polarized", why: "polarized footprint; pad 1 is taken as plus" } : { symbol: "Device:C" };
      if (prefix === "FB") return { symbol: "Device:FerriteBead" };
      if (prefix === "L") return { symbol: "Device:L" };
      if (prefix === "LED" || (prefix === "D" && /led/i.test(words))) return { symbol: "Device:LED", why: polarity };
      if (prefix === "D") return { symbol: "Device:D", why: polarity };
      if (prefix === "F") return { symbol: "Device:Fuse" };
      if (prefix === "Y" || prefix === "X") return /crystal|xtal|hz/i.test(words) ? { symbol: "Device:Crystal" } : null;
      if (prefix === "SW") return { symbol: "Switch:SW_Push", why: "drawn as a push button" };
      if (prefix === "BT") return { symbol: "Device:Battery_Cell", why: "pad 1 is taken as plus" };
    }
    if (numbers.length === 1 && numbers[0] === "1") {
      if (prefix === "TP") return { symbol: "Connector:TestPoint" };
      if (prefix === "H" || prefix === "MH") return { symbol: "Mechanical:MountingHole_Pad" };
    }
    if (prefix === "RV" && numbers.length === 3 && inOrder) return { symbol: "Device:R_Potentiometer", why: "pad 2 is taken as the wiper" };
    if (/^(J|P|CN|CONN|X|K)$/.test(prefix) && prefix !== "K" && inOrder && numbers.length <= 40) {
      const rows = /(^|[^0-9])2x[0-9]/i.test(footprint) && numbers.length % 2 === 0;
      const count = String(rows ? numbers.length / 2 : numbers.length).padStart(2, "0");
      return { symbol: rows ? `Connector_Generic:Conn_02x${count}_Odd_Even` : `Connector_Generic:Conn_01x${count}` };
    }
    return null;
  };

  const quoted = (text) => `"${String(text).replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/\n/g, "\\n")}"`;
  const boxText = (name, reference, pins) => {
    const left = pins.slice(0, Math.ceil(pins.length / 2));
    const right = pins.slice(left.length);
    const longest = Math.max(0, ...pins.map((pin) => pin.name.length));
    const half = Math.max(5.08, Math.ceil((longest * 1.27 + 2.54) / 2.54) * 2.54);
    const top = Math.ceil((left.length - 1) / 2) * 2.54;
    const low = top - (left.length - 1) * 2.54 - 2.54;
    const effects = "(effects (font (size 1.27 1.27)))";
    const hidden = "(effects (font (size 1.27 1.27)) (hide yes))";
    const pin = (one, row, x, angle) => `(pin ${one.type} line (at ${x} ${(top - row * 2.54).toFixed(2)} ${angle}) (length 2.54) (name ${quoted(one.name || "~")} ${effects}) (number ${quoted(one.number)} ${effects}))`;
    return `(symbol ${quoted(name)} (pin_names (offset 0.508)) (exclude_from_sim no) (in_bom yes) (on_board yes)
      (property "Reference" ${quoted(reference)} (at 0 ${(top + 3.81).toFixed(2)} 0) ${effects})
      (property "Value" ${quoted(name)} (at 0 ${(low - 1.27).toFixed(2)} 0) ${effects})
      (property "Footprint" "" (at 0 0 0) ${hidden}) (property "Datasheet" "" (at 0 0 0) ${hidden})
      (property "Description" "Drawn from the pads of the board" (at 0 0 0) ${hidden})
      (symbol ${quoted(`${name}_0_1`)} (rectangle (start ${-half} ${(top + 2.54).toFixed(2)}) (end ${half} ${low.toFixed(2)}) (stroke (width 0.254) (type default)) (fill (type background))))
      (symbol ${quoted(`${name}_1_1`)} ${left.map((one, row) => pin(one, row, -half - 2.54, 0)).join(" ")} ${right.map((one, row) => pin(one, row, half + 2.54, 180)).join(" ")}))`;
  };

  const pinsOfPads = (part) => part.numbers.map((number) => {
    const pad = part.pads.find((one) => one.number === number);
    const name = pad.name.endsWith(`_${number}`) ? pad.name.slice(0, -number.length - 1) : pad.name;
    const type = pad.type.split("+")[0];
    return { number, name, type: type === "power_in" ? type : "passive" };
  });

  const choose = (part, asked) => {
    if (asked !== undefined) {
      if (!numbersOf(asked)) throw bad("kelvin.build", `parts.${part.ref}.symbol ${JSON.stringify(asked)} is not in the libraries`, USE);
      const missing = part.numbers.filter((number) => !numbersOf(asked).has(number));
      if (missing.length) throw bad("kelvin.build", `${asked} has no pin ${missing.slice(0, 8).join(", ")}, which ${part.ref} has as a pad`, "choose a symbol whose pin numbers are the pad numbers, or leave the part out of parts");
      return { symbol: asked };
    }
    const prefix = prefixOf(part.ref);
    if (!(/^[RCL]$/.test(prefix) && part.numbers.length === 2)) {
      const exact = namedSymbols(part.value).find((id) => sameNumbers(id, part.numbers));
      if (exact) return { symbol: exact };
    }
    const usual = generic(part);
    if (usual && sameNumbers(usual.symbol, part.numbers)) return usual;
    return null;
  };

  const boardParts = (skipped) => {
    const taken = new Set();
    const parts = [];
    const rows = k.query("board.footprint_pins");
    const fromASchematic = rows.some((row) => row.pads.some((pad) => unconnected(pad.net)));
    const shared = sharedNets(rows);
    const isNet = (net) => Boolean(net) && (!unconnected(net) || shared.has(net));
    for (const row of rows) {
      const copper = row.pads.filter((pad) => pad.copper && pad.number !== "");
      const netted = new Set(copper.filter((pad) => pad.net).map((pad) => pad.number));
      const pads = fromASchematic && netted.size ? copper.filter((pad) => netted.has(pad.number)) : copper;
      const wired = pads.some((pad) => isNet(pad.net));
      if (!wired && (row.board_only || !pads.length || /^(FID|LOGO)/i.test(row.ref) || NOT_A_PART.test(row.footprint))) continue;
      if (!pads.length) continue;
      if (/[\s*?.]/.test(row.ref) || !/\d$/.test(row.ref)) {
        skipped.push({ ref: row.ref, why: "the reference has no number or cannot name a symbol; rename the footprint and build again" });
        continue;
      }
      if (taken.has(row.ref)) {
        const why = "more than one footprint has this reference; the first is drawn";
        if (!skipped.some((one) => one.ref === row.ref && one.why === why)) skipped.push({ ref: row.ref, why });
        continue;
      }
      taken.add(row.ref);
      parts.push({ ...row, pads: pads.map((pad) => (isNet(pad.net) ? pad : { ...pad, net: "" })), numbers: [...new Set(pads.map((pad) => pad.number))].sort(natural) });
    }
    return parts;
  };

  const powerNames = new Map();
  const isPower = (name) => {
    if (!powerNames.has(name)) {
      let found = false;
      if (!name.includes("/") && !name.startsWith("Net-(")) {
        try {
          found = k.lib.symbol(`power:${name}`).id === `power:${name}`;
        } catch {
          found = false;
        }
      }
      powerNames.set(name, found);
    }
    return powerNames.get(name);
  };

  const sheetsFor = (parts, stem, document) => {
    if (parts.length <= SPLIT_OVER) return 1;
    const count = Math.ceil(parts.length / PER_SHEET);
    const across = [...parts].sort((a, b) => a.x - b.x || a.y - b.y);
    for (let at = 0; at < count; at += 1) {
      const name = `Board ${at + 1}`;
      const corner = [25_400_000 + (at % 6) * 38_100_000, 25_400_000 + Math.floor(at / 6) * 25_400_000];
      k.apply("sheet.add", { document, name, file: `${stem}-${at + 1}.kicad_sch`, at: corner, size: [25_400_000, 12_700_000] });
      for (const part of across.slice(at * PER_SHEET, (at + 1) * PER_SHEET)) part.sheet = name;
    }
    return count;
  };

  const netsOfBoard = (parts, link, global, skipped) => {
    const nets = new Map();
    for (const part of parts) {
      for (const number of part.numbers) {
        const held = [...new Set(part.pads.filter((pad) => pad.number === number).map((pad) => pad.net).filter(Boolean))];
        if (held.length > 1) skipped.push({ ref: part.ref, why: `pads ${number} are on ${held.join(" and ")}; the pin is on ${held[0]}` });
        if (!held.length) continue;
        if (!nets.has(held[0])) nets.set(held[0], []);
        nets.get(held[0]).push({ ref: part.ref, token: number });
      }
    }
    const used = new Set([...nets.keys()].map((name) => name.replace(/^\//, "")));
    const info = new Map();
    let renamed = 0;
    const unused = (label) => {
      while (used.has(label)) label += "_";
      used.add(label);
      return label;
    };
    for (const [name, pins] of nets) {
      if (unconnected(name) || (name.startsWith("Net-(") && !link)) {
        const [first] = [...pins].sort((a, b) => natural(a.ref, b.ref) || natural(a.token, b.token));
        info.set(name, { label: unused(`${first.ref}_${first.token}`), global });
        renamed += 1;
      } else if (isPower(name)) info.set(name, { label: name, power: true });
      else if (/^\/[^/]+$/.test(name)) info.set(name, { label: name.slice(1), global });
      else if (name.startsWith("/")) {
        const last = name.slice(name.lastIndexOf("/") + 1);
        info.set(name, { label: unused(used.has(last) ? name.slice(1).replace(/\//g, ".") : last), global });
        renamed += 1;
      } else info.set(name, { label: name, global: true });
    }
    return { nets: Object.fromEntries(nets), info, renamed };
  };

  return (spec, draw) => {
    const extra = Object.keys(spec).filter((key) => !["from", "link", "parts", "dry_run"].includes(key));
    if (extra.length) throw bad("kelvin.build", `${extra[0]} does not go with from: "board"`, USE);
    if (spec.from !== "board") throw bad("kelvin.build", `from is ${JSON.stringify(spec.from)}`, USE);
    const asked = spec.parts ?? {};
    const symbolAsked = (ref) => {
      const given = asked[ref];
      return given === undefined ? undefined : typeof given === "string" ? given : given.symbol;
    };

    let report;
    const run = () => {
      const { file, document } = k.apply("schematic.create").output.at(-1);
      const stem = file.slice(Math.max(file.lastIndexOf("/"), file.lastIndexOf("\\")) + 1).replace(/\.kicad_sch$/, "");
      const skipped = [];
      const parts = boardParts(skipped);
      const unknown = Object.keys(asked).filter((ref) => !parts.some((part) => part.ref === ref));
      if (unknown.length) throw bad("kelvin.build", `parts names ${unknown.slice(0, 8).join(", ")}, which the board does not have as a part`, USE);
      if (!parts.length) throw bad("kelvin.build", "the board has no footprint that is a part", "place footprints or import the board first");
      const library = `${stem.replace(/[^A-Za-z0-9_.+-]+/g, "_")}-board`;
      const boxes = new Map();
      const guessed = [];
      const why = new Map();
      for (const part of parts) {
        const chosen = choose(part, symbolAsked(part.ref));
        part.symbol = chosen?.symbol;
        if (chosen?.why) why.set(part, chosen.why);
      }
      for (const [part, reason] of misfits(parts.filter((one) => one.symbol && symbolAsked(one.ref) === undefined))) {
        part.symbol = undefined;
        why.set(part, `${reason}; drawn as a box`);
      }
      for (const part of parts) {
        if (!part.symbol) {
          const pins = pinsOfPads(part);
          const shape = JSON.stringify([part.value, part.footprint, pins]);
          if (!boxes.has(shape)) {
            const base = (part.value || itemName(part.footprint) || part.ref).replace(/[^A-Za-z0-9_.+-]+/g, "_").slice(0, 60) || "PART";
            let name = base;
            for (let count = 2; [...boxes.values()].some((box) => box.name === name); count += 1) name = `${base}_${count}`;
            boxes.set(shape, { name, text: boxText(name, prefixOf(part.ref) || "U", pins) });
          }
          part.symbol = `${library}:${boxes.get(shape).name}`;
          if (!why.has(part)) why.set(part, `no symbol is named ${JSON.stringify(part.value)} with pads ${part.numbers.slice(0, 6).join(",")}${part.numbers.length > 6 ? ",..." : ""}; drawn as a box`);
        }
        if (why.has(part)) guessed.push({ ref: part.ref, symbol: part.symbol, why: why.get(part) });
      }
      if (boxes.size) {
        k.apply("symbol_library.create", { path: `${library}.kicad_sym` });
        k.apply("lib_symbol.add", { library, text: [...boxes.values()].map((box) => box.text).join("\n") });
      }

      const sheets = sheetsFor(parts, stem, document);
      const { nets, info, renamed } = netsOfBoard(parts, spec.link === true, sheets > 1, skipped);
      const built = draw({
        parts: parts.map(({ ref, symbol, value, footprint, sheet }) => ({ ref, symbol, value, footprint, ...(sheet ? { sheet } : {}) })),
        nets,
      }, info);
      if (built.error) throw bad("kelvin.build", `the drawing stopped: ${built.problems.slice(0, 3).map((one) => `${one.part ?? one.net}: ${one.why}`).join("; ")}`, "choose other symbols with parts");

      const symbols = [...k.find({ kind: "symbol", fields: ["id", "ref"], limit: 1000000 })];
      const byRef = new Map(parts.map((part) => [part.ref, part]));
      const edits = parts.flatMap((part) => Object.entries(part.fields)
        .filter(([field]) => !/^(reference|value|footprint)$/i.test(field))
        .map(([field, value]) => ({ reference: part.ref, field, value })));
      if (edits.length) k.apply("symbol.set_fields", { edits });
      for (const [attribute, wanted] of [["dnp", (part) => part.dnp], ["exclude_from_bom", (part) => !part.in_bom]]) {
        const ids = symbols.filter((row) => byRef.has(row.ref) && wanted(byRef.get(row.ref))).map((row) => row.id);
        if (ids.length) k.apply("item.set_attribute", { ids, attribute, value: true });
      }

      const link = spec.link === true ? k.apply("board.link_symbols").output.at(-1) : null;
      report = {
        schematic: file,
        parts: parts.length,
        nets: Object.keys(nets).length,
        power_symbols: built.power_symbols,
        no_connects: built.no_connects,
        guessed: guessed.slice(0, LISTED),
        ...(guessed.length > LISTED ? { guessed_more: guessed.length - LISTED } : {}),
        ...(skipped.length ? { skipped: skipped.slice(0, LISTED) } : {}),
        ...(boxes.size ? { library: `${library}.kicad_sym` } : {}),
        ...(renamed ? { plain_names: `${renamed} nets (automatic names, or names from other sheets) have plain names here; the board keeps its own. link: true keeps the board's names` } : {}),
        ...(link ? { linked: link.linked } : {}),
        ...(link?.renamed_nets ? { renamed_nets: `${link.renamed_nets} nets on the board took the schematic's name, because this schematic has no sheet of that path; no connection changed` } : {}),
        ...(sheets > 1 ? { sheets } : {}),
        ...(built.next.length ? { next: built.next.slice(0, 8) } : {}),
      };
      return spec.dry_run !== true;
    };
    const tried = k.attempt(run);
    if (tried.error) throw tried.error;
    return spec.dry_run === true ? { applied: false, ...report } : report;
  };
})
