use crate::shell::feedback::Kind;
mod form;
mod format;
mod help;
mod lists;
mod panels;
mod regulator_book;
mod regulator_dialogs;
mod units;
mod widgets;

use std::path::PathBuf;

use kelvin_engine::core::Engine;
use kelvin_engine::settings::json_settings::JsonSettings;
use kelvin_engine::settings::pcb_calculator_settings::{PcbCalculatorSettings, new_pcb_calculator_settings};
use kelvin_engine::settings::settings_manager::{Platform, calculate_user_settings_path};
use rune::{Cursor, El, col, el, row, text};

use crate::shell::State;
use crate::shell::dialog_shell::{Body as SheetBody, Footer, Primary, Spec, Width, dialog};
use crate::theme::{motion, radius, space, text as ty};
use form::{Body, Event, Form, Panel};

pub const NAV_W: f32 = 232.0;
const NARROW_NAV_W: f32 = 176.0;
const NARROW_BELOW: f32 = 900.0;
const COLUMN_MIN_W: f32 = 448.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    Unit(usize),
    Choice(usize),
    Pick(usize),
    Regulator,
}

const KICAD_PAGES: [i32; 23] = [1, 2, 4, 4, 5, 6, 7, 8, 10, 11, 12, 12, 12, 12, 12, 12, 12, 12, 12, 14, 15, 16, 17];
const TRANSLINE_FIRST: usize = 10;
const TRANSLINE_COUNT: usize = 9;

fn page_of(kicad_page: i32, transline_type: i32) -> usize {
    match kicad_page {
        1 => 0,
        2 => 1,
        3 | 4 => 2,
        5 => 4,
        6 => 5,
        7 => 6,
        8 => 7,
        9 | 10 => 8,
        11 => 9,
        12 => TRANSLINE_FIRST + usize::try_from(transline_type).unwrap_or(0).min(TRANSLINE_COUNT - 1),
        13 | 14 => 19,
        15 => 20,
        16 => 21,
        17 => 22,
        _ => 0,
    }
}

pub struct Calculator {
    pub page: usize,
    forms: Vec<Form>,
    engine: Engine,
    settings: JsonSettings<PcbCalculatorSettings>,
    settings_dir: PathBuf,
    pub menu: Option<Menu>,
    pub standalone: bool,
    reported: bool,
}

pub fn calc(s: &mut State) -> &mut Calculator {
    s.calculator.as_mut().expect("the calculator view is open")
}

pub(super) fn report(result: Result<(), String>, s: &mut State) {
    if let Err(error) = result {
        s.say(Kind::Refusal { near: None }, "Calculator settings not saved", format!("{error}. The values stay for this session; fix the folder to keep them."));
    }
}

pub fn from_args(args: &[String]) -> (Option<Calculator>, Option<PathBuf>) {
    let flag = args.iter().position(|a| a == "--calculator");
    let page = flag.and_then(|i| args.get(i + 1)).filter(|a| panels::all().any(|p| p.slug == a.as_str()));
    let mut rest = args.iter().enumerate().filter(|(i, _)| Some(*i) != flag && !(page.is_some() && Some(*i) == flag.map(|f| f + 1))).map(|(_, a)| PathBuf::from(a));
    let path = rest.next();
    let calculator = flag.map(|_| Calculator::new(page.map(String::as_str), path.is_none()));
    (calculator, path)
}

impl Calculator {
    pub fn new(page: Option<&str>, standalone: bool) -> Calculator {
        let dir = calculate_user_settings_path(Platform::current(), &|name| std::env::var(name).ok(), true, true);
        Calculator::open(page, standalone, dir)
    }

    pub fn open(page: Option<&str>, standalone: bool, settings_dir: PathBuf) -> Calculator {
        let mut settings = new_pcb_calculator_settings();
        let _ = settings.load_from_file(Some(&settings_dir));
        let engine = Engine::empty();
        let mut forms: Vec<Form> = panels::all().map(Form::new).collect();
        for form in &mut forms {
            (form.panel.load)(form, &settings.values);
            (form.panel.on)(form, &engine, Event::Init);
        }
        let saved = page_of(settings.values.last_page, settings.values.translines_type);
        let page = page.and_then(|slug| panels::all().position(|p| p.slug == slug)).unwrap_or(saved);
        Calculator { page, forms, engine, settings, settings_dir, menu: None, standalone, reported: false }
    }

    pub fn store(&mut self) -> Result<(), String> {
        for form in &self.forms {
            (form.panel.save)(form, &mut self.settings.values);
        }
        self.settings.values.last_page = KICAD_PAGES[self.page];
        if let Some(kind) = self.page.checked_sub(TRANSLINE_FIRST).filter(|kind| *kind < TRANSLINE_COUNT) {
            self.settings.values.translines_type = kind as i32;
        }
        match self.settings.try_save_to_file(Some(&self.settings_dir), false) {
            Err(error) if !self.reported => {
                self.reported = true;
                Err(error.to_string())
            }
            _ => Ok(()),
        }
    }

    pub fn current(&self) -> &Form {
        &self.forms[self.page]
    }

    pub fn current_mut(&mut self) -> &mut Form {
        &mut self.forms[self.page]
    }

    fn dispatch(&mut self, event: Event) {
        let form = &mut self.forms[self.page];
        (form.panel.on)(form, &self.engine, event);
    }

    pub fn edited(&mut self, field: usize) {
        self.dispatch(Event::Edit(field));
    }

    pub fn pressed(&mut self, button: usize) -> Result<(), String> {
        self.menu = None;
        self.dispatch(Event::Press(button));
        self.store()
    }

