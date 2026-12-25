"use strict";
(() => {
  const k = globalThis.kelvin;
  const example = ({n, text, at, items}) => {
    const item = items?.[0];
    const where = at ?? item?.at ?? item?.from;
    const ids = items?.map(i => i.id).filter(Boolean);
    return {n, text, ids: ids?.length ? ids.slice(0, 4) : undefined, ids_more: ids?.length > 4 ? ids.length - 4 : undefined, at_mm: where, box_mm: where ? undefined : item?.box, items: items?.map(i => i.text).filter(Boolean).join(", ") || undefined};
  };

  const order = r => r.severity === "error" ? 0 : r.rule === "net_conflict" ? 1 : r.rule.includes("lib") ? 3 : 2;
  const describe = ({errors, warnings, exclusions, errors_overflowed, warnings_overflowed, ignored_rules, coverage, library_checks, unconnected, parity}) =>
    ({errors, warnings, exclusions, errors_overflowed, warnings_overflowed, ignored_rules: ignored_rules?.length, coverage, library_checks, unconnected: unconnected.length, parity: parity.length});

  const standard = ["drc", "erc", "review"];
  const available = [...standard, "routing"];
  const bytes = value => encodeURIComponent(JSON.stringify(value)).replace(/%../g, ".").length;
  const sharedItems = rows => {
    const items = new Map();
    for (const {rule, violations} of rows) {
      for (const marker of violations) {
        for (const {id, reference, pad, net} of marker.items ?? []) {
          if (!id || id === "00000000-0000-0000-0000-000000000000") continue;
          let row = items.get(id);
          if (!row) items.set(id, row = {id, ref: reference, pad, net, rules: []});
          if (!row.rules.includes(rule)) row.rules.push(rule);
        }
      }
    }
    return [...items.values()].filter(r => r.rules.length > 1).sort((a, b) => b.rules.length - a.rules.length);
  };
  const addEvidence = (brief, details, related, limit) => {
    let remaining = Math.min(880, limit - bytes(brief));
    const offer = (target, key, value) => {
      if (!value || remaining < 30) return false;
      const cost = bytes({[key]:value});
      if (cost > remaining) return false;
      target[key] = value;
      remaining -= cost;
      return true;
    };
    offer(brief, "ignored_rules", details.ignored_rules);
    if (brief.board) offer(brief.board, "refs", details.summary.board.refs);
    const drc = details.drc;
    if (!drc) return;
    const extra = drc.parity.filter(row => !brief.drc.rules.some(group => group.rule === row.rule && group.text === row.text));
    if (extra.length && offer(brief.drc, "parity_examples", extra.slice(0, 3).map(row => row.text))) drc.parity_examples = brief.drc.parity_examples;
    for (let count = Math.min(4, related.length); count > 0; count--) {
      const links = {related: related.slice(0, count)};
      if (count < related.length) links.related_more = related.length - count;
      if (bytes(links) > remaining) continue;
      Object.assign(brief.drc, links);
      Object.assign(drc, links);
      break;
    }
  };
  const boardLayout = () => {
    const {parts, matches: partCount} = k.find({kind:"part", fields:["ref","value","x","y","side","angle","dnp","footprint","id"], limit:64});
    const {pads, matches: padCount} = k.find({kind:"pad", fields:["ref","pad","net","x","y","type","id"], limit:192});
    const layout = {parts, pads};
    if (parts.length < partCount) layout.parts_more = partCount - parts.length;
    if (pads.length < padCount) layout.pads_more = padCount - pads.length;
    return layout;
  };
  const showLayout = (brief, {parts, pads, parts_more, pads_more}, limit) => {
    const layout = brief.layout;
    const offer = rows => {
      if (bytes({...brief, layout:{...layout, ...rows}}) > limit) return;
      Object.assign(layout, rows);
    };
    const columns = ["ref","value","x","y","side","angle"];
    if (parts.some(p => p.dnp)) columns.push("dnp");
    if (new Set(parts.map(p => p.ref)).size !== parts.length) columns.push("id");
    offer({columns, parts_mm:parts.map(part => columns.map(c => part[c]))});
    if (parts_more || pads_more || columns.includes("id")) return;
    const groups = new Map();
    for (const {name, net} of pads) {
      if (!net) continue;
      if (!groups.has(net)) groups.set(net, [net]);
      groups.get(net).push(name);
    }
    offer({board_nets:[...groups.values()]});
  };
  const fitExamples = (brief, from, limit) => {
    if (bytes(brief) <= limit) return;
    const checks = [brief.drc, brief.erc].filter(check => check?.rules);
    const examples = checks.flatMap(check => check.rules.map((row, i) => ({check, row, i})))
      .filter(({row}) => row.text || row.at_mm || row.items || row.ids);
    examples.sort((a, b) => (a.row.severity === "error") - (b.row.severity === "error") || b.i - a.i);
    const review = brief.review;
    const shortenReview = keep => {
      while (review?.findings?.length > keep && bytes(brief) > limit) {
        review.findings.pop();
        review.next_from = from + review.findings.length;
      }
    };
    shortenReview(2);
    for (const {check, row: {rule, severity, count}, i} of examples) {
      if (bytes(brief) <= limit) return;
      check.rules[i] = {rule, severity, count};
      check.examples_omitted = (check.examples_omitted ?? 0) + 1;
    }
    shortenReview(0);
  };
  return (options = {}, routing, limit) => {
    const {samples: requested = 6, per_rule: markers, layout = false, refill = false, checks = standard, from = 0, rules} = options ?? {};
    if (!options || typeof options !== "object" || Array.isArray(options) || Object.keys(options).some(key => !["samples", "refill", "checks", "per_rule", "from", "rules", "layout"].includes(key))
        || !Number.isSafeInteger(from) || from < 0
        || (markers !== undefined && (!Number.isSafeInteger(markers) || markers < 1))
        || typeof layout !== "boolean" || typeof refill !== "boolean" || !Number.isSafeInteger(requested) || requested < 0) {
      throw new KelvinError({error: "bad arguments", target: "kelvin.inspect", cause: "expected samples and from (nonnegative integers), per_rule (positive integer), refill and layout (booleans) and optional checks", hint: "Return kelvin.inspect({samples:4,refill:true}) directly."});
    }
    if (!Array.isArray(checks) || !checks.length || checks.length > available.length
        || new Set(checks).size !== checks.length || ![...checks].every(name => available.includes(name))
        || (refill && !checks.includes("drc")) || (from && !checks.includes("review"))) {
      throw new KelvinError({error: "bad arguments", target: "kelvin.inspect", cause: "checks must list drc, erc, review or routing without duplicates. Refill requires drc. The from offset requires review.", hint: 'Use kelvin.inspect({checks:["drc"],refill:true}) or omit checks for all three.'});
    }
    if (rules !== undefined && (!Array.isArray(rules) || !rules.length || !rules.every(name => typeof name === "string" && name.trim())
        || !checks.some(key => key === "drc" || key === "erc"))) {
      throw new KelvinError({error:"bad arguments", target:"kelvin.inspect", cause:"rules needs a list of DRC or ERC rule names and the corresponding check", hint:'Use kelvin.inspect({rules:["clearance","track_width"],refill:true}) to focus the summary. Totals still cover all rules.'});
    }
    const wanted = rules && new Set(rules.map(name => name.trim().toLowerCase()));
    const samples = Math.min(requested, 20);
    const per_rule = markers === undefined ? undefined : Math.min(markers, 199);
    const summary = k.summary();
    const {board, schematic, revision, unsaved, load_errors} = summary;
    const brief = {revision, unsaved, load_errors};
    if (samples !== requested || per_rule !== markers) brief.limits = {samples, per_rule};
    if (checks !== standard) brief.checks = checks;
    const details = {summary};
    const remainder = {};
    if (board) {
      const {size_mm, copper, parts, nets, tracks, vias, zones, unrouted} = board;
      brief.board = {size_mm, layers: copper.length, parts, nets, tracks, vias, zones, unrouted};
    }
    if (layout) {
      if (board) {
        const {parts_more, pads_more} = details.layout = boardLayout();
        brief.layout = {parts_more, pads_more, select:["/layout/parts","/layout/pads"]};
      } else {
        brief.layout = details.layout = "no readable board";
      }
    }
    if (checks.includes("routing")) {
      if (board) {
        const {by_net, ...geometry} = details.routing = routing(samples);
        brief.routing = {...geometry, longest: by_net.slice(0, samples)};
      } else {
        brief.routing = "no readable board";
      }
    }
    if (schematic) brief.schematic = {symbols: schematic.symbols, sheets: schematic.sheets.length};
    if (checks.includes("drc") && board) {
      details.drc = k.drc({parity: Boolean(schematic), all_track_errors: true, refill});
      brief.drc = describe(details.drc);
      if (details.drc.zone_fill) {
        const fill = details.zone_fill = details.drc.zone_fill;
        brief.drc.zone_fill = {complete: fill.complete, zones: fill.zones, empty: fill.empty.length, refused: fill.refused.length,
          footprint_zones_as_filled: fill.footprint_zones_as_filled, settings: "live project"};
        if (!fill.complete) brief.drc.zone_fill.warning = "Incomplete refill. Check /zone_fill before drawing conclusions.";
      } else if (board.zones) {
        brief.drc.fill_note = "Existing fills may be stale. Confirm zone violations with kelvin.drc({refill:true}).";
      }
    } else if (checks.includes("drc")) {
      brief.drc = "no readable board";
    }
    if (checks.includes("erc") && schematic) {
      details.erc = k.erc();
      brief.erc = describe(details.erc);
    } else if (checks.includes("erc")) {
      brief.erc = "no readable schematic";
    }
    if (checks.includes("review") && board) {
      const review = k.review({limit:20, from});
      const unchecked = review.rubric.filter(r => r.state === "not checked").map(r => r.area);
      const partial = review.rubric.filter(r => r.not_judged > 0).map(r => [r.area, r.not_judged]);
      const findings = review.findings.slice(0, samples).map(({id, what, at_mm}) => ({id, what, at_mm}));
      brief.review = {unchecked, partial, findings, total: review.total};
      if (from + findings.length < review.total) {
        brief.review.next_from = from + findings.length;
        if (!findings.length) brief.review.read = "Select /review/findings from the snapshot. For a fresh page use kelvin.review({from:" + from + "}).";
      }
      details.review = {unchecked, partial, ...review};
    } else if (checks.includes("review")) {
      brief.review = "no readable board";
    }
    const includeEvidence = samples && !wanted;
    const related = includeEvidence && details.drc?.rules.length > 1 ? sharedItems(details.drc.rules) : [];
    for (const key of ["drc", "erc"]) {
      if (!details[key]) continue;
      if (details[key].ignored_rules) {
        details.ignored_rules ??= {};
        details.ignored_rules[key] = details[key].ignored_rules;
      }
      const groups = Object.create(null);
      for (const {rule, violations} of details[key].rules) {
        groups[rule] = groups[rule] ? groups[rule].concat(violations) : violations;
      }
      groups.rules = details[key].rules.map(({rule, severity, count, violations}) => {
        const row = {rule, severity, count, ...example(violations[0])};
        if (key === "drc") {
          const items = violations.flatMap(v => v.items ?? []);
          for (const [field, list] of [["net", "nets"], ["reference", "refs"]]) {
            const names = [...new Set(items.map(item => item[field]).filter(Boolean))].sort();
            if (names.length) row[list] = names.slice(0, 8);
            if (names.length > 8) row[list + "_omitted"] = names.length - 8;
          }
        }
        return row;
      });
      for (const bucket of ["parity", "unconnected"]) {
        groups[bucket] = details[key][bucket].map(v => ({rule:v.rule, ...example(v)}));
      }
      if (per_rule !== undefined) {
        const omitted = Object.create(null);
        for (const [name, rows] of Object.entries(groups)) {
          if (name === "rules" || rows.length <= per_rule) continue;
          omitted[name] = rows.length - per_rule;
          remainder[key] ??= Object.create(null);
          remainder[key][name] = rows.slice(per_rule);
          groups[name] = rows.slice(0, per_rule);
        }
        if (Object.keys(omitted).length) brief[key].omitted = omitted;
      }
      groups.ignored_rules = details[key].ignored_rules ?? [];
      details[key] = {...brief[key], ...groups};
      const matching = wanted ? groups.rules.filter(row => wanted.has(row.rule)) : groups.rules.slice();
      if (wanted) brief[key].other_groups = groups.rules.length - matching.length;
      brief[key].rules = matching.sort((a, b) => order(a) - order(b)).map((row, index) =>
        index < samples ? row : {rule: row.rule, severity: row.severity, count: row.count});
    }
    const retained = {...brief, ...details};
    if (Object.keys(remainder).length) {
      retained.more = remainder;
      const encoded = JSON.stringify(retained);
      const limit = 1024 * 1024;
      if (encoded.length > limit || (3 * encoded.length > limit && encodeURIComponent(encoded).replace(/%../g, ".").length > limit)) {
        delete retained.more;
      } else {
        brief.more = "Additional markers at /more/<check>/<rule>.";
      }
    }
    fitExamples(brief, from, limit);
    if (includeEvidence) addEvidence(brief, details, related, limit);
    if (layout && board) showLayout(brief, details.layout, limit);
    return k.brief(brief, retained);
  };
})();
