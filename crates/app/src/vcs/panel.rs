// Port of KiCad 10.0.8 common/dialogs/git/dialog_git_commit.cpp, dialog_git_switch.cpp and dialog_git_repository.cpp and
// kicad/local_history_pane.cpp: their fields, labels and checks, laid out as Kelvin's version control panel.

use rune::{Cursor, El, TextEdit, GrowthSpec, col, el, row, spacer, text};
use kelvin_engine::vcs::UPDATE_INTERVAL_MAX;
use rune_kit::{Button, ButtonVariant, Checkbox, Kit, SegmentedControl, Switch, TextArea, TextInput};
use serde_json::json;

use super::{bar, Branch, Change, Info, Offer, RepositoryForm, Section, Snapshot, Vcs};
use crate::theme::kit;
use crate::shell::dock::files;
use crate::shell::chrome::{Cut, group_label, icon_button, panel};
use crate::shell::{State, icons};
use crate::theme::{Colors, motion, radius, space, step, text as ty};

const VISIBLE_CHANGES: f32 = 8.0;
const VISIBLE_SNAPSHOTS: f32 = 5.0;
const VISIBLE_BRANCHES: f32 = 6.0;
pub(super) const PAD: f32 = 12.0;

const SAVE_FIRST: &str = "Save or undo the edits first: this rewrites the project files.";

pub(super) fn note_line(title: &str, c: &Colors) -> El {
    text(title).font(ty::LABEL_STRONG).color(c.ink)
}

fn quiet(line: impl Into<String>, c: &Colors) -> El {
    text(line.into()).font(ty::LABEL).color(c.ink_muted).wrap()
}

fn titled(s: &State, line: El) -> El {
    let c = &s.theme.c;
    let (lead, trail) = if files::offered(s) { (Some(bar::back(s)), None) } else { (None, Some(hide_button(c))) };
    row().h(space::CONTROL).gap(4.0).items_center().children(lead).child(col().grow(1.0).min_w(0.0).child(line)).children(trail)
}

fn hide_button(c: &Colors) -> El {
    icon_button(c, "vcs-hide".into(), &icons::PANEL_HIDE, space::ROW_H, false).help("Hide version control").on_press(|s: &mut State| s.vcs.open = false)
}

fn note(s: &State, title: &str, line: impl Into<String>, c: &Colors) -> El {
    let start = if files::offered(s) { PAD - 6.0 } else { PAD };
    col().pb(8.0)
        .child(col().pl(start).pr(PAD - 6.0).child(titled(s, note_line(title, c))))
        .child(col().px(PAD).child(quiet(line, c)))
}

fn section_label(c: &Colors, title: &str) -> El {
    col().px(PAD - space::ROW_PAD).child(group_label(c, title))
}

fn field_label(label: &str, c: &Colors) -> El {
    text(label).font(ty::LABEL).color(c.ink_muted)
}

pub(super) fn rule(c: &Colors) -> El {
    el().h(0.5).w_full().fill(c.rule)
}

pub fn branch(s: &State) -> Option<&str> {
    s.vcs.info.as_ref().filter(|info| info.repository).map(|info| info.branch.as_str())
}

fn sync_line(info: &Info, c: &Colors) -> El {
    let line = match (info.has_remote, info.upstream.is_empty(), info.has_local_commits) {
        (false, _, _) => "No default remote".to_owned(),
        (true, true, _) => format!("No upstream branch for {}", info.branch),
        (true, false, true) => format!("Tracks {} \u{b7} local commits to push", info.upstream),
        (true, false, false) => format!("Tracks {}", info.upstream),
    };
    quiet(line, c)
}

fn section_link(key: &'static str, label: &'static str, help: &'static str, section: Section, open: bool, c: &Colors) -> El {
    el().key(key)
        .px(6.0)
        .radius(radius::ROW)
        .fill(if open { c.active } else { rune::Color::TRANSPARENT })
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .help(help)
        .on_press(move |s: &mut State| if s.vcs.section == section { s.vcs.section = Section::Changes } else { s.vcs_open_section(section) })
        .child(text(label).font(ty::LABEL_STRONG).color(if open { c.ink } else { c.accent }))
}

fn compare_link(s: &State, c: &Colors) -> El {
    el().key("vcs-compare")
        .px(6.0)
        .radius(radius::ROW)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .help("See what changed in the board or schematic since a commit, and pin review notes")
        .on_press(|s: &mut State| s.compare_open(None, None))
        .child(text(if files::offered(s) { "Review" } else { "Review changes" }).font(ty::LABEL_STRONG).color(c.accent))
}

fn header(s: &State, info: &Info, k: &Kit, c: &Colors) -> El {
    col().px(PAD - 6.0)
        .pt(4.0)
        .pb(8.0)
        .gap(2.0)
        .child(titled(s, bar::row_of(s, info, k, c)))
        .child(row().px(6.0).child(col().grow(1.0).min_w(0.0).child(sync_line(info, c))))
        .child(
            row().px(0.0)
                .gap(4.0)
                .child(section_link("vcs-remote-open", if info.has_remote { "Remote" } else { "Set remote" }, "Set or change the default remote address and sign-in", Section::Remote, s.vcs.section == Section::Remote, c))
                .child(section_link("vcs-prefs-open", "Preferences", "Git tracking, update interval and commit author", Section::Preferences, s.vcs.section == Section::Preferences, c))
                .child(spacer())
                .child(compare_link(s, c)),
        )
}

