use super::*;
use crate::shell::{chrome, frame, icons, parts};
use crate::theme::{radius, space, text as ty};
use rune::{Cursor, El, Key, KeyEvent, col, row, spacer, text};

pub(super) fn button(s: &State, name: impl Into<String>, action: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let c = &s.theme.c;
    let name = name.into();
    row()
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .items_center()
        .radius(radius::BUTTON)
        .role("button")
        .label(name.clone())
        .focusable(true)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .on_press_tx(action)
        .child(text(name).font(ty::LABEL_STRONG).color(c.ink))
}

fn select(s: &mut State, index: usize) {
    if let Some(p) = s.product.as_mut() {
        p.selected = index;
        p.edit = None;
        if !p.marked.is_empty() {
            p.canvas.contact = None;
            p.marked.clear();
            canvas::redraw(s);
        }
    }
}

fn begin(p: &mut Product, i: usize, tx: &mut Tx) {
    let Some(pose) = p.pose() else { return };
    let v = if i < 3 { pose.at[i] } else { pose.turn[i - 3] };
    p.number = rune::TextEdit::new(&v.to_string());
    p.number.set_selection(0, p.number.text.len());
    p.number.focused = true;
    p.edit = Some(i);
    tx.focus_when_shown("asm-number", true);
}

fn commit(s: &mut State) -> bool {
    let Some(p) = s.product.as_mut() else {
        return false;
    };
    let Some(i) = p.edit else { return true };
    let Some(v) = p.number.text.trim().parse::<f64>().ok().filter(|v| v.is_finite()) else {
        p.error = "Enter a finite number.".into();
        return false;
    };
    p.edit = None;
    p.error.clear();
    change(s, |p| {
        if let Some(mut pose) = p.pose() {
            if i < 3 {
                pose.at[i] = v;
            } else {
                pose.turn[i - 3] = v;
            }
            p.set_pose(pose);
        }
    });
    true
}

fn input_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(p) = s.product.as_mut() else {
        return false;
    };
    let Some(i) = p.edit else { return false };
    match ev.key {
        Key::Escape => {
            p.edit = None;
            p.error.clear();
        }
        Key::Enter | Key::Tab => {
            if commit(s)
                && ev.key == Key::Tab
                && let Some(p) = s.product.as_mut()
            {
                begin(p, (i + if ev.mods.shift { 5 } else { 1 }) % 6, tx);
            }
        }
        _ => return false,
    }
    true
}

