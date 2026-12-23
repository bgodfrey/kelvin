// Port of KiCad 10.0.8 pcbnew/dialogs/panel_setup_tuning_profiles.cpp and
// pcbnew/dialogs/panel_setup_tuning_profile_info.cpp.

use std::collections::BTreeMap;

use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, format_g};
use rune::{Color, Cursor, El, TextEdit, col, row, spacer, text};
use rune_kit::{Checkbox, IconButton, IconButtonVariant, Kit, Select};
use serde_json::{Value, json};

use super::fields::{Length, input, unit_input, required, units_label};
use super::{Body, Fault, body_mut, dialog, toggle_menu};
use crate::shell::{State, icons};
use crate::theme::{Colors, radius, text as ty};

const GAP: f32 = 6.0;
const LAYER_W: f32 = 112.0;
const VALUE_W: f32 = 80.0;
const BUTTON_W: f32 = 24.0;
const NAME_W: f32 = 180.0;
const IMPEDANCE_W: f32 = 72.0;
const TYPES: [&str; 2] = ["Single", "Differential"];
const NONE: &str = "<None>";

struct Track {
    signal: String,
    top: Option<String>,
    bottom: Option<String>,
    width: Length,
    gap: Length,
    delay: Length,
}

struct ViaOverride {
    layers: [String; 4],
    delay: Length,
}

struct Profile {
    synced: String,
    name: TextEdit,
    differential: bool,
    impedance: TextEdit,
    time_domain: bool,
    via_delay: Length,
    tracks: Vec<Track>,
    vias: Vec<ViaOverride>,
}

pub struct Draft {
    layers: Vec<(String, String)>,
    profiles: Vec<Profile>,
    current: usize,
    notice: Option<String>,
}

impl Draft {
    pub fn names(&self) -> Vec<String> {
        self.profiles.iter().map(|profile| profile.name.text.clone()).filter(|name| !name.is_empty()).collect()
    }
}

fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::Profiles(d) => d,
        _ => unreachable!("the current page is Tuning Profiles"),
    }
}

fn delay_units(units: EdaUnits) -> EdaUnits {
    if matches!(units, EdaUnits::Mils | EdaUnits::Inch) { EdaUnits::PsPerInch } else { EdaUnits::PsPerCm }
}

fn delay_label(units: EdaUnits) -> &'static str {
    if delay_units(units) == EdaUnits::PsPerInch { "ps/in" } else { "ps/cm" }
}

fn impedance(text: &str) -> Option<f64> {
    text.trim_start().parse::<f64>().ok()
}