pub(super) fn outcome(s: &State, k: &Kit, c: &Colors) -> Option<El> {
    if let Some(busy) = &s.vcs.busy {
        return Some(col().px(PAD).pb(8.0).child(quiet(format!("{busy}\u{2026}"), c)));
    }
    let o = s.vcs.outcome.as_ref()?;
    let color = match (o.ok, &o.offer) {
        (true, _) => c.ink_muted,
        (false, Some(_)) => c.warning,
        (false, None) => c.error,
    };
    let offer = o.offer.as_ref().map(|offer| {
        let act = match offer {
            Offer::Pull => Button::new("Pull first").variant(ButtonVariant::Submit).on_press(|s: &mut State| s.vcs_run("vcs.pull", json!({}), "Pulling")).build(k).key("vcs-pull-first"),
            Offer::Choose(clashes) => {
                let clashes = clashes.clone();
                Button::new("Choose").variant(ButtonVariant::Submit).on_press(move |s: &mut State| s.clash_open(clashes.clone())).build(k).key("vcs-choose")
            }
            Offer::Replace(tip) => {
                let tip = tip.clone();
                Button::new("Force push")
                    .variant(ButtonVariant::Danger)
                    .on_press(move |s: &mut State| s.vcs_run("vcs.push", json!({ "replace": tip }), "Force pushing"))
                    .build(k)
                    .key("vcs-force-push")
            }
        };
        row().gap(8.0)
            .child(spacer())
            .child(Button::new("Cancel").variant(ButtonVariant::Neutral).on_press(|s: &mut State| s.vcs.outcome = None).build(k).key("vcs-push-cancel"))
            .child(act)
    });
    let dismiss = o.offer.is_none().then(|| icon_button(c, "vcs-dismiss".into(), &rune_kit::glyphs::CLOSE, space::ROW_H, false).label("Dismiss").help("Dismiss").on_press(|s: &mut State| s.vcs.outcome = None));
    Some(col().px(PAD).pb(8.0).gap(8.0).child(row().gap(8.0).items_center().child(col().grow(1.0).min_w(0.0).child(text(o.text.clone()).font(ty::LABEL).color(color).wrap())).children(dismiss)).children(o.details.as_deref().map(|raw| crate::shell::explain::details(raw, c))).children(offer))
}

fn change_row(v: &Vcs, change: &Change, index: usize, k: &Kit, c: &Colors) -> El {
    let path = change.path.clone();
    let checked = v.checked(change);
    row().key(format!("vcs-change-{index}"))
        .h(space::ROW_H)
        .px(PAD)
        .items_center()
        .cursor(Cursor::Pointer)
        .on_press({
            let path = path.clone();
            move |s: &mut State| if s.vcs.busy.is_none() { s.vcs.toggled.insert(path.clone(), !checked); }
        })
        .child(
            Checkbox::new(checked)
                .label(change.path.clone())
                .hide_label()
                .disabled(v.busy.is_some())
                .on_toggle(move |s: &mut State| {
                    s.vcs.toggled.insert(path.clone(), !checked);
                })
                .build(k),
        )
        .child(el().grow(1.0).min_w(0.0).child(Cut::Middle.text(change.path.clone()).font(ty::LABEL).color(c.ink)))
        .child(text(change.status).font(ty::LABEL).color(c.ink_muted).ml(8.0))
}

fn select_all(v: &Vcs, changes: &[Change], k: &Kit) -> El {
    let checked = changes.iter().filter(|change| v.checked(change)).count();
    let all = checked == changes.len();
    let mixed = checked > 0 && !all;
    let paths: Vec<String> = changes.iter().map(|change| change.path.clone()).collect();
    let mut select = Checkbox::new(all)
        .indeterminate(mixed)
        .label("Select all")
        .hide_label()
        .disabled(v.busy.is_some())
        .on_toggle(move |s: &mut State| s.vcs.toggled = paths.iter().map(|p| (p.clone(), !all)).collect());
    if mixed {
        select = select.icon(&icons::MIXED);
    }
    select.build(k)
}

