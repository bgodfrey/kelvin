// Port of KiCad 10.0.8 pcbnew/drc/rule_editor/panel_drc_rule_editor_base.cpp, panel_drc_group_header.cpp, drc_re_condition_group_panel.cpp, the overlay panels of pcbnew/drc/rule_editor/ and common/dialogs/rule_editor_dialog_base.cpp: the fields, labels and buttons of the dialog in Kelvin's look.

use kelvin_engine::libeval::dsn::{DsnLexer, Tok};
use kelvin_engine::libeval::units::EdaUnits;
use kelvin_engine::pcb::drc::rule_editor::condition::{BoolOperator, ConditionType, ObjectTarget};
use kelvin_engine::pcb::drc::rule_editor::constraint_data::ViaStyleType;
use kelvin_engine::pcb::drc::rule_editor::enums::ConstraintName;
use kelvin_engine::pcb::drc::rule_editor::rule_tree::{Target, TreeNode, is_read_only};
use rune::{Color, Cursor, El, GrowthSpec, TextEdit, Tx, col, el, row, spacer, text};
use rune::{Span, text_input};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, IconButton, IconButtonVariant, Select, SelectAppearance, TextArea, TextInput};

use super::bitmaps;
use super::draft::{Problem, Unit, text_fields};
use super::{Draft, Fields, Matches, Prompt, RowDraft, RuleEditor, TITLE, draft_mut, edited, editor, switch_time_domain};
use crate::setup::fields::units_label;
use crate::shell::chrome::{Cut, glide, hovered};
use crate::shell::dialog_shell;
use crate::shell::{List, State, icons, parts};
use crate::theme::{Colors, radius, size, space, step, stroke, text as ty};

const WIDTH: f32 = 980.0;
const HEIGHT: f32 = 680.0;
const TREE_W: f32 = 290.0;
const INDENT: f32 = 14.0;
const PROMPT_W: f32 = 420.0;

fn labelled(c: &Colors, label: &str, field: El) -> El {
    let label = text(label).font(ty::LABEL).color(c.ink_muted).w(size::COLUMN_XL).wrap();
    parts::field_row(label, field, false).min_h(space::ROW_H)
}

fn error_line(c: &Colors, words: impl Into<String>) -> El {
    text(words).font(ty::LABEL).color(c.error).wrap_anywhere().role("status")
}

fn toggle_menu(s: &mut State, key: &str) {
    let e = editor(s);
    e.menu = if e.menu.as_deref() == Some(key) { None } else { Some(key.to_owned()) };
}

#[allow(clippy::too_many_arguments)]
fn choice(
    e: &RuleEditor,
    key: String,
    options: &[&str],
    current: &str,
    width: f32,
    label: &str,
    disabled: bool,
    layer: &mut Vec<El>,
    pick: impl Fn(&mut State, usize) + Clone + 'static,
) -> El {
    let options_owned: Vec<String> = options.iter().map(|o| (*o).to_owned()).collect();
    let open = e.menu.as_deref() == Some(key.as_str());
    let toggle_key = key.clone();
    Select::new(key.clone(), options)
        .appearance(SelectAppearance::Field)
        .width(width)
        .current(Some(current))
        .label(label.to_owned())
        .open(open)
        .disabled(disabled)
        .on_toggle(move |s: &mut State| toggle_menu(s, &toggle_key))
        .on_close(|s: &mut State| editor(s).menu = None)
        .on_choose(move |s: &mut State, chosen, _| {
            editor(s).menu = None;
            if let Some(index) = options_owned.iter().position(|o| o == chosen) {
                pick(s, index);
                edited(s);
            }
        })
        .build(&e.kit, layer)
}

fn text_field_mut(fields: &mut Fields, index: usize) -> &mut TextEdit {
    match fields {
        Fields::Numeric { value, .. } => value,
        Fields::AbsoluteLength { opt, tolerance, .. } => &mut [opt, tolerance][index].edit,
        Fields::MatchedLength { opt, tolerance, max_skew, .. } => &mut [opt, tolerance, max_skew][index].edit,
        Fields::TextHeight { height, thickness } => &mut [height, thickness][index].edit,
        Fields::RoutingWidth { opt, tolerance } => &mut [opt, tolerance][index].edit,
        Fields::DiffPair { opt_width, width_tolerance, opt_gap, gap_tolerance, max_uncoupled } => {
            &mut [opt_width, width_tolerance, opt_gap, gap_tolerance, max_uncoupled][index].edit
        }
        Fields::ViaStyle { min_diameter, max_diameter, min_hole, max_hole, .. } => &mut [min_diameter, max_diameter, min_hole, max_hole][index].edit,
        Fields::Custom { text } => text,
        Fields::Orientation { .. } | Fields::PermittedLayers { .. } | Fields::ViasUnderSmd { .. } | Fields::Bool { .. } => {
            unreachable!("a panel without text fields")
        }
    }
}

