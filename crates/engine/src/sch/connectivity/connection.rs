// Port of KiCad 10.0.8 eeschema/sch_connection.cpp, with NET_SETTINGS::ParseBusVector and ParseBusGroup from
// common/project/net_settings.cpp and EscapeString( CTX_NETNAME ) from common/string_utils.cpp.

use std::collections::HashMap;
use std::sync::Arc;

use crate::sch::common::unescape_string;

pub type ConnId = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConnectionType {
    #[default]
    None,
    Net,
    Bus,
    BusGroup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DriverKind {
    #[default]
    Other,
    GlobalLabel,
    Pin { local_power: bool },
}

#[derive(Debug, Clone, Default)]
pub struct Connection {
    pub parent: Option<usize>,
    pub driver: Option<usize>,
    pub driver_kind: DriverKind,
    pub sheet: usize,
    pub local_sheet: usize,
    pub kind: ConnectionType,
    pub name: Arc<str>,
    pub cached_name: Arc<str>,
    pub cached_name_with_path: Arc<str>,
    pub local_name: Arc<str>,
    pub prefix: Arc<str>,
    pub local_prefix: Arc<str>,
    pub bus_prefix: Arc<str>,
    pub suffix: Arc<str>,
    pub net_code: i32,
    pub bus_code: i32,
    pub subgraph_code: i64,
    pub vector_index: i64,
    pub vector_start: i64,
    pub vector_end: i64,
    pub vector_prefix: Arc<str>,
    pub members: Vec<ConnId>,
}

#[derive(Debug, Default)]
pub struct Connections {
    pub list: Vec<Connection>,
    pub sheet_paths: Vec<String>,
    pub aliases: HashMap<String, Vec<String>>,
    pub scratch: String,
    pub no_net: Arc<str>,
}

pub const NO_NET: &str = "<NO NET>";

fn share(slot: &mut Arc<str>, from: &Arc<str>) {
    if !Arc::ptr_eq(slot, from) {
        *slot = from.clone();
    }
}

fn keep(slot: &mut Arc<str>, value: &str) {
    if **slot != *value {
        *slot = value.into();
    }
}

impl Connections {
    pub fn get(&self, id: ConnId) -> &Connection {
        &self.list[id]
    }

    pub fn create(&mut self, parent: Option<usize>, sheet: usize) -> ConnId {
        self.list.push(Connection { parent, sheet, local_sheet: sheet, ..Connection::default() });
        self.list.len() - 1
    }

    pub fn copy(&mut self, other: ConnId) -> ConnId {
        let id = self.create(None, 0);
        self.clone_from(id, other);
        id
    }

    pub fn name(&self, id: ConnId, ignore_sheet: bool) -> &str {
        let c = &self.list[id];
        if ignore_sheet { &c.cached_name } else { &c.cached_name_with_path }
    }

    pub fn full_local_name(&self, id: ConnId) -> String {
        let c = &self.list[id];
        format!("{}{}{}", c.local_prefix, c.local_name, c.suffix)
    }

    pub fn is_bus(&self, id: ConnId) -> bool {
        matches!(self.list[id].kind, ConnectionType::Bus | ConnectionType::BusGroup)
    }

    pub fn is_net(&self, id: ConnId) -> bool {
        self.list[id].kind == ConnectionType::Net
    }

    pub fn kind(&self, id: ConnId) -> ConnectionType {
        self.list[id].kind
    }

    pub fn members(&self, id: ConnId) -> Vec<ConnId> {
        self.list[id].members.clone()
    }

    pub fn reset(&mut self, id: ConnId) {
        let c = &mut self.list[id];
        let (parent, sheet, local_sheet) = (c.parent, c.sheet, c.local_sheet);
        *c = Connection { parent, sheet, local_sheet, ..Connection::default() };
    }

    pub fn set_name(&mut self, id: ConnId, name: &str) {
        keep(&mut self.list[id].name, name);
        self.recache_name(id);
    }

    pub fn set_type(&mut self, id: ConnId, kind: ConnectionType) {
        self.list[id].kind = kind;
        self.recache_name(id);
    }

    pub fn set_suffix(&mut self, id: ConnId, suffix: &str) {
        keep(&mut self.list[id].suffix, suffix);
        self.recache_name(id);
    }

    pub fn set_prefix(&mut self, id: ConnId, prefix: &str) {
        keep(&mut self.list[id].prefix, prefix);
        self.recache_name(id);
        for member in self.members(id) {
            self.set_prefix(member, prefix);
        }
    }

    pub fn set_driver(&mut self, id: ConnId, driver: Option<usize>, kind: DriverKind) {
        self.list[id].driver = driver;
        self.list[id].driver_kind = kind;
        self.recache_name(id);
        for member in self.members(id) {
            self.set_driver(member, driver, kind);
        }
    }

    pub fn set_sheet(&mut self, id: ConnId, sheet: usize) {
        self.list[id].sheet = sheet;
        self.list[id].local_sheet = sheet;
        self.recache_name(id);
        for member in self.members(id) {
            self.set_sheet(member, sheet);
        }
    }

    pub fn configure_from_label(&mut self, id: ConnId, label: &str) {
        self.configure_expanding(id, label, &mut Vec::new());
    }

    fn configure_expanding(&mut self, id: ConnId, label: &str, expanding: &mut Vec<String>) {
        let c = &mut self.list[id];
        c.members.clear();
        keep(&mut c.name, label);
        c.local_name = c.name.clone();
        c.local_prefix = c.prefix.clone();
        let (parent, sheet) = (c.parent, c.sheet);
        let unescaped = unescape_string(label);
        if let Some((prefix, members)) = parse_bus_vector(&unescaped) {
            c.kind = ConnectionType::Bus;
            c.vector_prefix = prefix.into();
            let member_prefix = c.prefix.clone();
            for (vector_index, vector_member) in (0..).zip(members) {
                let local_name: Arc<str> = vector_member.into();
                let member = self.list.len();
                self.list.push(Connection {
                    parent,
                    sheet,
                    local_sheet: sheet,
                    kind: ConnectionType::Net,
                    prefix: member_prefix.clone(),
                    local_prefix: member_prefix.clone(),
                    name: local_name.clone(),
                    local_name,
                    vector_index,
                    ..Connection::default()
                });
                self.recache_name(member);
                self.list[id].members.push(member);
            }
        } else if let Some((prefix, members)) = parse_bus_group(&unescaped) {
            c.kind = ConnectionType::BusGroup;
            keep(&mut c.bus_prefix, &prefix);
            let prefix = if prefix.is_empty() { prefix } else { format!("{prefix}.") };
            for group_member in &members {
                match self.aliases.get(group_member).cloned() {
                    Some(_) if expanding.contains(group_member) => {}
                    Some(alias_members) => {
                        expanding.push(group_member.clone());
                        for alias_member in alias_members {
                            let member = self.create(parent, sheet);
                            self.set_prefix(member, &prefix);
                            self.configure_expanding(member, &escape_net_name(&alias_member), expanding);
                            self.list[id].members.push(member);
                        }
                        expanding.pop();
                    }
                    None => {
                        let member = self.create(parent, sheet);
                        self.set_prefix(member, &prefix);
                        self.configure_expanding(member, group_member, expanding);
                        self.list[id].members.push(member);
                    }
                }
            }
        } else {
            c.kind = ConnectionType::Net;
        }
        self.recache_name(id);
    }

    pub fn clone_from(&mut self, id: ConnId, other: ConnId) {
        let c = &self.list[id];
        let (parent, sheet, orig_type) = (c.parent, self.list[other].sheet, c.kind);
        let take_local = c.local_name.is_empty();
        match self.list.get_disjoint_mut([id, other]) {
            Ok([c, o]) => {
                c.driver = o.driver;
                c.driver_kind = o.driver_kind;
                c.sheet = o.sheet;
                share(&mut c.name, &o.name);
                c.kind = o.kind;
                if take_local {
                    share(&mut c.local_name, &o.local_name);
                    share(&mut c.local_prefix, &o.prefix);
                }
                share(&mut c.prefix, &o.prefix);
                share(&mut c.suffix, &o.suffix);
                c.net_code = o.net_code;
                c.bus_code = o.bus_code;
                c.vector_start = o.vector_start;
                c.vector_end = o.vector_end;
                share(&mut c.vector_prefix, &o.vector_prefix);
                share(&mut c.cached_name, &o.cached_name);
                share(&mut c.cached_name_with_path, &o.cached_name_with_path);
            }
            Err(_) => {
                if take_local {
                    let c = &mut self.list[id];
                    c.local_prefix = c.prefix.clone();
                }
            }
        }
        let clone_member = |this: &mut Connections, src: ConnId| {
            let copy = this.create(parent, sheet);
            this.clone_from(copy, src);
            this.list[copy].vector_index = this.list[src].vector_index;
            copy
        };
        let own_members = self.members(id);
        let (their_kind, their_members) = (self.kind(other), self.members(other));
        let both = |kind: ConnectionType| orig_type == kind && their_kind == kind;
        if both(ConnectionType::Bus) && !own_members.is_empty() {
            for (mine, theirs) in own_members.into_iter().zip(their_members) {
                self.clone_from(mine, theirs);
            }
        } else if both(ConnectionType::BusGroup) && !own_members.is_empty() {
            for mine in own_members {
                let local = &self.list[mine].local_name;
                if let Some(&theirs) = their_members.iter().find(|&&test| self.list[test].local_name == *local) {
                    self.clone_from(mine, theirs);
                }
            }
        } else if matches!(their_kind, ConnectionType::Bus | ConnectionType::BusGroup) {
            let copies = their_members.iter().map(|&src| clone_member(self, src)).collect();
            self.list[id].members = copies;
        }
        self.list[id].kind = their_kind;
        self.recache_name(id);
    }

    fn recache_name(&mut self, id: ConnId) {
        let Connections { list, sheet_paths, scratch, no_net, .. } = self;
        let c = &mut list[id];
        let mut prepend_path = c.parent.is_some() && c.kind != ConnectionType::None;
        if c.driver.is_some() {
            match c.driver_kind {
                DriverKind::GlobalLabel => prepend_path = false,
                DriverKind::Pin { local_power } => prepend_path = local_power,
                DriverKind::Other => {}
            }
        }
        let path = if prepend_path { sheet_paths[c.sheet].as_str() } else { "" };
        if c.name.is_empty() && path.is_empty() {
            if !Arc::ptr_eq(&c.cached_name_with_path, no_net) {
                c.cached_name_with_path = no_net.clone();
                c.cached_name = no_net.clone();
            }
            return;
        }
        scratch.clear();
        scratch.push_str(path);
        if c.name.is_empty() {
            scratch.push_str(NO_NET);
        } else {
            scratch.push_str(&c.prefix);
            scratch.push_str(&c.name);
            scratch.push_str(&c.suffix);
        }
        keep(&mut c.cached_name_with_path, scratch);
        let cached = &scratch[path.len()..];
        if *c.cached_name != *cached {
            c.cached_name = if path.is_empty() { c.cached_name_with_path.clone() } else { cached.into() };
        }
    }

    pub fn is_subset_of(&self, id: ConnId, other: ConnId) -> bool {
        if !self.is_bus(other) {
            return false;
        }
        let other_names: Vec<String> = self.get(other).members.iter().map(|&m| self.full_local_name(m)).collect();
        if !self.is_bus(id) {
            return other_names.contains(&self.full_local_name(id));
        }
        self.get(id).members.iter().all(|&m| other_names.contains(&self.full_local_name(m)))
    }
}

pub fn escape_net_name(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    for c in source.chars() {
        match c {
            '/' => out.push_str("{slash}"),
            '\n' | '\r' => {}
            _ => out.push(c),
        }
    }
    out
}

pub fn is_bus_label(label: &str) -> bool {
    let unescaped = unescape_string(label);
    parse_bus_vector(&unescaped).is_some() || parse_bus_group(&unescaped).is_some()
}

pub(crate) fn is_super_sub_overbar(c: char) -> bool {
    matches!(c, '_' | '^' | '~')
}

enum BusToken {
    Text(char),
    FormatOpen,
    Open,
    Close,
    Plain(char),
}

struct BusScanner<'a> {
    rest: std::str::Chars<'a>,
    previous: Option<char>,
    backslashes: usize,
    in_quotes: bool,
}

