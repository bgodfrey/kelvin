// Port of KiCad 10.0.8 eeschema/net_navigator.cpp (RefreshNetNavigator, onNetNavigatorSelection, SelectNextPrevNetNavigatorItem, ToggleNetNavigator, FindNetInInspector) and the actions of eeschema/tools/sch_selection_tool.cpp (SelectNext, SelectPrevious).

use std::collections::HashSet;

use kelvin_engine::kiid::Kiid;
use rune::{Cursor, El, Key, TextEdit, col, edit_access, el, icon, row, spacer, text, text_input};
use rune_kit::glyphs;
use serde_json::{Value, json};

use super::chrome::{Cut, face, icon_button, panel};
use super::keymap::Action;
use super::{State, icons};
use crate::theme::{motion, radius, space, text as ty};
use crate::shell::feedback::Kind;

const VISIBLE_ROWS: f32 = 14.0;
const ROW_GAP: f32 = 1.0;
const LIST_PAD: f32 = 4.0;
const INDENT: f32 = 14.0;
const FILTER: &str = "net-navigator-filter";

pub struct Leaf {
    pub text: String,
    pub id: Kiid,
    pub parent: Option<Kiid>,
    pub sheet: usize,
    pub at: [f64; 2],
}

pub struct SheetNode {
    pub path: String,
    pub leaves: Vec<Leaf>,
}

pub struct Net {
    pub name: String,
    pub sheets: Vec<SheetNode>,
}

#[derive(Default)]
pub struct NetNavigator {
    pub root: String,
    pub single_net: bool,
    pub single_sheet: bool,
    pub nets: Vec<Net>,
    pub filter: TextEdit,
    pub regex: bool,
    pub flipped: HashSet<String>,
    pub selected: Option<Kiid>,
    pub error: Option<String>,
}

#[derive(Clone, Copy)]
enum Node {
    Net(usize),
    Sheet(usize, usize),
    Leaf(usize, usize, usize),
}

fn net_key(net: &Net) -> String {
    format!("net:{}", net.name)
}

fn sheet_key(net: &Net, sheet: &SheetNode) -> String {
    format!("sheet:{}:{}", net.name, sheet.path)
}

impl NetNavigator {
    fn is_open(&self, key: &str, by_default: bool) -> bool {
        by_default != self.flipped.contains(key)
    }

    fn visible(&self) -> Vec<Node> {
        let mut nodes = Vec::new();
        for (n, net) in self.nets.iter().enumerate() {
            if !self.single_net {
                nodes.push(Node::Net(n));
                if !self.is_open(&net_key(net), true) {
                    continue;
                }
            }
            for (k, sheet) in net.sheets.iter().enumerate() {
                nodes.push(Node::Sheet(n, k));
                if !self.is_open(&sheet_key(net, sheet), self.single_sheet) {
                    continue;
                }
                nodes.extend((0..sheet.leaves.len()).map(|i| Node::Leaf(n, k, i)));
            }
        }
        nodes
    }

    fn leaves(&self) -> Vec<&Leaf> {
        self.nets.iter().flat_map(|net| net.sheets.iter().flat_map(|sheet| sheet.leaves.iter())).collect()
    }
}

fn read_leaf(entry: &Value) -> Option<Leaf> {
    let at = entry["at"].as_array()?;
    Some(Leaf {
        text: entry["text"].as_str()?.to_owned(),
        id: Kiid::parse(entry["id"].as_str()?)?,
        parent: entry["parent"].as_str().and_then(Kiid::parse),
        sheet: entry["sheet"].as_u64()? as usize,
        at: [at.first()?.as_f64()?, at.get(1)?.as_f64()?],
    })
}

fn read_tree(reply: &Value, navigator: &mut NetNavigator) {
    navigator.root = reply["root"].as_str().unwrap_or_default().to_owned();
    navigator.single_net = reply["single_net"].as_bool().unwrap_or(false);
    navigator.nets = reply["nets"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|net| Net {
            name: net["name"].as_str().unwrap_or_default().to_owned(),
            sheets: net["sheets"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|sheet| SheetNode {
                    path: sheet["path"].as_str().unwrap_or_default().to_owned(),
                    leaves: sheet["items"].as_array().into_iter().flatten().filter_map(read_leaf).collect(),
                })
                .collect(),
        })
        .collect();
}

