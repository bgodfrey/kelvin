"use strict";
(() => {
  const k = globalThis.kelvin;
  const HINT = 'kelvin.sim.schematic("amp.cir") or kelvin.sim.schematic("title\\nV1 in 0 DC 5\\nR1 in out 1k\\n...")';
  const ANALYSIS = /^\.(ac|dc|tran|op|noise|tf|sens|pz|disto|four|sp)\b/i;
  const NODES = { R: 2, C: 2, L: 2, D: 2, V: 2, I: 2, B: 2, F: 2, H: 2, E: 4, G: 4, S: 4, T: 4, Q: 3, J: 3, Z: 3, M: 4 };
  const SOURCES = { SIN: "SIN", PULSE: "PULSE", EXP: "EXP", PWL: "PWL" };
  const PARAMS = { SIN: ["dc", "ampl", "f", "td", "theta", "phase"], PULSE: ["y1", "y2", "td", "tr", "tf", "tw", "per"] };

  return ({ bad }) => {
    const joined = (text) => {
      const lines = [];
      for (const raw of text.split(/\r?\n/).slice(1)) {
        const line = raw.replace(/\s+[;$]\s.*$|;.*$/, "").trim();
        if (!line || line.startsWith("*")) continue;
        if (line.startsWith("+") && lines.length) lines[lines.length - 1] += ` ${line.slice(1).trim()}`;
        else lines.push(line);
      }
      return lines;
    };
    const words = (line) => line.replace(/\s*=\s*/g, "=").match(/\{[^}]*\}|'[^']*'|"[^"]*"|[^\s(){}'"]*\([^)]*\)|[^\s]+/g) ?? [];
    const raw = (type, model, pins) => ({ "Sim.Device": "SPICE", "Sim.Type": "", "Sim.Params": `type="${type}" model="${model.replace(/"/g, '\\"')}" lib=""`, "Sim.Pins": pins });

    const element = (line, types) => {
      const [name, ...rest] = words(line);
      const type = name[0].toUpperCase();
      if (type === "X") {
        const at = rest.findIndex((word) => word.includes("=") || /^params:/i.test(word));
        const nodes = rest.slice(0, (at < 0 ? rest.length : at) - 1);
        const model = rest.slice(nodes.length).join(" ");
        const pins = nodes.map((_, index) => index + 1);
        return { symbol: `Connector_Generic:Conn_01x${String(nodes.length).padStart(2, "0")}`, value: rest[nodes.length], nodes, pins, fields: raw("X", model, pins.map((pin) => `${pin}=${pin}`).join(" ")) };
      }
      const count = type === "Q" && rest.length > 4 && types.has(rest[4]?.toLowerCase()) ? 4 : NODES[type];
      if (!count || rest.length < count) return undefined;
      const nodes = rest.slice(0, count), tail = rest.slice(count), model = tail.join(" ");
      const order = type === "D" ? [2, 1] : nodes.map((_, index) => index + 1);
      const made = (symbol, fields, value = model) => ({ symbol, value, nodes, pins: order, ...(fields ? { fields } : {}) });
      const plain = (symbol) => made(symbol, raw(type, model, order.map((pin, index) => `${pin}=${index + 1}`).join(" ")));
      const kind = types.get(tail[0]?.toLowerCase()) ?? "";
      const opposite = /^P/i.test(kind);
      if (/[RCL]/.test(type)) return tail.length === 1 && !/[{'"]/.test(model) ? made(`Device:${type}`) : plain(`Device:${type}`);
      if (type === "D") return plain("Device:D");
      if (type === "Q") return plain(`Simulation_SPICE:${opposite ? "PNP" : "NPN"}${count === 4 ? "_Substrate" : ""}`);
      if (type === "J" || type === "Z") return plain(`Simulation_SPICE:${opposite ? "PJFET" : "NJFET"}`);
      if (type === "M") return plain(`Simulation_SPICE:${opposite ? "PMOS" : "NMOS"}_Substrate`);
      if (type === "E" || type === "G") return plain(`Simulation_SPICE:${type}SOURCE`);
      if (type === "S") return plain("Simulation_SPICE:SWITCH");
      if (type === "T") return plain("Simulation_SPICE:TLINE");
      if (!/[VI]/.test(type)) return plain("Simulation_SPICE:BSOURCE");
      const [, wave, given] = model.match(/\b(SIN|PULSE|EXP|PWL)\s*\(([^)]*)\)/i) ?? [];
      const shape = wave?.toUpperCase();
      const symbol = `Simulation_SPICE:${type}${SOURCES[shape] ?? "DC"}`;
      const numbers = given?.trim().split(/[\s,]+/) ?? [];
      const other = (wave ? model.replace(/\b(SIN|PULSE|EXP|PWL)\s*\([^)]*\)/i, " ") : model).trim();
      const [, , dc, , ac] = other.match(/^((?:DC\s+)?([^\sA-Z]\S*))?\s*(AC\s+(\S+))?$/i) ?? [];
      const known = /^((DC\s+)?[-+.\d]\S*)?\s*(AC\s+\S+)?$/i.test(other);
      if (known && !wave && dc !== undefined && ac === undefined) return made(symbol, { "Sim.Device": type, "Sim.Type": "DC", "Sim.Params": `dc=${dc}`, "Sim.Pins": "1=+ 2=-" }, dc);
      const zero = dc === undefined || Number(dc) === Number(numbers[0]);
      if (known && PARAMS[shape] && numbers.length <= PARAMS[shape].length && (shape === "SIN" ? zero : dc === undefined && ac === undefined)) {
        return made(symbol, { "Sim.Device": type, "Sim.Type": shape, "Sim.Params": [...numbers.map((value, index) => `${PARAMS[shape][index]}=${value}`), ...(ac === undefined ? [] : [`ac=${ac}`])].join(" "), "Sim.Pins": "1=+ 2=-" });
      }
      return plain(symbol);
    };

    return (given) => {
      const text = typeof given === "string" ? (/\n/.test(given) ? given : k.read(given)) : undefined;
      if (!text) throw bad("kelvin.sim.schematic", "give a SPICE file of the project or its text; the first line is the title", HINT);
      const lines = joined(text);
      const types = new Map(lines.map((line) => line.match(/^\.model\s+(\S+)\s+([A-Za-z]+)/i)).filter(Boolean).map(([, name, kind]) => [name.toLowerCase(), kind]));
      const texts = [], models = [], elements = [], left = [];
      let inside;
      for (const line of lines) {
        if (inside) {
          (inside.kept ?? left).push(line);
          if (inside.ends.test(line)) {
            if (inside.kept) models.push(inside.kept.join("\n"));
            inside = undefined;
          }
        } else if (/^\.subckt\b/i.test(line)) inside = { ends: /^\.ends\b/i, kept: [line] };
        else if (/^\.control\b/i.test(line)) left.push(line), inside = { ends: /^\.endc\b/i };
        else if (/^\.end\b/i.test(line) || /^\.title\b/i.test(line)) continue;
        else if (ANALYSIS.test(line)) texts.push(line);
        else if (line.startsWith(".") || /^K/i.test(line)) models.push(line);
        else {
          const made = element(line, types);
          if (made) elements.push({ name: words(line)[0], ...made });
          else left.push(line);
        }
      }
      if (!elements.length) throw bad("kelvin.sim.schematic", "the text has no circuit elements after its title line", HINT);
      const used = new Set(elements.map(({ name }) => name.toUpperCase()));
      const renamed = {};
      for (const one of elements) {
        one.ref = one.name;
        if (/^[A-Za-z][A-Za-z0-9_]*\d$/.test(one.name)) continue;
        const stem = one.name.replace(/[^A-Za-z0-9_]/g, "_").replace(/\d+$/, "");
        let index = 1;
        while (used.has(`${stem}${index}`.toUpperCase())) index++;
        used.add(`${stem}${index}`.toUpperCase());
        renamed[one.name] = one.ref = `${stem}${index}`;
      }
      const follow = (line) => Object.entries(renamed).reduce((out, [name, ref]) => out.replace(new RegExp(`(^|[\\s(,])${name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}(?=$|[\\s),])`, "gi"), `$1${ref}`), line);
      const ground = (node) => (/^(0|gnd)$/i.test(node) ? "GND" : node);
      const nets = {};
      for (const { ref, nodes, pins } of elements) nodes.forEach((node, index) => (nets[ground(node)] ??= []).push(`${ref}.${pins[index]}`));
      const parts = Object.fromEntries(elements.map(({ ref, symbol, value }) => [ref, { symbol, value: follow(value ?? "") }]));
      const built = k.build({ parts, nets });
      const fields = Object.fromEntries(elements.filter((one) => one.fields).map(({ ref, fields }) => [ref, { fields: { ...fields, "Sim.Params": follow(fields["Sim.Params"]) } }]));
      if (Object.keys(fields).length) k.patch(fields);
      const rows = [...k.find({ kind: "pin", ref: elements.map(({ ref }) => ref), fields: ["x", "y"], limit: 1000000 })];
      const at = [Math.min(...rows.map((row) => row.x)), Math.max(...rows.map((row) => row.y)) + 20];
      const document = k.documents().find((one) => one.kind === "schematic")?.document;
      const directives = [...models, ...texts].map(follow);
      let down = 0;
      if (directives.length) k.apply(directives.map((line) => {
        const call = { command: "text.add", args: { document, text: line, at: [k.mm(at[0]), k.mm(at[1] + down)], h_justify: "left", v_justify: "top" } };
        down += 2.54 * (line.split("\n").length + 0.5);
        return call;
      }));
      return { parts: elements.length, nets: Object.keys(nets), directives, ...(Object.keys(renamed).length ? { renamed } : {}), ...(left.length ? { left_out: left } : {}), ...(built?.warnings?.length ? { warnings: built.warnings } : {}) };
    };
  };
})();
