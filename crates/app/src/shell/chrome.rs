use rune::{Color, Cursor, El, Icon, ScrollSpec, Shadow, TextStyle, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, Kit, Markdown, MarkdownStyle};

use super::{List, State};
use crate::theme::{Colors, motion, radius, size, space, text as ty};

pub(super) fn chat_prompt(words: &str, font: TextStyle, ink: Color, accent: Color) -> El {
    use super::palette::menu::text_menu;
    use rune::{Link, LinkPaint, Span};

    let mut body = text(words).font(font).color(ink).wrap_anywhere().selectable(true).shrink().min_w(0.0);
    let mut spans = Vec::new();
    let mut end = 0;
    for (start, _) in words.match_indices(['h', 'H', 'w', 'W']) {
        if start < end || words[..start].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '/' | '@' | '-')) {
            continue;
        }
        let tail = &words[start..];
        let Some(prefix) = ["https://", "http://", "www."].into_iter().find(|p| tail.get(..p.len()).is_some_and(|s| s.eq_ignore_ascii_case(p))) else { continue };
        let mut parens = 0;
        let mut brackets = 0;
        let stop = tail.find(|c: char| match c {
            '(' => { parens += 1; false }
            ')' => { parens -= 1; parens < 0 }
            '[' => { brackets += 1; false }
            ']' => { brackets -= 1; brackets < 0 }
            _ => c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | '`' | '{' | '}' | '|'),
        }).unwrap_or(tail.len());
        let address = tail[..stop].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*', '~']);
        let host = address.get(prefix.len()..).unwrap_or_default().split(['/', '?', '#']).next().unwrap_or_default();
        if host.is_empty() || (prefix == "www." && !host.contains('.')) { continue; }
        end = start + address.len();
        let url = if prefix == "www." { format!("http://{address}") } else { address.to_owned() };
        spans.push(Span::new(start, end).color(accent).underline(accent.alpha(0.4)));
        body = body.link(Link::new(start..end, url.clone()).hover(LinkPaint::new().underline(accent)).help(url));
    }
    if spans.is_empty() { return body; }
    body.spans(spans).on_link(text_menu::open_link).on_link_secondary(text_menu::link_menu)
}

pub(super) fn chat_markdown(key: String, words: &str, style: &MarkdownStyle) -> El {
    use super::palette::menu::text_menu;

    Markdown::new(words).selectable(true).tasks_read_only().scroll_wide(true)
        .link_help(|url| Some(url.to_owned()))
        .on_link_tx(text_menu::open_link)
        .on_link_secondary(text_menu::link_menu)
        .render(style).key(key).min_w(0.0)
}

fn skin(e: El, c: &Colors) -> El {
    let e = e.fill(c.panel)
        .radius(radius::PANEL)
        .border(0.5, c.edge)
        .box_shadow(Shadow { y: 6.0, blur: 16.0, color: c.shadow, ..Shadow::default() });
    lifted(e, c)
}

pub fn lifted(e: El, c: &Colors) -> El {
    e.box_shadow(Shadow { y: 1.0, blur: 2.0, color: c.shadow, ..Shadow::default() })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Primary,
    Secondary,
    Danger,
}

impl Weight {
    pub fn of(primary: bool) -> Weight {
        if primary { Weight::Primary } else { Weight::Secondary }
    }

    pub fn variant(self) -> ButtonVariant {
        match self {
            Weight::Primary => ButtonVariant::Submit,
            Weight::Secondary => ButtonVariant::Neutral,
            Weight::Danger => ButtonVariant::Danger,
        }
    }
}

pub fn button(k: &Kit, key: impl Into<String>, label: &str, weight: Weight) -> El {
    Button::new(ellipsis(label)).variant(weight.variant()).build(k).key(key.into())
}

pub fn button_if(k: &Kit, key: impl Into<String>, label: &str, weight: Weight, enabled: bool) -> El {
    Button::new(ellipsis(label)).variant(weight.variant()).disabled(!enabled).build(k).key(key.into())
}

pub fn button_caps(k: &Kit, c: &Colors, key: impl Into<String>, label: &str, caps: Vec<String>, weight: Weight) -> El {
    button_caps_if(k, c, key, label, caps, weight, true)
}

