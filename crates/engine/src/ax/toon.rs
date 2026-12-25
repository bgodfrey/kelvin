use std::fmt::{self, Write};

use serde::Serialize;
use serde::ser::{self, Impossible};

const FOLDED_ROWS: usize = 5;
const WIDEST_TABLE: usize = 24;
const LONGEST_CELL: usize = 160;

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Null,
    Bool(bool),
    Int(i64),
    Uint(u64),
    Float(f64),
    Str(String),
    List(Vec<Node>),
    Map(Vec<(String, Node)>),
}

impl Node {
    fn is_primitive(&self) -> bool {
        !matches!(self, Node::List(_) | Node::Map(_))
    }
}

pub fn to_string<T: Serialize + ?Sized>(value: &T) -> String {
    let node = value.serialize(NodeSerializer).unwrap_or_else(|error| Node::Str(error.0));
    let mut out = String::new();
    match &node {
        Node::Map(fields) => write_fields(&mut out, fields, 0),
        Node::List(items) => write_array(&mut out, None, items, 0),
        primitive => write_primitive(&mut out, primitive),
    }
    out
}

fn write_fields(out: &mut String, fields: &[(String, Node)], depth: usize) {
    for (key, value) in fields {
        if !out.is_empty() {
            out.push('\n');
        }
        indent(out, depth);
        write_field(out, key, value, depth);
    }
}

fn write_field(out: &mut String, key: &str, value: &Node, depth: usize) {
    match value {
        Node::Map(fields) => {
            write_key(out, key);
            out.push(':');
            write_fields(out, fields, depth + 1);
        }
        Node::List(items) => write_array(out, Some(key), items, depth),
        primitive => {
            write_key(out, key);
            out.push_str(": ");
            write_primitive(out, primitive);
        }
    }
}

fn write_array(out: &mut String, key: Option<&str>, items: &[Node], depth: usize) {
    if let Some(key) = key {
        write_key(out, key);
    }
    if items.is_empty() {
        out.push_str(if key.is_some() { ": []" } else { "[]" });
        return;
    }
    write!(out, "[{}]", items.len()).expect("writing to a String");
    if items.iter().all(Node::is_primitive) {
        out.push_str(": ");
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            write_primitive(out, item);
        }
        return;
    }
    if let Some(columns) = table_columns(items) {
        let rows: Vec<Vec<Option<&Node>>> = items
            .iter()
            .map(|item| {
                let Node::Map(fields) = item else { unreachable!("a table holds objects") };
                columns.iter().map(|column| fields.iter().find(|(key, _)| key == column).map(|(_, value)| value)).collect()
            })
            .collect();
        let mut constant: Vec<bool> = (0..columns.len()).map(|at| rows.len() >= FOLDED_ROWS && rows.iter().all(|row| row[at].is_some() && row[at] == rows[0][at])).collect();
        if constant.iter().all(|same| *same) {
            constant[0] = false;
        }
        out.push('{');
        for (index, column) in columns.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            write_key(out, column);
            if let Some(cell) = rows[0][index].filter(|_| constant[index]) {
                out.push('=');
                write_cell(out, cell);
            }
        }
        out.push_str("}:");
        for row in &rows {
            write_row(out, row.iter().zip(&constant).filter(|(_, same)| !**same).map(|(cell, _)| *cell), depth);
        }
        return;
    }
    if let Some(width) = row_width(items) {
        write!(out, "[{width}]:").expect("writing to a String");
        for item in items {
            let Node::List(cells) = item else { unreachable!("rows are lists") };
            write_row(out, cells.iter().map(Some), depth);
        }
        return;
    }
    out.push(':');
    for item in items {
        out.push('\n');
        indent(out, depth + 1);
        write_list_item(out, item, depth + 1);
    }
}

fn write_row<'a>(out: &mut String, cells: impl Iterator<Item = Option<&'a Node>>, depth: usize) {
    out.push('\n');
    indent(out, depth + 1);
    for (index, cell) in cells.enumerate() {
        if index > 0 {
            out.push(',');
        }
        if let Some(cell) = cell {
            write_cell(out, cell);
        }
    }
}