pub fn refresh(s: &mut State) {
    let Some(navigator) = s.net_navigator.as_mut() else { return };
    let Some(engine) = s.engine.as_ref() else { return };
    let highlighted = s.sheets.as_ref().map(|sheets| sheets.highlighted.clone()).unwrap_or_default();
    let units = match s.doc.cursor.units {
        super::model::Units::Mm => "mm",
        super::model::Units::Mil => "mils",
        super::model::Units::Inch => "in",
    };
    let mut args = json!({ "units": units, "regex": navigator.regex });
    if highlighted.is_empty() {
        args["filter"] = json!(navigator.filter.text.trim());
    } else {
        args["net"] = json!(highlighted);
    }
    populate(navigator, engine, args);
}

fn populate(navigator: &mut NetNavigator, engine: &kelvin_engine::core::Engine, args: Value) {
    let Ok(reply) = engine.query("schematic.net_navigator", &args) else { return };
    navigator.single_sheet = engine.design().schematic.as_ref().is_some_and(|schematic| schematic.hierarchy.len() == 1);
    if let Some(error) = reply["error"].as_str() {
        navigator.error = Some(error.to_owned());
        return;
    }
    navigator.error = None;
    read_tree(&reply, navigator);
}

pub fn follow(s: &mut State) {
    let Some(navigator) = s.net_navigator.as_mut() else { return };
    let leaves = || navigator.nets.iter().flat_map(|net| &net.sheets).flat_map(|sheet| &sheet.leaves);
    let only = if s.selected.len() <= 4 {
        let mut hits = s.selected.iter().copied().filter(|id| leaves().any(|leaf| leaf.id == *id || leaf.parent == Some(*id)));
        let Some(id) = hits.next() else { return };
        if hits.next().is_some() {
            return;
        }
        id
    } else {
        let mut hit = None;
        for leaf in leaves() {
            for id in [Some(leaf.id), leaf.parent].into_iter().flatten() {
                if s.selected.contains(&id) {
                    if hit.is_some_and(|previous| previous != id) {
                        return;
                    }
                    hit = Some(id);
                }
            }
        }
        let Some(id) = hit else { return };
        id
    };
    let maps_to = |leaf: &Leaf| leaf.id == only || leaf.parent == Some(only);
    if navigator.selected.is_some_and(|id| leaves().any(|leaf| leaf.id == id && maps_to(leaf))) {
        return;
    }
    let mut found: Option<(usize, usize, Kiid)> = None;
    for (n, net) in navigator.nets.iter().enumerate() {
        for (k, sheet) in net.sheets.iter().enumerate() {
            for leaf in sheet.leaves.iter().filter(|leaf| maps_to(leaf)) {
                if found.is_none() || leaf.id == only {
                    found = Some((n, k, leaf.id));
                }
            }
        }
    }
    let Some((n, k, id)) = found else { return };
    navigator.selected = Some(id);
    let (net_open, sheet_open) = {
        let net = &navigator.nets[n];
        ((net_key(net), true), (sheet_key(net, &net.sheets[k]), navigator.single_sheet))
    };
    for (key, by_default) in [net_open, sheet_open] {
        if !navigator.is_open(&key, by_default) {
            navigator.flipped.insert(key);
        }
    }
}

pub fn toggle(s: &mut State) {
    if s.net_navigator.take().is_some() {
        return;
    }
    s.net_navigator = Some(Box::default());
    refresh(s);
}

pub fn find_net(s: &mut State) {
    let net = selected_net(s).or_else(|| s.sheets.as_ref().map(|sheets| sheets.highlighted.clone()).filter(|net| !net.is_empty()));
    let Some(net) = net else {
        s.say(Kind::Refusal { near: None }, "Net navigator", "No connected net selected.");
        return;
    };
    if s.net_navigator.is_none() {
        s.net_navigator = Some(Box::default());
    }
    if let Some(sheets) = s.sheets.as_mut() {
        sheets.highlighted.clear();
    }
    if let Some(navigator) = s.net_navigator.as_mut() {
        navigator.filter = TextEdit::new(net);
    }
    refresh(s);
}

fn selected_net(s: &State) -> Option<String> {
    let engine = s.engine.as_ref()?;
    let ids: Vec<String> = s.selected.iter().map(ToString::to_string).collect();
    if ids.is_empty() {
        return None;
    }
    let page = s.sheets.as_ref().and_then(|sheets| engine.design().schematic.as_ref().map(|schematic| &schematic.hierarchy[sheets.current].page_number));
    let reply = engine.query("schematic.net_navigator", &json!({ "ids": ids, "page": page })).ok()?;
    reply["selection_net"].as_str().filter(|net| !net.is_empty()).map(str::to_owned)
}

