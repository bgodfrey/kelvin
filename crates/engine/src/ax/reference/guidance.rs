use super::{Access, Asked, Need, STOP_WORDS, canonical, discovery, is_reference, stem};

const TERMS: &[(&str, &str)] = &[
    ("calc.cable_size", "cable voltage drop|wire gauge voltage drop"),
    ("calc.track_width", "measure track width|measure track current|measure track ampacity|track width amp|track width current"),
    ("calc.via_size", "measure via current|measure via ampacity|measure via resistance"),
    ("kelvin.symbols", "show schematic footprint sheet|show schematic symbol|show symbol sheet"),
    ("symbol.assign_footprints", "assign footprint schematic|assign footprint symbol"),
    ("symbol.library_links", "show schematic library link|show schematic library footprint"),
    ("zone.duplicate", "duplicate zone|duplicate pour"),
    ("kelvin.lib.footprint", "show library footprint pad|show library package pad"),
    ("kelvin.properties", "show object property|show item property|show editable property"),
    ("kelvin.pads", "show pad location|show pad position|show pad coordinate|show pad signal|show pad net"),
    ("kelvin.inspect", "review routing|check track angle|measure track length layer|review design|review board|check design|check board|check drc erc|review project|review schematic"),
    ("kelvin.brief", "keep result|summarize result|filter result"),
    ("kelvin.lib.create", "add library part|add library symbol footprint|add symbol footprint|add custom component|add library component|add pin pad|add footprint package|add qfn footprint|add bga footprint|add soic footprint|add header footprint|add footprint pitch|add project footprint|register project footprint"),
    ("footprint.edit_pads", "move library pad|move footprint pad|edit library pad|move pad number"),
    ("footprint.pad_table", "footprint pinout table|footprint pin table|show library pad|show footprint pad|list library pad|pad table"),
    ("text_variables.set", "text variable|change text variable|change project variable"),
    ("setup", "show text variable|show project variable|show board title|show title block|show board revision"),
    ("kelvin.setup", "change setup|change board revision|change title block|change board company|change stackup class|change project setting|stackup preset|change stackup preset|fab preset|change fab preset|add fab preset|impedance target|change impedance|change impedance target|change impedance target class"),
    ("kelvin.sim.run", "simulate|run spice|run simulation|sim netlist|frequency response|ac sweep"),
    ("kelvin.changes", "show unsaved|show change|review unsaved|compare unsaved|show draft"),
    ("board.patch_fields", "hide reference|hide value|hide field|hide label|unhide reference|unhide value|unhide field|unhide label|reference visible|value visible|field visible"),
    ("board.footprint_field_table", "show reference|show value|show footprint field|check reference|check value|show reference @ref|show value @ref|show field @ref"),
    ("board.edit_footprint_fields", "change footprint value|change footprint field|add footprint field|delete footprint field|change footprint reference|rename footprint reference|move footprint field|move footprint text"),
    ("footprint.edit_fields", "change library footprint field"),
    ("field.set", "change symbol field|change symbol value|change sheet field|move symbol field"),
    ("constraints.set", "change minimum|change constraint|change minimum drill|change minimum clearance|change minimum track"),
    ("net_classes.merge", "change class clearance|change class width|change class via|change class via drill|change class via diameter|change class drill|change class track|change class track width|add class|merge class"),
    ("netclass.assign", "assign class|assign net class"),
    ("board.set_pad_properties", "change pad|change pad drill|change pad size"),
    ("board_item.change_track_width", "change track width"),
    ("board_item.set_track_via_properties", "change via size|change via drill|change via diameter|change placed via"),
    ("board.route", "route track|route pad|connect pad|route footprint"),
    ("board.autoroute_failed", "why autoroute|why autorouter|failed route|autoroute failure|why connect net"),
    ("board.autoroute", "pathfinding|route all track|route all net|route missing track|route missing net|automatic connect|connect ratsnest|autoroute|route board|finish board|finish route|automatic wire|automatic route|connect board|wire board|resume route|continue route|retry unrouted|retry route|continue id"),
    ("kelvin.converge", "last connection|remaining connection|blocked net|blocked connection|router stuck|stuck net|stuck connection|finish last route|rip up reroute|route congested board|route dense board"),
    ("kelvin.xray", "voltage drop|ir drop|current density|power rail drop|power rail resistance|copper resistance|copper voltage|copper current density|track current density|copper bottleneck"),
    ("board.route_diff_pair", "route differential pair|route pair|route differential"),
    ("board.route_ribbon", "route ribbon|route bus|route net together|route net side by side|route bundle"),
    ("board.fanout", "fanout|fan out pad|power pad|connect pad plane|pad via plane|stitch via ground pad|drop via pad|pad ground plane"),
    ("kelvin.tryCopper", "try copper|try track|try via|copper alternative|route alternative|test copper edit|track alternative"),
    ("board.stitch_vias", "stitch via|stitch ground|add stitch via"),
    ("board_item.shape_traces", "miter trace|miter track|taper trace|taper track|square trace end|curve trace"),
    ("zone.fill", "fill zone|fill copper|fill pour"),
    ("kelvin.tryLabels", "try label|place label collide|place label collision|try silk|silkscreen alternative|add silkscreen label|add silk label"),
    ("kelvin.board.pour", "add ground copper board|pour ground board|pour layer ground|add ground plane|add zone outline|pour copper board"),
    ("board.add_zone", "add zone|add pour|pour copper|pour ground|add copper zone|add copper pour"),
    ("board.add_rule_area", "add keepout|add rule area"),
    ("board_item.lock", "lock|unlock|lock footprint|unlock footprint|lock track|unlock track|lock item|unlock item|lock @ref|unlock @ref"),
    ("project.lock", "lock project"),
    ("item.move", "move @ref|move footprint|move mounting drill"),
    ("footprint_item.move", "move footprint|move pad footprint"),
    ("board_item.rotate", "rotate @ref"),
    ("board_item.flip", "flip @ref"),
    ("board.unroute_selected", "unroute|delete route"),
    ("board.delete_items", "delete all track|delete all via|delete all zone|delete all footprint"),
    ("item.delete", "delete track|delete via|delete zone|delete copper zone|delete keepout|delete rule area|delete mounting drill|delete wire|delete schematic wire"),
    ("zone.unfill", "unfill|clear zone copper|delete fill zone|clear fill zone|delete fill|clear fill|delete poured copper"),
    ("net_classes.set", "delete net class"),
    ("board.add_line", "draw board line|draw pcb line|add board line|add pcb line|draw silkscreen line|add silkscreen line"),
    ("board.set_footprint_models", "delete 3d model|change 3d model|add 3d model"),
    ("footprint.export_file", "export footprint file|save footprint file|write footprint file|export kicad_mod|write kicad_mod|save kicad_mod"),
    ("footprint.import", "import footprint file|import kicad_mod"),
    ("vcs.log", "commit history|show commit|commit log|commit list|commit author|commit hash"),
    ("drc.report", "show check rule violation|show rule violation|show check violation|run drc|check drc|show drc|show violation|check violation|run design rule|rule violation|check design rule|board violation|design rule violation|clearance violation"),
    ("erc.report", "run erc|check erc|show erc|show erc violation"),
    ("no_connect.add", "no connect|add no connect"),
    ("kelvin.connections", "trace net|trace connection|show net endpoints|list pins on net|show connected pins|find connected pads|schematic connectivity"),
    ("kelvin.board.opens", "show unrouted pads|show unconnected pads|open connection|find ratsnest|show ratsnest|open pad pairs|remaining pad pairs|unrouted pads|unconnected pads|missing connections by net"),
    ("kelvin.board.setOutline", "change outline|add outline|change board outline"),
    ("board.add_rectangle", "add rectangle|change outline rectangle"),
    ("kelvin.export.fab", "export fab|make fab|add fab|export drill|export bom"),
    ("board.export_idf", "idf export|idf model"),
    ("kelvin.export.model", "export 3d|export model"),
    ("kelvin.export.render3d", "render 3d"),
    ("kelvin.panel.plan", "panel"),
    ("kelvin.panel.write", "panel"),
    ("vcs.diff", "compare commit|show diff"),
    ("project.new", "add project"),
    ("symbol.place", "place symbol|add symbol"),
    ("board.place_footprint", "place footprint|add footprint|add mounting|place mounting"),
    ("label.add", "add label|add net label|place net label"),
    ("wire.add", "add wire|connect pin"),
    ("net.rename", "rename net|change net name|change net called"),
    ("board.tidy_silkscreen", "tidy silkscreen|fix silkscreen|fix label|tidy label|fix reference"),
    ("schematic.annotate", "annotate"),
    ("reference.rename", "rename part|rename @ref|change designator|change reference designator|rename reference|renumber part"),
    ("board.rename_nets", "rename net on the board|rename net of a board without schematic"),
    ("board.ratsnest", "show unrouted|show unconnected|count unrouted|count unconnected"),
    ("library.search", "search library|search symbol library"),
    ("library.list", "show library|show footprint library|show symbol library"),
    ("kelvin.lib.find", "find footprint|search footprint|find symbol"),
    ("kelvin.lib.resolve", "match symbol footprint|check pin pad|resolve part|show library pin pad|match part number"),
    ("kelvin.find", "find @ref|search @ref|show pad @ref|show pin @ref|power symbol|supply symbol|power flag|show footprint|show via|count via|show track|count track|show zone|count zone|show @ref"),
    ("kelvin.footprint", "show @ref"),
    ("board.statistics", "count via|count pad|count footprint|board statistics"),
    ("kelvin.layers", "show layer"),
    ("kelvin.spacing", "write custom rule|add design rule|disallow via|disallow layer|write kicad_dru|set edge clearance|custom design rule|custom rule"),
    ("kelvin.fab.check", "check fab"),
    ("kelvin.rules", "show rule|show minimum|show minimum track|show minimum via|show minimum drill|show constraint|show clearance rule|show net class|show class"),
    ("board_item.align", "align part|align footprint|align component|line up part|line up footprint"),
    ("board_item.distribute", "distribute part|distribute footprint|distribute component|space part evenly|space footprint evenly"),
    ("board_item.position_relative", "place near|place beside|place next|put near|put beside|position relative"),
    ("board_item.pack_footprints", "pack part|pack footprint|pack component|cluster part|cluster footprint|floorplan block"),
    ("board.unroute_selected", "rip up|ripup|unroute track|unroute net|clear routing"),
    ("board.autoplace_selected", "autoplace part|autoplace footprint|autoplace selected|auto place part"),
];