pub fn button_caps_if(k: &Kit, c: &Colors, key: impl Into<String>, label: &str, caps: Vec<String>, weight: Weight, enabled: bool) -> El {
    let (owned, c) = (ellipsis(label), *c);
    Button::new(&owned)
        .variant(weight.variant())
        .disabled(!enabled)
        .label_with(move |font, ink| row().gap(8.0).items_center().min_w(0.0).child(Cut::Tail.text(owned).font(font).color(ink).min_w(0.0)).children((!caps.is_empty()).then(|| keycaps(&c, &caps, if weight == Weight::Primary { ink.alpha(0.6) } else { ink }, ink.alpha(0.12)))))
        .build(k)
        .key(key.into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    Rest,
    Selected,
    SelectedBar,
}

pub fn row_state(e: El, c: &Colors, state: RowState) -> El {
    match state {
        RowState::Rest => e,
        RowState::Selected => e.fill(c.selected_wash),
        RowState::SelectedBar => e.child(
            el().pin(Some(space::ROW_PAD), None, Some(space::ROW_PAD), Some(0.0))
                .h(2.0)
                .radius(radius::MARK)
                .fill(c.selected_bar)
                .a11y_hidden(),
        ),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldState {
    Editable,
    Edited,
}

pub fn field_state(e: El, c: &Colors, state: FieldState) -> El {
    match state {
        FieldState::Editable => e.fill(c.hover),
        FieldState::Edited => e.fill(c.hover).child(
            el().size(size::DOT, size::DOT).radius(radius::FULL).fill(c.edited_dot).a11y_hidden(),
        ),
    }
}

pub fn disabled_with(e: El, reason: Option<&str>) -> El {
    let e = e.group_opacity(motion::DISABLED_OPACITY, motion::DISABLED_OPACITY).disabled(true);
    match reason {
        Some(reason) => e.help(reason),
        None => e,
    }
}

pub fn surface(c: &Colors) -> El {
    skin(col(), c)
}

pub fn panel(c: &Colors) -> El {
    col().fill(c.panel)
}

pub fn underlined(button: El, color: Color, on: bool) -> El {
    if on {
        button.child(el().pin(Some(9.0), None, Some(9.0), Some(2.0)).h(2.0).fill(color).a11y_hidden())
    } else {
        button
    }
}

pub fn pill(c: &Colors) -> El {
    skin(row(), c).h(space::CONTROL).items_center()
}

pub fn face(e: El, key: &str) -> El {
    e.key(key).transition(motion::fade(motion::MODERATE, motion::FAST_EXIT))
}

pub fn keycaps(c: &Colors, caps: &[String], ink: Color, fill: Color) -> El {
    row().gap(crate::theme::step::HALF).a11y_hidden().children(caps.iter().map(|k| {
        let font = if k.chars().count() == 1 && k.chars().all(|ch| ch.is_ascii_punctuation()) { ty::PUNCTUATION_CAP } else { ty::MICRO };
        el().min_w(18.0).h(18.0).px(crate::theme::step::S1).center().radius(radius::KEYCAP).fill(fill).border(0.5, c.edge).child(text(k).font(font).color(ink))
    }))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    Tail,
    Middle,
    Head,
}

impl Cut {
    pub fn text(self, value: impl Into<String>) -> El {
        let full = value.into();
        cut(text(&full), full, self)
    }
}

pub fn cut(label: El, text: impl Into<String>, how: Cut) -> El {
    let label = match how {
        Cut::Tail => label.truncate(),
        Cut::Middle => label.truncate_middle(),
        Cut::Head => label.truncate_head(),
    };
    label.help_when_truncated(text)
}

pub fn ellipsis(label: &str) -> String {
    label.replace("...", "\u{2026}")
}

pub fn caps(c: &Colors, caps: &[String]) -> El {
    keycaps(c, caps, c.keycap_ink, c.ink.alpha(0.05))
}

pub fn weighted(content: &str, regular: TextStyle, strong: TextStyle, on: bool, color: Color) -> El {
    el().child(text(content).font(strong).color(Color::TRANSPARENT).truncate_middle().a11y_hidden())
        .child(Cut::Middle.text(content).font(if on { strong } else { regular }).color(color).pin(Some(0.0), Some(0.0), Some(0.0), None))
}

fn swap_face(glyph: &'static Icon, size: f32, color: Color, shown: bool) -> El {
    icon(glyph, size)
        .color(color)
        .absolute(0.0, 0.0)
        .opacity(if shown { 1.0 } else { 0.0 })
}

pub fn swap(a: &'static Icon, b: &'static Icon, show_b: bool, size: f32, color: Color) -> El {
    el().size(size, size).child(swap_face(a, size, color, !show_b)).child(swap_face(b, size, color, show_b))
}

pub fn glide(id: List, hovered: Option<usize>, row_h: f32, count: usize, rows: impl IntoIterator<Item = El>, c: &Colors) -> El {
    let highlight = hovered.filter(|&i| i < count).map(|i| {
        el().key("glide")
            .pin(Some(0.0), Some(i as f32 * row_h), Some(0.0), None)
            .h(row_h)
            .radius(radius::ROW)
            .fill(c.hover)
            .transition(motion::fade(motion::FAST, motion::FAST_EXIT))
    });
    col().children(highlight)
        .children(rows)
        .on_pointer_move_local(move |s: &mut State, ev, tx| {
            let i = ((ev.y / row_h).floor().max(0.0) as usize).min(count.saturating_sub(1));
            if s.ui.hover == Some((id, i)) {
                tx.live_only();
            } else {
                s.ui.hover = Some((id, i));
            }
        })
        .on_hover_change(move |s: &mut State, inside, tx| {
            if !inside && s.ui.hover.is_some_and(|h| h.0 == id) {
                s.ui.hover = None;
            } else {
                tx.live_only();
            }
        })
}

pub fn hovered(s: &State, id: List) -> Option<usize> {
    s.ui.hover.filter(|h| h.0 == id).map(|h| h.1)
}

pub fn stripe(s: &State, index: usize, otherwise: Color) -> Color {
    if s.ui.common.appearance_grid_striping && index % 2 == 1 && otherwise == Color::TRANSPARENT { s.theme.c.ink.alpha(0.05) } else { otherwise }
}

pub fn toolbar_button(s: &super::State) -> f32 {
    s.ui.common.appearance_toolbar_icon_size as f32 + 4.0
}

pub fn tool_button(c: &Colors, key: String, glyph: &'static Icon, size: f32, active: bool) -> El {
    glyph_button(c, key, glyph, size, size * 4.0 / 7.0, active)
}

pub fn picture_button(c: &Colors, key: String, picture: &rune::Pixels, size: f32, active: bool) -> El {
    let side = size * 4.0 / 7.0;
    button_face(c, key, size, active).child(el().w(side).h(side).pixels_fit(picture, rune::SurfaceFit::Fit))
}

pub fn action_button(c: &Colors, key: String, glyph: Option<&'static Icon>, label: &str, size: f32, active: bool) -> El {
    match glyph {
        Some(glyph) => tool_button(c, key, glyph, size, active),
        None => button_face(c, key, size, active).child(text(initials(label)).font(ty::MICRO).color(if active { c.ink } else { c.ink_muted })),
    }
}

fn initials(label: &str) -> String {
    let words: Vec<&str> = label.split_whitespace().collect();
    let letters: String = if words.len() > 1 { words.iter().filter_map(|word| word.chars().next()).take(2).collect() } else { label.chars().take(2).collect() };
    letters.to_uppercase()
}

pub fn icon_button(c: &Colors, key: String, glyph: &'static Icon, size: f32, active: bool) -> El {
    glyph_button(c, key, glyph, size, 16.0, active)
}

pub fn labeled_tool_button(c: &Colors, key: String, glyph: &'static Icon, label: &str, width: f32, active: bool) -> El {
    let face = pressable(row().key(key).max_w(width).h(space::ICON_BUTTON).pl(space::ROW_PAD).pr(crate::theme::step::S1).gap(crate::theme::step::S1H).items_center().radius(radius::BUTTON).fill(Color::TRANSPARENT), c)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .focus_ring(crate::theme::stroke::RING, 1.0, c.focus_ring);
    row_state(face, c, if active { RowState::Selected } else { RowState::Rest })
        .child(icon(glyph, 16.0).color(c.ink))
        .child(Cut::Tail.text(ellipsis(label)).font(ty::BODY_MEDIUM).color(c.ink).max_lines(1).shrink().min_w(0.0))
}

pub fn menu_chevron(c: &Colors, key: String, width: f32, open: bool) -> El {
    let face = button_face(c, key, width, false);
    let face = if open { face.hover(Color::TRANSPARENT).press(c.pressed) } else { face };
    face.expanded(open).child(choice_mark(c, open))
}

fn glyph_button(c: &Colors, key: String, glyph: &'static Icon, size: f32, glyph_size: f32, active: bool) -> El {
    button_face(c, key, size, active).child(icon(glyph, glyph_size).color(if active { c.ink } else { c.ink_muted }))
}

pub fn pressable(e: El, c: &Colors) -> El {
    e.hover(c.hover).press(c.pressed).motion(motion::FAST)
}

const RING_SIZE: f32 = 34.0;

pub fn ring(c: &Colors, [at_x, at_y]: [f32; 2], t: f32) -> El {
    let (scale, opacity) = motion::ring_pose(t);
    el().key("violation-ring")
        .pin(Some(at_x - RING_SIZE / 2.0), Some(at_y - RING_SIZE / 2.0), None, None)
        .size(RING_SIZE, RING_SIZE)
        .radius(radius::FULL)
        .fill(c.warning.alpha(0.12))
        .border(crate::theme::stroke::RING, c.warning)
        .scale(scale)
        .opacity(opacity)
        .a11y_hidden()
}

fn button_face(c: &Colors, key: String, size: f32, active: bool) -> El {
    let size = size.max(space::ICON_BUTTON);
    let r = if (space::ICON_BUTTON..space::CONTROL).contains(&size) { radius::BUTTON } else { radius::ROW };
    let face = pressable(el().key(key)
        .size(size, size)
        .center()
        .radius(r)
        .fill(Color::TRANSPARENT), c)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .focus_ring(crate::theme::stroke::RING, 1.0, c.focus_ring);
    row_state(face, c, if active { RowState::Selected } else { RowState::Rest })
}

pub fn disclosure(c: &Colors, open: bool) -> El {
    icon(if open { &rune_kit::glyphs::CHEVRON_DOWN } else { &rune_kit::glyphs::CARET_RIGHT }, 12.0).color(c.ink_muted).a11y_hidden()
}

pub fn choice_mark(c: &Colors, open: bool) -> El {
    icon(if open { &rune_kit::glyphs::CHEVRON_UP } else { &rune_kit::glyphs::CHEVRON_DOWN }, 12.0).color(c.ink_muted).a11y_hidden()
}

pub fn sort_mark(c: &Colors, ascending: bool) -> El {
    icon(if ascending { &rune_kit::glyphs::CHEVRON_UP } else { &rune_kit::glyphs::CHEVRON_DOWN }, 12.0).color(c.ink).a11y_hidden()
}

pub fn tick(c: &Colors, ticked: bool) -> El {
    el().size(14.0, 14.0)
        .center()
        .radius(radius::CHECK)
        .border(1.0, if ticked { c.ink } else { c.ink_muted })
        .fill(if ticked { c.ink } else { Color::TRANSPARENT })
        .motion(motion::FAST)
        .child(icon(&rune_kit::glyphs::CHECK_SMALL, 12.0).color(c.panel).opacity(if ticked { 1.0 } else { 0.0 }).opacity_motion(motion::flip(ticked)))
}

pub fn group_label(c: &Colors, title: &str) -> El {
    row().h(space::ROW_H).px(space::ROW_PAD).items_center().child(text(title).font(ty::MICRO).color(c.ink_muted))
}

pub fn scrolled(e: El) -> El {
    e.scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(24.0)
}

pub fn rows_height(room: f32, row_h: f32, count: usize) -> f32 {
    let rows = (room / row_h).floor().max(0.0) as usize;
    rows.min(count) as f32 * row_h
}