fn layer_of(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

impl Draft {
    pub fn load(value: &Value, units: EdaUnits) -> Draft {
        let layers: Vec<(String, String)> = value["layers"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|l| (l["layer"].as_str().unwrap_or_default().to_owned(), l["name"].as_str().unwrap_or_default().to_owned()))
            .collect();
        let mut draft = Draft { layers, profiles: Vec::new(), current: 0, notice: None };
        for profile in value["profiles"].as_array().into_iter().flatten() {
            let name = profile["name"].as_str().unwrap_or_default().to_owned();
            let length = |key: &str, entry: &Value| Length::new(Some(entry[key].as_i64().unwrap_or(0)), units);
            let delay = |entry: &Value, kind: EdaDataType, units: EdaUnits| Length::of(Some(entry["delay"].as_i64().unwrap_or(0)), units, kind);
            let tracks = profile["tracks"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|t| Track {
                    signal: draft.known(layer_of(&t["signal_layer"])).unwrap_or_else(|| draft.first()),
                    top: draft.known(layer_of(&t["top_reference_layer"])),
                    bottom: draft.known(layer_of(&t["bottom_reference_layer"])),
                    width: length("width", t),
                    gap: length("diff_pair_gap", t),
                    delay: delay(t, EdaDataType::LengthDelay, delay_units(units)),
                })
                .collect();
            let vias = profile["via_overrides"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|v| {
                    let from = |key: &str| draft.known(layer_of(&v[key])).unwrap_or_else(|| draft.first());
                    let to = |key: &str| draft.known(layer_of(&v[key])).unwrap_or_else(|| draft.last());
                    ViaOverride {
                        layers: [from("signal_layer_from"), to("signal_layer_to"), from("via_layer_from"), to("via_layer_to")],
                        delay: delay(v, EdaDataType::Time, EdaUnits::Ps),
                    }
                })
                .collect();
            draft.profiles.push(Profile {
                synced: name.clone(),
                name: TextEdit::new(&name),
                differential: profile["type"] == "differential",
                impedance: TextEdit::new(&format_g(profile["target_impedance"].as_f64().unwrap_or(0.0), 6)),
                time_domain: profile["enable_time_domain_tuning"].as_bool().unwrap_or(false),
                via_delay: Length::of(Some(profile["via_prop_delay"].as_i64().unwrap_or(0)), delay_units(units), EdaDataType::LengthDelay),
                tracks,
                vias,
            });
        }
        draft
    }

    fn known(&self, layer: Option<String>) -> Option<String> {
        layer.filter(|layer| self.layers.iter().any(|(l, _)| l == layer))
    }

    fn first(&self) -> String {
        self.layers.first().map(|(l, _)| l.clone()).unwrap_or_default()
    }

    fn last(&self) -> String {
        self.layers.last().map(|(l, _)| l.clone()).unwrap_or_default()
    }

    fn shown(&self, layer: Option<&String>) -> String {
        layer.and_then(|layer| self.layers.iter().find(|(l, _)| l == layer)).map_or_else(|| NONE.to_owned(), |(_, name)| name.clone())
    }

    fn picked(&self, name: &str) -> Option<String> {
        self.layers.iter().find(|(_, n)| n == name).map(|(l, _)| l.clone())
    }

    pub fn args(&self, units: EdaUnits) -> Result<Value, (String, String)> {
        let mut profiles = Vec::new();
        for (p, profile) in self.profiles.iter().enumerate() {
            let impedance = impedance(&profile.impedance.text).ok_or_else(|| (format!("tuning-{p}-impedance"), "The text is not a number.".to_owned()))?;
            let mut tracks = Vec::new();
            for (r, t) in profile.tracks.iter().enumerate() {
                tracks.push(json!({
                    "signal_layer": t.signal,
                    "top_reference_layer": t.top,
                    "bottom_reference_layer": t.bottom,
                    "width": required(&t.width, units, &format!("tuning-{p}-track-{r}-width"))?,
                    "diff_pair_gap": required(&t.gap, units, &format!("tuning-{p}-track-{r}-gap"))?,
                    "delay": required(&t.delay, delay_units(units), &format!("tuning-{p}-track-{r}-delay"))?,
                }));
            }
            let mut vias = Vec::new();
            for (r, v) in profile.vias.iter().enumerate() {
                vias.push(json!({
                    "signal_layer_from": v.layers[0],
                    "signal_layer_to": v.layers[1],
                    "via_layer_from": v.layers[2],
                    "via_layer_to": v.layers[3],
                    "delay": required(&v.delay, EdaUnits::Ps, &format!("tuning-{p}-via-{r}-delay"))?,
                }));
            }
            profiles.push(json!({
                "name": profile.name.text,
                "type": if profile.differential { "differential" } else { "single" },
                "target_impedance": impedance,
                "enable_time_domain_tuning": profile.time_domain,
                "via_prop_delay": required(&profile.via_delay, delay_units(units), &format!("tuning-{p}-via-delay"))?,
                "tracks": tracks,
                "via_overrides": vias,
            }));
        }
        let renames: BTreeMap<&str, &str> = self
            .profiles
            .iter()
            .filter(|p| !p.name.text.is_empty() && !p.synced.is_empty() && p.synced != p.name.text)
            .map(|p| (p.synced.as_str(), p.name.text.as_str()))
            .collect();
        Ok(json!({ "profiles": profiles, "renames": renames }))
    }

    pub fn view(&self, s: &State, k: &Kit, fault: Option<&Fault>, units: EdaUnits, layer: &mut Vec<El>) -> El {
        let c = &s.theme.c;
        if self.profiles.is_empty() {
            return super::empty_page(s, "No tuning profiles.", "setup-add-profile", "Add tuning profile", |s, tx| {
                add_profile(s);
                tx.focus_when_shown("tuning-0-name", true);
            });
        }
        let current = self.current.min(self.profiles.len() - 1);
        let tabs = self.profiles.iter().enumerate().map(|(i, p)| {
            let on = i == current;
            let label = if p.name.text.is_empty() && p.synced.is_empty() { "Profile ".to_owned() } else { p.name.text.clone() };
            row()
                .key(format!("tuning-tab-{i}"))
                .h(28.0)
                .px(12.0)
                .items_center()
                .radius(radius::ROW)
                .fill(if on { c.active } else { Color::TRANSPARENT })
                .hover(if on { c.active } else { c.hover }).press(c.pressed)
                .cursor(Cursor::Pointer)
                .role("tab")
                .label(label.clone())
                .on_press_tx(move |s: &mut State, tx| {
                    tx.instant();
                    dialog(s).menu = None;
                    draft(s).current = i;
                })
                .child(text(label).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(if on { c.ink } else { c.ink_muted }))
        });
        let body = self.profile_view(s, k, fault, units, layer, current, &self.profiles[current]);
        let actions = row()
            .gap(2.0)
            .child(
                IconButton::new(&icons::ADD).variant(IconButtonVariant::Ghost).label("Add Tuning Profile").on_press(add_profile).build(k),
            )
            .child(
                IconButton::new(&icons::REMOVE)
                    .variant(IconButtonVariant::Ghost)
                    .label("Remove Tuning Profile")
                    .on_press(move |s: &mut State| {
                        let d = draft(s);
                        d.profiles.remove(current);
                        d.current = current.min(d.profiles.len().saturating_sub(1));
                    })
                    .build(k),
            );
        col()
            .gap(8.0)
            .child(row().gap(2.0).children(tabs))
            .child(col().w_full().padding(12.0).radius(radius::TIP).border(1.0, c.edge).child(body))
            .child(actions)
    }

    fn profile_view(&self, s: &State, k: &Kit, fault: Option<&Fault>, units: EdaUnits, layer: &mut Vec<El>, p: usize, profile: &Profile) -> El {
        let c = &s.theme.c;
        let menu = s.setup.as_ref().and_then(|d| d.menu.clone());
        let label = |t: &'static str| text(t).font(ty::LABEL).color(c.ink);
        let type_key = format!("tuning-{p}-type");
        let toggle = type_key.clone();
        let kind = Select::new(type_key.clone(), &TYPES)
            .width(120.0)
            .current(Some(TYPES[usize::from(profile.differential)]))
            .label("Type")
            .open(menu.as_deref() == Some(type_key.as_str()))
            .on_toggle(move |s: &mut State| toggle_menu(s, &toggle))
            .on_close(|s: &mut State| dialog(s).menu = None)
            .on_choose(move |s: &mut State, picked, _| {
                dialog(s).menu = None;
                draft(s).profiles[p].differential = picked == TYPES[1];
            })
            .build(k, layer);
        let head = row()
            .gap(8.0)
            .items_center()
            .child(label("Name:"))
            .child(input(k, &profile.name, format!("tuning-{p}-name"), false, NAME_W, move |s: &mut State| &mut draft(s).profiles[p].name))
            .child(row().w(8.0))
            .child(label("Type:"))
            .child(kind)
            .child(row().w(8.0))
            .child(label("Target impedance:"))
            .child(input(k, &profile.impedance, format!("tuning-{p}-impedance"), fault.is_some_and(|f| f.field == format!("tuning-{p}-impedance")), IMPEDANCE_W, move |s: &mut State| &mut draft(s).profiles[p].impedance))
            .child(text("ohms").font(ty::LABEL).color(c.ink_muted));
        let time_domain = Checkbox::new(profile.time_domain)
            .label("Enable time domain tuning")
            .on_toggle(move |s: &mut State| {
                let profile = &mut draft(s).profiles[p];
                profile.time_domain = !profile.time_domain;
            })
            .build(k);
        let via_delay = row()
            .gap(8.0)
            .items_center()
            .child(label("Global unit delay:"))
            .child(unit_input(k, &profile.via_delay.edit, format!("tuning-{p}-via-delay"), fault.is_some_and(|f| f.field == format!("tuning-{p}-via-delay")), VALUE_W, delay_label(units), move |s: &mut State| &mut draft(s).profiles[p].via_delay.edit));
        col()
            .gap(10.0)
            .child(head)
            .child(time_domain)
            .child(row().w_full().h(1.0).fill(c.rule))
            .child(text("Track Propagation").font(ty::LABEL_STRONG).color(c.ink))
            .child(self.tracks_view(s, k, fault, units, layer, p, profile))
            .children(self.notice.clone().map(|notice| text(notice).font(ty::LABEL).color(c.error)))
            .child(row().w_full().h(1.0).fill(c.rule))
            .child(row().items_center().child(text("Via Propagation").font(ty::LABEL_STRONG).color(c.ink)).child(spacer()).child(via_delay))
            .child(label("Via delay overrides:"))
            .child(self.vias_view(s, k, fault, layer, p, profile))
    }

    #[allow(clippy::too_many_arguments)]
    fn layer_select(&self, s: &State, k: &Kit, layer: &mut Vec<El>, key: String, label: &'static str, current: String, none: bool, choose: impl Fn(&mut Draft, Option<String>) + Clone + 'static) -> El {
        let menu = s.setup.as_ref().and_then(|d| d.menu.clone());
        let mut options: Vec<String> = if none { vec![NONE.to_owned()] } else { Vec::new() };
        options.extend(self.layers.iter().map(|(_, name)| name.clone()));
        let toggle = key.clone();
        let select = Select::new(key.clone(), &options)
            .width(LAYER_W)
            .current(Some(current.as_str()))
            .label(label)
            .open(menu.as_deref() == Some(key.as_str()))
            .on_toggle(move |s: &mut State| toggle_menu(s, &toggle))
            .on_close(|s: &mut State| dialog(s).menu = None)
            .on_choose(move |s: &mut State, picked, _| {
                dialog(s).menu = None;
                let d = draft(s);
                let layer = d.picked(picked);
                choose(d, layer);
            })
            .build(k, layer);
        row().w(LAYER_W).min_w(LAYER_W).child(select)
    }

    fn tracks_view(&self, s: &State, k: &Kit, fault: Option<&Fault>, units: EdaUnits, layer: &mut Vec<El>, p: usize, profile: &Profile) -> El {
        let c = &s.theme.c;
        let head = |label, w| head(c, label, w);
        let value_w = VALUE_W + BUTTON_W + 2.0;
        let unit = units_label(units);
        let header = row()
            .gap(GAP)
            .child(head("Signal Layer", LAYER_W))
            .child(head("Top Reference", LAYER_W))
            .child(head("Bottom Reference", LAYER_W))
            .child(head("Track Width", value_w))
            .children(profile.differential.then(|| head("Diff Pair Gap", value_w)))
            .child(head("Unit Delay", value_w));
        let rows = profile.tracks.iter().enumerate().map(|(r, track)| {
            let value = |key: &str, length: &Length, pick: fn(&mut Track) -> &mut Length, solve: &'static str| {
                let field = format!("tuning-{p}-track-{r}-{key}");
                let invalid = fault.is_some_and(|f| f.field == field);
                row()
                    .w(value_w)
                    .min_w(value_w)
                    .gap(2.0)
                    .items_center()
                    .child(unit_input(k, &length.edit, field, invalid, VALUE_W, if key == "delay" { delay_label(units) } else { unit }, move |s: &mut State| &mut pick(&mut draft(s).profiles[p].tracks[r]).edit))
                    .child(
                        IconButton::new(&icons::REFRESH)
                            .variant(IconButtonVariant::Ghost)
                            .label(format!("Calculate {}", solve.replace('_', " ")))
                            .on_press(move |s: &mut State| calculate(s, p, r, solve))
                            .build(k),
                    )
            };
            row()
                .gap(GAP)
                .items_center()
                .child(self.layer_select(s, k, layer, format!("tuning-{p}-track-{r}-signal"), "Signal Layer", self.shown(Some(&track.signal)), false, move |d, l| {
                    if let Some(l) = l {
                        d.profiles[p].tracks[r].signal = l;
                    }
                }))
                .child(self.layer_select(s, k, layer, format!("tuning-{p}-track-{r}-top"), "Top Reference", self.shown(track.top.as_ref()), true, move |d, l| d.profiles[p].tracks[r].top = l))
                .child(self.layer_select(s, k, layer, format!("tuning-{p}-track-{r}-bottom"), "Bottom Reference", self.shown(track.bottom.as_ref()), true, move |d, l| d.profiles[p].tracks[r].bottom = l))
                .child(value("width", &track.width, |t| &mut t.width, "width"))
                .children(profile.differential.then(|| value("gap", &track.gap, |t| &mut t.gap, "diff_pair_gap")))
                .child(value("delay", &track.delay, |t| &mut t.delay, "delay"))
                .child(remove(k, "Remove Track Row", move |s: &mut State| {
                    draft(s).profiles[p].tracks.remove(r);
                }))
        });
        col()
            .gap(4.0)
            .child(header)
            .children(rows)
            .child(row().child(add(k, "Add Track Row", move |s: &mut State| add_track(s, p))))
    }

    fn vias_view(&self, s: &State, k: &Kit, fault: Option<&Fault>, layer: &mut Vec<El>, p: usize, profile: &Profile) -> El {
        let c = &s.theme.c;
        let head = |label, w| head(c, label, w);
        const TITLES: [&str; 4] = ["Signal Layer From", "Signal Layer To", "Via Layer From", "Via Layer To"];
        let header = row().gap(GAP).children(TITLES.into_iter().map(|title| head(title, LAYER_W))).child(head("Delay", VALUE_W));
        let rows = profile.vias.iter().enumerate().map(|(r, via)| {
            let selects = (0..4).map(|n| {
                self.layer_select(s, k, layer, format!("tuning-{p}-via-{r}-{n}"), TITLES[n], self.shown(Some(&via.layers[n])), false, move |d, l| {
                    if let Some(l) = l {
                        d.profiles[p].vias[r].layers[n] = l;
                    }
                })
            });
            row()
                .gap(GAP)
                .items_center()
                .children(selects.collect::<Vec<_>>())
                .child(unit_input(k, &via.delay.edit, format!("tuning-{p}-via-{r}-delay"), fault.is_some_and(|f| f.field == format!("tuning-{p}-via-{r}-delay")), VALUE_W, "ps", move |s: &mut State| &mut draft(s).profiles[p].vias[r].delay.edit))
                .child(remove(k, "Remove Via Override", move |s: &mut State| {
                    draft(s).profiles[p].vias.remove(r);
                }))
        });
        col()
            .gap(4.0)
            .child(header)
            .children(rows.collect::<Vec<_>>())
            .child(row().child(add(k, "Add Via Override", move |s: &mut State| add_via(s, p))))
    }
}

