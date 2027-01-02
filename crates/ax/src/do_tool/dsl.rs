use std::collections::BTreeMap;

use serde_json::{Value, json};

pub const LAYOUT_EXAMPLE: &str = "autoplace; route all max=60; pour GND layers=F.Cu,B.Cu; stitch GND; check";

pub const VERBS: &str = "class, width, ripup, route, pour, place, autoplace, stitch, check, track, via, zone, fill, lock, unlock, decouple, reroute, converge, read";

const HEADER: &str = r##"const out = [];
const pick = (globs) => { const tests = globs.map(g => new RegExp("^" + g.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*") + "$")); return name => tests.some(t => t.test(name)); };
const copper = (kinds, nets) => { const ok = nets === "all" ? () => true : pick(nets); return kinds.flatMap(kind => [...kelvin.find({kind, fields: ["id", "net"], limit: 1000000})]).filter(row => ok(row.net)).map(row => row.id); };
const parts = (refs) => refs.map(ref => { const part = [...kelvin.find({kind: "part", ref, fields: ["id", "x", "y", "angle"]})][0]; if (!part) throw new Error("no part " + ref); return part; });
"##;

const CLASS: &str = r##"kelvin.setup({net_classes: @CLASS@});
out.push("class " + @NAME@);
"##;

const WIDTH: &str = r##"{ const ids = copper(["track"], @NETS@); if (ids.length) kelvin.apply("board_item.set_track_via_properties", {selection: ids, width: mm(@WIDTH@)}); out.push("width " + ids.length + " tracks"); }
"##;

const RIPUP: &str = r##"{ const ids = copper(["track", "via"], @NETS@); if (ids.length) kelvin.apply("item.delete", {ids}); out.push("ripup " + ids.length + " tracks and vias"); }
"##;

const ROUTE: &str = r##"{ const done = kelvin.board.autoroute(@ARGS@); const {connections, routed, vias, board_opens, high_voltage, note} = done; const said = {route: note ?? `${routed} of ${connections} routed, ${board_opens} open on the board, ${vias} vias`, ...(done.failed?.length ? {failed: done.failed.length, first: done.failed.slice(0, 5).map(({net, blocker, fix}) => ({net, blocker, fix})), next: "converge budget=300"} : {}), ...(high_voltage ? {high_voltage} : {})}; out.push(Object.keys(said).length === 1 ? "route " + said.route : said); }
"##;

const POUR: &str = r##"out.push(kelvin.board.pour(@SPEC@));
"##;

const AUTOPLACE: &str = r##"{ out.push(kelvin.layout.arrange(@ARGS@)); }
"##;

const STITCH: &str = r##"{ const args = @ARGS@; const layers = new Set([...kelvin.find({kind: "zone", net: args.net, fields: ["layers", "keepout"], limit: 1000})].filter(zone => !zone.keepout).flatMap(zone => zone.layers.split(" "))); if (args.along !== "edge" && layers.size === 1) { const done = kelvin.board.pour({net: args.net, layers: [...layers]}); out.push("stitch " + args.net + ": " + (done.plane_vias ? done.plane_vias + " vias from surface pads down to the pour" : done.unreached ? "no via fits" : "nothing to add, every pad of the net reaches the pour on " + [...layers][0]) + (done.unreached ? ", " + done.unreached + " connections still open" : "")); } else { const done = kelvin.apply("board.stitch_vias", args); out.push(done.output?.[0] ?? done); } }
"##;

const CHECK_ALONE: &str = "out.push(kelvin.inspect({refill: true, layout: true}));\n";

const CHECK: &str = r##"{ const {board, drc, erc} = kelvin.inspect({refill: true}); const short = one => typeof one === "string" ? one : Object.fromEntries(["errors", "warnings", "unconnected", "parity", "rules", "not_checked"].filter(key => key === "errors" || key === "warnings" || (Array.isArray(one[key]) ? one[key].length : one[key])).map(key => [key, one[key]])); out.push({drc: short(drc), ...(typeof erc === "string" ? {} : {erc: short(erc)}), unrouted: board?.unrouted}); }
"##;

const PLACE: &str = r##"{ const [part] = parts([@REF@]); kelvin.patch({[@REF@]: {pos: [@X@, @Y@], angle: @ROT@ ?? part.angle + @TURN@}}, {reroute: @REROUTE@}); out.push("place " + @REF@); }
"##;

const TRACK: &str = r##"{ const pts = @POINTS@, net = @NET@; const made = []; for (let i = 1; i < pts.length; i++) made.push(...kelvin.apply("board.add_track", {layer: @LAYER@, start: [mm(pts[i - 1][0]), mm(pts[i - 1][1])], end: [mm(pts[i][0]), mm(pts[i][1])], width: @WIDTH@ > 0 ? mm(@WIDTH@) : undefined}).diff.added.map(one => one.id)); if (net !== null && ![...kelvin.find({kind: "track", net, fields: ["id"], limit: 1000000})].some(row => row.id === made[0])) throw new Error("the track from " + pts[0].join(",") + " is not on " + net + ": start it on a pad, via or track of that net"); out.push("track " + (pts.length - 1) + " segments"); }
"##;

const VIA: &str = r##"{ const spec = @SPEC@; kelvin.apply("board.add_via", {at: [mm(spec.at[0]), mm(spec.at[1])], net: spec.net, diameter: spec.size ? mm(spec.size[0]) : undefined, drill: spec.size ? mm(spec.size[1]) : undefined}); out.push("via " + spec.at.join(",")); }
"##;

const ZONE: &str = r##"{ const pts = @POINTS@; const corners = pts.length === 2 ? [[pts[0][0], pts[0][1]], [pts[1][0], pts[0][1]], [pts[1][0], pts[1][1]], [pts[0][0], pts[1][1]]] : pts; const settings = {}; if (@CLR@ > 0) settings.clearance = mm(@CLR@); if (@MIN@ > 0) settings.min_width = mm(@MIN@); kelvin.apply("board.add_zone", {net: @NET@, layer: @LAYER@, name: @NAME@ || undefined, points: corners.map(([x, y]) => [mm(x), mm(y)]), settings: Object.keys(settings).length ? settings : undefined}); out.push("zone " + @NET@ + " " + @LAYER@); }
"##;

const FILL: &str = r##"{ const done = kelvin.apply("zone.fill", {}).output?.[0]; out.push(done ? {filled: done.zones, refused: done.refused?.length ?? 0, converged: done.refill_converged} : "fill"); }
"##;

const GROUP: &str = r##"out.push(kelvin.layout.place_group(@ARGS@));
"##;

const DECOUPLE: &str = r##"out.push(kelvin.layout.decouple(@ARGS@));
"##;

const REROUTE: &str = r##"out.push(kelvin.board.reroute(@ARGS@));
"##;

const CONVERGE: &str = r##"out.push(kelvin.converge(@ARGS@));
"##;

const READ: &str = r##"out.push(kelvin.layout.read());
"##;

const LOCK: &str = r##"kelvin.apply("board_item.lock", {ids: parts(@REFS@).map(part => part.id), mode: @MODE@});
out.push(@MODE@ + " " + @REFS@.join(","));
"##;

fn usage(verb: &str) -> &'static str {
    match verb {
        "class" => "class NAME [w=mm] [clr=mm] [via=DIAMETER/DRILL] [nets=A,B]",
        "width" => "width NETS w=mm, on the tracks there are and on a route after it",
        "ripup" => "ripup NETS|all",
        "route" => "route [NETS|all] [max=seconds]",
        "pour" => "pour NET layers=F.Cu,B.Cu [clr=mm] [thermal=auto|relief|solid|none]",
        "place" => "place REFS at=X,Y|edge=N|S|E|W|near=REF[.N|.S|.E|.W] [gap=mm] [align=start|center|end] [turn=deg|rot=deg]",
        "decouple" => "decouple IC caps=C1,C2 [max=mm] [vias]",
        "reroute" => "reroute NETS|all|class:NAME|box:X1,Y1,X2,Y2 [max=seconds]",
        "converge" => "converge [max=iterations] [budget=seconds] [lock=REFS]",
        "read" => "read",
        "autoplace" => "autoplace [REFS|all] [gap=mm]: the parts named, or the parts off the outline",
        "stitch" => "stitch NET [along=edge|zone|area] [spacing=mm] or stitch NET along=trace trace=UUID [spacing=mm] [offset=mm] [follow=true|false]",
        "check" => "check",
        "track" => "track [NET] layer=F.Cu [w=mm] X,Y X,Y [X,Y ...]; the net comes from the pad, via or track at the first point, NET only checks it",
        "via" => "via [NET] X,Y [size=DIAMETER/DRILL]",
        "zone" => "zone NET layer=In1.Cu [name=TEXT] [clr=mm] [min=mm] X,Y X,Y (two corners) or three or more points",
        "fill" => "fill",
        _ => "lock REFS, or unlock REFS",
    }
}

struct Statement<'a> {
    number: usize,
    verb: &'a str,
    words: Vec<&'a str>,
    keys: BTreeMap<&'a str, &'a str>,
    routed_later: bool,
}

impl Statement<'_> {
    fn fail(&self, problem: impl std::fmt::Display) -> String {
        format!("do: dsl line {}: {problem}. Use: {}", self.number, usage(self.verb))
    }

    fn only(&self, allowed: &[&str]) -> Result<(), String> {
        match self.keys.keys().find(|key| !allowed.contains(key)) {
            Some(key) => Err(self.fail(format!("{} has no {key}=", self.verb))),
            None => Ok(()),
        }
    }

    fn number(&self, key: &str) -> Result<Option<f64>, String> {
        let Some(text) = self.keys.get(key) else { return Ok(None) };
        match text.parse::<f64>() {
            Ok(value) if value.is_finite() && value >= 0.0 => Ok(Some(value)),
            _ => Err(self.fail(format!("{key}= is a length in mm, 0 or more, not {text:?}"))),
        }
    }

    fn net_first(&self) -> (Option<&str>, &[&str]) {
        match (self.keys.get("net"), self.words.split_first()) {
            (None, Some((first, rest))) if point(first).is_none() => (Some(first), rest),
            (net, _) => (net.copied(), &self.words),
        }
    }

    fn list(&self, text: &str) -> Vec<String> {
        text.split(',').filter(|part| !part.is_empty()).map(str::to_owned).collect()
    }

    fn targets(&self) -> Result<Value, String> {
        match self.words.as_slice() {
            ["all"] => Ok(json!("all")),
            [names] if !self.list(names).is_empty() => Ok(json!(self.list(names))),
            _ => Err(self.fail("name nets, comma separated, or all")),
        }
    }

    fn refs(&self) -> Result<Vec<String>, String> {
        match self.words.as_slice() {
            [names] if !self.list(names).is_empty() => Ok(self.list(names)),
            _ => Err(self.fail("name parts, comma separated")),
        }
    }

    fn whole(&self, key: &str) -> Result<Option<u32>, String> {
        let Some(text) = self.keys.get(key) else { return Ok(None) };
        match text.parse::<u32>() {
            Ok(value) if value >= 1 => Ok(Some(value)),
            _ => Err(self.fail(format!("{key}= is a whole number, 1 or more, not {text:?}"))),
        }
    }

    fn one(&self, what: &str) -> Result<&str, String> {
        match self.words.as_slice() {
            [word] => Ok(*word),
            _ => Err(self.fail(format!("name one {what}"))),
        }
    }
}

