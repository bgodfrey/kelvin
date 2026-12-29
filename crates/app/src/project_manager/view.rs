use rune::{Cursor, El, GrowthSpec, Icon, ScrollSpec, col, el, icon, row, spacer, text, text_input};
use rune_kit::glyphs;

use super::files::{Files, context_menu, mark, press};
use super::new::{button, pane};
use super::{Pane, Prompt, Recent};
use crate::shell::chrome::{Cut, Weight, caps, cut, face, glide, hovered, surface};
use crate::shell::home::shown;
use crate::shell::keymap::Action;
use crate::shell::{List, State, frame, icons};
use crate::theme::{Colors, motion, radius, space, text as ty};
use crate::vcs::Mark;

const SIDE_W: f32 = 360.0;
const RECENT_H: f32 = 44.0;
const MAX_W: f32 = 1120.0;

fn action_row(s: &State, action: Action, glyph: &'static Icon, c: &Colors) -> El {
    let name = s.keymap.binding(action).name.trim_end_matches("...");
    row().key(format!("action-{action:?}"))
        .h(space::ROW_H + 4.0)
        .px(space::ROW_PAD)
        .gap(10.0)
        .items_center()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .role("button")
        .label(name)
        .on_press(move |s: &mut State| s.run(action))
        .child(icon(glyph, 16.0).color(c.ink_muted))
        .child(text(name).font(ty::LABEL_STRONG).color(c.ink))
        .child(spacer())
        .child(caps(c, &s.keymap.caps(action)))
}

fn recent_row(s: &State, i: usize, c: &Colors) -> El {
    let r: &Recent = &s.manager.recent[i];
    let file = r.file.clone();
    let current = s.manager.files.as_ref().is_some_and(|f| f.project == r.file);
    let ink = if r.exists { c.ink } else { c.ink_muted };
    let words = if r.exists { r.name.clone() } else { format!("{}, project file missing", r.name) };
    let title = row().gap(8.0).items_center().child(Cut::Middle.text(r.name.clone()).font(ty::LABEL_STRONG).color(ink).shrink()).children(
        (!r.exists).then(|| text("Missing").font(ty::MICRO).color(c.warning)).into_iter().chain(current.then(|| text("Open").font(ty::MICRO).color(c.ink_muted))),
    );
    col().key(format!("recent-{}", r.file.display()))
        .h(RECENT_H)
        .px(space::ROW_PAD)
        .justify_center()
        .gap(2.0)
        .cursor(Cursor::Pointer)
        .radius(radius::ROW)
        .press(c.pressed)
        .role("button")
        .label(words)
        .focus_ring(2.0, 0.0, c.accent)
        .on_press(move |s: &mut State| super::open(s, &file, false))
        .child(title)
        .child(cut(text(shown(std::path::Path::new(&r.folder))).font(ty::MICRO).color(c.ink_muted), &r.folder, Cut::Middle).min_w(0.0))
}

fn side(s: &State, height: f32) -> El {
    let c = &s.theme.c;
    let count = s.manager.recent.len();
    let actions = col()
        .key("manager-actions")
        .padding(4.0)
        .child(action_row(s, Action::NewProject, &icons::ADD, c))
        .child(action_row(s, Action::OpenProject, &glyphs::FOLDER_OPEN, c))
        .child(action_row(s, Action::CloneProject, &icons::BRANCH, c))
        .child(action_row(s, Action::UnarchiveProject, &icons::UNARCHIVE, c))
        .children(s.manager.welcome.demos_installed.then(|| action_row(s, Action::OpenDemoProject, &icons::DEMO, c)));
    let heading = |title: &'static str| row().h(space::ROW_H).px(12.0).mt(6.0).items_center().child(text(title).font(ty::MICRO).color(c.ink_muted));
    let tools = col()
        .key("manager-tools")
        .padding(4.0)
        .child(action_row(s, Action::NewJobset, &glyphs::FILE, c))
        .child(action_row(s, Action::OpenJobset, &glyphs::FILE_CODE, c))
        .child(action_row(s, Action::EditDrawingSheet, &glyphs::FILE_TEXT, c))
        .child(action_row(s, Action::ManagerCalculator, &icons::CALCULATOR, c))
        .child(action_row(s, Action::ConvertImage, &icons::IMAGE, c))
        .children(kelvin_engine::backplane::compatible().then(|| action_row(s, Action::ShowMultiBoard, &icons::MULTI_BOARD, c)))
        .child(action_row(s, Action::PluginContentManager, &icons::PACKAGE, c));
    let recent = if count == 0 {
        col().px(12.0)
            .py(8.0)
            .gap(4.0)
            .child(text("No recent projects").font(ty::LABEL).color(c.ink))
            .child(text("Projects you open or create appear here.").font(ty::LABEL).color(c.ink_muted).wrap())
    } else {
        let rows = col().key("recent").growth(GrowthSpec::default()).virtual_rows(
            count,
            RECENT_H,
            |s: &State, i| format!("recent-{}", s.manager.recent[i].file.display()).into(),
            |s: &State, i| recent_row(s, i, &s.theme.c),
        );
        col().px(4.0).pb(4.0).child(glide(List::Recent, hovered(s, List::Recent), RECENT_H, count, [rows], c)).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(24.0).shrink()
    };
    surface(c)
        .key("manager-side")
        .w(SIDE_W)
        .max_h(height)
        .clip_rounded(radius::PANEL)
        .child(actions)
        .child(el().h(0.5).mx(12.0).fill(c.rule))
        .child(heading("Recent projects"))
        .child(recent)
        .child(el().h(0.5).mx(12.0).fill(c.rule))
        .child(heading("Jobsets and tools"))
        .child(tools)
}

