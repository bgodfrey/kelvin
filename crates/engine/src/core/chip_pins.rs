use serde_json::{Value, json};

use super::CommandError;
use super::args::{ArgDef, ArgKind, Args};
use super::chip_rank::{Airlines, legal};
use super::chip_swap::{Chip, Move, apply};
use super::commands::CommandDef;
use super::commit::Commit;
use super::queries::QueryDef;
use super::sync::schematic_netlist;
use super::{Engine, ReadScope};

const REFERENCE: ArgDef = ArgDef::new("reference", ArgKind::Text, "Chip reference, such as U1.").required();
const SHOWN: i64 = 20;

pub(super) const SWAP: CommandDef = CommandDef {
    name: "pin.swap_functions",
    effects: &[],
    title: "Swap chip pin functions",
    description: "Swap two unrouted pins on the schematic and board. Both pins must list the incoming function. Reports both firmware assignments.",
    args: &[REFERENCE, ArgDef::new("first", ArgKind::Text, "First pin number.").required(), ArgDef::new("second", ArgKind::Text, "Second pin number.").required()],
    kicad_actions: &[],
    run: |commit, args| {
        let (first, second) = (args.text("first"), args.text("second"));
        swap(commit, args.text("reference"), |chip| chip.pins(first, second))
    },
};

pub(super) const SWAP_PAIRS: CommandDef = CommandDef {
    name: "pin.swap_pairs",
    effects: &[],
    title: "Swap differential pairs on a chip",
    description: "Swaps two unrouted differential pairs of one chip on the schematic and board in one undo step, positive to positive and \
                  negative to negative. The two pairs must be equal: each pin lists the function that moves to it, or the symbol declares \
                  them in a field Swap Pairs, such as 1/2 3/4; 7/8 9/10 (positive pin first, a semicolon between groups). Refuses crossed \
                  polarity, other nets that would change and any new board error. Reports the firmware changes. \
                  pin.swap_choices lists the legal swaps.",
    args: &[
        REFERENCE,
        ArgDef::new("first", ArgKind::Texts, "The pins of the first pair, positive first, such as [\"1\",\"2\"].").required(),
        ArgDef::new("second", ArgKind::Texts, "The pins of the second pair, positive first, such as [\"3\",\"4\"].").required(),
    ],
    kicad_actions: &[],
    run: |commit, args| {
        let (first, second) = (pair(args, "first")?, pair(args, "second")?);
        swap(commit, args.text("reference"), |chip| chip.pairs(&first, &second))
    },
};

pub(super) const SWAP_GATES: CommandDef = CommandDef {
    name: "pin.swap_gates",
    effects: &[],
    title: "Swap gates of a chip",
    description: "Swaps two placed units of one chip, such as two gates of a 74HC00, on the schematic and board in one undo step. The units \
                  must have the same pins and drawing and no routed pad. Refuses a swap that would change another connection or \
                  break a board rule. pin.swap_choices lists the legal swaps.",
    args: &[
        REFERENCE,
        ArgDef::new("first", ArgKind::Text, "The first unit, such as A.").required(),
        ArgDef::new("second", ArgKind::Text, "The second unit, such as B.").required(),
    ],
    kicad_actions: &[],
    run: |commit, args| {
        let (first, second) = (args.text("first"), args.text("second"));
        swap(commit, args.text("reference"), |chip| chip.gates(first, second))
    },
};

pub(super) const CHOICES: QueryDef = QueryDef {
    name: "pin.swap_choices",
    effects: &[],
    scope: ReadScope::Both,
    title: "Legal pin, pair and gate swaps",
    description: "Lists the swaps that the part of one chip allows, best first: saves_mm is how much shorter the airlines of the swapped nets \
                  get, and crossings_removed how many crossings of airlines go away. refused gives the reason for each pair of differential \
                  pairs or units that does not qualify. The command that swaps (named by command) also refills the copper and checks the board.",
    args: &[
        REFERENCE,
        ArgDef::new("kind", ArgKind::Text, "Only pins, pairs or gates.").values(&["all", "pins", "pairs", "gates"]).default("\"all\""),
        ArgDef::new("limit", ArgKind::Integer, "The most swaps to list, 1 to 200.").default("20"),
    ],
    run: choices,
};

