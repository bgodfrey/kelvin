"use strict";
(() => {
  const k = globalThis.kelvin;
  const CLASS_MM = [["clearance", "clearance_mm"], ["track_width", "track_mm"], ["via_diameter", "via_mm"], ["via_drill", "via_drill_mm"], ["diff_pair_width", "diff_width_mm"], ["diff_pair_gap", "diff_gap_mm"]];
  const UNSET = [null, "", "rgba(0, 0, 0, 0.000)", "Not specified"];
  const RULE_NAMES = { min_track_mm: "min_track_width", min_annular_mm: "min_via_annular_width", min_copper_edge_mm: "min_copper_edge_clearance", min_via_drill_mm: "min_through_hole_diameter" };
  const INLINE_REPLY = 512;
  const caseless = (name) => (typeof name === "string" ? name.trim().toLowerCase() : name);
  const isObject = (value) => typeof value === "object" && value !== null && !Array.isArray(value);
  const refuse = (cause, hint) => new KelvinError({ error: "bad arguments", target: "kelvin.setup", cause, hint, reason: "bad_argument", operation: "kelvin.setup", effects: { memory: "unchanged", disk: "unchanged", exports: "none" }, next: 'kelvin.help("kelvin.setup")' });
  const object = (value, what) => {
    if (!isObject(value)) throw refuse(`${what} is not an object`, 'kelvin.setup({title_block: {title: "Amplifier"}})');
    return value;
  };
  const given = (value) => Object.fromEntries(Object.entries(value).filter(([, one]) => one !== undefined));
  const filled = (value) => Object.fromEntries(Object.entries(value).filter(([, one]) => !UNSET.includes(one)));
  const read = (page) => k.query("setup", { page });

  const sublayer = (type, { epsilon_r, loss_tangent, locked, thickness, ...rest }) => ({
    ...filled(rest),
    ...(thickness ? { thickness } : {}),
    ...(locked ? { locked } : {}),
    ...(type === "dielectric" || type === "soldermask" ? { epsilon_r, loss_tangent } : {}),
  });
  const stackupItem = (item) => {
    const sublayers = item.sublayers.map((one) => sublayer(item.type, one));
    return {
      ...(item.layer ? { layer: item.layer } : { dielectric_id: item.dielectric_id }),
      type_name: item.type_name,
      ...(sublayers.some((one) => Object.keys(one).length) ? { sublayers } : {}),
    };
  };

  const show = {
    constraints: page => page,
    board_layers: ({layers}) => ({enable: layers.filter(row => row.enabled).map(row => row.id)}),
    title_block: filled,
    board_stackup: ({ copper_layers, impedance_controlled, items }) => ({ copper_layers, impedance_controlled, items: items.filter((item) => item.enabled).map(stackupItem) }),
    net_classes: ({ classes, patterns }) => ({ classes: classes.map(filled), patterns }),
    text_variables: ({ variables }) => variables,
  };
  const snapshot = (pages) => {
    const out = {};
    for (const name of pages) {
      const page = read(name);
      if (!Object.hasOwn(show, name)) out[name] = page;
      else if (!page.board_only && !(page.items && page.items.length === 0)) out[name] = show[name](page);
    }
    return out;
  };

  const onBoard = () => {
    const block = read("title_block");
    if (block.board_only) throw refuse("the design has no board", "open a design with a board; kelvin.summary() shows what is open");
    return block;
  };

  const compactStackup = (patch) => {
    const { copper_mm, dielectric_mm, copper_layers, impedance_controlled, ...other } = patch;
    const bad = (cause) => refuse(cause, "board_stackup: {copper_mm: [0.035, 0.035], dielectric_mm: [1.51]} lists front to back, one dielectric fewer than the even number (2 to 32) of copper layers");
    const stray = Object.keys(given(other));
    if (stray.length) throw bad(`copper_mm and dielectric_mm do not mix with ${stray.join(", ")}`);
    const thicknesses = (list) => Array.isArray(list) && Array.from(list).every((mm) => typeof mm === "number" && Math.round(mm * 1e6) > 0);
    if (!thicknesses(copper_mm) || !thicknesses(dielectric_mm)) throw bad("copper_mm and dielectric_mm are both lists of thicknesses above 0, in millimetres");
    const count = copper_mm.length;
    if (count < 2 || count > 32 || count % 2 || dielectric_mm.length !== count - 1) throw bad(`${count} copper and ${dielectric_mm.length} dielectric thicknesses do not make a stackup`);
    if (copper_layers !== undefined && copper_layers !== count) throw bad(`copper_layers is ${copper_layers}, but copper_mm has ${count} values`);
    const rows = read("board_stackup").items;
    const items = copper_mm.map((mm, at) => ({ layer: at === 0 ? "F.Cu" : at === count - 1 ? "B.Cu" : `In${at}.Cu`, sublayers: [{ thickness_mm: mm }] }));
    dielectric_mm.forEach((mm, at) => {
      const id = at + 1;
      const { sublayers } = rows.find((row) => row.dielectric_id === id);
      if (sublayers.length === 1) items.push({ dielectric_id: id, sublayers: [{ thickness_mm: mm }] });
      else if (sublayers.reduce((sum, one) => sum + one.thickness, 0) !== Math.round(mm * 1e6)) {
        throw refuse(`dielectric ${id} has ${sublayers.length} sublayers, so one thickness cannot replace them`, `give each sublayer: board_stackup: {items: [{dielectric_id: ${id}, sublayers: [{thickness_mm: 0.1}, {thickness_mm: 0.1}]}]}`);
      }
    });
    return { copper_layers: count, impedance_controlled, items };
  };

  const patches = {
    constraints: patch => ["constraints.set", patch],
    board_layers: (patch) => {
      onBoard();
      const {enable} = patch;
      const available = new Set(read("board_layers").layers.map(row => row.id));
      if (Object.keys(patch).some(key => key !== "enable") || !Array.isArray(enable)
          || !enable.length || !Array.from(enable).every(id => available.has(id))) {
        throw refuse("board_layers.enable needs a list of standard layer IDs", "Use IDs from " + [...available].join(", ") + ". Change copper count through board_stackup.");
      }
      return ["board_layers.set", {layers: [...new Set(enable)].map(id => ({id, enabled:true}))}];
    },
    title_block: (patch) => {
      const fields = Object.keys(onBoard());
      const block = {};
      for (const [name, value] of Object.entries(given(patch))) {
        if (!fields.includes(name)) {
          const near = fields.filter((field) => field.startsWith(name) || name.startsWith(field));
          throw refuse(`title_block has no field ${name}${near.length === 1 ? ` (did you mean ${near[0]}?)` : ""}; it takes ${fields.join(", ")}`, 'kelvin.setup({title_block: {revision: "B"}})');
        }
        block[name] = value ?? "";
      }
      return ["board.set_title_block", block];
    },
    board_stackup: (patch) => {
      onBoard();
      if (patch.preset !== undefined) {
        const { preset, impedance_controlled, ...other } = patch;
        const mixed = Object.keys(given(other));
        if (mixed.length) throw refuse(`preset does not mix with ${mixed.join(", ")}`, 'board_stackup: {preset: "jlcpcb-4-7628"} takes an optional impedance_controlled; change single values in a second call');
        return ["board_stackup.apply_preset", given({ preset, impedance_controlled })];
      }
      const compact = patch.copper_mm !== undefined || patch.dielectric_mm !== undefined;
      return ["board_stackup.set", compact ? compactStackup(patch) : patch];
    },
    net_classes: (patch) => {
      const { classes: listed = [], patterns: asked, replace = false, ...other } = patch;
      const keep = replace === true && (asked === undefined || asked === "keep");
      const patterns = keep || asked === undefined ? [] : asked;
      if (Object.keys(other).length || !Array.isArray(listed) || (!keep && !Array.isArray(patterns)) || typeof replace !== "boolean") {
        throw refuse("net_classes takes classes and patterns lists and an optional replace boolean", 'kelvin.setup({net_classes: {classes: [{name: "Power", track_mm: 0.5}]}})');
      }
      const classes = replace && !listed.some((entry) => entry?.name === "Default") ? [...listed, {name: "Default"}] : listed;
      const page = read("net_classes");
      const rows = replace ? [] : page.classes;
      const changed = new Set();
      for (const entry of classes) {
        const change = given(object(entry, "a net class"));
        let row = rows.find((one) => one.name === change.name);
        if (changed.has(caseless(change.name))) throw refuse(`duplicate class ${change.name}`, "list each class once; names are compared without case");
        changed.add(caseless(change.name));
        if (!row) {
          const old = page.classes.find((one) => one.name === change.name) ?? page.classes.find((one) => caseless(one.name) === caseless(change.name));
          if (!replace && old && old.name !== change.name) {
            throw refuse(`the net class ${JSON.stringify(old.name)} exists, and ${JSON.stringify(change.name)} differs from it only in case`, `use the name ${JSON.stringify(old.name)} to change it. To replace the entire list, set net_classes.replace:true: Default and the patterns stay unless you list them. See guide:settings.`);
          }
          rows.push((row = old ?? {}));
        }
        for (const [nm, mm] of CLASS_MM) if (mm in change || `${nm}_mm` in change) delete row[nm];
        Object.assign(row, change);
      }
      if (keep) {
        const names = new Map(rows.map(row => [caseless(row.name), row.name]));
        const assignments = page.patterns.map(({pattern, netclass}) => {
          const name = names.get(caseless(netclass));
          if (!name) throw refuse(`pattern ${JSON.stringify(pattern)} needs the removed class ${JSON.stringify(netclass)}`, "Keep the class or supply a complete patterns list with its new assignment.");
          return {pattern, netclass: name};
        });
        return ["net_classes.set", {preserve: false, classes: rows, patterns: assignments}];
      }
      const listedPatterns = patterns.map((entry) => given(object(entry, "a pattern")));
      const unknown = listedPatterns.flatMap((one) => Object.keys(one)).find((key) => key !== "pattern" && key !== "netclass");
      if (unknown !== undefined) throw refuse(`a pattern takes pattern and netclass, not ${unknown}`, 'net_classes: {patterns: [{pattern: "+5V", netclass: "Power"}]}');
      const dropped = new Set(listedPatterns.filter((one) => one.netclass === null).map((one) => one.pattern));
      const wanted = listedPatterns.filter((one) => one.netclass !== null);
      const names = rows.map((row) => row.name);
      const stray = wanted.find((one) => !names.includes(one.netclass));
      if (stray) throw refuse(`no net class is named ${JSON.stringify(stray.netclass) ?? "(netclass is missing)"}`, `the classes are ${names.join(", ")}`);
      const same = (a, b) => a.pattern === b.pattern && a.netclass === b.netclass;
      const kept = replace ? [] : page.patterns.filter((old) => !dropped.has(old.pattern)).filter((old) => !wanted.some((one) => one.pattern === old.pattern) || wanted.some((one) => same(one, old)));
      const added = wanted.filter((one) => !kept.some((old) => same(old, one)));
      return ["net_classes.set", { preserve: !replace, classes: rows, patterns: [...kept, ...added] }];
    },
    text_variables: (patch) => {
      if (typeof patch.replace === "boolean") {
        const { replace, variables, ...other } = patch;
        if (Object.keys(other).length || !isObject(variables)) throw refuse("replace needs a variables map", 'text_variables: {replace: true, variables: {REV: "B"}}');
        if (replace) return ["text_variables.set", { variables: given(variables) }];
        patch = variables;
      }
      const changes = Object.keys(patch).length === 1 && isObject(patch.variables) ? patch.variables : patch;
      const variables = Object.assign(Object.create(null), read("text_variables").variables);
      for (const [name, value] of Object.entries(given(changes))) {
        if (value === null) delete variables[name];
        else variables[name] = value;
      }
      return ["text_variables.set", { variables }];
    },
  };

  const classGap = (row) => (row.diff_gap_mm != null ? Math.round(row.diff_gap_mm * 1e6) : row.diff_pair_gap);

  const impedance = (list, changes) => {
    onBoard();
    const hint = 'kelvin.setup({impedance_targets: [{netclass: "USB", ohms: 90, type: "differential"}]})';
    if (!Array.isArray(list)) throw refuse("impedance_targets is not a list", hint);
    const targets = list.map((entry) => given(object(entry, "an impedance target")));
    const profiles = read("tuning_profiles").profiles;
    for (const target of targets) {
      const { netclass, ohms, type = "single" } = target;
      const differential = type === "differential";
      const profile = `${ohms} ohm${differential ? " differential" : ""}`;
      const widths = differential ? ["diff_pair_width", "diff_width_mm"] : ["track_width", "track_mm"];
      for (const change of changes.filter((one) => one.name === netclass)) {
        const clash = (netclass !== "Default" && widths.some((key) => change[key] != null))
          || (change.tuning_profile && change.tuning_profile !== profile)
          || (target.gap !== undefined && classGap(change) != null && classGap(change) !== target.gap);
        if (clash) throw refuse(`the net class ${netclass} of this patch conflicts with its impedance target`, "leave the width, gap and tuning_profile of the class to the target, or leave the target out");
      }
      const old = profiles.find((one) => one.name === profile);
      if (!old) continue;
      if (old.enable_time_domain_tuning || old.via_prop_delay || old.via_overrides.length) {
        throw refuse(`profile ${profile} holds via delays or time domain tuning, which need review`, 'check the existing profile with kelvin.query("setup",{page:"tuning_profiles"}) before changing it');
      }
    }
    return { command: "board_stackup.impedance_targets", args: { targets } };
  };

  const synthesis = ({ planes, planes_without_zone, pours_on_signal_layers, targets }) => {
    const warnings = [];
    if (planes_without_zone.length) warnings.push(`no zone is poured on ${planes_without_zone.join(", ")} yet; the widths assume a plane there`);
    if (pours_on_signal_layers.length) warnings.push(`the pours on ${pours_on_signal_layers.join(", ")} are references of the layers next to them`);
    const rows = targets.map(({ netclass, profile, layers, skipped, kept_own_width_mm }) => {
      if (kept_own_width_mm !== null) warnings.push(`${netclass} keeps its own width ${kept_own_width_mm} mm, so ${profile} was not bound to it`);
      for (const { layer, reason } of skipped) warnings.push(`${netclass} ${layer}: ${reason}`);
      const gap = layers[0].diff_pair_gap;
      return {
        netclass,
        profile,
        widths_mm: Object.fromEntries(layers.map((row) => [row.signal_layer, row.width / 1e6])),
        ...(gap ? { gap_mm: gap / 1e6 } : {}),
        ...(kept_own_width_mm === null ? {} : { kept_own_width_mm }),
      };
    });
    return { planes, targets: rows, warnings };
  };

  const STACKUP_KEYS = ["copper_layers", "copper_mm", "dielectric_mm", "impedance_controlled"];
  const setup = (asked) => {
    const loose = asked !== null && typeof asked === "object" && !Array.isArray(asked) ? STACKUP_KEYS.filter((key) => Object.hasOwn(asked, key)) : [];
    const patch = !loose.length ? asked : {
      ...Object.fromEntries(Object.entries(asked).filter(([key]) => !loose.includes(key))),
      board_stackup: { ...asked.board_stackup, ...Object.fromEntries(loose.map((key) => [key, asked[key]])) },
    };
    if (patch === undefined) return snapshot(Object.keys(show));
    if (typeof patch === "string" || Array.isArray(patch)) {
      const readPages = new Set(typeof patch === "string" ? [patch] : patch);
      if (!readPages.size || [...readPages].some(name => typeof name !== "string" || !Object.hasOwn(show, name))) {
        const {pages} = k.query("setup", {});
        const unknown = [...readPages].filter(name => !pages.includes(name));
        if (!readPages.size || unknown.length) {
          throw refuse(unknown.length ? "Unknown setup pages " + JSON.stringify(unknown.slice(0, 5)).slice(0, 160) : "Expected a page or list of pages to read", "Choose from " + pages.join(", "));
        }
      }
      return snapshot(readPages);
    }
    const pages = Object.keys(given(object(patch, "the patch")));
    const known = [...Object.keys(patches), "impedance_targets"];
    const stray = pages.find((name) => !known.includes(name));
    if (stray !== undefined) {
      if (k.query("setup", {}).pages.includes(stray)) {
        const op = k.commands(stray).find(row => row.name === stray + ".set" && row.kind === "command");
        const help = op ? `kelvin.help("${op.name}")` : `kelvin.commands("${stray}")`;
        throw refuse(`${stray} is read-only in kelvin.setup`, `Read with kelvin.setup("${stray}"). For edits use ${help}.`);
      }
      throw refuse(`${stray} is not a page of kelvin.setup`, "Editable pages and options include " + known.join(", "));
    }
    JSON.stringify(patch, (key, value) => {
      if (typeof value === "number" && !Number.isFinite(value)) throw refuse(`${key} is ${value}`, "pass a finite number, or leave the key out");
      return value;
    });
    const edited = pages.filter((name) => name !== "impedance_targets");
    const calls = edited.map((name) => {
      const [command, args] = patches[name](object(patch[name], name));
      return { command, args };
    });
    const targets = patch.impedance_targets;
    if (targets !== undefined) calls.push(impedance(targets, patch.net_classes?.classes ?? []));
    const applied = calls.length ? k.apply(calls) : undefined;
    const out = snapshot(edited);
    if (targets !== undefined) out.impedance_report = synthesis(applied.output.at(-1));
    return out;
  };

  const brief = (patch) => {
    const result = setup(patch);
    if (!patch.constraints && JSON.stringify(result).length <= INLINE_REPLY) return result;
    const {board_stackup: stack, impedance_report} = result;
    const summary = {pages: Object.keys(patch), copper_layers: stack?.copper_layers, impedance_report};
    if (stack) {
      const mm = row => row.sublayers.reduce((sum, part) => sum + part.thickness, 0) / 1e6;
      const copper = stack.items.filter(row => row.layer?.endsWith(".Cu"));
      const dielectric = stack.items.filter(row => row.dielectric_id);
      const layers = [...copper, ...dielectric];
      if (copper.length === stack.copper_layers && dielectric.length === copper.length - 1
          && layers.every(row => row.sublayers?.length && row.sublayers.every(part => Number.isFinite(part.thickness)))) {
        summary.copper_mm = copper.map(mm);
        summary.dielectric_mm = dielectric.map(mm);
      }
    }
    const classes = [];
    for (const edit of patch.net_classes?.classes ?? []) {
      const saved = result.net_classes.classes.find(row => row.name === edit.name);
      if (!saved) continue;
      const row = {name: saved.name};
      for (const [nm, mm] of CLASS_MM) {
        if (mm in edit || nm in edit) row[mm] = saved[nm] == null ? null : saved[nm] / 1e6;
      }
      if (Object.keys(row).length > 1) classes.push(row);
    }
    if (classes.length) summary.classes = classes;
    if (patch.constraints) {
      summary.constraints = Object.fromEntries(Object.keys(patch.constraints).map((key) => {
        if (!key.endsWith("_mm")) return [key, result.constraints[key]];
        return [key, result.constraints[RULE_NAMES[key] ?? key.slice(0, -3)] / 1e6];
      }));
      const changes = Object.entries(patch.constraints);
      if (summary.pages.length === 1 && changes.length && changes.every(([name, value]) => summary.constraints[name] === value))
        return {constraints: summary.constraints};
    }
    return k.brief(summary, result);
  };
  return { setup, brief };
})();
