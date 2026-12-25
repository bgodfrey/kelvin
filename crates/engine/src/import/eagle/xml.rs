// Port of KiCad 10.0.8's use of wxXmlDocument (wxWidgets src/xml/xml.cpp with expat) in common/io/eagle/eagle_parser.cpp.
// Expat reports character data in chunks: a run of characters, one newline, or one reference. wxXmlDocument drops a
// chunk that holds only whitespace when no text node is open, so the leading whitespace chunks of a text vanish.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XmlNodeType {
    Element,
    Text,
    Cdata,
    Comment,
}

#[derive(Debug, Clone, PartialEq)]
pub struct XmlNode {
    pub kind: XmlNodeType,
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub content: String,
    pub children: Vec<XmlNode>,
    pub line: usize,
}

impl XmlNode {
    fn new(kind: XmlNodeType, name: &str, line: usize) -> XmlNode {
        XmlNode { kind, name: name.to_string(), attributes: Vec::new(), content: String::new(), children: Vec::new(), line }
    }

    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    pub fn attr(&self, name: &str) -> &str {
        self.attribute(name).unwrap_or("")
    }

    pub fn has_attribute(&self, name: &str) -> bool {
        self.attribute(name).is_some()
    }

    pub fn node_content(&self) -> String {
        self.children
            .iter()
            .find(|child| matches!(child.kind, XmlNodeType::Text | XmlNodeType::Cdata))
            .map(|child| child.content.clone())
            .unwrap_or_default()
    }

    pub fn child(&self, name: &str) -> Option<&XmlNode> {
        self.children.iter().find(|child| child.name == name)
    }

    pub fn mapped_child(&self, name: &str) -> Option<&XmlNode> {
        self.children.iter().rev().find(|child| child.name == name)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct XmlError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for XmlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "XML parsing error: '{}' at line {}", self.message, self.line)
    }
}

impl std::error::Error for XmlError {}

struct Reader<'a> {
    text: &'a str,
    pos: usize,
    line: usize,
}

