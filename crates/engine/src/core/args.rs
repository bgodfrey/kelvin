use super::FileArg;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::geom::V2;
use crate::kiid::Kiid;

use super::commands::find_command;
use super::commit::Commit;
use super::design::{Design, DocId};
use super::sch_create::screen_document;
use super::typed_items::{ADD_TYPED, REPLACE_TYPED};
use super::{Call, CommandError, pcb_route_contract};

pub const PROBLEMS_SHOWN: usize = 8;
const ECHOED_CHARS: usize = 40;
const KEY_CHARS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    UnknownKey,
    Missing,
    WrongType,
    InvalidValue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub path: String,
    pub reason: ProblemKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub got: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed: Vec<String>,
    #[serde(skip)]
    pub argument: String,
    #[serde(skip)]
    pub said: String,
}

impl Problem {
    pub fn new(path: &str, reason: ProblemKind, said: impl Into<String>) -> Problem {
        Problem { path: path.to_string(), reason, got: None, expected: None, allowed: Vec::new(), argument: path.to_string(), said: said.into() }
    }

    pub fn under(mut self, prefix: &str) -> Problem {
        self.path = format!("{prefix}.{}", self.path);
        self
    }

    pub(super) fn expecting(mut self, expected: &str) -> Problem {
        self.expected = Some(expected.to_string());
        self
    }

    fn got(mut self, value: &Value) -> Problem {
        self.got = Some(json_type(value).to_string());
        self
    }

    pub(super) fn allowing<S: ToString>(mut self, allowed: &[S]) -> Problem {
        self.allowed = allowed.iter().map(ToString::to_string).collect();
        self
    }
}

pub fn problem_sentences(problems: &[Problem]) -> String {
    let mut sentences: Vec<String> = problems.iter().take(PROBLEMS_SHOWN).map(|problem| format!("The argument '{}': {}.", problem.path, problem.said.trim_end_matches('.'))).collect();
    if problems.len() > PROBLEMS_SHOWN {
        sentences.push(format!("{} more argument problems are not shown.", problems.len() - PROBLEMS_SHOWN));
    }
    sentences.join(" ")
}

pub fn call_problems(call: &Call) -> Vec<Problem> {
    match call.command.as_str() {
        ADD_TYPED | REPLACE_TYPED => Vec::new(),
        "board.autoroute" => pcb_route_contract::parse(&call.args).err().map(|error| error.problems()).unwrap_or_default(),
        name => find_command(name).and_then(|def| Args::collect(def.args, &call.args).err()).unwrap_or_default(),
    }
}

pub(crate) fn nearest_name<'a>(key: &str, accepted: &[&'a str]) -> Option<&'a str> {
    let plain = |name: &str| name.to_ascii_lowercase().replace('_', "");
    let wanted = plain(key);
    let only = |fits: &dyn Fn(&str) -> bool| {
        let mut found = accepted.iter().copied().filter(|name| fits(name));
        found.next().filter(|_| found.next().is_none())
    };
    only(&|name| plain(name) == wanted)
        .or_else(|| only(&|name| wanted.len() >= 3 && plain(name).starts_with(&wanted) || name.len() >= 4 && wanted.starts_with(&plain(name))))
        .or_else(|| accepted.iter().copied().filter(|name| key.ends_with(&format!("_{name}"))).max_by_key(|name| name.len()))
        .or_else(|| only(&|name| wanted.len() >= 4 && one_edit(wanted.as_bytes(), plain(name).as_bytes())))
}

fn one_edit(a: &[u8], b: &[u8]) -> bool {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[start..], &b[start..]);
    match (a.len(), b.len()) {
        (0, 0) => true,
        (x, y) if x == y => a[1..] == b[1..] || x > 1 && a[0] == b[1] && a[1] == b[0] && a[2..] == b[2..],
        (x, y) if x == y + 1 => a[1..] == *b,
        (x, y) if x + 1 == y => *a == b[1..],
        _ => false,
    }
}

