use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

use super::{canonical, is_reference, known_word, split_words};

mod script;
mod structure;

pub(super) use structure::Structure;

const TABLE: &str = include_str!("discovery.tsv");
const SENTENCE: usize = 3;
const RARE: usize = 8;
const SCALE: f64 = 250_000.0;
const OTHER_PHRASES: f64 = 0.7;
const LONE_WORD: f64 = 0.5;

const FILLER: &[&str] = &[
    "all",
    "every",
    "some",
    "one",
    "into",
    "onto",
    "at",
    "in",
    "out",
    "up",
    "down",
    "as",
    "so",
    "be",
    "do",
    "does",
    "how",
    "when",
    "will",
    "would",
    "can",
    "could",
    "need",
    "want",
    "have",
    "has",
    "other",
    "another",
    "our",
    "your",
    "im",
    "am",
    "there",
    "than",
    "then",
    "just",
    "only",
    "own",
    "same",
    "each",
    "any",
    "not",
    "no",
    "still",
    "being",
    "whole",
    "everything",
    "anything",
    "next",
    "near",
];

const ALIKE: &[(&str, &str)] = &[
    ("pcb", "board"),
    ("layout", "board"),
    ("page", "sheet"),
    ("plane", "zone"),
    ("find", "search"),
    ("schematic", "sch"),
    ("git", "vcs"),
    ("curved", "arc"),
    ("vertices", "vertex"),
    ("land", "pad"),
    ("grid", "table"),
    ("typeface", "font"),
    ("generator", "wizard"),
    ("ratline", "ratsnest"),
    ("airwire", "ratsnest"),
    ("hierarchical", "sheet"),
    ("hierarchy", "sheet"),
    ("chip", "footprint"),
    ("category", "class"),
    ("pour", "zone"),
    ("flood", "zone"),
    ("colour", "color"),
    ("centre", "center"),
    ("picture", "image"),
    ("photo", "image"),
    ("logo", "image"),
    ("artwork", "image"),
    ("package", "footprint"),
    ("identifier", "id"),
    ("object", "item"),
    ("location", "position"),
    ("coordinate", "position"),
    ("placement", "position"),
    ("dimension", "size"),
    ("caption", "text"),
    ("skinny", "minimum"),
    ("skinniest", "minimum"),
    ("unrouted", "unconnected"),
    ("unfinished", "unconnected"),
    ("bookmark", "checkpoint"),
    ("gnd", "ground"),
    ("supply", "power"),
    ("rail", "power"),
    ("vcc", "power"),
    ("pinout", "pin"),
    ("lettering", "text"),
    ("clone", "duplicate"),
    ("copy", "duplicate"),
    ("replicate", "duplicate"),
    ("purge", "delete"),
    ("wipe", "delete"),
    ("strip", "delete"),
    ("rip", "delete"),
    ("tear", "delete"),
    ("discard", "delete"),
    ("exchange", "swap"),
    ("extension", "addon"),
    ("plugin", "addon"),
    ("factory", "fab"),
    ("repo", "git"),
    ("repository", "git"),
    ("reusable", "reuse"),
];

struct Row {
    name: &'static str,
    phrases: Vec<BTreeSet<String>>,
}

struct Index {
    alike: HashMap<String, String>,
    rows: Vec<Row>,
    script: Vec<Row>,
    seen: HashMap<String, usize>,
}

static INDEX: LazyLock<Index> = LazyLock::new(Index::build);

impl Index {
    fn build() -> Index {
        let alike = ALIKE.iter().map(|(said, meant)| (root(said), root(meant))).collect();
        let mut index = Index { alike, rows: Vec::new(), script: Vec::new(), seen: HashMap::new() };
        for line in TABLE.lines() {
            let (name, phrases) = line.split_once('\t').expect("a discovery row is an operation, a tab and its phrases");
            let phrases = index.phrases(phrases);
            for word in phrases.iter().flatten().collect::<BTreeSet<_>>() {
                *index.seen.entry(word.clone()).or_default() += 1;
            }
            index.rows.push(Row { name, phrases });
        }
        for line in script::TABLE.lines() {
            let (names, phrases) = line.split_once('\t').expect("a script row is names, a tab and phrases");
            let phrases = index.phrases(phrases);
            index.script.extend(names.split(' ').map(|name| Row { name, phrases: phrases.clone() }));
        }
        index
    }