fn changes(s: &State, info: &Info, k: &Kit, c: &Colors) -> El {
    let v = &s.vcs;
    let count = info.changes.len();
    let selected = v.selected().len();
    let title = match (v.amend, selected) {
        (true, _) => "Files of the last commit and changes".to_owned(),
        (false, 0) => "Changes".to_owned(),
        (false, n) => format!("Changes \u{b7} {n} selected"),
    };
    let head = row().h(space::ROW_H).px(PAD).items_center().children((count > 0).then(|| select_all(v, &info.changes, k))).child(text(title).font(ty::MICRO).color(c.ink_muted));
    let list = if count == 0 {
        col().px(PAD).pb(8.0).child(quiet(format!("No changes. The project files match {}.", info.branch), c))
    } else {
        let rows = col().key("vcs-changes").growth(GrowthSpec::default()).virtual_rows(
            count,
            space::ROW_H,
            |s: &State, i| s.vcs.info.as_ref().map_or_else(String::new, |info| info.changes[i].path.clone()).into(),
            |s: &State, i| {
                let info = s.vcs.info.as_ref().expect("a listed change has its info");
                change_row(&s.vcs, &info.changes[i], i, &kit(&s.theme.c), &s.theme.c)
            },
        );
        crate::shell::chrome::scrolled(rows.max_h(space::ROW_H * (count as f32).min(VISIBLE_CHANGES)))
    };
    let published = v.amend && info.head_published();
    let label = match v.amend {
        true if published => "Amend anyway",
        true => "Amend last commit",
        false => "Commit",
    };
    let block = v.commit_block();
    let commit = Button::new(label)
        .variant(ButtonVariant::Submit)
        .disabled(block.is_some() || v.busy.is_some())
        .help(block.unwrap_or("Commit changes to the local repository"))
        .on_press(|s: &mut State| s.vcs_commit())
        .build(k)
        .key("vcs-commit");
    let and_push = (!v.amend).then(|| {
        Button::new("Commit and push")
            .variant(ButtonVariant::Neutral)
            .disabled(block.is_some() || !info.has_remote || v.busy.is_some())
            .help(if info.has_remote { block.unwrap_or("Commit the selected files, then push the branch to the remote") } else { "Set a remote first" })
            .on_press(|s: &mut State| s.vcs_commit_and_push())
            .build(k)
            .key("vcs-commit-push")
    });
    let message = TextArea::new(&v.message)
        .label("Commit message")
        .placeholder("What changed, and why")
        .rows(3)
        .width(None)
        .disabled(v.busy.is_some())
        .on_edit(|s: &mut State| &mut s.vcs.message)
        .on_submit(|s: &mut State, _| s.vcs_commit())
        .build(k)
        .key("vcs-message");
    let author = TextInput::new(&v.author)
        .label("Author")
        .width(None)
        .disabled(v.busy.is_some())
        .on_edit(|s: &mut State| &mut s.vcs.author)
        .build(k)
        .key("vcs-author");
    let amend = Checkbox::new(v.amend)
        .label("Amend last commit")
        .disabled(!info.has_head || v.busy.is_some())
        .on_toggle(|s: &mut State| {
            let amend = !s.vcs.amend;
            s.vcs_set_amend(amend);
        })
        .build(k)
        .key("vcs-amend")
        .help("Rewrite the most recent commit on the current branch");
    let warning = published.then(|| {
        text(format!(
            "The last commit has already been pushed to {}. Amending rewrites public history. Anyone who pulled this commit will need to reset their copy.",
            info.upstream
        ))
        .font(ty::LABEL)
        .color(c.warning)
        .wrap()
    });
    let unsaved = s.doc.dirty.then(|| {
        row().gap(8.0)
            .items_center()
            .child(col().grow(1.0).min_w(0.0).child(quiet("The open design has edits that no save wrote. The commit takes the files as saved.", c)))
            .child(Button::new("Save").variant(ButtonVariant::Neutral).on_press(|s: &mut State| s.run(crate::shell::keymap::Action::Save)).build(k).key("vcs-save"))
    });
    col().child(head)
        .child(list)
        .child(
            col().px(PAD)
                .pt(8.0)
                .pb(PAD)
                .gap(8.0)
                .child(col().gap(4.0).child(field_label("Commit message", c)).child(message))
                .child(col().gap(4.0).child(field_label("Author", c)).child(author))
                .child(amend)
                .children(warning)
                .children(unsaved)
                .child(row().gap(step::S2).child(spacer()).children(and_push).child(commit)),
        )
}