fn head(c: &Colors, label: &'static str, w: f32) -> El {
    row().w(w).min_w(w).pl(8.0).gap(4.0).child(text(label).font(ty::LABEL).color(c.ink_muted))
}

fn add(k: &Kit, label: &'static str, press: impl Fn(&mut State) + 'static) -> El {
    IconButton::new(&icons::ADD).variant(IconButtonVariant::Ghost).label(label).on_press(press).build(k)
}

fn remove(k: &Kit, label: &'static str, press: impl Fn(&mut State) + 'static) -> El {
    IconButton::new(&icons::REMOVE).variant(IconButtonVariant::Ghost).label(label).on_press(press).build(k)
}

fn add_profile(s: &mut State) {
    let units = dialog(s).units;
    let d = draft(s);
    d.profiles.push(Profile {
        synced: String::new(),
        name: TextEdit::new(""),
        differential: false,
        impedance: TextEdit::new("0"),
        time_domain: false,
        via_delay: Length::of(Some(0), delay_units(units), EdaDataType::LengthDelay),
        tracks: Vec::new(),
        vias: Vec::new(),
    });
    d.current = d.profiles.len() - 1;
}

pub(super) fn scene(s: &mut State) {
    add_profile(s);
    let profile = &mut draft(s).profiles[0];
    profile.name = TextEdit::new("DDR4 data");
    profile.differential = true;
    profile.impedance = TextEdit::new("90");
    profile.time_domain = true;
    add_track(s, 0);
    add_track(s, 0);
    add_via(s, 0);
    draft(s).profiles[0].tracks[0].gap.edit = TextEdit::new("0.15");
    calculate(s, 0, 0, "width");
}

