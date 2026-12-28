use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use kelvin_engine::core::DocId;
use kelvin_engine::fab::FabError;
use kelvin_engine::fab::house::House;
use kelvin_engine::fab::order::{self, Staged};

use super::State;
use super::confirm::{self, Dialog, Icon, Reply};
use super::explain::{ErrorKind, explain};
use crate::project_manager::files;
use crate::shell::feedback::Kind;

#[derive(Clone)]
pub(super) struct Export {
    pub house: House,
    pub report: PathBuf,
    digest: String,
}

pub(super) fn export_of(files: &[PathBuf]) -> Option<Export> {
    let (house, report) = files.iter().find_map(|path| {
        let name = path.file_name()?.to_str()?;
        [House::Jlcpcb, House::Pcbway].into_iter().find(|house| name.ends_with(&format!("-{}-report.json", house.id()))).map(|house| (house, path.clone()))
    })?;
    let digest = order::report_digest(&report).ok()?;
    Some(Export { house, report, digest })
}

#[derive(Default)]
pub struct Order {
    sending: Option<Receiver<Result<String, String>>>,
}

impl Order {
    pub fn sending(&self) -> bool {
        self.sending.is_some()
    }
}

fn size_line(bytes: usize) -> String {
    if bytes < 1024 * 1024 { format!("{} kB", bytes.div_ceil(1024)) } else { format!("{} MB", bytes.div_ceil(1024 * 1024)) }
}

fn details(staged: &Staged) -> String {
    let uploads = staged.house == House::Pcbway;
    let mut lines = Vec::new();
    if staged.failed_checks > 0 {
        let checks = if staged.failed_checks == 1 { "check" } else { "checks" };
        lines.push(format!("Fab Bundle: {} {checks} failed. Read the preflight sheet first.", staged.failed_checks));
        lines.push(String::new());
    }
    if uploads {
        lines.push("Sent with the file:".to_owned());
        lines.push(format!("Board size: {} x {} mm", staged.width_mm, staged.height_mm));
        lines.push(format!("Copper layers: {}", staged.copper_layers));
        lines.push(String::new());
        lines.push("Not sent. Choose these on PCBWay:".to_owned());
    } else {
        lines.push("Choose these on JLCPCB:".to_owned());
    }
    let sent = |label: &str| uploads && matches!(label, "Layers" | "Board size");
    lines.extend(staged.sheet.iter().filter(|(label, _)| !sent(label)).map(|(label, value)| format!("{label}: {value}")));
    if staged.sheet.iter().any(|(label, value)| label == "Assembly" && value == "yes") {
        lines.push(format!("For assembly, also upload {} and {} yourself.", staged.bom, staged.placements));
    }
    lines.join("\n")
}

impl State {
    fn order_source(&mut self) -> Option<PathBuf> {
        if self.order.sending() {
            self.say(Kind::Refusal { near: None }, "Still sending to PCBWay", "Wait for the current upload to finish.");
            return None;
        }
        let engine = self.engine.as_ref()?;
        if engine.modified().contains(&DocId::Board) || engine.settings_modified() {
            self.say(Kind::Refusal { near: None }, "Save the board and settings first", "Then run Fab Bundle again so the order includes your changes.");
            return None;
        }
        Some(engine.design().file(DocId::Board).to_owned())
    }

    pub(super) fn order_board(&mut self, export: &Export) {
        if let Some(staged) = self.stage_order(export) {
            self.ask_to_order(staged, export.clone());
        }
    }

    fn stage_order(&mut self, export: &Export) -> Option<Staged> {
        let board = self.order_source()?;
        match order::stage(&export.report, &board) {
            Ok(staged) if staged.report_digest == export.digest => return Some(staged),
            Ok(_) => self.say(Kind::Refusal { near: None }, "Cannot order this export", "The report changed since Fab Bundle wrote it. Run Fab Bundle again."),
            Err(FabError::Io(path, error)) => self.say_error(explain(ErrorKind::CannotRead, &error.to_string(), Some(&path))),
            Err(FabError::Load(message) | FabError::Export(message) | FabError::Invalid(message)) => self.say(Kind::Refusal { near: None }, "Cannot order this export", message),
        }
        None
    }

