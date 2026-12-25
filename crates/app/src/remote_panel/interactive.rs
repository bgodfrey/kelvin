use std::num::NonZeroIsize;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetClientRect, GetWindowRect, IsChild, IsWindow, IsWindowVisible, MSG, PM_REMOVE, PeekMessageW, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos, TranslateMessage,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::w;
use wry::WebViewExtWindows;
use wry::raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};

use super::host::{Host, physical};
use super::tests::opened;
use super::{Command, Content};
use crate::remote_symbols::tests::open_provider;
use crate::shell::State;

const WINDOW_AT: (i32, i32) = (100, 100);
const WINDOW_SIZE: (i32, i32) = (900, 640);
const RESIZED: (i32, i32) = (1100, 700);
const DEADLINE: Duration = Duration::from_secs(40);
const NAME: &str = "R's \\ 0603";
const PROVIDER_NAME: &str = "Acme's \\ Parts";

const PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>Kelvin interactive test page</title>
<style>:root{color-scheme:light dark;--bg:#fff;--fg:#1d1e22}@media(prefers-color-scheme:dark){:root{--bg:#25262a;--fg:#f1f2f4}}
html,body{margin:0;height:100%;background:var(--bg);color:var(--fg);font:14px/1.5 "Segoe UI",system-ui,sans-serif}main{padding:18px 22px}input{padding:6px 8px;width:260px}</style>
<main><h1>Provider page stand-in</h1><p id="shown">waiting for the handshake</p><input placeholder="Type here"></main>
<script>
const log=[];let sid='';
const dark=matchMedia('(prefers-color-scheme: dark)');
function send(command,parameters,id,data){window.kicad.postMessage(JSON.stringify({version:1,session_id:sid,message_id:id,command:command,parameters:parameters,data:data||''}));}
window.kiclient={postMessage:function(text){
  const e=JSON.parse(text);log.push(e);document.getElementById('shown').textContent=e.command+' '+e.status;
  if(e.command==='NEW_SESSION'&&!e.response_to){sid=e.session_id;send('GET_SOURCE_INFO',{},1);}
  else if(e.command==='GET_SOURCE_INFO'){send('DL_FOOTPRINT',{content_type:'KICAD_FOOTPRINT_V1',name:"R's \\ 0603",library:'Device'},2,btoa('(footprint "x")'));}
}};
window.snapshot=function(){return JSON.stringify({log:log,dark:dark.matches,w:innerWidth,h:innerHeight,ratio:devicePixelRatio,focus:document.hasFocus()});};
</script>"#;

struct Parent(HWND);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let handle = Win32WindowHandle::new(NonZeroIsize::new(self.0.0 as isize).expect("the window exists"));
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

struct Check {
    name: &'static str,
    ok: bool,
    detail: String,
}

struct Run {
    state: State,
    host: Host,
    parent: Parent,
    bounds: Option<[i32; 4]>,
    dark: bool,
    checks: Vec<Check>,
}

fn rect_of(window: HWND) -> [i32; 4] {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(window, &mut rect).expect("GetWindowRect") };
    [rect.left, rect.top, rect.right - rect.left, rect.bottom - rect.top]
}

fn client_of(window: HWND) -> [i32; 2] {
    let mut rect = RECT::default();
    unsafe { GetClientRect(window, &mut rect).expect("GetClientRect") };
    [rect.right, rect.bottom]
}

fn inside(top: HWND, child: HWND) -> [i32; 4] {
    let c = rect_of(child);
    let mut origin = POINT::default();
    unsafe { windows::Win32::Graphics::Gdi::ClientToScreen(top, &mut origin).ok().expect("ClientToScreen") };
    [c[0] - origin.x, c[1] - origin.y, c[2], c[3]]
}