pub(super) type Choices = &'static [(&'static str, &'static str)];

pub(super) const INTENT_SCORE: usize = 5000;

const INTENTS: [(&str, &[&str]); 5] = [
    ("place|placement|autoplace|auto place|autoplacement|auto placement|place parts|place components|place footprints|arrange parts|arrange footprints|floorplan", &["kelvin.layout.arrange", "board.arrange", "kelvin.build", "board.place_footprints"]),
    ("layout|lay out|board layout|layout board|layout the board|lay out the board", &["kelvin.build", "kelvin.layout.arrange", "board.autoroute"]),
    ("route|routing|autoroute|auto route|autorouter|route board|route all|route nets|route traces|finish routing|finish route|complete routing", &["board.autoroute", "board.stitch_vias", "kelvin.board.pour", "board.route_diff_pair", "board.unroute_selected"]),
    ("pour|pours|ground pour|ground plane|copper pour|power plane|plane", &["kelvin.board.pour", "zone.fill", "board.stitch_vias", "board.add_zone"]),
    ("stitch|stitching|via stitching|stitch vias|stitching vias", &["board.stitch_vias", "kelvin.board.pour", "board.add_via"]),
];

const CHOICES: [(&str, &str, Choices); 5] = [
    ("change drill|drill size|drill diameter", "pad via class minimum mounting export fab", &[("constraints.set", "board minimum drill, a rule; no hole changes"), ("net_classes.merge", "via drill of one net class; placed vias keep theirs"), ("board.set_pad_properties", "the hole of one pad")]),
    ("change track width|track width", "class minimum default rule show", &[("board_item.change_track_width", "placed tracks"), ("board_item.set_track_via_properties", "placed tracks and vias with exact sizes"), ("net_classes.merge", "one net class, for later routing"), ("constraints.set", "board minimum, a rule")]),
    ("change clearance", "minimum class pad zone drill hole edge default rule", &[("constraints.set", "board minimum"), ("net_classes.merge", "one net class"), ("board.set_pad_properties", "one pad's override")]),
    ("change text", "variable field reference value board schematic symbol silkscreen rule custom", &[("board.edit_footprint_fields", "a placed footprint's reference, value or user field"), ("board.edit_text_and_graphics", "free text and graphics on the board"), ("schematic.edit_text_and_graphics", "text in the schematic")]),
    ("route net", "pair pad track board all footprint", &[("board.autoroute", "batch: routes many connections"), ("board.route", "manual: one connection that you name")]),
];