fn kind_icon(kind: kelvin_engine::project::tree::FileKind, open: bool) -> &'static Icon {
    use kelvin_engine::project::tree::FileKind as K;
    match kind {
        K::Directory if open => &glyphs::FOLDER_OPEN,
        K::Directory => &glyphs::FOLDER,
        K::JsonProject | K::LegacyProject => &icons::MARK,
        K::SexprSchematic | K::LegacySchematic => &icons::SHEETS,
        K::SexprPcb | K::LegacyPcb => &icons::LAYERS,
        K::SexprSymbolLibFile | K::SchematicLibfile | K::FootprintFile => &icons::PART,
        K::Net | K::NetSpice | K::CmpLink => &icons::NET,
        K::Html | K::Txt | K::Md | K::Report | K::Csv | K::FpPlace => &glyphs::FILE_TEXT,
        K::Pdf | K::Svg => &glyphs::FILE_IMAGE,
        K::DesignRules | K::JobsetFile | K::DrawingSheet => &glyphs::FILE_CODE,
        _ => &glyphs::FILE,
    }
}

fn mark_look(mark: Mark, c: &Colors) -> (&'static str, &'static str, rune::Color) {
    match mark {
        Mark::Modified => ("M", "Modified", c.warning),
        Mark::Added => ("A", "Added", c.accent),
        Mark::Deleted => ("D", "Deleted", c.error),
        Mark::Conflicted => ("C", "Conflicted", c.error),
        Mark::Untracked => ("U", "Untracked", c.ink_muted),
        Mark::Ahead => ("\u{2191}", "Changed by a commit to push", c.ink_muted),
        Mark::Behind => ("\u{2193}", "Changed by a commit to pull", c.ink_muted),
        Mark::Current => ("", "Unchanged", c.wire),
    }
}

