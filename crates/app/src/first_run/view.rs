use kelvin_app::canvas;
use kelvin_ax::ax::Link;
use kelvin_engine::project::carry_over::{Failed, Ledger, Missing, Part, Problem};
use kelvin_engine::project::platform::LocalTime;
use kelvin_engine::text_eval::date;
use rune::{Cursor, Drag, El, ScrollSpec, Tx, col, el, icon, row, spacer, text};
use rune_kit::{Checkbox, glyphs};

use super::boards::{self, Board, Plate, Source};
use super::{Blocked, FirstRun, Step, rows, talk};
use crate::ai_switch::Use;
use crate::project_manager::wordmark::wordmark;
use crate::shell::{BOARD, SHEET, State, View, agentbar, canvases};
use crate::theme::{Colors, motion, radius, space, step, stroke, text as ty};

const PANEL_W: f32 = 440.0;
const PAD_SIDE: f32 = 52.0;
const BRAND_W: f32 = 64.0;
const DOT: [f32; 2] = [18.0, 2.0];
const DOT_GAP: f32 = 5.0;
const HEADING_GAP: f32 = 12.0;
const LEAD_GAP: f32 = 30.0;
const PRIMARY_H: f32 = 38.0;
const ALT_BLEED: f32 = -10.0;
const MARK_SIZE: f32 = 16.0;
const MARK_RING: f32 = 5.0;
const AGENT_NAME_W: f32 = 104.0;
const BAR_BOTTOM: f32 = 44.0;
const ROW_GAP: f32 = 6.0;
const NAME_CHARS: usize = 28;

pub fn link(c: &Colors, key: &str, label: &str) -> El {
    row().key(key)
        .h(space::BUTTON_H)
        .px(step::S2H)
        .items_center()
        .radius(radius::BUTTON)
        .role("button")
        .label(label)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .focus_ring(2.0, 0.0, c.accent)
        .child(text(label).font(ty::LABEL_STRONG).color(c.ink_muted))
}

fn middle(name: &str) -> String {
    let count = name.chars().count();
    if count <= NAME_CHARS {
        return name.to_owned();
    }
    let half = (NAME_CHARS - 1) / 2;
    let head: String = name.chars().take(NAME_CHARS - 1 - half).collect();
    let tail: String = name.chars().skip(count - half).collect();
    format!("{head}\u{2026}{tail}")
}

fn heading(c: &Colors, title: &str, lead: &str) -> El {
    col().child(text(title).font(ty::ONBOARD).color(c.ink).wrap())
        .child(text(lead).font(ty::ONBOARD_LEAD).color(c.ink_muted).wrap().mt(HEADING_GAP))
}

fn radio(c: &Colors, on: bool) -> El {
    let mark = el().size(MARK_SIZE, MARK_SIZE).radius(radius::FULL).a11y_hidden().motion(motion::FAST);
    if on { mark.border(MARK_RING, c.ink) } else { mark.border(stroke::RING, c.edge) }
}

pub(super) fn choice(c: &Colors, key: &str, title: &str, words: &str, on: bool) -> El {
    let face = col().key(key)
        .px(step::S4)
        .py(step::S2H)
        .radius(radius::CHOICE)
        .role("radio")
        .label(title)
        .checked(on)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .focus_ring(2.0, 2.0, c.accent)
        .child(
            row().gap(step::S3)
                .child(col().grow(1.0).min_w(0.0).child(text(title).font(ty::BODY_STRONG).color(c.ink)).child(text(words).font(ty::LABEL).color(c.ink_muted).wrap().mt(space::STRIP_GAP)))
                .child(radio(c, on)),
        );
    if on { face.border(stroke::RING, c.ink) } else { face.border(stroke::HAIRLINE, c.edge).hover(c.hover).press(c.pressed) }
}