fn write_cell(out: &mut String, cell: &Node) {
    match cell {
        Node::List(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_cell(out, item);
            }
            out.push(']');
        }
        Node::Map(fields) => {
            out.push('{');
            for (index, (key, value)) in fields.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_key(out, key);
                out.push(':');
                write_cell(out, value);
            }
            out.push('}');
        }
        primitive => write_primitive(out, primitive),
    }
}

fn fits_a_cell(node: &Node) -> bool {
    if node.is_primitive() {
        return true;
    }
    let mut text = String::new();
    write_cell(&mut text, node);
    text.len() <= LONGEST_CELL
}

fn row_width(items: &[Node]) -> Option<usize> {
    let Node::List(first) = &items[0] else { return None };
    let even = |item: &Node| matches!(item, Node::List(cells) if cells.len() == first.len() && cells.iter().all(fits_a_cell));
    (items.len() > 1 && first.len() > 1 && items.iter().all(even)).then_some(first.len())
}

fn table_columns(items: &[Node]) -> Option<Vec<&str>> {
    let mut columns: Vec<&str> = Vec::new();
    let mut filled = 0;
    for item in items {
        let Node::Map(fields) = item else { return None };
        filled += fields.len();
        for (key, value) in fields {
            if !fits_a_cell(value) || (items.len() == 1 && !value.is_primitive()) {
                return None;
            }
            if !columns.contains(&key.as_str()) {
                columns.push(key);
            }
        }
        if columns.len() > WIDEST_TABLE {
            return None;
        }
    }
    (filled * 2 > columns.len() * items.len()).then_some(columns)
}

fn write_list_item(out: &mut String, item: &Node, depth: usize) {
    match item {
        Node::Map(fields) if fields.is_empty() => out.push('-'),
        Node::Map(fields) => {
            out.push_str("- ");
            let (key, value) = &fields[0];
            write_field(out, key, value, depth + 1);
            write_fields(out, &fields[1..], depth + 1);
        }
        Node::List(items) if items.is_empty() => out.push_str("- [0]:"),
        Node::List(items) => {
            out.push_str("- ");
            write_array(out, None, items, depth + 1);
        }
        primitive => {
            out.push_str("- ");
            write_primitive(out, primitive);
        }
    }
}

fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_key(out: &mut String, key: &str) {
    let mut chars = key.chars();
    let bare = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
    if bare { out.push_str(key) } else { write_quoted(out, key) }
}

fn write_primitive(out: &mut String, node: &Node) {
    match node {
        Node::Null => out.push_str("null"),
        Node::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Node::Int(value) => write!(out, "{value}").expect("writing to a String"),
        Node::Uint(value) => write!(out, "{value}").expect("writing to a String"),
        Node::Float(value) if !value.is_finite() => out.push_str("null"),
        Node::Float(value) if *value == 0.0 => out.push('0'),
        Node::Float(value) => write!(out, "{value}").expect("writing to a String"),
        Node::Str(text) if needs_quotes(text) => write_quoted(out, text),
        Node::Str(text) => out.push_str(text),
        Node::List(_) | Node::Map(_) => unreachable!("only primitives are written inline"),
    }
}

fn needs_quotes(text: &str) -> bool {
    text.is_empty()
        || text.starts_with([' ', '\t'])
        || text.ends_with([' ', '\t'])
        || matches!(text, "true" | "false" | "null")
        || numeric_like(text)
        || text.starts_with(['-', '#'])
        || text.chars().any(|c| matches!(c, ':' | '"' | '\\' | '[' | ']' | '{' | '}' | ',') || c.is_control())
}

fn numeric_like(text: &str) -> bool {
    let body = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(at) => (&body[..at], Some(&body[at + 1..])),
        None => (body, None),
    };
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let mantissa_ok = match mantissa.split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction),
        None => digits(mantissa),
    };
    mantissa_ok && exponent.is_none_or(|exponent| digits(exponent.strip_prefix(['+', '-']).unwrap_or(exponent)))
}

