use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use wry::dpi::{PhysicalPosition, PhysicalSize};
use wry::raw_window_handle::HasWindowHandle;
use wry::{NewWindowResponse, PageLoadEvent, Rect, Theme, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

use kelvin_engine::remote_provider::rpc::post_message_script;
use rune::{Runtime, WindowHandle};

use super::{Command, Content, REGION, push_inbound};
use crate::shell::State;
use crate::remote_symbols::open_in_browser;

const BRIDGE: &str = "window.kicad={postMessage:function(m){window.ipc.postMessage(typeof m==='string'?m:JSON.stringify(m));}};";

pub type Wake = Rc<dyn Fn()>;

struct Built {
    view: WebView,
    _context: WebContext,
    profile: PathBuf,
    dark: bool,
}

pub struct Host {
    built: Option<Built>,
    wake: Wake,
}

pub fn physical(rect: [f32; 4], scale: f32) -> [i32; 4] {
    let at = |v: f32| (v * scale).round() as i32;
    let (x, y) = (at(rect[0]), at(rect[1]));
    [x, y, at(rect[0] + rect[2]) - x, at(rect[1] + rect[3]) - y]
}

fn rect_of(bounds: [i32; 4]) -> Rect {
    Rect { position: PhysicalPosition::new(bounds[0], bounds[1]).into(), size: PhysicalSize::new(bounds[2].max(1) as u32, bounds[3].max(1) as u32).into() }
}

fn theme_of(dark: bool) -> Theme {
    if dark { Theme::Dark } else { Theme::Light }
}

fn origin(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => format!("{scheme}://{}", rest.split(['/', '?', '#']).next().unwrap_or(rest)),
        None => url.to_owned(),
    }
}

impl Host {
    pub fn new(wake: Wake) -> Host {
        Host { built: None, wake }
    }

    #[cfg(test)]
    pub fn view(&self) -> Option<&WebView> {
        self.built.as_ref().map(|built| &built.view)
    }

    fn build(&mut self, parent: &impl HasWindowHandle, profile: PathBuf, content: &Content, bounds: [i32; 4], dark: bool) -> Result<(), String> {
        let _ = std::fs::create_dir_all(&profile);
        let mut context = WebContext::new(Some(profile.clone()));
        let (on_message, on_loaded) = (self.wake.clone(), self.wake.clone());
        let current = Rc::new(RefCell::new(match content {
            Content::Url(url) => origin(url),
            #[cfg(test)]
            Content::Html(_) => String::new(),
        }));
        let allowed = current.clone();
        let builder = WebViewBuilder::new_with_web_context(&mut context)
            .with_theme(theme_of(dark))
            .with_bounds(rect_of(bounds))
            .with_initialization_script(BRIDGE)
            .with_ipc_handler(move |request| {
                push_inbound(Some(request.body().clone()));
                on_message();
            })
            .with_on_page_load_handler(move |event, url| {
                if matches!(event, PageLoadEvent::Finished) && !url.starts_with("file://") {
                    push_inbound(None);
                    on_loaded();
                }
            })
            .with_navigation_handler(move |url| {
                let same = origin(&url) == *allowed.borrow() || url.starts_with("about:") || url.starts_with("data:");
                if !same {
                    open_in_browser(&url);
                }
                same
            })
            .with_new_window_req_handler(|url, _| {
                open_in_browser(&url);
                NewWindowResponse::Deny
            });
        let builder = match content {
            Content::Url(url) => builder.with_url(url),
            #[cfg(test)]
            Content::Html(html) => builder.with_html(html.clone()),
        };
        let view = builder.build_as_child(parent).map_err(|error| error.to_string())?;
        self.built = Some(Built { view, _context: context, profile, dark });
        Ok(())
    }

    pub fn apply(&mut self, parent: &impl HasWindowHandle, commands: Vec<Command>, bounds: Option<[i32; 4]>, dark: bool) -> Result<(), String> {
        for command in commands {
            match command {
                Command::Hide => self.built = None,
                Command::ClearData => {
                    if let Some(built) = &self.built {
                        built.view.clear_all_browsing_data().map_err(|error| error.to_string())?;
                    }
                }
                Command::Post(envelope) => {
                    if let Some(built) = &self.built {
                        built.view.evaluate_script(&post_message_script(&envelope)).map_err(|error| error.to_string())?;
                    }
                }
                Command::Show { profile, content } => {
                    if self.built.as_ref().is_some_and(|built| built.profile != profile) {
                        self.built = None;
                    }
                    match (&self.built, &content) {
                        (Some(built), Content::Url(url)) => built.view.load_url(url).map_err(|error| error.to_string())?,
                        #[cfg(test)]
                        (Some(built), Content::Html(html)) => built.view.load_html(html).map_err(|error| error.to_string())?,
                        (None, _) => self.build(parent, profile, &content, bounds.unwrap_or([0, 0, 1, 1]), dark)?,
                    }
                }
            }
        }
        if let Some(built) = self.built.as_mut() {
            match bounds {
                Some(bounds) => {
                    built.view.set_bounds(rect_of(bounds)).map_err(|error| error.to_string())?;
                    built.view.set_visible(true).map_err(|error| error.to_string())?;
                }
                None => built.view.set_visible(false).map_err(|error| error.to_string())?,
            }
            if built.dark != dark {
                built.dark = dark;
                built.view.set_theme(theme_of(dark)).map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }

    pub fn dispose(&mut self) {
        self.built = None;
    }
}

thread_local! {
    static WINDOW: RefCell<Option<WindowHandle>> = const { RefCell::new(None) };
    static WAKE: RefCell<Option<Wake>> = const { RefCell::new(None) };
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

pub fn connect(wake: Wake) {
    WAKE.with_borrow_mut(|slot| *slot = Some(wake));
}

pub fn on_window(handle: &WindowHandle) {
    WINDOW.with_borrow_mut(|window| *window = Some(handle.clone()));
}

fn overlay_open(s: &State) -> bool {
    s.ui.palette_open || s.chooser.is_some() || s.palette.menu.is_some() || s.setup.is_some() || s.remote_symbols.is_some() || s.preferences.is_some() || s.manager.prompt.is_some()
}

pub fn frame(rt: &mut Runtime<State>) {
    let Some(window) = WINDOW.with_borrow(Clone::clone) else { return };
    HOST.with_borrow_mut(|host| {
        let Some(panel) = rt.state.remote_panel.as_mut() else {
            if let Some(host) = host.as_mut() {
                host.dispose();
            }
            return;
        };
        let commands = std::mem::take(&mut panel.commands);
        if host.is_none() && commands.is_empty() {
            return;
        }
        let scale = rt.window_scale() * rt.zoom();
        let region = rt.elements().into_iter().find(|element| element.key.as_deref() == Some(REGION) && !element.exiting);
        let bounds = region.filter(|_| !overlay_open(&rt.state)).map(|element| physical(element.rect, scale));
        let dark = rt.state.theme.c.raised.luminance() < 0.5;
        let wake = WAKE.with_borrow(Clone::clone).unwrap_or_else(|| Rc::new(|| {}));
        let host = host.get_or_insert_with(|| Host::new(wake));
        let applied = window.with_raw_handle(|raw| host.apply(&raw, commands, bounds, dark)).unwrap_or_else(|_| Err("The window has no native handle.".to_owned()));
        if let Err(message) = applied {
            host.dispose();
            if let Some(panel) = rt.state.remote_panel.as_mut() {
                panel.phase = super::Phase::Idle;
                panel.notice = Some((message, true));
            }
        }
    });
}
