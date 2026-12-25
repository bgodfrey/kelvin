// Port of the parts of KiCad 10.0.8 thirdparty/argparse/include/argparse/argparse.hpp that kicad-cli uses:
// the help and usage text, the command line parse, and the parse errors.

use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Flag,
    Str(&'static str),
    Int(i64),
    Float(f64),
    Bool(bool),
    List,
    Required,
}

#[derive(Debug, Clone)]
pub struct Arg {
    pub names: Vec<&'static str>,
    pub metavar: &'static str,
    pub help: String,
    pub kind: Kind,
    pub positional: bool,
    pub choices: Option<Vec<String>>,
    pub hidden: bool,
}

fn sorted_names(names: &[&'static str]) -> Vec<&'static str> {
    let mut names = names.to_vec();
    names.sort_by(|a, b| a.len().cmp(&b.len()).then(a.cmp(b)));
    names
}

impl Arg {
    fn new(names: &[&'static str], metavar: &'static str, help: &str, kind: Kind, positional: bool) -> Arg {
        Arg { names: sorted_names(names), metavar, help: help.to_owned(), kind, positional, choices: None, hidden: false }
    }

    pub fn flag(names: &[&'static str], help: &str) -> Arg {
        Arg::new(names, "", help, Kind::Flag, false)
    }

    pub fn string(names: &[&'static str], default: &'static str, metavar: &'static str, help: &str) -> Arg {
        Arg::new(names, metavar, help, Kind::Str(default), false)
    }

    pub fn int(names: &[&'static str], default: i64, metavar: &'static str, help: &str) -> Arg {
        Arg::new(names, metavar, help, Kind::Int(default), false)
    }

    pub fn float(names: &[&'static str], default: f64, metavar: &'static str, help: &str) -> Arg {
        Arg::new(names, metavar, help, Kind::Float(default), false)
    }

    pub fn boolean(names: &[&'static str], default: bool, help: &str) -> Arg {
        Arg::new(names, "", help, Kind::Bool(default), false)
    }

    pub fn list(names: &[&'static str], metavar: &'static str, help: &str) -> Arg {
        Arg::new(names, metavar, help, Kind::List, false)
    }

    pub fn positional(name: &'static str, metavar: &'static str, help: &str) -> Arg {
        Arg::new(&[name], metavar, help, Kind::Required, true)
    }

    pub fn with_choices(mut self, choices: &[&str]) -> Arg {
        self.choices = Some(choices.iter().map(std::string::ToString::to_string).collect());
        self
    }

    pub fn hidden(mut self) -> Arg {
        self.hidden = true;
        self
    }

    pub fn key(&self) -> &'static str {
        self.names.iter().rev().find(|n| n.starts_with("--")).or(self.names.last()).copied().unwrap_or("")
    }

    pub fn takes_value(&self) -> bool {
        !matches!(self.kind, Kind::Flag)
    }

    fn is_repeatable(&self) -> bool {
        self.kind == Kind::List
    }

    fn is_positional_style(&self) -> bool {
        is_positional(self.names[0])
    }

    fn default_repr(&self) -> Option<String> {
        match &self.kind {
            Kind::Str(s) => Some(format!("\"{s}\"")),
            Kind::Int(n) => Some(n.to_string()),
            Kind::Float(n) => Some(cxx_double(*n)),
            Kind::Bool(b) => Some(b.to_string()),
            Kind::List => Some("{}".to_owned()),
            Kind::Flag | Kind::Required => None,
        }
    }

    fn nargs_text(&self) -> &'static str {
        match self.kind {
            Kind::Flag | Kind::Required => "",
            _ => "[nargs=0..1] ",
        }
    }

    fn usage_full(&self) -> String {
        let mut text = self.names.join("/");
        if self.takes_value() {
            text.push(' ');
            text.push_str(if self.metavar.is_empty() { "VAR" } else { self.metavar });
        }
        text
    }

    fn inline_usage(&self) -> String {
        let longest = self.names.iter().fold(self.names[0], |best, name| if name.len() > best.len() { name } else { best });
        let mut text = format!("[{longest}");
        if self.takes_value() {
            text.push(' ');
            text.push_str(if self.metavar.is_empty() { "VAR" } else { self.metavar });
        }
        text.push(']');
        if self.is_repeatable() {
            text.push_str("...");
        }
        text
    }

    fn arguments_length(&self) -> usize {
        let names_size: usize = self.names.iter().map(|n| n.len()).sum();
        if self.is_positional_style() {
            if !self.metavar.is_empty() {
                return 2 + self.metavar.len();
            }
            return 2 + names_size + (self.names.len() - 1);
        }
        2 + names_size + 2 * (self.names.len() - 1)
    }

    fn help_entry(&self, width: usize) -> String {
        let mut name = String::from("  ");
        if self.is_positional_style() {
            if self.metavar.is_empty() {
                name.push_str(&self.names.join(" "));
            } else {
                name.push_str(self.metavar);
            }
        } else {
            name.push_str(&self.names.join(", "));
        }
        let name_length = name.len();
        let mut out = format!("{name:<width$}");
        let padding = format!("{:<width$}", " ".repeat(name_length));
        let mut lines = self.help.split('\n').peekable();
        let mut first = true;
        while let Some(line) = lines.next() {
            let last = lines.peek().is_none();
            if first {
                out.push_str("  ");
            } else {
                out.push_str(&padding);
                out.push_str("  ");
            }
            out.push_str(line);
            if !last {
                out.push('\n');
            }
            first = false;
        }
        if !self.help.is_empty() {
            out.push(' ');
        }
        out.push_str(self.nargs_text());
        let mut add_space = false;
        if let Some(default) = self.default_repr() {
            write!(out, "[default: {default}]").expect("writing to a String");
            add_space = true;
        }
        if self.is_repeatable() {
            if add_space {
                out.push(' ');
            }
            out.push_str("[may be repeated]");
        }
        out.push('\n');
        out
    }
}

#[derive(Debug, Clone)]
pub struct Command {
    pub name: &'static str,
    pub description: String,
    pub arguments: Vec<Arg>,
    pub subcommands: Vec<Command>,
    pub action: Action,
}

#[derive(Debug, Clone, Copy)]
pub enum Action {
    Group,
    Version,
    Job(crate::cli::JobBuilder),
}

impl Command {
    pub fn group(name: &'static str, description: &str, subcommands: Vec<Command>) -> Command {
        let mut command = Command::new(name, description, Action::Group, Vec::new());
        command.subcommands = subcommands;
        command
    }

    pub fn new(name: &'static str, description: &str, action: Action, arguments: Vec<Arg>) -> Command {
        let mut all = vec![Arg::flag(&["-h", "--help"], "Shows help message and exits")];
        all.extend(arguments);
        Command { name, description: description.to_owned(), arguments: all, subcommands: Vec::new(), action }
    }

    pub fn find(&self, name: &str) -> Option<&Command> {
        self.subcommands.iter().find(|c| c.name == name)
    }

    pub fn argument(&self, key: &str) -> Option<&Arg> {
        self.arguments.iter().find(|a| a.key() == key || a.names.contains(&key))
    }

    fn positionals(&self) -> impl Iterator<Item = (usize, &Arg)> {
        self.arguments.iter().enumerate().filter(|(_, a)| a.positional)
    }

    fn name_map(&self) -> BTreeMap<&'static str, usize> {
        let mut map = BTreeMap::new();
        for (index, arg) in self.arguments.iter().enumerate() {
            for name in &arg.names {
                map.insert(*name, index);
            }
        }
        map
    }

    fn sorted_subcommands(&self) -> Vec<&Command> {
        let mut subs: Vec<&Command> = self.subcommands.iter().collect();
        subs.sort_by_key(|c| c.name);
        subs
    }

    pub fn usage(&self, path: &str) -> String {
        let mut line = format!("Usage: {path}");
        for arg in self.arguments.iter().filter(|a| !a.positional && !a.hidden) {
            line.push(' ');
            line.push_str(&arg.inline_usage());
        }
        for (_, arg) in self.positionals() {
            line.push(' ');
            line.push_str(if arg.metavar.is_empty() { arg.names[0] } else { arg.metavar });
        }
        let subs = self.sorted_subcommands();
        if !subs.is_empty() {
            let names: Vec<&str> = subs.iter().map(|c| c.name).collect();
            write!(line, " {{{}}}", names.join(",")).expect("writing to a String");
        }
        line
    }

    pub fn help(&self, path: &str) -> String {
        let map = self.name_map();
        let width = if map.is_empty() {
            0
        } else {
            let arguments = self.arguments.iter().filter(|arg| !arg.hidden).map(Arg::arguments_length).max().unwrap_or(0);
            let commands = self.subcommands.iter().map(|c| c.name.len()).max().unwrap_or(0);
            arguments.max(commands)
        };
        let mut out = format!("{}\n\n", self.usage(path));
        if !self.description.is_empty() {
            out.push_str(&self.description);
            out.push_str("\n\n");
        }
        let has_positionals = self.positionals().next().is_some();
        if has_positionals {
            out.push_str("Positional arguments:\n");
            for (_, arg) in self.positionals() {
                out.push_str(&arg.help_entry(width));
            }
        }
        let optionals: Vec<&Arg> = self.arguments.iter().filter(|a| !a.positional && !a.hidden).collect();
        if !optionals.is_empty() {
            out.push_str(if has_positionals { "\n" } else { "" });
            out.push_str("Optional arguments:\n");
            for arg in &optionals {
                out.push_str(&arg.help_entry(width));
            }
        }
        let subs = self.sorted_subcommands();
        if !subs.is_empty() {
            out.push_str(if !has_positionals && optionals.is_empty() { "" } else { "\n" });
            out.push_str("Subcommands:\n");
            for sub in subs {
                writeln!(out, "  {:<w$} {}", sub.name, sub.description, w = width.saturating_sub(2)).expect("writing to a String");
            }
        }
        out
    }
}

fn cxx_double(value: f64) -> String {
    if value == value.trunc() && value.abs() < 1e6 {
        return format!("{}", value as i64);
    }
    let text = format!("{value:.5e}");
    let (mantissa, exponent) = text.split_once('e').expect("{:e} writes an exponent");
    let exponent: i32 = exponent.parse().expect("exponent is an integer");
    if (-5..6).contains(&exponent) {
        let digits = (5 - exponent).max(0) as usize;
        let fixed = format!("{value:.digits$}");
        return fixed.trim_end_matches('0').trim_end_matches('.').to_owned();
    }
    format!("{}e{}{:02}", mantissa.trim_end_matches('0').trim_end_matches('.'), if exponent < 0 { '-' } else { '+' }, exponent.abs())
}

fn is_decimal_literal(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    let digits = |from: usize| bytes[from..].iter().take_while(|b| b.is_ascii_digit()).count();
    let integer = digits(index);
    index += integer;
    let mut fraction = 0;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        fraction = digits(index);
        index += fraction;
    }
    if integer == 0 && fraction == 0 {
        return false;
    }
    if matches!(bytes.get(index), Some(b'e' | b'E')) {
        index += 1;
        if matches!(bytes.get(index), Some(b'+' | b'-')) {
            index += 1;
        }
        let exponent = digits(index);
        if exponent == 0 {
            return false;
        }
        index += exponent;
    }
    index == bytes.len()
}

pub fn is_positional(name: &str) -> bool {
    match name.strip_prefix('-') {
        None => true,
        Some("") => true,
        Some(rest) => is_decimal_literal(rest),
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArgState {
    pub used: bool,
    pub values: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Parsed {
    pub states: Vec<ArgState>,
}

#[derive(Debug, PartialEq)]
pub struct ParseError {
    pub message: String,
    pub chain: Vec<&'static str>,
}

pub struct ParseResult<'a> {
    pub chain: Vec<&'a Command>,
    pub parsed: Vec<Parsed>,
}

pub(super) fn levenshtein(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut previous = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let current = row[j];
            row[j] = if a[i - 1] == b[j - 1] { previous } else { 1 + row[j].min(row[j - 1]).min(previous) };
            previous = current;
        }
    }
    row[b.len()]
}

pub fn parse_int(text: &str) -> Result<i64, String> {
    let (radix, digits, label) = if let Some(rest) = text.strip_prefix("0x").or(text.strip_prefix("0X")) {
        (16, rest, "hexadecimal")
    } else if let Some(rest) = text.strip_prefix("0b").or(text.strip_prefix("0B")) {
        (2, rest, "binary")
    } else if text.len() > 1 && text.starts_with('0') {
        (8, &text[1..], "octal")
    } else {
        (10, text, "decimal integer")
    };
    let valid = digits.strip_prefix('-').unwrap_or(digits);
    let prefix_length = valid.chars().take_while(|c| c.is_digit(radix)).count();
    let reason = if prefix_length == valid.len() && !valid.is_empty() && !digits.starts_with('+') {
        match i64::from_str_radix(digits, radix) {
            Ok(value) => return Ok(value),
            Err(_) => format!("'{text}' not representable"),
        }
    } else if prefix_length > 0 && !digits.starts_with('+') {
        format!("pattern '{digits}' does not match to the end")
    } else {
        format!("pattern '{digits}' not found")
    };
    Err(format!("Failed to parse '{text}' as {label}: {reason}"))
}

pub fn parse_float(text: &str) -> Result<f64, String> {
    let fail = |reason: String| Err(format!("Failed to parse '{text}' as number: {reason}"));
    if text.starts_with("0x") || text.starts_with("0X") {
        return Err("chars_format::general does not parse hexfloat".to_owned());
    }
    if text.starts_with("0b") || text.starts_with("0B") {
        return Err("chars_format::general does not parse binfloat".to_owned());
    }
    if text.chars().next().is_none_or(|c| c.is_whitespace() || c == '+') {
        return fail(format!("pattern '{text}' not found"));
    }
    match text.parse::<f64>() {
        Ok(value) => Ok(value),
        Err(_) => {
            let body = text.strip_prefix('-').unwrap_or(text);
            let mut prefix = 0;
            let bytes = body.as_bytes();
            while prefix < bytes.len() && (bytes[prefix].is_ascii_digit() || bytes[prefix] == b'.') {
                prefix += 1;
            }
            if prefix > 0 { fail(format!("pattern '{text}' does not match to the end")) } else { fail(format!("pattern '{text}' not found")) }
        }
    }
}

fn preprocess(command: &Command, raw: &[String]) -> Vec<String> {
    let map = command.name_map();
    let mut out = Vec::with_capacity(raw.len());
    for arg in raw {
        if !map.contains_key(arg.as_str()) && arg.starts_with("--") {
            if let Some(position) = arg.find('=') {
                if map.contains_key(&arg[..position]) {
                    out.push(arg[..position].to_string());
                    out.push(arg[position + 1..].to_string());
                    continue;
                }
            }
        }
        out.push(arg.clone());
    }
    out
}

fn consume(arg: &Arg, state: &mut ArgState, args: &[String], start: usize, used_name: &str) -> Result<usize, String> {
    if !arg.is_repeatable() && state.used {
        return Err(format!("Duplicate argument {used_name}"));
    }
    if !arg.takes_value() {
        state.used = true;
        return Ok(start);
    }
    let positional_required = arg.kind == Kind::Required;
    let (minimum, maximum) = if positional_required { (1, 1) } else { (0, 1) };
    let mut limit = args.len();
    let mut count = maximum;
    if let Some(choices) = &arg.choices {
        let mut passed = 0;
        for value in &args[start..] {
            if choices.contains(value) {
                passed += 1;
                continue;
            }
            if passed >= minimum && passed <= maximum {
                break;
            }
            return Err(format!("Invalid argument \"{value}\" - allowed options: {{{}}}", choices.join(", ")));
        }
        count = passed;
    }
    if count == 0 {
        state.used = true;
        return Ok(start);
    }
    if args.len() - start >= minimum {
        limit = limit.min(start + count);
        if let Some(offset) = args[start..limit].iter().position(|a| !is_positional(a)) {
            limit = start + offset;
        }
        if limit - start < minimum {
            return Err(format!("Too few arguments for '{used_name}'."));
        }
        for value in &args[start..limit] {
            match arg.kind {
                Kind::Int(_) => {
                    parse_int(value)?;
                }
                Kind::Float(_) => {
                    parse_float(value)?;
                }
                _ => {}
            }
            state.values.push(value.clone());
        }
        state.used = true;
        return Ok(limit);
    }
    if !positional_required {
        state.used = true;
        return Ok(start);
    }
    Err(format!("Too few arguments for '{used_name}'."))
}

pub fn parse<'a>(root: &'a Command, argv: &[String]) -> Result<ParseResult<'a>, ParseError> {
    let mut result = ParseResult { chain: vec![root], parsed: Vec::new() };
    parse_level(&mut result, argv).map_err(|message| ParseError { message, chain: result.chain.iter().map(|c| c.name).collect() })?;
    Ok(result)
}

fn parse_level(result: &mut ParseResult<'_>, raw: &[String]) -> Result<(), String> {
    let command = *result.chain.last().expect("the chain always has the command being parsed");
    let args = preprocess(command, raw);
    let map = command.name_map();
    let mut states = vec![ArgState::default(); command.arguments.len()];
    let positional_indices: Vec<usize> = command.positionals().map(|(i, _)| i).collect();
    let mut next_positional = 0;
    let mut index = 1;
    while index < args.len() {
        let current = &args[index];
        if is_positional(current) {
            let Some(&slot) = positional_indices.get(next_positional) else {
                if let Some(sub) = command.find(current) {
                    result.parsed.push(Parsed { states });
                    result.chain.push(sub);
                    return parse_level(result, &args[index..]);
                }
                if positional_indices.is_empty() {
                    if !command.subcommands.is_empty() {
                        let nearest = command
                            .sorted_subcommands()
                            .iter()
                            .map(|c| (levenshtein(c.name, current), c.name))
                            .fold((usize::MAX, ""), |best, c| if c.0 < best.0 { c } else { best });
                        return Err(format!("Failed to parse '{current}', did you mean '{}'", nearest.1));
                    }
                    for (i, option) in command.arguments.iter().enumerate() {
                        if option.takes_value() && !states[i].used {
                            return Err(format!("Zero positional arguments expected, did you mean {}", option.usage_full()));
                        }
                    }
                    return Err("Zero positional arguments expected".to_owned());
                }
                return Err(format!("Maximum number of positional arguments exceeded, failed to parse '{current}'"));
            };
            next_positional += 1;
            index = consume(&command.arguments[slot], &mut states[slot], &args, index, "")?;
            continue;
        }
        if let Some(&slot) = map.get(current.as_str()) {
            index = consume(&command.arguments[slot], &mut states[slot], &args, index + 1, current)?;
        } else if current.len() > 1 && current.starts_with('-') && !current[1..].starts_with('-') {
            index += 1;
            for letter in current[1..].chars() {
                let name = format!("-{letter}");
                let Some(&slot) = map.get(name.as_str()) else {
                    return Err(format!("Unknown argument: {current}"));
                };
                index = consume(&command.arguments[slot], &mut states[slot], &args, index, &name)?;
            }
        } else {
            return Err(format!("Unknown argument: {current}"));
        }
    }
    for &slot in &positional_indices {
        if states[slot].values.is_empty() {
            return Err(format!("{}: 1 argument(s) expected. 0 provided.", command.arguments[slot].names[0]));
        }
    }
    result.parsed.push(Parsed { states });
    Ok(())
}

impl Parsed {
    pub fn empty(command: &Command) -> Parsed {
        Parsed { states: vec![ArgState::default(); command.arguments.len()] }
    }
}
