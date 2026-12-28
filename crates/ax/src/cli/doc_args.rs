use kelvin_engine::ax::DocArg;
use kelvin_engine::sch::netlist::spice::OPTION_DEFAULT_FLAGS;

use super::argparse::{Arg, Command, Kind};

#[cfg(test)]
#[path = "doc_args_tests.rs"]
mod tests;

pub(super) fn of_command(line: &str, command: &Command) -> Vec<DocArg> {
    of_arguments(line, &command.arguments)
}

pub(super) fn of_kelvin(name: &str) -> Vec<DocArg> {
    of_arguments(&format!("kelvin {name}"), &kelvin_arguments(name))
}

fn of_arguments(line: &str, arguments: &[Arg]) -> Vec<DocArg> {
    arguments.iter().filter(|arg| !arg.hidden && arg.key() != "--help").map(|arg| doc_arg(line, arg)).collect()
}

fn doc_arg(line: &str, arg: &Arg) -> DocArg {
    let (kind, default) = match &arg.kind {
        Kind::Flag => ("flag", None),
        Kind::Str(value) => ("text", Some(value.to_string()).filter(|value| !value.is_empty())),
        Kind::Int(value) => ("int", Some(value.to_string())),
        Kind::Float(value) => ("number", Some(value.to_string())),
        Kind::Bool(value) => ("bool", Some(value.to_string())),
        Kind::List => ("list", None),
        Kind::Required => (arg.metavar, None),
    };
    let need = match (&arg.kind, &default) {
        (Kind::Required, _) => "required",
        (_, Some(_)) => "has default",
        _ => "optional",
    };
    let mut about = vec![arg.help.replace('\n', " ").replace(": ", " ").trim_end_matches(['.', ' ']).to_owned()];
    if !arg.positional && arg.takes_value() && !arg.metavar.is_empty() {
        about.push(format!("Takes {}", arg.metavar));
    }
    if arg.kind == Kind::List {
        about.push("May be repeated".to_owned());
    }
    if let Some(choices) = &arg.choices {
        about.push(format!("Choices {}", choices.join(", ")));
    }
    about.extend(note(line, arg.key()).map(String::from));
    about.extend(default.map(|default| format!("Default {default}")));
    let names: Vec<&str> = arg.names.iter().copied().filter(|name| !name.is_empty()).collect();
    DocArg { name: names.join("|"), kind: kind.to_owned(), need, about: format!("{}.", about.join(". ")) }
}

fn note(line: &str, key: &str) -> Option<&'static str> {
    Some(match (line, key) {
        ("kelvin pcb drc", "--format") => {
            "For counts run `kelvin pcb drc --format json --exit-code-violations -o drc.json board.kicad_pcb`. \
             Count the entries of violations, unconnected_items and schematic_parity, each with its severity. \
             schematic_parity needs --schematic-parity. Exit code 5 means violations"
        }
        ("kelvin sch erc", "--format") => {
            "For counts run `kelvin sch erc --format json --exit-code-violations -o erc.json top.kicad_sch`. \
             Count the entries of sheets[].violations, each with its severity. Exit code 5 means violations"
        }
        ("kelvin pcb drc" | "kelvin sch erc", "--severity-all") => "With no severity flag, errors and warnings are reported",
        ("kelvin pcb export dxf", "--exclude-value") => "In this command the value text is plotted only with this flag, as in KiCad 10",
        ("kelvin sch export bom", "--labels") => "With --fields and no --labels this default is not used",
        ("kelvin pcb export gerbers", "input") => "Example `kelvin pcb export gerbers -o out/ board.kicad_pcb`",
        ("kelvin pcb export drill", "input") => "Example `kelvin pcb export drill -o out/ board.kicad_pcb`",
        ("kelvin pcb export step", "input") => "Example `kelvin pcb export step --force -o board.step board.kicad_pcb`",
        ("kelvin sch export bom", "input") => "Example `kelvin sch export bom -o bom.csv top.kicad_sch`",
        ("kelvin sim netlist", "file") => "Example `kelvin sim netlist circuit.cir --signal 'V(out)' --brief`",
        ("kelvin sch sim", "input") => "Example `kelvin sch sim --command '.op' --signal 'V(/out)' --brief top.kicad_sch`. With one simulation directive in the schematic, `kelvin sch sim --signal 'V(/out)' --brief top.kicad_sch`",
        ("kelvin sch sim", "--brief" | "--json" | "--at" | "--cross") => "Needs --signal. The analysis is --command, else the schematic's one simulation directive",
        _ => return None,
    })
}

