use kelvin_engine::library::search::search;
use kelvin_engine::library::{LibraryKind, LibraryManager};
use kelvin_engine::sch::lib_symbol::str_num_cmp_ignore_case;
use rune::{Color, Cursor, El, GrowthSpec, TextEdit, col, el, icon, row, spacer, text, text_input};
use rune_kit::glyphs;

use crate::shell::chrome::{Cut, Weight, button, face, glide, hovered};
use crate::shell::keymap::Action;
use crate::shell::{List, State};
use crate::theme::{Colors, motion, radius, space, text as ty};

#[derive(Debug, Clone, PartialEq)]
pub enum TreeRow {
    Library { nickname: String, matches: Option<usize> },
    Part { nickname: String, name: String },
}

impl TreeRow {
    pub fn key(&self, prefix: &str) -> String {
        match self {
            TreeRow::Library { nickname, .. } => format!("{prefix}-lib:{nickname}"),
            TreeRow::Part { nickname, name } => format!("{prefix}:{nickname}:{name}"),
        }
    }
}

pub struct Tree {
    pub kind: LibraryKind,
    pub prefix: &'static str,
    pub noun: &'static str,
    pub list: List,
    pub manage: Action,
    pub rows: fn(&State) -> &[TreeRow],
    pub line: fn(&State, usize) -> El,
    pub toggle: fn(&mut State, String),
    pub open: fn(&mut State, String),
    pub file: fn(&State, &str, Option<&str>) -> Option<std::path::PathBuf>,
    pub clear_filter: fn(&mut State) -> bool,
}

pub struct Marks<'a> {
    pub expanded: &'a [String],
    pub pinned: &'a [String],
    pub open: Option<&'a str>,
}

fn part_names(libraries: &LibraryManager, kind: LibraryKind, nickname: &str) -> Vec<String> {
    match kind {
        LibraryKind::Symbol => libraries.symbol_library(nickname).map(|loaded| loaded.infos.iter().map(|info| info.name.clone()).collect()),
        LibraryKind::Footprint => libraries.footprint_library(nickname).map(|loaded| loaded.infos.iter().map(|info| info.name.clone()).collect()),
    }
    .unwrap_or_default()
}

pub fn rows(libraries: &LibraryManager, kind: LibraryKind, filter: &str, expanded: &[String], pinned: &[String]) -> Vec<TreeRow> {
    let filter = filter.trim();
    if !filter.is_empty() {
        return filtered_rows(libraries, kind, filter);
    }
    let mut nicknames: Vec<&String> = libraries.chooser_rows(kind).map(|library| &library.nickname).collect();
    nicknames.sort_by(|a, b| pinned.contains(*b).cmp(&pinned.contains(*a)).then_with(|| str_num_cmp_ignore_case(a, b)));
    let mut rows = Vec::new();
    for nickname in nicknames {
        rows.push(TreeRow::Library { nickname: nickname.clone(), matches: None });
        if expanded.contains(nickname) {
            rows.extend(part_names(libraries, kind, nickname).into_iter().map(|name| TreeRow::Part { nickname: nickname.clone(), name }));
        }
    }
    rows
}

fn filtered_rows(libraries: &LibraryManager, kind: LibraryKind, filter: &str) -> Vec<TreeRow> {
    let found = search(libraries, kind, filter, usize::MAX, None);
    let mut groups: Vec<(&str, bool, i32, Vec<&str>)> = Vec::new();
    for hit in &found.hits {
        match groups.iter_mut().find(|group| group.0 == hit.library) {
            Some(group) => {
                group.1 |= hit.exact;
                group.2 = group.2.max(hit.score);
                group.3.push(&hit.name);
            }
            None => groups.push((&hit.library, hit.exact, hit.score, vec![&hit.name])),
        }
    }
    groups.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)).then_with(|| str_num_cmp_ignore_case(a.0, b.0)));
    let mut rows = Vec::new();
    for (nickname, _, _, names) in groups {
        rows.push(TreeRow::Library { nickname: nickname.to_owned(), matches: Some(names.len()) });
        for name in names {
            rows.push(TreeRow::Part { nickname: nickname.to_owned(), name: name.to_owned() });
        }
    }
    rows
}

