// Port of KiCad 10.0.8 common/dialog_about/dialog_about.cpp.

use kelvin_engine::update_check::RUNNING;
use rune::{Cursor, El, Key, Tx, col, el, row, text};

use super::super::State;
use super::super::dialog_shell::{Action, Body, Footer, Primary, Spec, Width, dialog};
use super::hotkeys::chip;
use crate::support::REPOSITORY;
use crate::theme::{Colors, motion, radius, size, space, step, stroke, text as ty};

const WIDTH: f32 = 640.0;
const TITLE: &str = "Kelvin";
const WEBSITE: &str = "https://trykelvin.app/";
const RELEASE_NOTES: &str = "Release notes";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    About,
    Version,
    License,
}

impl Tab {
    const ALL: [Tab; 3] = [Tab::About, Tab::Version, Tab::License];

    fn name(self) -> &'static str {
        match self {
            Tab::About => "About",
            Tab::Version => "Version",
            Tab::License => "License",
        }
    }
}

pub struct About {
    pub tab: Tab,
    pub copied: bool,
}

const DESCRIPTION: &str = "Kelvin is an agent-native PCB design tool in Rust. It is a port of KiCad 10.0.8 with a new command core, a wgpu renderer, and a Rune user interface.\n\nKelvin reads and writes the file formats of KiCad 10 and keeps KiCad's behavior. The contributors of KiCad wrote the design that Kelvin ports.";

const LICENSE: &str = "Kelvin is free software: you can redistribute it and modify it under the terms of the GNU General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.\n\nKelvin is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more details.\n\nSPDX-License-Identifier: GPL-3.0-or-later";

fn lib_version() -> String {
    format!("kelvin-engine {0}, kelvin-render {0}, kelvin-app {0}", env!("CARGO_PKG_VERSION"))
}

pub fn version_info_data(title: &str) -> String {
    let profile = if cfg!(debug_assertions) { "debug" } else { "release" };
    let endianness = if cfg!(target_endian = "little") { "Little endian" } else { "Big endian" };
    let bitness = if cfg!(target_pointer_width = "64") { "64 bit" } else { "32 bit" };
    let os = match std::env::consts::OS {
        "macos" => "macOS",
        other => other,
    };
    format!(
        "Application: {title} {arch}\n\nVersion: {version}, {profile} build\nLibraries:\n\t{libs}\n\nPlatform: {os}, {bitness}, {endianness}\n\nBuild Info:\n\tKiCad: {kicad}\n\tKelvin: {kelvin}",
        arch = std::env::consts::ARCH,
        version = RUNNING,
        libs = lib_version(),
        os = os,
        kicad = kelvin_engine::pcb::export::MAJOR_MINOR_PATCH_VERSION,
        kelvin = RUNNING,
    )
}

fn about_state(s: &mut State) -> Option<&mut About> {
    s.palette.about.as_mut()
}

pub fn open(s: &mut State) {
    s.ui.palette_open = true;
    s.palette.form = None;
    s.palette.hotkeys = None;
    s.palette.about = Some(About { tab: Tab::About, copied: false });
}

fn page(tab: Tab) -> String {
    match tab {
        Tab::About => DESCRIPTION.to_owned(),
        Tab::Version => version_info_data(TITLE),
        Tab::License => LICENSE.to_owned(),
    }
}

pub fn view(s: &State, about: &About, window: [f32; 2]) -> El {
    let c = &s.theme.c;
    let tabs = Tab::ALL.iter().fold(row().role("tablist").label("About sections").gap(4.0), |tabs, &tab| {
        tabs.child(chip(&format!("about-tab-{}", tab.name()), tab.name(), about.tab == tab, c).on_press(move |s: &mut State| {
            if let Some(about) = about_state(s) {
                about.tab = tab;
            }
        }))
    });
    let content = col().key("about")
        .w_full()
        .pt(12.0)
        .child(el().px(space::DIALOG_PAD).pb(8.0).child(tabs))
        .child(body(about.tab, c).mb(12.0));
    let spec = Spec {
        key: "palette",
        scrim: "palette-scrim",
        content: "about-dialog",
        role: "dialog",
        title: format!("About {TITLE}"),
        subject: Some(format!("Version: {RUNNING}")),
        width: Width::Fixed(WIDTH),
        height_hint: None,
        top: None,
        click_outside: true,
        close: Some(super::dismiss),
    };
    dialog(s, window, spec, Body::Scroll(content), footer(about)).on_key(|s: &mut State, ev, _| {
        let close = ev.key == Key::Enter;
        if close {
            super::dismiss(s);
        }
        close
    })
}