fn check_boxes(fields: &Fields) -> Vec<(&'static str, bool)> {
    match fields {
        Fields::AbsoluteLength { time_domain, .. } => vec![("Time domain (ps)", *time_domain)],
        Fields::MatchedLength { within_diff_pairs, .. } => vec![("Within diff pairs", *within_diff_pairs)],
        Fields::Orientation { allowed, all } => {
            vec![("Allow 0\u{b0}", allowed[0]), ("Allow 90\u{b0}", allowed[1]), ("Allow 180\u{b0}", allowed[2]), ("Allow 270\u{b0}", allowed[3]), ("Allow All", *all)]
        }
        Fields::PermittedLayers { top, bottom } => vec![("Allow top Layer", *top), ("Allow bottom Layer", *bottom)],
        Fields::ViasUnderSmd { disallow } => vec![
            ("Disallow Through Via", disallow[0]),
            ("Disallow Micro Via", disallow[1]),
            ("Disallow Blind Via", disallow[2]),
            ("Disallow Buried Via", disallow[3]),
        ],
        Fields::Bool { value } => vec![("Disallow", *value)],
        _ => Vec::new(),
    }
}

fn toggle_check(fields: &mut Fields, index: usize, units: EdaUnits) {
    match fields {
        Fields::AbsoluteLength { .. } => switch_time_domain(fields, units),
        Fields::MatchedLength { within_diff_pairs, .. } => *within_diff_pairs = !*within_diff_pairs,
        Fields::Orientation { allowed, all } if index == 4 => {
            *all = !*all;
            *allowed = [*all; 4];
        }
        Fields::Orientation { allowed, all } => {
            allowed[index] = !allowed[index];
            *all = allowed.iter().all(|&a| a);
        }
        Fields::PermittedLayers { top, bottom } => {
            let flag = if index == 0 { top } else { bottom };
            *flag = !*flag;
        }
        Fields::ViasUnderSmd { disallow } => disallow[index] = !disallow[index],
        Fields::Bool { value } => *value = !*value,
        _ => {}
    }
}

const VIA_TYPES: [(&str, ViaStyleType); 5] = [
    ("Any", ViaStyleType::Any),
    ("Through", ViaStyleType::Through),
    ("Micro", ViaStyleType::Micro),
    ("Blind", ViaStyleType::Blind),
    ("Buried", ViaStyleType::Buried),
];

fn rule_spans(c: &Colors, source: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut base = 0;
    for line in source.split_inclusive('\n') {
        let code = line.trim_end();
        if code.trim_start().starts_with('#') {
            spans.push(Span::new(base, base + code.len()).color(c.ink_muted).italic());
        } else {
            let mut lexer = DsnLexer::new(code, "Rule text");
            let mut last: Option<(usize, Color)> = None;
            while let Ok(token) = lexer.next_tok() {
                let at = if token == Tok::Eof { code.len() } else { lexer.cur_offset() as usize - 1 };
                if let Some((start, color)) = last {
                    let end = start + code[start..at].trim_end().len();
                    spans.push(Span::new(base + start, base + end).color(color));
                }
                last = match token {
                    Tok::Eof => break,
                    Tok::Keyword(_) => Some((at, c.bus)),
                    Tok::Number | Tok::Str | Tok::Symbol => Some((at, c.wire)),
                    _ => Some((at, c.ink_muted)),
                };
            }
        }
        base += line.len();
    }
    spans
}