impl<'a> BusScanner<'a> {
    fn new(text: &'a str) -> Self {
        BusScanner { rest: text.chars(), previous: None, backslashes: 0, in_quotes: false }
    }

    fn advance(&mut self) -> Option<char> {
        let c = self.rest.next()?;
        self.backslashes = if c == '\\' { self.backslashes + 1 } else { 0 };
        self.previous = Some(c);
        Some(c)
    }

    fn rest(&self) -> &'a str {
        self.rest.as_str()
    }
}

impl Iterator for BusScanner<'_> {
    type Item = BusToken;

    fn next(&mut self) -> Option<BusToken> {
        loop {
            let (previous, escaped) = (self.previous, self.backslashes % 2 == 1);
            let c = self.advance()?;
            if c == '"' && !escaped {
                self.in_quotes = !self.in_quotes;
                continue;
            }
            return Some(match c {
                '\\' if self.in_quotes => BusToken::Text(self.advance().unwrap_or(c)),
                _ if self.in_quotes => BusToken::Text(c),
                '{' if previous.is_some_and(is_super_sub_overbar) => BusToken::FormatOpen,
                '{' => BusToken::Open,
                '}' => BusToken::Close,
                '\\' if self.rest().starts_with(' ') => BusToken::Text(self.advance().unwrap_or(c)),
                _ => BusToken::Plain(c),
            });
        }
    }
}

