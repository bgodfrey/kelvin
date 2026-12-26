use std::path::Path;

use kelvin_engine::geom::V2;
use kelvin_engine::vcs::diff::DocKind;
use rune::{El, Key, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Kit, SegmentedControl};
use serde_json::{Map, Value, json};

use super::Offer;
use super::compare::{Compare, Mode, panel_width};
use crate::shell::chrome::{pill, surface};
use crate::shell::{State, View};
use crate::theme::{radius, space, text as ty};

const PAD: f32 = 12.0;
const FRAMED_MM: f64 = 20.0;
const RING_MM: f64 = 4.0;
const MODES: [Mode; 3] = [Mode::Swipe, Mode::Before, Mode::After];
const MODE_NAMES: [&str; 3] = ["Both", "Yours", "Theirs"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    Yours,
    Theirs,
}

#[derive(Clone, Debug, PartialEq)]
struct Clash {
    id: String,
    file: String,
    summary: String,
    at: Option<[f64; 2]>,
    keep: Option<Keep>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clashes {
    theirs: String,
    list: Vec<Clash>,
    at: usize,
}

impl Clashes {
    fn kind(&self) -> Option<DocKind> {
        match Path::new(&self.list[self.at].file).extension()?.to_str()? {
            "kicad_pcb" => Some(DocKind::Board),
            "kicad_sch" => Some(DocKind::Schematic),
            _ => None,
        }
    }

    fn left(&self) -> usize {
        self.list.iter().filter(|clash| clash.keep.is_none()).count()
    }
}

pub fn found(result: &Value) -> super::Outcome {
    let point = |value: &Value| Some([value[0].as_f64()?, value[1].as_f64()?]);
    let word = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let list: Vec<Clash> = result["clashes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|clash| Clash {
            id: word(&clash["id"]),
            file: word(&clash["file"]),
            summary: word(&clash["summary"]),
            at: point(&clash["ours_at"]).or_else(|| point(&clash["theirs_at"])),
            keep: None,
        })
        .collect();
    let text = format!("You and they changed the same things in {} places. Nothing was changed yet.", list.len());
    let clashes = Clashes { theirs: word(&result["theirs_rev"]), list, at: 0 };
    super::Outcome { ok: false, text, offer: Some(Offer::Choose(clashes)), details: None }
}