fn is_white_only(text: &str) -> bool {
    text.chars().all(|c| matches!(c, ' ' | '\t' | '\r' | '\n'))
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':') || !c.is_ascii()
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.pos..]
    }

    fn error(&self, message: &str) -> XmlError {
        XmlError { line: self.line, message: message.to_string() }
    }

    fn advance(&mut self, count: usize) {
        let consumed = &self.text[self.pos..self.pos + count];
        self.line += consumed.matches('\n').count();
        self.pos += count;
    }

    fn skip_until(&mut self, end: &str, what: &str) -> Result<&'a str, XmlError> {
        match self.rest().find(end) {
            Some(at) => {
                let body = &self.rest()[..at];
                self.advance(at + end.len());
                Ok(body)
            }
            None => Err(self.error(what)),
        }
    }

    fn skip_space(&mut self) {
        let count = self.rest().len() - self.rest().trim_start_matches([' ', '\t', '\r', '\n']).len();
        self.advance(count);
    }

    fn name(&mut self) -> Result<String, XmlError> {
        let count = self.rest().find(|c: char| !is_name_char(c)).unwrap_or(self.rest().len());
        if count == 0 {
            return Err(self.error("not well-formed (invalid token)"));
        }
        let name = self.rest()[..count].to_string();
        self.advance(count);
        Ok(name)
    }

    fn reference(&mut self) -> Result<String, XmlError> {
        let Some(end) = self.rest().find(';') else { return Err(self.error("not well-formed (invalid token)")) };
        let body = &self.rest()[1..end];
        let decoded = match body {
            "amp" => "&".to_string(),
            "lt" => "<".to_string(),
            "gt" => ">".to_string(),
            "quot" => "\"".to_string(),
            "apos" => "'".to_string(),
            _ => {
                let code = if let Some(hex) = body.strip_prefix("#x").or_else(|| body.strip_prefix("#X")) {
                    u32::from_str_radix(hex, 16).ok()
                } else if let Some(dec) = body.strip_prefix('#') {
                    dec.parse::<u32>().ok()
                } else {
                    return Err(self.error("undefined entity"));
                };
                match code.and_then(char::from_u32) {
                    Some(c) => c.to_string(),
                    None => return Err(self.error("reference to invalid character number")),
                }
            }
        };
        self.advance(end + 1);
        Ok(decoded)
    }

    fn attribute_value(&mut self) -> Result<String, XmlError> {
        let quote = self.rest().chars().next().ok_or_else(|| self.error("unclosed token"))?;
        if quote != '"' && quote != '\'' {
            return Err(self.error("not well-formed (invalid token)"));
        }
        self.advance(1);
        let mut value = String::new();
        loop {
            let Some(c) = self.rest().chars().next() else { return Err(self.error("unclosed token")) };
            match c {
                c if c == quote => {
                    self.advance(1);
                    return Ok(value);
                }
                '&' => value.push_str(&self.reference()?),
                '<' => return Err(self.error("not well-formed (invalid token)")),
                '\r' => {
                    self.advance(if self.rest().starts_with("\r\n") { 2 } else { 1 });
                    value.push(' ');
                }
                '\n' | '\t' => {
                    self.advance(1);
                    value.push(' ');
                }
                _ => {
                    self.advance(c.len_utf8());
                    value.push(c);
                }
            }
        }
    }

    fn skip_prolog_item(&mut self) -> Result<bool, XmlError> {
        let rest = self.rest();
        if rest.starts_with("<?") {
            self.skip_until("?>", "unclosed token")?;
        } else if rest.starts_with("<!--") {
            self.skip_until("-->", "unclosed token")?;
        } else if rest.starts_with("<!DOCTYPE") {
            let mut depth = 0;
            loop {
                let Some(c) = self.rest().chars().next() else { return Err(self.error("unclosed token")) };
                self.advance(c.len_utf8());
                match c {
                    '[' => depth += 1,
                    ']' => depth -= 1,
                    '>' if depth == 0 => break,
                    _ => {}
                }
            }
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    fn element(&mut self) -> Result<XmlNode, XmlError> {
        let line = self.line;
        self.advance(1);
        let name = self.name()?;
        let mut node = XmlNode::new(XmlNodeType::Element, &name, line);
        loop {
            self.skip_space();
            if self.rest().starts_with("/>") {
                self.advance(2);
                return Ok(node);
            }
            if self.rest().starts_with('>') {
                self.advance(1);
                break;
            }
            let key = self.name()?;
            self.skip_space();
            if !self.rest().starts_with('=') {
                return Err(self.error("not well-formed (invalid token)"));
            }
            self.advance(1);
            self.skip_space();
            let value = self.attribute_value()?;
            node.attributes.push((key, value));
        }
        let mut open_text: Option<usize> = None;
        loop {
            let rest = self.rest();
            if rest.is_empty() {
                return Err(self.error("no element found"));
            }
            if rest.starts_with("</") {
                self.advance(2);
                let end = self.name()?;
                if end != name {
                    return Err(self.error("mismatched tag"));
                }
                self.skip_space();
                if !self.rest().starts_with('>') {
                    return Err(self.error("not well-formed (invalid token)"));
                }
                self.advance(1);
                return Ok(node);
            }
            if rest.starts_with("<!--") {
                let line = self.line;
                let body = self.skip_until("-->", "unclosed token")?;
                let mut comment = XmlNode::new(XmlNodeType::Comment, "comment", line);
                comment.content = body[4..].to_string();
                node.children.push(comment);
                open_text = None;
                continue;
            }
            if rest.starts_with("<![CDATA[") {
                let line = self.line;
                self.advance(9);
                let body = self.skip_until("]]>", "unclosed CDATA section")?;
                let mut cdata = XmlNode::new(XmlNodeType::Cdata, "cdata", line);
                cdata.content = body.replace("\r\n", "\n");
                node.children.push(cdata);
                open_text = None;
                continue;
            }
            if rest.starts_with("<?") {
                self.skip_until("?>", "unclosed token")?;
                continue;
            }
            if rest.starts_with('<') {
                let child = self.element()?;
                node.children.push(child);
                open_text = None;
                continue;
            }
            let line = self.line;
            let chunk = if rest.starts_with('&') {
                self.reference()?
            } else if rest.starts_with("\r\n") {
                self.advance(2);
                "\n".to_string()
            } else if rest.starts_with('\r') || rest.starts_with('\n') {
                self.advance(1);
                "\n".to_string()
            } else {
                let count = rest.find(['<', '&', '\r', '\n']).unwrap_or(rest.len());
                let chunk = rest[..count].to_string();
                self.advance(count);
                chunk
            };
            match open_text {
                Some(index) => node.children[index].content.push_str(&chunk),
                None if is_white_only(&chunk) => {}
                None => {
                    let mut text = XmlNode::new(XmlNodeType::Text, "text", line);
                    text.content = chunk;
                    node.children.push(text);
                    open_text = Some(node.children.len() - 1);
                }
            }
        }
    }
}

pub fn parse_document(text: &str) -> Result<XmlNode, XmlError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = Reader { text, pos: 0, line: 1 };
    loop {
        reader.skip_space();
        if !reader.skip_prolog_item()? {
            break;
        }
    }
    if !reader.rest().starts_with('<') {
        return Err(reader.error(if reader.rest().is_empty() { "no element found" } else { "syntax error" }));
    }
    let root = reader.element()?;
    loop {
        reader.skip_space();
        if !reader.skip_prolog_item()? {
            break;
        }
    }
    if !reader.rest().is_empty() {
        return Err(reader.error("junk after document element"));
    }
    Ok(root)
}