fn write_quoted(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => write!(out, "\\u{:04x}", c as u32).expect("writing to a String"),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[derive(Debug)]
pub struct NotToon(String);

impl fmt::Display for NotToon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NotToon {}

impl ser::Error for NotToon {
    fn custom<T: fmt::Display>(message: T) -> NotToon {
        NotToon(message.to_string())
    }
}

pub struct NodeSerializer;

pub struct Seq(Vec<Node>);

pub struct Fields {
    fields: Vec<(String, Node)>,
    key: Option<String>,
}

pub struct Variant<T> {
    name: &'static str,
    body: T,
}

fn variant(name: &'static str, node: Node) -> Node {
    Node::Map(vec![(name.to_owned(), node)])
}

impl ser::Serializer for NodeSerializer {
    type Ok = Node;
    type Error = NotToon;
    type SerializeSeq = Seq;
    type SerializeTuple = Seq;
    type SerializeTupleStruct = Seq;
    type SerializeTupleVariant = Variant<Seq>;
    type SerializeMap = Fields;
    type SerializeStruct = Fields;
    type SerializeStructVariant = Variant<Fields>;

    fn serialize_bool(self, value: bool) -> Result<Node, NotToon> {
        Ok(Node::Bool(value))
    }
    fn serialize_i8(self, value: i8) -> Result<Node, NotToon> {
        Ok(Node::Int(value.into()))
    }
    fn serialize_i16(self, value: i16) -> Result<Node, NotToon> {
        Ok(Node::Int(value.into()))
    }
    fn serialize_i32(self, value: i32) -> Result<Node, NotToon> {
        Ok(Node::Int(value.into()))
    }
    fn serialize_i64(self, value: i64) -> Result<Node, NotToon> {
        Ok(Node::Int(value))
    }
    fn serialize_u8(self, value: u8) -> Result<Node, NotToon> {
        Ok(Node::Uint(value.into()))
    }
    fn serialize_u16(self, value: u16) -> Result<Node, NotToon> {
        Ok(Node::Uint(value.into()))
    }
    fn serialize_u32(self, value: u32) -> Result<Node, NotToon> {
        Ok(Node::Uint(value.into()))
    }
    fn serialize_u64(self, value: u64) -> Result<Node, NotToon> {
        Ok(Node::Uint(value))
    }
    fn serialize_f32(self, value: f32) -> Result<Node, NotToon> {
        Ok(Node::Float(value.into()))
    }
    fn serialize_f64(self, value: f64) -> Result<Node, NotToon> {
        Ok(Node::Float(value))
    }
    fn serialize_char(self, value: char) -> Result<Node, NotToon> {
        Ok(Node::Str(value.to_string()))
    }
    fn serialize_str(self, value: &str) -> Result<Node, NotToon> {
        Ok(Node::Str(value.to_owned()))
    }
    fn serialize_bytes(self, value: &[u8]) -> Result<Node, NotToon> {
        Ok(Node::List(value.iter().map(|&b| Node::Uint(b.into())).collect()))
    }
    fn serialize_none(self) -> Result<Node, NotToon> {
        Ok(Node::Null)
    }
    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Node, NotToon> {
        value.serialize(self)
    }
    fn serialize_unit(self) -> Result<Node, NotToon> {
        Ok(Node::Null)
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<Node, NotToon> {
        Ok(Node::Null)
    }
    fn serialize_unit_variant(self, _: &'static str, _: u32, name: &'static str) -> Result<Node, NotToon> {
        Ok(Node::Str(name.to_owned()))
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, value: &T) -> Result<Node, NotToon> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(self, _: &'static str, _: u32, name: &'static str, value: &T) -> Result<Node, NotToon> {
        Ok(variant(name, value.serialize(self)?))
    }
    fn serialize_seq(self, len: Option<usize>) -> Result<Seq, NotToon> {
        Ok(Seq(Vec::with_capacity(len.unwrap_or(0))))
    }
    fn serialize_tuple(self, len: usize) -> Result<Seq, NotToon> {
        Ok(Seq(Vec::with_capacity(len)))
    }
    fn serialize_tuple_struct(self, _: &'static str, len: usize) -> Result<Seq, NotToon> {
        Ok(Seq(Vec::with_capacity(len)))
    }
    fn serialize_tuple_variant(self, _: &'static str, _: u32, name: &'static str, len: usize) -> Result<Variant<Seq>, NotToon> {
        Ok(Variant { name, body: Seq(Vec::with_capacity(len)) })
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Fields, NotToon> {
        Ok(Fields { fields: Vec::new(), key: None })
    }
    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Fields, NotToon> {
        Ok(Fields { fields: Vec::new(), key: None })
    }
    fn serialize_struct_variant(self, _: &'static str, _: u32, name: &'static str, _: usize) -> Result<Variant<Fields>, NotToon> {
        Ok(Variant { name, body: Fields { fields: Vec::new(), key: None } })
    }
}

impl ser::SerializeSeq for Seq {
    type Ok = Node;
    type Error = NotToon;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), NotToon> {
        self.0.push(value.serialize(NodeSerializer)?);
        Ok(())
    }
    fn end(self) -> Result<Node, NotToon> {
        Ok(Node::List(self.0))
    }
}

impl ser::SerializeTuple for Seq {
    type Ok = Node;
    type Error = NotToon;
    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), NotToon> {
        ser::SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<Node, NotToon> {
        ser::SerializeSeq::end(self)
    }
}

impl ser::SerializeTupleStruct for Seq {
    type Ok = Node;
    type Error = NotToon;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), NotToon> {
        ser::SerializeSeq::serialize_element(self, value)
    }
    fn end(self) -> Result<Node, NotToon> {
        ser::SerializeSeq::end(self)
    }
}

impl ser::SerializeTupleVariant for Variant<Seq> {
    type Ok = Node;
    type Error = NotToon;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), NotToon> {
        ser::SerializeSeq::serialize_element(&mut self.body, value)
    }
    fn end(self) -> Result<Node, NotToon> {
        Ok(variant(self.name, Node::List(self.body.0)))
    }
}