fn pump_messages() {
    let mut message = MSG::default();
    while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

fn region(top: HWND) -> [i32; 4] {
    let [w, h] = client_of(top);
    let rect = [20.0, 90.0, (w - 40) as f32, (h - 120) as f32];
    physical(rect, 1.0)
}

fn capture(top: HWND, path: &std::path::Path) -> Result<usize, String> {
    let [_, _, w, h] = rect_of(top);
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(memory, bitmap.into());
        let printed = PrintWindow(top, memory, PRINT_WINDOW_FLAGS(2)).as_bool();
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let lines = GetDIBits(memory, bitmap, 0, h as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        SelectObject(memory, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        if !printed || lines == 0 {
            return Err(format!("PrintWindow {printed}, GetDIBits lines {lines}"));
        }
    }
    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2);
        px[3] = 255;
    }
    let colours = pixels.chunks_exact(4).map(|px| u32::from_le_bytes([px[0], px[1], px[2], 0])).collect::<std::collections::HashSet<_>>().len();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path).map_err(|e| e.to_string())?), w as u32, h as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().and_then(|mut writer| writer.write_image_data(&pixels)).map_err(|e| e.to_string())?;
    Ok(colours)
}

impl Run {
    fn frame(&mut self) {
        pump_messages();
        self.state.remote_panel_poll();
        let commands = std::mem::take(&mut self.state.remote_panel.as_mut().expect("open").commands);
        self.host.apply(&self.parent, commands, self.bounds, self.dark).expect("the host applies the commands");
    }

