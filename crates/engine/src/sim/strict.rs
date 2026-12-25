use crate::io_error::IoError;

pub const REFUSED: &str = "At level project the simulator only gets text that cannot read files or run programs";

const ELEMENTS: &str = "abcdefghijklmopqrstvwxyz";

const DOTS: [&str; 39] = [
    "title", "end", "ends", "subckt", "model", "param", "func", "global", "temp", "ic", "nodeset", "options", "option", "opt", "op", "dc", "ac", "tran", "noise", "tf", "sens", "pz", "disto", "sp", "four", "fourier", "meas", "measure",
    "save", "print", "plot", "probe", "if", "elseif", "else", "endif", "csparam", "width", "endl",
];

const CODE_MODELS: [&str; 41] = [
    "potentiometer", "gain", "summer", "mult", "divide", "limit", "climit", "ilimit", "slew", "hyst", "int", "d_dt", "s_xfer", "sine", "square", "triangle", "oneshot", "cmeter", "lmeter", "pwl", "aswitch", "pswitch",
    "adc_bridge", "dac_bridge", "d_buffer", "d_inverter", "d_and", "d_nand", "d_or", "d_nor", "d_xor", "d_xnor", "d_tristate", "d_dff", "d_jkff", "d_tff", "d_srff", "d_dlatch", "d_srlatch", "d_pullup", "d_pulldown",
];

const MODELS: [&str; 25] = [
    "r", "res", "c", "cap", "l", "ind", "d", "npn", "pnp", "njf", "pjf", "nmos", "pmos", "nmf", "pmf", "nhfet", "phfet", "sw", "csw", "urc", "ltra", "cpl", "vdmos", "vdmosn", "vdmosp",
];

const OPTIONS: [&str; 48] = [
    "reltol", "abstol", "vntol", "chgtol", "trtol", "pivtol", "pivrel", "gmin", "gminsteps", "srcsteps", "itl1", "itl2", "itl3", "itl4", "itl5", "itl6", "method", "maxord", "xmu", "temp", "tnom", "noacct", "node", "opts", "seed",
    "savecurrents", "klu", "sparse", "rshunt", "cshunt", "ramptime", "interp", "scale", "defl", "defw", "defad", "defas", "cptime", "bypass", "maxwarns", "numdgt", "captol", "indverbosity", "post", "acct", "list", "nopage",
    "nomod",
];

const COMMANDS: [&str; 16] = ["set", "unset", "echo", "esave", "alter", "altermod", "setplot", "meas", "measure", "let", "linearize", "fft", "psd", "spec", "fourier", "four"];

fn refused(place: &str, line: &str, why: &str) -> IoError {
    let shown: String = line.chars().filter(|c| !c.is_control()).take(160).collect();
    IoError::new(format!("{REFUSED}: {place} `{shown}`: {why}. Only level all runs it."))
}

fn names_a_file(lower: &str) -> bool {
    lower.match_indices("file").any(|(at, word)| {
        let after = lower[at + word.len()..].chars().next();
        after.is_none_or(|next| !next.is_alphanumeric() && next != '_')
    })
}

const JOINS: &str = "a backslash at the end joins the next line to this one";

fn unsafe_text(line: &str) -> Option<&'static str> {
    if line.chars().any(|c| c.is_control() && c != '\t') {
        return Some("it holds a control character");
    }
    if line.contains('`') {
        return Some("a backquote runs a program");
    }
    if line.match_indices('$').any(|(at, _)| line[at + 1..].chars().next().is_some_and(|next| !next.is_whitespace())) {
        return Some("`$` reads a variable");
    }
    if names_a_file(&line.to_ascii_lowercase()) {
        return Some("it names a file");
    }
    None
}

fn comment(line: &str) -> bool {
    line.starts_with('*') || line.starts_with(';') || line.starts_with("//") || line.starts_with("$ ")
}

fn words(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| c.is_whitespace() || c == '(' || c == ',').filter(|word| !word.is_empty())
}

fn card(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let mut words = words(&lower);
    let first = words.next()?;
    let Some(dot) = first.strip_prefix('.') else {
        let letter = first.chars().next()?;
        return (!ELEMENTS.contains(letter)).then(|| format!("`{letter}` elements are not on the list"));
    };
    if !DOTS.contains(&dot) {
        return Some(format!("`.{dot}` is not on the list"));
    }
    match dot {
        "model" => {
            let kind = words.nth(1).unwrap_or_default();
            let name = kind.trim_end_matches(')');
            (!MODELS.contains(&name) && !CODE_MODELS.contains(&name)).then(|| format!("model type `{kind}` is not on the list"))
        }
        "options" | "option" | "opt" => {
            let spaced = lower.replace('=', " = ");
            let mut tokens = spaced.split_whitespace().skip(1);
            while let Some(token) = tokens.next() {
                if token == "=" {
                    tokens.next();
                } else if !OPTIONS.contains(&token) {
                    return Some(format!("option `{token}` is not on the list"));
                }
            }
            None
        }
        _ => None,
    }
}