fn custom_editor(c: &Colors, e: &RuleEditor, d: &Draft, edit: &TextEdit, problem: Option<&Problem>) -> El {
    let mut spans = rule_spans(c, &edit.text);
    let diagnostic = if let Some(Problem::Syntax(line, message)) = problem {
        let range = edit.line_range(*line - 1);
        spans.push(Span::new(range.start, range.end).underline(c.error));
        let show_excerpt = range.end != edit.text.len();
        let excerpt = &edit.text[range];
        Some(col().gap(step::HALF)
            .children((show_excerpt && !excerpt.is_empty()).then(|| text(excerpt).font(ty::MONO).color(c.ink).wrap_anywhere()))
            .child(error_line(c, format!("Line {line}: {message}"))))
    } else {
        None
    };
    let input = text_input(edit, ty::MONO)
        .key("rule-custom-text")
        .label("Rule text")
        .color(c.ink)
        .spans(spans)
        .caret(c.ink, c.active)
        .wrap_anywhere()
        .w_full()
        .min_h(ty::MONO.line_px() * 4.0)
        .invalid(diagnostic.is_some())
        .read_only(d.read_only);
    let input = if d.read_only {
        input.disabled(true)
    } else {
        input.on_edit(|s: &mut State| text_field_mut(&mut draft_mut(s).fields, 0))
            .on_input_change(|s: &mut State, _| edited(s))
            .on_submit(|s: &mut State, _| {
                text_field_mut(&mut draft_mut(s).fields, 0).insert("\n");
                edited(s);
            })
    };
    let border = if diagnostic.is_some() { c.error } else { c.rule };
    let field = col()
        .w_full()
        .padding(step::S2)
        .radius(radius::ROW)
        .fill(c.well)
        .border(stroke::HAIRLINE, border)
        .focus_within_ring(stroke::RING, space::RING_GAP, c.focus_ring)
        .child(input);
    let body = col().gap(step::S1).child(parts::section_heading(c, "Rule text")).child(field).children(diagnostic);
    if d.read_only {
        return body;
    }
    const CLEARANCE: &str = "(constraint clearance (min 0.3mm))";
    const OUTER_WIDTH: &str = "(layer outer)\n(constraint track_width (min 0.25mm))";
    const VIA_LIMIT: &str = "(constraint via_count (max 4))";
    let examples = [
        ("Keep copper 0.3 mm apart", CLEARANCE),
        ("Set a minimum track width on outer layers", OUTER_WIDTH),
        ("Limit each net to four vias", VIA_LIMIT),
    ];
    body.child(parts::section_heading(c, "Examples").pt(step::S3))
        .children(examples.into_iter().enumerate().map(|(index, (title, code))| {
            let copy = Button::new("Copy")
                .variant(ButtonVariant::Ghost)
                .help(format!("Copy example: {title}"))
                .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(code))
                .build(&e.kit)
                .key(format!("rule-example-{index}"));
            row().items_center().gap(step::S2).py(step::S1)
                .child(col().grow(1.0).min_w(0.0).gap(step::HALF)
                    .child(text(title).font(ty::LABEL_STRONG).color(c.ink).wrap())
                    .child(text(code).font(ty::MONO).color(c.ink).spans(rule_spans(c, code)).wrap_anywhere()))
                .child(copy)
        }))
}

fn constraint_fields(c: &Colors, e: &RuleEditor, d: &Draft, layer: &mut Vec<El>, problem: Option<&Problem>) -> El {
    if let Fields::Custom { text } = &d.fields {
        return custom_editor(c, e, d, text, problem);
    }
    let k = &e.kit;
    let mut body = col().gap(step::S1).w(size::COLUMN_XL + step::S3 + size::COLUMN_L);
    if matches!(d.fields, Fields::Numeric { .. }) && matches!(problem, Some(Problem::Field(..))) {
        body = body.pt(ty::LABEL.line_px() + step::S1);
    }
    for (index, (label, edit, unit)) in text_fields(&d.fields, &d.title).into_iter().enumerate() {
        let units = match unit {
            Unit::Length => Some(units_label(e.units)),
            Unit::Time => Some("ps"),
            Unit::Count => None,
        };
        let error = match problem {
            Some(Problem::Field(at, message)) if *at == index => Some(*message),
            _ => None,
        };
        let input = TextInput::new(edit)
            .width(Some(size::COLUMN_L))
            .height(space::FIELD_H)
            .label(label)
            .description(error.or(units).unwrap_or_default())
            .invalid(error.is_some())
            .disabled(d.read_only)
            .on_edit(move |s: &mut State| text_field_mut(&mut draft_mut(s).fields, index))
            .on_change(|s: &mut State, _| edited(s))
            .text_style(ty::FIGURE);
        let input = match units {
            Some(unit) => input.trailing(text(unit).font(ty::LABEL).color(c.ink_muted)),
            None => input,
        };
        let input = input.build(k).key(format!("rule-field-{index}"));
        body = body.child(labelled(c, label, input)).children(error.map(|message| error_line(c, message).self_end()));
    }
    if let Fields::ViaStyle { via_type, .. } = &d.fields {
        let current = VIA_TYPES.iter().find(|(_, t)| t == via_type).map_or("Any", |(name, _)| name);
        let names: Vec<&str> = VIA_TYPES.iter().map(|(name, _)| *name).collect();
        let select = choice(e, "rule-via-type".into(), &names, current, size::COLUMN_L, "Via type", d.read_only, layer, |s, index| {
            if let Fields::ViaStyle { via_type, .. } = &mut draft_mut(s).fields {
                *via_type = VIA_TYPES[index].1;
            }
        });
        body = body.child(labelled(c, "Via type", select));
    }
    for (index, (label, checked)) in check_boxes(&d.fields).into_iter().enumerate() {
        let units = e.units;
        let check = Checkbox::new(checked)
            .label(label)
            .disabled(d.read_only)
            .on_toggle(move |s: &mut State| {
                toggle_check(&mut draft_mut(s).fields, index, units);
                edited(s);
            })
            .build(k)
            .key(format!("rule-check-{index}"));
        body = body.child(check);
    }
    if let Some(Problem::Constraint(message)) = problem {
        body = body.child(error_line(c, message.clone()));
    }
    row().items_center().flex_wrap().gap(10.0).child(body).children(bitmaps::illustration(e, d, c.ink))
}

