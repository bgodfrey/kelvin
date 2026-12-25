use rune::{El, Key, KeyEvent, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextArea, TextInput};

use super::analysis::{Form, MARGIN_SIDES, OPTION_FLAGS};
use super::sim;
use super::view::pill;
use crate::shell::State;
use crate::theme::{Colors, text as ty};

const LABEL_W: f32 = 190.0;
const CHIPS_W: f32 = 340.0;
const INPUT_W: f32 = 150.0;
const NET_ROWS: usize = 48;

fn form(s: &State) -> &Form {
    s.simulator.as_ref().and_then(|simulator| simulator.analysis.as_deref()).expect("the form is open while it shows")
}

fn text_mut<'a>(s: &'a mut State, key: &str) -> &'a mut rune::TextEdit {
    sim(s).analysis.as_mut().expect("the form is open while it shows").texts.get_mut(key).expect("the field exists")
}

fn input(s: &State, key: &str, label: &str) -> El {
    let k = &s.simulator.as_ref().expect("the simulator is open").kit;
    let name = key.to_owned();
    let input = TextInput::new(&form(s).texts[key])
        .width(Some(INPUT_W))
        .label(label.to_owned())
        .on_edit(move |s: &mut State| text_mut(s, &name))
        .on_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
            let enter = ev.key == Key::Enter;
            if enter {
                s.simulator_analysis_apply();
            }
            enter
        })
        .build(k)
        .key(format!("sim-analysis-{key}"));
    input
}

fn field(s: &State, c: &Colors, key: &str, label: &str, unit: &str) -> El {
    line(c, label, row().gap(8.0).items_center().child(input(s, key, label)).child(text(unit.to_owned()).font(ty::LABEL).color(c.ink_muted)))
}

fn line(c: &Colors, label: &str, body: El) -> El {
    row().gap(12.0).items_center().child(text(format!("{label}:")).font(ty::LABEL).color(c.ink_muted).w(LABEL_W).shrink()).child(body)
}

fn choices(s: &State, c: &Colors, key: &str, options: &[(&str, &str)]) -> El {
    let current = form(s).choice(key).to_owned();
    row().gap(4.0).flex_wrap().max_w(CHIPS_W).children(options.iter().map(|(value, label)| {
        let (name, chosen) = (key.to_owned(), (*value).to_owned());
        pill(c, &format!("an-{key}-{value}"), label, current == *value, move |s: &mut State| s.simulator_analysis_choose(&name, &chosen))
    }))
}

fn flag(s: &State, c: &Colors, key: &str, label: &str) -> El {
    let name = key.to_owned();
    pill(c, &format!("an-{key}"), label, form(s).flag(key), move |s: &mut State| s.simulator_analysis_flip(&name))
}

fn names(s: &State, c: &Colors, key: &str, label: &str, list: &[String], optional: bool) -> El {
    let current = form(s).choice(key).to_owned();
    let filter = form(s).filter.text.to_lowercase();
    let mut options: Vec<(String, String)> = Vec::new();
    if optional {
        options.push((String::new(), "None".to_owned()));
    }
    options.extend(list.iter().filter(|name| filter.is_empty() || name.to_lowercase().contains(&filter) || **name == current).take(NET_ROWS).map(|name| (name.clone(), name.clone())));
    let chips = row().gap(4.0).flex_wrap().children(options.into_iter().map(|(value, shown)| {
        let name = key.to_owned();
        let pressed = value.clone();
        pill(c, &format!("an-{key}-{value}"), &shown, current == value, move |s: &mut State| s.simulator_analysis_choose(&name, &pressed))
    }));
    line(c, label, chips)
}

fn filter_input(s: &State) -> El {
    let k = &s.simulator.as_ref().expect("the simulator is open").kit;
    TextInput::new(&form(s).filter).width(Some(INPUT_W)).label("Filter").placeholder("Filter").on_edit(|s: &mut State| &mut sim(s).analysis.as_mut().expect("the form is open while it shows").filter).build(k).key("sim-analysis-filter")
}

fn frequency(s: &State, c: &Colors, page: &str, extra: Option<El>) -> Vec<El> {
    let scale = line(c, "Frequency scale", choices(s, c, &format!("{page}.scale"), &[("dec", "Decade"), ("oct", "Octave"), ("lin", "Linear")]));
    let mut rows = vec![scale, field(s, c, &format!("{page}.points"), "Number of points per decade", ""), field(s, c, &format!("{page}.start"), "Start frequency", "Hz"), field(s, c, &format!("{page}.stop"), "Stop frequency", "Hz")];
    rows.extend(extra);
    rows
}