impl ser::SerializeMap for Fields {
    type Ok = Node;
    type Error = NotToon;
    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), NotToon> {
        self.key = Some(key.serialize(KeySerializer)?);
        Ok(())
    }
    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), NotToon> {
        let key = self.key.take().expect("serde gives a key before its value");
        self.fields.push((key, value.serialize(NodeSerializer)?));
        Ok(())
    }
    fn end(self) -> Result<Node, NotToon> {
        Ok(Node::Map(self.fields))
    }
}

impl ser::SerializeStruct for Fields {
    type Ok = Node;
    type Error = NotToon;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, value: &T) -> Result<(), NotToon> {
        self.fields.push((key.to_owned(), value.serialize(NodeSerializer)?));
        Ok(())
    }
    fn end(self) -> Result<Node, NotToon> {
        Ok(Node::Map(self.fields))
    }
}

impl ser::SerializeStructVariant for Variant<Fields> {
    type Ok = Node;
    type Error = NotToon;
    fn serialize_field<T: Serialize + ?Sized>(&mut self, key: &'static str, value: &T) -> Result<(), NotToon> {
        ser::SerializeStruct::serialize_field(&mut self.body, key, value)
    }
    fn end(self) -> Result<Node, NotToon> {
        Ok(variant(self.name, Node::Map(self.body.fields)))
    }
}

struct KeySerializer;

impl ser::Serializer for KeySerializer {
    type Ok = String;
    type Error = NotToon;
    type SerializeSeq = Impossible<String, NotToon>;
    type SerializeTuple = Impossible<String, NotToon>;
    type SerializeTupleStruct = Impossible<String, NotToon>;
    type SerializeTupleVariant = Impossible<String, NotToon>;
    type SerializeMap = Impossible<String, NotToon>;
    type SerializeStruct = Impossible<String, NotToon>;
    type SerializeStructVariant = Impossible<String, NotToon>;