fn agent_lines(open: &FirstRun, c: &Colors) -> El {
    let found: Vec<_> = open.agents.found().collect();
    let list = col().mt(step::S1).gap(ROW_GAP);
    if found.is_empty() {
        return list.child(text("No agents found. You can connect one later.").font(ty::LABEL).color(c.ink_muted).wrap());
    }
    let connections = if found.iter().any(|agent| agent.ticked) { "Kelvin will connect to available agents" } else { "Agents on this computer" };
    let list = list.child(text(connections).font(ty::LABEL_STRONG).color(c.ink)).children(found.into_iter().map(|agent| {
        let kept = matches!(agent.seen.link, Link::Different(_)).then(|| text("keeps its own entry").font(ty::LABEL).color(c.ink_muted));
        row().key(format!("first-run-agent-{}", agent.seen.client.id()))
            .gap(step::S4)
            .items_center()
            .child(text(agent.seen.client.name()).font(ty::LABEL_STRONG).color(c.ink).w(AGENT_NAME_W))
            .child(col().grow(1.0).min_w(0.0).child(crate::shell::chrome::cut(text(&agent.config).font(ty::MONO).color(c.ink_muted), &agent.config, crate::shell::chrome::Cut::Middle)).children(kept))
    }));
    let missing_exe = open.agents.exe.is_none().then(|| text("Kelvin's command was not found, so nothing is added to them.").font(ty::LABEL).color(c.warning).wrap());
    list.children(missing_exe)
}

fn ai_step(open: &FirstRun, c: &Colors) -> El {
    let chosen = Use::of(open.ai, open.agent_mode);
    let choices = Use::ALL.map(|wanted| {
        let key = match wanted {
            Use::Agents => "first-run-ai-agents",
            Use::Editor => "first-run-ai-editor",
            Use::Off => "first-run-ai-off",
        };
        choice(c, key, wanted.title(), wanted.words(), chosen == wanted)
            .on_press(move |s: &mut State| s.first_run_use(wanted))
    });
    col().gap(step::S2).child(col().gap(step::S2).role("radiogroup").label("AI in Kelvin").children(choices))
        .children(open.ai.then(|| agent_lines(open, c)))
}

fn tray(c: &Colors, board: &Board) -> El {
    let tray = el().size(boards::TRAY[0], boards::TRAY[1]).center().radius(radius::BUTTON).fill(c.ground).border(stroke::HAIRLINE, c.rule);
    match &board.plate {
        Plate::Drawing => tray,
        Plate::Shown(thumb) => tray.child(el().size(thumb.size[0], thumb.size[1]).pixels(&thumb.pixels).key(format!("first-run-thumb-{}", board.name)).transition(motion::enter_only(motion::SLOW)).role("img").label(format!("{}, top side", board.name))),
        Plate::Missing => tray.child(text("No picture").font(ty::MICRO).color(c.ink_muted)),
        Plate::Denied => tray.child(text("Kelvin cannot read this folder.").font(ty::MICRO).color(c.ink_muted).wrap().px(step::S1H)),
    }
}

fn facts(board: &Board) -> String {
    let Plate::Shown(thumb) = &board.plate else {
        return match board.plate {
            Plate::Denied => "Allow it in System Settings, Privacy and Security, Files and Folders.".to_owned(),
            _ => match &board.source {
                Source::Demo => "Demo".into(),
                Source::User(edited) => edited.clone(),
            },
        };
    };
    let footprints = thumb.facts.footprints;
    let plural = if footprints == 1 { "" } else { "s" };
    let layers = thumb.facts.copper_layers;
    let facts = format!("{footprints} footprint{plural}, {layers} copper layers");
    match &board.source {
        Source::Demo => format!("Demo · {facts}"),
        Source::User(edited) if !edited.is_empty() => format!("{facts}, {edited}"),
        Source::User(_) => facts,
    }
}