fn inspector(s: &State, p: &Product) -> El {
    let c = &s.theme.c;
    let a = &p.loaded.assembly;
    let mut list = col().w_full().px(space::ROW_PAD).child(parts::header_bar(
        c,
        text("Assembly").font(ty::BODY_STRONG).color(c.ink),
        button(s, "Add board", choose_board),
    ));
    for (i, b) in a.boards.iter().enumerate() {
        let item = chrome::labeled_tool_button(c, format!("asm-board-{i}"), &icons::LAYERS, &b.id, super::super::layers_panel::WIDTH, p.selected == i)
            .on_press(move |s: &mut State| select(s, i))
            .w_full();
        list = list.child(if i == p.selected { item.fill(c.active) } else { item });
    }
    let mut at = a.boards.len();
    for (index, t) in a.things.iter().enumerate() {
        let count = t.places.len();
        if count == 0 {
            continue;
        }
        if count > 1 {
            let expanded = p.expanded == Some(index);
            list = list.child(
                chrome::labeled_tool_button(
                    c,
                    format!("asm-group-{index}"),
                    &icons::PART,
                    &format!("{}   × {count}", t.name),
                    super::super::layers_panel::WIDTH,
                    expanded,
                )
                .on_press(move |s: &mut State| {
                    if let Some(p) = s.product.as_mut() {
                        p.expanded = (!expanded).then_some(index);
                    }
                })
                .w_full(),
            );
            if !expanded && !(at..at + count).contains(&p.selected) {
                at += count;
                continue;
            }
        }
        for n in 0..count {
            let i = at + n;
            let label = if count == 1 { t.name.clone() } else { t.holes.get(n).map_or_else(|| format!("{} {}", t.id, n + 1), ToString::to_string) };
            let item = chrome::labeled_tool_button(c, format!("asm-part-{i}"), &icons::PART, &label, super::super::layers_panel::WIDTH, p.selected == i)
                .on_press(move |s: &mut State| select(s, i))
                .w_full();
            list = list.child(if i == p.selected { item.fill(c.active) } else { item });
        }
        at += count;
    }
    if let Some(pose) = p.pose() {
        list = list.child(parts::section_heading(c, "Placement").px(space::ROW_PAD).py(space::ROW_PAD));
        for (i, name) in ["X", "Y", "Z", "Turn X", "Turn Y", "Turn Z"].into_iter().enumerate() {
            let v = if i < 3 { pose.at[i] } else { pose.turn[i - 3] };
            let value = if p.edit == Some(i) {
                let input = rune::text_input(&p.number, ty::MONO)
                    .color(c.ink)
                    .key("asm-number")
                    .label(name)
                    .single_line()
                    .grow(1.)
                    .min_w(0.)
                    .caret(c.accent, c.text_selection)
                    .on_edit(|s: &mut State| &mut s.product.as_mut().expect("assembly number belongs to a product").number)
                    .on_input_key(input_key);
                row()
                    .items_center()
                    .grow(1.)
                    .h(space::ROW_H)
                    .px(space::ROW_PAD)
                    .radius(radius::FIELD)
                    .fill(c.well)
                    .border(1., c.accent)
                    .child(input)
                    .child(text(if i < 3 { "mm" } else { "°" }).font(ty::LABEL).color(c.ink_muted))
            } else {
                let label = if i < 3 { mm(v) } else { format!("{}°", crate::shell::model::field_angle(v)) };
                button(s, label.clone(), move |s, tx| {
                    if commit(s)
                        && let Some(p) = s.product.as_mut()
                    {
                        begin(p, i, tx);
                    }
                })
                .key(format!("asm-field-{i}"))
                .label(format!("{name} {label}"))
                .grow(1.)
                .fill(c.hover)
            };
            list = list.child(
                row()
                    .items_center()
                    .gap(space::ROW_PAD)
                    .h(space::PRIMARY_H)
                    .child(text(name).font(ty::LABEL).color(c.ink_muted).w(space::ROW_H * 2.))
                    .child(value),
            );
        }
        if let Some(b) = a.boards.get(p.selected) {
            let path = p.loaded.dir.join(&b.project);
            list = list.child(button(s, "Open board", move |s, _| crate::project_manager::open(s, &path, false)).key("asm-open-board"));
        }
    }
    if p.mode == Mode::Connect && !p.marked.is_empty() {
        list = list.child(parts::section_heading(c, "Connected pins").px(space::ROW_PAD).py(space::ROW_PAD));
        for pin in &p.marked {
            list = list.child(text(pin.clone()).font(ty::MONO).color(c.ink).px(space::ROW_PAD).wrap());
        }
    }
    list
}

