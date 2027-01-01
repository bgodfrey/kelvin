mod manufacturing;
pub(in crate::shell) use manufacturing::{FILES, accepts as manufacturing_file, poll as poll_files};

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use image::{ImageFormat, ImageReader, Limits};
use kelvin_ax::attachments::{INPUT_LIMIT, PNG_LIMIT, read_image};
use rune::{ClipboardContent, El, Pixels, SurfaceFit, Tx, el, icon, row};
use rune_kit::{Spinner, glyphs};

use super::{State, editor_chat, run, view};
use crate::theme::step;

pub(super) const COUNT: usize = 4;
const MIB: usize = 1024 * 1024;
const TOTAL: usize = 10 * MIB;
const FORMATS: &[ImageFormat] = &[ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::Gif, ImageFormat::Bmp, ImageFormat::WebP];

pub(in crate::shell) struct Picture {
    pub(super) png: Vec<u8>,
    pub(super) preview: Pixels,
}

pub(super) fn payload(images: &[Picture]) -> Vec<&[u8]> {
    images.iter().map(|image| image.png.as_slice()).collect()
}

pub(super) fn unpack(bytes: &[u8]) -> Result<image::DynamicImage, &'static str> {
    if bytes.len() > INPUT_LIMIT { return Err("Choose an image under 16 MiB."); }
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|_| "Cannot read this image.")?;
    if !reader.format().is_some_and(|format| FORMATS.contains(&format)) {
        return Err("Choose a PNG, JPEG, GIF, WebP or BMP image.");
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 * MIB as u64);
    reader.limits(limits);
    let image = reader.decode().map_err(|_| "This image is damaged or too large to open.")?;
    Ok(if image.width().max(image.height()) > 2048 { image.thumbnail(2048, 2048) } else { image })
}

pub(super) fn thumbnail(image: &image::DynamicImage) -> Pixels {
    let small = image.thumbnail(192, 192).into_rgba8();
    let preview = Pixels::new();
    preview.set(small.width(), small.height(), small.into_raw());
    preview
}

fn decode(bytes: &[u8]) -> Result<Picture, &'static str> {
    let image = unpack(bytes)?;
    let preview = thumbnail(&image);
    let mut png = Cursor::new(Vec::new());
    image.write_to(&mut png, ImageFormat::Png).map_err(|_| "Cannot convert this image to PNG.")?;
    if png.position() > PNG_LIMIT as u64 { return Err("Choose a smaller image. Each PNG must fit in 5 MiB."); }
    Ok(Picture { png: png.into_inner(), preview })
}

fn accepts(path: &Path) -> bool {
    ImageFormat::from_path(path).is_ok_and(|format| FORMATS.contains(&format))
}

#[derive(Default)]
pub(in crate::shell) struct Draft {
    changed: bool,
    documents: Option<Receiver<Result<String, String>>>,
    pub(in crate::shell) ready: Vec<Picture>,
    pub(in crate::shell) pending: std::collections::VecDeque<Pending>,
}

impl Draft {
    pub(in crate::shell) fn changed(&self, saved: &[String]) -> bool {
        self.changed || self.ready.len() != saved.len()
    }

    pub(in crate::shell) fn save(&mut self, store: &Path, saved: &mut Vec<String>) -> Result<(), String> {
        if self.changed(saved) {
            *saved = self.ready.iter().map(|picture| {
                let (id, result) = kelvin_ax::attachments::save(store, &picture.png);
                result.map(|()| id).map_err(|error| format!("Could not save draft images. {error}"))
            }).collect::<Result<_, _>>()?;
            self.changed = false;
        }
        Ok(())
    }

    pub(in crate::shell) fn restore(&mut self, store: &Path, ids: &[String]) -> Result<(), String> {
        let missing = || "Could not restore all draft images. Check the attachments before sending.".to_owned();
        if self.ready.len() + ids.len() > COUNT { return Err(missing()); }
        let mut size = self.ready.iter().map(|image| image.png.len()).sum::<usize>();
        let mut complete = true;
        for id in ids {
            if let Some(png) = kelvin_ax::attachments::archived(store, id)
                && size + png.len() <= TOTAL
                && let Ok(image) = unpack(&png)
            {
                size += png.len();
                self.ready.push(Picture { png, preview: thumbnail(&image) });
            } else {
                complete = false;
            }
        }
        if complete { Ok(()) } else { Err(missing()) }
    }