pub fn line(s: &State, tree: &'static Tree, at: usize, marks: Marks, failed: impl Fn(&str) -> bool) -> El {
    let c = &s.theme.c;
    let Some(entry) = (tree.rows)(s).get(at) else { return el() };
    let base = row().key(entry.key(tree.prefix)).h(space::ROW_H).pr(8.0).gap(6.0).items_center().radius(radius::ROW).motion(motion::FAST).cursor(Cursor::Pointer).press(c.pressed);
    match entry {
        TreeRow::Library { nickname, matches } => {
            let open = matches.is_some() || marks.expanded.contains(nickname);
            let failed = failed(nickname);
            let pinned = marks.pinned.contains(nickname);
            let toggled = nickname.clone();
            let chevron = icon(&glyphs::CHEVRON_DOWN, 14.0).color(c.ink_muted).rotate(if open { 0.0 } else { -std::f32::consts::FRAC_PI_2 }).rotate_motion(motion::FAST);
            let menu_of = nickname.clone();
            base.pl(6.0)
                .help(if failed { "Try to load the library again" } else if open { "Collapse library" } else { "Expand library" })
                .on_press(move |s: &mut State| (tree.toggle)(s, toggled.clone()))
                .on_secondary_press(move |s: &mut State, at, _| {
                    let file = (tree.file)(s, &menu_of, None);
                    crate::shell::palette::menu::open_tree_menu(s, [at.x, at.y], file, Some((tree.kind, menu_of.clone())))
                })
                .child(el().size(16.0, 16.0).center().child(chevron))
                .child(el().grow(1.0).min_w(0.0).child(Cut::Middle.text(nickname.clone()).font(ty::LABEL).color(c.ink)))
                .children(pinned.then(|| text("Pinned").font(ty::MICRO).color(c.ink_muted)))
                .children(failed.then(|| text("Not loaded").font(ty::LABEL).color(c.error)))
                .children(matches.map(|n| text(n.to_string()).font(ty::FIGURE).color(c.ink)))
        }
        TreeRow::Part { nickname, name } => {
            let lib_id = format!("{nickname}:{name}");
            let active = marks.open == Some(lib_id.as_str());
            let menu_of = (nickname.clone(), name.clone());
            base.pl(28.0)
                .fill(if active { c.accent_wash } else { Color::TRANSPARENT })
                .help(lib_id.clone())
                .on_press(move |s: &mut State| (tree.open)(s, lib_id.clone()))
                .on_secondary_press(move |s: &mut State, at, _| {
                    let file = (tree.file)(s, &menu_of.0, Some(&menu_of.1));
                    crate::shell::palette::menu::open_tree_menu(s, [at.x, at.y], file, Some((tree.kind, menu_of.0.clone())))
                })
                .child(el().grow(1.0).min_w(0.0).child(text(name.clone()).font(if active { ty::LABEL_STRONG } else { ty::LABEL }).color(if active { c.ink } else { c.ink_muted }).truncate_middle().help_when_truncated(name.clone())))
        }
    }
}

pub fn filter_input(edit: &TextEdit, key: &'static str, label: &'static str, c: &Colors) -> El {
    text_input(edit, ty::BODY)
        .color(c.ink)
        .key(key)
        .label(label)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .placeholder("Filter", c.ink_muted)
        .caret(c.accent, c.accent_wash)
}

pub fn filter_box(tree: &Tree, input: El, c: &Colors) -> El {
    row().key(format!("{}-filter-box", tree.prefix))
        .h(space::CONTROL)
        .mx(8.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(c.well)
        .child(icon(&glyphs::SEARCH, 14.0).color(c.ink_muted))
        .child(input)
}

fn empty(s: &State, tree: &'static Tree, filter: &str) -> El {
    let c = &s.theme.c;
    let noun = tree.noun;
    let (title, detail) = if filter.is_empty() {
        (format!("No {noun} libraries"), "The library tables of the project and the user list none.".to_owned())
    } else {
        (format!("No {noun} matches \u{201c}{filter}\u{201d}"), "The filter reads names, descriptions and keywords.".to_owned())
    };
    let recover = if filter.is_empty() {
        button(&s.theme.kit, format!("{}-manage-libraries", tree.prefix), &format!("Manage {noun} libraries"), Weight::Secondary).on_press(move |s: &mut State| s.run(tree.manage))
    } else {
        button(&s.theme.kit, format!("{}-clear-filter", tree.prefix), "Clear filter", Weight::Secondary).on_press(move |s: &mut State| {
            (tree.clear_filter)(s);
        })
    };
    col().key(format!("{}-empty", tree.prefix)).px(12.0).py(8.0).gap(4.0).child(text(title).font(ty::LABEL_STRONG).color(c.ink)).child(text(detail).font(ty::LABEL).color(c.ink_muted).wrap()).child(el().h(4.0)).child(row().child(recover))
}

pub struct Parts<'a> {
    pub title: &'static str,
    pub controls: Vec<El>,
    pub filter_text: &'a str,
    pub filter: El,
    pub notice: Option<El>,
    pub card: Option<El>,
    pub cursor: Option<usize>,
    pub room: f32,
}

pub fn panel(s: &State, tree: &'static Tree, parts: Parts) -> El {
    let c = &s.theme.c;
    let entries = (tree.rows)(s);
    let count = entries.len();
    let libraries = entries.iter().filter(|r| matches!(r, TreeRow::Library { .. })).count();
    let header = row()
        .h(space::CONTROL)
        .px(12.0)
        .items_center()
        .gap(8.0)
        .on_secondary_press(|s: &mut State, at, _| crate::shell::palette::menu::open_tree_menu(s, [at.x, at.y], None, None))
        .child(text(parts.title).font(ty::LABEL_STRONG).color(c.ink))
        .child(spacer())
        .children(parts.controls)
        .child(text(libraries.to_string()).font(ty::FIGURE).color(c.ink));
    let body = if count == 0 {
        empty(s, tree, parts.filter_text.trim())
    } else {
        let lit = hovered(s, tree.list).or(parts.cursor);
        let rows = col().key(format!("{}-rows", tree.prefix)).growth(GrowthSpec::default()).virtual_rows(count, space::ROW_H, move |s: &State, i| (tree.rows)(s).get(i).map(|entry| entry.key(tree.prefix)).unwrap_or_default().into(), move |s: &State, i| (tree.line)(s, i));
        crate::shell::chrome::scrolled(col().px(4.0).pb(4.0).child(glide(tree.list, lit, space::ROW_H, count, [rows], c)).max_h(parts.room.max(space::ROW_H)))
    };
    crate::shell::chrome::panel(c)
        .key(format!("{}-tree", tree.prefix))
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(face(col(), &format!("{}-tree-face", tree.prefix)).gap(4.0).child(header).child(parts.filter).children(parts.notice).child(body).children(parts.card))
}