    fn phrases(&self, text: &str) -> Vec<BTreeSet<String>> {
        text.split('|').map(|phrase| self.keys(phrase)).collect()
    }

    fn keys(&self, text: &str) -> BTreeSet<String> {
        let words = phrases(text);
        split_words(&words)
            .filter(|word| word.len() > 1 && !FILLER.contains(&word.as_str()) && canonical(word) != "show")
            .filter(|word| !word.starts_with(|c: char| c.is_ascii_digit()) || !["", "mm", "mil"].contains(&word.trim_start_matches(|c: char| c.is_ascii_digit())))
            .map(|word| {
                if is_reference(&word) {
                    return "footprint".to_owned();
                }
                let root = root(&word);
                self.alike.get(&root).cloned().unwrap_or(root)
            })
            .collect()
    }

    fn weight(&self, word: &str) -> f64 {
        let seen = self.seen.get(word).copied().unwrap_or_default();
        ((self.rows.len() + 1) as f64 / (seen + 1) as f64).ln()
    }

    fn total<'w>(&self, words: impl Iterator<Item = &'w String>) -> f64 {
        words.map(|word| self.weight(word)).sum()
    }

    fn score(&self, row: &Row, asked: &BTreeSet<String>, whole: f64) -> Option<u32> {
        let mut matched = BTreeSet::new();
        let mut best = 0.0_f64;
        for phrase in &row.phrases {
            let shared: Vec<&String> = asked.intersection(phrase).collect();
            if shared.is_empty() {
                continue;
            }
            let tight = shared.len() as f64 / phrase.len() as f64;
            best = best.max(self.total(shared.iter().copied()) * (0.6 + 0.4 * tight));
            matched.extend(shared);
        }
        let lone = matched.len() == 1;
        if matched.is_empty() || lone && matched.iter().any(|word| self.seen.get(*word).is_some_and(|seen| *seen > RARE)) {
            return None;
        }
        let explained = self.total(matched.into_iter());
        let score = (best + OTHER_PHRASES * (explained - best)) * (0.5 + 0.5 * explained / whole);
        let score = if lone { score * LONE_WORD } else { score };
        Some((score * SCALE) as u32)
    }
}

pub(super) fn phrases(text: &str) -> String {
    text.to_lowercase()
        .replace("add-on", "addon")
        .replace("land pattern", "footprint")
        .replace("solder land", "pad")
        .replace("get rid of", "delete")
        .replace("remove copper from ", "unfill ")
        .replace("delete copper from ", "unfill ")
        .replace("rip up", "unroute")
        .replace("auto-route", "autoroute")
        .replace("path finding", "pathfinding")
        .replace("path-finding", "pathfinding")
        .replace("spreadsheet", "table")
}

fn root(word: &str) -> String {
    let mut word = canonical(word);
    if word.len() > 4
        && let Some(head) = word.strip_suffix("ies")
    {
        word = format!("{head}y");
    }
    if let Some(bare) = ["ing", "ed"].into_iter().find_map(|suffix| word.strip_suffix(suffix)).filter(|bare| bare.len() >= 3) {
        word = known_word(bare).or_else(|| known_word(&format!("{bare}e"))).map_or_else(|| bare.to_owned(), str::to_owned);
    }
    if word.len() > 3 && word.ends_with('s') && !word.ends_with("ss") {
        word.pop();
    }
    if word.len() > 3 && word.ends_with('e') {
        word.pop();
    }
    let mut tail = word.chars().rev();
    if word.len() > 3
        && let (Some(last), Some(before)) = (tail.next(), tail.next())
        && last == before
        && !"aeiousl".contains(last)
    {
        word.pop();
    }
    word
}

pub(super) struct Intents {
    pub(super) matches: HashMap<&'static str, u32>,
    pub(super) sentence: Option<BTreeSet<String>>,
}

