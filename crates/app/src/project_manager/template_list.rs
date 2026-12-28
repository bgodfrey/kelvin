// Port of KiCad 10.0.8 kicad/dialogs/dialog_template_selector.cpp: the recent templates (BuildMRUList), the filter and the search (ApplyFilter), the other template folder (onBrowseClicked, onClearBrowsedClicked) and the refresh that keeps the selection (RefreshTemplateList).

use std::path::{Path, PathBuf};

use kelvin_engine::project::history::ManagerSettings;
use kelvin_engine::project::template::{Category, ProjectTemplate};
use rune::{Cursor, El, GrowthSpec, ScrollSpec, TextEdit, col, icon, row, text, text_input};
use rune_kit::{SegmentedControl, glyphs};

use super::new::{button, well};
use crate::shell::chrome::{Cut, cut, glide, group_label, hovered};
use crate::shell::home::shown;
use crate::shell::{List, State};
use crate::theme::{Colors, kit, radius, space, text as ty};

pub const LIST_W: f32 = 300.0;
const FILTERS: [&str; 4] = ["All", "User", "System", "Other"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    User,
    System,
    Browsed,
}

impl Filter {
    pub fn from_choice(choice: i32) -> Filter {
        match choice {
            1 => Filter::User,
            2 => Filter::System,
            3 => Filter::Browsed,
            _ => Filter::All,
        }
    }

    pub fn choice(self) -> i32 {
        self as i32
    }

    fn admits(self, category: Category) -> bool {
        match self {
            Filter::All => true,
            Filter::User => category == Category::User,
            Filter::System => category == Category::System,
            Filter::Browsed => category == Category::Browsed,
        }
    }
}

pub fn admitted(template: &ProjectTemplate, filter: Filter, search: &str) -> bool {
    let search = search.to_lowercase();
    filter.admits(template.category) && (search.is_empty() || template.title.to_lowercase().contains(&search) || template.description.to_lowercase().contains(&search))
}

pub fn visible(s: &State) -> Vec<usize> {
    let search = &s.manager.template_search.text;
    (0..s.manager.templates.len()).filter(|&i| admitted(&s.manager.templates[i], s.manager.template_filter, &search)).collect()
}

fn persist(s: &State) {
    let mut settings = ManagerSettings::load();
    settings.settings.values.template_filter = s.manager.template_filter.choice();
    settings.settings.values.template_browsed_path = s.manager.template_browsed.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    settings.save();
}

pub fn load(s: &mut State) {
    let settings = ManagerSettings::load();
    let values = &settings.settings.values;
    s.manager.fab_choice = super::new::fab_index(&values.kelvin_new_project_fab);
    let browsed = PathBuf::from(&values.template_browsed_path);
    s.manager.template_browsed = (!values.template_browsed_path.is_empty() && browsed.is_dir()).then_some(browsed);
    s.manager.template_filter = Filter::from_choice(values.template_filter);
    if s.manager.template_browsed.is_none() && s.manager.template_filter == Filter::Browsed {
        s.manager.template_filter = Filter::All;
    }
    s.manager.template_recent = values.template_recent_templates.iter().map(PathBuf::from).collect();
    let last = PathBuf::from(&values.template_last_used);
    reload(s, (!last.as_os_str().is_empty()).then_some(last));
}

pub fn reload(s: &mut State, keep: Option<PathBuf>) {
    let kept = keep.or_else(|| s.manager.template.and_then(|i| s.manager.templates.get(i)).map(|t| t.base_path.clone()));
    s.manager.templates = s.manager.template_folders.templates(s.manager.template_browsed.as_deref());
    let at = kept.and_then(|path| s.manager.templates.iter().position(|t| t.base_path == path));
    s.manager.template = at.or_else(|| s.manager.templates.iter().position(|t| t.title == "default"));
    refilter(s);
}

pub fn refilter(s: &mut State) {
    let shown = visible(s);
    if !s.manager.template.is_some_and(|i| shown.contains(&i)) {
        s.manager.template = shown.first().copied();
    }
    s.manager.form_error = None;
}

pub fn recent(s: &State) -> Vec<usize> {
    s.manager.template_recent.iter().filter_map(|path| s.manager.templates.iter().position(|t| t.base_path == *path)).collect()
}

pub fn remember(s: &mut State, template_dir: &Path) {
    let recent = &mut s.manager.template_recent;
    recent.retain(|p| p != template_dir);
    recent.insert(0, template_dir.to_path_buf());
    recent.truncate(5);
}

pub fn set_filter(s: &mut State, filter: Filter) {
    s.manager.template_filter = filter;
    refilter(s);
    persist(s);
}

pub fn browse_to(s: &mut State, folder: &Path) {
    s.manager.template_browsed = Some(folder.to_path_buf());
    if !matches!(s.manager.template_filter, Filter::All | Filter::Browsed) {
        s.manager.template_filter = Filter::Browsed;
    }
    reload(s, None);
    persist(s);
}

pub fn clear_browsed(s: &mut State) {
    if s.manager.template_browsed.take().is_none() {
        return;
    }
    if s.manager.template_filter == Filter::Browsed {
        s.manager.template_filter = Filter::All;
    }
    reload(s, None);
    persist(s);
}