fn board_row(c: &Colors, at: usize, board: &Board, on: bool, open_now: bool) -> El {
    let label = match board.source {
        Source::Demo => format!("{} demo", board.name),
        Source::User(_) => board.name.clone(),
    };
    let face = row().key(format!("first-run-board-{at}"))
        .padding(step::S2)
        .gap(step::S3)
        .items_center()
        .radius(radius::PANEL)
        .role("radio")
        .label(label)
        .checked(on)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .focus_ring(2.0, 2.0, c.accent)
        .child(tray(c, board))
        .child(col().grow(1.0).min_w(0.0).child(crate::shell::chrome::cut(text(&board.name).font(ty::BODY_MEDIUM).color(c.ink), &board.name, crate::shell::chrome::Cut::Middle)).child(text(facts(board)).font(ty::LABEL).color(c.ink_muted).wrap().max_lines(3)));
    let face = if open_now { face.on_press(move |s: &mut State| s.first_run_open_demo(at)) } else { face.on_press(move |s: &mut State| s.first_run_pick_board(at)) };
    if on { face.border(stroke::RING, c.ink) } else { face.border(stroke::RING, rune::Color::TRANSPARENT).hover(c.hover).press(c.pressed) }
}

fn boards_step(open: &FirstRun, c: &Colors) -> El {
    col().gap(ROW_GAP)
        .role("radiogroup")
        .label("Open a board")
        .children(open.boards.iter().enumerate().map(|(at, board)| board_row(c, at, board, at == open.chosen, false)))
}

fn failed_step(open: &FirstRun, c: &Colors) -> El {
    col().gap(step::S3).children(open.failures.iter().enumerate().map(|(at, failure)| {
        let file = std::path::Path::new(&failure.file).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let words = if file.is_empty() { format!("{}.", failure.cause) } else { format!("Could not copy {file}: {}.", failure.cause) };
        row().key(format!("first-run-failure-{at}"))
            .gap(step::S2H)
            .pt(step::S3)
            .border_sides([stroke::HAIRLINE, 0.0, 0.0, 0.0], c.rule)
            .child(icon(&glyphs::CIRCLE_X, 14.0).color(c.warning).a11y_hidden())
            .child(
                col().grow(1.0).min_w(0.0)
                    .child(text(&failure.what).font(ty::BODY_MEDIUM).color(c.ink))
                    .child(text(words).font(ty::LABEL).color(c.ink).wrap())
                    .children((!failure.file.is_empty()).then(|| crate::shell::chrome::cut(text(&failure.file).font(ty::MONO).color(c.ink_muted), &failure.file, crate::shell::chrome::Cut::Middle))),
            )
    }))
}

fn demos(open: &FirstRun, c: &Colors) -> El {
    if open.boards.is_empty() {
        return col();
    }
    col().gap(ROW_GAP)
        .child(text("Or look at a demo").font(ty::LABEL_STRONG).color(c.ink_muted))
        .children(open.boards.iter().enumerate().map(|(at, board)| board_row(c, at, board, false, true)))
}

fn gate_column(s: &State, open: &FirstRun, blocked: &Blocked) -> El {
    let c = &s.theme.c;
    let (title, lead, body): (String, String, El) = match blocked {
        Blocked::NoKicad if open.reopened() => (
            "Find KiCad settings".to_owned(),
            "Kelvin found no settings to import. Choose your KiCad settings folder, or cancel to keep working.".to_owned(),
            col(),
        ),
        Blocked::NoKicad if open.requested().is_some() => (
            "Start with defaults".to_owned(),
            "Kelvin found no KiCad settings. You can import them later in Preferences.".to_owned(),
            col(),
        ),
        Blocked::NoKicad => {
            let lead = match &open.installed {
                Some(path) => format!("KiCad at {} has no settings to import yet. Kelvin will use its defaults.", path.display()),
                None => "Open a KiCad project or create one in Kelvin. You can import KiCad settings later in Preferences.".to_owned(),
            };
            ("Open your first project".to_owned(), lead, demos(open, c))
        }
        Blocked::TooNew => {
            let name = open.too_new.first().map_or("KiCad 11.0", |name| name.as_str());
            (format!("{name} was found."), "Kelvin reads settings up to KiCad 10.0. It starts with its own.".to_owned(), demos(open, c))
        }
        Blocked::Unreadable => {
            let (path, cause) = match open.unreadable.first() {
                Some(Problem::Unreadable { path, error }) => (path.display().to_string(), error.clone()),
                _ => (String::new(), String::new()),
            };
            ("We found your KiCad, but cannot read it.".to_owned(), cause, col().child(text(path).font(ty::MONO).color(c.ink_muted).wrap()))
        }
    };
    let error = open.folder_error.then(|| text("That folder holds no KiCad settings.").font(ty::LABEL).color(c.error).mt(step::S3));
    col().key("first-run-gate")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(2.0 * space::ROW_PAD)
        .child(col().key("first-run-gate-content").child(heading(c, &title, &lead)).child(body.mt(LEAD_GAP)).children(error))
}

