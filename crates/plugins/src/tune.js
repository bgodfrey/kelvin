"use strict";
(() => {
  const k = globalThis.kelvin;
  const TARGET = "kelvin.board.tune";
  const HINT = 'kelvin.board.tune({nets: ["SDA", "SCL"], within_mm: 0.2, gap_mm: 0.25})';
  const EVERY = 1000000;
  const TRACK = ["id", "net", "layer", "x1", "y1", "x2", "y2", "xm", "ym", "width", "length"];
  const nm = (mm) => Math.round(mm * 1e6);
  const round = (mm) => Math.round(mm * 1e3) / 1e3;
  const last = (net) => net.slice(net.lastIndexOf("/") + 1);

  return ({ bad }) => {
    const fail = (why) => bad(TARGET, why, HINT);

    const touches = (pad, layer) => pad.drill > 0 || layer === (pad.side === "back" ? "B.Cu" : "F.Cu");
    const shortest = (ends, tracks, vias) => {
      const nodes = [];
      const corners = new Map();
      const at = (x, y, layer) => {
        const key = `${Math.round(x * 1e3)},${Math.round(y * 1e3)}`;
        const held = corners.get(key) ?? corners.set(key, []).get(key);
        const same = held.find((one) => nodes[one].layer === layer || nodes[one].layer === "*");
        if (same !== undefined) return same;
        held.push(nodes.length);
        return nodes.push({ x, y, layer, to: [] }) - 1;
      };
      const link = (a, b, length, track) => {
        nodes[a].to.push([b, length, track]);
        nodes[b].to.push([a, length, track]);
      };
      for (const via of vias) at(via.x, via.y, "*");
      const tips = tracks.flatMap((track) => [[track.x1, track.y1, track.layer], [track.x2, track.y2, track.layer]]);
      for (const track of tracks) {
        const [dx, dy] = [track.x2 - track.x1, track.y2 - track.y1];
        const span = Math.hypot(dx, dy);
        const joins = track.xm != null || !span ? [] : tips.flatMap(([x, y, layer]) => {
          const [px, py] = [x - track.x1, y - track.y1];
          const share = (px * dx + py * dy) / (span * span);
          return layer === track.layer && share > 1e-6 && share < 1 - 1e-6 && Math.abs(px * dy - py * dx) / span < 0.001 ? [share] : [];
        }).concat(ends.flatMap((pad) => {
          const [px, py] = [pad.x - track.x1, pad.y - track.y1];
          const share = (px * dx + py * dy) / (span * span);
          return touches(pad, track.layer) && share > 1e-6 && share < 1 - 1e-6 && Math.abs(px * dy - py * dx) / span <= Math.max(pad.w, pad.h) / 2 ? [share] : [];
        })).sort((a, b) => a - b);
        let from = at(track.x1, track.y1, track.layer);
        let done = 0;
        for (const share of [...joins, 1]) {
          const next = share === 1 ? at(track.x2, track.y2, track.layer) : at(track.x1 + share * dx, track.y1 + share * dy, track.layer);
          if (next !== from) link(from, next, track.length * (share - done), track);
          [from, done] = [next, share];
        }
      }
      const inner = nodes.length;
      const [start, goal] = ends.map((pad) => {
        const own = nodes.push({ to: [] }) - 1;
        for (let one = 0; one < inner; one++) {
          const away = Math.hypot(nodes[one].x - pad.x, nodes[one].y - pad.y);
          if (away <= Math.max(pad.w, pad.h) / 2 && (nodes[one].layer === "*" || touches(pad, nodes[one].layer))) link(own, one, away);
        }
        return own;
      });
      const far = nodes.map(() => Infinity);
      const back = [];
      const open = new Set([start]);
      far[start] = 0;
      while (open.size) {
        let near;
        for (const one of open) if (near === undefined || far[one] < far[near]) near = one;
        open.delete(near);
        for (const [next, length, track] of nodes[near].to) {
          if (far[near] + length >= far[next] - 1e-9) continue;
          far[next] = far[near] + length;
          back[next] = [near, track];
          open.add(next);
        }
      }
      if (far[goal] === Infinity) return null;
      const used = new Set();
      for (let one = goal; one !== start; one = back[one][0]) if (back[one][1]) used.add(back[one][1]);
      return { length: far[goal], tracks: [...used] };
    };

    const viasOf = (net) => [...k.find({ kind: "via", fields: ["net", "x", "y"], limit: EVERY })].filter((via) => net === undefined || via.net === net);
    const tracksOf = (net) => [...k.find({ kind: "track", net, fields: TRACK, limit: EVERY })].filter((track) => track.net === net);
    const route = (pads) => {
      const path = shortest(pads, tracksOf(pads[0].net), viasOf(pads[0].net));
      if (!path) return "no track joins the two pads";
      const layers = path.tracks.map((track) => track.layer).reverse();
      return { length_mm: round(path.length), vias: layers.filter((layer, at) => at && layer !== layers[at - 1]).length, layers: [...new Set(layers)] };
    };

    const partnerOf = (net, among) => {
      const swaps = [[/\+$/, "-"], [/P$/, "N"], [/p$/, "n"], [/\+([^+]*)$/, "-$1"], [/_P_/, "_N_"]];
      for (const [plus, minus] of swaps) {
        const other = plus.test(net) ? net.replace(plus, minus) : undefined;
        if (other && among.includes(other)) return other;
      }
      return undefined;
    };

    const tune = (options) => {
      const { nets, within_mm = 0.1, target_mm, between, gap_mm, dry_run = false, ...rest } = options ?? {};
      if (Object.keys(rest).length) throw fail(`${Object.keys(rest)[0]} is not an option; the options are nets, within_mm, target_mm, between, gap_mm, dry_run`);
      if (!Array.isArray(nets) || !nets.length) throw fail("nets is the list of nets to match");
      for (const [name, value] of Object.entries({ within_mm, target_mm, gap_mm })) if (value !== undefined && !(value > 0)) throw fail(`${name} is ${JSON.stringify(value)}; expected mm above 0`);
      if (between !== undefined && !(Array.isArray(between) && between.length === 2)) throw fail('between names the two ends of each net, such as ["U1", "J2"] or ["U1.3", "J2.1"]');
      const known = k.nets().map((row) => row.name);
      const names = nets.map((name) => {
        const close = known.includes(name) ? [name] : known.filter((net) => last(net) === name);
        if (close.length !== 1) throw fail(close.length ? `${name} is ${close.join(" and ")}` : `the board has no net ${name}`);
        return close[0];
      });
      const busy = new Set();
      const vias = viasOf();
      const ends = new Map(names.map((net) => {
        const on = [...k.find({ kind: "pad", net, fields: ["ref", "pad", "net", "x", "y", "w", "h", "drill", "side"], limit: EVERY })].filter((pad) => pad.net === net);
        const listed = on.map((pad) => `${pad.ref}.${pad.number}`);
        if (between) {
          const picked = between.map((end) => [].concat(end).map((one) => on[listed.indexOf(one)] ?? on.find((pad) => pad.ref === one)).find(Boolean));
          if (picked.includes(undefined)) throw fail(`${net} has the pads ${listed.join(", ")}, and between names others`);
          return [net, picked];
        }
        if (on.length < 2 || on.length > 12) throw fail(`${net} has the pads ${listed.join(", ")}; between: ["REF", "REF"] says which two ends to measure`);
        if (on.length === 2) return [net, on];
        busy.add(net);
        const tracks = tracksOf(net);
        const routes = on.flatMap((one, at) => on.slice(at + 1).map((other) => ({ picked: [one, other], length: shortest([one, other], tracks, vias.filter((via) => via.net === net))?.length ?? -1 })));
        return [net, routes.sort((a, b) => b.length - a.length)[0].picked];
      }));
      const measure = (net, tracks = tracksOf(net)) => shortest(
        ends.get(net),
        tracks,
        vias.filter((via) => via.net === net),
      );
      const now = new Map(names.map((net) => [net, measure(net)]));
      const open = names.filter((net) => !now.get(net));
      if (open.length) throw fail(`no track joins the two pads of ${open.join(", ")}; route ${open.length === 1 ? "it" : "them"} first`);
      const before = new Map(names.map((net) => [net, now.get(net).length]));
      const goal = target_mm ?? Math.max(...before.values());
      const close = within_mm / 4;
      const mean = (group, read) => group.reduce((sum, net) => sum + read(net).length, 0) / group.length;

      const lengthen = (group, mode) => {
        const spent = new Set();
        for (let turn = 0; turn < 8 && goal - mean(group, (net) => now.get(net)) > close; turn++) {
          const present = mean(group, (net) => now.get(net));
          const straight = now.get(group[0]).tracks.filter((track) => track.xm == null && track.length > 4 * track.width && !spent.has(track.id)).sort((a, b) => b.length - a.length).slice(0, 5);
          let best;
          const tries = straight.flatMap((track) => [1, 2, 4].flatMap((height) => [1, -1].map((side) => ({ track, height: height * side }))));
          for (const { track, height } of tries) {
            const [ux, uy] = [(track.x2 - track.x1) / track.length, (track.y2 - track.y1) / track.length];
            const gap = gap_mm ?? 2 * track.width;
            const inset = track.length > 6 * (gap + track.width) ? gap + track.width : 0;
            const place = (aim) => {
              k.apply("board.place_tuning_pattern", {
                track: track.id, mode, at: [nm(track.x1 + ux * inset), nm(track.y1 + uy * inset)], to: [nm(track.x2 - ux * inset - uy * height), nm(track.y2 - uy * inset + ux * height)],
                spacing: nm(gap + track.width), min_amplitude: nm(0.1), max_amplitude: nm(Math.abs(height)), single_sided: true, override_custom_rules: true, target_length: nm(aim),
              });
              return new Map(group.map((net) => [net, measure(net)]));
            };
            const peek = (aim) => {
              let found;
              k.attempt(() => {
                found = place(aim);
                return false;
              });
              return found && [...found.values()].every(Boolean) ? { aim, miss: Math.abs(goal - mean(group, (net) => found.get(net))), length: mean(group, (net) => found.get(net)) } : undefined;
            };
            let got = peek(goal);
            if (got && got.miss > close && got.miss < 2) {
              const again = peek(goal + goal - got.length);
              if (again?.miss < got.miss) got = again;
            }
            if (got && got.length > present + 0.01 && (!best || got.miss < best.miss - 0.001)) best = { ...got, place, id: track.id };
            if (best?.miss <= close) break;
          }
          if (!best) return;
          spent.add(best.id);
          for (const [net, path] of best.place(best.aim)) now.set(net, path);
        }
      };

      if (!dry_run) {
        const paired = new Set();
        for (const net of names) {
          const other = partnerOf(net, names);
          if (!other) continue;
          paired.add(net).add(other);
          lengthen([net, other], "diff_pair");
        }
        for (const net of names) lengthen([net], paired.has(net) ? "diff_pair_skew" : "single");
      }
      const off = names.filter((net) => Math.abs(goal - now.get(net).length) > within_mm);
      const lengths = Object.fromEntries(names.map((net) => [net, dry_run || round(before.get(net)) === round(now.get(net).length) ? round(before.get(net)) : [round(before.get(net)), round(now.get(net).length)]]));
      const folded = names.filter((net) => now.get(net).length > before.get(net) + 0.001);
      return { target_mm: round(goal), lengths_mm: lengths, ...(folded.length ? { fold_gap_mm: round(gap_mm ?? 2 * Math.min(...folded.flatMap((net) => now.get(net).tracks.map((track) => track.width)))) } : {}), ...(names.some((net) => busy.has(net)) && !between ? { measured: Object.fromEntries([...ends].map(([net, pads]) => [net, pads.map((pad) => `${pad.ref}.${pad.number}`).join(" to ")])) } : {}), ...(off.length && !dry_run ? { not_matched: off, why: "no straight stretch has room for more folds; move parts or tracks apart, or allow a smaller gap_mm" } : {}) };
    };
    return { tune, route };
  };
})();