    fn ask_to_order(&mut self, staged: Staged, export: Export) {
        let nonce = self.engine_nonce;
        let name = staged.zip_name();
        let extra = details(&staged);
        let dialog = if staged.house == House::Pcbway {
            let message = format!(
                "{name} ({}, {} Gerber and drill files) goes to www.pcbway.com over the upload that PCBWay made for its KiCad plugin. PCBWay does not document it for other programs. Your browser then opens PCBWay, where you check the order and pay. Kelvin never orders or pays.",
                size_line(staged.zip_bytes()),
                staged.files
            );
            Dialog::new("Send Gerbers to PCBWay?", &message, move |s, answer| {
                if answer.reply == Reply::Ok
                    && s.engine_nonce == nonce
                    && let Some(staged) = s.stage_order(&export)
                {
                    s.send_order(staged);
                }
            })
            .buttons(&[(Reply::Ok, "Send to PCBWay"), (Reply::Cancel, "Cancel")], Some(Reply::Cancel))
        } else {
            let message = format!("Kelvin sends nothing to JLCPCB: it has no upload open to Kelvin. Upload {name} on the quote page yourself, check the order and pay there.");
            Dialog::new("Order from JLCPCB", &message, move |s, answer| {
                if answer.reply == Reply::Ok
                    && s.engine_nonce == nonce
                    && let Some(staged) = s.stage_order(&export)
                {
                    if let Some(folder) = staged.zip.parent() {
                        files::launch(folder);
                    }
                    open_page(order::JLCPCB_QUOTE);
                }
            })
            .buttons(&[(Reply::Ok, "Open JLCPCB and folder"), (Reply::Cancel, "Cancel")], Some(Reply::Ok))
        };
        confirm::show(self, dialog.icon(Icon::Question).extra(&extra));
    }

    fn send_order(&mut self, staged: Staged) {
        let (send, receive) = std::sync::mpsc::channel();
        let waker = self.waker.clone();
        let started = std::thread::Builder::new().name("kelvin-order-upload".into()).spawn(move || {
            if send.send(order::send_to_pcbway(&staged).map_err(|failure| failure.to_string())).is_ok()
                && let Some(waker) = waker
            {
                waker();
            }
        });
        match started {
            Ok(_) => {
                self.order.sending = Some(receive);
                self.say(Kind::Progress, "Sending to PCBWay", "Your browser opens when the upload is done.");
            }
            Err(error) => self.say_error(explain(ErrorKind::Job, &error.to_string(), None)),
        }
    }
}

fn open_page(address: &str) {
    files::launch(&PathBuf::from(address));
}

pub(super) fn poll(s: &mut State) -> bool {
    if s.confirm.is_open() || s.tour_holds() {
        return false;
    }
    let Some(receive) = &s.order.sending else { return false };
    let result = match receive.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => Err("the upload stopped without an answer".to_owned()),
    };
    s.order.sending = None;
    match result {
        Ok(page) => {
            open_page(&page);
            s.say(Kind::Info, "Sent to PCBWay", "Check the options and pay in your browser.");
        }
        Err(error) => confirm::display_error_message(s, "Kelvin could not send the files to PCBWay. PCBWay may have received them. Check your PCBWay cart before you send again.", &error),
    }
    true
}

#[cfg(test)]
mod tests {
    use kelvin_engine::fab::bundle::{Options, build};
    use rune::{Key, KeyEvent, Mods, Tx};
    use serde_json::json;

    use super::*;
    use crate::shell::leaving;
    use crate::shell::test_support::opened;
    use crate::shell::workspace::{close_active, close_tab, park_and_add};

    const QUESTION: &str = "Send Gerbers to PCBWay?";