pub(super) fn intents(query: &str) -> Intents {
    let index = &*INDEX;
    let asked = index.keys(query);
    let mut found = HashMap::new();
    if asked.len() >= SENTENCE {
        let whole = index.total(asked.iter());
        found.extend(index.rows.iter().chain(&index.script).filter_map(|row| Some((row.name, index.score(row, &asked, whole)?))));
    }
    let conversion = (2.0 * index.weight("") * SCALE) as u32;
    found.extend(script::conversions(query).map(|name| (name, conversion)));
    Intents { matches: found, sentence: (asked.len() >= SENTENCE).then_some(asked) }
}

#[cfg(test)]
mod tests {
    use super::super::{Doc, SearchIndex, engine_docs, merged};
    use super::*;
    use crate::core::{COMMANDS, PROJECT_OPS, QUERIES, ROUTE_STEPS, VCS_COMMANDS, VCS_QUERIES};

    const NEEDS: &[(&str, &str)] = &[
        ("give this loose schematic its own project so bus aliases survive saving", "project.create"),
        ("drop a ground symbol under the regulator", "symbol.place"),
        ("ERC complains the supply rail is never driven", "symbol.add_power_flag"),
        ("hook the reset pin of the micro to the button", "wire.connect wire.add"),
        ("tie off the unused inputs so ERC stops nagging", "no_connect.add pin.helper"),
        ("split the design into a second page for the power supply", "sheet.add sheet.add_from_file"),
        ("give every part a unique designator before layout", "schematic.annotate"),
        ("start numbering over, turn everything back into question marks", "annotation.clear"),
        ("leave this resistor unpopulated in the cheap build", "variant.set_attribute item.set_attribute"),
        ("make a lite version of the product with fewer parts fitted", "variant.add variant.copy"),
        ("tidy the crooked parts so they sit on the grid", "item.align_to_grid"),
        ("flip the opamp so the inputs face the other way", "item.mirror item.rotate"),
        ("put a note explaining the jumper settings next to the header", "text.add text_box.add board.add_text"),
        ("bring the company logo artwork onto the schematic", "image.add graphics.import"),
        ("use a newer version of the library part everywhere it is placed", "symbol.update"),
        ("which packages will automatic association give my resistors", "footprint.auto_associate"),
        ("narrow down the footprint choices for this diode", "footprint.candidates"),
        ("rotate the chip a quarter turn on the layout", "board_item.rotate"),
        ("send the decoupling cap underneath the board", "board_item.flip"),
        ("space the LEDs evenly in a row", "board_item.distribute"),
        ("lay out twelve connectors around a circle", "board_item.create_array"),
        ("keep the mounting screws from being nudged by accident", "board_item.lock"),
        ("let the software arrange the parts that are still sitting outside the board", "board.autoplace_offboard"),
        ("silkscreen labels are sitting on top of solder pads", "board.tidy_silkscreen"),
        ("connect these two pads with copper", "board.route board.add_track route.start"),
        ("have the computer wire the whole layout", "board.autoroute"),
        ("route the USB pair together with matched gap", "board.route_diff_pair"),
        ("ripple delay mismatch: add a serpentine to lengthen this trace", "board.place_tuning_pattern"),
        ("tear out the copper for this connection and start over", "board.unroute_selected board.unroute_segment"),
        ("flood the back layer with ground copper", "board.add_zone"),
        ("the copper pours are stale after moving things", "zone.fill zone.fill_dirty"),
        ("hollow out a slot in the ground pour under the antenna", "board.add_zone_cutout"),
        ("forbid copper and vias beneath the crystal", "board.add_rule_area"),
        ("sprinkle ground vias along the edge for EMI", "board.stitch_vias"),
        ("drop short vias from the supply pads down to the inner plane", "board.fanout"),
        ("thicker traces for everything carrying power", "net_classes.merge net_classes.set board_item.change_track_width board.edit_tracks_and_vias"),
        ("the factory cannot etch anything closer than 6 mil", "constraints.set fab.apply_house net_classes.merge"),
        ("use JLCPCB's published limits for my checks", "fab.apply_house"),
        ("I need 90 ohm differential impedance on the data lines", "board_stackup.impedance_targets"),
        ("make it a four layer board with thinner prepreg", "board_stackup.set board_stackup.apply_preset"),
        ("stop the checker reporting courtyard overlaps as errors", "drc_severities.set drc.set_severity"),
        ("waive this one violation and write down why", "drc.exclude erc.exclude"),
        ("is the layout manufacturable or are there rule breaks", "drc.report drc.markers"),
        ("why does the checker want that much space between these two pads", "board.inspect_clearance board.inspect_violation"),
        ("push the schematic changes over to the layout", "board.update_from_schematic"),
        ("I swapped references on the layout and the schematic needs to catch up", "schematic.update_from_board"),
        ("renumber the layout designators left to right", "board.reannotate"),
        ("how far apart are these two holes", "board.measure"),
        ("how big is this board and how many drill hits", "board.statistics board.statistics"),
        ("what still needs a trace", "board.ratsnest board.search"),
        ("hand the layout to freerouting", "board.export_specctra_dsn"),
        ("load the routes the external autorouter produced", "board.import_specctra_session"),
        ("mechanical engineer wants the outline and part heights", "board.export_idf board.export_vrml board.model3d"),
        ("pull in the drawing of the enclosure outline from CAD", "board.import_graphics graphics.import"),
        ("put a QR code with the serial URL on the silkscreen", "board.add_barcode"),
        ("call out the board width with a measurement arrow", "board.add_dimension_orthogonal board.add_dimension_aligned"),
        ("print the layer stack as a table on the fab drawing", "board.add_stackup_table"),
        ("duplicate the channel one layout onto channels two through four", "board.repeat_layout board.repeat_sheet"),
        ("convert my outline sketch into a filled copper area", "board_item.convert_to_zone board_item.convert_to_polygon"),
        ("round off the sharp bends in the traces", "board_item.fillet_tracks"),
        ("the router bit cannot reach into inside corners", "board_item.dogbone_corners"),
        ("gaps in the edge cuts keep the outline from closing", "board.cleanup_graphics board_item.heal_shapes"),
        ("delete stubs and dangling copper", "board.cleanup_tracks_and_vias"),
        ("exchange the gates of this quad nand to untangle routing", "board.swap_gate_nets"),
        ("draw a brand new part with 8 legs for my library", "lib_symbol.create lib_pin.add lib_symbol.from_pins"),
        ("paste in the pinout spreadsheet from the datasheet", "lib_pin.import_table"),
        ("make the land pattern for a QFN from scratch", "footprint.wizard footprint.new"),
        ("the solder joints need longer lands on this library package", "footprint.set_pad_properties footprint.edit_pads"),
        ("shift where the pick and place origin of the package is", "footprint.set_anchor"),
        ("save the part I tweaked on the board into my own library", "board.export_footprints"),
        ("bring a .kicad_mod file I downloaded into the project", "footprint.import footprint.paste"),
        ("grab the manufacturer part C2040 with its symbol and package", "part.import"),
        ("is there stock of a 3.3 volt regulator and what does it cost", "part.search"),
        ("put the approved 3.3 volt regulator on the schematic", "component.place component.search"),
        ("what changed since these parts were placed", "component.differences component.update"),
        ("register the vendor's library folder with this project", "footprint_library.add symbol_library.add"),
        ("what is on pin 12 of this library symbol", "library.item lib_symbol.pin_table lib_symbol.items"),
        ("reuse this buck converter circuit in my next board", "design_block.save_sheet design_block.save_selection circuit.copy"),
        ("drop the saved usb front end into this schematic", "design_block.place design_block.place_as_sheet"),
        ("check the filter cutoff with spice", "sim.run sim.trace sim.signals"),
        ("attach a transistor model so it can be simulated", "sim.set_model sim.model_editor"),
        ("what resistors make 3.3V from this adjustable regulator", "calc.regulator"),
        ("how wide must a trace be to carry 5 amps", "calc.track_width"),
        ("will this thin trace burn out on a short circuit", "calc.fusing_current"),
        ("creepage distance needed for mains voltage", "calc.spacing_iec60664 calc.spacing_ipc2221"),
        ("decode brown black orange gold", "calc.color_code"),
        ("combine standard resistors to get an odd value", "calc.resistor_combination"),
        ("start tracking the design in version control", "vcs.init"),
        ("save my progress with a message describing the change", "vcs.commit"),
        ("what have teammates changed on the server", "vcs.fetch vcs.pull vcs.compare"),
        ("throw away my local edits to the board file", "vcs.revert"),
        ("experiment on a side line without touching the main one", "vcs.branch vcs.switch"),
        ("I broke something an hour ago, roll the files back", "vcs.history_restore vcs.history"),
        ("upload my commits for the others", "vcs.push"),
        ("leave a sticky comment for the reviewer near the connector", "vcs.pin_add"),
        ("convert my old Eagle design", "project.import"),
        ("zip everything up to send to a colleague", "project.archive"),
        ("start a blank design in a new folder", "project.new"),
        ("install a plugin from the content manager", "pcm.install"),
        ("who has this file open", "project.lock"),
        ("where on the sheet is the label SPI_CLK", "schematic.find schematic.search"),
        ("export the parts list data for my own BOM script", "sch.bom_netlist sch.bom_generator"),
        ("change the title, revision and date in the corner block", "board.set_title_block board.set_page_settings schematic.set_page_settings"),
        ("swap in a company page frame and edit its lines", "ds_item.add ds_item.set ds_sheet.append"),
        ("put a fiducial style reference image under the layout to trace over", "board.add_reference_image"),
        ("make the 3d view show my own STEP body", "board.set_footprint_models"),
        ("ship the step files inside the board so nothing goes missing", "board.collect_3d_models board.add_embedded_file"),
        ("give the clock net a bright colour on screen", "net_color.set"),
        ("while routing, punch through to the other side", "route.place_via route.switch_layer"),
        ("abandon the trace I am drawing", "route.cancel"),
        ("back up one click while laying a trace", "route.undo_segment"),
    ];