fn condition_row(e: &RuleEditor, d: &Draft, index: usize, r: &RowDraft, layer: &mut Vec<El>) -> El {
    let k = &e.kit;
    let ops: Vec<&str> = BoolOperator::ALL.iter().map(|op| op.label()).collect();
    let targets: Vec<&str> = ObjectTarget::ALL.iter().map(|t| t.label()).collect();
    let kinds: Vec<&str> = ConditionType::ALL.iter().map(|t| t.label()).collect();
    let mut line = row().gap(6.0).items_center().flex_wrap();
    if index > 0 {
        line = line.child(choice(e, format!("rule-cond-op-{index}"), &ops, r.op.label(), 96.0, "Operator", d.read_only, layer, move |s, pick| {
            draft_mut(s).rows[index].op = BoolOperator::ALL[pick];
        }));
    }
    if d.two_objects {
        line = line.child(choice(e, format!("rule-cond-target-{index}"), &targets, r.target.label(), 104.0, "Object", d.read_only, layer, move |s, pick| {
            draft_mut(s).rows[index].target = ObjectTarget::ALL[pick];
        }));
    }
    line = line.child(choice(e, format!("rule-cond-kind-{index}"), &kinds, r.kind.label(), 132.0, "Condition", d.read_only, layer, move |s, pick| {
        draft_mut(s).rows[index].choose(ConditionType::ALL[pick]);
    }));
    let listed = match r.kind {
        ConditionType::Net => Some(&e.choices.nets),
        ConditionType::Netclass => Some(&e.choices.netclasses),
        ConditionType::WithinArea => Some(&e.choices.areas),
        ConditionType::Any | ConditionType::Custom => None,
    };
    if let Some(listed) = listed {
        let mut names: Vec<&str> = listed.iter().map(String::as_str).collect();
        if !r.value.text.is_empty() && !names.contains(&r.value.text.as_str()) {
            names.insert(0, r.value.text.as_str());
        }
        let owned: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        line = line.child(choice(e, format!("rule-cond-value-{index}"), &names, &r.value.text, 240.0, r.kind.label(), d.read_only, layer, move |s, pick| {
            draft_mut(s).rows[index].value = TextEdit::new(owned[pick].clone());
        }));
    }
    if d.rows.len() > 1 && !d.read_only {
        line = line.child(spacer()).child(
            IconButton::new(&icons::REMOVE)
                .variant(IconButtonVariant::Ghost)
                .label("Remove this condition")
                .help("Remove this condition")
                .on_press(move |s: &mut State| {
                    draft_mut(s).rows.remove(index);
                    edited(s);
                })
                .build(k),
        );
    }
    let custom = (r.kind == ConditionType::Custom).then(|| {
        TextArea::new(&r.value)
            .rows(3)
            .width(None)
            .label("Custom Query")
            .disabled(d.read_only)
            .on_edit(move |s: &mut State| &mut draft_mut(s).rows[index].value)
            .on_change(|s: &mut State, _| edited(s))
            .build(k)
            .key(format!("rule-cond-query-{index}"))
    });
    col().key(format!("rule-cond-{index}")).gap(6.0).child(line).children(custom)
}

fn conditions(c: &Colors, e: &RuleEditor, d: &Draft, layer: &mut Vec<El>) -> El {
    let rows: Vec<El> = d.rows.iter().enumerate().map(|(index, r)| condition_row(e, d, index, r, layer)).collect();
    let add = (!d.read_only).then(|| {
        Button::new("Add condition")
            .icon(&icons::ADD)
            .variant(ButtonVariant::Ghost)
            .help("Add another condition")
            .on_press_tx(|s: &mut State, tx| {
                let index = draft_mut(s).rows.len();
                draft_mut(s).rows.push(RowDraft::new(BoolOperator::And, ObjectTarget::ObjectA, ConditionType::Any, TextEdit::new("")));
                edited(s);
                tx.scroll_into_view(format!("rule-cond-{index}"));
            })
            .build(&e.kit)
    });
    col().gap(step::S2).child(parts::section_heading(c, "Where this applies:")).children(rows).children(add.map(|a| row().child(a)))
}