struct Guide {
    name: &'static str,
    patterns: Vec<Vec<String>>,
}

static GUIDES: std::sync::LazyLock<Vec<Guide>> = std::sync::LazyLock::new(|| {
    TERMS.iter().map(|&(name, phrases)| {
        let patterns = phrases.split('|').map(|phrase| {
            discovery::phrases(phrase).split_whitespace().filter(|word| !STOP_WORDS.contains(word)).map(canonical).collect()
        }).collect();
        Guide { name, patterns }
    }).collect()
});

pub(super) struct Suggestions {
    pub(super) scores: std::collections::HashMap<&'static str, usize>,
    pub(super) choices: Choices,
}

fn specific_query(asked: &Asked) -> Option<&'static str> {
    let mentions = |words: &[&str]| asked.whole.split(|c: char| !c.is_alphanumeric()).any(|word| words.contains(&word));
    if mentions(&["select", "selection", "pick", "lasso"]) && !mentions(&["schematic", "sheet", "symbol", "symbols"]) {
        if mentions(&["lasso", "freehand", "polygon", "loop", "freeform"]) {
            return Some("board.select_lasso");
        }
        if mentions(&["box", "rectangle", "rectangular"]) {
            return Some("board.select_box");
        }
    }
    if asked.has("track width") && (asked.has("carry") || asked.has("current") || asked.has("amp")) {
        return Some("calc.track_width");
    }
    if asked.has("violation") && (asked.has("clearance") || asked.has("design rule")) {
        return Some("drc.report");
    }
    if asked.has("route plan") || asked.has("autoroute plan") {
        return Some("board.autoroute_intent");
    }
    None
}