fn choose(s: &mut State, i: usize) {
    s.manager.template = Some(i);
    s.manager.form_error = None;
}

fn template_row(s: &State, i: usize, key: String, c: &Colors) -> El {
    let t = &s.manager.templates[i];
    let on = s.manager.template == Some(i);
    row().key(key)
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if on { c.active } else { rune::Color::TRANSPARENT })
        .cursor(Cursor::Pointer)
        .press(c.pressed)
        .role("option")
        .label(&t.title)
        .help(t.base_path.display().to_string())
        .on_press(move |s: &mut State| choose(s, i))
        .on_double_press(move |s: &mut State| {
            choose(s, i);
            super::new::create(s, false);
        })
        .child(icon(&glyphs::FOLDER, 14.0).color(if on { c.ink } else { c.ink_muted }))
        .child(Cut::Middle.text(&t.title).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink).shrink())
}

fn search_box(s: &State, c: &Colors) -> El {
    let input = text_input(&s.manager.template_search, ty::LABEL).color(c.ink)
        .key("template-search")
        .label("Search templates")
        .single_line()
        .grow(1.0)
        .placeholder("Search templates", c.ink_muted)
        .caret(c.accent, c.text_selection)
        .on_edit(|s: &mut State| &mut s.manager.template_search)
        .on_input_change(|s: &mut State, _| refilter(s));
    row().px(space::ROW_PAD).pt(8.0).child(well(c).grow(1.0).child(input))
}

fn filter_control(s: &State) -> El {
    let k = kit(&s.theme.c);
    let control = SegmentedControl::new(&FILTERS, Some(s.manager.template_filter as usize))
        .label("Template source")
        .width(Some(LIST_W - 2.0 * space::ROW_PAD))
        .on_pick(|s: &mut State, i, _| set_filter(s, Filter::from_choice(i as i32)))
        .build(&k)
        .key("template-filter");
    row().px(space::ROW_PAD).py(6.0).child(control)
}

fn recent_group(s: &State, c: &Colors) -> Option<El> {
    let shown = recent(s);
    if shown.is_empty() || !s.manager.template_search.text.is_empty() {
        return None;
    }
    let rows = shown.into_iter().enumerate().map(|(at, i)| template_row(s, i, format!("template-recent-{at}"), c));
    Some(col().key("template-recent").child(group_label(c, "Recent")).children(rows).child(group_label(c, "All templates")))
}

fn list(s: &State, c: &Colors) -> El {
    let shown = visible(s);
    if shown.is_empty() {
        let search = s.manager.template_search.text.trim();
        let words = if s.manager.templates.is_empty() {
            "No templates were found. Choose a templates folder under Other folder.".to_owned()
        } else if !search.is_empty() {
            format!("No template matches \u{201c}{search}\u{201d}.")
        } else {
            "No template comes from this source. Try All.".to_owned()
        };
        let clear = (!search.is_empty()).then(|| {
            button("template-clear-search", "Clear search", false, &s.theme.kit).on_press(|s: &mut State| {
                s.manager.template_search = TextEdit::new("");
                refilter(s);
            })
        });
        return col().px(space::ROW_PAD).py(8.0).gap(8.0).items_start().child(text(words).font(ty::LABEL).color(c.ink_muted).wrap()).children(clear);
    }
    let count = shown.len();
    let rows = col().key("templates").growth(GrowthSpec::default()).virtual_rows(
        count,
        space::ROW_H,
        |_: &State, i| format!("template-{i}").into(),
        move |s: &State, i| template_row(s, visible(s)[i], format!("template-{i}"), &s.theme.c),
    );
    glide(List::Templates, hovered(s, List::Templates), space::ROW_H, count, [rows], c)
}

fn other_folder(s: &State, c: &Colors) -> El {
    let (label, full, set) = match &s.manager.template_browsed {
        Some(path) => (shown(path), path.display().to_string(), true),
        None => ("No other folder".to_owned(), "No other folder".to_owned(), false),
    };
    let browse = button("template-browse", "Browse\u{2026}", false, &s.theme.kit).on_press(|s: &mut State| super::ask_template_folder(s));
    let clear = button("template-clear", "Clear", false, &s.theme.kit).opacity(if set { 1.0 } else { 0.4 }).on_press(|s: &mut State| clear_browsed(s));
    col().key("template-other")
        .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .child(group_label(c, "Other folder"))
        .child(row().px(space::ROW_PAD).child(cut(text(label).font(ty::MICRO).color(c.ink_muted), &full, Cut::Middle).shrink().min_w(0.0)))
        .child(row().px(space::ROW_PAD).py(6.0).gap(8.0).child(browse).child(clear))
}

pub fn column(s: &State) -> El {
    let c = &s.theme.c;
    let scrolling = col().key("template-scroll").grow(1.0).min_h(0.0).padding(4.0).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(24.0).children(recent_group(s, c)).child(list(s, c));
    col().key("template-list")
        .w(LIST_W)
        .h_full()
        .border_sides([0.0, 0.5, 0.0, 0.0], c.rule)
        .role("listbox")
        .label("Templates")
        .child(search_box(s, c))
        .child(filter_control(s))
        .child(scrolling)
        .child(other_folder(s, c))
}