fn rule_panel(s: &State, e: &RuleEditor, d: &Draft, layer: &mut Vec<El>, problem: Option<&Problem>) -> El {
    let c = &s.theme.c;
    let k = &e.kit;
    let name = TextInput::new(&d.name)
        .width(None)
        .height(space::FIELD_H)
        .text_style(ty::LABEL)
        .label("Name")
        .invalid(matches!(problem, Some(Problem::Name(_))))
        .disabled(d.read_only)
        .on_edit(|s: &mut State| &mut draft_mut(s).name)
        .on_change(|s: &mut State, _| edited(s))
        .build(k)
        .key("rule-name")
        .grow(1.0)
        .min_w(0.0);
    let comment = TextInput::new(&d.comment)
        .width(None)
        .height(space::FIELD_H)
        .text_style(ty::LABEL)
        .label("Comment")
        .disabled(d.read_only)
        .on_edit(|s: &mut State| &mut draft_mut(s).comment)
        .on_change(|s: &mut State, _| edited(s))
        .build(k)
        .key("rule-comment")
        .grow(1.0)
        .min_w(0.0);
    let custom = d.panel == ConstraintName::CustomRule || d.read_only;
    let read_only = d.read_only.then(|| {
        text("KiCad's rule editor has no panel for this rule. Kelvin shows the rule as the file holds it and saves it unchanged.")
            .font(ty::LABEL)
            .color(c.ink_muted)
            .wrap()
    });
    let layers = (d.selector.shown() && !custom).then(|| {
        let labels = super::board(s).map(|b| d.selector.labels(b)).unwrap_or_default();
        let names: Vec<&str> = labels.iter().map(String::as_str).collect();
        let current = names.get(d.layer).copied().unwrap_or("Any");
        let select = choice(e, "rule-layer".into(), &names, current, 220.0, "Layer", d.read_only, layer, |s, index| draft_mut(s).layer = index);
        labelled(c, "Layer", select)
    });
    let help = Button::new("Syntax help")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .on_press(|s: &mut State| s.open_syntax_help(crate::syntax_help::Document::DrcRules))
        .build(k)
        .key("rule-syntax-help");
    let header = row().items_center().gap(step::S2)
        .child(text(d.title.clone()).font(ty::BODY_STRONG).color(c.ink).grow(1.0).min_w(0.0).wrap())
        .child(help);
    let mut details = col().gap(step::S1).child(header).children(read_only).child(labelled(c, "Name", name));
    if let Some(Problem::Name(message)) = problem {
        details = details.child(error_line(c, *message));
    }
    col()
        .key(format!("rule-panel-{}", d.id))
        .w_full()
        .gap(14.0)
        .child(details.child(labelled(c, "Comment", comment)))
        .child(constraint_fields(c, e, d, layer, problem))
        .children((!custom).then(|| conditions(c, e, d, layer).children(layers)))
}

fn group_panel(s: &State, e: &RuleEditor, node: Option<TreeNode>) -> El {
    let c = &s.theme.c;
    let rows = e.tree.group_rows(node);
    let title = node.map_or("Design Rules", |n| n.name);
    let header = row()
        .h(space::ROW_H)
        .gap(12.0)
        .items_center()
        .border_sides([0.0, 0.0, 0.5, 0.0], c.rule)
        .child(text("Rule type").font(ty::MICRO).color(c.ink_muted).w(220.0))
        .child(text("Rule name").font(ty::MICRO).color(c.ink_muted).w(220.0))
        .child(text("Comment").font(ty::MICRO).color(c.ink_muted).grow(1.0).min_w(0.0));
    if rows.is_empty() {
        let message = match node {
            _ if e.tree.rules.is_empty() => format!(
                "{} has no custom rules yet. Choose a constraint in the tree, then press the plus button below the tree.",
                if e.file.is_empty() { "The board" } else { e.file.as_str() }
            ),
            Some(TreeNode { panel: Some(_), name, .. }) => format!("No {} rules yet. Press the plus button below the tree to add one.", name.to_lowercase()),
            _ => "No rules in this group yet. Choose a constraint in the tree, then press the plus button below the tree.".to_string(),
        };
        return col()
            .gap(8.0)
            .child(text(title).font(ty::BODY_STRONG).color(c.ink))
            .child(text(message).font(ty::BODY).color(c.ink_muted).max_w(480.0).wrap());
    }
    let count = rows.len();
    let body = col().key("rule-group-rows").growth(GrowthSpec::default()).virtual_rows(
        count,
        space::ROW_H,
        |_: &State, i| format!("rule-group-{i}").into(),
        move |s: &State, i| {
            let c = &s.theme.c;
            let Some(r) = rows.get(i) else { return el() };
            row()
                .h(space::ROW_H)
                .gap(12.0)
                .items_center()
                .child(Cut::Tail.text(r.rule_type).font(ty::LABEL).color(c.ink_muted).w(220.0).max_lines(1))
                .child(Cut::Middle.text(r.rule_name.clone()).font(ty::LABEL).color(c.ink).w(220.0).max_lines(1))
                .child(Cut::Tail.text(r.comment.clone()).font(ty::LABEL).color(c.ink_muted).grow(1.0).min_w(0.0).max_lines(1))
        },
    );
    col().gap(12.0).child(text(title).font(ty::BODY_STRONG).color(c.ink)).child(header).child(body)
}

