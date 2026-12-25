// Port of KiCad 10.0.8 common/xnode.cpp (XNODE::Format, FormatContents), OUTPUTFORMATTER::Quotes from
// common/richio.cpp, and the wxXmlDocument::Save output that NETLIST_EXPORTER_XML::WriteNetlist uses.

use crate::sexpr::{self, FormatMode};

#[derive(Debug, Clone)]
pub enum Child {
    Text(String),
    Node(XNode),
    Formatted(Syntax, String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    Sexpr,
    Xml,
}

const LIST_ENTRY_INDENT: usize = 4;

#[derive(Debug, Clone)]
pub struct XNode {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Child>,
}

impl XNode {
    pub fn new(name: &str, text: &str) -> XNode {
        let mut node = XNode { name: name.to_string(), attributes: Vec::new(), children: Vec::new() };
        if !text.is_empty() {
            node.children.push(Child::Text(text.to_string()));
        }
        node
    }

    pub fn attr(&mut self, name: &str, value: &str) -> &mut XNode {
        self.attributes.push((name.to_string(), value.to_string()));
        self
    }

    pub fn add(&mut self, child: XNode) -> &mut XNode {
        self.children.push(Child::Node(child));
        match self.children.last_mut() {
            Some(Child::Node(node)) => node,
            _ => unreachable!("the child was just pushed"),
        }
    }

    pub fn add_formatted(&mut self, child: XNode, syntax: Syntax) {
        let mut out = String::new();
        match syntax {
            Syntax::Sexpr => child.format(&mut out, false),
            Syntax::Xml => child.output_xml(&mut out, LIST_ENTRY_INDENT),
        }
        out.shrink_to_fit();
        self.children.push(Child::Formatted(syntax, out));
    }

    pub fn text(&mut self, text: &str) {
        self.children.push(Child::Text(text.to_string()));
    }

    fn format(self, out: &mut String, has_next: bool) {
        out.push('(');
        out.push_str(&self.name);
        for (name, value) in &self.attributes {
            out.push_str(&format!(" ({name} {})", quotes(value)));
        }
        let count = self.children.len();
        for (i, child) in self.children.into_iter().enumerate() {
            match child {
                Child::Node(node) => {
                    if i == 0 {
                        out.push('\n');
                    }
                    node.format(out, i + 1 < count);
                }
                Child::Formatted(syntax, done) => {
                    debug_assert_eq!(syntax, Syntax::Sexpr, "an entry formatted for XML in an S-expression");
                    if i == 0 {
                        out.push('\n');
                    }
                    out.push_str(&done);
                    if i + 1 < count {
                        out.push('\n');
                    }
                }
                Child::Text(text) => {
                    out.push(' ');
                    out.push_str(&quotes(&text));
                }
            }
        }
        out.push_str(if has_next { ")\n" } else { ")" });
    }

    pub fn to_sexpr(self) -> String {
        let mut out = String::new();
        self.format(&mut out, false);
        sexpr::prettify(&out, FormatMode::Normal)
    }

    pub fn to_xml(self) -> String {
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        self.output_xml(&mut out, 0);
        out.push('\n');
        out
    }

    fn output_xml(self, out: &mut String, indent: usize) {
        out.push('<');
        out.push_str(&self.name);
        for (name, value) in &self.attributes {
            out.push_str(&format!(" {name}=\""));
            escape_xml(out, value, true);
            out.push('"');
        }
        if self.children.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        let ends_with_a_node = matches!(self.children.last(), Some(Child::Node(_) | Child::Formatted(..)));
        for child in self.children {
            match child {
                Child::Text(text) => escape_xml(out, &text, false),
                Child::Node(node) => {
                    out.push('\n');
                    out.push_str(&" ".repeat(indent + 2));
                    node.output_xml(out, indent + 2);
                }
                Child::Formatted(syntax, done) => {
                    debug_assert_eq!(syntax, Syntax::Xml, "an entry formatted for an S-expression in XML");
                    debug_assert_eq!(indent + 2, LIST_ENTRY_INDENT, "an entry formatted for another depth");
                    out.push('\n');
                    out.push_str(&" ".repeat(indent + 2));
                    out.push_str(&done);
                }
            }
        }
        if ends_with_a_node {
            out.push('\n');
            out.push_str(&" ".repeat(indent));
        }
        out.push_str("</");
        out.push_str(&self.name);
        out.push('>');
    }
}

fn escape_xml(out: &mut String, text: &str, attribute: bool) {
    for c in text.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\r' => out.push_str("&#xD;"),
            '"' if attribute => out.push_str("&quot;"),
            '\t' if attribute => out.push_str("&#x9;"),
            '\n' if attribute => out.push_str("&#xA;"),
            _ => out.push(c),
        }
    }
}

pub fn quotes(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