fn units(kind: &str) -> &'static str {
    match kind {
        "V" => "V",
        "I" => "A",
        "R" => "\u{3a9}",
        _ => "\u{b0}C",
    }
}

fn sweep(s: &State, c: &Colors, number: usize) -> Vec<El> {
    let f = form(s);
    let kind = f.choice(&format!("dc.type{number}")).to_owned();
    let sources = f.sources.get(&kind).into_iter().flatten().map(|name| (name.clone(), name.clone()));
    let current = f.choice(&format!("dc.source{number}")).to_owned();
    let chips = row().gap(4.0).flex_wrap().children(sources.map(|(value, shown)| {
        let name = format!("dc.source{number}");
        let pressed = value.clone();
        pill(c, &format!("an-dc-source{number}-{value}"), &shown, current == value, move |s: &mut State| s.simulator_analysis_choose(&name, &pressed))
    }));
    vec![
        line(c, "Sweep type", choices(s, c, &format!("dc.type{number}"), &[("V", "V"), ("I", "I"), ("R", "R"), ("TEMP", "TEMP")])),
        line(c, "Source", if kind == "TEMP" { text("TEMP").font(ty::LABEL).color(c.ink).into() } else { chips }),
        field(s, c, &format!("dc.start{number}"), "Starting value", units(&kind)),
        field(s, c, &format!("dc.stop{number}"), "Final value", units(&kind)),
        field(s, c, &format!("dc.incr{number}"), "Increment step", units(&kind)),
    ]
}

fn page(s: &State, c: &Colors) -> Vec<El> {
    let f = form(s);
    match f.page.as_str() {
        "ac" => frequency(s, c, "ac", None),
        "sp" => frequency(s, c, "sp", Some(flag(s, c, "sp.noise", "Compute noise current correlation matrix"))),
        "dc" => {
            let second = f.flag("dc.enable2");
            let first = col().gap(10.0).child(text("Source 1").font(ty::LABEL_STRONG).color(c.ink)).children(sweep(s, c, 1));
            let swap = second.then(|| pill(c, "an-dc-swap", "Swap sources", false, |s: &mut State| s.simulator_analysis_swap()));
            let other = col().gap(10.0).child(row().gap(8.0).items_center().child(flag(s, c, "dc.enable2", "Source 2")).children(swap)).children(second.then(|| sweep(s, c, 2)).into_iter().flatten());
            vec![row().gap(40.0).items_start().child(first).child(other)]
        }
        "tran" => vec![
            field(s, c, "tran.step", "Time step", "seconds"),
            field(s, c, "tran.final", "Final time", "seconds"),
            field(s, c, "tran.initial", "Initial time (optional; default 0)", "seconds"),
            field(s, c, "tran.max_step", "Max time step (optional; default min{tstep, (tstop-tstart)/50})", "seconds"),
            flag(s, c, "tran.uic", "Use initial conditions"),
        ],
        "fft" => {
            let chips = row().gap(4.0).flex_wrap().children(f.matching_signals().take(NET_ROWS).map(|signal| {
                let pressed = signal.clone();
                pill(c, &format!("an-fft-{signal}"), signal, f.selected.contains(signal), move |s: &mut State| s.simulator_analysis_signal(&pressed))
            }));
            let note = f.signals.is_empty().then(|| text("Run the simulation once to list the signals.").font(ty::LABEL).color(c.ink_muted));
            vec![line(c, "Input signals", filter_input(s)), chips, flag(s, c, "fft.linearize", "Linearize inputs before performing FFT")].into_iter().chain(note.map(Into::into)).collect()
        }
        "pz" => vec![
            line(c, "Transfer function", choices(s, c, "pz.function", &[("vol", "(output voltage) / (input voltage)"), ("cur", "(output voltage) / (input current)")])),
            line(c, "Find", choices(s, c, "pz.find", &[("both", "Poles and Zeros"), ("poles", "Poles"), ("zeros", "Zeros")])),
            line(c, "Filter nets", filter_input(s)),
            names(s, c, "pz.input", "Input", &f.nets, false),
            names(s, c, "pz.input_ref", "Input ref", &f.nets, false),
            names(s, c, "pz.output", "Output", &f.nets, false),
            names(s, c, "pz.output_ref", "Output ref", &f.nets, false),
        ],
        "noise" => {
            let mut rows = vec![line(c, "Filter nets", filter_input(s)), names(s, c, "noise.measured", "Measured node", &f.nets, false), names(s, c, "noise.reference", "Reference node (optional; default GND)", &f.nets, true), names(s, c, "noise.source", "Noise source", &f.noise_sources, false)];
            rows.extend(frequency(s, c, "noise", Some(flag(s, c, "noise.all", "Save contributions from all noise generators"))));
            rows
        }
        "custom" => {
            let k = &s.simulator.as_ref().expect("the simulator is open").kit;
            vec![text("SPICE directives:").font(ty::LABEL).color(c.ink_muted).into(), TextArea::new(&f.custom).label("SPICE directives").rows(8).width(None).on_edit(|s: &mut State| &mut sim(s).analysis.as_mut().expect("the form is open while it shows").custom).build(k).key("sim-analysis-custom")]
        }
        _ => vec![text("The operating point has no settings.").font(ty::LABEL).color(c.ink_muted).into()],
    }
}