fn tree_row(s: &State, i: usize) -> El {
    let c = &s.theme.c;
    let e = s.rule_editor.as_ref().expect("the rule editor is open");
    let Some(r) = e.rows.get(i) else { return el() };
    let target = r.target;
    let selected = e.selected == Some(target);
    let (font, color, marker) = match target {
        Target::Node(TreeNode { panel: None, .. }) => (ty::LABEL_STRONG, c.ink_muted, None),
        Target::Node(_) => (ty::LABEL, c.ink, None),
        Target::Rule(id) => {
            let pending = e.drafts.get(&id).is_some_and(|d| d.edited) || e.tree.rule(id).is_some_and(|rule| rule.data.base.is_new);
            (ty::LABEL, c.ink, pending.then_some(c.accent))
        }
    };
    let label = match target {
        Target::Rule(id) => e.drafts.get(&id).filter(|d| d.edited).map_or_else(|| r.label.clone(), |d| d.name.text.clone()),
        Target::Node(_) => r.label.clone(),
    };
    let count = match target {
        Target::Node(TreeNode { panel: Some(panel), .. }) => {
            let n = e.tree.rules.iter().filter(|(_, rule)| rule.panel_type == panel).count();
            (n > 0).then(|| text(n.to_string()).font(ty::FIGURE).color(c.ink))
        }
        _ => None,
    };
    let read_only = matches!(target, Target::Node(TreeNode { panel: Some(panel), .. }) if is_read_only(panel));
    row()
        .h(space::ROW_H)
        .pl(space::ROW_PAD + r.depth as f32 * INDENT)
        .pr(space::ROW_PAD)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if selected { c.active } else { Color::TRANSPARENT })
        .cursor(Cursor::Pointer)
        .press(c.pressed)
        .role("treeitem")
        .label(label.clone())
        .on_press(move |s: &mut State| s.select_rule_target(Some(target)))
        .child(Cut::Tail.text(label).font(font).color(if read_only { c.ink_muted } else { color }).max_lines(1).min_w(0.0).shrink())
        .children(marker.map(|m| el().size(6.0, 6.0).radius(radius::FULL).fill(m)))
        .child(spacer())
        .children(count)
}

fn reveal(s: &State, tx: &mut Tx) {
    if let Some(Target::Rule(id)) = s.rule_editor.as_ref().and_then(|e| e.selected) {
        tx.scroll_into_view(format!("rule-tree-rule-{id}"));
    }
}

