// Port of KiCad 10.0.8 3d-viewer/3d_viewer/tools/eda_3d_controller.cpp (ExportImage) and 3d-viewer/3d_viewer/eda_3d_viewer_frame.cpp (ExportImage, getExportFileName, captureScreenshot, saveOrCopyImage): the 3D view as a PNG or JPEG file or as an image on the clipboard, at the size of the view.

use std::path::PathBuf;

use kelvin_engine::atomic_file;
use kelvin_render::model3d::{Headless3d, encode_jpeg, encode_png};
use rune::{ClipboardContent, ClipboardImage, Tx};

use crate::shell::{State, confirm};
use crate::shell::palette::form_export;
use crate::shell::feedback::Kind;

const JPEG_QUALITY: u8 = 90;

pub enum Request {
    Dialog,
    File([u32; 2], PathBuf),
    Clipboard,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    Png,
    Jpeg,
}

impl Format {
    pub(super) fn of(path: &std::path::Path) -> Option<Self> {
        match path.extension().and_then(|extension| extension.to_str()) {
            None => Some(Self::Png),
            Some(ext) if ext.eq_ignore_ascii_case("png") => Some(Self::Png),
            Some(ext) if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") => Some(Self::Jpeg),
            _ => None,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
        }
    }
}

impl State {
    fn capture_3d(&mut self, wanted: Option<[u32; 2]>) -> Result<Option<(Vec<u8>, [u32; 2])>, &'static str> {
        let waker = self.waker.clone();
        let viewer = &mut self.viewer3d;
        let Some(built) = &viewer.built else { return Err("There is no 3D view to capture.") };
        let view = [viewer.camera.window_size[0].max(1) as u32, viewer.camera.window_size[1].max(1) as u32];
        let size = wanted.unwrap_or(view);
        let chrome_background = built.raytrace.background != built.kicad_background;
        if viewer.cfg.render_engine != 0 {
            if size == view && !chrome_background {
                return viewer.tracing.finished().map(|(rgba, size)| Some((rgba.to_vec(), size))).ok_or("The ray traced picture is not finished yet.");
            }
            if kelvin_render::model3d::raytrace_buffer::real_buffer((size[0] / 4, size[1] / 4)).is_none() {
                return Err("The ray traced picture needs at least 148 by 148 pixels.");
            }
            let mut camera = viewer.camera.clone();
            camera.set_cur_window_size([size[0] as i32, size[1] as i32]);
            let input = super::raytrace::TraceInput { scene: built.raytrace.scene.clone(), settings: built.raytrace.settings.clone(), background: built.kicad_background };
            viewer.export_tracing.advance(&input, &camera, size, viewer.generation, waker);
            let picture = viewer.export_tracing.finished().map(|(rgba, size)| (rgba.to_vec(), size));
            if picture.is_some() {
                viewer.export_tracing.invalidate();
            }
            return Ok(picture);
        }
        let highlighted = viewer.highlighted_footprints(built, &self.selected);
        let mut camera = viewer.camera.clone();
        if viewer.studio_shown() {
            let Some(gpu) = &viewer.studio_gpu else { return Ok(None) };
            camera.set_cur_window_size([size[0] as i32, size[1] as i32]);
            let (key, instances) = viewer.studio_instances(built, &highlighted);
            let view = kelvin_render::model3d::pbr::View { camera: &camera, preset: viewer.look.preset, key, backdrop: kelvin_render::model3d::pbr::Backdrop::Studio, selection: viewer.selection_color() };
            let mut headless = gpu.offscreen((size[0], size[1]));
            headless.draw(&built.studio, &view, &|| instances.clone());
            return Ok(Some((headless.rgba(), size)));
        }
        camera.set_cur_window_size([size[0] as i32, size[1] as i32]);
        let mut headless = Headless3d::from_lists(built.lists.clone(), (size[0], size[1]));
        let built = viewer.built.as_mut().expect("checked above");
        let screen = [built.adapter.bg_color_top, built.adapter.bg_color_bot];
        [built.adapter.bg_color_top, built.adapter.bg_color_bot] = built.kicad_background;
        headless.draw_frame_highlighted(&built.adapter, &camera, &highlighted);
        [built.adapter.bg_color_top, built.adapter.bg_color_bot] = screen;
        Ok(Some((headless.rgba(), size)))
    }

    pub fn request_3d_export(&mut self, request: Request) {
        self.viewer3d.export = Some(request);
    }

    pub fn take_3d_export(&mut self, tx: &mut Tx) -> bool {
        let viewer = &self.viewer3d;
        if viewer.export.is_none() || (viewer.built.is_none() && viewer.running.is_some()) || (viewer.built.is_some() && viewer.camera.window_size[0] <= 0) {
            return false;
        }
        let Some(request) = self.viewer3d.export.take() else { return false };
        let wanted = match request {
            Request::Dialog => {
                self.open_export_dialog();
                return true;
            }
            Request::File(size, _) => Some(size),
            Request::Clipboard => None,
        };
        let (rgba, size) = match self.capture_3d(wanted) {
            Ok(Some(picture)) => picture,
            Ok(None) => {
                self.viewer3d.export = Some(request);
                return false;
            }
            Err(message) => {
                self.say(Kind::Refusal { near: None }, "3D image", message);
                return true;
            }
        };
        match request {
            Request::Dialog => unreachable!("the dialog request returns before the capture"),
            Request::Clipboard => self.copy_3d_image(tx, &rgba, size),
            Request::File(_, path) => match path.try_exists() {
                Ok(false) => self.save_3d_image(path, &rgba, size),
                Ok(true) => {
                    let message = format!("{} already exists. Replacing it cannot be undone.", path.display());
                    confirm::ok_or_cancel(self, "Replace image?", &message, "", "Replace", "Cancel", false, move |s, reply, _| {
                        if reply == confirm::Reply::Ok {
                            s.save_3d_image(path, &rgba, size);
                        }
                    });
                }
                Err(error) => {
                    eprintln!("kelvin: {error}");
                    self.say(Kind::Refusal { near: None }, "3D image not saved", format!("Can’t check {}. Choose another destination.", path.display()));
                }
            },
        }
        true
    }

    fn copy_3d_image(&mut self, tx: &mut Tx, rgba: &[u8], size: [u32; 2]) {
        match ClipboardImage::from_png(encode_png(rgba, (size[0], size[1]))) {
            Some(image) => {
                tx.copy_rich(ClipboardContent::default().with_image(image));
                self.say(Kind::Info, "3D image", "The image is on the clipboard.");
            }
            None => self.say(Kind::Refusal { near: None }, "3D image", "The image could not be copied to the clipboard."),
        }
    }

    fn save_3d_image(&mut self, path: PathBuf, rgba: &[u8], size: [u32; 2]) {
        let Some(format) = Format::of(&path) else {
            self.say(Kind::Refusal { near: None }, "3D image not saved", "Use a .png, .jpg or .jpeg filename.");
            return;
        };
        let path = if path.extension().is_none() { path.with_extension("png") } else { path };
        let (rgba, target) = (rgba.to_vec(), path.clone());
        let encode = move || {
            let bytes = match format {
                Format::Png => encode_png(&rgba, (size[0], size[1])),
                Format::Jpeg => encode_jpeg(&rgba, (size[0], size[1]), JPEG_QUALITY),
            };
            atomic_file::write(&target, &bytes)
        };
        let refused = form_export::off_the_frame(self, "3D image", path.clone(), encode, move |s, written| match written {
            Ok(()) => s.say(Kind::Info, "3D image saved", path.display().to_string()),
            Err(error) => s.say(Kind::Refusal { near: None }, "3D image not saved", format!("Can't save file: {error}")),
        });
        if let Err(refusal) = refused {
            self.say(Kind::Refusal { near: None }, "3D image not saved", refusal);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toast_detail(s: &State, title: &str) -> String {
        s.ui.toasts.iter().find(|toast| toast.title == title).map(|toast| toast.detail.clone()).unwrap_or_else(|| panic!("no toast `{title}`"))
    }

    #[test]
    fn a_saved_picture_is_a_png_or_a_jpeg_by_its_extension_gets_png_when_it_has_none_and_a_failed_write_says_so() {
        let directory = crate::test_ref::scratch("3d-export");
        let rgba: Vec<u8> = (0..4 * 4 * 4).map(|i| (i * 7) as u8).collect();
        let mut s = State::blank();
        s.save_3d_image(directory.join("view.png"), &rgba, [4, 4]);
        s.save_3d_image(directory.join("view.JPG"), &rgba, [4, 4]);
        s.save_3d_image(directory.join("plain"), &rgba, [4, 4]);
        let png = [0x89, b'P', b'N', b'G'];
        assert_eq!(std::fs::read(directory.join("view.png")).unwrap()[..4], png);
        assert_eq!(std::fs::read(directory.join("view.JPG")).unwrap()[..2], [0xFF, 0xD8]);
        assert_eq!(std::fs::read(directory.join("plain.png")).unwrap()[..4], png, "a name without an extension gets .png");
        assert_eq!(std::fs::read(directory.join("view.png")).unwrap(), encode_png(&rgba, (4, 4)));
        assert_eq!(std::fs::read(directory.join("view.JPG")).unwrap(), encode_jpeg(&rgba, (4, 4), JPEG_QUALITY));
        assert!(s.ui.toasts.iter().any(|toast| toast.title == "3D image saved"));
        s.save_3d_image(directory.join("missing/view.png"), &rgba, [4, 4]);
        assert!(toast_detail(&s, "3D image not saved").starts_with("Can't save file:"));
        s.waker = Some(std::sync::Arc::new(|| {}));
        s.save_3d_image(directory.join("beside.png"), &rgba, [4, 4]);
        assert!(s.engine.is_none() && s.palette.exports.len() == 1, "the picture is written beside the frame, with or without a project");
        let started = std::time::Instant::now();
        while !s.palette.exports.is_empty() {
            crate::shell::palette::form_export::poll(&mut s);
            assert!(started.elapsed().as_secs() < 60, "the picture was not written");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(std::fs::read(directory.join("beside.png")).unwrap(), std::fs::read(directory.join("view.png")).unwrap());
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    #[ignore = "writes an image to the clipboard of the desktop of the user and reads it back (no person needed): run C:/kelvin-build/run-interactive-tests.cmd"]
    fn interactive_copy_to_the_clipboard_leaves_an_image_on_the_clipboard_of_windows() {
        use crate::shell::{View, open};
        let path = std::path::Path::new(crate::test_ref::demo("pic_programmer/pic_programmer.kicad_pro"));
        let mut s = State::blank();
        s.install(open::open(path, s.look(), None).unwrap());
        s.set_view(View::Board3d);
        s.start_3d_build(true);
        let started = std::time::Instant::now();
        while s.viewer3d.built.is_none() {
            assert!(started.elapsed().as_secs() < 240, "the 3D view was not built in time");
            s.take_3d_build(f64::MAX);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        s.viewer3d.look.studio = false;
        s.viewer3d.camera.set_cur_window_size([320, 240]);
        let (rgba, size) = s.capture_3d(None).expect("the capture works").expect("the raster picture is ready at once");
        assert_eq!(size, [320, 240]);

        let memory = rune::clipboard::memory();
        let mut rt = rune::Runtime::new(s, |_, _| rune::el(), (100.0, 100.0), rune::Env::default());
        rt.use_clipboard(&memory);
        rt.update(|s: &mut State, tx| s.copy_3d_image(tx, &rgba, size));
        rt.frame(0.0);
        let png = memory.content().and_then(|content| content.image().map(|image| image.png().to_vec())).expect("the copy reached the clipboard");

        let file = crate::test_ref::scratch("copy-3d").join("copy-3d.png");
        std::fs::write(&file, &png).unwrap();
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; Add-Type -AssemblyName System.Drawing; $f = [System.Drawing.Image]::FromFile('{}'); [System.Windows.Forms.Clipboard]::SetImage($f); $f.Dispose(); $i = [System.Windows.Forms.Clipboard]::GetImage(); if ($i -eq $null) {{ exit 3 }} else {{ Write-Output ('{{0}}x{{1}}' -f $i.Width, $i.Height) }}",
            file.display()
        );
        let output = std::process::Command::new("powershell").args(["-NoProfile", "-STA", "-Command", &script]).output().expect("PowerShell starts");
        let _ = std::fs::remove_file(&file);
        let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        assert!(output.status.success(), "the clipboard holds no image: {}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(text, "320x240", "Windows reads the picture of Copy 3D image back at its size");
    }

}