pub fn netlist(text: &str) -> Result<(), IoError> {
    let mut cards: Vec<(usize, String, String)> = Vec::new();
    for (at, raw) in text.lines().enumerate() {
        let place = format!("netlist line {}", at + 1);
        let line = raw.trim();
        if line.ends_with('\\') {
            return Err(refused(&place, raw, JOINS));
        }
        if comment(line) {
            let lower = line.to_ascii_lowercase();
            if lower.starts_with("*#") || lower.contains("ng_script") {
                return Err(refused(&place, raw, "ngspice runs this comment as commands"));
            }
            continue;
        }
        if let Some(why) = unsafe_text(line) {
            return Err(refused(&place, raw, why));
        }
        if at == 0 {
            if (line.starts_with('.') && !line.to_ascii_lowercase().starts_with(".title")) || line.starts_with('+') {
                return Err(refused(&place, raw, "the first line is the title"));
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix('+') {
            let Some((_, spaced, joined)) = cards.last_mut() else { return Err(refused(&place, raw, "it continues no line")) };
            spaced.push(' ');
            spaced.push_str(rest);
            joined.push_str(rest);
        } else if !line.is_empty() {
            cards.push((at + 1, line.to_string(), line.to_string()));
        }
    }
    for (at, spaced, joined) in &cards {
        let place = format!("netlist line {at}");
        if let Some(why) = unsafe_text(joined) {
            return Err(refused(&place, spaced, why));
        }
        if let Some(why) = card(spaced) {
            return Err(refused(&place, spaced, &why));
        }
    }
    Ok(())
}

pub fn command(line: &str) -> Result<(), IoError> {
    let place = "simulator command";
    if line.trim_end().ends_with('\\') {
        return Err(refused(place, line, JOINS));
    }
    if let Some(why) = unsafe_text(line) {
        return Err(refused(place, line, why));
    }
    if line.contains([';', '>', '<', '|', '!', '&']) {
        return Err(refused(place, line, "`; < > | ! &` chain commands or write files"));
    }
    let lower = line.trim().to_ascii_lowercase();
    let mut words = lower.split_whitespace();
    let Some(word) = words.next() else { return Ok(()) };
    let fine = match word {
        "set" => lower.strip_prefix("set ngbehavior=").is_some_and(|mode| !mode.is_empty() && mode.chars().all(|c| c.is_ascii_lowercase())),
        "unset" => lower == "unset ngbehavior",
        "setplot" => matches!(words.next(), Some("previous" | "next")),
        _ => COMMANDS.contains(&word),
    };
    if fine { Ok(()) } else { Err(refused(place, line, "the command is not on the list")) }
}

#[cfg(test)]
mod tests {
    use super::{command, netlist};

    #[test]
    fn contract_text_that_reads_a_file_or_runs_a_program_is_refused_at_level_project() {
        let deck = |line: &str| format!("title\nV1 in 0 DC 1 AC 1\nR1 in out 1k\n{line}\n.op\n.end");
        for line in [
            "C1 out 0 1n",
            ".model d1 D(IS=1e-14 N=1.8)",
            ".options reltol = 1e-4 method=gear",
            "B1 x 0 V={v(in)*2} $ doubled",
            "R2 out 0\n* between\n+ 1k",
            "X1 in out profile1",
            "A1 [in out] x mul\n.model mul mult",
        ] {
            netlist(&deck(line)).unwrap_or_else(|error| panic!("{line:?}: {error}"));
        }
        for line in [
            ".control\nshell id\n.endc",
            "*# shell id",
            "  *ng_script",
            ".include /etc/passwd",
            ".inc x",
            ".lib /etc/passwd",
            ".con\n+trol",
            ".exec id",
            ".model src d_source(input_x=1)",
            ".model run d_process",
            ".model t table2d",
            ".model filesrc filesource (file=\"/etc/passwd\")",
            ".model m d_cosim simulation=\"evil\"",
            ".model m d_co\n+sim",
            "V2 x 0 PWL file=/etc/passwd",
            "V2 x 0 PWL fi\n+le=/etc/passwd",
            "V2 x 0 PWL FILE = x",
            ".options rawfile=x",
            ".options sourcepath=/",
            "R2 out 0 `id`",
            "R2 out 0 $HOME",
            "u1 stim d_source",
            "N1 a b osdimod",
            "+ .include x\n.include y",
            "R2 out 0 1k \\\\",
            "* a comment \\\\",
        ] {
            assert!(netlist(&deck(line)).is_err(), "{line:?} got through");
        }
        assert!(netlist(".include x\n.op\n.end").is_err());
        for fine in ["meas tran t1 when v(out)=0.5 rise=1", "alter @r1=2k", "let user0 = v(out)/v(in)", "set ngbehavior=ltpsa", "fourier 1000 v(out)"] {
            command(fine).unwrap_or_else(|error| panic!("{fine}: {error}"));
        }
        for bad in ["shell id", "meas tran x max v(out); shell id", "echo hi > x", "let a = $<", "source x", "write x", "wrdata x v(out)", "set sourcepath=/", "set ngbehavior=a; shell id", "setplot new", "fourier 1000 v(out) \\\\"] {
            assert!(command(bad).is_err(), "{bad:?} got through");
        }
    }
}
