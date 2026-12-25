// Port of KiCad 10.0.8 common/text_eval/text_eval_parser.cpp (EVAL_VISITOR, EVAL_VISITOR::evaluateFunction,
// DOC_PROCESSOR::Process).

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::Path;

use super::date;
use super::parser::{Doc, Node};
use super::value::{Op, Value, arithmetic_op, concat_strings, to_char, to_double, to_string};
use super::vcs;

pub type VariableCallback<'a> = dyn Fn(&str) -> Result<Value, String> + 'a;

pub struct EvalVisitor<'a> {
    pub callback: Option<&'a VariableCallback<'a>>,
    pub vcs_context: &'a Path,
}

fn random_unit() -> f64 {
    let bits = RandomState::new().build_hasher().finish();
    (bits >> 11) as f64 / (1u64 << 53) as f64
}

fn fixed(value: f64, decimals: i32) -> Result<String, String> {
    let decimals = usize::try_from(decimals).map_err(|_| "negative precision".to_string())?;
    Ok(format!("{value:.decimals$}"))
}

fn split_at_char(text: &str, separator: char, last: bool, before: bool) -> String {
    let found = if last { text.rfind(separator) } else { text.find(separator) };
    match found {
        Some(index) if before => text[..index].to_string(),
        Some(index) => text[index + separator.len_utf8()..].to_string(),
        None if before == last => String::new(),
        None => text.to_string(),
    }
}

fn binary_op(left: Value, op: Op, right: Value) -> Result<Value, String> {
    if op == Op::Add && (matches!(left, Value::Text(_)) || matches!(right, Value::Text(_))) {
        return Ok(concat_strings(&left, &right));
    }
    if let (Op::Eq | Op::Ne, Value::Text(l), Value::Text(r)) = (op, &left, &right) {
        let equal = l == r;
        return Ok(Value::Number(if equal == (op == Op::Eq) { 1.0 } else { 0.0 }));
    }
    arithmetic_op(&left, &right, op)
}