pub(super) fn guide_scores(asked: &Asked) -> Suggestions {
    let mut scores = std::collections::HashMap::new();
    if let Some((_, names)) = INTENTS.iter().find(|(words, _)| words.split('|').any(|word| word == asked.whole)) {
        for (index, name) in names.iter().enumerate() {
            scores.insert(*name, INTENT_SCORE - index);
        }
    }
    for Guide { name: op, patterns } in GUIDES.iter() {
        let best = patterns.iter().filter(|pattern| !pattern.is_empty() && pattern.iter().all(|word| asked.canonical.contains(word))).map(Vec::len).max();
        if let Some(words) = best {
            let score = scores.entry(*op).or_default();
            *score = (*score).max(words * 10);
        }
    }
    if asked.has("@ref") && !asked.words.iter().any(|word| matches!(word.as_str(), "stock" | "library" | "libraries" | "catalog" | "catalogue")) {
        scores.remove("kelvin.lib.find");
        if asked.access != Some(Access::Changes) && asked.words.is_empty() {
            scores.insert("kelvin.find", 10);
        }
    }
    if asked.access == Some(Access::Reads) || asked.words.len() > 5 {
        if asked.access == Some(Access::Reads) && let Some(op) = specific_query(asked) {
            scores.insert(op, 40);
        }
        return Suggestions { scores, choices: &[] };
    }
    let chosen = CHOICES.iter().find(|(when, unless, _)| when.split('|').any(|pattern| asked.has(pattern)) && !unless.split(' ').any(|word| asked.has(word)));
    let choices: Choices = chosen.map_or(&[], |&(_, _, choices)| choices);
    for (index, (op, _)) in choices.iter().enumerate() {
        let score = scores.entry(op).or_default();
        *score = (*score).max(1000 - index);
    }
    Suggestions { scores, choices }
}

impl Need<'_> {
    pub fn lookup_example(&self) -> Option<String> {
        if self.limit || self.hits.first()?.name != "kelvin.find" {
            return None;
        }
        let mut refs = Vec::new();
        let mut kind = "part";
        for token in self.text.split(|c: char| c.is_whitespace() || ",;()[]".contains(c)) {
            let word = token.trim_matches(['.', ':', '?', '!', '"', '\'', '`']).to_ascii_lowercase();
            let word = word.strip_suffix("'s").or_else(|| word.strip_suffix("’s")).unwrap_or(&word);
            if is_reference(word) {
                if word.len() > 32 {
                    return None;
                }
                let name = word.to_ascii_uppercase();
                if !refs.contains(&name) {
                    refs.push(name);
                }
                if refs.len() > 8 {
                    return None;
                }
            }
            match stem(word) {
                "pad" => kind = "pad",
                "pin" => kind = "pin",
                "schematic" | "symbol" if kind == "part" => kind = "symbol",
                "near" | "around" | "nearest" | "radius" | "library" | "stock" => return None,
                _ => {}
            }
        }
        (!refs.is_empty()).then(|| format!("return kelvin.find({{kind:{kind:?},ref:{refs:?}}})"))
    }
}