pub(super) fn meant<'a>(key: &str, object: &Map<String, Value>, accepted: &[&'a str], required: &[&'a str]) -> String {
    let free: Vec<&str> = accepted.iter().copied().filter(|name| !object.contains_key(*name)).collect();
    let alone = object.keys().filter(|key| !accepted.contains(&key.as_str())).count() == 1;
    let mut missing = required.iter().copied().filter(|name| !object.contains_key(*name));
    let only_missing = missing.next().filter(|_| alone && missing.next().is_none());
    nearest_name(key, &free).or(only_missing).map_or_else(String::new, |name| {
        let unit = if key.strip_suffix("_mm") == Some(name) { " It has no _mm form; check its unit" } else { "" };
        format!(" (did you mean {name}?{unit})")
    })
}

pub fn json_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn found(value: &Value) -> String {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => value.to_string(),
        Value::String(_) => "a string".to_string(),
        Value::Array(list) => format!("an array of {}", list.len()),
        Value::Object(_) => "an object".to_string(),
    }
}

fn echoed(text: &str, quote: char) -> String {
    let length = text.chars().count();
    if length > ECHOED_CHARS || text.chars().any(char::is_control) {
        format!("a string of {length} characters")
    } else {
        format!("{quote}{text}{quote}")
    }
}

fn clipped(key: &str) -> String {
    key.chars().filter(|ch| !ch.is_control()).take(KEY_CHARS).collect()
}

fn wrong(expected: &str, value: &Value) -> Vec<Problem> {
    vec![Problem::new("", ProblemKind::WrongType, format!("expected {expected}, found {}", found(value))).expecting(expected).got(value)]
}

fn invalid(said: String, expected: &str) -> Vec<Problem> {
    vec![Problem::new("", ProblemKind::InvalidValue, said).expecting(expected)]
}