fn checks(s: &State, p: &Product) -> El {
    let c = &s.theme.c;
    let mut list = col().w_full().px(space::ROW_PAD).child(parts::header_bar(
        c,
        text("Checks").font(ty::BODY_STRONG).color(c.ink),
        if p.loaded.boards.is_empty() || p.checking.is_some() {
            chrome::disabled_with(button(s, "Run again", |_, _| {}), None)
        } else {
            button(s, "Run again", |s, _| {
                if let Some(p) = s.product.as_mut() {
                    p.start(s.waker.clone())
                }
            })
        },
    ));
    if p.loaded.assembly.boards.is_empty() {
        return list;
    }
    if p.checking.is_some() {
        list = list.child(text(if p.report.findings.is_empty() { "Checking…" } else { "Checking… Previous results" }).font(ty::LABEL).color(c.ink_muted));
    }
    if p.checking.is_none() && p.report.findings.is_empty() && !p.loaded.boards.is_empty() {
        list = list.child(
            row()
                .gap(space::ROW_PAD)
                .items_center()
                .px(space::ROW_PAD)
                .py(space::DIALOG_PAD)
                .child(rune::icon(&icons::CHECKS, space::DIALOG_PAD).color(c.ink))
                .child(text("Wiring and fit are clear").font(ty::BODY_STRONG).color(c.ink)),
        );
    }
    let mut groups = [
        ("Issues", p.report.findings.iter().filter(|f| f.severity != Severity::Unchecked).collect::<Vec<_>>()),
        ("Not checked", p.report.findings.iter().filter(|f| f.severity == Severity::Unchecked).collect()),
        ("Changes since acceptance", p.changes.iter().collect()),
    ];
    if !p.changes.is_empty() {
        groups.rotate_right(1);
    }
    for (title, items) in groups {
        if items.is_empty() {
            continue;
        }
        list = list.child(parts::section_heading(c, format!("{title}   {}", items.len())).px(space::ROW_PAD).py(space::ROW_PAD));
        for (idx, f) in items.into_iter().enumerate() {
            let marks: Vec<_> = f
                .places
                .iter()
                .map(|place| match place {
                    Place::Board(id) | Place::Thing(id) | Place::Link(id) => id.clone(),
                    Place::Part(part) => part.to_string(),
                    Place::Pin(pin) => pin.to_string(),
                })
                .collect();
            let overlap = (f.kind == Kind::Overlap).then_some(f.at).flatten();
            list = list.child(
                row()
                    .key(format!("asm-{title}-{idx}"))
                    .gap(space::ROW_PAD)
                    .w_full()
                    .px(space::ROW_PAD)
                    .py(space::ROW_PAD)
                    .hover(c.hover)
                    .press(c.pressed)
                    .role("button")
                    .focusable(true)
                    .label(f.message.clone())
                    .on_press(move |s: &mut State| {
                        if let Some(p) = s.product.as_mut() {
                            if overlap.is_some() || marks.iter().any(|m| m.parse::<PinRef>().is_ok()) {
                                p.canvas.tilt = true;
                            }
                            p.canvas.contact = overlap;
                            p.marked.clone_from(&marks);
                            p.mode = Mode::Place;
                        }
                        canvas::redraw(s);
                    })
                    .child(
                        rune::el()
                            .size(space::ROW_PAD, space::ROW_PAD)
                            .mt(crate::theme::step::S1)
                            .radius(radius::FULL)
                            .fill(if f.severity == Severity::Error { c.error } else { c.ink_muted }),
                    )
                    .child(text(f.message.clone()).wrap().font(ty::BODY).color(c.ink).min_w(0.).shrink()),
            );
        }
    }
    if p.checking.is_none()
        && (p.loaded.assembly.accepted.is_none() || !p.changes.is_empty())
        && !p.loaded.boards.is_empty()
        && p.report.findings.is_empty()
        && p.error.is_empty()
        && !p.recovery
    {
        list = list
            .child(
                button(s, "Accept revision", |s, _| {
                    change(s, |p| {
                        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs().to_string();
                        p.loaded.assembly.accepted = Some(revision::accept(&p.loaded, &p.report, at));
                    })
                })
                .key("asm-accept")
                .fill(c.raised)
                .border(0.5, c.edge),
            )
            .child(
                text("Use this placement and wiring for future comparisons.").font(ty::LABEL).color(c.ink_muted).wrap().px(space::ROW_PAD).py(space::ROW_PAD),
            );
    }
    list
}

fn panel(s: &State, width: f32, body: El) -> El {
    chrome::panel(&s.theme.c)
        .w(width)
        .h_full()
        .border_sides([0., 0.5, 0., 0.5], s.theme.c.rule)
        .child(chrome::scrolled(col().w_full().grow(1.).min_h(0.)).child(body))
}

pub(in crate::shell) fn page(s: &State, cx: &mut rune::Cx<State>, frame: &frame::Frame, size: [f32; 2]) -> Option<El> {
    let p = s.product.as_ref().filter(|_| !s.manager.shown)?;
    let notices = col().pin(None, None, Some(space::EDGE), Some(90.)).gap(crate::theme::step::S2).items_end().children(crate::update_notice::card(s)).child(super::super::toasts::view(s));
    Some(super::super::overlays::over(view(s, p, cx, frame).child(notices), s, cx, size, false))
}