    #[test]
    fn every_registered_operation_has_one_row_of_phrases_beyond_its_own_name() {
        let registered: BTreeSet<&str> = QUERIES
            .iter()
            .chain(VCS_QUERIES)
            .map(|def| def.name)
            .chain(COMMANDS.iter().map(|def| def.name))
            .chain(VCS_COMMANDS.iter().map(|def| def.name))
            .chain(PROJECT_OPS.iter().map(|def| def.name))
            .chain(ROUTE_STEPS.iter().map(|def| def.name))
            .collect();
        let held: BTreeSet<&str> = INDEX.rows.iter().map(|row| row.name).collect();
        assert_eq!(held.len(), INDEX.rows.len(), "an operation has two rows");
        let missing: Vec<_> = registered.difference(&held).collect();
        let stale: Vec<_> = held.difference(&registered).collect();
        assert!(missing.is_empty() && stale.is_empty(), "without a row: {missing:?}; rows without an operation: {stale:?}");
        let bare: Vec<_> = INDEX.rows.iter().filter(|row| row.phrases.iter().flatten().all(|word| INDEX.keys(&row.name.replace(['.', '_'], " ")).contains(word))).map(|row| row.name).collect();
        assert!(bare.is_empty(), "phrases only repeat the name: {bare:?}");
    }

    #[test]
    fn needs_said_in_a_users_words_reach_an_operation_that_does_them() {
        let docs = engine_docs();
        let pool: Vec<&Doc> = docs.iter().collect();
        let mut index = SearchIndex::default();
        let (mut first, mut fifth, mut missed) = (0, 0, Vec::new());
        for (need, accept) in NEEDS {
            let found: Vec<&Doc> = merged(&index.needs(&pool, need, |_, _| true)).into_iter().take(5).collect();
            let accepted = |name: &str| accept.split(' ').any(|want| want == name);
            first += usize::from(found.first().is_some_and(|doc| accepted(&doc.name)));
            if found.iter().any(|doc| accepted(&doc.name)) {
                fifth += 1;
            } else {
                missed.push(format!("{need} -> {:?}", found.iter().map(|doc| &doc.name).collect::<Vec<_>>()));
            }
        }
        assert!(first >= 38 && fifth >= 62, "top-1 {first}, top-5 {fifth} of {}; misses: {missed:#?}", NEEDS.len());
    }

}