fn gate_footer(s: &State, open: &FirstRun, blocked: &Blocked) -> El {
    let c = &s.theme.c;
    let (label, left, right): (String, Option<El>, Option<El>) = match blocked {
        _ if open.reopened() || *blocked == Blocked::Unreadable => (
            "Choose KiCad settings folder\u{2026}".to_owned(),
            None,
            Some(if open.reopened() { link(c, "first-run-cancel", "Cancel").on_press(|s: &mut State| s.first_run_cancel()) } else { link(c, "first-run-fresh", "Start fresh").on_press(|s: &mut State| s.first_run_start_fresh()) }),
        ),
        _ if let Some(name) = open.requested() => (
            format!("Continue to {name}"),
            Some(link(c, "first-run-other", "Open another project\u{2026}").on_press(|s: &mut State| s.first_run_gate_open_project())),
            Some(link(c, "first-run-folder", "Find KiCad settings\u{2026}").on_press_tx(|s: &mut State, tx| s.first_run_browse_folder(tx))),
        ),
        _ => (
            "Open a project\u{2026}".to_owned(),
            Some(link(c, "first-run-new", "New project").on_press(|s: &mut State| s.first_run_gate_new_project())),
            Some(link(c, "first-run-folder", "Find KiCad settings\u{2026}").on_press_tx(|s: &mut State, tx| s.first_run_browse_folder(tx))),
        ),
    };
    let label = if open.busy() { "Setting up Kelvin…".to_owned() } else { label };
    let face = primary(c, label, !open.busy()).on_press_tx(|s: &mut State, tx| s.first_run_gate_primary(tx));
    col().key("first-run-footer")
        .pt(step::S3)
        .gap(step::S2)
        .children(improve(s, open))
        .child(face)
        .child(row().h(space::BUTTON_H).mx(ALT_BLEED).items_center().children(left).child(spacer()).children(right))
}

fn report_warning(c: &Colors, words: String) -> El {
    row().gap(step::S2).items_start()
        .child(icon(&glyphs::CIRCLE_X, 14.0).color(c.warning).a11y_hidden())
        .child(text(words).font(ty::LABEL).color(c.ink).wrap().grow(1.0).min_w(0.0))
}

fn report_block(c: &Colors, key: String) -> El {
    col().key(key).gap(step::S1).py(step::S2H).border_sides([0.0, 0.0, stroke::HAIRLINE, 0.0], c.rule)
}

fn report_part_row(c: &Colors, part: Part, files: Option<&[std::path::PathBuf]>, failed: &[&Failed]) -> El {
    let name = rows::part_name(part);
    let mut lines: Vec<El> = Vec::new();
    if let Some(files) = files {
        if !files.is_empty() {
            lines.push(text(format!("{} {}", files.len(), if files.len() == 1 { "file" } else { "files" })).font(ty::LABEL).color(c.ink));
        }
    }
    for failure in failed {
        let file = failure.path.file_name().map_or_else(|| failure.path.display().to_string(), |name| name.to_string_lossy().into_owned());
        lines.push(report_warning(c, format!("Could not copy {file}: {}.", failure.error.trim_end_matches('.'))));
    }
    let tick = el().key(format!("first-run-report-ok-{part:?}")).size(16.0, 16.0).center().a11y_hidden().child(icon(&glyphs::CHECK_SMALL, 16.0).color(c.ink));
    report_block(c, format!("first-run-report-{part:?}"))
        .child(row().items_center().child(text(name).font(ty::BODY_MEDIUM).color(c.ink).grow(1.0).min_w(0.0)).children((files.is_some() && failed.is_empty()).then_some(tick)))
        .children(lines)
}

