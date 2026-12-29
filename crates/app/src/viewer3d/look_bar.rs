use kelvin_render::model3d::pbr::Preset;
use rune::{Color, Cursor, El, el, row, text};

use super::studio::lighting_action;
use crate::shell::chrome::{choice_mark, disabled_with, pill, tool_button, toolbar_button};
use crate::shell::palette::menu;
use crate::shell::toolbar_config::ToolbarEditor;
use crate::shell::view_strip;
use crate::shell::icons;
use crate::shell::keymap::Action;
use crate::shell::State;
use crate::theme::{motion, radius, space, stroke, text as ty};

const VIEW_MENU: &str = "viewer3d-view-menu";
const MORE: &str = "viewer3d-more";
const NAVIGATION: &str = if cfg!(target_os = "macos") {
    "Drag or Option-scroll to orbit. Pan with two fingers. Pinch to zoom. Double-tap with two fingers to fit."
} else {
    "Drag to orbit. Scroll with two fingers to pan. Use the wheel to zoom."
};
const SIDES: [Action; 9] = [Action::ZoomFit, Action::V3dViewFront, Action::V3dViewBack, Action::V3dViewLeft, Action::V3dViewRight, Action::V3dViewTop, Action::V3dViewBottom, Action::V3dFlip, Action::V3dToggleOrtho];
const ROTATE: &[Action] = &[Action::V3dRotateXcw, Action::V3dRotateXccw, Action::V3dRotateYcw, Action::V3dRotateYccw, Action::V3dRotateZcw, Action::V3dRotateZccw];
const SHOTS: &[Action] = &[Action::V3dProduct, Action::V3dHero, Action::V3dMacro, Action::V3dEditorial];
const MOVE: &[Action] = &[Action::V3dMoveLeft, Action::V3dMoveRight, Action::V3dMoveUp, Action::V3dMoveDown];
const ZOOM: &[Action] = &[Action::V3dZoomInCenter, Action::V3dZoomOutCenter, Action::ZoomRedraw];

fn linear(c: [f32; 3]) -> Color {
    let [r, g, b] = c.map(rune::color::srgb_decode);
    Color { r, g, b, a: 1.0 }
}

pub fn backdrop(preset: Preset) -> Color {
    linear(preset.backdrop()[0])
}

fn segment(s: &State, action: Action, label: &'static str, on: bool) -> El {
    plain_segment(s, label, on).help(s.keymap.binding(action).name.clone()).on_press(move |s: &mut State| s.run(action))
}

fn plain_segment(s: &State, label: &'static str, on: bool) -> El {
    let c = &s.theme.c;
    el().key(format!("viewer3d-look-{label}"))
        .h(toolbar_button(s).max(space::ICON_BUTTON))
        .px(space::ROW_PAD + space::STRIP_GAP)
        .center()
        .radius(radius::ROW)
        .fill(if on { c.active } else { Color::TRANSPARENT })
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .focusable(true)
        .focus_ring(stroke::RING, 1.0, c.focus_ring)
        .role("radio")
        .checked(on)
        .label(label.to_owned())
        .child(crate::shell::chrome::weighted(label, ty::LABEL, ty::LABEL_STRONG, on, if on { c.ink } else { c.ink_muted }))
}

fn swatch(s: &State, preset: Preset, on: bool) -> El {
    let c = &s.theme.c;
    let [top, bottom] = preset.backdrop();
    let size = toolbar_button(s).max(space::ICON_BUTTON);
    let dot = space::ROW_H / 2.0;
    let face = el().size(dot, dot).radius(radius::FULL).fill(linear(top).mix(linear(bottom), 0.5)).border(stroke::HAIRLINE, c.edge);
    let ring_size = dot + 2.0 * space::RING_GAP;
    let ring = el().size(ring_size, ring_size).center().radius(radius::FULL).border(stroke::RING, if on { c.ink } else { Color::TRANSPARENT }).child(face);
    let action = lighting_action(preset);
    el().key(format!("viewer3d-lighting-{}", preset.key()))
        .size(size, size)
        .center()
        .radius(radius::ROW)
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .focusable(true)
        .focus_ring(stroke::RING, 1.0, c.focus_ring)
        .role("radio")
        .checked(on)
        .label(preset.name())
        .help(preset.name())
        .on_press(move |s: &mut State| s.run(action))
        .child(ring)
}

fn view_menu(s: &State) -> El {
    let c = &s.theme.c;
    let open = s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(VIEW_MENU));
    row().key(VIEW_MENU)
        .h(toolbar_button(s).max(space::ICON_BUTTON))
        .px(space::ROW_PAD + space::STRIP_GAP)
        .gap(space::STRIP_GAP)
        .items_center()
        .radius(radius::ROW)
        .fill(if open { c.active } else { Color::TRANSPARENT })
        .hover(c.hover)
        .press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .role("button")
        .label("View".to_owned())
        .help(NAVIGATION)
        .focusable(true)
        .on_press(|s: &mut State| menu::toggle_viewer(s, VIEW_MENU, &SIDES, &[("Studio shots", SHOTS), ("Rotate", ROTATE), ("Pan", MOVE), ("Zoom", ZOOM)]))
        .child(text("View").font(ty::LABEL_STRONG).color(c.ink))
        .child(choice_mark(c, open))
}