    fn until(&mut self, seconds: u64, mut done: impl FnMut(&mut Run) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(seconds).min(DEADLINE);
        loop {
            self.frame();
            if done(self) {
                return true;
            }
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn settle(&mut self, millis: u64) {
        let end = Instant::now() + Duration::from_millis(millis);
        while Instant::now() < end {
            self.frame();
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn snapshot(&mut self) -> Option<Value> {
        let slot: Arc<Mutex<Option<String>>> = Arc::default();
        let sink = slot.clone();
        self.host.view().expect("a web view exists").evaluate_script_with_callback("window.snapshot()", move |json| *sink.lock().unwrap() = Some(json)).expect("evaluate_script_with_callback");
        let mut text = None;
        self.until(5, |_| {
            text = slot.lock().unwrap().clone();
            text.is_some()
        });
        let outer: String = serde_json::from_str(&text?).ok()?;
        serde_json::from_str(&outer).ok()
    }

    fn check(&mut self, name: &'static str, ok: bool, detail: String) {
        println!("interactive {}: {name} ({detail})", if ok { "PASS" } else { "FAIL" });
        self.checks.push(Check { name, ok, detail });
    }

    fn child(&self) -> HWND {
        self.host.view().expect("a web view exists").hwnd()
    }
}

#[test]
#[ignore = "opens one window on the screen at 100,100, 900 by 640 pixels, with a web view and a local test page, for about 30 seconds; no network"]
fn interactive_the_web_view_follows_its_region_exchanges_provider_messages_and_follows_the_theme() {
    let directory = crate::test_ref::scratch("interactive-web-view");
    let out = std::env::var_os("KELVIN_INTERACTIVE_OUT").map_or_else(|| directory.clone(), PathBuf::from);
    std::fs::create_dir_all(&out).unwrap();
    let (mut state, scratch, _) = opened("interactive", open_provider, false);
    {
        let panel = state.remote_panel.as_mut().unwrap();
        panel.web = true;
        let mut provider = kelvin_engine::remote_provider::metadata::RemoteProviderMetadata::default();
        provider.provider_name = PROVIDER_NAME.to_owned();
        panel.provider = Some(provider);
    }
    let top = unsafe { CreateWindowExW(Default::default(), w!("STATIC"), w!("Kelvin interactive web view test"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, WINDOW_AT.0, WINDOW_AT.1, WINDOW_SIZE.0, WINDOW_SIZE.1, None, None, None, None) }.expect("the test window opens");
    let started = Instant::now();
    let profile = directory.join("profile");
    let mut run = Run { state, host: Host::new(Rc::new(|| {})), parent: Parent(top), bounds: Some(region(top)), dark: true, checks: Vec::new() };
    run.settle(300);
    run.check("the host builds no web view before a Show command", run.host.view().is_none(), "no view after 300 ms of frames".to_owned());

    run.bounds = Some(region(top));
    run.state.remote_panel.as_mut().unwrap().commands.push(Command::Show { profile: profile.clone(), content: Content::Html(PAGE.to_owned()) });
    run.frame();
    run.check("a Show command builds the web view", run.host.view().is_some(), "view built".to_owned());
    let exchanged = run.until(20, |run| run.state.remote_panel.as_ref().is_some_and(|panel| panel.session.id.len() > 8) && scratch.join("libs/footprints/acme_device.pretty").read_dir().is_ok_and(|mut files| files.next().is_some()));
    run.settle(400);
    let snapshot = run.snapshot();
    let log: Vec<Value> = snapshot.as_ref().and_then(|value| value["log"].as_array().cloned()).unwrap_or_default();
    let names: Vec<String> = log.iter().map(|envelope| format!("{} {}", envelope["command"].as_str().unwrap_or(""), envelope["status"].as_str().unwrap_or(""))).collect();
    run.check("message channel: the page loads and receives the handshake with the session of the panel", log.first().is_some_and(|first| first["command"] == "NEW_SESSION" && first["session_id"] == Value::String(run.state.remote_panel.as_ref().unwrap().session.id.clone())), format!("{names:?}"));
    let info = log.iter().find(|envelope| envelope["command"] == "GET_SOURCE_INFO");
    run.check("message channel: the page asks and the panel answers over the host script call", info.is_some_and(|reply| reply["status"] == "OK" && reply["response_to"] == 1), format!("{info:?}"));
    run.check("message channel: a quote and a backslash survive the script call", info.is_some_and(|reply| reply["parameters"]["provider_name"] == PROVIDER_NAME), format!("{:?}", info.map(|reply| &reply["parameters"]["provider_name"])));
    let footprints = scratch.join("libs/footprints/acme_device.pretty");
    let saved: Vec<String> = footprints.read_dir().map(|files| files.flatten().map(|file| file.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    run.check("import: a payload from the page is saved under a clean name and its library is registered", exchanged && saved == ["R_s___0603.kicad_mod"] && scratch.join("project/fp-lib-table").is_file(), format!("{saved:?}, {NAME:?}"));
    let imported = log.iter().find(|envelope| envelope["command"] == "DL_FOOTPRINT");
    run.check("import: the page receives the reply", imported.is_some_and(|reply| reply["status"] == "OK" && reply["response_to"] == 2), format!("{imported:?}"));

    let want = region(top);
    let native = inside(top, run.child());
    run.check("position and size: the child window sits on the region", native == want, format!("region {want:?}, native {native:?}"));
    let viewport_ok = |snapshot: &Option<Value>, want: [i32; 4]| {
        snapshot.as_ref().is_some_and(|value| {
            let (w, h, ratio) = (value["w"].as_f64().unwrap_or(0.0), value["h"].as_f64().unwrap_or(0.0), value["ratio"].as_f64().unwrap_or(1.0));
            (w * ratio - f64::from(want[2])).abs() <= ratio + 0.5 && (h * ratio - f64::from(want[3])).abs() <= ratio + 0.5
        })
    };
    let (page_w, page_h, ratio) = snapshot.as_ref().map_or((0.0, 0.0, 1.0), |value| (value["w"].as_f64().unwrap_or(0.0), value["h"].as_f64().unwrap_or(0.0), value["ratio"].as_f64().unwrap_or(1.0)));
    run.check("scale: the page viewport equals the region", viewport_ok(&snapshot, want), format!("page {page_w} x {page_h} at ratio {ratio}, region {} x {}", want[2], want[3]));
    run.check("theme: the page follows the dark frame", snapshot.as_ref().is_some_and(|value| value["dark"] == true), format!("{:?}", snapshot.as_ref().map(|v| &v["dark"])));
    let picture = out.join("remote-panel-web-view-dark.png");
    let result = capture(top, &picture);
    run.check("capture of the dark window", matches!(&result, Ok(colours) if *colours > 16), format!("{} -> {result:?}", picture.display()));

    unsafe { SetWindowPos(top, None, 0, 0, RESIZED.0, RESIZED.1, SWP_NOMOVE | SWP_NOZORDER) }.expect("resize");
    run.bounds = Some(region(top));
    run.settle(700);
    let (want, native, snapshot) = (region(top), inside(top, run.child()), run.snapshot());
    run.check("resize: the child window follows the region", native == want, format!("region {want:?}, native {native:?}"));
    run.check("resize: the page viewport follows", viewport_ok(&snapshot, want), format!("{:?} x {:?}", snapshot.as_ref().map(|v| &v["w"]), snapshot.as_ref().map(|v| &v["h"])));

    run.bounds = None;
    run.settle(400);
    let hidden = !unsafe { IsWindowVisible(run.child()) }.as_bool();
    run.check("overlap: the child window is hidden while a menu or dialog covers the region", hidden, format!("hidden {hidden}"));
    run.bounds = Some(region(top));
    run.settle(400);
    let shown = unsafe { IsWindowVisible(run.child()) }.as_bool();
    run.check("overlap: the child window shows again when the cover leaves", shown, format!("visible {shown}"));

    run.host.view().unwrap().focus().expect("focus");
    run.settle(500);
    let snapshot = run.snapshot();
    let focus = unsafe { GetFocus() };
    let child = run.child();
    run.check("focus: the page has the keyboard focus after the host gave it", snapshot.as_ref().is_some_and(|value| value["focus"] == true) && (focus == child || unsafe { IsChild(child, focus) }.as_bool()), format!("{:?}", snapshot.as_ref().map(|v| &v["focus"])));
    run.host.view().unwrap().focus_parent().expect("focus_parent");
    run.settle(500);
    let snapshot = run.snapshot();
    run.check("focus: the page lost the keyboard focus when the host took it back", snapshot.as_ref().is_some_and(|value| value["focus"] == false), format!("{:?}", snapshot.as_ref().map(|v| &v["focus"])));

    run.dark = false;
    run.settle(600);
    let snapshot = run.snapshot();
    run.check("theme: the page follows the light frame", snapshot.as_ref().is_some_and(|value| value["dark"] == false), format!("{:?}", snapshot.as_ref().map(|v| &v["dark"])));
    let picture = out.join("remote-panel-web-view-light.png");
    let result = capture(top, &picture);
    run.check("capture of the light window", matches!(&result, Ok(colours) if *colours > 16), format!("{} -> {result:?}", picture.display()));

    run.state.remote_panel.as_mut().unwrap().commands.push(Command::ClearData);
    run.frame();
    run.check("sign-out: the cookies and the data of the page are cleared without an error", true, "ClearData applied".to_owned());

    let child = run.child();
    run.state.remote_panel.as_mut().unwrap().commands.push(Command::Hide);
    run.settle(500);
    let gone = run.host.view().is_none() && !unsafe { IsWindow(Some(child)) }.as_bool();
    run.check("close: the Hide command destroys the web view and its child window", gone, format!("view {}", run.host.view().is_some()));

    run.host.dispose();
    let _ = unsafe { DestroyWindow(top) };
    pump_messages();
    let _ = std::fs::remove_dir_all(&directory);
    let _ = std::fs::remove_dir_all(&scratch);
    let passed = run.checks.iter().filter(|check| check.ok).count();
    println!("interactive result: {passed} of {} checks pass in {:.0} s", run.checks.len(), started.elapsed().as_secs_f64());
    let failed: Vec<String> = run.checks.iter().filter(|check| !check.ok).map(|check| format!("{}: {}", check.name, check.detail)).collect();
    assert!(failed.is_empty(), "web view checks failed:\n{}", failed.join("\n"));
}