fn margins_row(s: &State, c: &Colors) -> El {
    let margins = row().gap(8.0).items_center().flex_wrap().children(MARGIN_SIDES.iter().zip(["Top", "Right", "Bottom", "Left"]).flat_map(|(side, label)| [text(format!("{label}:")).font(ty::LABEL).color(c.ink_muted).into(), input(s, &format!("plot.margin_{side}"), label)]));
    line(c, "Margins", margins)
}

fn settings(s: &State, c: &Colors) -> Vec<El> {
    let f = form(s);
    let labels = ["Add full path for .include library directives", "Save all voltages", "Save all currents", "Save all power dissipations", "Save all digital event data"];
    let options = row().gap(4.0).flex_wrap().children(OPTION_FLAGS.iter().zip(labels).map(|((key, _), label)| flag(s, c, key, label)));
    let plot = row().gap(4.0).flex_wrap().child(flag(s, c, "plot.grid", "Show grid")).child(flag(s, c, "plot.legend", "Show legend")).child(flag(s, c, "plot.dotted", "Dotted current/phase"));
    let compat = line(c, "Compatibility mode", choices(s, c, "options.compat", &[("0", "User configuration"), ("1", "Spice"), ("2", "PSpice"), ("3", "LTSpice"), ("4", "PSpice and LTSpice"), ("5", "HSpice")]));
    let mut rows: Vec<El> = vec![text("Netlist options").font(ty::LABEL_STRONG).color(c.ink).into(), options, compat, text("Plot setup").font(ty::LABEL_STRONG).color(c.ink).into(), plot];
    for (slot, name) in &f.axes {
        let body = row().gap(8.0).items_center().child(flag(s, c, &format!("plot.lock{slot}"), &format!("Fixed {name} scale"))).child(text("Min").font(ty::LABEL).color(c.ink_muted)).child(input(s, &format!("plot.min{slot}"), "Minimum")).child(text("Max").font(ty::LABEL).color(c.ink_muted)).child(input(s, &format!("plot.max{slot}"), "Maximum"));
        rows.push(body);
    }
    rows
}

pub fn panel(s: &State, c: &Colors, w: f32, h: f32, step_footer: bool) -> El {
    let f = form(s);
    let k = &s.simulator.as_ref().expect("the simulator is open").kit;
    let kinds = f.new_tab.then(|| {
        row().gap(4.0).flex_wrap().children(f.types.iter().map(|(kind, label)| {
            let (pressed, shown) = (kind.clone(), label.split("  ").next().unwrap_or(label).to_owned());
            pill(c, &format!("an-page-{kind}"), &shown, f.page == *kind, move |s: &mut State| s.simulator_analysis_page(&pressed))
        }))
    });
    let error = f.error.as_ref().map(|message| text(message).font(ty::LABEL).color(c.error));
    let buttons = row()
        .gap(8.0)
        .items_center()
        .child(spacer())
        .child(Button::new("Back").control_size(ControlSize::Regular).on_press(|s: &mut State| s.simulator_analysis_cancel()).build(k).key("sim-analysis-back"))
        .child(Button::new("Apply analysis").variant(ButtonVariant::Submit).control_size(ControlSize::Regular).on_press(|s: &mut State| s.simulator_analysis_apply()).build(k).key("sim-analysis-ok"));
    let body = col().px(16.0).py(12.0).gap(10.0).child(text(&f.title).font(ty::BODY_STRONG).color(c.ink)).children(kinds).children(page(s, c)).children(settings(s, c)).children(error);
    col().w(w)
        .h(h)
        .child(crate::shell::chrome::scrolled(col().grow(1.0).min_h(0.0)).child(body))
        .child(col().px(16.0).py(8.0).border_sides([0.5, 0.0, 0.0, 0.0], c.rule).child(margins_row(s, c)))
        .children((!step_footer).then(|| buttons.h(48.0).px(16.0).border_sides([0.5, 0.0, 0.0, 0.0], c.rule)))
}