pub fn pulled(result: &Value) -> String {
    let errors: Vec<&str> = result["new_errors"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    match errors.len() {
        0 => "Pulled.".to_owned(),
        count => format!("Pulled. The joined design has {count} problems that neither version had. Run the checks.\n{}", errors.join("\n")),
    }
}

impl State {
    pub fn clash_open(&mut self, clashes: Clashes) {
        if clashes.list.is_empty() {
            return;
        }
        self.ui.view = if clashes.kind() == Some(DocKind::Schematic) { View::Schematic } else { self.ui.view };
        self.compare_open(None, Some(clashes.theirs.clone()));
        let Some(compare) = self.vcs.compare.as_mut() else { return };
        compare.mode = Mode::Swipe;
        compare.clash = Some(Box::new(clashes));
        self.clash_show();
    }

    pub fn clash_show(&mut self) {
        let Some(compare) = self.vcs.compare.as_mut() else { return };
        let Some(clashes) = compare.clash.as_deref() else { return };
        let clash = clashes.list[clashes.at].clone();
        if let Some(kind) = clashes.kind()
            && kind != compare.kind
        {
            compare.kind = kind;
            compare.loaded = None;
            self.compare_load();
            return;
        }
        let name = Path::new(&clash.file).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(page) = compare.loaded.as_ref().and_then(|loaded| loaded.pages.iter().position(|page| page.file == name)) {
            self.compare_show_page(page);
        }
        let insets = self.compare_insets();
        let Some(compare) = self.vcs.compare.as_ref() else { return };
        let Some([x, y]) = clash.at else { return };
        let iu = compare.iu_per_mm();
        let corner = |by: f64| V2::new(((x + by) * iu) as i32, ((y + by) * iu) as i32);
        let master = &mut self.canvases[super::compare::CHANGES];
        if master.viewport()[0] > 0.0 {
            let target = master.framing(corner(-FRAMED_MM / 2.0), corner(FRAMED_MM / 2.0), insets);
            master.jump_to(target);
        } else {
            master.fit(corner(-FRAMED_MM / 2.0), corner(FRAMED_MM / 2.0), insets);
        }
        self.compare_follow();
    }

    fn clash_go(&mut self, at: usize) {
        let Some(clashes) = self.vcs.compare.as_mut().and_then(|compare| compare.clash.as_deref_mut()) else { return };
        clashes.at = at.min(clashes.list.len() - 1);
        self.clash_show();
    }

    pub fn clash_keep(&mut self, keep: Keep) {
        let Some(clashes) = self.vcs.compare.as_mut().and_then(|compare| compare.clash.as_deref_mut()) else { return };
        clashes.list[clashes.at].keep = Some(keep);
        let next = (1..clashes.list.len()).map(|step| (clashes.at + step) % clashes.list.len()).find(|&at| clashes.list[at].keep.is_none());
        if let Some(next) = next {
            self.clash_go(next);
        }
    }

    pub fn clash_keep_all(&mut self, keep: Keep) {
        let Some(clashes) = self.vcs.compare.as_mut().and_then(|compare| compare.clash.as_deref_mut()) else { return };
        clashes.list.iter_mut().for_each(|clash| clash.keep = Some(keep));
    }

    pub fn clash_join(&mut self) {
        let Some(clashes) = self.vcs.compare.as_ref().and_then(|compare| compare.clash.as_deref()) else { return };
        if clashes.left() > 0 {
            return;
        }
        let take: Map<String, Value> = clashes.list.iter().map(|clash| (clash.id.clone(), json!(if clash.keep == Some(Keep::Theirs) { "theirs" } else { "ours" }))).collect();
        self.compare_close();
        self.vcs.open = true;
        self.vcs_run("vcs.pull", json!({ "take": take }), "Joining");
    }

    pub fn clash_cancel(&mut self) {
        self.compare_close();
        self.vcs.open = true;
    }

    pub fn clash_key(&mut self, key: &Key) -> bool {
        let Some(at) = self.compare().and_then(|compare| compare.clash.as_deref()).map(|clashes| clashes.at) else { return false };
        match key {
            Key::Escape => self.clash_cancel(),
            Key::Down => self.clash_go(at + 1),
            Key::Up => self.clash_go(at.saturating_sub(1)),
            Key::Enter => self.clash_join(),
            Key::Tab => return false,
            Key::Text(text) => match text.to_ascii_lowercase().as_str() {
                "y" => self.clash_keep(Keep::Yours),
                "t" => self.clash_keep(Keep::Theirs),
                "1" => self.compare_set_mode(Mode::Swipe),
                "2" => self.compare_set_mode(Mode::Before),
                "3" => self.compare_set_mode(Mode::After),
                _ => {}
            },
            _ => {}
        }
        true
    }
}

pub fn header(s: &State, mode: Mode, k: &Kit, lead: f32) -> El {
    let c = &s.theme.c;
    let modes = pill(c).px(4.0).child(
        SegmentedControl::new(&MODE_NAMES, MODES.iter().position(|&known| known == mode))
            .label("View")
            .fit()
            .on_pick(|s: &mut State, index, _| s.compare_set_mode(MODES[index]))
            .build(k)
            .key("clash-mode"),
    );
    row().key("compare-header")
        .pin(Some(lead), Some((crate::shell::frame::BAR_H - space::CONTROL) / 2.0), Some(space::EDGE), None)
        .gap(8.0)
        .items_center()
        .child(pill(c).px(PAD).child(text("Choose what to keep").font(ty::LABEL_STRONG).color(c.ink)))
        .child(spacer())
        .child(modes)
        .child(spacer())
        .child(pill(c).px(4.0).child(Button::new("Cancel").variant(ButtonVariant::Ghost).help("Leave your files as they are (Escape)").on_press(|s: &mut State| s.clash_cancel()).build(k).key("clash-cancel")))
}

pub fn card(s: &State, clashes: &Clashes, k: &Kit, width: f32) -> El {
    let c = &s.theme.c;
    let wide = panel_width(width);
    let now = &clashes.list[clashes.at];
    let choose = |label: &str, keep: Keep, key: &'static str| {
        Button::new(label.to_owned())
            .variant(if now.keep == Some(keep) { ButtonVariant::Submit } else { ButtonVariant::Neutral })
            .on_press(move |s: &mut State| s.clash_keep(keep))
            .build(k)
            .key(key)
    };
    let rows = clashes.list.iter().enumerate().map(|(at, clash)| {
        let kept = match clash.keep {
            Some(Keep::Yours) => "Yours",
            Some(Keep::Theirs) => "Theirs",
            None => "",
        };
        row()
            .key(format!("clash-row-{at}"))
            .px(PAD)
            .py(8.0)
            .gap(8.0)
            .radius(radius::ROW)
            .fill(if at == clashes.at { c.well } else { c.panel.alpha(0.0) })
            .role("button")
            .focusable(true)
            .label(clash.summary.clone())
            .on_press(move |s: &mut State| s.clash_go(at))
            .child(col().grow(1.0).min_w(0.0).child(text(clash.summary.clone()).font(ty::LABEL).color(c.ink).wrap()))
            .child(text(kept).font(ty::LABEL_STRONG).color(c.ink))
    });
    let all = row()
        .gap(8.0)
        .child(Button::new("All yours").variant(ButtonVariant::Ghost).on_press(|s: &mut State| s.clash_keep_all(Keep::Yours)).build(k).key("clash-all-yours"))
        .child(Button::new("All theirs").variant(ButtonVariant::Ghost).on_press(|s: &mut State| s.clash_keep_all(Keep::Theirs)).build(k).key("clash-all-theirs"));
    let left = clashes.left();
    let join = match left {
        0 => Button::new("Join").variant(ButtonVariant::Submit).help("Write the joined files and finish the pull (Enter)").on_press(|s: &mut State| s.clash_join()).build(k).key("clash-join"),
        _ => text(format!("{left} left to choose. Nothing changes until you join.")).font(ty::LABEL).color(c.ink).wrap(),
    };
    surface(c)
        .key("clash-card")
        .absolute(space::EDGE, space::EDGE + space::CONTROL + 8.0)
        .w(wide)
        .clip_rounded(radius::PANEL)
        .child(
            col()
                .px(PAD).py(PAD)
                .gap(8.0)
                .child(text(format!("{} of {}", clashes.at + 1, clashes.list.len())).font(ty::MICRO).color(c.ink))
                .child(text(now.summary.clone()).font(ty::BODY_STRONG).color(c.ink).wrap())
                .child(text(now.file.clone()).font(ty::MICRO).color(c.ink_muted).wrap())
                .child(row().gap(8.0).child(choose("Keep yours", Keep::Yours, "clash-yours")).child(choose("Keep theirs", Keep::Theirs, "clash-theirs"))),
        )
        .child(el().h(0.5).w_full().fill(c.rule))
        .child(crate::shell::chrome::scrolled(col().key("clash-list").py(4.0).max_h(280.0).children(rows)))
        .child(el().h(0.5).w_full().fill(c.rule))
        .child(col().px(PAD).py(PAD).gap(8.0).child(all).child(join))
}

pub fn ring(s: &State, compare: &Compare) -> Option<El> {
    let clashes = compare.clash.as_deref()?;
    let [x, y] = clashes.list[clashes.at].at?;
    compare.loaded.as_ref()?;
    let iu = compare.iu_per_mm();
    let [ax, ay] = s.compare_screen([(x - RING_MM) * iu, (y - RING_MM) * iu]);
    let [bx, by] = s.compare_screen([(x + RING_MM) * iu, (y + RING_MM) * iu]);
    Some(el().key("clash-ring").a11y_hidden().absolute(ax, ay).w(bx - ax).h(by - ay).radius(radius::ROW).border(2.0, s.theme.c.warning))
}