fn add_track(s: &mut State, p: usize) {
    let units = dialog(s).units;
    let d = draft(s);
    let names: Vec<String> = d.layers.iter().map(|(l, _)| l.clone()).collect();
    let front = |track: &mut Track| {
        track.signal = names.first().cloned().unwrap_or_default();
        track.bottom = names.get(1).cloned();
    };
    let mut track = Track {
        signal: String::new(),
        top: None,
        bottom: None,
        width: Length::new(Some(0), units),
        gap: Length::new(Some(0), units),
        delay: Length::of(Some(0), delay_units(units), EdaDataType::LengthDelay),
    };
    match d.profiles[p].tracks.last().map(|last| names.iter().position(|n| *n == last.signal)) {
        None => front(&mut track),
        Some(None) => {}
        Some(Some(at)) if at + 1 == names.len() => front(&mut track),
        Some(Some(at)) => {
            track.signal = names[at + 1].clone();
            track.top = Some(names[at].clone());
            track.bottom = names.get(at + 2).cloned();
        }
    }
    if track.signal.is_empty() {
        track.signal = d.first();
    }
    d.profiles[p].tracks.push(track);
}

fn add_via(s: &mut State, p: usize) {
    let d = draft(s);
    let (first, last) = (d.first(), d.last());
    d.profiles[p].vias.push(ViaOverride { layers: [first.clone(), last.clone(), first, last], delay: Length::of(Some(0), EdaUnits::Ps, EdaDataType::Time) });
}

