// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) libs/kiplatform/port/wxgtk/embed.cpp.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kelvin_api::embed::{Embed, Host};
use kelvin_api::kiapi::backplane::embed::{EventType, FrameInfo, FrameKind};
use x11rb::connection::Connection;
use x11rb::errors::ReplyOrIdError;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Allow, AtomEnum, ButtonIndex, ChangeWindowAttributesAux, ClientMessageEvent, ConfigureWindowAux, ConnectionExt, CreateWindowAux, EventMask, GrabMode, InputFocus, ModMask, NotifyDetail, NotifyMode, StackMode,
    Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::keys::{Chord, keycodes};

pub const KINDS: [FrameKind; 7] = [FrameKind::FkPcb, FrameKind::FkSch, FrameKind::FkPcb3d, FrameKind::FkSymbolEditor, FrameKind::FkFootprintEditor, FrameKind::FkGerbview, FrameKind::FkSimulator];
const PARKED: (i16, i16) = (-10000, -10000);
const UNPARENTED: (u16, u16) = (1440, 900);
const LOCKS: [u16; 4] = [0, 2, 16, 18];

type Fault = Box<dyn std::error::Error + Send + Sync>;

struct Place {
    parent: Window,
    toplevel: Window,
    drawing: Option<Window>,
    home: usize,
    mapped: [bool; KINDS.len()],
    focused: bool,
    chords: Vec<Chord>,
    grabbed: Vec<(u8, u16, usize)>,
}

pub struct Windows {
    conn: RustConnection,
    root: Window,
    holder: Window,
    frames: [Window; KINDS.len()],
    focus_atom: u32,
    key_atom: u32,
    place: Mutex<Place>,
}

fn slot(kind: FrameKind) -> Option<usize> {
    KINDS.iter().position(|known| *known == kind)
}

