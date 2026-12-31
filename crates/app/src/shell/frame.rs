use std::path::PathBuf;
use std::time::Duration;

use rune::{El, Tx};
use serde_json::{Value, json};

use crate::theme::space;
use super::State;

pub const BAR_H: f32 = 52.0;
pub const CANVAS_TOP: f32 = BAR_H + 12.0;
pub const PALETTE_BOTTOM: f32 = 16.0;
pub const ABOVE_PALETTE: f32 = PALETTE_BOTTOM + space::CONTROL + space::BUTTON_GAP;

pub struct Frame {
    pub window: [f32; 2],
    pub sidebar: f32,
    pub inspector: f32,
    pub dock: f32,
    pub rail: f32,
    tabs: f32,
    entry: f32,
}

impl Frame {
    pub fn of(s: &State, window: [f32; 2]) -> Frame {
        if let Some(sidebar) = super::bots::design_left(s, window[0]).or_else(|| super::agentbar::tasks::drawing_left(s, window[0])) {
            return Frame { window, sidebar, inspector: 0.0, dock: 0.0, rail: 0.0, tabs: 0.0, entry: 0.0 };
        }
        let entry = s.tour_entry_row().max(s.whats_new_row()).max(s.tutorial_row());
        if s.bom_shown() {
            return Frame { window, sidebar: super::dock::bom_sidebar(s, window[0]), inspector: 0.0, dock: 0.0, rail: 0.0, tabs: super::workspace::tab_strip::height(s), entry };
        }
        let rail = super::dock::rail_of(s);
        let r = super::dock::resolved(s, window, rail);
        Frame { window, sidebar: r.sidebar, inspector: r.inspector, dock: r.dock, rail, tabs: super::workspace::tab_strip::height(s), entry }
    }

    pub fn below_tabs(&self) -> f32 {
        BAR_H + self.tabs
    }

    pub fn free(&self) -> [f32; 4] {
        let [width, height] = self.window;
        let top = self.below_tabs() + self.entry;
        [self.sidebar, top, (width - self.sidebar - self.inspector).max(0.0), (height - top - self.dock - self.rail).max(0.0)]
    }

    pub fn board_slot(&self, s: &State) -> [f32; 4] {
        let r = super::dock::board_resolved(s, self.window, self.rail);
        Frame { window: self.window, sidebar: r.sidebar, inspector: r.inspector, dock: r.dock, rail: self.rail, tabs: self.tabs, entry: self.entry }.free()
    }

    pub fn focus_rect(&self, s: &State) -> [f32; 4] {
        let free = self.free();
        for (view, rect) in super::workspace::split::rects(s, free) {
            if view == s.ui.view {
                return rect;
            }
        }
        free
    }

    pub fn pin_in_free(&self, el: El, top: Option<f32>, right: Option<f32>, bottom: Option<f32>, left: Option<f32>) -> El {
        let [free_x, free_y, free_w, free_h] = self.free();
        let [width, height] = self.window;
        el.pin(left.map(|l| free_x + l), top.map(|t| free_y + t), right.map(|r| width - free_x - free_w + r), bottom.map(|b| height - free_y - free_h + b))
    }

    pub fn pin_in_focus(&self, s: &State, el: El, top: Option<f32>, right: Option<f32>, bottom: Option<f32>, left: Option<f32>) -> El {
        let [free_x, free_y, free_w, free_h] = self.focus_rect(s);
        let [width, height] = self.window;
        el.pin(left.map(|l| free_x + l), top.map(|t| free_y + t), right.map(|r| width - free_x - free_w + r), bottom.map(|b| height - free_y - free_h + b))
    }
}

pub fn fit_margins() -> [f32; 4] {
    [30.0, 22.0, 30.0, ABOVE_PALETTE + space::BUTTON_GAP]
}