fn day_of(stamp: &str) -> String {
    LocalTime::parse_backup_stamp(stamp).map_or_else(|| stamp.to_owned(), |at| date::format_date(date::ymd_to_days(at.year, at.month as i32, at.day as i32), "long"))
}

fn report_column(s: &State, ledger: &Ledger) -> El {
    let c = &s.theme.c;
    let mut rows: Vec<El> = Vec::new();
    for part in [Part::Settings, Part::Keys, Part::Colours, Part::Libraries] {
        if !ledger.parts.holds(part) {
            continue;
        }
        let files = ledger.report.brought.iter().find(|(held, _)| *held == part).map(|(_, files)| files.as_slice());
        let failed: Vec<&Failed> = ledger.report.failed.iter().filter(|failure| failure.part == part).collect();
        rows.push(report_part_row(c, part, files, &failed));
        if part == Part::Libraries {
            for cause in &ledger.report.library_failures {
                rows.push(report_warning(c, cause.clone()));
            }
        }
    }
    for (at, missing) in ledger.missing.iter().enumerate() {
        let because = match &missing.because {
            Missing::VariableUnset(name) => format!("Uses ${name}, which is not set."),
            Missing::NotFound => "This folder is not there.".to_owned(),
        };
        rows.push(report_block(c, format!("first-run-report-missing-{at}"))
            .child(text(&missing.nickname).font(ty::BODY_MEDIUM).color(c.ink))
            .child(text(because).font(ty::LABEL).color(c.ink_muted).wrap())
            .child(link(c, &format!("first-run-fix-{at}"), "Fix path").label(format!("Fix path for {}", missing.nickname)).ml(-step::S2H).self_start().on_press(move |s: &mut State| s.first_run_fix_missing(at))));
    }
    if !ledger.report.left.is_empty() {
        rows.push(text(format!("Left in KiCad: {}", ledger.report.left.join(", "))).font(ty::LABEL).color(c.ink).wrap().pt(step::S2H));
    }
    col().key("first-run-report")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(2.0 * space::ROW_PAD)
        .child(col().key("first-run-report-content")
            .child(heading(c, &format!("Brought over from {}.", ledger.source_name), &day_of(&ledger.at)))
            .child(col().key("first-run-report-rows").mt(LEAD_GAP).border_sides([stroke::HAIRLINE, 0.0, 0.0, 0.0], c.rule).children(rows)))
}

fn report_footer(s: &State, open: &FirstRun) -> El {
    let c = &s.theme.c;
    let remove = link(c, "first-run-remove", "Remove what was brought over").on_press(|s: &mut State| s.first_run_remove());
    let again = link(c, "first-run-again", "Bring it over again").on_press(|s: &mut State| s.first_run_report_again());
    col().key("first-run-footer")
        .pt(step::S3)
        .gap(step::S2)
        .child(primary(c, "Done".to_owned(), !open.busy()).on_press(|s: &mut State| s.first_run_report_done()))
        .child(row().h(space::BUTTON_H).mx(ALT_BLEED).items_center().child(remove).child(spacer()).child(again))
}

