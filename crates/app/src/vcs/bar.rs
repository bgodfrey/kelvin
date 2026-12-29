use rune::{Cursor, El, Icon, col, icon, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Kit};
use serde_json::json;

use super::panel::{PAD, note_line, outcome, rule};
use super::{CHECKING, Info, Section};
use crate::shell::chrome::{Cut, icon_button};
use crate::shell::dock::files;
use crate::shell::{State, icons};
use crate::theme::{Colors, kit, motion, radius, space, step, text as ty};

const SAVE_FIRST: &str = "Save or undo the edits first: this rewrites the project files.";

fn branch(s: &State, info: &Info, c: &Colors) -> El {
    let open = s.vcs.open && s.vcs.section == Section::Branches;
    row().key("vcs-branches")
        .h(space::ROW_H)
        .px(step::S1H)
        .gap(step::S1H)
        .items_center()
        .min_w(0.0)
        .shrink()
        .radius(radius::ROW)
        .fill(if open { c.active } else { rune::Color::TRANSPARENT })
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .role("button")
        .label(format!("Branch {}", info.branch))
        .help(format!("{}: switch or create a branch", info.branch))
        .on_press(move |s: &mut State| s.vcs_open_section(if open { Section::Changes } else { Section::Branches }))
        .child(icon(&icons::BRANCH, 16.0).color(c.ink_muted))
        .child(Cut::Middle.text(info.branch.clone()).font(ty::BODY_STRONG).color(c.ink))
}

fn sync(s: &State, info: &Info, k: &Kit, c: &Colors) -> Vec<El> {
    let small = s.vcs.open && files::offered(s);
    if !info.has_remote && !s.vcs.open {
        return vec![Button::new("Set remote").variant(ButtonVariant::Ghost).help("Set the address that push and pull use").on_press(|s: &mut State| s.vcs_open_section(Section::Remote)).build(k).key("files-set-remote")];
    }
    let idle = s.vcs.busy.is_none();
    let dirty = s.doc.dirty;
    let push_label = if info.upstream.is_empty() { "Push".to_owned() } else { format!("Push {} to {}", info.branch, info.upstream) };
    let pull_label = if info.upstream.is_empty() { "Pull".to_owned() } else { format!("Pull from {}", info.upstream) };
    let control = |key: &'static str, name: &'static str, glyph: &'static Icon, help: String, on: bool, run: fn(&mut State)| {
        if small {
            icon_button(c, key.into(), glyph, space::ROW_H, false).label(name).help(help).disabled(!on).opacity(if on { 1.0 } else { 0.4 }).on_press(run)
        } else {
            Button::new(name).icon(glyph).variant(ButtonVariant::Ghost).disabled(!on).help(help).on_press(run).build(k).key(key)
        }
    };
    vec![
        control("vcs-pull", "Pull", &icons::PULL, if dirty { SAVE_FIRST.to_owned() } else { pull_label }, idle && info.has_remote && !dirty, |s| s.vcs_run("vcs.pull", json!({}), "Pulling")),
        control("vcs-push", "Push", &icons::PUSH, push_label, idle && info.has_remote && info.has_local_commits, |s| s.vcs_run("vcs.push", json!({}), "Pushing")),
    ]
}

pub(super) fn row_of(s: &State, info: &Info, k: &Kit, c: &Colors) -> El {
    row().h(space::CONTROL).items_center().child(branch(s, info, c)).child(spacer()).children(sync(s, info, k, c))
}

pub(super) fn back(s: &State) -> El {
    icon_button(&s.theme.c, "vcs-back".into(), &icons::BACK, space::ROW_H, false).label("Back to files").help("Back to files").on_press(|s: &mut State| files::choose(s, true))
}

pub fn above_tree(s: &State) -> Option<El> {
    let c = &s.theme.c;
    let k = kit(c);
    let line = row().h(space::CONTROL).items_center();
    let bar = match (&s.vcs.info, &s.vcs.load_error) {
        (_, Some(_)) => line.child(note_line("Git did not answer", c)).child(spacer()).child(Button::new("Details").variant(ButtonVariant::Ghost).on_press(|s: &mut State| s.vcs_open_section(Section::Changes)).build(&k).key("vcs-error-details")),
        (None, None) => line,
        (Some(info), None) if info.git_off || info.integration_disabled => return None,
        (Some(info), None) if !info.repository => line.child(
            Button::new("Add project to version control")
                .icon(&icons::BRANCH)
                .variant(ButtonVariant::Ghost)
                .disabled(s.vcs.busy.is_some())
                .help("Create a Git repository in the project folder")
                .on_press(|s: &mut State| s.vcs_run("vcs.init", json!({}), "Adding the project to version control"))
                .build(&k)
                .key("vcs-init"),
        ),
        (Some(info), None) => row_of(s, info, &k, c),
    };
    let said = if s.vcs.busy.as_deref() == Some(CHECKING) { None } else { outcome(s, &k, c) };
    Some(col().key("files-git").child(rule(c)).child(col().px(PAD - 6.0).child(bar)).children(said).child(rule(c)))
}

pub fn below_tree(s: &State) -> Option<El> {
    let c = &s.theme.c;
    let count = s.vcs.info.as_ref().filter(|info| info.repository)?.changes.len();
    let line = match count {
        0 => return None,
        1 => "1 changed file".to_owned(),
        n => format!("{n} changed files"),
    };
    let commit = Button::new("Commit")
        .variant(ButtonVariant::Neutral)
        .disabled(s.vcs.busy.as_deref().is_some_and(|busy| busy != CHECKING))
        .help("Choose the files and write the message")
        .on_press(|s: &mut State| {
            s.vcs_open_section(Section::Changes);
            s.vcs_refresh();
        })
        .build(&kit(c))
        .key("files-commit");
    Some(
        row().key("files-changes")
            .h(space::HEADER_H)
            .pl(PAD)
            .pr(step::S2)
            .items_center()
            .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
            .child(text(line).font(ty::LABEL).color(c.ink_muted))
            .child(spacer())
            .child(commit),
    )
}