    pub fn choose(&mut self, choice: usize, option: usize) {
        self.forms[self.page].choices[choice] = option;
        self.dispatch(Event::Choice(choice));
    }

    pub fn go(&mut self, page: usize) -> Result<(), String> {
        self.menu = None;
        self.page = page;
        self.store()
    }

    pub fn pick_list(&self, field: usize) -> lists::List {
        match self.current().panel.body {
            Body::Rows(columns) => columns
                .iter()
                .flat_map(|c| c.iter())
                .find_map(|row| match row {
                    form::Row::Pick { field: f, list, .. } if *f == field => Some(*list),
                    _ => None,
                })
                .unwrap_or(&[]),
            Body::Custom(_) => &[],
        }
    }

    pub fn picked(&mut self, menu: Menu, index: usize) -> Result<(), String> {
        self.menu = None;
        match menu {
            Menu::Unit(field) => {
                self.current_mut().fields[field].unit = index;
                self.dispatch(Event::Unit(field));
                Ok(())
            }
            Menu::Choice(choice) => {
                self.choose(choice, index);
                Ok(())
            }
            Menu::Regulator => self.pressed(regulator_book::SELECT + index),
            Menu::Pick(field) => {
                if let Some(entry) = self.pick_list(field).get(index) {
                    self.current_mut().set_text(field, lists::value_of(entry));
                    self.dispatch(Event::Edit(field));
                }
                Ok(())
            }
        }
    }
}

fn nav_item(s: &State, index: usize, panel: &'static Panel, current: bool) -> El {
    let c = &s.theme.c;
    row().key(format!("nav-{}", panel.slug))
        .h(space::ROW_H)
        .px(space::ROW_PAD + 8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if current { c.accent_wash } else { rune::Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::FAST)
        .role("tab")
        .label(panel.title)
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            report(calc(s).go(index), s);
        })
        .child(text(panel.title).font(if current { ty::LABEL_STRONG } else { ty::LABEL }).color(if current { c.ink } else { c.ink_muted }))
}

fn nav(s: &State, calculator: &Calculator, titled: bool, width: f32) -> El {
    let c = &s.theme.c;
    let mut column = crate::shell::chrome::scrolled(col().key("calculator-nav").w(width).h_full().padding(space::EDGE).gap(2.0).fill(c.substrate).border_sides([0.0, 0.0, 0.5, 0.0], c.rule));
    if titled {
        column = column.child(row().h(space::CONTROL).px(space::ROW_PAD).items_center().child(text("Calculator Tools").font(ty::BODY_STRONG).color(c.ink)));
    }
    let mut index = 0;
    for (group, pages) in panels::GROUPS {
        column = column.child(row().h(space::ROW_H + 8.0).px(space::ROW_PAD).items_end().pb(4.0).child(text(*group).font(ty::MICRO).color(c.ink_muted)));
        for panel in *pages {
            column = column.child(nav_item(s, index, panel, calculator.page == index));
            index += 1;
        }
    }
    column
}

fn body(s: &State, calculator: &Calculator) -> El {
    let c = &s.theme.c;
    let form = calculator.current();
    let content = match form.panel.body {
        Body::Rows(columns) => row().flex_wrap().gap(space::EDGE * 2.0).items_start().children(columns.iter().map(|list| {
            col().grow(1.0).min_w(COLUMN_MIN_W).padding(16.0).fill(c.panel).radius(radius::PANEL).border(0.5, c.edge).child(widgets::rows(s, calculator, form, list))
        })),
        Body::Custom(view) => view(s, calculator, form),
    };
    col().key("calculator-body")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(
            row().h(space::CONTROL + space::EDGE)
                .px(space::EDGE * 2.0)
                .items_center()
                .child(text(form.panel.title).font(ty::BODY_STRONG).color(c.ink)),
        )
        .child(crate::shell::chrome::scrolled(col().key("calculator-scroll").grow(1.0).min_h(0.0).px(space::EDGE * 2.0).pb(space::EDGE * 2.0)).child(content))
}

fn close(s: &mut State) {
    report(calc(s).store(), s);
    s.calculator = None;
}

pub fn view(s: &State, calculator: &Calculator, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let form = calculator.current();
    let nav_w = if window[0] < NARROW_BELOW { NARROW_NAV_W } else { NAV_W };
    let menu = calculator.menu.map(|open| widgets::menu(s, calculator, form, open));
    let dialogs = regulator_dialogs::view(s, form, window);
    if calculator.standalone {
        return el().key("calculator")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .fill(c.ground)
            .child(row().w_full().h_full().child(nav(s, calculator, true, nav_w)).child(body(s, calculator)))
            .children(menu)
            .children(dialogs);
    }
    let spec = Spec {
        key: "calculator-dialog",
        scrim: "calculator-scrim",
        content: "calculator-sheet",
        role: "dialog",
        title: "Calculator Tools".to_owned(),
        subject: None,
        width: Width::Wide { ideal: 980.0, max: 1240.0 },
        height_hint: None,
        top: None,
        click_outside: true,
        close: Some(close),
    };
    let footer = Footer::Actions { summary: None, error: false, extra: Vec::new(), cancel: None, primary: Primary::Ready { key: "calculator-close".to_owned(), label: "Close".to_owned(), press: close } };
    let sheet = dialog(s, window, spec, SheetBody::Fill(row().w_full().h_full().child(nav(s, calculator, false, nav_w)).child(body(s, calculator))), footer);
    el().key("calculator")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(sheet)
        .children(menu)
        .children(dialogs)
}