fn is_side(word: &str) -> bool {
    matches!(word.to_ascii_lowercase().as_str(), "n" | "s" | "e" | "w" | "north" | "south" | "east" | "west" | "top" | "bottom" | "left" | "right")
}

fn point(word: &str) -> Option<[f64; 2]> {
    let (x, y) = word.split_once(',')?;
    let (x, y) = (x.parse::<f64>().ok()?, y.parse::<f64>().ok()?);
    (x.is_finite() && y.is_finite()).then_some([x, y])
}

fn fill(template: &str, values: &[(&str, Value)]) -> String {
    template
        .split('@')
        .enumerate()
        .map(|(at, piece)| if at % 2 == 0 { piece.to_owned() } else { values.iter().find(|(key, _)| *key == piece).map_or_else(String::new, |(_, value)| value.to_string()) })
        .collect()
}

fn emit(statement: &Statement) -> Result<String, String> {
    match statement.verb {
        "class" => {
            statement.only(&["w", "clr", "via", "nets"])?;
            let name = statement.one("class")?;
            let mut class = json!({"name": name});
            for (key, field) in [("w", "track_mm"), ("clr", "clearance_mm")] {
                if let Some(value) = statement.number(key)? {
                    class[field] = json!(value);
                }
            }
            if let Some(via) = statement.keys.get("via") {
                let sizes = via.split_once('/').and_then(|(diameter, drill)| Some((diameter.parse::<f64>().ok()?, drill.parse::<f64>().ok()?)));
                let Some((diameter, drill)) = sizes.filter(|(diameter, drill)| *drill > 0.0 && diameter > drill) else { return Err(statement.fail("via= is DIAMETER/DRILL in mm, the drill smaller than the diameter")) };
                class["via_mm"] = json!(diameter);
                class["via_drill_mm"] = json!(drill);
            }
            let patterns: Vec<Value> = statement.keys.get("nets").map(|nets| statement.list(nets)).unwrap_or_default().into_iter().map(|pattern| json!({"pattern": pattern, "netclass": name})).collect();
            Ok(fill(CLASS, &[("CLASS", json!({"classes": [class], "patterns": patterns})), ("NAME", json!(name))]))
        }
        "width" => {
            statement.only(&["w"])?;
            let width = statement.number("w")?.filter(|width| *width > 0.0).ok_or_else(|| statement.fail("give w=, the track width in mm"))?;
            if statement.routed_later {
                let (name, nets) = (format!("{width} mm"), statement.targets()?);
                let patterns: Vec<Value> = nets.as_array().into_iter().flatten().map(|pattern| json!({"pattern": pattern, "netclass": name})).collect();
                if !patterns.is_empty() {
                    let class = fill(CLASS, &[("CLASS", json!({"classes": [{"name": name, "track_mm": width}], "patterns": patterns})), ("NAME", json!(name))]);
                    return Ok(class + &fill(WIDTH, &[("NETS", nets), ("WIDTH", json!(width))]));
                }
            }
            Ok(fill(WIDTH, &[("NETS", statement.targets()?), ("WIDTH", json!(width))]))
        }
        "ripup" => {
            statement.only(&[])?;
            Ok(fill(RIPUP, &[("NETS", statement.targets()?)]))
        }
        "route" => {
            statement.only(&["max"])?;
            let mut args = json!({"retry": true});
            if let Some(seconds) = statement.number("max")?.filter(|seconds| *seconds >= 1.0) {
                args["max_seconds"] = json!(seconds.round());
            } else if statement.keys.contains_key("max") {
                return Err(statement.fail("max= is whole seconds, 1 or more"));
            }
            if !statement.words.is_empty() && statement.words != ["all"] {
                args["nets"] = statement.targets()?;
            }
            Ok(fill(ROUTE, &[("ARGS", args)]))
        }
        "pour" => {
            statement.only(&["layers", "clr", "thermal"])?;
            let net = statement.one("net")?;
            let layers = statement.keys.get("layers").map(|layers| statement.list(layers)).filter(|layers| !layers.is_empty()).ok_or_else(|| statement.fail("give layers=, such as layers=F.Cu,B.Cu"))?;
            let mut spec = json!({"net": net, "layers": layers});
            if let Some(clearance) = statement.number("clr")? {
                spec["clearance_mm"] = json!(clearance);
            }
            if let Some(thermal) = statement.keys.get("thermal") {
                if !matches!(*thermal, "auto" | "relief" | "solid" | "none") {
                    return Err(statement.fail("thermal= is auto, relief, solid or none"));
                }
                spec["thermal"] = json!(thermal);
            }
            Ok(fill(POUR, &[("SPEC", spec)]))
        }
        "place" => {
            statement.only(&["at", "turn", "rot", "edge", "near", "gap", "align"])?;
            let refs = statement.refs()?;
            if ["at", "edge", "near"].iter().filter(|key| statement.keys.contains_key(*key)).count() != 1 {
                return Err(statement.fail("give one of at=, edge= and near="));
            }
            let degrees = |key: &str| statement.keys.get(key).map(|text| text.parse::<f64>().ok().filter(|angle| angle.is_finite()).ok_or_else(|| statement.fail(format!("{key}= is degrees")))).transpose();
            let (turn, rot) = (degrees("turn")?, degrees("rot")?);
            if rot.is_some() && (turn.is_some() || refs.len() > 1 || !statement.keys.contains_key("at")) {
                return Err(statement.fail("rot= is the final angle of one part with at=; turn= rotates"));
            }
            let mut args = json!({"parts": refs});
            if let Some(at) = statement.keys.get("at") {
                let Some([x, y]) = point(at) else { return Err(statement.fail("give at=X,Y in mm")) };
                if let [reference] = refs.as_slice() {
                    return Ok(fill(PLACE, &[("REF", json!(reference)), ("X", json!(x)), ("Y", json!(y)), ("TURN", json!(turn.unwrap_or(0.0))), ("ROT", json!(rot)), ("REROUTE", json!(!statement.routed_later))]));
                }
                args["at"] = json!([x, y]);
            }
            if let Some(edge) = statement.keys.get("edge") {
                if !is_side(edge) {
                    return Err(statement.fail("edge= is N, S, E or W"));
                }
                args["edge"] = json!(edge);
            }
            if let Some(near) = statement.keys.get("near") {
                match near.rsplit_once('.') {
                    Some((anchor, side)) if !anchor.is_empty() && is_side(side) => {
                        args["anchor"] = json!(anchor);
                        args["side"] = json!(side);
                    }
                    _ => args["anchor"] = json!(near),
                }
            }
            if let Some(gap) = statement.number("gap")? {
                args["spacing_mm"] = json!(gap);
            }
            if let Some(align) = statement.keys.get("align") {
                if !matches!(*align, "start" | "center" | "end") {
                    return Err(statement.fail("align= is start, center or end"));
                }
                args["align"] = json!(align);
            }
            if let Some(turn) = turn {
                args["rotate"] = json!(turn);
            }
            Ok(fill(GROUP, &[("ARGS", args)]))
        }
        "autoplace" => {
            statement.only(&["gap"])?;
            let mut args = json!({});
            match statement.words.as_slice() {
                [] => {}
                ["all"] => args["parts"] = json!("all"),
                [list] => args["parts"] = json!(statement.list(list)),
                _ => return Err(statement.fail("name parts, comma separated, all, or nothing")),
            }
            if let Some(gap) = statement.number("gap")? {
                args["gap_mm"] = json!(gap);
            }
            Ok(fill(AUTOPLACE, &[("ARGS", args)]))
        }
        "stitch" => {
            let mut args = json!({"net": statement.one("net")?});
            let along = statement.keys.get("along").copied();
            if along == Some("trace") {
                statement.only(&["along", "trace", "spacing", "offset", "follow"])?;
                let trace = statement.keys.get("trace").ok_or_else(|| statement.fail("give the trace UUID with trace="))?;
                args["trace"] = json!(trace);
                if let Some(follow) = statement.keys.get("follow") {
                    args["follow"] = json!(follow.parse::<bool>().map_err(|_| statement.fail("follow= is true or false"))?);
                }
            } else {
                statement.only(&["along", "spacing"])?;
                if !matches!(along, None | Some("edge" | "zone" | "area")) {
                    return Err(statement.fail("along= is edge, zone, area or trace"));
                }
            }
            if let Some(along) = along {
                args["along"] = json!(along);
            }
            for key in ["spacing", "offset"] {
                if let Some(mm) = statement.number(key)? {
                    args[key] = json!((mm * 1_000_000.0).round() as i64);
                }
            }
            let command = if along == Some("trace") {
                "out.push(kelvin.apply(\"board.stitch_vias\", @ARGS@).output[0]);\n"
            } else {
                STITCH
            };
            Ok(fill(command, &[("ARGS", args)]))
        }
        "check" => {
            statement.only(&[])?;
            match statement.words.is_empty() {
                true => Ok(CHECK.to_owned()),
                false => Err(statement.fail("check takes nothing")),
            }
        }
        "track" => {
            statement.only(&["layer", "w", "net"])?;
            let layer = statement.keys.get("layer").ok_or_else(|| statement.fail("give layer=, such as layer=F.Cu"))?;
            let (net, words) = statement.net_first();
            let points: Option<Vec<[f64; 2]>> = words.iter().map(|word| point(word)).collect();
            let Some(points) = points.filter(|points| points.len() >= 2) else { return Err(statement.fail("give two or more points as X,Y in mm")) };
            let width = statement.number("w")?.unwrap_or(0.0);
            Ok(fill(TRACK, &[("POINTS", json!(points)), ("LAYER", json!(layer)), ("WIDTH", json!(width)), ("NET", json!(net))]))
        }
        "via" => {
            statement.only(&["net", "size"])?;
            let (net, words) = statement.net_first();
            let at = words.first().filter(|_| words.len() == 1).and_then(|word| point(word));
            let Some(at) = at else { return Err(statement.fail("give one point as X,Y in mm")) };
            let mut spec = json!({"at": at});
            if let Some(net) = net {
                spec["net"] = json!(net);
            }
            if let Some(size) = statement.keys.get("size") {
                let sizes = size.split_once('/').and_then(|(diameter, drill)| Some((diameter.parse::<f64>().ok()?, drill.parse::<f64>().ok()?)));
                let Some((diameter, drill)) = sizes.filter(|(diameter, drill)| *drill > 0.0 && diameter > drill) else { return Err(statement.fail("size= is DIAMETER/DRILL in mm, the drill smaller than the diameter")) };
                spec["size"] = json!([diameter, drill]);
            }
            Ok(fill(VIA, &[("SPEC", spec)]))
        }
        "zone" => {
            statement.only(&["layer", "name", "clr", "min"])?;
            let rest = statement.words.get(1..).unwrap_or_default();
            let points: Option<Vec<[f64; 2]>> = rest.iter().map(|word| point(word)).collect();
            let (Some(net), Some(points)) = (statement.words.first(), points.filter(|points| points.len() >= 2)) else { return Err(statement.fail("name the net, then two corners or three or more points as X,Y in mm")) };
            let layer = statement.keys.get("layer").ok_or_else(|| statement.fail("give layer=, such as layer=In1.Cu"))?;
            let spec = [("POINTS", json!(points)), ("NET", json!(net)), ("LAYER", json!(layer)), ("NAME", json!(statement.keys.get("name").unwrap_or(&""))), ("CLR", json!(statement.number("clr")?.unwrap_or(0.0))), ("MIN", json!(statement.number("min")?.unwrap_or(0.0)))];
            Ok(fill(ZONE, &spec))
        }
        "fill" => {
            statement.only(&[])?;
            match statement.words.is_empty() {
                true => Ok(FILL.to_owned()),
                false => Err(statement.fail("fill takes nothing")),
            }
        }
        "decouple" => {
            statement.only(&["caps", "max"])?;
            let (ic, vias) = match statement.words.as_slice() {
                [ic] => (*ic, false),
                [ic, "vias"] => (*ic, true),
                _ => return Err(statement.fail("name the part, then caps=C1,C2, and vias for ground vias")),
            };
            let caps = statement.keys.get("caps").map(|caps| statement.list(caps)).filter(|caps| !caps.is_empty()).ok_or_else(|| statement.fail("give caps=, such as caps=C1,C2"))?;
            let mut args = json!({"ic": ic, "caps": caps});
            if let Some(max) = statement.number("max")?.filter(|max| *max > 0.0) {
                args["max_dist_mm"] = json!(max);
            } else if statement.keys.contains_key("max") {
                return Err(statement.fail("max= is a length in mm above 0"));
            }
            if vias {
                args["via_fanout"] = json!(true);
            }
            Ok(fill(DECOUPLE, &[("ARGS", args)]))
        }
        "reroute" => {
            statement.only(&["max"])?;
            let target = statement.one("target: nets, all, class:NAME or box:X1,Y1,X2,Y2")?;
            let mut args = match target {
                "all" => json!({"all": true}),
                class if class.starts_with("class:") => json!({"classes": statement.list(&class[6..])}),
                area if area.starts_with("box:") => {
                    let corners: Option<Vec<f64>> = area[4..].split(',').map(|corner| corner.parse::<f64>().ok().filter(|corner| corner.is_finite())).collect();
                    match corners.filter(|corners| corners.len() == 4) {
                        Some(corners) => json!({"box": corners}),
                        None => return Err(statement.fail("box: takes four numbers, X1,Y1,X2,Y2 in mm")),
                    }
                }
                nets => json!({"nets": statement.list(nets)}),
            };
            if let Some(seconds) = statement.whole("max")? {
                args["max_seconds"] = json!(seconds);
            }
            Ok(fill(REROUTE, &[("ARGS", args)]))
        }
        "converge" => {
            statement.only(&["max", "budget", "lock"])?;
            if !statement.words.is_empty() {
                return Err(statement.fail("converge takes only max=, budget= and lock="));
            }
            let mut args = json!({});
            if let Some(iterations) = statement.whole("max")? {
                args["max_iters"] = json!(iterations);
            }
            if let Some(seconds) = statement.whole("budget")? {
                args["budget_s"] = json!(seconds);
            }
            if let Some(lock) = statement.keys.get("lock") {
                args["lock"] = json!(statement.list(lock));
            }
            Ok(fill(CONVERGE, &[("ARGS", args)]))
        }
        "read" => {
            statement.only(&[])?;
            match statement.words.is_empty() {
                true => Ok(READ.to_owned()),
                false => Err(statement.fail("read takes nothing")),
            }
        }
        _ => {
            statement.only(&[])?;
            let refs = statement.one("list of parts, comma separated").map(|refs| statement.list(refs))?;
            Ok(fill(LOCK, &[("REFS", json!(refs)), ("MODE", json!(statement.verb))]))
        }
    }
}