    pub(in crate::shell) fn is_empty(&self) -> bool {
        self.ready.is_empty() && !self.preparing()
    }

    pub(in crate::shell) fn preparing(&self) -> bool {
        !self.pending.is_empty() || self.documents.is_some()
    }
}

fn current(s: &mut State) -> (&mut Draft, &mut Option<String>) {
    if s.bots.shown {
        (&mut s.bots.pictures, &mut s.bots.problem)
    } else {
        (&mut s.agent_bar.pictures, &mut s.agent_bar.problem)
    }
}

fn input(bots: bool) -> &'static str {
    if bots { super::super::bots::INPUT } else { "agent-input" }
}

pub(in crate::shell) enum Pending {
    Reading(Arc<()>, Option<f64>),
    File(PathBuf),
    Clipboard(rune::ClipboardImage),
    Loading(Receiver<Result<Picture, &'static str>>),
}

pub(in crate::shell) fn poll(bar: &mut Draft, problem: &mut Option<String>, wake: &Option<run::Waker>, now: f64) -> bool {
    let mut changed = false;
    for item in &mut bar.pending {
        if let Pending::Reading(_, due) = item && due.is_some_and(|t| now >= t) {
            *due = None;
            changed = true;
        }
    }
    let Some(first) = bar.pending.front_mut() else { return false };
    if matches!(first, Pending::Reading(..)) { return changed; }
    if let Pending::Loading(rx) = first {
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return changed,
            Err(TryRecvError::Disconnected) => Err("Cannot prepare this image."),
        };
        bar.pending.pop_front();
        match result {
            Ok(picture) if bar.ready.iter().map(|image| image.png.len()).sum::<usize>() + picture.png.len() <= TOTAL => { bar.ready.push(picture); bar.changed = true; }
            Ok(_) => *problem = Some("The attached images must fit in 10 MiB together.".into()),
            Err(why) => *problem = Some(why.into()),
        }
    }
    if let Some(next) = bar.pending.front_mut().filter(|item| !matches!(item, Pending::Reading(..))) {
        let (send, recv) = mpsc::channel();
        let source = std::mem::replace(next, Pending::Loading(recv));
        let wake = wake.clone();
        kelvin_engine::threads::run_on_thread_or_here("kelvin-chat-image", move || {
            let result = match source {
                Pending::File(path) => read_image(&path).and_then(|bytes| decode(&bytes)),
                Pending::Clipboard(image) => decode(image.png()),
                Pending::Reading(..) | Pending::Loading(_) => unreachable!(),
            };
            if send.send(result).is_ok() && let Some(wake) = wake { wake(); }
        });
    }
    true
}

fn paste_shortcut(s: &mut State, event: &rune::PhysicalInput, tx: &mut Tx) -> bool {
    let rune::PhysicalInput::Key { key: rune::PhysicalKeyCode::KeyV, mods, pressed: true, .. } = event else { return false };
    if !mods.cmd || mods.alt || mods.shift || (if cfg!(target_os = "macos") { mods.ctrl } else { mods.logo }) { return false; }
    let bots = s.bots.shown;
    if !bots { super::follow_project(s); }
    let (bar, _) = current(s);
    if bar.ready.len() + bar.pending.len() >= COUNT { return false; }
    let token = Arc::new(());
    let due = tx.clock() + 0.05;
    bar.pending.push_back(Pending::Reading(token.clone(), Some(due)));
    tx.wake_at(due);
    tx.read_clipboard(move |s: &mut State, content, tx| {
        let wake = s.waker.clone();
        let (found, problem) = if bots {
            let desk = &mut s.bots;
            (reading(&mut desk.pictures, desk.picture_drafts.values_mut(), &token), &mut desk.problem)
        } else {
            let sidebar = &mut s.agent_bar;
            (reading(&mut sidebar.pictures, sidebar.picture_drafts.values_mut(), &token), &mut sidebar.problem)
        };
        let Some((bar, index, active)) = found else { return };
        bar.pending.remove(index);
        let files = bots && manufacturing::load(bar, problem, content.files(), wake);
        if insert(bar, problem, content, index) {
            if active { poll(bar, problem, &s.waker, s.ui.now); }
            return;
        }
        if files || !active || bots != s.bots.shown || tx.focused() != Some(input(bots)) || (!bots && !editor_chat(s)) { return; }
        if !content.text().is_empty() {
            if bots {
                s.bots.edit.paste(content.text());
                super::super::bots::mentions_edited(s, tx);
            } else {
                s.agent_bar.edit.paste(content.text());
            }
        }
    });
    true
}