fn divider(s: &State, key: &'static str) -> El {
    el().key(key).w(stroke::HAIRLINE).h(space::DIVIDER_H).mx(space::DIVIDER_MARGIN).fill(s.theme.c.edge)
}

fn capture(s: &State, action: Action, glyph: &'static rune::Icon, blocked: Option<&'static str>) -> El {
    let c = &s.theme.c;
    let name = s.keymap.binding(action).name.clone();
    let button = tool_button(c, format!("viewer3d-{}", s.keymap.binding(action).id), glyph, toolbar_button(s).max(space::ICON_BUTTON), false).label(name.clone());
    match blocked {
        Some(reason) => disabled_with(button, Some(reason)),
        None => button.help(name).on_press(move |s: &mut State| s.run(action)),
    }
}

pub(super) fn look_bar(s: &State, room: f32) -> El {
    let viewer = &s.viewer3d;
    let studio = viewer.studio_shown();
    let size = toolbar_button(s).max(space::ICON_BUTTON);
    let slot = size + space::STRIP_GAP;
    let custom = s.ui.toolbars.customized(ToolbarEditor::Viewer3d);
    let layers = !custom && room >= 88.0 + 2.0 * slot;
    let camera = !custom && room >= 88.0 + 3.0 * slot;
    let styles = !custom && room >= 244.0 + 3.0 * slot;
    let lighting = styles && room >= 256.0 + (3 + Preset::ALL.len()) as f32 * slot;
    let mut bar = pill(&s.theme.c)
        .key("viewer3d-tools")
        .px(space::STRIP_PAD)
        .gap(space::STRIP_GAP)
        .role("group")
        .label("3D tools")
        .child(view_menu(s));
    let mut hidden = Vec::new();
    if custom {
        let (items, overflow) = view_strip::buttons(s, "viewer3d-tools", ToolbarEditor::Viewer3d, room - 88.0 - slot, &super::strip::glyph, &|action| s.viewer3d_checked(action) == Some(true), &|_| None);
        bar = bar.children(items);
        hidden = overflow;
    }
    if styles {
        bar = bar.child(divider(s, "viewer3d-look-gap-0"))
            .child(segment(s, Action::V3dStudioLook, "Studio", studio))
            .child(segment(s, Action::V3dClassicLook, "Classic", !studio));
    }
    if lighting {
        bar = bar.child(divider(s, "viewer3d-look-gap-1"))
            .children(Preset::ALL.map(|preset| swatch(s, preset, studio && viewer.look.preset == preset)));
    }
    if styles || layers {
        bar = bar.child(divider(s, "viewer3d-look-gap-2"));
    }
    if !viewer.case_made.is_empty() {
        let shown = !viewer.case_models.is_empty();
        bar = bar.child(plain_segment(s, "Case", shown).role("switch").help(if shown { "Hide the case" } else { "Show the case around the board" }).on_press(|s: &mut State| {
            let next = if s.viewer3d.case_models.is_empty() { s.viewer3d.case_made.clone() } else { Vec::new() };
            s.viewer3d.set_case_models(next);
            s.start_3d_build(false);
        }));
    }
    if camera {
        bar = bar.child(capture(s, Action::V3dCaptureStill, &icons::CAMERA, viewer.capturing().then_some("A capture is running")));
    } else {
        hidden.push(Action::V3dCaptureStill);
    }
    hidden.push(Action::V3dCaptureTurntable);
    if layers {
        let action = Action::V3dShowLayersManager;
        let name = s.action_name(action);
        bar = bar.child(tool_button(&s.theme.c, "viewer3d-layers".into(), &icons::LAYERS, size, s.viewer3d_checked(action) == Some(true))
            .label(name.clone()).help(name).help_keys(s.keymap.caps(action)).on_press(move |s: &mut State| s.run(action)));
    } else if !custom {
        hidden.push(Action::V3dShowLayersManager);
    }
    if !custom {
        hidden.extend([Action::V3dCopyToClipboard, Action::V3dReload, Action::V3dToggleRaytracing]);
    }
    let open = s.palette.menu.as_ref().is_some_and(|menu| menu.anchor == Some(MORE));
    bar.child(tool_button(&s.theme.c, MORE.to_owned(), &icons::MORE, size, open)
        .label("More 3D tools").help("More 3D tools")
        .on_press(move |s: &mut State| {
            let mut groups: Vec<(&str, &[Action])> = Vec::new();
            if !styles {
                groups.push(("Appearance", &[Action::V3dStudioLook, Action::V3dClassicLook]));
            }
            let presets = Preset::ALL.map(lighting_action);
            if !lighting {
                groups.push(("Studio looks", &presets));
            }
            menu::toggle_viewer(s, MORE, &hidden, &groups);
        }))
}