fn snapshot_row(s: &State, snapshot: &Snapshot, index: usize, c: &Colors) -> El {
    let hash = snapshot.hash.clone();
    let count = if snapshot.files == 0 { "-".to_owned() } else { snapshot.files.to_string() };
    let selected = s.vcs.selected_snapshot.as_deref() == Some(snapshot.hash.as_str());
    let r = row().key(format!("vcs-snapshot-{index}"))
        .h(space::CONTROL)
        .mx(4.0)
        .px(PAD - 4.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .on_press({
            let hash = hash.clone();
            move |s: &mut State| s.vcs.selected_snapshot = Some(hash.clone())
        })
        .on_double_press(move |s: &mut State| {
            s.vcs.selected_snapshot = Some(hash.clone());
            if !s.doc.dirty && s.vcs.busy.is_none() {
                s.vcs_run("vcs.history_restore", json!({ "hash": hash }), "Restoring the snapshot");
            }
        })
        .child(
            col().grow(1.0)
                .min_w(0.0)
                .child(text(snapshot.title.clone()).font(ty::LABEL).color(if snapshot.title.starts_with("Autosave") { c.ink_muted } else { c.ink }).truncate().help_when_truncated(snapshot.title.clone()))
                .child(text(snapshot.when.clone()).font(ty::FIGURE).color(c.ink_muted)),
        )
        .child(text(count).font(ty::FIGURE).color(c.ink_muted));
    if selected { r.fill(c.accent_wash) } else { r }
}

fn history(s: &State, info: &Info, k: &Kit, c: &Colors) -> El {
    let body = if info.snapshots.is_empty() {
        col().px(PAD).pb(PAD).child(quiet("No snapshots yet. Kelvin takes one each time the project is saved.", c))
    } else {
        let rows = col().children(info.snapshots.iter().enumerate().map(|(i, snapshot)| snapshot_row(s, snapshot, i, c)));
        let tall = info.snapshots.len() as f32 > VISIBLE_SNAPSHOTS;
        let list = if tall { crate::shell::chrome::scrolled(rows.max_h(space::CONTROL * VISIBLE_SNAPSHOTS)) } else { rows };
        let selected = s.vcs.selected_snapshot();
        let details = crate::shell::chrome::scrolled(col().key("vcs-snapshot-details")
            .px(8.0)
            .py(6.0)
            .min_h(space::CONTROL * 2.0)
            .max_h(space::CONTROL * 3.0)
            .radius(radius::ROW)
            .fill(c.well)
            .border(0.5, c.edge)
            )
            .child(text(selected.map_or_else(String::new, Snapshot::details)).font(ty::FIGURE).color(c.ink).wrap());
        let hash = selected.map(|snapshot| snapshot.hash.clone());
        let restore = Button::new("Restore")
            .variant(ButtonVariant::Neutral)
            .disabled(hash.is_none() || s.vcs.busy.is_some() || s.doc.dirty)
            .help(if s.doc.dirty { SAVE_FIRST } else { "Restore project files from the selected snapshot" })
            .on_press(move |s: &mut State| {
                if let Some(hash) = hash.clone() {
                    s.vcs_run("vcs.history_restore", json!({ "hash": hash }), "Restoring the snapshot");
                }
            })
            .build(k)
            .key("vcs-restore");
        col().pb(4.0)
            .child(row().px(PAD).h(space::ROW_H).items_center().child(text("Time and action").font(ty::MICRO).color(c.ink_muted)).child(spacer()).child(text("Count").font(ty::MICRO).color(c.ink_muted)))
            .child(list)
            .child(col().px(PAD).pt(8.0).gap(8.0).child(details).child(row().child(spacer()).child(restore)))
    };
    col().child(section_label(c, "Local history")).child(body)
}

fn branch_row(s: &State, info: &Info, branch: &Branch, index: usize, c: &Colors) -> El {
    let busy = s.vcs.busy.is_some();
    let current = branch.name == info.branch;
    let tag = match (current, branch.remote) {
        (true, _) => Some("Current"),
        (false, true) => Some("Remote"),
        (false, false) => None,
    };
    let detail = if branch.line.is_empty() { branch.when.clone() } else { format!("{} \u{b7} {}", branch.line, branch.when) };
    let mut r = row().key(format!("vcs-branch-{index}"))
        .h(space::CONTROL)
        .mx(4.0)
        .px(PAD - 4.0)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .child(
            col().grow(1.0)
                .min_w(0.0)
                .child(text(branch.name.clone()).font(if current { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink).truncate().help_when_truncated(branch.name.clone()))
                .child(text(detail.clone()).font(ty::LABEL).color(c.ink_muted).truncate().help_when_truncated(detail)),
        )
        .children(tag.map(|tag| text(tag).font(ty::LABEL).color(c.ink_muted)));
    let name = branch.name.clone();
    r = r.hover(c.hover).press(c.pressed).cursor(Cursor::Pointer).help(if current { "The current branch".to_owned() } else { format!("Select {}. Double-click to switch to it.", branch.name) });
    if !busy {
        let switch_to = name.clone();
        r = r.on_press(move |s: &mut State| s.vcs.new_branch = TextEdit::new(name.clone())).on_double_press(move |s: &mut State| {
            s.vcs.new_branch = TextEdit::new(switch_to.clone());
            if !current && !s.doc.dirty {
                s.vcs_switch(switch_to.clone());
            }
        });
    }
    if s.vcs.new_branch.text.trim() == branch.name {
        r = r.fill(c.accent_wash);
    }
    r
}

fn save_first(k: &Kit, c: &Colors) -> El {
    row().key("vcs-save-first")
        .px(PAD)
        .pb(8.0)
        .gap(8.0)
        .items_center()
        .child(col().grow(1.0).min_w(0.0).child(quiet("The open design has edits that no save wrote. Switching branches rewrites the project files, so save first.", c)))
        .child(Button::new("Save").variant(ButtonVariant::Neutral).on_press(|s: &mut State| s.run(crate::shell::keymap::Action::Save)).build(k).key("vcs-branch-save"))
}

pub(super) fn name_problem(name: &str, info: &Info) -> Option<&'static str> {
    let refused = |ch: char| ch.is_whitespace() || ch.is_control() || "~^:?*[\\".contains(ch);
    let part_refused = |part: &str| part.is_empty() || part.starts_with('.') || part.ends_with(".lock");
    if info.all_branches.iter().any(|branch| branch.name == name) {
        Some("This project already has a branch with this name.")
    } else if name == "HEAD" {
        Some("Git keeps the name HEAD for itself.")
    } else if name.contains(refused) || name.contains("..") || name.contains("@{") || name.starts_with('-') || name.ends_with('.') || name.split('/').any(part_refused) {
        Some("Use letters, numbers, dots, dashes and slashes, without spaces.")
    } else {
        None
    }
}

fn new_branch(s: &State, typed: &TextEdit, info: &Info, k: &Kit, c: &Colors) -> El {
    let busy = s.vcs.busy.is_some();
    let name = typed.text.trim();
    let problem = name_problem(name, info).filter(|_| !name.is_empty());
    let field = TextInput::new(typed)
        .label("Name of the new branch")
        .width(None)
        .disabled(busy)
        .on_edit(|s: &mut State| s.vcs.naming.as_mut().expect("the form is open"))
        .on_submit(|s: &mut State, _| s.vcs_create_branch())
        .build(k)
        .key("vcs-new-branch-name")
        .autofocus();
    let create = Button::new("Create branch")
        .variant(ButtonVariant::Submit)
        .disabled(name.is_empty() || problem.is_some() || s.doc.dirty || busy)
        .help(if s.doc.dirty { SAVE_FIRST } else { "Create this branch and switch to it" })
        .on_press(|s: &mut State| s.vcs_create_branch())
        .build(k)
        .key("vcs-new-branch-create");
    let cancel = Button::new("Cancel").variant(ButtonVariant::Neutral).on_press(|s: &mut State| s.vcs.naming = None).build(k).key("vcs-new-branch-cancel");
    let line = match problem {
        Some(problem) => text(problem).font(ty::LABEL).color(c.error).wrap(),
        None => quiet(format!("Starts from the last commit of {}.", info.branch), c),
    };
    col().key("vcs-new-branch")
        .px(PAD)
        .pb(PAD)
        .gap(step::S2)
        .child(labelled("Name of the new branch", field, c))
        .child(line)
        .child(row().gap(step::S2).child(spacer()).child(cancel).child(create))
}

fn branches(s: &State, info: &Info, k: &Kit, c: &Colors) -> El {
    let v = &s.vcs;
    let dirty = s.doc.dirty;
    let chosen = v.new_branch.text.trim().to_owned();
    let known = info.all_branches.iter().any(|branch| branch.name == chosen);
    let switch = Button::new("Switch")
        .variant(ButtonVariant::Neutral)
        .disabled(!known || chosen == info.branch || dirty || v.busy.is_some())
        .help(if dirty { SAVE_FIRST } else { "Switch to the selected branch" })
        .on_press(move |s: &mut State| s.vcs_switch(chosen.clone()))
        .build(k)
        .key("vcs-branch-switch");
    let start = v.naming.is_none().then(|| {
        Button::new("New branch").icon(&icons::ADD).variant(ButtonVariant::Ghost).disabled(v.busy.is_some()).on_press(|s: &mut State| s.vcs.naming = Some(TextEdit::new(""))).build(k).key("vcs-new-branch-open")
    });
    let list = col().children(info.all_branches.iter().enumerate().map(|(i, branch)| branch_row(s, info, branch, i, c)));
    let tall = info.all_branches.len() as f32 > VISIBLE_BRANCHES;
    col().child(row().h(space::CONTROL).items_center().child(section_label(c, "Branches")).child(spacer()).children(start))
        .children(dirty.then(|| save_first(k, c)))
        .children(v.naming.as_ref().map(|typed| new_branch(s, typed, info, k, c)))
        .child(if tall { crate::shell::chrome::scrolled(list.max_h(space::CONTROL * VISIBLE_BRANCHES)) } else { list })
        .child(row().px(PAD).pt(step::S2).pb(PAD).child(spacer()).child(switch))
}

const CONNECTIONS: [&str; 3] = ["HTTPS", "SSH", "Local"];
const REPOSITORY_SIGN_INS: [&str; 3] = ["Password", "SSH", "Local"];

fn labelled(label: &str, input: El, c: &Colors) -> El {
    col().gap(4.0).child(field_label(label, c)).child(input)
}

fn remote(s: &State, info: &Info, k: &Kit, c: &Colors) -> El {
    let v = &s.vcs;
    let busy = v.busy.is_some();
    let kind = v.remote_connection();
    let typed = v.remote_url.text.trim();
    let url = TextInput::new(&v.remote_url)
        .label("Remote address")
        .placeholder("https://, ssh:// or a folder path")
        .width(None)
        .disabled(busy)
        .on_edit(|s: &mut State| &mut s.vcs.remote_url)
        .on_submit(|s: &mut State, _| s.vcs_set_remote())
        .build(k)
        .key("vcs-remote-url");
    let connection = SegmentedControl::new(&CONNECTIONS, Some(kind))
        .label("Connection")
        .width(None)
        .on_pick(|s: &mut State, i, _| {
            s.vcs.remote_kind = Some(i);
            s.vcs_check_key();
        })
        .build(k)
        .key("vcs-remote-kind");
    let same_address = typed == kelvin_engine::vcs::address_without_user(&info.remote_url);
    let user_matches = v.remote_user.text.trim() == info.remote_user;
    let user = TextInput::new(&v.remote_user)
        .label("User name")
        .placeholder(if kind == 1 { "git" } else { "Needed for a password or token" })
        .width(None)
        .disabled(busy)
        .on_edit(|s: &mut State| &mut s.vcs.remote_user)
        .on_submit(|s: &mut State, _| s.vcs_set_remote())
        .build(k)
        .key("vcs-remote-user");
    let saved_password = info.has_password && same_address && user_matches;
    let password = TextInput::new(&v.remote_password)
        .label("Password or token")
        .placeholder(if saved_password { "Saved in the system credential store" } else { "Not saved yet" })
        .secure()
        .width(None)
        .disabled(busy)
        .on_edit(|s: &mut State| &mut s.vcs.remote_password)
        .on_submit(|s: &mut State, _| s.vcs_set_remote())
        .build(k)
        .key("vcs-remote-password");
    let key_missing = !v.remote_key.text.trim().is_empty() && !v.key.readable;
    let key = TextInput::new(&v.remote_key)
        .label("Private key file")
        .placeholder("No key: use the SSH agent")
        .width(None)
        .invalid(key_missing)
        .disabled(busy)
        .on_edit(|s: &mut State| &mut s.vcs.remote_key)
        .on_change(|s: &mut State, _| s.vcs_check_key())
        .on_submit(|s: &mut State, _| s.vcs_set_remote())
        .build(k)
        .key("vcs-remote-key");
    let browse = Button::new("Browse")
        .variant(ButtonVariant::Neutral)
        .disabled(busy)
        .help("Choose the private key file")
        .on_press_tx(|s: &mut State, tx| s.vcs_pick(tx))
        .build(k)
        .key("vcs-remote-key-browse");
    let key_saved = info.ssh_key_has_password && info.ssh_key == v.key.path;
    let key_password = TextInput::new(&v.remote_key_password)
        .label("Key password")
        .placeholder(if key_saved { "Saved in the system credential store" } else { "Not saved yet" })
        .secure()
        .width(None)
        .disabled(busy)
        .on_edit(|s: &mut State| &mut s.vcs.remote_key_password)
        .on_submit(|s: &mut State, _| s.vcs_set_remote())
        .build(k)
        .key("vcs-remote-key-password");

    let block = v.remote_block(info);
    let reason = block.filter(|reason| !reason.starts_with("This is the") && !reason.starts_with("Enter the address") && !reason.starts_with("The key file"));
    let credentials_only = same_address && kind == ["https", "ssh", "local"].iter().position(|name| *name == info.connection).unwrap_or(2);
    let set = Button::new(if credentials_only { "Save sign-in" } else { "Set remote" })
        .variant(ButtonVariant::Submit)
        .disabled(block.is_some() || busy)
        .help(block.unwrap_or(if credentials_only { "Save the user name and password or key for this remote" } else { "Make this the default remote for push and pull" }))
        .on_press(|s: &mut State| s.vcs_set_remote())
        .build(k)
        .key("vcs-remote-set");

    let sign_in = match kind {
        0 => col()
            .gap(8.0)
            .child(labelled("User name", user, c))
            .child(labelled("Password or token", password, c))
            .child(quiet("The password stays in the system credential store. Kelvin never writes it to a file.", c)),
        1 => {
            let encrypted = v.key.encrypted.then(|| col().gap(8.0).child(labelled("Key password", key_password, c)).child(quiet("A key password stays in the system credential store. Kelvin never writes it to a file.", c)));
            let missing = key_missing.then(|| text("This file is missing or is not a private key.").font(ty::LABEL).color(c.error).wrap());
            col()
                .gap(8.0)
                .child(labelled("User name", user, c))
                .child(
                    col().gap(4.0).child(field_label("Private key file", c)).child(row().gap(8.0).items_center().child(col().grow(1.0).min_w(0.0).child(key)).child(browse)).children(missing),
                )
                .children(encrypted)
        }
        _ => col().child(quiet("A folder path needs no sign-in.", c)),
    };
    col().child(section_label(c, "Default remote")).child(
        col().px(PAD)
            .pb(PAD)
            .gap(8.0)
            .child(labelled("Remote address", url, c))
            .children((!typed.is_empty()).then(|| labelled("Connection", connection, c)))
            .children((!typed.is_empty()).then_some(sign_in))
            .child(row().gap(8.0).items_center().child(match reason { Some(reason) => col().grow(1.0).min_w(0.0).child(quiet(reason, c)), None => spacer() }).child(set)),
    )
}

fn preferences(s: &State, k: &Kit, c: &Colors) -> El {
    let v = &s.vcs;
    let p = &v.prefs;
    let on = p.enable_git;
    let tracking = row().gap(12.0).items_center().child(
        col().grow(1.0)
            .min_w(0.0)
            .child(text("Git tracking").font(ty::LABEL_STRONG).color(c.ink))
            .child(quiet("Show Git status in the project tree and check the remote on a timer.", c)),
    )
    .child(
        Switch::new(on)
            .label("Git tracking")
            .hide_label()
            .on_toggle(|s: &mut State| {
                let enable = !s.vcs.prefs.enable_git;
                s.vcs_set_prefs(move |p| p.enable_git = enable);
            })
            .build(k)
            .key("vcs-pref-enable"),
    );
    let interval_ok = v.pref_interval.text.trim().parse::<i32>().is_ok_and(|minutes| (0..=UPDATE_INTERVAL_MAX).contains(&minutes));
    let interval = TextInput::new(&v.pref_interval)
        .label("Update interval in minutes")
        .placeholder("5")
        .width(None)
        .invalid(!interval_ok)
        .disabled(!on)
        .on_edit(|s: &mut State| &mut s.vcs.pref_interval)
        .on_change(|s: &mut State, _| {
            if let Ok(minutes) = s.vcs.pref_interval.text.trim().parse::<i32>()
                && (0..=UPDATE_INTERVAL_MAX).contains(&minutes)
            {
                s.vcs_set_prefs(move |p| p.update_interval = minutes);
            }
        })
        .build(k)
        .key("vcs-pref-interval");
    let default_author = Checkbox::new(p.use_default_author)
        .label("Use the author set in Git")
        .disabled(!on)
        .on_toggle(|s: &mut State| {
            let own = s.vcs.prefs.use_default_author;
            let (name, email) = (s.vcs.pref_name.text.clone(), s.vcs.pref_email.text.clone());
            s.vcs_set_prefs(move |p| {
                p.use_default_author = !own;
                if own {
                    p.author_name = name;
                    p.author_email = email;
                }
            });
        })
        .build(k)
        .key("vcs-pref-default-author");
    let custom = on && !p.use_default_author;
    let name = TextInput::new(&v.pref_name)
        .label("Author name")
        .width(None)
        .disabled(!custom)
        .on_edit(|s: &mut State| &mut s.vcs.pref_name)
        .on_change(|s: &mut State, _| {
            let name = s.vcs.pref_name.text.clone();
            s.vcs_set_prefs(move |p| p.author_name = name);
        })
        .build(k)
        .key("vcs-pref-name");
    let email = TextInput::new(&v.pref_email)
        .label("Author e-mail")
        .width(None)
        .disabled(!custom)
        .on_edit(|s: &mut State| &mut s.vcs.pref_email)
        .on_change(|s: &mut State, _| {
            let email = s.vcs.pref_email.text.clone();
            s.vcs_set_prefs(move |p| p.author_email = email);
        })
        .build(k)
        .key("vcs-pref-email");
    let hint = if !interval_ok {
        text(format!("Enter a whole number from 0 to {UPDATE_INTERVAL_MAX}.")).font(ty::LABEL).color(c.error).wrap()
    } else {
        quiet("0 turns the check off. The check only fetches: it never changes your files.", c)
    };
    col().child(section_label(c, "Git preferences")).child(
        col().px(PAD)
            .pb(PAD)
            .gap(8.0)
            .child(tracking)
            .child(labelled("Update interval in minutes", interval, c))
            .child(hint)
            .child(rule(c))
            .child(default_author)
            .child(labelled("Author name", name, c))
            .child(labelled("Author e-mail", email, c))
            .child(rule(c))
            .child(text("Repositories").font(ty::LABEL_STRONG).color(c.ink))
            .child(repositories(v, k, c)),
    )
}

fn repositories(v: &Vcs, k: &Kit, c: &Colors) -> El {
    let list = &v.repositories;
    let rows = list.iter().enumerate().map(|(index, repository)| {
        let login = match repository.auth_type.as_str() {
            "ssh" if repository.ssh_path.is_empty() => format!("SSH, {}", repository.username),
            "ssh" => format!("SSH, {}, key {}", repository.username, repository.ssh_path),
            "password" => format!("Password, {}", repository.username),
            _ => "Local".to_owned(),
        };
        col().gap(4.0)
            .key(format!("vcs-repository-{index}"))
            .child(Cut::Middle.text(repository.name.clone()).font(ty::LABEL).color(c.ink).min_w(0.0))
            .child(quiet(login, c))
            .child(
                row().gap(8.0)
                    .items_center()
                    .child(Checkbox::new(repository.active).label("Active").on_toggle(move |s: &mut State| s.vcs_repository_toggle_active(index)).build(k).key(format!("vcs-repository-active-{index}")))
                    .child(spacer())
                    .child(Button::new("Edit").variant(ButtonVariant::Neutral).on_press(move |s: &mut State| s.vcs_repository_form(Some(index))).build(k).key(format!("vcs-repository-edit-{index}")))
                    .child(Button::new("Remove").variant(ButtonVariant::Neutral).on_press(move |s: &mut State| s.vcs_repository_remove(index)).build(k).key(format!("vcs-repository-remove-{index}"))),
            )
    });
    let head = if list.is_empty() { Some(quiet("No repository has a saved sign-in yet.", c)) } else { None };
    let add = row().child(spacer()).child(Button::new("Add repository").variant(ButtonVariant::Neutral).disabled(v.repository_form.is_some()).on_press(|s: &mut State| s.vcs_repository_form(None)).build(k).key("vcs-repository-add"));
    col().gap(8.0).children(v.repository_form.as_deref().map(|form| repository_form(form, k, c))).children(head).children(rows).child(add)
}

fn repository_form(form: &RepositoryForm, k: &Kit, c: &Colors) -> El {
    let name = TextInput::new(&form.name).label("Name").placeholder("The address if empty").width(None).on_edit(|s: &mut State| &mut s.vcs.repository_form.as_mut().expect("open").name).build(k).key("vcs-repository-name");
    let path = TextInput::new(&form.path)
        .label("Address")
        .placeholder("https://example.com/team/board.git")
        .width(None)
        .on_edit(|s: &mut State| &mut s.vcs.repository_form.as_mut().expect("open").path)
        .on_submit(|s: &mut State, _| s.vcs_repository_save())
        .build(k)
        .key("vcs-repository-path");
    let kind = SegmentedControl::new(&REPOSITORY_SIGN_INS, Some(form.kind))
        .label("Sign-in")
        .width(None)
        .on_pick(|s: &mut State, i, _| {
            if let Some(form) = s.vcs.repository_form.as_mut() {
                form.kind = i;
            }
        })
        .build(k)
        .key("vcs-repository-kind");
    let user = TextInput::new(&form.username).label("User name").width(None).disabled(form.kind == 2).on_edit(|s: &mut State| &mut s.vcs.repository_form.as_mut().expect("open").username).build(k).key("vcs-repository-user");
    let key = TextInput::new(&form.key_path).label("Private key").placeholder("The default key if empty").width(None).disabled(form.kind != 1).on_edit(|s: &mut State| &mut s.vcs.repository_form.as_mut().expect("open").key_path).build(k).key("vcs-repository-key");
    col().gap(8.0)
        .child(text(if form.index.is_some() { "Edit repository" } else { "Add repository" }).font(ty::LABEL_STRONG).color(c.ink))
        .child(labelled("Name", name, c))
        .child(labelled("Address", path, c))
        .child(labelled("Sign-in", kind, c))
        .child(labelled("User name", user, c))
        .child(labelled("Private key", key, c))
        .children(form.problem.map(|problem| text(problem).font(ty::LABEL).color(c.error).wrap().key("vcs-repository-problem")))
        .child(
            row().gap(8.0)
                .child(spacer())
                .child(Button::new("Cancel").variant(ButtonVariant::Neutral).on_press(|s: &mut State| s.vcs.repository_form = None).build(k).key("vcs-repository-cancel"))
                .child(Button::new("Save").variant(ButtonVariant::Submit).on_press(|s: &mut State| s.vcs_repository_save()).build(k).key("vcs-repository-save")),
        )
        .child(rule(c))
}

fn git_off(s: &State, info: &Info, k: &Kit, c: &Colors) -> El {
    let (title, line, label, key): (&str, &str, &str, &str) = if info.integration_disabled {
        ("Git is off for this project", "Kelvin shows no Git status for this project and runs no remote checks. The repository is not changed.", "Turn on Git for this project", "vcs-integration-on")
    } else {
        ("Git tracking is off", "Kelvin shows no Git status and runs no remote checks. No repository is changed.", "Turn on Git tracking", "vcs-tracking-on")
    };
    let integration = info.integration_disabled;
    col().child(note(s, title, line, c)).child(
        row().px(PAD).pb(PAD).child(spacer()).child(
            Button::new(label)
                .variant(ButtonVariant::Submit)
                .disabled(s.vcs.busy.is_some())
                .on_press(move |s: &mut State| if integration { s.vcs_toggle_integration() } else { s.vcs_set_prefs(|p| p.enable_git = true) })
                .build(k)
                .key(key),
        ),
    )
}

fn no_repository(s: &State, k: &Kit, c: &Colors) -> El {
    col().child(note(s, "Not under version control", "This project is not in a Git repository. Adding it creates one in the project folder.", c)).child(
        row().px(PAD).pb(PAD).child(spacer()).child(
            Button::new("Add project to version control")
                .variant(ButtonVariant::Submit)
                .disabled(s.vcs.busy.is_some())
                .help("Initialize a new repository")
                .on_press(|s: &mut State| s.vcs_run("vcs.init", json!({}), "Adding the project to version control"))
                .build(k)
                .key("vcs-init"),
        ),
    )
}

pub fn view(s: &State) -> Option<El> {
    if !s.vcs.open || s.engine.is_none() {
        return None;
    }
    let c = &s.theme.c;
    let k = kit(c);
    let body = match (&s.vcs.info, &s.vcs.load_error) {
        (_, Some(error)) => col().child(note(s, "Git did not answer", error, c)).child(
            row().px(PAD).pb(PAD).child(spacer()).child(Button::new("Try again").variant(ButtonVariant::Neutral).on_press(|s: &mut State| s.vcs_refresh()).build(&k)),
        ),
        (None, None) => note(s, "Reading the repository", "Git is reading the status of the project files.", c),
        (Some(info), None) if info.git_off || info.integration_disabled => col().child(git_off(s, info, &k, c)).children(outcome(s, &k, c)),
        (Some(info), None) if !info.repository => col().child(no_repository(s, &k, c)).children(outcome(s, &k, c)),
        (Some(info), None) => {
            let section = match s.vcs.section {
                Section::Changes => col().child(changes(s, info, &k, c)).child(rule(c)).child(history(s, info, &k, c)),
                Section::Branches => branches(s, info, &k, c),
                Section::Remote => remote(s, info, &k, c),
                Section::Preferences => preferences(s, &k, c),
            };
            col().child(header(s, info, &k, c)).children(outcome(s, &k, c)).child(rule(c)).child(section)
        }
    };
    Some(
        panel(c)
            .key("vcs")
            .w_full()
            .h_full()
            .min_h(0.0)
            .child(crate::shell::chrome::scrolled(body.grow(1.0).min_h(0.0))),
    )
}