fn tree(s: &State, e: &RuleEditor, c: &Colors) -> El {
    let k = &e.kit;
    let filter = TextInput::new(&e.filter)
        .placeholder("Type filter text")
        .label("Filter rules")
        .leading_icon(&rune_kit::glyphs::SEARCH)
        .width(None)
        .on_edit(|s: &mut State| &mut editor(s).filter)
        .on_change(|s: &mut State, _| editor(s).refresh_rows())
        .build(k)
        .key("rule-filter");
    let count = e.rows.len();
    let hover = hovered(s, List::RuleEditor);
    let rows = col().key("rule-tree-rows").growth(GrowthSpec::default()).virtual_rows(
        count,
        space::ROW_H,
        |s: &State, i| {
            let e = s.rule_editor.as_ref().expect("the rule editor is open");
            match e.rows.get(i).map(|r| r.target) {
                Some(Target::Rule(id)) => format!("rule-tree-rule-{id}").into(),
                Some(Target::Node(node)) => format!("rule-tree-node-{}", node.name).into(),
                None => format!("rule-tree-{i}").into(),
            }
        },
        tree_row,
    );
    let list = crate::shell::chrome::scrolled(col().key("rule-tree").grow(1.0).min_h(0.0).px(radius::SHEET_INSET)).child(glide(List::RuleEditor, hover, space::ROW_H, count, [rows], c));
    let can_add = match e.selected {
        Some(Target::Node(TreeNode { panel: Some(panel), .. })) => !is_read_only(panel),
        Some(Target::Rule(id)) => e.tree.rule(id).is_some_and(|rule| !is_read_only(rule.panel_type)),
        _ => false,
    };
    let is_rule = matches!(e.selected, Some(Target::Rule(_)));
    let can_copy = is_rule && can_add;
    let actions = row()
        .h(44.0)
        .px(12.0)
        .gap(4.0)
        .items_center()
        .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .child(IconButton::new(&icons::ADD).variant(IconButtonVariant::Ghost).label("New Rule").help("New Rule").disabled(!can_add).on_press_tx(|s: &mut State, tx| {
            s.add_rule();
            reveal(s, tx);
        }).build(k))
        .child(IconButton::new(&rune_kit::glyphs::COPY).variant(IconButtonVariant::Ghost).label("Copy Rule").help("Copy Rule").disabled(!can_copy).on_press_tx(|s: &mut State, tx| {
            s.duplicate_rule();
            reveal(s, tx);
        }).build(k))
        .child(spacer())
        .child(IconButton::new(&icons::REMOVE).variant(IconButtonVariant::Ghost).label("Delete Rule").help("Delete Rule").disabled(!is_rule).on_press(|s: &mut State| s.remove_rule()).build(k));
    col().grow(1.0).min_h(0.0).child(row().px(12.0).pb(8.0).child(filter)).child(list).child(actions)
}

fn problem(s: &State, e: &RuleEditor, d: &Draft) -> Option<Problem> {
    let unique = e.tree.validate_rule_name(d.id, &d.name.text);
    d.problem(unique, &e.tree.rule(d.id)?.data, super::board(s)?, e.units)
}

fn close_or_dismiss_prompt(s: &mut State) {
    if s.rule_editor.as_ref().is_some_and(|e| e.help) {
        s.close_rule_syntax_pane();
        return;
    }
    s.close_rule_editor();
}

fn dismiss_prompt(s: &mut State) {
    editor(s).prompt = None;
}

fn answer_yes(s: &mut State) {
    if let Some(e) = s.rule_editor.as_ref()
        && let Some(board) = super::board(s)
        && let Some(id) = e.drafts.values().filter(|d| d.edited).find_map(|d| {
            d.problem(true, &e.tree.rule(d.id)?.data, board, e.units).map(|_| d.id)
        })
    {
        dismiss_prompt(s);
        s.select_rule_target(Some(Target::Rule(id)));
        return;
    }
    s.answer_unsaved(true);
}

fn prompt(s: &State, p: &Prompt, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let (title, body, extra, primary): (&str, String, Vec<dialog_shell::Action>, dialog_shell::Primary) = match p {
        Prompt::Delete(id) => {
            let id = *id;
            (
                "Confirmation",
                "Are you sure you want to delete?".to_string(),
                vec![dialog_shell::Action::new("rule-prompt-delete", "Delete", move |s: &mut State, _tx| s.delete_rule(id)).danger()],
                dialog_shell::Primary::None,
            )
        }
        Prompt::Unsaved(names) => {
            let list: String = names.iter().map(|name| format!("  \u{2022} {name}\n")).collect();
            (
                "Save Changes?",
                format!("The following rules have unsaved changes:\n\n{list}\nDo you want to save your changes?"),
                vec![dialog_shell::Action::new("rule-prompt-no", "Discard changes", |s: &mut State, _tx| s.answer_unsaved(false)).danger()],
                dialog_shell::Primary::Ready { key: "rule-prompt-yes".to_owned(), label: "Save changes".to_owned(), press: answer_yes },
            )
        }
    };
    let spec = dialog_shell::Spec {
        key: "rule-prompt",
        scrim: "rule-prompt-scrim",
        content: "rule-prompt-content",
        role: "alertdialog",
        title: title.to_owned(),
        subject: None,
        width: dialog_shell::Width::Fixed(PROMPT_W),
        height_hint: None,
        top: None,
        click_outside: false,
        close: Some(dismiss_prompt),
    };
    let content = col().w_full().px(20.0).py(12.0).child(text(body).font(ty::BODY).color(c.ink).wrap());
    let footer = dialog_shell::Footer::Actions {
        summary: None,
        error: false,
        extra,
        cancel: Some(("Cancel", dismiss_prompt)),
        primary,
    };
    dialog_shell::dialog(s, window, spec, dialog_shell::Body::Scroll(content), footer)
}