    fn serialize_str(self, value: &str) -> Result<String, NotToon> {
        Ok(value.to_owned())
    }
    fn serialize_char(self, value: char) -> Result<String, NotToon> {
        Ok(value.to_string())
    }
    fn serialize_bool(self, value: bool) -> Result<String, NotToon> {
        Ok(value.to_string())
    }
    fn serialize_i8(self, value: i8) -> Result<String, NotToon> {
        Ok(value.to_string())
    }
    fn serialize_i16(self, value: i16) -> Result<String, NotToon> {
        Ok(value.to_string())
    }
    fn serialize_i32(self, value: i32) -> Result<String, NotToon> {
        Ok(value.to_string())
    }
    fn serialize_i64(self, value: i64) -> Result<String, NotToon> {
        Ok(value.to_string())
    }
    fn serialize_u8(self, value: u8) -> Result<String, NotToon> {
        Ok(value.to_string())
    }
    fn serialize_u16(self, value: u16) -> Result<String, NotToon> {
        Ok(value.to_string())
    }
    fn serialize_u32(self, value: u32) -> Result<String, NotToon> {
        Ok(value.to_string())
    }
    fn serialize_u64(self, value: u64) -> Result<String, NotToon> {
        Ok(value.to_string())
    }
    fn serialize_f32(self, value: f32) -> Result<String, NotToon> {
        Ok(value.to_string())
    }
    fn serialize_f64(self, value: f64) -> Result<String, NotToon> {
        Ok(value.to_string())
    }
    fn serialize_unit_variant(self, _: &'static str, _: u32, name: &'static str) -> Result<String, NotToon> {
        Ok(name.to_owned())
    }
    fn serialize_newtype_struct<T: Serialize + ?Sized>(self, _: &'static str, value: &T) -> Result<String, NotToon> {
        value.serialize(self)
    }
    fn serialize_bytes(self, _: &[u8]) -> Result<String, NotToon> {
        Err(NotToon("a map key is not text".into()))
    }
    fn serialize_none(self) -> Result<String, NotToon> {
        Err(NotToon("a map key is not text".into()))
    }
    fn serialize_some<T: Serialize + ?Sized>(self, _: &T) -> Result<String, NotToon> {
        Err(NotToon("a map key is not text".into()))
    }
    fn serialize_unit(self) -> Result<String, NotToon> {
        Err(NotToon("a map key is not text".into()))
    }
    fn serialize_unit_struct(self, _: &'static str) -> Result<String, NotToon> {
        Err(NotToon("a map key is not text".into()))
    }
    fn serialize_newtype_variant<T: Serialize + ?Sized>(self, _: &'static str, _: u32, _: &'static str, _: &T) -> Result<String, NotToon> {
        Err(NotToon("a map key is not text".into()))
    }
    fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, NotToon> {
        Err(NotToon("a map key is not text".into()))
    }
    fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, NotToon> {
        Err(NotToon("a map key is not text".into()))
    }
    fn serialize_tuple_struct(self, _: &'static str, _: usize) -> Result<Self::SerializeTupleStruct, NotToon> {
        Err(NotToon("a map key is not text".into()))
    }
    fn serialize_tuple_variant(self, _: &'static str, _: u32, _: &'static str, _: usize) -> Result<Self::SerializeTupleVariant, NotToon> {
        Err(NotToon("a map key is not text".into()))
    }
    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, NotToon> {
        Err(NotToon("a map key is not text".into()))
    }
    fn serialize_struct(self, _: &'static str, _: usize) -> Result<Self::SerializeStruct, NotToon> {
        Err(NotToon("a map key is not text".into()))
    }
    fn serialize_struct_variant(self, _: &'static str, _: u32, _: &'static str, _: usize) -> Result<Self::SerializeStructVariant, NotToon> {
        Err(NotToon("a map key is not text".into()))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::to_string;

    #[test]
    fn writes_the_forms_of_the_toon_specification() {
        let value = json!({
            "board": { "layers": ["F.Cu", "B.Cu"], "size_mm": [100.5, -0.0] },
            "empty": [],
            "parts": [ { "ref": "R1", "value": "10k", "x": 1.5 }, { "ref": "C1", "value": "", "x": -2 } ],
            "mixed": [ 1, { "net": "/USB, D+" }, "true" ],
            "quoted": ["-x", "05", "a:b", " lead", "1e5", "#tag", "\u{1}", "ok"],
            "nothing": null,
            "zz": f64::NAN,
        });
        let text = to_string(&value);
        let expected = [
            "board:",
            "  layers[2]: F.Cu,B.Cu",
            "  size_mm[2]: 100.5,0",
            "empty: []",
            "mixed[3]:",
            "  - 1",
            "  - net: \"/USB, D+\"",
            "  - \"true\"",
            "nothing: null",
            "parts[2]{ref,value,x}:",
            "  R1,10k,1.5",
            "  C1,\"\",-2",
            "quoted[8]: \"-x\",\"05\",\"a:b\",\" lead\",\"1e5\",\"#tag\",\"\\u0001\",ok",
            "zz: null",
        ]
        .join("\n");
        assert_eq!(text, expected);
    }
}
