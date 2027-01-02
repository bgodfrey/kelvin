"use strict";
(() => {
  const k = globalThis.kelvin;
  const PLAIN = ["Reference", "Value", "Footprint"];
  const own = (held, name) => Object.prototype.hasOwnProperty.call(held, name);
  const isObject = (value) => typeof value === "object" && value !== null && !Array.isArray(value);
  const natural = (a, b) => {
    const [, x, m] = a.match(/^(\D*)(\d*)/);
    const [, y, n] = b.match(/^(\D*)(\d*)/);
    return x < y ? -1 : x > y ? 1 : Number(m) - Number(n) || (a < b ? -1 : a > b ? 1 : 0);
  };

  return ({ call, bad, edit, relabel, hide, logicalNumbers, separate }) => {
    const fieldsOf = (held, set) => new Proxy(held, {
      set: (target, name, text) => {
        if (typeof name === "string" && target[name] !== text) set({ [name]: text === undefined ? null : text });
        target[name] = text;
        return true;
      },
      deleteProperty: (target, name) => {
        if (name in target) set({ [name]: null });
        delete target[name];
        return true;
      },
    });

    const matcher = (pattern) => {
      const texts = [].concat(pattern).flatMap((one) => String(one).split(",")).map((one) => one.trim()).filter(Boolean);
      const tests = texts.map((one) => new RegExp("^" + one.replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*").replace(/\?/g, ".") + "$", "i"));
      return (text) => tests.some((test) => test.test(text ?? ""));
    };

    const boardRows = () => new Map((call("summary").board ? call("find", { kind: "part", fields: ["ref", "id", "value", "footprint", "x", "y", "rot", "side", "locked", "dnp", "x1", "y1", "x2", "y2"], limit: 1000000 }).parts : []).map((row) => [row.ref, row]));

    const parts = (filter, variant) => {
      const wanted = filter === undefined ? () => true : typeof filter === "string" || Array.isArray(filter) ? (() => { const test = matcher(filter); return (row) => test(row.ref); })() : (() => {
        if (!isObject(filter)) throw bad("kelvin.parts", "give nothing, a reference such as \"R*\", or an object of row values", 'kelvin.parts("R*"), kelvin.parts({value: "10k"})');
        const tests = Object.entries(filter).map(([name, value]) => [name, typeof value === "string" || Array.isArray(value) ? matcher(value) : (one) => one === value]);
        return (row) => tests.every(([name, test]) => test(name in row ? row[name] : row.fields[name]));
      })();
      const board = boardRows();
      const symbols = new Map();
      let wired;
      const netsOf = (ref, now) => {
        if (!wired) {
          wired = new Map();
          const note = (ref, pin, net) => { (wired.get(ref) ?? wired.set(ref, {}).get(ref))[pin] = net ?? null; };
          if (symbols.size) for (const { ref, number, net } of call("find", { kind: "pin", fields: ["ref", "number", "net"], limit: 1000000 }).pins) note(ref, number, net);
          if (board.size) for (const { ref, pad, net } of k.find({ kind: "pad", fields: ["ref", "pad", "net"], limit: 1000000 })) if (!symbols.has(ref) && !pad.startsWith("#")) note(ref, pad, net);
        }
        return new Proxy(wired.get(ref) ?? {}, {
          set: (held, pin, net) => {
            edit({ ref: now(), pins: { [pin]: net ?? null } });
            held[pin] = net ?? null;
            return true;
          },
        });
      };
      const made = new Map();
      const add = (first, given) => {
        let ref = first;
        const { fields, flags, seat, ...rest } = given;
        const seated = (change) => edit({ id: seat.id, ...change });
        const set = (name, value) => edit({ ref, [name]: value });
        const row = {};
        const live = (name, value, enumerable) => Object.defineProperty(row, name, { enumerable, configurable: true, get: () => value, set: (next) => { if (next !== value) set(name, value = next); } });
        const fixed = (name, value, enumerable) => Object.defineProperty(row, name, { enumerable, get: () => value, set: () => { throw bad("kelvin.parts", `${name} of ${ref} cannot be assigned`, "ref, value, footprint, symbol, fields, pins, dnp, in_bom, on_board, in_pos, in_sim, x, y, rot, side and locked can"); } });
        let label = ref;
        Object.defineProperty(row, "ref", { enumerable: true, configurable: true, get: () => label, set: (next) => {
          label = String(next);
          relabel(ref, label, () => { ref = label; });
        } });
        live("value", rest.value, true);
        live("footprint", rest.footprint, true);
        const extra = Object.keys(fields).length > 0;
        fixed("fields", fieldsOf(fields, (change) => edit({ ref, fields: change })), extra);
        for (const [name, on] of Object.entries(flags)) live(name, on, name === "dnp" ? on : !on);
        for (const [name, [attribute]] of Object.entries(FLAGS)) if (name in flags && name !== "dnp") Object.defineProperty(row, attribute, { enumerable: false, get: () => !row[name], set: (next) => { row[name] = !next; } });
        if (rest.symbol || seat) Object.defineProperty(row, "pins", { enumerable: false, configurable: true, get: () => netsOf(first, () => ref), set: (wanted) => {
          if (!isObject(wanted)) throw bad("kelvin.parts", `pins of ${ref} is ${JSON.stringify(wanted)}; expected nets by pin`, 'p.pins = {1: "GND", 2: p.pins[1]}, or one pin: p.pins[1] = "GND"');
          const pins = Object.fromEntries(Object.entries(wanted).map(([pin, net]) => [pin, net ?? null]));
          netsOf(first, () => ref);
          edit({ ref, pins });
          wired.set(first, { ...wired.get(first), ...pins });
        } });
        if (rest.symbol) live("symbol", rest.symbol, false);
        else fixed("symbol", undefined, false);
        fixed("sheet", rest.sheet, false);
        fixed("units", rest.units, false);
        fixed("placed", Boolean(seat), !seat && board.size > 0);
        if (seat) {
          for (const name of ["x", "y"]) {
            let value = seat[name];
            Object.defineProperty(row, name, { enumerable: true, get: () => value, set: (next) => { value = next; seated({ pos: [row.x, row.y] }); } });
          }
          let angle = seat.rot ?? 0;
          Object.defineProperty(row, "rot", { enumerable: true, get: () => angle, set: (next) => { angle = next; seated({ angle: next }); } });
          for (const name of ["angle", "rotation"]) Object.defineProperty(row, name, { enumerable: false, get: () => angle, set: (next) => { row.rot = next; } });
          let side = seat.side;
          Object.defineProperty(row, "side", { enumerable: true, get: () => side, set: (next) => { side = next; seated({ layer: next }); } });
          let locked = seat.locked ?? false;
          Object.defineProperty(row, "locked", { enumerable: locked, get: () => locked, set: (next) => { locked = next; seated({ locked: next }); } });
          for (const name of ["x1", "y1", "x2", "y2"]) fixed(name, seat[name], false);
          fixed("id", seat.id, false);
        }
        made.set(first, row);
      };
      if (k.documents().some((one) => one.kind === "schematic")) {
        const libs = new Map(call("find", { kind: "symbol", fields: ["ref", "lib", "sheet"], limit: 1000000 }).symbols.map((row) => [row.ref, row]));
        for (const row of k.query("symbol.fields", variant === undefined ? {} : { variant }).rows) {
          const known = symbols.get(row.reference);
          if (known) known.units += 1;
          else symbols.set(row.reference, { ...row, units: 1, symbol: libs.get(row.reference)?.lib, sheet: libs.get(row.reference)?.sheet });
        }
      }
      for (const [ref, row] of symbols) {
        const { Reference, Value, Footprint, ...fields } = row.fields;
        for (const name of ["Datasheet", "Description"]) Object.defineProperty(fields, name, { value: fields[name] ?? "", enumerable: false, writable: true, configurable: true });
        add(ref, { value: Value, footprint: Footprint, fields, symbol: row.symbol, sheet: row.sheet, units: row.units, seat: board.get(ref), flags: { dnp: row.dnp, in_bom: !row.exclude_from_bom, on_board: !row.exclude_from_board, in_pos: !row.exclude_from_pos_files, in_sim: !row.exclude_from_sim } });
      }
      const extra = [...board].filter(([ref]) => !symbols.has(ref));
      if (extra.length) {
        const texts = new Map();
        for (const one of call("find", { kind: "field", fields: ["on", "ref", "field", "text"], limit: 1000000 }).fields) {
          if (one.on !== "board" || PLAIN.includes(one.field) || !one.text) continue;
          (texts.get(one.ref) ?? texts.set(one.ref, {}).get(one.ref))[one.field] = one.text;
        }
        for (const [ref, seat] of extra) add(ref, { value: seat.value, footprint: seat.footprint, fields: texts.get(ref) ?? {}, seat, flags: { dnp: Boolean(seat.dnp) } });
      }
      return [...made.values()].filter(wanted).sort((a, b) => natural(a.ref, b.ref));
    };

    const COLUMNS = {
      reference: (group) => group.refs.join(", "), references: (group) => group.refs.join(", "), refs: (group) => group.refs.join(", "), ref: (group) => group.refs.join(", "), designator: (group) => group.refs.join(", "),
      quantity: (group) => group.refs.length, qty: (group) => group.refs.length, count: (group) => group.refs.length,
      value: (group) => group.value, comment: (group) => group.value, footprint: (group) => group.footprint, symbol: (group) => group.symbol,
    };
    const pick = (fields, name) => fields[name] ?? fields[Object.keys(fields).find((one) => one.toLowerCase() === name.toLowerCase())] ?? "";

    const bom = (options = {}) => {
      const { columns = ["Reference", "Value", "Footprint", "Quantity"], group_by = ["value", "footprint"], dnp = false, variant, path, ...rest } = Array.isArray(options) ? { columns: options } : options;
      if (Object.keys(rest).length) throw bad("kelvin.bom", `${Object.keys(rest)[0]} is not an option`, 'kelvin.bom({columns: ["Reference", "Value", "Footprint", "Quantity", "MPN"], path: "bom.csv"})');
      const wide = columns.filter((name) => !(name.toLowerCase() in COLUMNS));
      const groups = new Map();
      if (variant !== undefined) known("kelvin.bom", variant);
      for (const part of parts(undefined, variant)) {
        if (part.in_bom === false || (part.dnp && !dnp)) continue;
        const values = [...group_by.map((name) => (name in part ? part[name] : pick(part.fields, name))), ...wide.map((name) => pick(part.fields, name)), part.dnp];
        const key = JSON.stringify(values);
        const group = groups.get(key) ?? groups.set(key, { refs: [], value: part.value, footprint: part.footprint, symbol: part.symbol, fields: part.fields }).get(key);
        group.refs.push(part.ref);
      }
      const rows = [...groups.values()].map((group) => Object.fromEntries(columns.map((name) => [name, COLUMNS[name.toLowerCase()]?.(group) ?? pick(group.fields, name)])));
      return path === undefined ? rows : hide(write(path, rows), { rows });
    };

    const VARIANTS = 'kelvin.variants({Lite: {"M1,Q1": {dnp: true}, R1: {value: "1k5", fields: {MPN: "RC0402FR-071K5L"}}}})';
    const variantNames = () => k.query("variants").schematic?.names ?? [];
    const known = (target, name) => {
      const names = variantNames();
      if (!names.includes(name)) throw bad(target, `the design has no variant ${JSON.stringify(name)}`, names.length ? `its variants: ${names.join(", ")}` : `make it with ${VARIANTS}`);
    };
    const FLAGS = { dnp: ["dnp", true], in_bom: ["exclude_from_bom", false], on_board: ["exclude_from_board", false], in_pos: ["exclude_from_pos_files", false], in_sim: ["exclude_from_sim", false] };
    const variants = (given) => {
      const target = "kelvin.variants";
      const names = variantNames();
      if (given === undefined) return names;
      if (!isObject(given)) throw bad(target, "give an object from variant name to its part changes", VARIANTS);
      const base = new Map();
      for (const row of k.query("symbol.fields").rows) base.set(row.reference, [...(base.get(row.reference) ?? []), row]);
      if (!base.size) throw bad(target, "build variants need a schematic", "open the project, not the board alone");
      const calls = [];
      for (const [variant, changes] of Object.entries(given)) {
        if (!isObject(changes)) throw bad(target, `${variant} is not an object from reference to changes`, VARIANTS);
        if (!names.includes(variant)) calls.push({ command: "variant.add", args: { editor: "schematic", name: variant } });
        for (const [pattern, change] of Object.entries(changes)) {
          const test = matcher(pattern);
          const refs = [...base.keys()].filter(test);
          if (!refs.length) throw bad(target, `${variant}: ${pattern} matches no part`, VARIANTS);
          const { value, footprint, fields = {}, ...flags } = change ?? {};
          const wrong = Object.entries(flags).find(([name, on]) => !(name in FLAGS) || typeof on !== "boolean");
          if (wrong) throw bad(target, `${variant} ${pattern}: ${wrong[0]} is not one of value, footprint, fields, ${Object.keys(FLAGS).join(", ")} (true or false)`, VARIANTS);
          const texts = { ...(value === undefined ? {} : { Value: value }), ...(footprint === undefined ? {} : { Footprint: footprint }), ...fields };
          for (const id of refs.flatMap((ref) => base.get(ref).map((row) => row.id))) {
            for (const [field, text] of Object.entries(texts)) calls.push({ command: "variant.set_field", args: { id, variant, field, text: String(text) } });
            for (const [name, on] of Object.entries(flags)) calls.push({ command: "variant.set_attribute", args: { id, variant, attribute: FLAGS[name][0], value: on === FLAGS[name][1] } });
          }
        }
      }
      calls.push({ command: "variant.set_current", args: { editor: "schematic", name: "" } });
      k.apply(calls);
      const plain = new Map(parts().map((part) => [part.ref, part]));
      return Object.fromEntries(Object.keys(given).map((variant) => {
        const changed = {};
        for (const part of parts(undefined, variant)) {
          const was = plain.get(part.ref);
          const flat = (one) => ({ value: one.value, footprint: one.footprint, ...one.fields, dnp: one.dnp, in_bom: one.in_bom, on_board: one.on_board, in_pos: one.in_pos });
          const [now, before] = [flat(part), flat(was)];
          const differs = Object.keys(now).filter((name) => now[name] !== before[name]);
          if (differs.length) changed[part.ref] = now.dnp && !before.dnp && differs.length === 1 ? "not fitted" : Object.fromEntries(differs.map((name) => [name, now[name]]));
        }
        return [variant, changed];
      }));
    };

    const RENAME = 'kelvin.rename({SDA: "I2C_SDA", R14: "R1", R1: "R14"})';
    const last = (net) => net.slice(net.lastIndexOf("/") + 1);
    const rename = (asked, ...given) => {
      const target = "kelvin.rename";
      const pair = typeof asked === "string" && given.length === 1;
      const [names, more] = pair ? [{ [asked]: given[0] }, []] : [asked, given];
      if (!isObject(names) || !Object.keys(names).length || more.length) throw bad(target, "give one object from old to new name, for nets, parts or both", RENAME);
      const { board, schematic } = call("summary");
      const read = (kind, fields) => k.find({ kind, fields, limit: 1000000 });
      const refs = new Set([...(board ? read("part", ["ref"]) : []), ...(schematic ? read("symbol", ["ref"]) : [])].map((row) => row.ref));
      const classes = () => new Map(read("net", ["net", "class"]).map((row) => [row.net, row.class]));
      const held = classes();
      const parts = {}, nets = {};
      for (const [old, given] of Object.entries(names)) {
        if (typeof given !== "string" || !given) throw bad(target, `the new name of ${old} is ${JSON.stringify(given)}; expected text`, RENAME);
        if (refs.has(old)) {
          if (given !== old) parts[old] = given;
          continue;
        }
        const close = held.has(old) ? [old] : [...held.keys()].filter((net) => last(net) === last(old));
        if (close.length !== 1) throw bad(target, close.length ? `${old} is ${close.length} nets: ${close.slice(0, 6).join(", ")}` : `there is no part or net ${old}`, "name a net as kelvin.find(\"net\") prints it");
        if (close[0] !== given && last(close[0]) !== given) nets[close[0]] = given;
      }
      const wired = () => new Map((schematic ? read("pin", ["ref", "number", "net"]) : []).map((row) => [`${row.ref}.${row.number}`, row.net ?? ""]));
      const before = wired();
      if (schematic) {
        const calls = [], after = [];
        const spare = (net, at) => `RENAME_${at}_${last(net).replace(/\W/g, "")}`;
        const ahead = Object.keys(nets);
        ahead.forEach((net, at) => {
          const to = nets[net];
          if (/^Net-\(/.test(net)) return after.push({ command: "label.add", args: { text: last(to), at: [...before].find(([, on]) => on === net)[0].replace(/\.([^.]*)$/, ":$1") } });
          const clash = ahead.slice(at + 1).some((other) => other === to || last(other) === last(to));
          if (!clash) return calls.push({ command: "net.rename", args: { from: net, to } });
          calls.push({ command: "net.rename", args: { from: net, to: spare(net, at) } });
          after.push({ command: "net.rename", args: { from: net.slice(0, net.lastIndexOf("/") + 1) + spare(net, at), to } });
        });
        if (Object.keys(parts).length) after.push({ command: "reference.rename", args: { names: parts } });
        if (calls.length || after.length) k.apply([...calls, ...after]);
      } else if (Object.keys(parts).length) k.apply("reference.rename", { names: parts });
      const moved = schematic ? {} : { ...nets };
      if (schematic) {
        const now = wired();
        for (const [pin, net] of before) {
          const dot = pin.lastIndexOf(".");
          const next = now.get(`${parts[pin.slice(0, dot)] ?? pin.slice(0, dot)}${pin.slice(dot)}`);
          if (net && next && next !== net) moved[net] = next;
        }
      }
      if (board) {
        const on = new Set(k.nets().map((row) => row.name));
        for (const net of on) {
          const [, head, ref, tail] = net.match(/^(Net-\(|unconnected-\()([^-]+)(-.*)$/) ?? [];
          if (own(parts, ref) && !own(moved, net) && (!schematic || head[0] === "u")) moved[net] = head + parts[ref] + tail;
        }
        if (schematic && Object.keys(parts).length) {
          const drawn = wired();
          const meant = new Map();
          for (const { ref, pad, net } of read("pad", ["ref", "pad", "net"])) {
            const next = drawn.get(`${parts[ref] ?? ref}.${pad}`);
            if (net && next) meant.set(net, (meant.get(net) ?? new Set()).add(next));
          }
          for (const [net, names] of meant) if (/^(Net|unconnected)-\(/.test(net)) {
            if (names.size === 1 && !names.has(net)) [moved[net]] = names;
            else delete moved[net];
          }
          const kept = [...on].map((net) => own(moved, net) ? moved[net] : net);
          for (const [net, to] of Object.entries(moved)) if (on.has(net) && kept.indexOf(to) !== kept.lastIndexOf(to)) delete moved[net];
        }
        const wanted = Object.fromEntries(Object.entries(moved).filter(([net]) => on.has(net)));
        if (Object.keys(wanted).length) k.apply("board.rename_nets", { names: wanted });
      }
      const now = classes();
      const plain = (net) => (held.get(net) ?? "").split(",").filter((name) => name && name !== "Default");
      const lost = Object.entries(moved).filter(([net, to]) => plain(net).some((name) => !(now.get(to) ?? "").split(",").includes(name)));
      if (lost.length) k.setup({ net_classes: { patterns: lost.flatMap(([net, to]) => plain(net).map((netclass) => ({ pattern: to, netclass }))) } });
      const count = Object.keys(parts).length;
      const named = Object.entries(moved).sort(([a], [b]) => /-\(/.test(a) - /-\(/.test(b));
      const listed = named.length > 12 ? { nets: Object.fromEntries(named.slice(0, 8)), nets_more: named.length - 8 } : named.length ? { nets: moved } : {};
      return { ...(count ? { parts: count > 12 ? count : parts } : {}), ...listed, ...(lost.length ? { kept_class: Object.fromEntries(lost.map(([net, to]) => [to, plain(net).join(",")])) } : {}) };
    };

    const WIRING = 'kelvin.wiring({"U1.3": "SDA", "C4.1": "+5V"}, {fix: true}) or kelvin.wiring("pins.csv")';
    const COLUMNS_OF = [["ref", "reference", "refdes", "designator", "part", "component"], ["pin", "pad", "number", "pin number", "pin_number", "terminal"], ["net", "signal", "net name", "net_name", "netname"]];
    const split = (line, separator) => [...line.matchAll(new RegExp(`(?:^|${separator})(?:"((?:[^"]|"")*)"|([^${separator}]*))`, "g"))].map((one) => (one[1] === undefined ? one[2] : one[1].replace(/""/g, '"')).trim());
    const wanted_nets = (want) => {
      const fail = (why) => bad("kelvin.wiring", why, WIRING);
      let rows = want;
      if (want === "board") rows = [...call("find", { kind: "pad", fields: ["ref", "pad", "net"], limit: 1000000 }).pads].map(({ ref, pad, net }) => [ref, pad.slice(ref.length + 1), /^unconnected-\(/.test(net ?? "") ? "" : net]).filter(([, pin]) => pin && !pin.startsWith("#"));
      else if (typeof want === "string") {
        const lines = call("file_read", { path: want }).split(/\r?\n/).filter((line) => line.trim());
        const separator = ["\t", ";", ","].find((one) => lines[0]?.includes(one)) ?? ",";
        rows = lines.map((line) => split(line, separator));
      } else if (isObject(want)) rows = Object.entries(want).flatMap(([ref, net]) => isObject(net) ? Object.entries(net).map(([pin, one]) => [ref, pin, one]) : [[ref, net]]);
      if (!Array.isArray(rows) || !rows.length) throw fail("give a file name, rows [ref, pin, net] or an object from pin to net");
      const column = (names, at) => names.findIndex((name) => COLUMNS_OF[at].includes(String(name).trim().toLowerCase()));
      if (isObject(rows[0])) rows = [Object.keys(rows[0]), ...rows.map((row) => Object.values(row))];
      const [ref, pin, net] = [0, 1, 2].map((at) => column(rows[0], at));
      if (net >= 0 && (ref >= 0 || pin >= 0)) rows = rows.slice(1).map((row) => (ref >= 0 && pin >= 0 ? [row[ref], row[pin], row[net]] : [row[Math.max(ref, pin)], row[net]]));
      else if (typeof want === "string" && rows[0].length > 3) throw fail(`${want} has the columns ${rows[0].join(", ")}; pass rows [ref, pin, net] made from it`);
      return rows.map((row) => {
        const [first, second, third] = row.length === 2 ? [String(row[0]).slice(0, String(row[0]).lastIndexOf(".")), String(row[0]).slice(String(row[0]).lastIndexOf(".") + 1), row[1]] : row;
        if (!first || second === undefined) throw fail(`${JSON.stringify(row)} is not [ref, pin, net]`);
        return { ref: String(first), pin: String(second), net: third === null || third === undefined ? "" : String(third) };
      });
    };
    const wiring = (want, { fix = false, ...rest } = {}) => {
      if (Object.keys(rest).length) throw bad("kelvin.wiring", `${Object.keys(rest)[0]} is not an option`, WIRING);
      const rows = wanted_nets(want);
      const read = (kind, list) => call("find", { kind, fields: ["*"], limit: 1000000 })[list];
      const state = () => {
        const { board, schematic } = call("summary");
        const held = new Map();
        const note = (side, ref, pin, net, name, sheet, drawn) => {
          const row = held.get(`${ref}.${pin}`) ?? held.set(`${ref}.${pin}`, { ref, pin, drawn: drawn ?? pin, name, sheet, nets: new Map() }).get(`${ref}.${pin}`);
          row.nets.set(side, net ?? "");
        };
        if (schematic) for (const { ref, number, net, name, sheet } of read("pin", "pins")) for (const logical of logicalNumbers(number)) note("schematic", ref, logical, net, name, sheet, number);
        if (board) for (const { ref, pad, net } of read("pad", "pads")) if (!pad.slice(ref.length + 1).startsWith("#")) note("board", ref, pad.slice(ref.length + 1), net);
        return held;
      };
      const bare = (net) => (/^unconnected-\(/.test(net) ? "" : net.slice(net.lastIndexOf("/") + 1));
      const plain = (net) => net.replaceAll("{slash}", "/");
      const agrees = (has, net, names) => has === net || (!(net.includes("/") && names?.has(net)) && ([plain(net), `/${plain(net)}`].includes(plain(has)) || plain(bare(has)) === plain(net)));
      const compare = () => {
        const held = state();
        const side = [...held.values()].some((row) => row.nets.has("schematic")) ? "schematic" : "board";
        const nets = new Set([...held.values()].map((row) => row.nets.get(side) ?? ""));
        const wrong = [], missing = [], seen = new Set(), asked = new Map();
        let clash;
        for (const { ref, pin, net } of rows) {
          const exact = held.get(`${ref}.${pin}`);
          let found = exact ? [exact] : [...held.values()].filter((one) => one.ref === ref && one.drawn === pin);
          if (!found.length) found = [...held.values()].filter((one) => one.ref === ref && one.name === pin).slice(0, 1);
          if (!found.length) missing.push(`${ref}.${pin}`);
          for (const row of found) {
            seen.add(row);
            const drawn = `${ref}.${row.drawn}`;
            if (!asked.has(drawn)) asked.set(drawn, net);
            else if (!agrees(asked.get(drawn), net, nets) && !agrees(net, asked.get(drawn), nets)) clash ??= `${drawn} is one drawn pin, and the list gives it two nets: ${asked.get(drawn) || "none"} and ${net || "none"}`;
            const twin = (has) => !nets.has(net) && [...row.nets.values()].some((one) => plain(one) === plain(has) && agrees(one, net));
            const off = [...row.nets].filter(([, has]) => !agrees(has, net, nets) && !twin(has));
            if (off.length) wrong.push({ pin: `${ref}.${row.pin}`, has: off[0][1], want: net, ...(off.length < row.nets.size ? { on: off[0][0] } : {}) });
          }
        }
        const listed = new Set([...seen].map((row) => `${row.ref}.${row.drawn}`));
        const unlisted = [...held.values()].filter((row) => !listed.has(`${row.ref}.${row.drawn}`) && [...row.nets.values()].some((net) => bare(net)));
        return { side, nets, held, wrong, missing, clash, report: { checked: rows.length, wrong, ...(missing.length ? { missing } : {}), ...(unlisted.length ? { unlisted: unlisted.length > 12 ? `${unlisted.length} connected pins are not in the list` : unlisted.map((row) => `${row.ref}.${row.pin} ${[...row.nets.values()][0]}`) } : {}) } };
      };
      const unlike = () => {
        const { board, schematic } = call("summary");
        if (want !== "board" || !board || !schematic) return [];
        const seats = new Map(read("part", "parts").map((row) => [row.ref, row]));
        return read("symbol", "symbols").flatMap((row) => ["value", "footprint"].filter((field) => seats.has(row.ref) && seats.get(row.ref)[field] && (row[field] ?? "") !== seats.get(row.ref)[field]).map((field) => ({ ref: row.ref, field, has: row[field] ?? "", want: seats.get(row.ref)[field] })));
      };
      const first = compare();
      const fields = unlike();
      if (!fix || !(first.wrong.length || fields.length)) return { ...first.report, ...(fields.length ? { fields } : {}) };
      if (first.clash) throw bad("kelvin.wiring", first.clash, WIRING);
      if (fields.length) k.apply("symbol.set_fields", { edits: fields.map(({ ref, field, want: value }) => ({ reference: ref, field: field === "value" ? "Value" : "Footprint", value })) });
      const wrong = want === "board" ? first.wrong.filter(({ has, want: net }) => [...first.nets].some((one) => plain(one) === plain(net)) || !bare(has) || !net.endsWith(`/${plain(bare(has))}`)) : first.wrong;
      if (!wrong.length) return { ...first.report, fixed: fields };
      const patch = {};
      for (const { pin, want: net } of wrong) {
        const at = pin.lastIndexOf(".");
        const seen = new Set([...first.held.values()].filter((row) => first.side === "board" || row.sheet === first.held.get(pin).sheet).map((row) => row.nets.get(first.side) ?? ""));
        const like = [...seen].filter((one) => agrees(one, net));
        const pins = (patch[pin.slice(0, at)] ??= { pins: {} }).pins;
        const drawn = first.held.get(pin).drawn;
        const goal = !net ? null : seen.has(net) || (first.side === "schematic" && (net.includes("/") || like.length > 1)) ? net : like[0] ?? net;
        pins[drawn] = goal;
      }
      let routes, apart;
      if (want === "board") {
        const wires = Object.fromEntries(Object.entries(patch).flatMap(([ref, { pins }]) => Object.entries(pins).map(([pin, net]) => [`${ref}.${pin}`, net])));
        const goal = new Map(rows.map(({ ref, pin, net }) => [`${ref}.${first.held.get(`${ref}.${pin}`)?.drawn ?? pin}`, net]));
        apart = separate(wires);
        const drawn = new Set(read("pin", "pins").map((row) => bare(row.net ?? "")));
        const fresh = (net) => !net.includes("/") && !net.startsWith("Net-(") && !drawn.has(net);
        for (const pin of Object.keys(wires)) if (goal.has(pin)) wires[pin] = !goal.get(pin) ? null : fresh(goal.get(pin)) ? { net: goal.get(pin), global: true } : goal.get(pin);
        k.apply("pin.connect", { pins: wires });
      } else ({ routes, symbols_moved_apart: apart } = k.patch(patch));
      const after = compare().report;
      return { checked: after.checked, fixed: [...wrong, ...fields], wrong: after.wrong, ...(after.missing ? { missing: after.missing } : {}), ...(after.unlisted ? { unlisted: after.unlisted } : {}), ...(apart?.length ? { symbols_moved_apart: apart } : {}), ...(routes ? { routes } : {}) };
    };

    const TIDY = 'kelvin.tidy_schematic({refs: ["U1", "C3"]}) or kelvin.tidy_schematic({sheet: "/Power/", sections: {"3.3 V supply": ["U2", "C1"]}})';
    const tidy_schematic = ({ sheet, refs, sections, notes, ...rest } = {}) => {
      if (Object.keys(rest).length) throw bad("kelvin.tidy_schematic", `${Object.keys(rest)[0]} is not an option`, TIDY);
      let document;
      if (sheet !== undefined) {
        const want = `/${String(sheet).replace(/^\/+|\/+$/g, "")}/`.replace("//", "/").toLowerCase();
        const at = [...call("find", { kind: "sheet", fields: ["sheet"], limit: 1000 }).sheets].findIndex((row) => row.sheet.toLowerCase() === want);
        document = k.query("summary").sheets[at]?.document ?? String(sheet);
      }
      const titled = sections && typeof sections === "object" && !Array.isArray(sections) ? Object.entries(sections).map(([title, held]) => (Array.isArray(held) ? { title, refs: held } : { title, ...held })) : sections;
      const given = Object.entries({ document, refs, sections: titled, notes }).filter(([, value]) => value !== undefined);
      return k.apply("schematic.tidy", Object.fromEntries(given)).output.at(-1);
    };

    const cell = (value) => {
      const text = value === undefined || value === null ? "" : typeof value === "object" ? JSON.stringify(value) : String(value);
      return /[",\t\r\n]/.test(text) ? `"${text.replace(/"/g, '""')}"` : text;
    };
    const table = (rows, separator) => {
      const names = Array.isArray(rows[0]) ? null : [...new Set(rows.flatMap((row) => Object.keys(row)))];
      const lines = names ? [names, ...rows.map((row) => names.map((name) => row[name]))] : rows;
      return lines.map((row) => row.map(cell).join(separator)).join("\n") + "\n";
    };
    const whole = (key, value) => {
      if (typeof value !== "object" || value === null || Array.isArray(value) || Object.getOwnPropertyDescriptor(value, "id")?.enumerable !== false) return value;
      return Object.fromEntries(Object.entries(Object.getOwnPropertyDescriptors(value)).flatMap(([name, held]) => ("value" in held ? [[name, held.value]] : held.enumerable ? [[name, value[name]]] : [])));
    };
    const write = (path, data) => {
      if (typeof path !== "string" || !path.trim()) throw bad("kelvin.write", "path is the name of a file in the project folder", 'kelvin.write("bom.csv", rows), kelvin.write("answer.json", {ok: true})');
      if (data === undefined) throw bad("kelvin.write", "nothing to write", 'kelvin.write("answer.json", {ok: true})');
      const rows = Array.isArray(data) && data.length > 0 && data.every((row) => typeof row === "object" && row !== null);
      const text = typeof data === "string" ? data : /\.(csv|tsv)$/i.test(path) && rows ? table(data, /\.tsv$/i.test(path) ? "\t" : ",") : JSON.stringify(data, whole, 2) + "\n";
      return call("file_write", { path, text });
    };

    const text = (path) => call("file_read", { path });
    const csv = (path) => {
      const source = text(path).replace(/^\uFEFF/, "");
      const [first] = source.split("\n", 1);
      const comma = ["\t", ";", ","].reduce((best, one) => (first.split(one).length > first.split(best).length ? one : best), ",");
      const rows = [[""]];
      let quoted = false;
      for (let at = 0; at < source.length; at += 1) {
        const row = rows.at(-1);
        const one = source[at];
        if (one === '"') {
          if (quoted && source[at + 1] === '"') row[row.length - 1] += source[at += 1];
          else quoted = !quoted;
        } else if (quoted || !(one === comma || one === "\n" || one === "\r")) row[row.length - 1] += one;
        else if (one === comma) row.push("");
        else if (one === "\n") rows.push([""]);
      }
      const [names, ...lines] = rows.filter((row) => row.some((one) => one.trim())).map((row) => row.map((one) => one.trim()));
      return lines.map((row) => Object.fromEntries(names.map((name, at) => [name, row[at] ?? ""])));
    };
    const SCALE = { p: 1e-12, n: 1e-9, u: 1e-6, "µ": 1e-6, "μ": 1e-6, m: 1e-3, "": 1, r: 1, R: 1, "Ω": 1, k: 1e3, K: 1e3, M: 1e6, G: 1e9 };
    const value = (given) => {
      const said = String(given ?? "").trim().replace(/meg/i, "M").match(/^([+-]?\d+)(?:[.,](\d+))?\s*([pnuµμmrRΩkKMG]?)(\d*)/);
      if (!said || (said[2] && said[4])) return null;
      return Number((Number(`${said[1]}.${said[2] ?? (said[4] || "0")}`) * SCALE[said[3]]).toPrecision(12));
    };

    return { parts, bom, variants, rename, wiring, tidy_schematic, write, csv, value, read: (path) => (/\.pdf$/i.test(path) ? call("datasheet_read", { file: path }) : call("file_read", { path })), files: (path) => call("file_list", { path }) };
  };
})();