impl EvalVisitor<'_> {
    pub fn evaluate(&self, node: &Node) -> Result<Value, String> {
        match node {
            Node::Number(value) => Ok(Value::Number(*value)),
            Node::Str(text) => Ok(Value::Text(text.clone())),
            Node::Var(name) => match self.callback {
                Some(callback) => callback(name),
                None => Err(format!("No variable resolver configured for: {name}")),
            },
            Node::BinOp(..) => {
                let mut spine = Vec::new();
                let mut leftmost = node;
                while let Node::BinOp(left, op, right) = leftmost {
                    spine.push((*op, right.as_ref()));
                    leftmost = left;
                }
                let mut value = self.evaluate(leftmost)?;
                for (op, right) in spine.into_iter().rev() {
                    let right = self.evaluate(right)?;
                    value = binary_op(value, op, right)?;
                }
                Ok(value)
            }
            Node::Function(name, args) => self.evaluate_function(name, args),
            Node::Text(_) | Node::Calc(_) => Err("Cannot evaluate this node type".to_string()),
        }
    }

    fn evaluate_function(&self, name: &str, args: &[Node]) -> Result<Value, String> {
        if args.is_empty() {
            match name {
                "today" => return Ok(Value::Number(f64::from(date::current_days()))),
                "now" => return Ok(Value::Number(date::current_timestamp())),
                "random" => return Ok(Value::Number(random_unit())),
                _ => {}
            }
        }

        let values = args.iter().map(|arg| self.evaluate(arg)).collect::<Result<Vec<Value>, String>>()?;
        let argc = values.len();
        let number_or = |index: usize, default: f64| -> f64 {
            values.get(index).and_then(|value| to_double(value).ok()).unwrap_or(default)
        };
        let string_or = |index: usize, default: &str| -> String { values.get(index).map_or_else(|| default.to_string(), to_string) };
        let text = |value: String| Ok(Value::Text(value));
        let vcs_result = |value: String| Ok(Value::Text(if value.is_empty() { "<unknown>".to_string() } else { value }));
        let context = self.vcs_context;

        match (name, values.as_slice()) {
            ("format" | "fixed", [value, ..]) => return text(fixed(to_double(value)?, number_or(1, 2.0) as i32)?),
            ("currency", [amount, ..]) => return text(format!("{}{}", string_or(1, "$"), fixed(to_double(amount)?, 2)?)),
            ("dateformat", [days, ..]) => return text(date::format_date(to_double(days)? as i32, &string_or(1, "ISO"))),
            ("datestring", [date_text]) => {
                let date_text = to_string(date_text);
                return match date::parse_date(&date_text) {
                    Some(days) => Ok(Value::Number(f64::from(days))),
                    None => Err(format!("Invalid date format: {date_text}")),
                };
            }
            ("weekdayname", [days]) => return text(date::weekday_name(to_double(days)? as i32)),
            ("timeformat", [timestamp, ..]) => return text(date::format_time(to_double(timestamp)?, &string_or(1, "ISO"))),
            ("vcsidentifier", [] | [_]) => return vcs_result(vcs::commit_hash(context, ".", number_or(0, 40.0) as i32)),
            ("vcsnearestlabel", [] | [_] | [_, _]) => {
                return vcs_result(vcs::nearest_tag(context, &string_or(0, ""), number_or(1, 0.0) != 0.0));
            }
            ("vcslabeldistance", [] | [_] | [_, _]) => {
                return text(vcs::distance_from_tag(context, &string_or(0, ""), number_or(1, 0.0) != 0.0).to_string());
            }
            ("vcsdirty", [] | [_]) => return text(if vcs::is_dirty(context, number_or(0, 0.0) != 0.0) { "1" } else { "0" }.to_string()),
            ("vcsdirtysuffix", [] | [_] | [_, _]) => {
                let dirty = vcs::is_dirty(context, number_or(1, 0.0) != 0.0);
                return text(if dirty { string_or(0, "-dirty") } else { String::new() });
            }
            ("vcsauthor", []) => return vcs_result(vcs::signature(context, ".", false, false)),
            ("vcsauthoremail", []) => return vcs_result(vcs::signature(context, ".", false, true)),
            ("vcscommitter", []) => return vcs_result(vcs::signature(context, ".", true, false)),
            ("vcscommitteremail", []) => return vcs_result(vcs::signature(context, ".", true, true)),
            ("vcsbranch", []) => return vcs_result(vcs::branch(context)),
            ("vcscommitdate", [] | [_]) => return vcs_date(context, ".", &string_or(0, "ISO")),
            ("vcsfileidentifier", [path] | [path, _]) => {
                return vcs_result(vcs::commit_hash(context, &to_string(path), number_or(1, 40.0) as i32));
            }
            ("vcsfileauthor", [path]) => return vcs_result(vcs::signature(context, &to_string(path), false, false)),
            ("vcsfileauthoremail", [path]) => return vcs_result(vcs::signature(context, &to_string(path), false, true)),
            ("vcsfilecommitter", [path]) => return vcs_result(vcs::signature(context, &to_string(path), true, false)),
            ("vcsfilecommitteremail", [path]) => return vcs_result(vcs::signature(context, &to_string(path), true, true)),
            ("vcsfilecommitdate", [path] | [path, _]) => return vcs_date(context, &to_string(path), &string_or(1, "ISO")),
            ("upper", [value]) => return text(to_string(value).to_ascii_uppercase()),
            ("lower", [value]) => return text(to_string(value).to_ascii_lowercase()),
            ("concat", [_, _, ..]) => return text(values.iter().map(to_string).collect()),
            ("beforefirst", [value, at]) => return text(split_at_char(&to_string(value), to_char(at), false, true)),
            ("beforelast", [value, at]) => return text(split_at_char(&to_string(value), to_char(at), true, true)),
            ("afterfirst", [value, at]) => return text(split_at_char(&to_string(value), to_char(at), false, false)),
            ("afterlast", [value, at]) => return text(split_at_char(&to_string(value), to_char(at), true, false)),
            ("if", [condition, then, otherwise]) => return Ok(if to_double(condition)? != 0.0 { then.clone() } else { otherwise.clone() }),
            ("enearest" | "eup" | "edown", [value] | [value, _]) => {
                let value = to_double(value)?;
                let series = string_or(1, "E24");
                let found = match name {
                    "enearest" => date::find_nearest(value, &series),
                    "eup" => date::find_up(value, &series),
                    _ => date::find_down(value, &series),
                };
                return found.map(Value::Number).ok_or_else(|| format!("Invalid E-series: {series}"));
            }
            _ => {}
        }

        let numbers = values.iter().map(to_double).collect::<Result<Vec<f64>, String>>()?;
        let sum = || numbers.iter().fold(0.0, |sum, n| sum + n);
        Ok(Value::Number(match (name, numbers.as_slice()) {
            ("abs", &[n]) => n.abs(),
            ("sum", &[_, ..]) => sum(),
            ("round", &[n, ref precision @ ..]) => {
                let precision = precision.first().map_or(0, |&digits| digits as i32);
                let multiplier = 10f64.powf(f64::from(precision));
                (n * multiplier).round() / multiplier
            }
            ("sqrt", &[n]) if n < 0.0 => return Err("Square root of negative number".to_string()),
            ("sqrt", &[n]) => n.sqrt(),
            ("pow", &[base, exponent]) => base.powf(exponent),
            ("floor", &[n]) => n.floor(),
            ("ceil", &[n]) => n.ceil(),
            ("min", &[first, ref rest @ ..]) => rest.iter().fold(first, |min, &n| if n < min { n } else { min }),
            ("max", &[first, ref rest @ ..]) => rest.iter().fold(first, |max, &n| if max < n { n } else { max }),
            ("avg", &[_, ..]) => sum() / argc as f64,
            ("shunt", &[a, b]) => {
                let sum = a + b;
                if sum > 0.0 { a * b / sum } else { 0.0 }
            }
            ("db", &[n]) if n <= 0.0 => return Err("db() argument must be positive".to_string()),
            ("db", &[n]) => 10.0 * n.log10(),
            ("dbv", &[n]) if n <= 0.0 => return Err("dbv() argument must be positive".to_string()),
            ("dbv", &[n]) => 20.0 * n.log10(),
            ("fromdb", &[n]) => 10f64.powf(n / 10.0),
            ("fromdbv", &[n]) => 10f64.powf(n / 20.0),
            _ => return Err(format!("Unknown function: {name} with {argc} arguments")),
        }))
    }
}

fn vcs_date(context: &Path, path: &str, format: &str) -> Result<Value, String> {
    let timestamp = vcs::commit_timestamp(context, path);
    if timestamp == 0 {
        return Ok(Value::Text("<unknown>".to_string()));
    }
    Ok(Value::Text(date::format_date((timestamp / (24 * 3600)) as i32, format)))
}

pub fn process(doc: &Doc, visitor: &EvalVisitor) -> (String, bool) {
    let mut result = String::new();
    let mut had_errors = false;
    for node in &doc.nodes {
        match node {
            Node::Text(text) => result.push_str(text),
            Node::Calc(expression) => match visitor.evaluate(expression) {
                Ok(value) => result.push_str(&to_string(&value)),
                Err(_) => had_errors = true,
            },
            _ => {
                result.push_str("[Unknown node type]");
                had_errors = true;
            }
        }
    }
    (result, had_errors)
}