fn view(s: &State, p: &Product, cx: &rune::Cx<State>, frame: &frame::Frame) -> El {
    let c = &s.theme.c;
    let title = super::super::titlebar::view(s, cx, frame);
    let compact = frame.window[0] < super::super::titlebar::NARROW;
    let left = if compact { space::HEADER_H * 5. } else { super::super::layers_panel::WIDTH };
    let right = if p.hide_checks {
        0.
    } else if compact {
        super::super::layers_panel::WIDTH
    } else {
        super::super::checks::PANEL_W
    };
    let room = frame.window[0] - left - right;
    let mut actions = row().items_center().gap(crate::theme::step::S1);
    for (redo, glyph, label, empty) in [(false, &icons::BACK, "Undo", p.undo.is_empty()), (true, &icons::FORWARD, "Redo", p.redo.is_empty())] {
        let item = chrome::icon_button(c, format!("asm-{label}"), glyph, space::ICON_BUTTON, false)
            .help(label)
            .label(label)
            .on_press(move |s: &mut State| history(s, redo));
        actions = actions.child(if empty { chrome::disabled_with(item, None) } else { item });
    }
    actions = actions
        .child(
            button(s, "Save", |s, _| {
                if commit(s) {
                    save(s);
                }
            })
            .fill(c.raised)
            .border(0.5, c.edge),
        )
        .child(
            chrome::icon_button(c, "asm-close".into(), &rune_kit::glyphs::CLOSE, space::ICON_BUTTON, false)
                .label("Close")
                .help("Close assembly")
                .on_press(|s: &mut State| workspace::close_active(s)),
        );
    let mut middle = col().grow(1.).min_w(0.).h_full().items_center();
    middle = middle.child(
        row()
            .w_full()
            .items_center()
            .px(space::DIALOG_PAD)
            .h(space::HEADER_H)
            .children((!p.loaded.boards.is_empty() && matches!(p.mode, Mode::Place | Mode::Hardware)).then(|| canvas::controls(s, p)))
            .child(spacer())
            .child(actions),
    );
    if p.recovery {
        middle = middle
            .child(button(s, "Recover autosaved assembly", |s, _| {
                if let Some(p) = s.product.as_mut() {
                    p.recovery = false;
                }
                change(s, |p| match Loaded::open(&backup(&p.path)) {
                    Ok(l) => {
                        p.loaded = l;
                        p.recovery = false;
                    }
                    Err(e) => {
                        p.recovery = true;
                        p.error = format!("Cannot recover the copy. {e}");
                    }
                })
            }))
            .child(button(s, "Keep saved assembly", |s, _| {
                if let Some(p) = s.product.as_mut() {
                    p.recovery = false;
                    p.clear_backup();
                }
            }));
    }
    if !p.error.is_empty() {
        middle = middle.child(text(p.error.clone()).font(ty::BODY).color(c.error));
    }
    if p.mode != Mode::Make {
        middle = middle.child(spacer());
    }
    if p.mode == Mode::Make {
        middle = middle.child(make::view(s, p));
    } else if p.mode == Mode::Connect {
        middle = middle.child(canvas::view(s, p, room.min((frame.window[1] * 0.35) * 1.5))).child(connections::view(s, p));
    } else if p.loaded.assembly.boards.is_empty() {
        let opened: Vec<_> = s
            .workspace
            .parked()
            .filter_map(|tab| {
                let engine = tab.engine.as_ref()?;
                let (file, _) = engine.design().board.as_ref()?;
                Some(engine.project.as_ref().map_or_else(|| file.clone(), |project| project.path.clone()))
            })
            .collect();
        let available = !opened.is_empty();
        let use_open = button(s, "Use open boards", move |s, _| {
            for file in &opened {
                add_board(s, file);
            }
            refresh(s);
        });
        middle = middle
            .child(text("Place the first board").font(ty::BODY_STRONG).color(c.ink))
            .child(text("Place boards together and check their wiring and fit.").font(ty::LABEL).color(c.ink_muted).py(space::ROW_PAD))
            .child(button(s, "Choose a KiCad project", choose_board).fill(c.raised).border(0.5, c.edge))
            .child(if available { use_open } else { chrome::disabled_with(use_open, Some("Open a board in another tab first.")) });
    } else {
        middle = middle.child(canvas::view(s, p, room.min((frame.window[1] - frame::BAR_H - space::CONTROL * 3.) * 1.5)));
    }
    let mut palette = row().items_center().gap(crate::theme::step::S1);
    for (name, mode, glyph) in [
        ("Place", Mode::Place, &icons::POINTER),
        ("Connect", Mode::Connect, &icons::WIRE),
        ("Hardware", Mode::Hardware, &icons::PART),
        ("Make", Mode::Make, &icons::PACKAGE),
    ] {
        let item =
            chrome::labeled_tool_button(c, format!("asm-{name}"), glyph, name, space::ROW_H * 4., p.mode == mode).label(name).on_press(move |s: &mut State| {
                if let Some(p) = s.product.as_mut() {
                    p.mode = mode;
                }
            });
        palette = palette.child(if mode != Mode::Place && p.loaded.boards.is_empty() { chrome::disabled_with(item, None) } else { item });
    }
    middle = middle.child(spacer()).child(chrome::surface(c).px(crate::theme::step::S1).py(crate::theme::step::S1).child(palette)).pb(space::DIALOG_PAD);
    let body = row()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(panel(s, left, if p.mode == Mode::Hardware { hardware::menu(s, p) } else { inspector(s, p) }))
        .child(middle)
        .children((!p.hide_checks).then(|| panel(s, right, checks(s, p))));
    col()
        .key("shell")
        .w_full()
        .h_full()
        .fill(c.ground)
        .child(body.mt(frame::BAR_H + workspace::tab_strip::height(s)))
        .child(title)
        .children(workspace::tab_strip::view(s, frame))
}