pub fn view(s: &State, e: &RuleEditor, window: [f32; 2]) -> El {
    if let Some(p) = &e.prompt { return prompt(s, p, window); }
    let c = &s.theme.c;
    let mut layer = Vec::new();
    let problem = e.draft().and_then(|d| problem(s, e, d));
    let content = match (e.selected, e.draft()) {
        (Some(Target::Rule(_)), Some(d)) => rule_panel(s, e, d, &mut layer, problem.as_ref()),
        (Some(Target::Node(node)), _) => group_panel(s, e, Some(node)),
        _ => group_panel(s, e, None),
    };
    let (w, _) = dialog_shell::fit(window, &dialog_shell::Width::Fixed(WIDTH), space::HEADER_H, space::DIALOG_FOOTER_H);
    let tree_w = TREE_W.min(w * 0.4);
    let side = col()
        .w(tree_w)
        .h_full()
        .border_sides([0.0, 0.5, 0.0, 0.0], c.rule)
        .child(tree(s, e, c));
    let body = col()
        .key("rule-body")
        .scroll_x()
        .scroll_edge_fade(step::S2)
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .h_full()
        .child(
            crate::shell::chrome::scrolled(col()
                .key("rule-scroll")
                .w((w - tree_w).max(dialog_shell::MIN_WIDTH))
                .h_full()
                .min_h(0.0)
                .px(24.0)
                .pt(20.0)
                .pb(24.0)
                )
                .child(content),
        );
    let panes = row().w_full().h_full().min_h(0.0).children((!e.help || w >= WIDTH).then_some(side)).child(body).children(e.help.then(|| crate::syntax_help::pane(s, crate::syntax_help::Document::DrcRules, State::close_rule_syntax_pane)));
    let spec = dialog_shell::Spec {
        key: "rule-editor",
        scrim: "rule-editor-scrim",
        content: "rule-editor-content",
        width: crate::syntax_help::width(WIDTH, e.help),
        height_hint: Some(HEIGHT - space::HEADER_H - space::DIALOG_FOOTER_H),
        ..crate::dialogs::sheet_spec(TITLE, close_or_dismiss_prompt)
    };
    let (summary, error, merged) = match (&e.fault, e.merged.first()) {
        (Some(fault), _) => (Some(fault.trim_end().to_string()), true, false),
        (None, _) if e.note.is_some() => (e.note.clone(), false, false),
        (None, Some(name)) => (
            Some(if e.merged.len() == 1 {
                format!("Rules named \u{201c}{name}\u{201d} share their condition and layers, so saving writes them as one rule.")
            } else {
                format!("{} rule names share their condition and layers, so saving writes each set as one rule.", e.merged.len())
            }),
            false,
            true,
        ),
        (None, None) => (None, false, false),
    };
    let can_save = e.draft().is_some_and(|d| !d.read_only && (d.edited || e.tree.rule(d.id).is_some_and(|r| r.data.base.is_new)));
    let primary = if let Some(reason) = problem.as_ref().map(Problem::reason) {
        dialog_shell::Primary::Blocked { key: "rule-save".to_owned(), label: "Save".to_owned(), reason }
    } else if !can_save {
        dialog_shell::Primary::Blocked { key: "rule-save".to_owned(), label: "Save".to_owned(), reason: String::new() }
    } else if merged {
        dialog_shell::Primary::Risky { key: "rule-save".to_owned(), label: "Save".to_owned(), press: State::save_rule }
    } else {
        dialog_shell::Primary::Ready { key: "rule-save".to_owned(), label: "Save".to_owned(), press: State::save_rule }
    };
    let matches_label = match e.matches {
        None => "Show Matches".to_string(),
        Some(Matches::Count(count)) => format!("Show Matches ({count})"),
        Some(Matches::Failed) => "Show Matches (error)".to_string(),
    };
    let matches_button = dialog_shell::Action::new("rule-show-matches", matches_label, |s: &mut State, _tx| s.show_matches());
    let matches_button = if e.draft().is_some_and(|d| !d.read_only) {
        matches_button
    } else {
        matches_button.disabled("Select an editable rule to show its matches.")
    };
    let footer = dialog_shell::Footer::Actions {
        summary,
        error,
        extra: vec![matches_button],
        cancel: Some(("Close", State::close_rule_editor)),
        primary,
    };
    dialog_shell::dialog(s, window, spec, dialog_shell::Body::Fill(panes), footer)
        .children(layer)
}