fn is_digits(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_digit())
}

fn to_long(digits: &str) -> i64 {
    digits.parse::<i32>().map_or(0, i64::from)
}

pub fn parse_bus_vector(bus: &str) -> Option<(String, Vec<String>)> {
    if !bus.contains('[') {
        return None;
    }
    let mut scanner = BusScanner::new(bus);
    let mut prefix = String::new();
    let mut brace_nesting = 0;
    let mut fmt_wraps_name = false;
    for token in scanner.by_ref() {
        match token {
            BusToken::FormatOpen => {
                brace_nesting += 1;
                prefix.push('{');
            }
            BusToken::Close => {
                brace_nesting -= 1;
                prefix.push('}');
            }
            BusToken::Open | BusToken::Plain(' ' | ']') => return None,
            BusToken::Plain('[') => {
                if brace_nesting > 0
                    && let Some((before, wrapped)) = prefix.rsplit_once('{')
                    && before.ends_with(is_super_sub_overbar)
                {
                    if wrapped.is_empty() {
                        prefix.truncate(before.len() - 1);
                    } else {
                        fmt_wraps_name = true;
                    }
                }
                break;
            }
            BusToken::Text(c) | BusToken::Plain(c) => prefix.push(c),
        }
    }
    let (first, rest) = scanner.rest().split_once("..").filter(|(first, rest)| is_digits(first) && !rest.is_empty())?;
    let (last, tail) = rest.split_once(']').unwrap_or((rest, ""));
    if !is_digits(last) {
        return None;
    }
    let closed = last.len() < rest.len();
    let (begin, end) = (to_long(first), if closed { to_long(last) } else { 0 });
    let mut suffix = String::new();
    for c in tail.chars() {
        match c {
            '}' => {
                brace_nesting -= 1;
                if fmt_wraps_name {
                    suffix.push('}');
                }
            }
            '+' | '-' | 'P' | 'N' => suffix.push(c),
            _ => return None,
        }
    }
    if brace_nesting != 0 || begin == end {
        return None;
    }
    let members = (begin.min(end)..=begin.max(end)).map(|idx| format!("{prefix}{idx}{suffix}")).collect();
    Some((prefix, members))
}

