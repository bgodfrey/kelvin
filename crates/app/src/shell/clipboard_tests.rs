use std::path::Path;

use super::clipboard::Clip;
use super::{State, open, select_footprints};

use crate::test_ref::pic_project as pic_path;

fn footprints(s: &State) -> usize {
    s.engine.as_ref().unwrap().design().pcb().footprints.len()
}

#[cfg(windows)]
mod windows_clipboard {
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    fn open() {
        for _ in 0..50 {
            if unsafe { OpenClipboard(None) }.is_ok() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        panic!("the clipboard of Windows stays closed to this process");
    }

    pub fn write(text: &str) {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        open();
        unsafe {
            EmptyClipboard().expect("the clipboard empties");
            let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2).expect("memory for the clipboard text");
            let target = GlobalLock(memory).cast::<u16>();
            std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0))).expect("the clipboard takes the text");
            CloseClipboard().expect("the clipboard closes");
        }
    }

    pub fn read() -> String {
        open();
        let text = unsafe {
            let handle = GetClipboardData(u32::from(CF_UNICODETEXT.0)).expect("the clipboard holds text");
            let memory = HGLOBAL(handle.0);
            let source = GlobalLock(memory).cast::<u16>();
            let mut length = 0;
            while *source.add(length) != 0 {
                length += 1;
            }
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(source, length));
            let _ = GlobalUnlock(memory);
            text
        };
        unsafe { CloseClipboard().expect("the clipboard closes") };
        text
    }
}

#[cfg(windows)]
#[test]
#[ignore = "writes and reads the clipboard of the desktop of the user (the text of one footprint of pic_programmer; the old text of the clipboard is lost): run C:/kelvin-build/run-interactive-tests.cmd; no window stays open"]
fn interactive_cut_copy_and_paste_go_through_the_clipboard_of_windows() {
    use std::cell::Cell;
    use std::rc::Rc;

    let path = Path::new(pic_path());
    let mut rt = rune::Runtime::new(State::blank(), |_, _| rune::el(), (100.0, 100.0), rune::Env::default());
    let memory = rune::clipboard::memory();
    rt.use_clipboard(&memory);
    rt.update(|s: &mut State, _| s.install(open::open(path, s.look(), None).unwrap()));
    let count = Rc::new(Cell::new(0usize));
    let measure = |rt: &mut rune::Runtime<State>| {
        let found = count.clone();
        rt.update(move |s: &mut State, _| found.set(footprints(s)));
        count.get()
    };
    let before = measure(&mut rt);
    assert!(before > 2, "the board has footprints");

    rt.update(|s: &mut State, _| {
        select_footprints(s, &["U1"]);
        s.request_clipboard(Clip::Copy);
    });
    rt.update(|s: &mut State, tx| assert!(s.take_clipboard(tx)));
    rt.frame(0.0);
    let copied = memory.text().expect("Tx::copy wrote the text of the footprint").to_string();
    assert!(copied.starts_with("(footprint"), "{copied}");
    windows_clipboard::write(&copied);
    let on_windows = windows_clipboard::read();
    assert_eq!(on_windows, copied, "the clipboard of Windows holds the copied text unchanged");
    assert_eq!(measure(&mut rt), before, "Copy changes nothing on the board");

    let windows_text = on_windows.clone();
    memory.set_text(&windows_text);
    rt.update(|s: &mut State, _| s.request_clipboard(Clip::Paste));
    rt.update(|s: &mut State, tx| assert!(s.take_clipboard(tx)));
    rt.frame(0.0);
    assert_eq!(measure(&mut rt), before + 1, "Paste adds the footprint that the clipboard of Windows holds");
    rt.update(|s: &mut State, _| assert_eq!(s.shown_selection().len(), 1, "the pasted footprint is selected"));

    rt.update(|s: &mut State, _| s.request_clipboard(Clip::Cut));
    rt.update(|s: &mut State, tx| assert!(s.take_clipboard(tx)));
    rt.frame(0.0);
    assert_eq!(measure(&mut rt), before, "Cut takes the footprint off the board");
    let cut = memory.text().expect("Cut wrote the text").to_string();
    assert!(cut.starts_with("(footprint"), "{cut}");
    windows_clipboard::write(&cut);
    let read_back = windows_clipboard::read();
    assert_eq!(read_back, cut, "the clipboard of Windows holds the cut text unchanged");

    memory.set_text(&read_back);
    rt.update(|s: &mut State, _| s.request_clipboard(Clip::PasteSpecial));
    rt.update(|s: &mut State, tx| assert!(s.take_clipboard(tx)));
    rt.frame(0.0);
    rt.update(|s: &mut State, _| {
        let form = s.palette.form.as_mut().expect("Paste Special opens its dialog with the text of the clipboard");
        assert_eq!(form.dialog.map(|dialog| dialog.title), Some("Paste Special"));
        form.preset_choice("mode", "remove");
        super::palette::form::apply(s);
        assert!(s.palette.form.is_none());
    });
    assert_eq!(measure(&mut rt), before + 1, "Paste Special pastes the text that came through the clipboard of Windows");
    rt.update(|s: &mut State, _| {
        let pasted = s.engine.as_ref().unwrap().design().pcb().footprints.last().unwrap().reference().to_owned();
        assert_eq!(pasted, "REF**", "the references are cleared, as the dialog says");
    });
}