fn show(s: &mut State, sheet: usize, id: Kiid, parent: Option<Kiid>, at: [f64; 2]) {
    if s.sheets.as_ref().is_some_and(|sheets| sheets.current != sheet) {
        s.go_to_sheet(sheet);
    }
    s.set_selection(HashSet::from([parent.unwrap_or(id)]));
    s.focus_on_location(at);
}

pub fn pick(s: &mut State, node: usize) {
    let Some(navigator) = s.net_navigator.as_mut() else { return };
    let visible = navigator.visible();
    let Some(&clicked) = visible.get(node) else { return };
    match clicked {
        Node::Net(n) => {
            let key = net_key(&navigator.nets[n]);
            if !navigator.flipped.remove(&key) {
                navigator.flipped.insert(key);
            }
        }
        Node::Sheet(n, k) => {
            let key = sheet_key(&navigator.nets[n], &navigator.nets[n].sheets[k]);
            if !navigator.flipped.remove(&key) {
                navigator.flipped.insert(key);
            }
        }
        Node::Leaf(n, k, i) => {
            let leaf = &navigator.nets[n].sheets[k].leaves[i];
            let (sheet, id, parent, at) = (leaf.sheet, leaf.id, leaf.parent, leaf.at);
            show(s, sheet, id, parent, at);
            select_row(s, id);
        }
    }
}

fn select_row(s: &mut State, id: Kiid) {
    if let Some(navigator) = s.net_navigator.as_mut() {
        navigator.selected = Some(id);
    }
}

pub fn step(s: &mut State, forward: bool) {
    let Some(navigator) = s.net_navigator.as_mut() else { return };
    let leaves = navigator.leaves();
    if leaves.is_empty() {
        return;
    }
    let current = navigator.selected.and_then(|id| leaves.iter().position(|leaf| leaf.id == id)).or_else(|| leaves.iter().position(|leaf| s.selected.contains(&leaf.parent.unwrap_or(leaf.id))));
    let Some(current) = current else { return };
    let next = if forward { (current + 1) % leaves.len() } else { (current + leaves.len() - 1) % leaves.len() };
    let leaf = leaves[next];
    let (sheet, id, parent, at) = (leaf.sheet, leaf.id, leaf.parent, leaf.at);
    show(s, sheet, id, parent, at);
    select_row(s, id);
}

fn node_row(s: &State, navigator: &NetNavigator, index: usize, node: Node) -> El {
    let c = &s.theme.c;
    let (depth, label, chevron, lit) = match node {
        Node::Net(n) => {
            let net = &navigator.nets[n];
            (0, super::net_name::display_net(&net.name), Some(navigator.is_open(&net_key(net), true)), false)
        }
        Node::Sheet(n, k) => {
            let net = &navigator.nets[n];
            let sheet = &net.sheets[k];
            (if navigator.single_net { 0 } else { 1 }, sheet.path.clone(), Some(navigator.is_open(&sheet_key(net, sheet), navigator.single_sheet)), false)
        }
        Node::Leaf(n, k, i) => {
            let leaf = &navigator.nets[n].sheets[k].leaves[i];
            (if navigator.single_net { 1 } else { 2 }, leaf.text.clone(), None, navigator.selected == Some(leaf.id))
        }
    };
    let mark = match chevron {
        Some(open) => icon(&glyphs::CHEVRON_DOWN, 14.0).color(c.ink_muted).rotate(if open { 0.0 } else { -std::f32::consts::FRAC_PI_2 }).rotate_motion(motion::FAST),
        None => el().size(14.0, 14.0),
    };
    row().key(format!("net-node-{index}"))
        .h(space::ROW_H)
        .pl(4.0 + INDENT * depth as f32)
        .pr(space::ROW_PAD)
        .gap(4.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if lit { c.accent_wash } else { rune::Color::TRANSPARENT })
        .motion(motion::FAST)
        .cursor(Cursor::Pointer)
        .help(&label)
        .on_press(move |s: &mut State| pick(s, index))
        .child(mark)
        .child(el().grow(1.0).min_w(0.0).child(Cut::Middle.text(label).font(if lit { ty::LABEL_STRONG } else { ty::LABEL }).color(if chevron.is_some() { c.ink } else { c.ink_muted })))
}

fn header(s: &State, navigator: &NetNavigator) -> El {
    let c = &s.theme.c;
    row().h(space::CONTROL)
        .pl(12.0)
        .pr(4.0)
        .gap(2.0)
        .items_center()
        .child(text("Net navigator").font(ty::LABEL_STRONG).color(c.ink))
        .child(text(navigator.nets.len().to_string()).font(ty::FIGURE).color(c.ink).ml(6.0))
        .child(spacer())
        .child(
            icon_button(c, "net-navigator-hide".into(), &icons::PANEL_HIDE, space::ROW_H, false)
                .label("Hide Net Navigator")
                .help("Hide Net Navigator")
                .help_keys(s.keymap.caps(Action::ToggleNetNavigator))
                .on_press(|s: &mut State| s.run(Action::ToggleNetNavigator)),
        )
}

