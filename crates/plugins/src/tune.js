"use strict";
(() => {
  const k = globalThis.kelvin;
  const TARGET = "kelvin.board.tune";
  const HINT = 'kelvin.board.tune({nets: ["SDA", "SCL"], within_mm: 0.2, gap_mm: 0.25})';
  const EVERY = 1000000;
  const TRACK = ["id", "net", "locked", "layer", "x1", "y1", "x2", "y2", "xm", "ym", "width", "length"];
  const nm = (mm) => Math.round(mm * 1e6);
  const round = (mm) => Math.round(mm * 1e3) / 1e3;
  const last = (net) => net.slice(net.lastIndexOf("/") + 1);

  return ({ bad, copperState }) => {
    const fail = (why) => bad(TARGET, why, HINT);

    const touches = (pad, layer) => pad.drill > 0 || layer === (pad.side === "back" ? "B.Cu" : "F.Cu");
    const joinOverlaps = (nodes, link) => {
      const mark = (start, group) => {
        const queue = [start];
        for (const i of queue) {
          if (nodes[i].group === group) continue;
          nodes[i].group = group;
          for (const [j] of nodes[i].to) queue.push(j);
        }
      };
      let groups = 0;
      for (const [i, node] of nodes.entries()) if (node.group === undefined) mark(i, groups++);
      if (groups < 2) return;
      const contacts = [];
      for (const [i, p] of nodes.entries()) {
        for (const [j, a] of nodes.entries()) {
          if (a.layer !== p.layer || a.group === p.group) continue;
          for (const [k, length, track] of a.to) {
            if (!track || track.xm != null || j >= k) continue;
            const b = nodes[k], dx = b.x - a.x, dy = b.y - a.y;
            const fraction = Math.max(0, Math.min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy)));
            const gap = Math.hypot(a.x + fraction * dx - p.x, a.y + fraction * dy - p.y);
            if (gap <= p.radius + track.width / 2) contacts.push({ i, j, k, length, track, fraction, gap });
          }
        }
      }
      for (const { i, j, k, length, track, fraction, gap } of contacts.sort((a, b) => a.gap - b.gap)) {
        if (nodes[i].group === nodes[j].group) continue;
        mark(j, nodes[i].group);
        link(i, j, gap + length * fraction, track);
        link(i, k, gap + length * (1 - fraction), track);
        if (--groups === 1) return;
      }
    };
    const shortest = (ends, tracks, vias) => {
      const nodes = [];
      const corners = new Map();
      const at = (x, y, layer, diameter) => {
        const key = `${Math.round(x * 1e3)},${Math.round(y * 1e3)}`;
        const held = corners.get(key) ?? corners.set(key, []).get(key);
        const same = held.find((one) => nodes[one].layer === layer);
        if (same !== undefined) {
          nodes[same].radius = Math.max(nodes[same].radius, diameter / 2);
          return same;
        }
        held.push(nodes.length);
        return nodes.push({ x, y, layer, radius: diameter / 2, to: [] }) - 1;
      };
      const link = (a, b, length, track) => {
        nodes[a].to.push([b, length, track]);
        nodes[b].to.push([a, length, track]);
      };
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
        let from = at(track.x1, track.y1, track.layer, track.width);
        let done = 0;
        for (const share of [...joins, 1]) {
          const next = share === 1 ? at(track.x2, track.y2, track.layer, track.width) : at(track.x1 + share * dx, track.y1 + share * dy, track.layer, track.width);
          if (next !== from) link(from, next, track.length * (share - done), track);
          [from, done] = [next, share];
        }
      }
      const loose = [];
      for (const [i, node] of nodes.entries()) {
        if (node.to.length !== 1) continue;
        const track = node.to[0][2];
        for (const j of loose) {
          const other = nodes[j];
          const tip = other.to[0][2];
          if (node.layer !== other.layer || track === tip) continue;
          const distance = Math.hypot(node.x - other.x, node.y - other.y);
          if (distance <= (track.width + tip.width) / 2) link(i, j, distance);
        }
        loose.push(i);
      }
      for (const via of vias) {
        const layers = via.layers.split(" ");
        const center = at(via.x, via.y, layers[0], via.size);
        for (const layer of layers.slice(1)) link(center, at(via.x, via.y, layer, via.size), 0);
        for (const i of loose) {
          const node = nodes[i];
          const track = node.to[0][2];
          const distance = Math.hypot(node.x - via.x, node.y - via.y);
          if (distance > 0 && distance <= (via.size + track.width) / 2 && layers.includes(node.layer)) link(center, i, distance);
        }
      }
      joinOverlaps(nodes, link);
      const inner = nodes.length;
      const [start, goal] = ends.map((pad) => {
        const own = nodes.push({ to: [] }) - 1;
        for (let one = 0; one < inner; one++) {
          const away = Math.hypot(nodes[one].x - pad.x, nodes[one].y - pad.y);
          if (away <= Math.max(pad.w, pad.h) / 2 && touches(pad, nodes[one].layer)) link(own, one, away);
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

    const viasOf = (net) => [...k.find({ kind: "via", fields: ["id", "locked", "net", "x", "y", "size", "layers"], limit: EVERY })].filter((via) => net === undefined || via.net === net);
    const tracksOf = (net) => [...k.find({ kind: "track", net, fields: TRACK, limit: EVERY })].filter((track) => track.net === net);
    const route = (pads) => {
      const path = shortest(pads, tracksOf(pads[0].net), viasOf(pads[0].net));
      if (!path) return "no track joins the two pads";
      const layers = path.tracks.map((track) => track.layer).reverse();
      return { length_mm: round(path.length), vias: layers.filter((layer, at) => at && layer !== layers[at - 1]).length, layers: [...new Set(layers)] };
    };

    const partnerOf = (net, among) => {
      const swaps = [[/\+$/, "-"], [/P([0-9_]*)$/, "N$1"], [/p([0-9_]*)$/, "n$1"], [/\+([^+]*)$/, "-$1"], [/_P_/, "_N_"]];
      for (const [plus, minus] of swaps) {
        const other = plus.test(net) ? net.replace(plus, minus) : undefined;
        if (other && among.includes(other)) return other;
      }
      return undefined;
    };

    const centerline = (t) => {
      const dx = t.x2 - t.x1, dy = t.y2 - t.y1;
      if (t.xm == null) return f => [nm(t.x1 + dx * f), nm(t.y1 + dy * f)];
      const mx = t.xm - t.x1, my = t.ym - t.y1;
      const cross = mx * dy - my * dx;
      if (!cross) throw fail("cannot measure the ground under a degenerate arc");
      const a = mx * mx + my * my, b = dx * dx + dy * dy;
      const cx = (a * dy - b * my) / (2 * cross), cy = (b * mx - a * dx) / (2 * cross);
      const start = Math.atan2(-cy, -cx), radius = Math.hypot(cx, cy);
      let sweep = Math.atan2(dy - cy, dx - cx) - start;
      if (sweep * cross < 0) sweep += Math.sign(cross) * 2 * Math.PI;
      return f => [nm(t.x1 + cx + radius * Math.cos(start + f * sweep)), nm(t.y1 + cy + radius * Math.sin(start + f * sweep))];
    };

    const ground = (tracks) => {
      const layers = ["F.Cu", ...Array.from({ length: k.layers().copper_layers - 2 }, (_, i) => `In${i + 1}.Cu`), "B.Cu"];
      let length = 0, missing = 0;
      for (const t of tracks) {
        const layer = layers.indexOf(t.layer);
        if (layer < 0) throw fail("cannot measure the ground beside " + t.layer);
        const count = Math.max(1, Math.ceil(t.length / 0.025));
        const at = centerline(t);
        const points = Array.from({ length: count }, (_, i) => at((i + 0.5) / count));
        for (const hits of k.board.zonesAt(points)) {
          if (!hits.some(hit => Math.abs(layers.indexOf(hit.layer) - layer) === 1 && /^(0V$|GND|.*GND$|VSS|EARTH)/i.test(last(hit.net)))) missing += t.length / count;
        }
        length += t.length;
      }
      return { fraction: length ? missing / length : 0, missing };
    };

    const skew = (paths) => {
      const [a, b] = paths.values();
      return Math.abs(a.length - b.length);
    };

    const shortcuts = (path, holes, mismatch) => {
      const joins = (x, y, t) => (x === t.x1 && y === t.y1) || (x === t.x2 && y === t.y2);
      const options = [[], []];
      for (let i = 0; i + 1 < path.length; i++) {
        const first = path[i];
        if (first.xm != null) continue;
        const second = path[i + 1];
        const vias = [];
        const reverse = joins(first.x1, first.y1, second);
        const from = reverse ? [first.x2, first.y2] : [first.x1, first.y1];
        let [x, y] = reverse ? [first.x1, first.y1] : [first.x2, first.y2];
        let length = first.length;
        for (let j = i + 1; j < path.length; j++) {
          const t = path[j];
          if (t.width !== first.width || t.xm != null || !joins(x, y, t)) break;
          if (t.layer !== path[j - 1].layer) {
            const hole = holes.find(v => v.x === x && v.y === y);
            if (!hole) break;
            vias.push(hole.id);
          }
          [x, y] = x === t.x1 && y === t.y1 ? [t.x2, t.y2] : [t.x1, t.y1];
          length += t.length;
          if (t.layer !== first.layer) continue;
          const dx = Math.abs(x - from[0]), dy = Math.abs(y - from[1]);
          const saving = length - Math.max(dx, dy) - (Math.SQRT2 - 1) * Math.min(dx, dy);
          if (saving <= 0.01 || saving >= 2 * mismatch) continue;
          const list = options[vias.length ? 1 : 0];
          const miss = Math.abs(mismatch - saving);
          if (list.length === 3 && list[2].miss <= miss) continue;
          const similar = list.findIndex(c => Math.abs(c.i - i) + Math.abs(c.j - j) <= 2);
          if (similar >= 0 && list[similar].miss <= miss) continue;
          if (similar >= 0) list.splice(similar, 1);
          list.push({ i, j, vias: [...vias], from, to: [x, y], miss });
          list.sort((a, b) => a.miss - b.miss);
          if (list.length > 3) list.pop();
        }
      }
      return options.flat().sort((a, b) => a.miss - b.miss);
    };

    const retryPair = (names, ends, now, vias, within_mm) => {
      let why;
      const [long, short] = [...names].sort((a, b) => now.get(b).length - now.get(a).length);
      const tracks = tracksOf(long);
      const holes = vias.filter(v => v.net === long);
      const copper = [...tracks, ...holes];
      const reject = (reason) => { why = reason; return false; };
      const trial = k.attempt(() => {
        if (copper.some(t => t.locked)) return reject(long + " contains locked copper");
        const refill = k.find({ kind: "zone", fields: ["id"], limit: 1 }).length > 0;
        if (refill) k.apply("zone.fill", {});
        const initial = copperState();
        const open = names.find(net => initial.nets[net]);
        if (open) return reject(open + " has " + initial.nets[open] + " open connections");
        if (initial.blocked) return reject(initial.blocked);
        const support = refill && ground(tracks);
        const mate = tracksOf(short);
        const reference = refill && ground(mate);
        const check = () => {
          const next = tracksOf(long);
          const nextVias = viasOf(long);
          const path = shortest(ends.get(long), next, nextVias);
          if (!path) return reject("no path between the selected pads on " + long);
          const paths = new Map([[long, path], [short, now.get(short)]]);
          if (round(skew(paths)) >= round(skew(now))) return reject("the new route did not reduce skew");
          if (nextVias.length > holes.length) return reject("the new route added vias on " + long);
          const min = Math.min(...tracks.map(t => t.width));
          if (next.some(t => t.width < min)) return reject("the new route narrowed a trace on " + long);
          if (refill) {
            k.apply("zone.fill", {});
            const after = ground(next);
            if (after.fraction > support.fraction + 1e-9 || after.missing > support.missing + 1e-6 || ground(mate).missing > reference.missing + 1e-6) {
              return reject("the new route lost adjacent ground coverage");
            }
          }
          const problem = initial.regression(copperState());
          return problem ? reject(problem) : paths;
        };
        const route = now.get(long).tracks;
        for (const { i, j, vias, from, to } of shortcuts(route, holes, skew(now))) {
          const trial = k.attempt(() => {
            k.apply("item.delete", { ids: route.slice(i, j + 1).map(t => t.id).concat(vias) });
            k.apply("board.route", { from: from.map(nm), to: to.map(nm), layer: route[i].layer, net: long, width: nm(route[i].width) });
            return check();
          });
          if (trial.ok) return trial.value;
        }
        k.apply("item.delete", { ids: copper.map(t => t.id) });
        const layers = [...new Set(tracks.map(t => t.layer))];
        const stub = Math.max(0, mate.reduce((total, t) => total + t.length, 0) - now.get(short).length);
        const result = k.apply("board.autoroute", { nets: [long], keep_nets: [short], pairs: true, shove: false, layers, skew: nm(within_mm + stub), max_seconds: 3 }).output[0];
        if (result.stopped) return reject(long + " retry stopped (" + result.stopped + "), original copper retained");
        if (!result.connections || result.routed !== result.connections) return reject(long + " routed " + result.routed + " of " + result.connections + " connections");
        return check();
      });
      if (trial.ok) return trial;
      return { ok: false, why: trial.error ? String(trial.error.cause ?? trial.error.message) : why };
    };

    const tune = (options) => {
      const { nets, within_mm = 0.1, target_mm, between, gap_mm, dry_run = false, reroute = false, ...rest } = options ?? {};
      if (Object.keys(rest).length) throw fail(`${Object.keys(rest)[0]} is not an option; the options are nets, within_mm, target_mm, between, gap_mm, dry_run, reroute`);
      if (!Array.isArray(nets) || !nets.length) throw fail("nets is the list of nets to match");
      for (const [name, value] of Object.entries({ within_mm, target_mm, gap_mm })) if (value !== undefined && !(value > 0)) throw fail(`${name} is ${JSON.stringify(value)}; expected mm above 0`);
      if (between !== undefined && !(Array.isArray(between) && between.length === 2)) throw fail('between names the two ends of each net, such as ["U1", "J2"] or ["U1.3", "J2.1"]');
      const known = k.nets().map((row) => row.name);
      const names = nets.map((name) => {
        const close = known.includes(name) ? [name] : known.filter((net) => last(net) === name);
        if (close.length !== 1) throw fail(close.length ? `${name} is ${close.join(" and ")}` : `the board has no net ${name}`);
        return close[0];
      });
      if (reroute !== false && (reroute !== true || names.length !== 2 || !names.some(net => /[P+][0-9_]*$/.test(net) && partnerOf(net, names)) || target_mm !== undefined || gap_mm !== undefined)) {
        throw fail("reroute:true needs one differential pair and no target_mm or gap_mm");
      }
      const busy = new Set();
      const vias = viasOf();
      const choices = new Map(names.map((net) => {
        const on = [...k.find({ kind: "pad", net, fields: ["ref", "pad", "net", "x", "y", "w", "h", "drill", "side"], limit: EVERY })].filter((pad) => pad.net === net);
        const listed = on.map((pad) => `${pad.ref}.${pad.number}`);
        if (between) {
          const picked = between.map((end) => [].concat(end).map((one) => on[listed.indexOf(one)] ?? on.find((pad) => pad.ref === one)).find(Boolean));
          if (picked.includes(undefined)) throw fail(`${net} has the pads ${listed.join(", ")}, and between names others`);
          return [net, [{ picked }]];
        }
        if (on.length < 2 || on.length > 12) throw fail(`${net} has the pads ${listed.join(", ")}; between: ["REF", "REF"] says which two ends to measure`);
        if (on.length === 2) return [net, [{ picked: on, length: 0 }]];
        busy.add(net);
        const tracks = tracksOf(net);
        const routes = on.flatMap((one, at) => on.slice(at + 1).map((other) => ({ picked: [one, other], length: shortest([one, other], tracks, vias.filter((via) => via.net === net))?.length ?? -1 })));
        return [net, routes.sort((a, b) => b.length - a.length)];
      }));
      const ends = new Map(names.map(net => [net, choices.get(net)[0].picked]));
      for (const net of names) {
        const mate = partnerOf(net, names);
        if (!mate || !(busy.has(net) || busy.has(mate))) continue;
        let best = -1;
        for (const a of choices.get(net)) {
          for (const b of choices.get(mate)) {
            if (a.length < 0 || b.length < 0 || a.length + b.length <= best) continue;
            const [from, to] = a.picked;
            const [first, last] = b.picked;
            const forward = from.ref === first.ref && to.ref === last.ref;
            if (!forward && !(from.ref === last.ref && to.ref === first.ref)) continue;
            best = a.length + b.length;
            ends.set(net, a.picked);
            ends.set(mate, forward ? b.picked : [last, first]);
          }
        }
        if (best < 0) throw fail("no matching connected endpoints for " + net + " and " + mate + "; use between to specify both ends");
      }
      const measure = (net, tracks = tracksOf(net)) => shortest(
        ends.get(net),
        tracks,
        vias.filter((via) => via.net === net),
      );
      const now = new Map(names.map((net) => [net, measure(net)]));
      const open = names.filter((net) => !now.get(net));
      if (open.length) throw fail(`no track joins the two pads of ${open.join(", ")}; route ${open.length === 1 ? "it" : "them"} first`);
      const before = new Map(names.map((net) => [net, now.get(net).length]));
      let goal = target_mm ?? Math.max(...before.values());
      let rerouted, why;
      if (reroute && !dry_run && skew(now) > within_mm) {
        const trial = retryPair(names, ends, now, vias, within_mm);
        rerouted = trial.ok;
        why = trial.why;
        if (trial.ok) {
          for (const [net, path] of trial.value) now.set(net, path);
          goal = Math.max(...names.map(net => now.get(net).length));
        }
      }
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

      if (!dry_run && !reroute) {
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
      const folded = reroute ? [] : names.filter((net) => now.get(net).length > before.get(net) + 0.001);
      return { target_mm: round(goal), lengths_mm: lengths, ...(rerouted !== undefined ? { rerouted } : {}), ...(folded.length ? { fold_gap_mm: round(gap_mm ?? 2 * Math.min(...folded.flatMap((net) => now.get(net).tracks.map((track) => track.width)))) } : {}), ...(names.some((net) => busy.has(net)) && !between ? { measured: Object.fromEntries([...ends].map(([net, pads]) => [net, pads.map((pad) => `${pad.ref}.${pad.number}`).join(" to ")])) } : {}), ...(off.length && !dry_run ? { not_matched: off, why: why ?? (reroute ? "the improved pair still exceeds within_mm" : "no straight stretch has room for more folds; move parts or tracks apart, or allow a smaller gap_mm") } : {}) };
    };
    return { tune, route };
  };
})();