fn step_column(s: &State, open: &FirstRun, shown: Step, which: Step, lead_gap: f32) -> El {
    let c = &s.theme.c;
    let (title, lead, body) = match which {
        Step::Kicad if matches!(open.entry, super::Entry::Reimport) => ("Import from KiCad", "Kelvin keeps a copy of what it replaces, so you can undo this.", rows::view(s, open)),
        Step::Kicad => ("Import from KiCad", "Your KiCad settings stay unchanged.", rows::view(s, open)),
        Step::Ai => ("Use AI in Kelvin?", "Agents can read your design, run checks and propose edits.", ai_step(open, c)),
        Step::Talk => ("How much detail?", "Choose how agents explain electronics. The design checks stay the same.", talk::step(open, c)),
        Step::Boards if open.reopened() => ("Review setup", "Apply these settings to Kelvin and return to your work.", rows::summary(open, c)),
        Step::Boards if let Some(name) = open.requested() => ("Review setup", name, rows::summary(open, c)),
        Step::Boards => {
            let lead = if !open.has_recent_board { "Kelvin found no recent board." } else { "Your last boards from KiCad. Pick one." };
            ("Open a board.", lead, boards_step(open, c))
        }
        Step::Failed => ("Some of it did not come over.", "The rest is in place. Your KiCad folder is unchanged.", failed_step(open, c)),
    };
    let current = which == shown;
    let column = col().key(format!("first-run-step-{which:?}"))
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .opacity(if current { 1.0 } else { 0.0 })
        .opacity_motion(motion::MODERATE)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(2.0 * space::ROW_PAD)
        .child(col().key(format!("first-run-step-{which:?}-content")).child(heading(c, title, &lead)).child(body.mt(lead_gap)));
    if current { column } else { column.inert().a11y_hidden() }
}

fn primary(c: &Colors, label: String, enabled: bool) -> El {
    let face = row().key("first-run-primary")
        .h(PRIMARY_H)
        .items_center()
        .justify_center()
        .radius(radius::CONTROL)
        .fill(if enabled { c.primary_fill } else { c.active })
        .role(if enabled { "button" } else { "status" })
        .label(&label)
        .focus_ring(2.0, 2.0, c.accent)
        .child(crate::shell::chrome::cut(text(&label).font(ty::BODY_MEDIUM).color(if enabled { c.primary_ink } else { c.ink }), &label, crate::shell::chrome::Cut::Middle));
    if enabled {
        face.cursor(Cursor::Pointer).hover(c.ground.alpha(0.1)).press(c.ground.alpha(0.18)).motion(motion::FAST)
    } else {
        face.disabled(true)
    }
}

fn improve(s: &State, open: &FirstRun) -> Option<El> {
    let c = &s.theme.c;
    let label = "Help improve Kelvin";
    let toggle = Checkbox::new(open.improve).on_toggle(|s: &mut State| s.first_run_improve()).build(&s.theme.kit).key("first-run-improve").label(label);
    let words = col().grow(1.0).min_w(0.0)
        .child(text(label).font(ty::LABEL_STRONG).color(c.ink))
        .child(text("Share only how fast Kelvin runs, what fails and how setup went. Never your designs, file names or prompts.").font(ty::LABEL).color(c.ink_muted).wrap().mt(space::STRIP_GAP))
        .child(text("Basic anonymous counts are on. See Preferences.").font(ty::LABEL).color(c.ink_muted).wrap().mt(step::S2));
    (!open.reopened()).then(|| row().gap(step::S2H).items_start().pb(step::S2).child(toggle).child(words))
}