fn calculate(s: &mut State, p: usize, r: usize, solve: &'static str) {
    let Some(d) = s.setup.as_ref() else { return };
    let units = d.units;
    let Body::Profiles(draft) = &d.pages[d.current].body else { return };
    let profile = &draft.profiles[p];
    let track = &profile.tracks[r];
    let (width, gap) = match (track.width.get(units), track.gap.get(units)) {
        (Ok(width), Ok(gap)) => (width, gap),
        (Err(message), _) | (_, Err(message)) => {
            self::draft(s).notice = Some(message);
            return;
        }
    };
    let args = json!({
        "type": if profile.differential { "differential" } else { "single" },
        "target_impedance": impedance(&profile.impedance.text).unwrap_or(-1.0),
        "signal_layer": track.signal,
        "top_reference_layer": track.top,
        "bottom_reference_layer": track.bottom,
        "width": width,
        "diff_pair_gap": gap,
        "solve": solve,
    });
    let Some(engine) = s.engine.as_ref() else { return };
    let result = engine.query("tuning_profile.calculate", &args);
    let draft = self::draft(s);
    match result {
        Err(error) => draft.notice = Some(error.to_string()),
        Ok(values) => {
            draft.notice = None;
            let track = &mut draft.profiles[p].tracks[r];
            if let Some(width) = values["width"].as_i64() {
                track.width = Length::new(Some(width), units);
            }
            if let Some(gap) = values["diff_pair_gap"].as_i64() {
                track.gap = Length::new(Some(gap), units);
            }
            if let Some(delay) = values["delay"].as_i64() {
                track.delay = Length::of(Some(delay), delay_units(units), EdaDataType::LengthDelay);
            }
        }
    }
}