fn link(key: &str, label: String, c: &Colors, follow: fn(&mut State)) -> El {
    row().key(key)
        .h(space::FIELD_H)
        .px(step::S1H)
        .gap(step::S2)
        .items_center()
        .self_start()
        .radius(radius::ROW)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .motion(motion::FAST)
        .role("link")
        .label(label)
        .focus_ring(stroke::RING, step::HAIR, c.focus_ring)
        .on_press(follow)
        .on_key(move |s: &mut State, ev, tx| {
            let enter = ev.key == Key::Enter;
            if enter && !tx.key_repeat() {
                follow(s);
            }
            enter
        })
}

fn fact(key: &str, name: &'static str, value: &str, c: &Colors, follow: fn(&mut State)) -> El {
    link(key, format!("{name}: {value}"), c, follow)
        .child(text(name).font(ty::LABEL).color(c.ink_muted).w(size::COLUMN_S))
        .child(text(value).font(ty::LABEL_STRONG).color(c.ink))
}

fn facts(tab: Tab, c: &Colors) -> Option<El> {
    let shown = |address: &str| address.trim_start_matches("https://").trim_end_matches('/').to_owned();
    let rows = col().mx(-step::S1H);
    match tab {
        Tab::About => Some(
            rows.child(fact("about-website", "Website", &shown(WEBSITE), c, |s| s.open_page(WEBSITE)))
                .child(fact("about-github", "GitHub", &shown(REPOSITORY), c, |s| s.open_page(REPOSITORY))),
        ),
        Tab::Version => Some(
            rows.child(
                link("about-release", RELEASE_NOTES.to_owned(), c, |s| s.open_page(&format!("{REPOSITORY}/releases/tag/v{RUNNING}")))
                    .child(text(RELEASE_NOTES).font(ty::LABEL_STRONG).color(c.ink)),
            ),
        ),
        Tab::License => None,
    }
}

fn body(tab: Tab, c: &Colors) -> El {
    el().key("about-page")
        .mx(space::DIALOG_PAD)
        .padding(12.0)
        .h(size::ABOUT_PAGE_H)
        .radius(radius::ROW)
        .fill(c.well)
        .border(0.5, c.rule)
        .child(
            col().w_full()
                .gap(step::S3)
                .child(text(page(tab)).font(ty::LABEL).color(c.ink).wrap().w_full())
                .children(facts(tab, c)),
        )
}

fn footer(about: &About) -> Footer {
    let copy = Action::new("about-copy", "Copy Version Info", |s: &mut State, tx: &mut Tx| {
        tx.copy(version_info_data(TITLE));
        if let Some(about) = about_state(s) {
            about.copied = true;
        }
    });
    Footer::Actions { summary: about.copied.then(|| "\u{2713} Copied".to_owned()), error: false, extra: vec![copy], cancel: None, primary: Primary::Ready { key: "about-ok".to_owned(), label: "Close".to_owned(), press: super::dismiss } }
}

pub fn scene(s: &mut State) {
    open(s);
}

pub fn scene_version(s: &mut State) {
    open(s);
    if let Some(about) = about_state(s) {
        about.tab = Tab::Version;
        about.copied = true;
    }
}

pub fn scene_license(s: &mut State) {
    open(s);
    if let Some(about) = about_state(s) {
        about.tab = Tab::License;
    }
}