fn footer(s: &State, open: &FirstRun) -> El {
    if open.report.is_some() {
        return report_footer(s, open);
    }
    if let Some(blocked) = &open.blocked {
        return gate_footer(s, open, blocked);
    }
    let c = &s.theme.c;
    let board = open.board().map(|board| middle(&board.name));
    let label = match open.step {
        Step::Kicad if open.busy() => "Setting up Kelvin…".to_owned(),
        Step::Kicad | Step::Ai | Step::Talk => "Continue".to_owned(),
        Step::Boards | Step::Failed if open.busy() => "Importing settings…".to_owned(),
        Step::Boards if open.reopened() => "Apply settings".to_owned(),
        Step::Boards if let Some(name) = open.requested() => format!("Continue to {name}"),
        Step::Boards => board.map_or_else(|| "Bring it over".to_owned(), |name| format!("Open {name}")),
        Step::Failed if open.everything_failed => "Try again".to_owned(),
        Step::Failed if open.reopened() => "Continue".to_owned(),
        Step::Failed => board.map_or_else(|| "Continue".to_owned(), |name| format!("Open {name}")),
    };
    let back = || Some(link(c, "first-run-back", "Back").on_press(|s: &mut State| s.first_run_back()));
    let fresh = || Some(link(c, "first-run-fresh", "Start fresh").on_press(|s: &mut State| s.first_run_start_fresh()));
    let cancel = || Some(link(c, "first-run-cancel", "Cancel").on_press(|s: &mut State| s.first_run_cancel()));
    let fresh_or_cancel = || if open.reopened() { cancel() } else { fresh() };
    let remove = || Some(link(c, "first-run-remove", "Remove what was brought over").on_press(|s: &mut State| s.first_run_remove()));
    let (left, right): (Option<El>, Option<El>) = match open.step {
        Step::Kicad => ((open.reopened() && open.has_ledger).then(remove).flatten(), fresh_or_cancel()),
        Step::Ai => ((open.first_step() < Step::Ai).then(back).flatten(), None),
        Step::Talk => (back(), None),
        Step::Boards if open.reopened() => (back(), cancel()),
        Step::Boards => (back(), Some(link(c, "first-run-other", "Open another project").on_press_tx(|s: &mut State, tx| s.first_run_browse_project(tx)))),
        Step::Failed => ((!open.everything_failed).then(|| link(c, "first-run-retry", "Try again").on_press(|s: &mut State| s.first_run_retry(true))), fresh_or_cancel()),
    };
    col().key("first-run-footer")
        .pt(step::S3)
        .gap(step::S2)
        .children((open.step == Step::Boards).then(|| improve(s, open)).flatten())
        .child(primary(c, label, !open.busy()).on_press(|s: &mut State| s.first_run_primary(true)))
        .child(row().h(space::BUTTON_H).mx(ALT_BLEED).items_center().children(left).child(spacer()).children(right))
}

fn masthead(c: &Colors, step: Option<(Step, bool)>) -> El {
    let marks = step.map(|(step, talks)| {
        let total = if talks { 4 } else { 3 };
        let lit = match step {
            Step::Kicad => 1,
            Step::Ai => 2,
            Step::Talk => 3,
            Step::Boards | Step::Failed => total,
        };
        row().gap(DOT_GAP).role("img").label(format!("Step {lit} of {total}")).children((0..total).map(move |at| el().key(format!("first-run-dot-{at}")).size(DOT[0], DOT[1]).radius(radius::MARK).fill(if at < lit { c.ink } else { c.pressed }).motion(motion::MODERATE)))
    });
    row().key("first-run-masthead").items_center().child(wordmark(BRAND_W, c.ink)).child(spacer()).children(marks)
}

fn panel(s: &State, open: &FirstRun, [width, height]: [f32; 2]) -> El {
    let c = &s.theme.c;
    let steps = [Step::Kicad, Step::Ai, Step::Talk, Step::Boards, Step::Failed].into_iter().filter(|which| match which {
        Step::Kicad => open.source().is_some(),
        Step::Talk => open.ai,
        Step::Failed => open.step == Step::Failed,
        _ => true,
    });
    let alone = open.blocked.is_some() && open.requested().is_none() && open.boards.is_empty() && !(open.reopened() && s.engine.is_some());
    let x = if alone { ((width - PANEL_W) * 0.5).max(0.0) } else { 0.0 };
    let inset = if alone { ((height - 492.0) * 0.5).max(0.0) } else { 0.0 };
    let extra = ((height - 2.0 * inset - 640.0) / 260.0).clamp(0.0, 1.0);
    let top = 36.0 + extra * 52.0;
    let gap = 24.0 + extra * 20.0;
    let lead_gap = if height < 720.0 { step::S4 } else { LEAD_GAP };
    let area = if open.report.is_some() { "first-run-report".into() } else if open.blocked.is_some() { "first-run-gate".into() } else { format!("first-run-step-{:?}", open.step) };
    let overflow = rune::memo::layout_size(&area).zip(rune::memo::layout_size(&format!("{area}-content"))).is_some_and(|(frame, content)| content[1] > frame[1]);
    let footer = footer(s, open);
    col().key("first-run-panel")
        .pin(Some(x), Some(inset), None, None)
        .h(height - 2.0 * inset)
        .w(PANEL_W)
        .pt(top)
        .px(PAD_SIDE)
        .pb(20.0 + extra * 16.0)
        .fill(if alone { c.ground } else { c.panel })
        .border_sides([0.0, if alone { 0.0 } else { stroke::HAIRLINE }, 0.0, 0.0], c.rule)
        .transition(motion::drawer_aside())
        .role("region")
        .label("Set up Kelvin")
        .child(el().pin(Some(0.0), Some(0.0), Some(0.0), None).h(top).window_drag())
        .child(masthead(c, (open.report.is_none() && open.blocked.is_none()).then_some((open.step, open.ai))))
        .children(open.report.as_ref().map(|ledger| el().key("first-run-report-area").grow(1.0).min_h(0.0).mt(gap).child(report_column(s, ledger))))
        .children((open.report.is_none() && open.blocked.is_some()).then(|| el().key("first-run-gate-area").grow(1.0).min_h(0.0).mt(gap).child(gate_column(s, open, open.blocked.as_ref().expect("blocked")))))
        .children((open.report.is_none() && open.blocked.is_none()).then(move || el().grow(1.0).min_h(0.0).mt(gap).children(steps.map(|which| step_column(s, open, open.step, which, lead_gap)))))
        .child(if overflow { footer.border_sides([stroke::HAIRLINE, 0.0, 0.0, 0.0], c.rule) } else { footer })
}