pub fn parse_bus_group(group: &str) -> Option<(String, Vec<String>)> {
    if !group.contains('{') {
        return None;
    }
    let mut scanner = BusScanner::new(group);
    let mut prefix = String::new();
    let mut brace_nesting = 0;
    for token in scanner.by_ref() {
        match token {
            BusToken::FormatOpen => {
                brace_nesting += 1;
                prefix.push('{');
            }
            BusToken::Close => {
                brace_nesting -= 1;
                prefix.push('}');
            }
            BusToken::Open => break,
            BusToken::Plain(' ' | '[' | ']') => return None,
            BusToken::Text(c) | BusToken::Plain(c) => prefix.push(c),
        }
    }
    if brace_nesting != 0 {
        return None;
    }
    let mut members = Vec::new();
    let mut member = String::new();
    let mut finish = |member: &mut String| {
        if !member.is_empty() {
            members.push(escape_net_name(&member.replace(' ', "\\ ")));
            member.clear();
        }
    };
    for token in scanner {
        match token {
            BusToken::FormatOpen => {
                brace_nesting += 1;
                member.push('{');
            }
            BusToken::Open => return None,
            BusToken::Close if brace_nesting > 0 => {
                brace_nesting -= 1;
                member.push('}');
            }
            BusToken::Close => {
                finish(&mut member);
                return Some((prefix, members));
            }
            BusToken::Plain(' ' | ',') => finish(&mut member),
            BusToken::Text(c) | BusToken::Plain(c) => member.push(c),
        }
    }
    None
}