fn pair(args: &Args, name: &str) -> Result<[String; 2], CommandError> {
    <[String; 2]>::try_from(args.texts(name).to_vec()).map_err(|_| CommandError::argument(name, "give two pins, positive first, such as [\"1\",\"2\"]".to_owned()))
}

fn arguments(reference: &str, swap: &Move) -> (&'static str, Value) {
    let [first, second] = &swap.names;
    let pins = |text: &str| text.split('/').map(str::to_owned).collect::<Vec<_>>();
    match swap.kind {
        "pairs" => (SWAP_PAIRS.name, json!({ "reference": reference, "first": pins(first), "second": pins(second) })),
        "gates" => (SWAP_GATES.name, json!({ "reference": reference, "first": first, "second": second })),
        _ => (SWAP.name, json!({ "reference": reference, "first": first, "second": second })),
    }
}

fn swap(commit: &mut Commit, reference: &str, pick: impl FnOnce(&Chip) -> Result<Move, CommandError>) -> Result<(), CommandError> {
    let design = commit.design();
    let netlist = schematic_netlist(design, commit.project())?;
    let chip = Chip::open(design, &netlist, reference)?;
    let swap = pick(&chip)?;
    let change = Airlines::of(&chip, design.open_connectivity()?).change(&swap);
    let firmware = chip.firmware(&swap);
    let mut said = json!({
        "reference": reference,
        "kind": swap.kind,
        "before": swap.names,
        "after": [swap.names[1], swap.names[0]],
        "basis": swap.basis,
        "pins": chip.effects(&swap),
        "firmware": format!("In {reference} firmware: {}", firmware.join(" ")),
        "saves_mm": change.saves_mm(),
        "crossings_removed": change.crossings,
    });
    if swap.kind == "pins" {
        said["functions"] = json!(swap.names.iter().filter_map(|number| chip.pin(number).ok()).map(|pin| pin.function).collect::<Vec<_>>());
    }
    if swap.units.is_some() {
        said["firmware"] = json!(firmware.join(" "));
    }
    drop(netlist);
    apply(commit, reference, &swap)?;
    commit.output(said);
    Ok(())
}

fn choices(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let limit = args.int("limit");
    if !(1..=10 * SHOWN).contains(&limit) {
        return Err(CommandError::bad_argument("limit", "Give 1 to 200."));
    }
    let design = engine.design();
    let netlist = schematic_netlist(design, engine.project.as_ref())?;
    let reference = args.text("reference");
    let chip = Chip::open(design, &netlist, reference)?;
    let airlines = Airlines::of(&chip, design.open_connectivity()?);
    let found = legal(&chip, args.text("kind"));
    let mut ranked: Vec<_> = found.swaps.into_iter().map(|swap| (airlines.change(&swap), swap)).collect();
    ranked.sort_by(|(a, one), (b, other)| b.saved.cmp(&a.saved).then(b.crossings.cmp(&a.crossings)).then_with(|| one.names.cmp(&other.names)));
    let total = ranked.len();
    let rows: Vec<Value> = ranked
        .iter()
        .take(limit as usize)
        .map(|(change, swap)| {
            let (command, call) = arguments(reference, swap);
            json!({ "kind": swap.kind, "first": swap.names[0], "second": swap.names[1], "saves_mm": change.saves_mm(), "crossings_removed": change.crossings, "basis": swap.basis, "pins": chip.effects(swap), "firmware": chip.firmware(swap), "command": command, "args": call })
        })
        .collect();
    let refused: Vec<Value> = found.refused.into_iter().map(|(kind, [first, second], why)| json!({ "kind": kind, "first": first, "second": second, "why": why })).collect();
    Ok(json!({ "reference": reference, "total": total, "swaps": rows, "refused": refused }))
}