fn each<T>(list: &[Value], parse: impl Fn(&Value) -> Result<T, Vec<Problem>>) -> Result<Vec<T>, Vec<Problem>> {
    let mut items = Vec::with_capacity(list.len());
    let mut problems = Vec::new();
    for (index, value) in list.iter().enumerate() {
        match parse(value) {
            Ok(item) => items.push(item),
            Err(found) => problems.extend(found.into_iter().map(|mut problem| {
                problem.path = format!("[{index}]{}", problem.path);
                problem
            })),
        }
    }
    if problems.is_empty() { Ok(items) } else { Err(problems) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgKind {
    Id,
    Ids,
    Text,
    Texts,
    Integer,
    Length,
    Box,
    Json,
    Bool,
    Point,
    Points,
    Anchor,
    Anchors,
    Angle,
    FieldEdits,
    Number,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldEdit {
    pub reference: String,
    pub field: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Anchor {
    Point([i64; 2]),
    Pin { symbol: String, pin: String },
}

#[derive(Debug, Clone, Copy)]
pub struct ArgDef {
    pub name: &'static str,
    pub kind: ArgKind,
    pub required: bool,
    pub default: Option<&'static str>,
    pub description: &'static str,
    pub values: &'static [&'static str],
    pub file: Option<FileArg>,
}

impl ArgDef {
    pub const fn new(name: &'static str, kind: ArgKind, description: &'static str) -> ArgDef {
        ArgDef { name, kind, required: false, default: None, description, values: &[], file: None }
    }

    pub const fn required(self) -> ArgDef {
        ArgDef { required: true, ..self }
    }

    pub const fn default(self, json: &'static str) -> ArgDef {
        ArgDef { default: Some(json), ..self }
    }

    pub const fn values(self, values: &'static [&'static str]) -> ArgDef {
        ArgDef { values, ..self }
    }

    pub const fn file(self, role: FileArg) -> ArgDef {
        ArgDef { file: Some(role), ..self }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum ArgValue {
    Id(Kiid),
    Ids(Vec<Kiid>),
    Text(String),
    Texts(Vec<String>),
    Integer(i64),
    Length(i32),
    Box([i64; 4]),
    Json(Value),
    Bool(bool),
    Point([i64; 2]),
    Points(Vec<[i64; 2]>),
    Anchor(Anchor),
    Anchors(Vec<Anchor>),
    FieldEdits(Vec<FieldEdit>),
    Number(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Args {
    values: Vec<(&'static str, Option<ArgValue>)>,
}

impl Args {
    pub fn parse(defs: &'static [ArgDef], json: &Value) -> Result<Args, CommandError> {
        Args::collect(defs, json).map_err(CommandError::from_problems)
    }

    fn collect(defs: &'static [ArgDef], json: &Value) -> Result<Args, Vec<Problem>> {
        let empty = Map::new();
        let object = match json {
            Value::Null => &empty,
            Value::Object(object) => object,
            _ => {
                let problem = Problem::new("args", ProblemKind::WrongType, "the arguments are a JSON object").expecting("an object").got(json);
                return Err(vec![problem]);
            }
        };
        let names: Vec<&str> = defs.iter().map(|def| def.name).collect();
        let required: Vec<&str> = defs.iter().filter(|def| def.required).map(|def| def.name).collect();
        let takes = if names.is_empty() { "it takes no arguments".to_string() } else { format!("it takes {}", names.join(", ")) };
        let mut problems: Vec<Problem> = object
            .keys()
            .filter(|key| !names.contains(&key.as_str()))
            .enumerate()
            .map(|(index, key)| {
                let mut said = format!("the command has no argument of this name{}", meant(key, object, &names, &required));
                if index == 0 {
                    said = format!("{said}; {takes}");
                }
                Problem::new(&clipped(key), ProblemKind::UnknownKey, said)
            })
            .collect();
        if let Some(first) = problems.first_mut() {
            first.allowed = names.iter().map(ToString::to_string).collect();
        }
        let mut values = Vec::with_capacity(defs.len());
        for def in defs {
            let given = object.get(def.name).filter(|value| def.kind == ArgKind::Json || !value.is_null());
            let default = def.default.map(|text| serde_json::from_str(text).expect("a default is valid JSON"));
            match given.or(default.as_ref()) {
                Some(value) => match parse_value(def, value) {
                    Ok(value) => values.push((def.name, Some(value))),
                    Err(found) => problems.extend(found.into_iter().map(|mut problem| {
                        problem.path = format!("{}{}", def.name, problem.path);
                        problem.argument = def.name.to_string();
                        problem
                    })),
                },
                None if def.required => problems.push(Problem::new(def.name, ProblemKind::Missing, "the argument is required")),
                None => values.push((def.name, None)),
            }
        }
        if problems.is_empty() { Ok(Args { values }) } else { Err(problems) }
    }

    fn get(&self, name: &str) -> Option<&ArgValue> {
        self.values.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("no argument `{name}` in the table")).1.as_ref()
    }

    fn read<'a, T>(&'a self, name: &str, wanted: &str, of: impl FnOnce(&'a ArgValue) -> Option<T>) -> Option<T> {
        self.get(name).map(|value| of(value).unwrap_or_else(|| panic!("argument `{name}` is {value:?}, not {wanted}")))
    }

    pub fn declares(&self, name: &str) -> bool {
        self.values.iter().any(|(n, _)| *n == name)
    }

    pub fn opt_text(&self, name: &str) -> Option<&str> {
        self.read(name, "text", |value| if let ArgValue::Text(text) = value { Some(text.as_str()) } else { None })
    }

    pub fn text(&self, name: &str) -> &str {
        given(name, self.opt_text(name))
    }

    pub fn opt_int(&self, name: &str) -> Option<i64> {
        self.read(name, "an integer", |value| if let ArgValue::Integer(number) = value { Some(*number) } else { None })
    }

    pub fn int(&self, name: &str) -> i64 {
        given(name, self.opt_int(name))
    }

    pub fn opt_json(&self, name: &str) -> Option<&Value> {
        self.read(name, "a JSON value", |value| if let ArgValue::Json(json) = value { Some(json) } else { None })
    }

    pub fn json(&self, name: &str) -> &Value {
        given(name, self.opt_json(name))
    }

    pub fn opt_number(&self, name: &str) -> Option<f64> {
        self.read(name, "a number", |value| if let ArgValue::Number(number) = value { Some(*number) } else { None })
    }

    pub fn number(&self, name: &str) -> f64 {
        given(name, self.opt_number(name))
    }

    pub fn opt_box(&self, name: &str) -> Option<[i64; 4]> {
        self.read(name, "a box", |value| if let ArgValue::Box(corners) = value { Some(*corners) } else { None })
    }

    pub fn opt_length(&self, name: &str) -> Option<i32> {
        self.read(name, "a length", |value| if let ArgValue::Length(length) = value { Some(*length) } else { None })
    }

    pub fn length(&self, name: &str) -> i32 {
        given(name, self.opt_length(name))
    }

    pub fn opt_id(&self, name: &str) -> Option<Kiid> {
        self.read(name, "an id", |value| if let ArgValue::Id(id) = value { Some(*id) } else { None })
    }

    pub fn id(&self, name: &str) -> Kiid {
        given(name, self.opt_id(name))
    }

    pub fn opt_ids(&self, name: &str) -> Option<&[Kiid]> {
        self.read(name, "a list of ids", |value| if let ArgValue::Ids(ids) = value { Some(ids.as_slice()) } else { None })
    }

    pub fn ids(&self, name: &str) -> &[Kiid] {
        given(name, self.opt_ids(name))
    }

    pub fn opt_bool(&self, name: &str) -> Option<bool> {
        self.read(name, "a boolean", |value| if let ArgValue::Bool(flag) = value { Some(*flag) } else { None })
    }

    pub fn bool(&self, name: &str) -> bool {
        given(name, self.opt_bool(name))
    }

    pub fn opt_point(&self, name: &str) -> Option<[i64; 2]> {
        self.read(name, "a point", |value| if let ArgValue::Point(point) = value { Some(*point) } else { None })
    }

    pub fn point(&self, name: &str) -> [i64; 2] {
        given(name, self.opt_point(name))
    }

    pub fn opt_anchor(&self, name: &str) -> Option<&Anchor> {
        self.read(name, "an anchor", |value| if let ArgValue::Anchor(anchor) = value { Some(anchor) } else { None })
    }

    pub fn anchor(&self, name: &str) -> &Anchor {
        given(name, self.opt_anchor(name))
    }

    pub fn v2(&self, name: &str) -> V2 {
        given(name, self.opt_v2(name))
    }

    pub fn opt_v2(&self, name: &str) -> Option<V2> {
        self.opt_point(name).map(to_v2)
    }

    pub fn texts(&self, name: &str) -> &[String] {
        self.read(name, "a list of text", |value| if let ArgValue::Texts(texts) = value { Some(texts.as_slice()) } else { None }).unwrap_or_default()
    }

    pub fn points(&self, name: &str) -> &[[i64; 2]] {
        given(name, self.read(name, "a list of points", |value| if let ArgValue::Points(points) = value { Some(points.as_slice()) } else { None }))
    }

    pub fn points_v2(&self, name: &str) -> Vec<V2> {
        self.points(name).iter().copied().map(to_v2).collect()
    }

    pub fn opt_anchors(&self, name: &str) -> &[Anchor] {
        self.read(name, "a list of anchors", |value| if let ArgValue::Anchors(anchors) = value { Some(anchors.as_slice()) } else { None }).unwrap_or_default()
    }

    pub fn anchors(&self, name: &str) -> &[Anchor] {
        self.opt_anchors(name)
    }

    pub fn field_edits(&self, name: &str) -> &[FieldEdit] {
        given(name, self.read(name, "a list of field edits", |value| if let ArgValue::FieldEdits(edits) = value { Some(edits.as_slice()) } else { None }))
    }

    pub fn with_text(&self, name: &str, text: &str) -> Args {
        let mut args = self.clone();
        for (declared, value) in &mut args.values {
            if *declared == name {
                *value = Some(ArgValue::Text(text.to_string()));
            }
        }
        args
    }
}

pub(super) fn set_if_given<T>(slot: &mut T, value: Option<T>) {
    if let Some(value) = value {
        *slot = value;
    }
}

fn given<T>(name: &str, value: Option<T>) -> T {
    value.unwrap_or_else(|| panic!("argument `{name}` has no value"))
}

fn to_v2([x, y]: [i64; 2]) -> V2 {
    V2::new(x as i32, y as i32)
}

pub(super) fn missing_document(names: &[String], kind: &str) -> CommandError {
    if names.is_empty() {
        CommandError::argument("document", format!("is required: the design has no {kind}"))
    } else {
        CommandError::argument("document", format!("is required: the design has {} {kind}s: {}; give one", names.len(), names.join(", ")))
    }
}

fn item_document(design: &Design, args: &Args) -> Option<DocId> {
    let id = if args.declares("ids") {
        args.opt_ids("ids").and_then(|ids| ids.first().copied())
    } else if args.declares("item") {
        args.opt_id("item")
    } else {
        None
    }?;
    match design.find_one(id) {
        Ok((doc, _)) => Some(doc),
        Err(CommandError::InsideItem { parent, .. }) => design.find_one(parent).ok().map(|(doc, _)| doc),
        Err(_) => None,
    }
}

fn resolve_document_arg(design: &Design, args: &Args, schematic: bool) -> Result<(DocId, Option<String>), CommandError> {
    if let Some(name) = args.opt_text("document") {
        let doc = if schematic { screen_document(design, name)? } else { design.document(name)? };
        return Ok((doc, None));
    }
    if let Some(doc) = item_document(design, args)
        && (!schematic || matches!(doc, DocId::Screen(_)))
    {
        return Ok((doc, Some(design.name(doc))));
    }
    let docs: Vec<DocId> = design.documents().into_iter().filter(|doc| !schematic || matches!(doc, DocId::Screen(_))).collect();
    match docs.as_slice() {
        [doc] => Ok((*doc, Some(design.name(*doc)))),
        found => {
            let names: Vec<String> = found.iter().map(|&doc| design.name(doc)).collect();
            Err(missing_document(&names, if schematic { "schematic document" } else { "document" }))
        }
    }
}

pub(super) fn schematic_document_arg(design: &Design, args: &Args) -> Result<(DocId, Option<String>), CommandError> {
    resolve_document_arg(design, args, true)
}

pub(super) fn document_arg(design: &Design, args: &Args) -> Result<(DocId, Option<String>), CommandError> {
    resolve_document_arg(design, args, false)
}

pub(super) fn schematic_document_for_commit(commit: &mut Commit, args: &Args) -> Result<DocId, CommandError> {
    let found = schematic_document_arg(commit.design(), args)?;
    Ok(told_document(commit, found))
}

pub(super) fn document_for_commit(commit: &mut Commit, args: &Args) -> Result<DocId, CommandError> {
    let found = document_arg(commit.design(), args)?;
    Ok(told_document(commit, found))
}

fn told_document(commit: &mut Commit, (doc, inferred): (DocId, Option<String>)) -> DocId {
    if let Some(name) = inferred {
        commit.output(json!({ "document": name }));
    }
    doc
}

fn parse_field_edit(value: &Value) -> Result<FieldEdit, Vec<Problem>> {
    const KEYS: [&str; 3] = ["reference", "field", "value"];
    let Some(object) = value.as_object() else { return Err(wrong("an object with reference, field, and value", value)) };
    let mut problems: Vec<Problem> = object
        .keys()
        .filter(|key| !KEYS.contains(&key.as_str()))
        .map(|key| {
            let said = meant(key, object, &KEYS, &KEYS);
            let key = clipped(key);
            Problem::new(&format!(".{key}"), ProblemKind::UnknownKey, format!("a field edit has no member {key:?}{said}; it takes {}", KEYS.join(", ")))
        })
        .collect();
    if let Some(first) = problems.first_mut() {
        first.allowed = KEYS.iter().map(ToString::to_string).collect();
    }
    let [reference, field, value] = KEYS.map(|key| match object.get(key) {
        Some(Value::String(text)) => Some(text.clone()),
        given => {
            let kind = if given.is_some() { ProblemKind::WrongType } else { ProblemKind::Missing };
            let problem = Problem::new(&format!(".{key}"), kind, format!("a field edit needs the string {key:?}")).expecting("a string");
            problems.push(match given {
                Some(given) => problem.got(given),
                None => problem,
            });
            None
        }
    });
    match (reference, field, value) {
        (Some(reference), Some(field), Some(value)) if problems.is_empty() => Ok(FieldEdit { reference, field, value }),
        _ => Err(problems),
    }
}

fn parse_length(value: &Value) -> Result<i32, Vec<Problem>> {
    let nm = parse_integer(value)?;
    i32::try_from(nm).map_err(|_| invalid(format!("{nm} nm does not fit a board coordinate; a length is at most 2147483647 nm"), "a length of at most 2147483647 nm"))
}

fn parse_coordinate(value: &Value) -> Result<i64, Vec<Problem>> {
    parse_length(value).map(i64::from)
}

fn parse_point(value: &Value) -> Result<[i64; 2], Vec<Problem>> {
    let list = value.as_array().filter(|list| list.len() == 2).ok_or_else(|| wrong("[x, y]", value))?;
    let pair = each(list, parse_coordinate)?;
    Ok([pair[0], pair[1]])
}

fn parse_anchor(value: &Value) -> Result<Anchor, Vec<Problem>> {
    if let Some(text) = value.as_str() {
        let (symbol, pin) = text
            .rsplit_once(':')
            .filter(|(s, p)| !s.is_empty() && !p.is_empty())
            .ok_or_else(|| invalid(format!("{} is not REF:PIN, such as \"U1:3\"", echoed(text, '"')), "[x, y] or \"REF:PIN\""))?;
        return Ok(Anchor::Pin { symbol: symbol.to_string(), pin: pin.to_string() });
    }
    parse_point(value).map(Anchor::Point).map_err(|_| wrong("[x, y] or \"REF:PIN\"", value))
}

fn parse_id(value: &Value) -> Result<Kiid, Vec<Problem>> {
    let text = value.as_str().ok_or_else(|| wrong("an id string", value))?;
    Kiid::parse(text).ok_or_else(|| invalid(format!("{} is not an item id.", echoed(text, '\'')), "an id string"))
}

fn parse_integer(value: &Value) -> Result<i64, Vec<Problem>> {
    value.as_i64().ok_or_else(|| wrong("an integer", value))
}

fn parse_text(value: &Value) -> Result<String, Vec<Problem>> {
    value.as_str().map(str::to_string).ok_or_else(|| wrong("a string", value))
}

fn parse_value(def: &ArgDef, value: &Value) -> Result<ArgValue, Vec<Problem>> {
    match def.kind {
        ArgKind::Id => parse_id(value).map(ArgValue::Id),
        ArgKind::Ids => {
            let list = value.as_array().ok_or_else(|| wrong("an array of id strings", value))?;
            if list.is_empty() {
                return Err(invalid("the list holds no id".to_string(), "at least one id string"));
            }
            each(list, parse_id).map(ArgValue::Ids)
        }
        ArgKind::Text => {
            let text = parse_text(value)?;
            if !def.values.is_empty() && !def.values.contains(&text.as_str()) {
                let problems = invalid(format!("{} is not one of {}", echoed(&text, '"'), def.values.join(", ")), "one of the allowed values");
                return Err(problems.into_iter().map(|problem| problem.allowing(def.values)).collect());
            }
            Ok(ArgValue::Text(text))
        }
        ArgKind::Texts => {
            let list = value.as_array().ok_or_else(|| wrong("an array of strings", value))?;
            each(list, parse_text).map(ArgValue::Texts)
        }
        ArgKind::Integer => parse_integer(value).map(ArgValue::Integer),
        ArgKind::Length => parse_length(value).map(ArgValue::Length),
        ArgKind::Json => Ok(ArgValue::Json(value.clone())),
        ArgKind::Box => {
            let list = value.as_array().filter(|list| list.len() == 4).ok_or_else(|| wrong("[x1, y1, x2, y2]", value))?;
            let numbers = each(list, parse_coordinate)?;
            Ok(ArgValue::Box([numbers[0], numbers[1], numbers[2], numbers[3]]))
        }
        ArgKind::Bool => value.as_bool().map(ArgValue::Bool).ok_or_else(|| wrong("true or false", value)),
        ArgKind::Point => parse_point(value).map(ArgValue::Point),
        ArgKind::Points => {
            let list = value.as_array().filter(|list| list.len() >= 2).ok_or_else(|| wrong("at least two [x, y] points", value))?;
            each(list, parse_point).map(ArgValue::Points)
        }
        ArgKind::Anchor => parse_anchor(value).map(ArgValue::Anchor),
        ArgKind::Anchors => {
            let list = value.as_array().filter(|list| !list.is_empty()).ok_or_else(|| wrong("a list of anchors", value))?;
            each(list, parse_anchor).map(ArgValue::Anchors)
        }
        ArgKind::Angle => match parse_integer(value)? {
            angle @ (0 | 90 | 180 | 270) => Ok(ArgValue::Integer(angle)),
            other => Err(invalid(format!("{other} is not one of 0, 90, 180, 270"), "0, 90, 180 or 270")),
        },
        ArgKind::FieldEdits => {
            let list = value.as_array().filter(|list| !list.is_empty()).ok_or_else(|| wrong("a list of field edits", value))?;
            each(list, parse_field_edit).map(ArgValue::FieldEdits)
        }
        ArgKind::Number => value.as_f64().filter(|number| number.is_finite()).map(ArgValue::Number).ok_or_else(|| wrong("a number", value)),
    }
}

pub fn schema(defs: &[ArgDef]) -> Value {
    let mut properties = Map::new();
    for def in defs {
        let mut property = match def.kind {
            ArgKind::Id => json!({ "type": "string", "format": "uuid" }),
            ArgKind::Ids => json!({ "type": "array", "items": { "type": "string", "format": "uuid" }, "minItems": 1 }),
            ArgKind::Text => json!({ "type": "string" }),
            ArgKind::Texts => json!({ "type": "array", "items": { "type": "string" } }),
            ArgKind::Integer | ArgKind::Length => json!({ "type": "integer" }),
            ArgKind::Json => json!({}),
            ArgKind::Box => json!({ "type": "array", "items": { "type": "integer" }, "minItems": 4, "maxItems": 4 }),
            ArgKind::Bool => json!({ "type": "boolean" }),
            ArgKind::Point => point_schema(),
            ArgKind::Points => json!({ "type": "array", "items": point_schema(), "minItems": 2 }),
            ArgKind::Anchor => anchor_schema(),
            ArgKind::Anchors => json!({ "type": "array", "items": anchor_schema(), "minItems": 1 }),
            ArgKind::Angle => json!({ "type": "integer", "enum": [0, 90, 180, 270] }),
            ArgKind::FieldEdits => json!({
                "type": "array",
                "minItems": 1,
                "items": {
                    "type": "object",
                    "properties": { "reference": { "type": "string" }, "field": { "type": "string" }, "value": { "type": "string" } },
                    "required": ["reference", "field", "value"],
                    "additionalProperties": false
                }
            }),
            ArgKind::Number => json!({ "type": "number" }),
        };
        property["description"] = json!(def.description);
        if let Some(default) = def.default {
            property["default"] = serde_json::from_str(default).expect("a default is valid JSON");
        }
        if !def.values.is_empty() {
            property["enum"] = json!(def.values);
        }
        properties.insert(def.name.to_string(), property);
    }
    let required: Vec<&str> = defs.iter().filter(|def| def.required).map(|def| def.name).collect();
    json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
}

fn point_schema() -> Value {
    json!({ "type": "array", "items": { "type": "integer" }, "minItems": 2, "maxItems": 2 })
}

fn anchor_schema() -> Value {
    json!({ "oneOf": [point_schema(), { "type": "string", "pattern": "^.+:.+$" }] })
}

impl Args {
    pub fn opt_texts(&self, name: &str) -> Option<&[String]> {
        match self.get(name) {
            Some(ArgValue::Texts(texts)) => Some(texts),
            None => None,
            other => panic!("argument `{name}` is {other:?}, not a list of text"),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value, json};

    use super::*;

    fn filler(def: &ArgDef, target: bool) -> Value {
        if target {
            return match def.kind {
                ArgKind::Point => json!([5_000_000_000i64, 0]),
                ArgKind::Points => json!([[0, 0], [5_000_000_000i64, 0]]),
                ArgKind::Box => json!([0, 0, 5_000_000_000i64, 0]),
                _ => json!(0),
            };
        }
        match def.kind {
            ArgKind::Id => json!("cccccccc-0000-4000-8000-000000000099"),
            ArgKind::Ids => json!(["cccccccc-0000-4000-8000-000000000099"]),
            ArgKind::Text => def.values.first().map_or_else(|| json!("x"), |value| json!(value)),
            ArgKind::Texts => json!(["x"]),
            ArgKind::Json => json!({}),
            ArgKind::Box => json!([0, 0, 1, 1]),
            ArgKind::Bool => json!(true),
            ArgKind::Point => json!([0, 0]),
            ArgKind::Points => json!([[0, 0], [1, 1]]),
            ArgKind::Anchor => json!([0, 0]),
            ArgKind::Anchors => json!([[0, 0]]),
            ArgKind::FieldEdits => json!([{ "reference": "R1", "field": "Value", "value": "x" }]),
            _ => json!(0),
        }
    }

    #[test]
    fn every_point_argument_refuses_five_billion() {
        for command in crate::core::commands::COMMANDS {
            for def in command.args {
                if !matches!(def.kind, ArgKind::Point | ArgKind::Points | ArgKind::Box) {
                    continue;
                }
                let mut object = Map::new();
                for other in command.args {
                    object.insert(other.name.to_string(), filler(other, other.name == def.name));
                }
                let error = Args::parse(command.args, &Value::Object(object)).unwrap_err();
                assert!(matches!(error, CommandError::Argument { ref name, .. } if name == def.name), "{} {}: {error:?}", command.name, def.name);
            }
        }
    }

    #[test]
    fn no_default_is_out_of_range() {
        let fits = |value: &Value| value.as_i64().is_some_and(|number| i32::try_from(number).is_ok());
        for command in crate::core::commands::COMMANDS {
            for def in command.args {
                let Some(text) = def.default else { continue };
                let value: Value = serde_json::from_str(text).unwrap();
                let ok = match def.kind {
                    ArgKind::Point => value.as_array().is_some_and(|list| list.len() == 2 && list.iter().all(fits)),
                    ArgKind::Points => value.as_array().is_some_and(|list| {
                        list.iter().all(|point| point.as_array().is_some_and(|pair| pair.len() == 2 && pair.iter().all(fits)))
                    }),
                    ArgKind::Box => value.as_array().is_some_and(|list| list.len() == 4 && list.iter().all(fits)),
                    ArgKind::Length => fits(&value),
                    _ => true,
                };
                assert!(ok, "{} {} default {text}", command.name, def.name);
            }
        }
    }

    #[test]
    fn a_length_of_2_pow_32_plus_1_is_refused() {
        static LENGTH_DEFS: &[ArgDef] = &[ArgDef::new("len", ArgKind::Length, "A length.")];
        let error = Args::parse(LENGTH_DEFS, &json!({ "len": 4_294_967_297i64 })).unwrap_err();
        assert!(matches!(error, CommandError::Argument { ref name, .. } if name == "len"), "{error:?}");
        let args = Args::parse(LENGTH_DEFS, &json!({ "len": 2_147_483_647 })).unwrap();
        assert_eq!(args.length("len"), i32::MAX);
        assert_eq!(args.opt_length("len"), Some(i32::MAX));
        static POINT_DEFS: &[ArgDef] = &[ArgDef::new("at", ArgKind::Point, "A point."), ArgDef::new("pts", ArgKind::Points, "Points.")];
        let args = Args::parse(POINT_DEFS, &json!({ "at": [3, -4], "pts": [[0, 0], [1, 1]] })).unwrap();
        assert_eq!(args.v2("at"), V2::new(3, -4));
        assert_eq!(args.opt_v2("at"), Some(V2::new(3, -4)));
        assert_eq!(args.points_v2("pts"), vec![V2::ZERO, V2::new(1, 1)]);
    }
}

#[cfg(test)]
#[path = "argument_validation_tests.rs"]
mod argument_validation_tests;