    const BOARD: &str = r#"(kicad_pcb
	(version 20260206)
	(generator "pcbnew")
	(generator_version "10.0")
	(general (thickness 1.6))
	(paper "A4")
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
	(net 0 "")
	(gr_rect (start 100 100) (end 140 130) (stroke (width 0.1) (type default)) (fill no) (layer "Edge.Cuts") (uuid "11111111-1111-1111-1111-111111111111"))
)
"#;

    #[test]
    fn an_order_leaves_only_by_choice_from_saved_settings_and_its_answer_outlives_the_tabs() {
        kelvin_engine::offline::forbid_network();
        let folder = crate::test_ref::scratch("order-tabs");
        let board = folder.join("t.kicad_pcb");
        std::fs::write(&board, BOARD).unwrap();
        std::fs::write(folder.join("t.kicad_pro"), "{}").unwrap();
        let built = build(&Options { house: House::Pcbway, board: board.clone(), out: folder.join("out"), check_zones: false, smd_only: false, drc: false }).unwrap();
        let export = export_of(std::slice::from_ref(&built.report)).unwrap();
        let mut s = opened(&board);
        s.order_board(&export);
        assert_eq!(s.confirm.asking(), Some(QUESTION));
        confirm::on_key(&mut s, &KeyEvent { key: Key::Enter, mods: Mods::default() }, &mut Tx::default());
        assert!(s.confirm.asking().is_none() && !s.order.sending(), "Enter started an upload");

        for (command, args) in [
            ("drc_rules.set", json!({ "text": "(version 1)\n(rule wide (constraint clearance (min 3mm)))\n" })),
            ("net_classes.set", json!({ "classes": [{ "name": "Default", "clearance": 3_000_000 }] })),
        ] {
            let mut stale = opened(&board);
            stale.order_board(&export);
            stale.run_command(command, args);
            let engine = stale.engine.as_ref().unwrap();
            assert!(engine.settings_modified() && !engine.modified().contains(&DocId::Board), "{command} changes settings only");
            confirm::answer(&mut stale, Reply::Ok);
            assert!(!stale.order.sending(), "{command} between the question and Send");
            stale.order_board(&export);
            assert_eq!(stale.confirm.asking(), None, "{command} before the question");
        }

        let mut stale = opened(&board);
        stale.order_board(&export);
        std::fs::write(folder.join("t.kicad_pro"), r#"{"board":{}}"#).unwrap();
        confirm::answer(&mut stale, Reply::Ok);
        assert!(!stale.order.sending(), "another program changed the settings between the question and Send");
        std::fs::write(folder.join("t.kicad_pro"), "{}").unwrap();

        let mut stale = opened(&board);
        let report = std::fs::read(&built.report).unwrap();
        stale.order_board(&export);
        std::fs::write(&built.report, [&report[..], b"\n"].concat()).unwrap();
        confirm::answer(&mut stale, Reply::Ok);
        assert!(!stale.order.sending(), "another program rewrote the report between the question and Send");
        std::fs::write(&built.report, report).unwrap();

        let answers = |s: &State| (s.confirm.asking().map(str::to_owned), s.ui.toasts.iter().any(|toast| toast.title == "Sent to PCBWay"));
        let upload = |s: &mut State| {
            let (send, receive) = std::sync::mpsc::channel();
            s.order.sending = Some(receive);
            send
        };

        let send = upload(&mut s);
        park_and_add(&mut s);
        s.open_for_test(&board);
        s.order_board(&export);
        assert!(s.confirm.asking().is_none() && s.order.sending(), "another tab started a second upload");
        assert!(leaving::holds(&s), "Kelvin would quit during the upload");
        close_tab(&mut s, 0);
        assert!(s.workspace.count() == 1 && s.order.sending(), "closing the sending tab dropped the upload");
        send.send(Ok("no-such-order-page".to_owned())).unwrap();
        assert!(poll(&mut s) && !s.order.sending());
        assert_eq!(answers(&s), (None, true));

        for reply in [Reply::No, Reply::Cancel] {
            let mut s = opened(&board);
            park_and_add(&mut s);
            s.open_for_test(&board);
            s.run_command("drc_rules.set", json!({ "text": "(version 1)\n" }));
            let send = upload(&mut s);
            close_active(&mut s);
            assert!(s.confirm.is_open(), "unsaved work asks before the tab closes");
            send.send(Err("synthetic failure".to_owned())).unwrap();
            poll(&mut s);
            confirm::answer(&mut s, reply);
            poll(&mut s);
            assert_eq!(s.confirm.asking(), Some("Error"), "the failed upload was not reported after {reply:?}");
        }

        let mut s = opened(&board);
        let send = upload(&mut s);
        s.begin_tour().unwrap();
        send.send(Err("synthetic failure".to_owned())).unwrap();
        poll(&mut s);
        s.tour_give_up();
        poll(&mut s);
        assert_eq!(s.confirm.asking(), Some("Error"), "the failed upload was lost with the tour");
    }
}