fn filter_row(s: &State, navigator: &NetNavigator) -> El {
    let c = &s.theme.c;
    let highlighted = s.sheets.as_ref().is_some_and(|sheets| !sheets.highlighted.is_empty());
    let input = text_input(&navigator.filter, ty::BODY).color(c.ink)
        .key(FILTER)
        .label("Filter nets")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .placeholder(if highlighted { "A net is highlighted" } else { "Filter nets" }, c.ink_muted)
        .caret(c.accent, c.text_selection)
        .on_edit(edit_access(|s: &mut State| &mut s.net_navigator.as_mut().expect("the panel is open while its input shows").filter))
        .on_input_change(|s: &mut State, _| refresh(s))
        .on_input_key(|s: &mut State, ev, tx| match ev.key {
            Key::Enter => {
                tx.instant();
                refresh(s);
                true
            }
            _ => false,
        });
    let regex = el()
        .key("net-navigator-regex")
        .h(24.0)
        .px(8.0)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .help("Match the filter as a regular expression")
        .fill(if navigator.regex { c.accent_wash } else { c.well })
        .on_press(|s: &mut State| {
            if let Some(navigator) = s.net_navigator.as_mut() {
                navigator.regex = !navigator.regex;
            }
            refresh(s);
        })
        .child(text(".*").font(ty::FIGURE).color(c.ink));
    let field = row().grow(1.0).min_w(0.0).h(28.0).px(8.0).items_center().radius(radius::ROW).fill(c.well).child(input);
    let field_row = row().h(space::CONTROL).px(8.0).gap(6.0).items_center().child(field).child(regex);
    let error = navigator.error.as_ref().map(|error| row().px(12.0).pb(4.0).child(text(error).font(ty::LABEL).color(c.error).wrap()));
    col().child(field_row).children(error)
}

pub fn view(s: &State) -> Option<El> {
    let navigator = s.net_navigator.as_ref()?;
    let c = &s.theme.c;
    let nodes = navigator.visible();
    let rows = nodes.iter().enumerate().map(|(i, node)| node_row(s, navigator, i, *node));
    let list = col().px(4.0).pb(LIST_PAD).gap(ROW_GAP).children(rows);
    let list = if nodes.len() as f32 > VISIBLE_ROWS { crate::shell::chrome::scrolled(list.max_h((space::ROW_H + ROW_GAP) * VISIBLE_ROWS + LIST_PAD - ROW_GAP)) } else { list };
    Some(
        panel(c)
            .key("net-navigator")
            .w_full()
            .child(face(col(), "net-navigator-face").child(header(s, navigator)).child(filter_row(s, navigator)).child(list)),
    )
}

pub fn scene(s: &mut State, found: bool) {
    s.set_view(super::View::Schematic);
    toggle(s);
    let Some(navigator) = s.net_navigator.as_mut() else { return };
    for net in &navigator.nets {
        for sheet in &net.sheets {
            navigator.flipped.insert(sheet_key(net, sheet));
        }
    }
    let first = navigator.nets.iter().flat_map(|net| net.sheets.iter().flat_map(|sheet| sheet.leaves.iter())).next().map(|leaf| (leaf.id, leaf.parent.unwrap_or(leaf.id), leaf.sheet, leaf.at));
    let Some((id, target, sheet, at)) = first else { return };
    navigator.selected = Some(id);
    show(s, sheet, id, Some(target), at);
    if found {
        find_net(s);
    }
}

impl State {
    pub(crate) fn show_simulation_wire(&mut self, net: &str) {
        let Some(engine) = self.engine.as_ref() else { return };
        let mut tree = NetNavigator::default();
        populate(&mut tree, engine, json!({ "net": net }));
        let Some(leaf) = tree.nets.iter().find(|item| item.name == net).and_then(|item| item.sheets.iter().flat_map(|sheet| &sheet.leaves).next()) else {
            return self.say(Kind::Refusal { near: None }, "Simulator", format!("Could not locate {net} on the schematic."));
        };
        self.simulator_expand(false);
        self.set_view(super::View::Schematic);
        show(self, leaf.sheet, leaf.id, leaf.parent, leaf.at);
        super::sch_highlight::set_connection(self, net.to_owned());
    }
}