fn everywhere(action: crate::shell::keymap::Action) -> bool {
    use crate::shell::keymap::Action;
    matches!(action, Action::AgentWorkspace | Action::Palette | Action::OpenPreferences | Action::Hotkeys | Action::QuitEditor | Action::OpenProject | Action::NewProject | Action::CloseProject)
}

pub(in crate::shell) const NOT_HERE: &str = "Open a board first.";
pub(in crate::shell) const SUGGESTED: [crate::shell::keymap::Action; 8] = {
    use crate::shell::keymap::Action;
    [Action::Save, Action::ToggleChecks, Action::AgentWorkspace, Action::NewAssembly, Action::OpenProject, Action::NewProject, Action::BrowseProject, Action::OpenPreferences]
};

pub(in crate::shell) fn offers(action: crate::shell::keymap::Action) -> bool {
    use crate::shell::keymap::Action;
    everywhere(action)
        || SUGGESTED.contains(&action)
        || matches!(
            action,
            Action::NewTab | Action::NextTab | Action::PreviousTab | Action::OpenDemoProject | Action::About | Action::WhatsNew | Action::ReportBug | Action::GettingStarted | Action::HelpOnline | Action::GetInvolved | Action::Donate
                | Action::AppearanceLight | Action::AppearanceDark | Action::SwitchKeymap | Action::WorkLikeKicad | Action::WorkLikeKelvin | Action::ComingFromKicad | Action::TurnAiOn | Action::TurnAiOff | Action::ConnectAgentOutside
        )
}

pub(in crate::shell) fn key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    use crate::shell::keymap::Action;
    let typing = s.product.as_ref().is_some_and(|p| p.edit.is_some()) && !ev.mods.ctrl && !ev.mods.cmd;
    if !typing && let Some(action) = s.keymap.actions(ev, tx, s.area()).into_iter().find(|action| *action != Action::Save && offers(*action)) {
        tx.instant();
        s.run(action);
        return true;
    }
    let Some(p) = s.product.as_mut() else {
        return false;
    };
    if ev.mods.ctrl || ev.mods.cmd {
        let letter = match &ev.key {
            Key::Command(c) => *c,
            Key::Text(t) if t.len() == 1 => t.as_bytes()[0] as char,
            Key::Tab => {
                workspace::step(s, !ev.mods.shift);
                return true;
            }
            _ => return false,
        };
        match letter.to_ascii_lowercase() {
            's' => {
                if commit(s) {
                    save(s);
                }
            }
            'z' => history(s, ev.mods.shift),
            'y' => history(s, true),
            _ => return false,
        }
    } else if p.edit.is_some() {
        return input_key(s, ev, tx);
    } else {
        let step = if ev.mods.shift { 1. } else { 0.1 };
        match &ev.key {
            Key::Left | Key::Right | Key::Up | Key::Down => change(s, |p| {
                if let Some(mut pose) = p.pose() {
                    match ev.key {
                        Key::Left => pose.at[0] -= step,
                        Key::Right => pose.at[0] += step,
                        Key::Up => pose.at[1] += step,
                        _ => pose.at[1] -= step,
                    }
                    p.set_pose(pose);
                }
            }),
            Key::Text(t) if t.eq_ignore_ascii_case("b") => choose_board(s, tx),
            Key::Text(t) if t.eq_ignore_ascii_case("c") => p.mode = Mode::Connect,
            Key::Text(t) if t.eq_ignore_ascii_case("h") => p.mode = Mode::Hardware,
            Key::Text(t) if t.eq_ignore_ascii_case("m") => p.mode = Mode::Make,
            Key::Text(t) if t.eq_ignore_ascii_case("p") => p.mode = Mode::Place,
            Key::Text(t) if p.pose().is_some() && ["x", "y", "z"].contains(&t.to_lowercase().as_str()) => {
                let axis = match t.to_lowercase().as_str() {
                    "x" => 0,
                    "y" => 1,
                    _ => 2,
                };
                begin(p, axis + if ev.mods.shift { 3 } else { 0 }, tx);
            }
            Key::Escape => {
                p.mode = Mode::Place;
                p.first = None;
                p.canvas.contact = None;
                p.marked.clear();
                canvas::redraw(s);
            }
            Key::Text(t) if t.eq_ignore_ascii_case("i") && p.mode == Mode::Connect => connections::import(s, tx),
            _ => return false,
        }
    }
    true
}