fn reading<'a>(active: &'a mut Draft, others: impl Iterator<Item = &'a mut Draft>, token: &Arc<()>) -> Option<(&'a mut Draft, usize, bool)> {
    for (i, draft) in std::iter::once(active).chain(others).enumerate() {
        if let Some(at) = draft.pending.iter().position(|item| matches!(item, Pending::Reading(id, _) if Arc::ptr_eq(id, token))) {
            return Some((draft, at, i == 0));
        }
    }
    None
}

fn insert(bar: &mut Draft, problem: &mut Option<String>, content: &ClipboardContent, index: usize) -> bool {
    let paths = content.files().iter().filter(|path| accepts(path)).take(COUNT + 1);
    let mut pending: Vec<_> = paths.cloned().map(Pending::File).collect();
    if pending.is_empty() {
        let Some(image) = content.image() else { return false };
        pending.push(Pending::Clipboard(image.clone()));
    }
    if pending.len() + bar.ready.len() + bar.pending.len() > COUNT {
        *problem = Some("Attach up to four images per message.".into());
    } else {
        *problem = None;
        for (offset, item) in pending.into_iter().enumerate() {
            bar.pending.insert(index + offset, item);
        }
    }
    true
}

pub(in crate::shell) fn load_file(s: &mut State, file: PathBuf) {
    manufacturing::load(&mut s.bots.pictures, &mut s.bots.problem, &[file], s.waker.clone());
}

fn receive(s: &mut State, content: &ClipboardContent, tx: &mut Tx) -> bool {
    if !s.bots.shown { super::follow_project(s); }
    let (wake, now) = (s.waker.clone(), s.ui.now);
    let files = s.bots.shown && manufacturing::load(&mut s.bots.pictures, &mut s.bots.problem, content.files(), wake.clone());
    let (bar, problem) = current(s);
    if !insert(bar, problem, content, bar.pending.len()) && !files { return false; }
    poll(bar, problem, &wake, now);
    tx.focus(input(s.bots.shown), true);
    true
}

pub(in crate::shell) fn field(s: &State, field: El) -> El {
    if s.bots.shown || editor_chat(s) { field.on_physical_input(paste_shortcut).on_input_paste(receive) } else { field }
}

pub(in crate::shell) fn target(s: &State, area: El) -> El {
    if !s.bots.shown && !editor_chat(s) { return area; }
    let bots = s.bots.shown;
    area.accepts_files(move |path| accepts(path) || bots && manufacturing_file(path)).on_drop_files(|s: &mut State, paths: &[PathBuf], tx| {
        receive(s, &ClipboardContent::new("").with_files(paths.iter().cloned()), tx);
    })
}

pub(in crate::shell) fn previews(s: &State) -> Option<El> {
    let bar = if s.bots.shown { &s.bots.pictures } else { &s.agent_bar.pictures };
    let count = bar.ready.len() + bar.pending.iter().take_while(|item| !matches!(item, Pending::Reading(_, Some(_)))).count();
    if (!s.bots.shown && !editor_chat(s)) || count == 0 { return None; }
    let c = &s.theme.c;
    Some(row().gap(step::S1).flex_wrap().children((0..count).map(|index| {
        let tile = el().size(38.0, 38.0);
        let (label, tile) = if let Some(image) = bar.ready.get(index) {
            (format!("Remove image {}", index + 1), tile.pixels_fit(&image.preview, SurfaceFit::Fit))
        } else {
            let spinner = Spinner::new().size(22.0).color(c.ink).build(&s.theme.kit).label("Preparing image");
            (format!("Preparing image {}… Click to cancel", index + 1), tile.center().radius(step::S1).fill(c.well).child(spinner))
        };
        view::soft(c, format!("agent-image-{index}"), &label).help(label).h(42.0).gap(step::HALF).px(step::S1)
            .child(tile)
            .child(icon(&glyphs::CLOSE, 12.0).color(c.ink_muted))
            .on_press_tx(move |s: &mut State, tx| {
                let (bar, _) = current(s);
                if index < bar.ready.len() {
                    bar.ready.remove(index);
                    bar.changed = true;
                } else {
                    bar.pending.remove(index - bar.ready.len());
                }
                tx.focus(input(s.bots.shown), true);
            })
    })))
}