impl Windows {
    pub fn create(parent: Window, toplevel: Window, chords: Vec<Chord>) -> Result<Windows, Fault> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let (width, height) = match parent {
            0 => UNPARENTED,
            parent => {
                let geometry = conn.get_geometry(parent)?.reply()?;
                (geometry.width.max(1), geometry.height.max(1))
            }
        };
        let holder = window(&conn, if parent == 0 { root } else { parent }, if parent == 0 { PARKED } else { (0, 0) }, (width, height))?;
        let mut frames = [0; KINDS.len()];
        for frame in &mut frames {
            *frame = window(&conn, holder, (0, 0), (width, height))?;
        }
        let atom = |name: &[u8]| -> Result<u32, Fault> { Ok(conn.intern_atom(false, name)?.reply()?.atom) };
        let (focus_atom, key_atom) = (atom(b"_BACKPLANE_FOCUS")?, atom(b"_BACKPLANE_KEY")?);
        let place = Place { parent, toplevel, drawing: None, home: 0, mapped: [false; KINDS.len()], focused: false, chords: Vec::new(), grabbed: Vec::new() };
        let windows = Windows { conn, root, holder, frames, focus_atom, key_atom, place: Mutex::new(place) };
        if parent != 0 {
            windows.follow(parent)?;
            windows.conn.map_window(holder)?;
        }
        windows.watch_clicks(true)?;
        windows.reserve(chords)?;
        windows.conn.sync()?;
        Ok(windows)
    }

    fn place(&self) -> MutexGuard<'_, Place> {
        self.place.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn first_home(&self) -> Window {
        self.frames[0]
    }

    pub fn frame(&self, kind: FrameKind) -> u64 {
        slot(kind).map_or(0, |at| u64::from(self.frames[at]))
    }

    pub fn host(&self) -> Host {
        let place = self.place();
        Host { parent: u64::from(place.parent), toplevel: u64::from(place.toplevel), holder: u64::from(self.holder) }
    }

    pub fn at_home(&self, kind: FrameKind) -> bool {
        slot(kind) == Some(self.place().home)
    }

    fn follow(&self, parent: Window) -> Result<(), Fault> {
        self.conn.change_window_attributes(parent, &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY))?;
        Ok(())
    }

    fn watch_clicks(&self, on: bool) -> Result<(), Fault> {
        if on {
            self.conn.grab_button(false, self.holder, EventMask::BUTTON_PRESS, GrabMode::SYNC, GrabMode::ASYNC, x11rb::NONE, x11rb::NONE, ButtonIndex::ANY, ModMask::ANY)?;
        } else {
            self.conn.ungrab_button(ButtonIndex::ANY, self.holder, ModMask::ANY)?;
        }
        Ok(())
    }

    pub fn reserve(&self, chords: Vec<Chord>) -> Result<(), Fault> {
        let mut place = self.place();
        for (code, mask, _) in place.grabbed.drain(..) {
            self.conn.ungrab_key(code, self.holder, mask.into())?;
        }
        let codes = keycodes(&self.conn)?;
        for (index, chord) in chords.iter().enumerate() {
            for code in codes.iter().filter(|(_, sym)| *sym == chord.keysym).map(|(code, _)| *code) {
                for lock in LOCKS {
                    let mask = chord.mask | lock;
                    self.conn.grab_key(false, self.holder, mask.into(), code, GrabMode::ASYNC, GrabMode::ASYNC)?;
                    place.grabbed.push((code, mask, index));
                }
            }
        }
        place.chords = chords;
        self.conn.flush()?;
        Ok(())
    }

    fn size_of(&self, window: Window) -> Result<(u16, u16), Fault> {
        let geometry = self.conn.get_geometry(window)?.reply()?;
        Ok((geometry.width.max(1), geometry.height.max(1)))
    }

    fn resize(&self, window: Window, (width, height): (u16, u16)) -> Result<(), Fault> {
        self.conn.configure_window(window, &ConfigureWindowAux::new().x(0).y(0).width(u32::from(width)).height(u32::from(height)))?;
        Ok(())
    }

    fn bring_home(&self, place: &mut Place, at: usize) -> Result<bool, Fault> {
        let moved = place.home != at;
        place.home = at;
        if let Some(drawing) = place.drawing {
            let size = self.size_of(self.frames[at])?;
            if moved {
                self.conn.reparent_window(drawing, self.frames[at], 0, 0)?;
            }
            self.resize(drawing, size)?;
            self.conn.map_window(drawing)?;
        }
        Ok(moved)
    }

    pub fn show(&self, kind: FrameKind, rect: Option<[i32; 4]>, focus: bool) -> Result<(), Fault> {
        let at = slot(kind).ok_or("no window for this editor")?;
        let mut place = self.place();
        let frame = self.frames[at];
        let mut change = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
        if let Some([x, y, width, height]) = rect {
            change = change.x(x).y(y).width(width.unsigned_abs()).height(height.unsigned_abs());
        }
        self.conn.configure_window(frame, &change)?;
        self.bring_home(&mut place, at)?;
        self.conn.map_window(frame)?;
        place.mapped[at] = true;
        if focus && let Some(drawing) = place.drawing {
            self.conn.set_input_focus(InputFocus::PARENT, drawing, x11rb::CURRENT_TIME)?;
        }
        self.conn.sync()?;
        Ok(())
    }

    pub fn hide(&self, kind: FrameKind) -> Result<(), Fault> {
        let at = slot(kind).ok_or("no window for this editor")?;
        self.place().mapped[at] = false;
        self.conn.unmap_window(self.frames[at])?;
        self.conn.sync()?;
        Ok(())
    }

    pub fn attach(&self, parent: Window, toplevel: Window) -> Result<(), Fault> {
        let size = if parent == 0 { None } else { Some(self.size_of(parent)?) };
        let mut place = self.place();
        if toplevel != 0 {
            place.toplevel = toplevel;
        }
        let before = std::mem::replace(&mut place.parent, parent);
        if before != 0 && before != parent {
            self.conn.change_window_attributes(before, &ChangeWindowAttributesAux::new().event_mask(EventMask::NO_EVENT))?;
        }
        match size {
            None => {
                self.park()?;
            }
            Some(size) => {
                self.follow(parent)?;
                if before != parent {
                    self.conn.reparent_window(self.holder, parent, 0, 0)?;
                }
                self.resize(self.holder, size)?;
                self.conn.map_window(self.holder)?;
            }
        }
        self.conn.sync()?;
        Ok(())
    }

    fn park(&self) -> Result<(), Fault> {
        self.conn.unmap_window(self.holder)?;
        self.conn.reparent_window(self.holder, self.root, PARKED.0, PARKED.1)?;
        self.conn.flush()?;
        Ok(())
    }

    fn tell(&self, place: &Place, atom: u32, data: [u32; 5]) -> Result<(), Fault> {
        if place.parent != 0 {
            self.conn.send_event(false, place.parent, EventMask::NO_EVENT, ClientMessageEvent::new(32, place.parent, atom, data))?;
        }
        Ok(())
    }

    pub fn send_key(&self, keysym: u32, index: u32) -> Result<(), Fault> {
        let place = self.place();
        self.tell(&place, self.key_atom, [self.frames[place.home], keysym, 0, index, 1])?;
        self.conn.flush()?;
        Ok(())
    }

    fn at(&self, window: Window) -> Option<usize> {
        self.frames.iter().position(|frame| *frame == window)
    }

    fn handle(&self, event: &Event, link: &Embed, shown: &dyn Fn(FrameKind)) -> Result<(), Fault> {
        match event {
            Event::CreateNotify(created) if self.at(created.parent).is_some() => {
                let mut place = self.place();
                place.drawing = Some(created.window);
                self.conn.change_window_attributes(created.window, &ChangeWindowAttributesAux::new().event_mask(EventMask::FOCUS_CHANGE))?;
                let home = place.home;
                let born = self.at(created.parent).unwrap_or(home);
                place.home = born;
                self.bring_home(&mut place, home)?;
            }
            Event::ConfigureNotify(change) if change.window == change.event && change.window == self.place().parent => {
                self.resize(self.holder, (change.width.max(1), change.height.max(1)))?;
            }
            Event::ConfigureNotify(change) if change.window == change.event && change.window == self.holder => {
                for frame in self.frames {
                    self.resize(frame, (change.width.max(1), change.height.max(1)))?;
                }
            }
            Event::ConfigureNotify(change) if change.event == self.holder => {
                let place = self.place();
                if self.at(change.window) == Some(place.home) && let Some(drawing) = place.drawing {
                    self.resize(drawing, (change.width.max(1), change.height.max(1)))?;
                }
            }
            Event::MapNotify(map) => {
                if let Some(at) = self.at(map.window) {
                    let mut place = self.place();
                    place.mapped[at] = true;
                    self.bring_home(&mut place, at)?;
                    drop(place);
                    link.update(KINDS[at], |frame| frame.shown = true);
                    shown(KINDS[at]);
                }
            }
            Event::UnmapNotify(unmap) => {
                if let Some(at) = self.at(unmap.window) {
                    let mut place = self.place();
                    place.mapped[at] = false;
                    let other = place.mapped.iter().position(|mapped| *mapped).filter(|_| place.home == at);
                    if let Some(other) = other {
                        self.bring_home(&mut place, other)?;
                    }
                    drop(place);
                    link.update(KINDS[at], |frame| frame.shown = false);
                    if let Some(other) = other {
                        shown(KINDS[other]);
                    }
                }
            }
            Event::ReparentNotify(change) if change.window == self.holder && change.event == self.holder => {
                let mut place = self.place();
                if change.parent == place.parent || (place.parent == 0 && change.parent == self.root) {
                    return Ok(());
                }
                if change.parent == self.root {
                    place.parent = 0;
                    drop(place);
                    self.park()?;
                    link.set_host(self.host());
                    link.post(EventType::EtDetached, None, String::new());
                } else {
                    drop(place);
                    self.attach(change.parent, 0)?;
                    link.set_host(self.host());
                    link.post(EventType::EtAttached, None, change.parent.to_string());
                }
            }
            Event::DestroyNotify(gone) if gone.window == self.holder => return Err("the host destroyed the editor's windows".into()),
            Event::FocusIn(change) | Event::FocusOut(change) => {
                let real = matches!(change.mode, NotifyMode::NORMAL | NotifyMode::WHILE_GRABBED) && !matches!(change.detail, NotifyDetail::POINTER | NotifyDetail::POINTER_ROOT | NotifyDetail::NONE | NotifyDetail::INFERIOR);
                if real {
                    let focused = matches!(event, Event::FocusIn(_));
                    let mut place = self.place();
                    place.focused = focused;
                    let home = place.home;
                    drop(place);
                    self.watch_clicks(!focused)?;
                    link.update(KINDS[home], |frame| frame.focused = focused);
                }
            }
            Event::ButtonPress(press) => {
                let place = self.place();
                if let Some(drawing) = place.drawing {
                    self.conn.set_input_focus(InputFocus::PARENT, drawing, press.time)?;
                    self.tell(&place, self.focus_atom, [self.frames[place.home], 1, KINDS[place.home] as u32, 0, 0])?;
                }
                self.conn.allow_events(Allow::REPLAY_POINTER, press.time)?;
            }
            Event::KeyPress(press) => {
                let place = self.place();
                let state = u16::from(press.state);
                if let Some((_, _, index)) = place.grabbed.iter().find(|(code, mask, _)| *code == press.detail && *mask == state & 0xff) {
                    let chord = &place.chords[*index];
                    self.tell(&place, self.key_atom, [self.frames[place.home], chord.keysym, u32::from(chord.mask), u32::try_from(*index)?, 1])?;
                }
            }
            Event::Error(error) => eprintln!("kelvin embed: X error {:?} on {:#x}", error.error_kind, error.bad_value),
            _ => {}
        }
        Ok(())
    }

    pub fn run(self: Arc<Windows>, link: &Embed, shown: &dyn Fn(FrameKind)) -> Fault {
        loop {
            let next = self.conn.wait_for_event().map_err(Fault::from).and_then(|event| {
                self.handle(&event, link, shown)?;
                self.conn.flush()?;
                Ok(())
            });
            match next {
                Ok(()) => {}
                Err(error) if error.downcast_ref::<x11rb::errors::ReplyError>().is_some() => eprintln!("kelvin embed: {error}"),
                Err(error) => return error,
            }
        }
    }

    pub fn name(&self, info: &FrameInfo) -> Result<(), Fault> {
        let window = u32::try_from(info.window)?;
        self.conn.change_property(x11rb::protocol::xproto::PropMode::REPLACE, window, AtomEnum::WM_NAME, AtomEnum::STRING, 8, u32::try_from(info.title.len())?, info.title.as_bytes())?;
        self.conn.flush()?;
        Ok(())
    }
}

fn window(conn: &RustConnection, parent: Window, (x, y): (i16, i16), (width, height): (u16, u16)) -> Result<Window, ReplyOrIdError> {
    let id = conn.generate_id()?;
    let look = CreateWindowAux::new().override_redirect(1).background_pixmap(x11rb::protocol::xproto::BackPixmap::PARENT_RELATIVE).event_mask(EventMask::STRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_NOTIFY);
    conn.create_window(x11rb::COPY_DEPTH_FROM_PARENT, id, parent, x, y, width, height, 0, WindowClass::INPUT_OUTPUT, x11rb::COPY_FROM_PARENT, &look)?.check()?;
    Ok(id)
}