fn file_row(s: &State, files: &Files, i: usize) -> El {
    let c = &s.theme.c;
    let r = &files.rows[i];
    let dir = r.item.kind == kelvin_engine::project::tree::FileKind::Directory;
    let chevron = if dir { icon(if r.open { &glyphs::CHEVRON_DOWN } else { &glyphs::CARET_RIGHT }, 12.0).color(c.ink_muted) } else { el().size(12.0, 12.0) };
    let strong = r.item.root_file && !dir;
    let path = r.item.path.clone();
    let menu_path = path.clone();
    let shown = mark(s, &files.project, &r.item.path);
    let look = shown.map(|m| mark_look(m, c));
    let label = look.map_or_else(|| r.item.name.clone(), |(_, word, _)| format!("{}, {word}", r.item.name));
    let picked = files.is_selected(&r.item.path);
    row().key(format!("file-{}", r.item.path.display()))
        .h(space::ROW_H)
        .radius(radius::ROW)
        .fill(if picked { c.accent_wash } else { rune::Color::TRANSPARENT })
        .pl(space::ROW_PAD + r.depth as f32 * 16.0)
        .pr(space::ROW_PAD)
        .gap(6.0)
        .items_center()
        .cursor(Cursor::Pointer)
        .press(c.pressed)
        .role("treeitem")
        .label(label)
        .on_press_tx(move |s: &mut State, tx| press(s, &path, tx.mods()))
        .on_secondary_press(move |s: &mut State, at, _| context_menu(s, &menu_path, [at.x, at.y]))
        .child(chevron)
        .child(icon(kind_icon(r.item.kind, r.open), 14.0).color(if strong { c.ink } else { c.ink_muted }))
        .child(Cut::Middle.text(r.item.name.clone()).font(if strong { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink).shrink())
        .child(spacer())
        .children(shown.zip(look).map(|(m, (letter, word, color))| {
            if m == Mark::Current { icon(&glyphs::CHECK, 12.0).color(color).help(word) } else { text(letter).font(ty::LABEL_STRONG).color(color).help(word) }
        }))
}

pub fn tree(s: &State, files: &Files) -> El {
    let c = &s.theme.c;
    let count = files.rows.len();
    if !files.exists {
        let name = files.project.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        col().padding(16.0)
            .gap(12.0)
            .items_start()
            .child(text(format!("{name} is no longer in this folder. It was moved or deleted.")).font(ty::BODY).color(c.ink_muted).wrap())
            .child(button("files-open-another", "Open another project\u{2026}", true, &s.theme.kit).help(s.action_name(Action::OpenProject)).on_press(|s: &mut State| s.run(Action::OpenProject)))
    } else if count == 0 {
        col().padding(16.0).child(text("This folder holds no file that KiCad lists.").font(ty::BODY).color(c.ink_muted))
    } else {
        let rows = col().key("file-rows").growth(GrowthSpec::default()).virtual_rows(
            count,
            space::ROW_H,
            |s: &State, i| s.manager.files.as_ref().map(|f| format!("file-{}", f.rows[i].item.path.display())).unwrap_or_default().into(),
            |s: &State, i| match &s.manager.files {
                Some(files) => file_row(s, files, i),
                None => el(),
            },
        );
        col().key("file-list").padding(4.0).role("tree").label("Project files").child(glide(List::Files, hovered(s, List::Files), space::ROW_H, count, [rows], c)).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(24.0).grow(1.0)
    }
}

fn files_pane(s: &State, files: &Files, height: f32) -> El {
    let c = &s.theme.c;
    let folder = files.project.parent().map(|p| p.display().to_string()).unwrap_or_default();
    let folder_tip = files.watcher_info().map_or_else(|| folder.clone(), |w| format!("{folder}\n{w}"));
    let header = row()
        .h(space::CONTROL + 8.0)
        .pl(16.0)
        .pr(8.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(icon(&icons::MARK, 16.0).color(c.ink))
        .child(col().shrink().child(Cut::Middle.text(files.root.clone()).font(ty::BODY_STRONG).color(c.ink)).child(cut(text(shown(std::path::Path::new(&folder))).font(ty::MICRO).color(c.ink_muted), &folder_tip, Cut::Middle).shrink().min_w(0.0)))
        .child(spacer())
        .child(button("files-browse", "Browse", false, &s.theme.kit).help(s.action_name(Action::BrowseProject)).on_press(|s: &mut State| s.run(Action::BrowseProject)))
        .child(button("files-archive", "Archive\u{2026}", false, &s.theme.kit).on_press(|s: &mut State| s.run(Action::ArchiveProject)))
        .child(button("files-close", "Close", false, &s.theme.kit).help(s.action_name(Action::CloseProject)).on_press(|s: &mut State| s.run(Action::CloseProject)));
    face(col(), "pane-files").key("pane-files").h(height).child(header).child(tree(s, files))
}

fn main_pane(s: &State, height: f32, layer: &mut Vec<El>) -> El {
    let c = &s.theme.c;
    let inner = match (s.manager.pane, &s.manager.files) {
        (Pane::Files, Some(files)) => files_pane(s, files, height),
        (Pane::Clone, _) => super::repository::pane(s, height),
        (Pane::Jobset, _) if s.manager.editor.is_some() => super::jobset::view(s, s.manager.editor.as_deref().expect("checked"), height),
        _ => pane(s, height, layer),
    };
    surface(c).key("manager-main").grow(1.0).shrink().h(height).clip_rounded(radius::PANEL).child(inner)
}

fn name_card(title: &str, words: String, boxed: El, error: Option<El>, buttons: Vec<El>, c: &Colors) -> El {
    let card = col()
        .key("prompt")
        .w(440.0)
        .padding(20.0)
        .gap(12.0)
        .fill(c.raised)
        .radius(radius::SHEET)
        .border(0.5, c.edge)
        .shadow(24.0, 64.0, c.shadow)
        .role("alertdialog")
        .label(title)
        .child(text(title).font(ty::BODY_STRONG).color(c.ink))
        .child(text(words).font(ty::BODY).color(c.ink_muted).wrap())
        .child(boxed)
        .children(error)
        .child(row().mt(8.0).gap(8.0).justify_end().children(buttons));
    scrim(card, c)
}

fn prompt_card(s: &State, p: &Prompt) -> El {
    let c = &s.theme.c;
    let (title, body, buttons): (String, String, Vec<El>) = match p {
        Prompt::Locked { file, user, host } => (
            "Project is open elsewhere".into(),
            format!(
                "{} is open by {user} on {host}. If you open it here too, whichever copy saves last replaces the other's changes.",
                file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
            ),
            vec![
                crate::shell::chrome::button(&s.theme.kit, "prompt-cancel", "Cancel", Weight::Primary).default_button().on_press(|s: &mut State| s.manager.prompt = None),
                crate::shell::chrome::button(&s.theme.kit, "prompt-anyway", "Open anyway", Weight::Danger).on_press(|s: &mut State| {
                    if let Some(Prompt::Locked { file, .. }) = s.manager.prompt.take() {
                        super::open(s, &file, true);
                    }
                }),
            ],
        ),
        Prompt::Overwrite { project, files } => {
            const LISTED: usize = 8;
            let names = files.iter().take(LISTED).map(|file| project.parent().and_then(|dir| file.strip_prefix(dir).ok()).unwrap_or(file).display().to_string()).collect::<Vec<_>>();
            let more = files.len().saturating_sub(LISTED);
            let more_line = if more > 0 { format!("\nand {more} more") } else { String::new() };
            let count = format!("{} {}", files.len(), if files.len() == 1 { "file" } else { "files" });
            (
                format!("Replace {count}?"),
                format!("Creating {} replaces these files in its folder:\n\n{}{more_line}", project.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(), names.join("\n")),
                vec![
                    crate::shell::chrome::button(&s.theme.kit, "prompt-cancel", "Cancel", Weight::Primary).default_button().on_press(|s: &mut State| s.manager.prompt = None),
                    crate::shell::chrome::button(&s.theme.kit, "prompt-overwrite", &format!("Replace {count}"), Weight::Danger).on_press(|s: &mut State| super::new::create(s, true)),
                ],
            )
        }
        Prompt::Missing { file } => {
            let path = std::path::Path::new(file);
            let name = path.file_name().map_or_else(|| file.clone(), |n| n.to_string_lossy().into_owned());
            let folder = path.parent().map(shown);
            let folder_line = folder.as_ref().filter(|line| !line.is_empty()).map_or_else(String::new, |line| format!("\nLast seen in {line}"));
            (
            "Project not found".into(),
            format!("Kelvin cannot find {name}. It was moved or deleted.{folder_line}"),
            vec![
                button("prompt-forget", "Remove from recent", false, &s.theme.kit).on_press(|s: &mut State| {
                    if let Some(Prompt::Missing { file }) = s.manager.prompt.take() {
                        let _ = kelvin_engine::core::project_op("project.forget", &serde_json::json!({ "project": file }));
                        s.manager.load_recent();
                    }
                }),
                button("prompt-ok", "Close", false, &s.theme.kit).on_press(|s: &mut State| s.manager.prompt = None),
                button("prompt-locate", "Open another project\u{2026}", true, &s.theme.kit).on_press(|s: &mut State| {
                    s.manager.prompt = None;
                    s.manager.ask = Some(super::Ask::OpenProject);
                }),
            ],
            )
        }
        Prompt::UnsavedJobset { file, next, create } => (
            "Unsaved changes".into(),
            format!("Save the changes to {} before {} {}?", shown(std::path::Path::new(file)), if *create { "creating" } else { "opening" }, next.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()),
            vec![
                button("prompt-cancel", "Cancel", false, &s.theme.kit).on_press(|s: &mut State| {
                    s.manager.prompt = None;
                    s.manager.pane = Pane::Jobset;
                }),
                crate::shell::chrome::button(&s.theme.kit, "prompt-discard", "Discard changes", Weight::Danger).on_press(|s: &mut State| super::jobset::open_after_unsaved(s, false)),
                button("prompt-save", "Save", true, &s.theme.kit).on_press(|s: &mut State| super::jobset::open_after_unsaved(s, true)),
            ],
        ),
        Prompt::Name { kind, path } => {
            let (title, words) = super::tree_ops::name_words(*kind, path);
            let input = text_input(&s.manager.entry, ty::BODY).color(c.ink)
                .key("prompt-name")
                .label(title)
                .single_line()
                .autofocus()
                .grow(1.0)
                .min_w(0.0)
                .caret(c.accent, c.text_selection)
                .on_edit(|s: &mut State| &mut s.manager.entry)
                .on_input_change(|s: &mut State, _| s.manager.entry_error = None)
                .on_input_key(|s: &mut State, ev, _| {
                    let enter = ev.key == rune::Key::Enter;
                    if enter {
                        super::tree_ops::commit_name(s);
                    }
                    enter
                });
            let boxed = row().h(space::CONTROL).px(10.0).items_center().radius(radius::ROW).fill(c.well).border(0.5, c.edge).focus_within_ring(1.0, -1.0, c.accent).child(input);
            let error = s.manager.entry_error.clone().map(|e| text(e).font(ty::LABEL).color(c.error).wrap());
            let verb = if *kind == super::NameKind::Rename { "Rename" } else { "Create" };
            return name_card(title, words, boxed, error, vec![
                button("prompt-cancel", "Cancel", false, &s.theme.kit).on_press(|s: &mut State| s.manager.prompt = None),
                button("prompt-ok", verb, true, &s.theme.kit).on_press(super::tree_ops::commit_name),
            ], c);
        }
        Prompt::ChooseEditor { files } => {
            let files = files.clone();
            (
                "Choose a text editor".into(),
                "Kelvin found no default editor for this file. Choose a program to open it with. Kelvin remembers your choice.".into(),
                vec![
                    button("prompt-cancel", "Cancel", false, &s.theme.kit).on_press(|s: &mut State| s.manager.prompt = None),
                    button("prompt-ok", "Choose editor\u{2026}", true, &s.theme.kit).on_press(move |s: &mut State| {
                        s.manager.editing = files.clone();
                        s.manager.prompt = None;
                        s.manager.ask = Some(super::Ask::Editor);
                    }),
                ],
            )
        }
        Prompt::Failed { title, message } => (title.clone(), message.clone(), vec![button("prompt-ok", "Close", true, &s.theme.kit).on_press(|s: &mut State| s.manager.prompt = None)]),
    };
    let card = col()
        .key("prompt")
        .w(440.0)
        .padding(20.0)
        .gap(12.0)
        .fill(c.raised)
        .radius(radius::SHEET)
        .border(0.5, c.edge)
        .shadow(24.0, 64.0, c.shadow)
        .role("alertdialog")
        .label(&title)
        .child(text(title).font(ty::BODY_STRONG).color(c.ink))
        .child(text(body).font(ty::BODY).color(c.ink_muted).wrap())
        .child(row().mt(8.0).gap(8.0).justify_end().children(buttons));
    scrim(card, c)
}

fn scrim(card: El, c: &Colors) -> El {
    el().key("prompt-scrim")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(c.scrim)
        .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
        .modal_tx(true, |s: &mut State, tx| {
            tx.instant();
            s.manager.prompt = None;
        })
        .center()
        .child(card.transition(motion::rise(motion::MODERATE, motion::FAST_EXIT, 8.0)))
}

pub fn view(s: &State, window: [f32; 2]) -> El {
    let e = space::EDGE;
    let top = frame::BAR_H + crate::shell::workspace::tab_strip::height(s);
    let height = (window[1] - top - space::STATUS_H - e * 2.0).clamp(360.0, 720.0);
    let mut layer = Vec::new();
    let body = row().w_full().max_w(MAX_W).gap(12.0).items_start().child(side(s, height)).child(main_pane(s, height, &mut layer));
    el().key("manager")
        .pin(Some(0.0), Some(top), Some(0.0), Some(space::STATUS_H))
        .fill(s.theme.c.ground)
        .px(e)
        .pt(((window[1] - top - space::STATUS_H - height) * 0.35).max(0.0))
        .justify_center()
        .items_start()
        .transition(motion::fade(motion::MODERATE, motion::MODERATE_EXIT))
        .child(body)
        .children(layer)
}

pub fn prompt(s: &State) -> Option<El> {
    s.manager.prompt.as_ref().map(|p| prompt_card(s, p))
}