fn meant<'a>(verb: &str, key: &'a str) -> &'a str {
    match (verb, key) {
        ("class" | "width" | "track", "track" | "width" | "track_mm") => "w",
        ("class" | "pour" | "zone", "clearance" | "clearance_mm") => "clr",
        ("place", "angle" | "rotation" | "orientation") => "rot",
        ("place", "rotate") => "turn",
        ("pour", "layer") => "layers",
        ("route" | "reroute" | "converge", "seconds" | "max_seconds" | "limit") => "max",
        _ => key,
    }
}

fn pieces(line: &str) -> impl Iterator<Item = &str> {
    line.split(';').map(str::trim).take_while(|piece| !piece.starts_with('#'))
}

pub fn declared_classes(text: &str) -> Option<String> {
    let verbs: Vec<&str> = text.lines().flat_map(pieces).filter_map(|piece| piece.split_whitespace().next()).collect();
    let declares = verbs.contains(&"class") || verbs.iter().position(|verb| *verb == "width").is_some_and(|at| verbs[at..].iter().any(|verb| routes(verb)));
    declares.then(|| compile(text).ok()).flatten()
}

fn routes(piece: &str) -> bool {
    matches!(piece.split_whitespace().next(), Some("ripup" | "route" | "reroute" | "converge"))
}

