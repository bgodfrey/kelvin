// Port of KiCad 10.0.8 pcbnew/widgets/pcb_net_inspector_panel.cpp (the panel: the filter, the columns, the sort, the groups by net class, the options, the highlight of the selected net) over the engine query board.net_inspector.

mod rules;

pub(super) use rules::poll;

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashSet;

use rune::{Cursor, El, GrowthSpec, Key, TextEdit, col, edit_access, el, row, text, text_input};
use serde_json::{Value, json};

use super::chrome::{Cut, Weight, button, face, panel};
use super::State;
use super::search_pane::chip;
use crate::theme::{radius, space, text as ty};

const ROW_H: f32 = space::ROW_H;
const FILTER: &str = "net-inspector-filter";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetRow {
    pub code: i32,
    pub name: String,
    pub class: String,
    pub pads: i64,
    pub vias: i64,
    pub via: i64,
    pub track: i64,
    pub die: i64,
    pub total: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Name,
    Class,
    Total,
    Vias,
    Via,
    Track,
    Die,
    Pads,
}

const COLUMNS: [Column; 8] = [Column::Name, Column::Class, Column::Total, Column::Vias, Column::Via, Column::Track, Column::Die, Column::Pads];

impl Column {
    fn title(self, delay: bool) -> &'static str {
        match (self, delay) {
            (Column::Name, _) => "Name",
            (Column::Class, _) => "Netclass",
            (Column::Total, false) => "Total Length",
            (Column::Total, true) => "Total Delay",
            (Column::Vias, _) => "Via Count",
            (Column::Via, false) => "Via Length",
            (Column::Via, true) => "Via Delay",
            (Column::Track, false) => "Track Length",
            (Column::Track, true) => "Track Delay",
            (Column::Die, false) => "Die Length",
            (Column::Die, true) => "Die Delay",
            (Column::Pads, _) => "Pad Count",
        }
    }

    fn width(self) -> Option<f32> {
        match self {
            Column::Name => None,
            Column::Class => Some(70.0),
            Column::Total | Column::Track => Some(88.0),
            Column::Via | Column::Die => Some(76.0),
            Column::Vias | Column::Pads => Some(62.0),
        }
    }

    fn number(self) -> bool {
        !matches!(self, Column::Name | Column::Class)
    }

    fn value(self, net: &NetRow) -> i64 {
        match self {
            Column::Total => net.total,
            Column::Vias => net.vias,
            Column::Via => net.via,
            Column::Track => net.track,
            Column::Die => net.die,
            Column::Pads => net.pads,
            Column::Name | Column::Class => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Group(usize),
    Net(usize),
}

pub struct NetInspector {
    pub rows: Vec<NetRow>,
    pub filter: TextEdit,
    pub sort: Column,
    pub ascending: bool,
    pub group_by_class: bool,
    pub zero_pad_nets: bool,
    pub unconnected_nets: bool,
    pub delay: bool,
    detail: Option<rules::Detail>,
    table: Option<rules::Table>,
    pub closed: HashSet<String>,
    lines: Vec<Line>,
    groups: Vec<(String, NetRow, usize)>,
}

impl Default for NetInspector {
    fn default() -> NetInspector {
        NetInspector {
            rows: Vec::new(),
            filter: TextEdit::default(),
            sort: Column::Name,
            ascending: true,
            group_by_class: false,
            zero_pad_nets: false,
            unconnected_nets: false,
            delay: false,
            detail: None,
            table: None,
            closed: HashSet::new(),
            lines: Vec::new(),
            groups: Vec::new(),
        }
    }
}

fn compare(column: Column, a: &NetRow, b: &NetRow) -> Ordering {
    let by_name = || a.name.to_lowercase().cmp(&b.name.to_lowercase());
    match column {
        Column::Name => by_name(),
        Column::Class => a.class.to_lowercase().cmp(&b.class.to_lowercase()).then_with(by_name),
        number => number.value(a).cmp(&number.value(b)).then_with(by_name),
    }
}

impl NetInspector {
    pub fn rebuild(&mut self) {
        let (column, ascending) = (self.sort, self.ascending);
        let mut order: Vec<usize> = (0..self.rows.len()).collect();
        order.sort_by(|&a, &b| {
            let ordering = compare(column, &self.rows[a], &self.rows[b]);
            if ascending { ordering } else { ordering.reverse() }
        });
        self.lines.clear();
        self.groups.clear();
        if !self.group_by_class {
            self.lines.extend(order.into_iter().map(Line::Net));
            return;
        }
        let mut classes: Vec<String> = self.rows.iter().map(|net| net.class.clone()).collect();
        classes.sort_by_key(|class| class.to_lowercase());
        classes.dedup();
        for class in classes {
            let members: Vec<usize> = order.iter().copied().filter(|&at| self.rows[at].class == class).collect();
            let mut sum = NetRow { class: class.clone(), name: class.clone(), ..NetRow::default() };
            for &at in &members {
                let net = &self.rows[at];
                sum.pads += net.pads;
                sum.vias += net.vias;
                sum.via += net.via;
                sum.track += net.track;
                sum.die += net.die;
                sum.total += net.total;
            }
            self.groups.push((class.clone(), sum, members.len()));
            self.lines.push(Line::Group(self.groups.len() - 1));
            if !self.closed.contains(&class) {
                self.lines.extend(members.into_iter().map(Line::Net));
            }
        }
    }

    pub fn lines(&self) -> usize {
        self.lines.len()
    }

}

fn read_rows(reply: &Value, delay: bool) -> Vec<NetRow> {
    let number = |net: &Value, key: &str| net[key].as_i64().unwrap_or(0);
    reply["nets"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|net| NetRow {
            code: number(net, "code") as i32,
            name: net["name"].as_str().unwrap_or_default().to_owned(),
            class: net["netclass"].as_str().unwrap_or_default().to_owned(),
            pads: number(net, "pads"),
            vias: number(net, "vias"),
            via: number(net, if delay { "via_delay" } else { "via_length" }),
            track: number(net, if delay { "track_delay" } else { "track_length" }),
            die: number(net, if delay { "die_delay" } else { "die_length" }),
            total: number(net, if delay { "total_delay" } else { "total_length" }),
        })
        .collect()
}

pub fn refresh(s: &mut State) {
    let Some(inspector) = s.net_inspector.as_mut() else { return };
    let Some(engine) = s.engine.as_ref() else { return };
    let args = json!({ "filter": inspector.filter.text.trim(), "delay": inspector.delay, "zero_pad_nets": inspector.zero_pad_nets, "unconnected_nets": inspector.unconnected_nets });
    let Ok(reply) = engine.query("board.net_inspector", &args) else { return };
    inspector.rows = read_rows(&reply, inspector.delay);
    inspector.rebuild();
    if inspector.table.is_some() {
        rules::load_table(s);
    }
}

pub fn toggle(s: &mut State) {
    if s.net_inspector.take().is_some() {
        if super::dock::bottom_tab(s) == super::dock::BottomTab::NetInspector {
            let via = super::dock::via_of(s);
            super::dock::toggle(s, super::dock::Side::Bottom, via);
        }
        return;
    }
    if s.ui.view != super::View::Board || s.engine.as_ref().is_none_or(|engine| engine.design().board.is_none()) {
        return;
    }
    s.net_inspector = Some(Box::default());
    refresh(s);
    let via = super::dock::via_of(s);
    super::dock::open_tab(s, super::dock::BottomTab::NetInspector, via);
}

fn change(s: &mut State, edit: impl FnOnce(&mut NetInspector)) {
    if let Some(inspector) = s.net_inspector.as_mut() {
        edit(inspector);
    }
    refresh(s);
}

pub fn sort_by(s: &mut State, column: Column) {
    if let Some(inspector) = s.net_inspector.as_mut() {
        if inspector.sort == column {
            inspector.ascending = !inspector.ascending;
        } else {
            inspector.sort = column;
            inspector.ascending = true;
        }
        inspector.rebuild();
    }
}

pub fn pick(s: &mut State, line: usize) {
    let Some(inspector) = s.net_inspector.as_mut() else { return };
    match inspector.lines.get(line).copied() {
        Some(Line::Group(at)) => {
            let class = inspector.groups[at].0.clone();
            if !inspector.closed.remove(&class) {
                inspector.closed.insert(class);
            }
            inspector.rebuild();
        }
        Some(Line::Net(at)) => {
            let code = inspector.rows[at].code;
            s.set_net(Some(code));
        }
        None => {}
    }
}

fn length(s: &State, delay: bool, value: i64) -> String {
    if delay {
        return format!("{value} ps");
    }
    super::model::length_text(value, s.doc.cursor.units)
}

fn cell(s: &State, inspector: &NetInspector, column: Column, net: &NetRow, strong: bool) -> El {
    let c = &s.theme.c;
    let words = match column {
        Column::Name => super::net_name::display_net(&net.name),
        Column::Class => net.class.clone(),
        Column::Vias | Column::Pads => column.value(net).to_string(),
        _ => length(s, inspector.delay, column.value(net)),
    };
    let ink = if strong || column == Column::Name { c.ink } else { c.ink_muted };
    let font = if column.number() { ty::FIGURE } else if strong { ty::LABEL_STRONG } else { ty::LABEL };
    let nothing = column.number() && !matches!(column, Column::Vias | Column::Pads) && column.value(net) == 0;
    let label = if nothing { text("\u{2014}").font(font).color(ink).help(words) } else { Cut::Middle.text(words).font(font).color(ink) };
    let slot = match column.width() {
        Some(width) => el().w(width).min_w(0.0),
        None => el().grow(1.0).min_w(0.0),
    };
    let slot = if column.number() { row().w(column.width().unwrap_or(0.0)).justify_end().child(label) } else { slot.child(label) };
    slot
}

fn available_width(s: &State) -> f32 {
    super::frame::Frame::of(s, s.ui.window_size).free()[2]
}

fn visible_columns(s: &State) -> impl Iterator<Item = Column> {
    let width = available_width(s);
    COLUMNS.into_iter().filter(move |column| width >= match column {
        Column::Via | Column::Die => 778.0,
        Column::Vias | Column::Pads => 616.0,
        Column::Track => 462.0,
        Column::Class => 366.0,
        Column::Name | Column::Total => 0.0,
    })
}

fn net_line(s: &State, position: usize) -> El {
    let c = &s.theme.c;
    let Some(inspector) = s.net_inspector.as_ref() else { return el() };
    let Some(&line) = inspector.lines.get(position) else { return el() };
    let (net, group) = match line {
        Line::Net(at) => (&inspector.rows[at], None),
        Line::Group(at) => (&inspector.groups[at].1, Some(&inspector.groups[at])),
    };
    let lit = group.is_none() && s.net == Some(net.code);
    let indent = if group.is_none() && inspector.group_by_class { 16.0 } else { 0.0 };
    let mut line = row()
        .key(format!("net-inspector-row-{position}"))
        .h(ROW_H)
        .pl(8.0 + indent)
        .pr(8.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if lit { c.accent_wash } else if group.is_some() { c.well } else { rune::Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .label(match group {
            Some((class, _, members)) => format!("Net class {class}, {members} nets"),
            None => super::net_name::display_net(&net.name),
        })
        .on_press(move |s: &mut State| pick(s, position));
    line = match group {
        Some((class, _, _)) => line.expanded(!inspector.closed.contains(class)),
        None => line.checked(lit),
    };
    if let Some(table) = &inspector.table {
        if let Some((_, _, members)) = group {
            return line.child(super::chrome::disclosure(c, !inspector.closed.contains(&net.class)))
                .child(Cut::Middle.text(format!("{} ({members})", super::net_name::display_net(&net.class))).font(ty::LABEL_STRONG).color(c.ink).min_w(0.0).grow(1.0));
        }
        let code = net.code;
        let name = cell(s, inspector, Column::Name, net, true);
        if code <= 0 { return line.child(name); }
        return line.child(name.key(format!("net-table-detail-{code}")).cursor(Cursor::Pointer)
            .help("Show the rules for this net").on_press(move |s: &mut State| rules::open(s, code)))
            .child(rules::cells(s, table, net));
    }
    for column in visible_columns(s) {
        let strong = group.is_some() || lit;
        line = line.child(match (group, column) {
            (Some((_, _, members)), Column::Name) => {
                let open = !inspector.closed.contains(&net.class);
                row().grow(1.0).min_w(0.0).gap(4.0).items_center().child(super::chrome::disclosure(c, open)).child(Cut::Middle.text(format!("{} ({members})", super::net_name::display_net(&net.name))).font(ty::LABEL_STRONG).color(c.ink).min_w(0.0))
            }
            (Some(_), Column::Class) => el().w(column.width().unwrap_or(0.0)),
            _ => cell(s, inspector, column, net, strong),
        });
    }
    if group.is_none() && net.code > 0 {
        let code = net.code;
        line = line.child(chip(format!("net-rules-{code}"), "Rules", false, c)
            .label(format!("Rules for {}", super::net_name::display_net(&net.name)))
            .on_press(move |s: &mut State| rules::open(s, code)));
    } else {
        line = line.child(el().w(52.0));
    }
    line
}

fn line_key(s: &State, position: usize) -> Cow<'_, str> {
    Cow::Owned(format!("net-inspector-row-{position}-{}", s.net_inspector.as_ref().map_or(0, |inspector| inspector.rows.len())))
}

fn options(s: &State, inspector: &NetInspector) -> El {
    let c = &s.theme.c;
    let input = text_input(&inspector.filter, ty::BODY).color(c.ink)
        .key(FILTER)
        .label("Filter nets")
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .placeholder("Filter by net name or net class", c.ink_muted)
        .caret(c.accent, c.text_selection)
        .on_edit(edit_access(|s: &mut State| &mut s.net_inspector.as_mut().expect("the panel is open while its input shows").filter))
        .on_input_key(|s: &mut State, ev, tx| match ev.key {
            Key::Enter => {
                tx.instant();
                refresh(s);
                true
            }
            _ => false,
        });
    let field = row().grow(1.0).min_w(160.0).h(28.0).px(8.0).items_center().radius(radius::ROW).fill(c.well).child(input);
    row()
        .min_h(space::CONTROL + 4.0)
        .px(8.0)
        .py(crate::theme::step::HALF)
        .gap(crate::theme::step::S1H)
        .items_center()
        .flex_wrap()
        .child(field)
        .child(chip("net-inspector-rules".into(), "Rules table", inspector.table.is_some(), c).on_press(rules::toggle))
        .child(chip("net-inspector-groups".into(), "By net class", inspector.group_by_class, c).on_press(|s: &mut State| change(s, |i| i.group_by_class = !i.group_by_class)))
        .child(chip("net-inspector-zero".into(), "No pads", inspector.zero_pad_nets, c).on_press(|s: &mut State| change(s, |i| i.zero_pad_nets = !i.zero_pad_nets)))
        .child(chip("net-inspector-unconnected".into(), "Unconnected", inspector.unconnected_nets, c).on_press(|s: &mut State| change(s, |i| i.unconnected_nets = !i.unconnected_nets)))
        .child(chip("net-inspector-delay".into(), "Delay", inspector.delay, c).on_press(|s: &mut State| change(s, |i| i.delay = !i.delay)))
}

fn columns(s: &State, inspector: &NetInspector) -> El {
    let c = &s.theme.c;
    if inspector.table.is_some() { return rules::head(s); }
    let mut line = row().h(ROW_H).pl(8.0).pr(16.0).gap(8.0).items_center();
    for column in visible_columns(s) {
        let sorted = inspector.sort == column;
        let label = row().gap(crate::theme::step::HALF).items_center().min_w(0.0).child(Cut::Tail.text(column.title(inspector.delay)).font(ty::LABEL_STRONG).color(if sorted { c.ink } else { c.ink_muted }).min_w(0.0)).children(sorted.then(|| super::chrome::sort_mark(c, inspector.ascending)));
        let cell = match column.width() {
            Some(width) if column.number() => row().w(width).justify_end().child(label),
            Some(width) => row().w(width).min_w(0.0).child(label),
            None => row().grow(1.0).min_w(0.0).child(label),
        };
        line = line.child(cell.key(format!("net-inspector-sort-{column:?}")).cursor(Cursor::Pointer).on_press(move |s: &mut State| sort_by(s, column)));
    }
    line.child(el().w(52.0))
}

fn clear_filter(s: &mut State) {
    change(s, |inspector| inspector.filter = TextEdit::default());
}

fn empty(s: &State, inspector: &NetInspector) -> El {
    let c = &s.theme.c;
    let filter = inspector.filter.text.trim();
    let line = row().key("net-inspector-empty").h(ROW_H * 2.0).px(12.0).gap(8.0).items_center().role("status");
    if !filter.is_empty() {
        return line
            .child(Cut::Middle.text(format!("No net matches \u{201c}{filter}\u{201d}.")).font(ty::LABEL).color(c.ink_muted).min_w(0.0).shrink())
            .child(button(&s.theme.kit, "net-inspector-clear", "Clear filter", Weight::Secondary).on_press(clear_filter));
    }
    let hidden = !inspector.zero_pad_nets || !inspector.unconnected_nets;
    let words = if hidden { "No nets to list. Turn on No pads or Unconnected to include more." } else { "This board has no nets." };
    line.child(text(words).font(ty::LABEL).color(c.ink_muted).wrap())
}

pub fn view(s: &State) -> Option<El> {
    let inspector = s.net_inspector.as_ref()?;
    let c = &s.theme.c;
    if let Some(detail) = &inspector.detail {
        return Some(rules::view(s, detail));
    }
    let rows = col().key("net-inspector-rows").growth(GrowthSpec::default()).virtual_rows(inspector.lines(), ROW_H, line_key, net_line);
    let list = if inspector.lines() == 0 {
        empty(s, inspector)
    } else {
        crate::shell::chrome::scrolled(col().key("net-inspector-list").w_full().grow(1.0).min_h(0.0)).child(rows)
    };
    Some(
        panel(c)
            .key("net-inspector")
            .w_full()
            .h_full()
            .child(face(col().h_full().min_h(0.0), "net-inspector-face").child(options(s, inspector)).child(columns(s, inspector)).child(list).children(inspector.table.as_ref().and_then(|table| rules::editor(s, table))).pb(4.0)),
    )
}

pub fn scene(s: &mut State, grouped: bool) {
    s.set_view(super::View::Board);
    toggle(s);
    super::dock::open_tab(s, super::dock::BottomTab::NetInspector, super::dock::Via::Key);
    if grouped {
        change(s, |inspector| inspector.group_by_class = true);
    }
}
