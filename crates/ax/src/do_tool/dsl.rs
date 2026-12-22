use std::collections::BTreeMap;

use serde_json::{Value, json};

pub const LAYOUT_EXAMPLE: &str = "autoplace; route all max=60; pour GND layers=F.Cu,B.Cu; stitch GND; check";

pub const VERBS: &str = "class, width, ripup, route, pour, place, autoplace, stitch, check, track, via, zone, fill, lock, unlock, decouple, reroute, converge, read";

const HEADER: &str = r##"const out = [];
const pick = (globs) => { const tests = globs.map(g => new RegExp("^" + g.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*") + "$")); return name => tests.some(t => t.test(name)); };
const copper = (kinds, nets) => { const ok = nets === "all" ? () => true : pick(nets); return kinds.flatMap(kind => [...kelvin.find({kind, fields: ["id", "net"], limit: 1000000})]).filter(row => ok(row.net)).map(row => row.id); };
const parts = (refs) => refs.map(ref => { const part = [...kelvin.find({kind: "part", ref, fields: ["id", "x", "y"]})][0]; if (!part) throw new Error("no part " + ref); return part; });
"##;

const CLASS: &str = r##"kelvin.setup({net_classes: @CLASS@});
out.push("class " + @NAME@);
"##;

const WIDTH: &str = r##"{ const ids = copper(["track"], @NETS@); if (ids.length) kelvin.apply("board_item.set_track_via_properties", {selection: ids, width: mm(@WIDTH@)}); out.push("width " + ids.length + " tracks"); }
"##;

const RIPUP: &str = r##"{ const ids = copper(["track", "via"], @NETS@); if (ids.length) kelvin.apply("item.delete", {ids}); out.push("ripup " + ids.length + " tracks and vias"); }
"##;

const ROUTE: &str = r##"{ const done = kelvin.apply("board.autoroute", @ARGS@); out.push(done.output?.[0] ?? done); }
"##;

const POUR: &str = r##"out.push(kelvin.board.pour(@SPEC@));
"##;

const AUTOPLACE: &str = r##"{ const refs = @REFS@; const done = refs.length ? kelvin.apply("board.autoplace_selected", {ids: parts(refs).map(part => part.id)}) : kelvin.apply("board.autoplace_offboard", {}); out.push(done.output?.[0] ?? "autoplace"); }
"##;

const STITCH: &str = r##"{ const done = kelvin.apply("board.stitch_vias", @ARGS@); out.push(done.output?.[0] ?? done); }
"##;

const CHECK: &str = r##"out.push(kelvin.inspect({refill: true, layout: true}));
"##;

const PLACE: &str = r##"{ const [part] = parts([@REF@]); kelvin.apply("board_item.move_exact", {ids: [part.id], dx: mm(@X@ - part.x), dy: mm(@Y@ - part.y), angle: @TURN@, anchor: "item"}); out.push("place " + @REF@); }
"##;

const TRACK: &str = r##"{ const pts = @POINTS@; for (let i = 1; i < pts.length; i++) kelvin.apply("board.add_track", {layer: @LAYER@, start: [mm(pts[i - 1][0]), mm(pts[i - 1][1])], end: [mm(pts[i][0]), mm(pts[i][1])], width: @WIDTH@ > 0 ? mm(@WIDTH@) : undefined}); out.push("track " + (pts.length - 1) + " segments"); }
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
        "width" => "width NETS w=mm",
        "ripup" => "ripup NETS|all",
        "route" => "route [NETS|all] [max=seconds]",
        "pour" => "pour NET layers=F.Cu,B.Cu [clr=mm] [thermal=auto|relief|solid|none]",
        "place" => "place REFS at=X,Y|edge=N|S|E|W|near=REF[.N|.S|.E|.W] [gap=mm] [align=start|center|end] [turn=deg]",
        "decouple" => "decouple IC caps=C1,C2 [max=mm] [vias]",
        "reroute" => "reroute NETS|all|class:NAME|box:X1,Y1,X2,Y2 [max=seconds]",
        "converge" => "converge [max=iterations] [budget=seconds] [lock=REFS]",
        "read" => "read",
        "autoplace" => "autoplace [REFS]: the parts named, or the parts off the outline",
        "stitch" => "stitch NET [along=edge|zone|area] [spacing=mm]",
        "check" => "check",
        "track" => "track layer=F.Cu [w=mm] X,Y X,Y [X,Y ...]; the net comes from the pad, via or track at the first point",
        "via" => "via X,Y [net=NAME] [size=DIAMETER/DRILL]",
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
            statement.only(&["at", "turn", "edge", "near", "gap", "align"])?;
            let refs = statement.refs()?;
            if ["at", "edge", "near"].iter().filter(|key| statement.keys.contains_key(*key)).count() != 1 {
                return Err(statement.fail("give one of at=, edge= and near="));
            }
            let turn = match statement.keys.get("turn") {
                None => None,
                Some(turn) => Some(turn.parse::<f64>().ok().filter(|turn| turn.is_finite()).ok_or_else(|| statement.fail("turn= is degrees"))?),
            };
            let mut args = json!({"parts": refs});
            if let Some(at) = statement.keys.get("at") {
                let Some([x, y]) = point(at) else { return Err(statement.fail("give at=X,Y in mm")) };
                if let [reference] = refs.as_slice() {
                    return Ok(fill(PLACE, &[("REF", json!(reference)), ("X", json!(x)), ("Y", json!(y)), ("TURN", json!(turn.unwrap_or(0.0)))]));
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
            statement.only(&[])?;
            let refs = match statement.words.as_slice() {
                [] => Vec::new(),
                [list] => statement.list(list),
                _ => return Err(statement.fail("name parts, comma separated, or nothing")),
            };
            Ok(fill(AUTOPLACE, &[("REFS", json!(refs))]))
        }
        "stitch" => {
            statement.only(&["along", "spacing"])?;
            let mut args = json!({"net": statement.one("net")?});
            if let Some(along) = statement.keys.get("along") {
                if !matches!(*along, "edge" | "zone" | "area") {
                    return Err(statement.fail("along= is edge, zone or area"));
                }
                args["along"] = json!(along);
            }
            if let Some(spacing) = statement.number("spacing")? {
                args["spacing"] = json!((spacing * 1_000_000.0).round() as i64);
            }
            Ok(fill(STITCH, &[("ARGS", args)]))
        }
        "check" => {
            statement.only(&[])?;
            match statement.words.is_empty() {
                true => Ok(CHECK.to_owned()),
                false => Err(statement.fail("check takes nothing")),
            }
        }
        "track" => {
            statement.only(&["layer", "w"])?;
            let layer = statement.keys.get("layer").ok_or_else(|| statement.fail("give layer=, such as layer=F.Cu"))?;
            let points: Option<Vec<[f64; 2]>> = statement.words.iter().map(|word| point(word)).collect();
            let Some(points) = points.filter(|points| points.len() >= 2) else { return Err(statement.fail("give two or more points as X,Y in mm")) };
            let width = statement.number("w")?.unwrap_or(0.0);
            Ok(fill(TRACK, &[("POINTS", json!(points)), ("LAYER", json!(layer)), ("WIDTH", json!(width))]))
        }
        "via" => {
            statement.only(&["net", "size"])?;
            let at = statement.words.as_slice().first().filter(|_| statement.words.len() == 1).and_then(|word| point(word));
            let Some(at) = at else { return Err(statement.fail("give one point as X,Y in mm")) };
            let mut spec = json!({"at": at});
            if let Some(net) = statement.keys.get("net") {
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

pub fn compile(text: &str) -> Result<String, String> {
    let mut body = String::from(HEADER);
    let mut statements = 0;
    for (index, line) in text.lines().enumerate() {
        for piece in line.split(';') {
            let piece = piece.trim();
            if piece.is_empty() || piece.starts_with('#') {
                continue;
            }
            let mut words = Vec::new();
            let mut keys = BTreeMap::new();
            let mut tokens = piece.split_whitespace();
            let verb = tokens.next().unwrap_or_default();
            for token in tokens {
                match token.split_once('=') {
                    Some((key, value)) if keys.insert(key, value).is_none() => {}
                    Some((key, _)) => return Err(format!("do: dsl line {}: {key}= is given twice", index + 1)),
                    None => words.push(token),
                }
            }
            let verb = VERBS.split(", ").find(|known| *known == verb).ok_or_else(|| format!("do: dsl line {}: {verb:?} is not a verb; the verbs are {VERBS}", index + 1))?;
            body.push_str(&emit(&Statement { number: index + 1, verb, words, keys })?);
            statements += 1;
        }
    }
    if statements == 0 {
        return Err(format!("do: dsl has no statement; write one per line, such as {}", usage("route")));
    }
    body.push_str("return out.length === 1 ? out[0] : out;\n");
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::{LAYOUT_EXAMPLE, compile};

    #[test]
    fn the_layout_line_of_the_do_description_compiles_into_one_pass() {
        let code = compile(LAYOUT_EXAMPLE).unwrap();
        for call in ["board.autoplace_offboard", "board.autoroute", "kelvin.board.pour", "board.stitch_vias", "kelvin.inspect"] {
            assert!(code.contains(call), "{call}: {code}");
        }
    }

    #[test]
    fn an_error_names_the_line_and_the_form_to_use() {
        for (text, wanted) in [
            ("route all\nwidth VM", "line 2: give w=, the track width in mm. Use: width NETS w=mm"),
            ("pour GND", "line 1: give layers=, such as layers=F.Cu,B.Cu. Use: pour NET layers=F.Cu,B.Cu [clr=mm]"),
            ("route all; fly U1", "line 1: \"fly\" is not a verb; the verbs are class, width"),
            ("class Power w=0.5 w=0.6", "line 1: w= is given twice"),
            ("class Power via=0.3/0.4", "via= is DIAMETER/DRILL in mm, the drill smaller"),
            ("place R1 at=4", "give at=X,Y in mm"),
            ("track layer=F.Cu w=0.2 5,5", "give two or more points as X,Y in mm"),
            ("zone GND layer=In1.Cu 5", "name the net, then two corners or three or more points"),
            ("fill now", "fill takes nothing"),
            ("check all", "check takes nothing"),
            ("stitch GND along=moon", "along= is edge, zone or area"),
            ("autoplace U1 U2", "name parts, comma separated, or nothing"),
            ("via 1,2 size=0.3/0.6", "size= is DIAMETER/DRILL in mm, the drill smaller than the diameter"),
            ("# only a note\n", "dsl has no statement"),
            ("decouple U1", "line 1: give caps=, such as caps=C1,C2. Use: decouple IC caps=C1,C2"),
            ("decouple U1 caps=C1 max=0", "max= is a length in mm above 0"),
            ("reroute", "name one target: nets, all, class:NAME or box:X1,Y1,X2,Y2"),
            ("reroute box:1,2,3", "box: takes four numbers"),
            ("reroute VM max=0", "max= is a whole number, 1 or more"),
            ("converge now", "converge takes only max=, budget= and lock="),
            ("place C1,C2", "give one of at=, edge= and near="),
            ("place C1 at=1,2 edge=N", "give one of at=, edge= and near="),
            ("place C1 edge=up", "edge= is N, S, E or W"),
            ("place C1 near=U1.E align=left", "align= is start, center or end"),
            ("pour GND layers=F.Cu thermal=hot", "thermal= is auto, relief, solid or none"),
            ("read all", "read takes nothing"),
        ] {
            let error = compile(text).unwrap_err();
            assert!(error.contains(wanted), "{text:?}: {error}");
        }
    }

    fn calls(code: &str, name: &str) -> Vec<serde_json::Value> {
        code.lines().filter_map(|line| line.strip_prefix(&format!("out.push({name}("))).map(|rest| serde_json::from_str(rest.trim_end().strip_suffix("));").unwrap()).unwrap()).collect()
    }

    #[test]
    fn the_layout_verbs_compile_to_the_calls_that_hold_their_words() {
        use serde_json::json;
        let code = compile("place C1,C2 edge=bottom gap=1 align=start turn=90\nplace C3 near=U1.E\nplace C4,C5 at=4,5\nplace R1 at=2,3 turn=90\ndecouple U1 caps=C1,C2 max=2.5 vias\nreroute class:Power,Signal max=20\nreroute box:1,2,30,40\nreroute VM,OUT*\nreroute all\nconverge max=6 budget=9 lock=J1,H1\nread\npour GND layers=F.Cu thermal=auto").unwrap();
        assert_eq!(
            calls(&code, "kelvin.layout.place_group"),
            [
                json!({"parts": ["C1", "C2"], "edge": "bottom", "spacing_mm": 1.0, "align": "start", "rotate": 90.0}),
                json!({"parts": ["C3"], "anchor": "U1", "side": "E"}),
                json!({"parts": ["C4", "C5"], "at": [4.0, 5.0]}),
            ]
        );
        assert!(code.contains("kelvin.apply(\"board_item.move_exact\", {ids: [part.id], dx: mm(2.0 - part.x)"), "a single part at a point keeps the move: {code}");
        assert_eq!(calls(&code, "kelvin.layout.decouple"), [json!({"ic": "U1", "caps": ["C1", "C2"], "max_dist_mm": 2.5, "via_fanout": true})]);
        assert_eq!(
            calls(&code, "kelvin.board.reroute"),
            [json!({"classes": ["Power", "Signal"], "max_seconds": 20}), json!({"box": [1.0, 2.0, 30.0, 40.0]}), json!({"nets": ["VM", "OUT*"]}), json!({"all": true})]
        );
        assert_eq!(calls(&code, "kelvin.converge"), [json!({"max_iters": 6, "budget_s": 9, "lock": ["J1", "H1"]})]);
        assert!(code.contains("out.push(kelvin.layout.read());"), "{code}");
        assert!(code.contains(r#""thermal":"auto""#), "{code}");
    }

    #[test]
    fn a_net_name_stays_data_in_the_script() {
        let code = compile("ripup a\"b\\c").unwrap();
        assert!(code.contains(r#"["a\"b\\c"]"#), "{code}");
    }
}