pub fn compile(text: &str) -> Result<String, String> {
    let mut body = String::from(HEADER);
    let mut statements = 0;
    let last_route = text.lines().flat_map(pieces).enumerate().filter(|(_, piece)| routes(piece)).map(|(at, _)| at).last();
    let mut at = 0;
    for (index, line) in text.lines().enumerate() {
        for piece in pieces(line) {
            let routed_later = last_route.is_some_and(|last| last > at);
            at += 1;
            if piece.is_empty() {
                continue;
            }
            let mut words = Vec::new();
            let mut keys = BTreeMap::new();
            let mut tokens = piece.split_whitespace();
            let verb = tokens.next().unwrap_or_default();
            for token in tokens {
                match token.split_once('=') {
                    Some((key, value)) if keys.insert(meant(verb, key), value).is_none() => {}
                    Some((key, _)) => return Err(format!("do: dsl line {}: {key}= is given twice", index + 1)),
                    None => words.push(token),
                }
            }
            let verb = VERBS.split(", ").find(|known| *known == verb).ok_or_else(|| format!("do: dsl line {}: {verb:?} is not a verb; the verbs are {VERBS}", index + 1))?;
            body.push_str(&emit(&Statement { number: index + 1, verb, words, keys, routed_later })?);
            statements += 1;
        }
    }
    if statements == 0 {
        return Err(format!("do: dsl has no statement; write one per line, such as {}", usage("route")));
    }
    if statements == 1 && body.ends_with(CHECK) {
        body.truncate(body.len() - CHECK.len());
        body.push_str(CHECK_ALONE);
    }
    body.push_str("return out.length === 1 ? out[0] : out;\n");
    Ok(body)
}