pub fn canvas_origin(s: &State, canvas: usize) -> [f32; 2] {
    rune::memo::layout(&format!("canvas{canvas}")).map_or_else(
        || {
            let free = Frame::of(s, s.ui.window_size).free();
            [free[0], free[1]]
        },
        |[x, y, ..]| [x, y],
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SavedFrame {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    maximized: bool,
    full_screen: bool,
}

#[derive(Default)]
pub(crate) struct WindowMemory {
    title: Option<(String, bool, Option<PathBuf>)>,
    handle: Option<rune::WindowHandle>,
    saved: Option<SavedFrame>,
    saved_at: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Placement {
    position: Option<(i32, i32)>,
    size: (u32, u32),
    maximized: bool,
    full_screen: bool,
}

impl SavedFrame {
    fn from_placement(placement: &rune::WindowPlacement) -> SavedFrame {
        let (position, size) = if placement.maximized || placement.minimized {
            placement.restore.unwrap_or((placement.position, placement.content_size))
        } else {
            (placement.position, placement.content_size)
        };
        SavedFrame { x: position.0, y: position.1, width: size.0, height: size.1, maximized: placement.maximized, full_screen: placement.full_screen }
    }
}

pub(crate) fn load() -> Option<SavedFrame> {
    if crate::dialogs::session_only() || crate::embed::on() {
        return None;
    }
    let dir = kelvin_engine::project::user_settings_dir()?;
    let section = crate::update_notice::section(&dir, "window");
    let number = |key: &str| section.get(key).and_then(Value::as_i64);
    let width = u32::try_from(number("width")?).ok()?;
    let height = u32::try_from(number("height")?).ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    Some(SavedFrame {
        x: i32::try_from(number("x")?).ok()?,
        y: i32::try_from(number("y")?).ok()?,
        width,
        height,
        maximized: section.get("maximized").and_then(Value::as_bool).unwrap_or(false),
        full_screen: section.get("full_screen").and_then(Value::as_bool).unwrap_or(false),
    })
}

fn save(frame: &SavedFrame) {
    if crate::dialogs::session_only() {
        return;
    }
    let Some(dir) = kelvin_engine::project::user_settings_dir() else {
        return;
    };
    let bounds = [("x", json!(frame.x)), ("y", json!(frame.y)), ("width", json!(frame.width)), ("height", json!(frame.height))];
    let state = [("maximized", json!(frame.maximized)), ("full_screen", json!(frame.full_screen))];
    crate::update_notice::remember_many(&dir, "window", bounds.into_iter().filter(|_| !frame.full_screen).chain(state));
}

fn clamp(saved: &SavedFrame, displays: &[rune::Display]) -> Option<Placement> {
    fn shown_top(saved: &SavedFrame, display: &rune::Display) -> i64 {
        let (x, y, width) = (i64::from(saved.x), i64::from(saved.y), i64::from(saved.width));
        let (dx, dy, dw, dh) = (i64::from(display.position.0), i64::from(display.position.1), i64::from(display.size.0), i64::from(display.size.1));
        if y < dy || y + 60 > dy + dh {
            return 0;
        }
        (x + width).min(dx + dw).saturating_sub(x.max(dx)).max(0)
    }
    let (target, position) = match displays.iter().max_by_key(|display| shown_top(saved, display)) {
        Some(display) if shown_top(saved, display) >= 120 => (display, Some((saved.x, saved.y))),
        _ => (displays.iter().find(|display| display.primary).or_else(|| displays.first())?, None),
    };
    let scale = if target.scale.is_finite() && target.scale > 0.0 { target.scale } else { 1.0 };
    let smallest = |logical: f64, display: u32| ((logical * scale).round() as u32).min(display);
    let size = (saved.width.clamp(smallest(960.0, target.size.0), target.size.0), saved.height.clamp(smallest(640.0, target.size.1), target.size.1));
    Some(Placement { position, size, maximized: saved.maximized, full_screen: saved.full_screen })
}

fn first_size(displays: &[rune::Display]) -> Option<(u32, u32)> {
    let display = displays.iter().find(|display| display.primary).or_else(|| displays.first())?;
    let scale = if display.scale.is_finite() && display.scale > 0.0 { display.scale } else { 1.0 };
    let width = (1440.0 * scale).min(f64::from(display.size.0) * 0.9).max(1.0);
    let height = (900.0 * scale).min(f64::from(display.size.1) * 0.9).max(1.0);
    Some((width as u32, height as u32))
}

pub(crate) fn placed(app: rune::App<State>, saved: Option<SavedFrame>, displays: &[rune::Display]) -> rune::App<State> {
    if rune::is_headless() {
        return app;
    }
    if let Some(saved) = saved {
        return match clamp(&saved, displays) {
            Some(placement) => app.window_options(rune::WindowOptions { position: placement.position, physical_size: Some(placement.size), ..rune::WindowOptions::default() }).maximized(placement.maximized).full_screen(placement.full_screen),
            None => app,
        };
    }
    match first_size(displays) {
        Some(size) => app.window_options(rune::WindowOptions { physical_size: Some(size), ..rune::WindowOptions::default() }),
        None => app,
    }
}

pub(crate) fn window_hook(handle: rune::AppHandle<State>) -> impl FnMut(&rune::WindowHandle) + 'static {
    move |window| {
        #[cfg(windows)]
        crate::remote_panel::host::on_window(window);
        let stored = window.clone();
        handle.update_if(move |s, _| {
            s.window_memory.handle = Some(stored);
            false
        });
    }
}

fn current(s: &State) -> Option<SavedFrame> {
    s.window_memory.handle.as_ref().and_then(|handle| handle.placement()).map(|placement| SavedFrame::from_placement(&placement))
}

pub(crate) fn save_current(s: &mut State) {
    let Some(frame) = current(s).filter(|_| !crate::embed::on()) else {
        return;
    };
    if s.window_memory.saved == Some(frame) {
        return;
    }
    save(&frame);
    s.window_memory.saved = Some(frame);
}

fn window_title(tab: &str, macos: bool) -> String {
    if tab == "Kelvin" || tab == "New tab" || tab.is_empty() {
        return "Kelvin".to_owned();
    }
    if macos {
        tab.to_owned()
    } else {
        format!("{tab} - Kelvin")
    }
}

pub(crate) fn sync_window(s: &mut State, tx: &mut Tx, now: f64) {
    let tabs = super::workspace::tabs(s);
    let name = tabs.iter().find(|tab| tab.active).map_or("Kelvin", |tab| tab.title.as_str());
    let next = (window_title(name, cfg!(target_os = "macos")), super::hud::unsaved(s), super::workspace::opened_file(s));
    if s.window_memory.title.as_ref() != Some(&next) {
        tx.set_title(&next.0);
        tx.set_document_edited(next.1);
        tx.set_represented_file(next.2.clone());
        s.window_memory.title = Some(next);
    }
    let Some(frame) = current(s) else {
        return;
    };
    if s.window_memory.saved == Some(frame) {
        return;
    }
    match s.window_memory.saved_at {
        Some(at) if now - at < 2.0 => tx.wake_after(Duration::from_secs_f64((2.0 - (now - at)).max(0.0))),
        _ => {
            save(&frame);
            s.window_memory.saved = Some(frame);
            s.window_memory.saved_at = Some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(x: i32, y: i32, width: u32, height: u32, scale: f64, primary: bool) -> rune::Display {
        rune::Display { id: None, name: None, position: (x, y), size: (width, height), scale, primary }
    }

    fn saved(x: i32, y: i32, width: u32, height: u32) -> SavedFrame {
        SavedFrame { x, y, width, height, maximized: false, full_screen: false }
    }

    #[test]
    fn a_saved_frame_is_clamped_to_the_displays() {
        let primary = display(0, 0, 1920, 1080, 1.0, true);
        let second = display(1920, 0, 1920, 1080, 1.0, false);
        let kept = |frame: &SavedFrame, displays: &[rune::Display]| clamp(frame, displays).unwrap();
        assert_eq!(kept(&saved(100, 80, 1440, 900), &[primary.clone()]), Placement { position: Some((100, 80)), size: (1440, 900), maximized: false, full_screen: false });
        assert_eq!(kept(&saved(5000, 5000, 1440, 900), &[primary.clone()]), Placement { position: None, size: (1440, 900), maximized: false, full_screen: false }, "off every display: the position goes, the size stays");
        assert_eq!(kept(&saved(1850, 80, 1440, 900), &[primary.clone()]).position, None, "70 of the top edge on screen is under 120");
        assert_eq!(kept(&saved(1800, 80, 1440, 900), &[primary.clone()]).position, Some((1800, 80)), "120 of the top edge on screen keeps the position");
        assert_eq!(kept(&saved(100, 1050, 1440, 900), &[primary.clone()]).position, None, "30 of the top strip on screen is under 60");
        assert_eq!(kept(&saved(100, 1020, 1440, 900), &[primary.clone()]).position, Some((100, 1020)), "60 of the top strip on screen keeps the position");
        assert_eq!(kept(&saved(2000, 100, 1200, 800), &[primary.clone()]), Placement { position: None, size: (1200, 800), maximized: false, full_screen: false }, "the second display is gone");
        assert_eq!(kept(&saved(2000, 100, 1200, 800), &[primary.clone(), second.clone()]).position, Some((2000, 100)), "still on the second display");
        assert_eq!(kept(&saved(1900, 80, 1440, 900), &[primary.clone(), second.clone()]).position, Some((1900, 80)), "straddling: the second display holds the top edge");
        let big = SavedFrame { maximized: true, ..saved(0, 0, 3840, 2160) };
        assert_eq!(kept(&big, &[primary.clone()]), Placement { position: Some((0, 0)), size: (1920, 1080), maximized: true, full_screen: false }, "4K onto 1080p: the size clamps to the display");
        assert_eq!(kept(&saved(10, 10, 300, 200), &[primary.clone()]), Placement { position: Some((10, 10)), size: (960, 640), maximized: false, full_screen: false }, "never below 960 x 640 logical");
        let retina = display(0, 0, 3024, 1964, 2.0, true);
        assert_eq!(kept(&saved(100, 100, 800, 600), &[retina]).size, (1920, 1280), "960 x 640 logical at scale 2 is 1920 x 1280 physical");
        assert_eq!(clamp(&saved(100, 80, 1440, 900), &[]), None, "no display, no placement");
    }

}