fn kelvin_arguments(name: &str) -> Vec<Arg> {
    match name {
        "sim netlist" => {
            let mut signal = Arg::list(&["--signal"], "SIGNAL", "V(node), V(plus,minus), I(name) or AC gain V(out)/V(in). Give 1 to 8");
            signal.kind = Kind::Required;
            vec![
                Arg::positional("file", "FILE", "Netlist whose first line is a title. No .include, .model or subcircuits"),
                signal,
                Arg::string(&["--analysis"], "", "LINE", "Replaces the file's analysis, such as '.ac dec 100 10 1Meg'"),
                Arg::int(&["--timeout"], 10, "SECONDS", "1 to 30"),
                Arg::flag(&["--brief"], "Summarize a sweep"),
                Arg::flag(&["--json"], "Print one JSON object: sampled extrema or AC peak, --at readings and --cross transitions with units, plus problems. Unanswerable requests exit nonzero"),
                Arg::list(&["--at"], "VALUE", "Reading at a frequency, time or sweep value, up to 8"),
                Arg::list(&["--cross"], "LEVEL", "Report threshold crossings, up to 8 levels"),
            ]
        }
        "sch sim" => vec![
            Arg::positional("input", "INPUT_FILE", "Schematic file"),
            Arg::string(&["--command"], "", "COMMAND", "Simulation command, such as '.tran 1u 10m'. Without it --signal runs the schematic's one simulation directive, and no --signal runs the workbook's tabs"),
            Arg::int(&["--options"], i64::from(OPTION_DEFAULT_FLAGS), "OPTIONS", "Netlist option bits, with --command"),
            Arg::list(&["--signal"], "SIGNAL", "A signal to export as CSV, or to summarize with --brief. With no --command, the schematic's one simulation directive sets the analysis; none or several ask for --command"),
            Arg::flag(&["--brief"], "Print min, max and end values, or the AC peak, instead of CSV"),
            Arg::flag(&["--json"], "Needs --signal. Print one JSON object instead of CSV: sampled extrema or AC peak, --at readings and --cross transitions with units, plus problems. Unanswerable requests exit nonzero. Not with --workbook or --fourier"),
            Arg::list(&["--at"], "VALUE", "Reading at a time, frequency or sweep value, up to 8"),
            Arg::list(&["--cross"], "LEVEL", "Report threshold crossings, up to 8 levels"),
            Arg::string(&["--workbook"], "", "FILE", "Workbook that replaces the project's. Not with --command or --signal"),
            Arg::list(&["--tune"], "REF=VALUE", "Tuned value for a symbol"),
            Arg::list(&["--multi-run"], "REF[=MIN:MAX:STEPS]", "Run once for each value of a symbol"),
            Arg::list(&["--fourier"], "SIGNAL FUNDAMENTAL", "Fourier analysis, two values"),
            Arg::string(&["-o", "--output"], "", "OUTPUT_FILE", "Output file, else standard output"),
            Arg::int(&["--timeout"], 600, "SECONDS", "Seconds to wait for ngspice"),
        ],
        "circuit-json" => vec![
            Arg::positional("command", "import|export", "Circuit JSON to a KiCad board, or a board to Circuit JSON"),
            Arg::positional("source", "SOURCE", "The .circuit.json file or the .kicad_pcb"),
            Arg::string(&["--to"], "", "DEST", "Destination, which must not exist. Default: beside SOURCE"),
            Arg::flag(&["--json"], "Print the destination and the full list of what was not carried as JSON"),
        ],
        "fab check" => vec![
            Arg::positional("project", "PROJECT", "Project folder, .kicad_pro or .kicad_pcb"),
            Arg::positional("folder", "FOLDER", "Fab folder, relative to the project folder"),
            Arg::flag(&["--bare-board"], "Allow a bare board order with no paste layers"),
            Arg::flag(&["--json"], "Print the reply as JSON"),
        ],
        _ => Vec::new(),
    }
}