fn no_drag(_: &mut State, _: &Drag, _: &mut Tx) {}

fn stage(s: &State, open: &FirstRun, width: f32) -> Vec<El> {
    let c = &s.theme.c;
    let area = |key: &str| el().key(key).pin(Some(PANEL_W), Some(0.0), Some(0.0), Some(0.0));
    let mut layers = Vec::new();
    if open.requested().is_some() || (open.reopened() && open.preview.shown.is_none() && s.engine.is_some()) {
        let sheet = s.ui.view == View::Schematic && s.sheets.is_some();
        if sheet || s.board_drawn() {
            let (index, label) = if sheet { (SHEET, "Preview of the schematic") } else { (BOARD, "Preview of the board") };
            let slot = canvas::slot(index, canvases, no_drag).key(format!("canvas{index}")).label(label);
            layers.push(area("first-run-canvas").inert().child(slot));
        }
    }
    let preview = open.preview.shown.is_some();
    let board = open.board().map(|board| board.project.with_extension("kicad_pcb"));
    if preview {
        layers.push(area("first-run-canvas").inert().child(canvas::slot(BOARD, canvases, no_drag).key("canvas0").label("Preview of the board")));
    }
    if preview && open.preview.shown != board {
        layers.push(area("first-run-cover").fill(c.ground).transition(motion::fade(motion::FAST, motion::MODERATE_EXIT)));
    }
    if open.step == Step::Ai && open.ai && s.agent_bar.open {
        let bar = col().key("first-run-agent").pin(Some(PANEL_W), None, Some(0.0), Some(BAR_BOTTOM)).inert().transition(motion::fade(motion::MODERATE, motion::MODERATE_EXIT));
        layers.push(bar.items_center().children(agentbar::onboarding_preview(s, width - PANEL_W - 2.0 * space::EDGE)));
    }
    if open.step == Step::Talk && open.blocked.is_none() && open.report.is_none() {
        layers.push(area("first-run-talk-ground").fill(c.ground).transition(motion::fade(motion::FAST, motion::MODERATE_EXIT)));
        layers.extend(talk::stage(s, open.talk, width - PANEL_W).map(|shown| area("first-run-talk").center().child(shown)));
    }
    layers
}

pub fn view(s: &State, open: &FirstRun, window: [f32; 2]) -> El {
    let shell = el().key("shell").w_full().h_full().fill(s.theme.c.ground).children(stage(s, open, window[0]));
    let controls = panel(s, open, window);
    if open.busy() {
        shell.role("status").label("Setting up Kelvin").child(controls.inert())
    } else {
        shell.child(controls)
    }
}
