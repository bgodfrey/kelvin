// Port of KiCad 10.0.8 common/dialogs/dialog_HTML_reporter_base.cpp (DIALOG_HTML_REPORTER: the dialog Report with a message box and OK), common/dialogs/dialog_book_reporter.cpp (DIALOG_BOOK_REPORTER: a notebook of message boxes, AddHTMLPage, DeleteAllPages, OnErrorLinkClicked) and common/widgets/wx_html_report_box.cpp (Report, Flush, Clear), with the Clear button of STATUSBAR_WARNING_REPORTER_DIALOG of common/widgets/kistatusbar.cpp.

use rune::{Cursor, El, col, el, row, text};

use crate::shell::State;
use crate::shell::checks::inspect::{Block, blocks};
use crate::shell::checks::{follow, report_block};
use crate::shell::dialog_shell::{Action, Body, Footer, Primary, Spec, Width, dialog};
use crate::theme::{kit, radius, text as ty};

const CARD_W: f32 = 700.0;
const BOX_H: f32 = 360.0;

pub struct Page {
    pub title: String,
    pub lines: Vec<String>,
}

pub struct Report {
    pub name: String,
    pub title: String,
    pub pages: Vec<Page>,
    pub page: usize,
    pub book: bool,
    pub clearable: bool,
}

impl Report {
    pub fn html(title: &str, lines: Vec<String>) -> Report {
        Report { name: String::new(), title: title.to_owned(), pages: vec![Page { title: String::new(), lines }], page: 0, book: false, clearable: false }
    }

    pub fn book(name: &str, title: &str) -> Report {
        Report { name: name.to_owned(), title: title.to_owned(), pages: Vec::new(), page: 0, book: true, clearable: false }
    }

    pub fn add_html_page(&mut self, title: &str, lines: Vec<String>) {
        self.pages.push(Page { title: title.to_owned(), lines });
    }

    pub fn shown(&self) -> Vec<Block> {
        self.pages.get(self.page).map(|page| blocks(&page.lines)).unwrap_or_default()
    }
}

impl State {
    pub fn show_report(&mut self, report: Report) {
        self.report = Some(report);
    }

    pub fn close_report(&mut self) {
        self.report = None;
    }

    pub fn clear_report(&mut self) {
        if let Some(report) = self.report.as_mut() {
            report.pages.iter_mut().for_each(|page| page.lines.clear());
        }
        self.report = None;
    }
}

fn tab(key: String, label: &str, on: bool, c: &crate::theme::Colors, pick: impl Fn(&mut State) + 'static) -> El {
    row().key(key)
        .h(28.0)
        .px(12.0)
        .items_center()
        .radius(radius::TIP)
        .fill(if on { c.active } else { rune::Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .role("tab")
        .checked(on)
        .label(label.to_owned())
        .focusable(true)
        .on_press_tx(move |s: &mut State, tx| {
            tx.instant();
            pick(s);
        })
        .child(text(label.to_owned()).font(ty::LABEL).color(if on { c.ink } else { c.ink_muted }))
}

pub fn view(s: &State, window: [f32; 2]) -> Option<El> {
    let report = s.report.as_ref()?;
    let c = &s.theme.c;
    let k = &kit(c);
    let shown = report.shown();
    let tabs = report.book.then(|| {
        row().gap(2.0).role("tablist").label("Reports").children(report.pages.iter().enumerate().map(|(i, page)| {
            tab(format!("report-page-{i}"), &page.title, i == report.page, c, move |s: &mut State| {
                if let Some(report) = s.report.as_mut() {
                    report.page = i;
                }
            })
        }))
    });
    let messages = if shown.is_empty() {
        col().key("report-box").h(BOX_H).padding(10.0).child(text("No messages.").font(ty::LABEL).color(c.ink_muted))
    } else {
        crate::shell::chrome::scrolled(col().key("report-box").h(BOX_H).padding(10.0).gap(4.0)).children(shown.iter().map(|block| report_block(block, k, c)))
    };
    let content = col()
        .w_full()
        .padding(20.0)
        .gap(12.0)
        .children(tabs)
        .child(el().fill(c.well).radius(radius::ROW).border(0.5, c.edge).child(messages));
    let spec = Spec {
        key: "report-card",
        scrim: "report-scrim",
        content: "report-content",
        role: "dialog",
        title: report.title.clone(),
        subject: None,
        width: Width::Fixed(CARD_W),
        height_hint: None,
        top: None,
        click_outside: true,
        close: Some(State::close_report),
    };
    let footer = Footer::Actions {
        summary: None,
        error: false,
        extra: report.clearable.then(|| vec![Action::new("report-clear", "Clear", |s: &mut State, _| s.clear_report())]).unwrap_or_default(),
        cancel: None,
        primary: Primary::Ready { key: "report-ok".to_owned(), label: "Close".to_owned(), press: State::close_report },
    };
    Some(dialog(s, window, spec, Body::Scroll(content), footer))
}

pub mod scenes {
    use super::Report;
    use crate::shell::{State, View};

    pub fn html(s: &mut State) {
        s.set_view(View::Board);
        s.show_report(Report::html(
            "Report",
            vec![
                "Reading library 'Connector_PinHeader_2.54mm'.".to_owned(),
                "<h7>Footprints converted:</h7>".to_owned(),
                "<ul><li>PinHeader_1x02_P2.54mm_Vertical</li><li>PinHeader_1x03_P2.54mm_Vertical</li></ul>".to_owned(),
                String::new(),
                "The library is not included in the current configuration.&nbsp;&nbsp;&nbsp<a href='$CONFIG'>Manage Footprint Libraries</a>".to_owned(),
            ],
        ));
    }

    pub fn book(s: &mut State) {
        s.set_view(View::Board);
        let mut report = Report::book("inspect-drc-error", "Violation Report");
        report.add_html_page("Summary", vec!["<h7>Clearance resolution for:</h7>".to_owned(), "<ul><li>Layer F.Cu</li><li>Track [] on F.Cu</li></ul>".to_owned()]);
        report.add_html_page("F.Cu", vec!["Checking netclass 'Default' clearance: 0.2000 mm.".to_owned(), "Resolved clearance: 0.2000 mm.".to_owned()]);
        s.show_report(report);
    }
}
