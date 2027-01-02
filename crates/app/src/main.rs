#[cfg(feature = "mem-probe")]
mod kprobe;
mod autosave;
#[cfg_attr(not(target_os = "linux"), path = "embed_none.rs")]
mod embed;
mod crash;
mod smoke;
mod navlib;
mod report_dialog;
mod board_statistics;
mod embedded_files;
mod generators_dialog;
mod syntax_help;
mod update_notice;
mod usage;
mod bom_dialog;
mod database_settings;
mod image_converter;
mod pcm_dialog;
mod check_job;
mod destination_dialog;
mod job_settings;
mod remote_panel;
mod remote_symbols;
mod components;
mod render_job;
mod sim_model_dialog;
mod advanced_config_dialog;
mod configure_paths;
mod footprint_assignment;
mod footprint_viewer;
mod symbol_viewer;
mod library_tables;
mod cells;
mod library_list;
mod library_tree;
mod dialogs;
mod fields_table;
mod fp_fields;
mod pad_table;
mod lib_properties;
mod pin_table;
mod symbol_checker;
mod lib_fields;
mod lib_links;
mod preferences;
mod calculator;
mod setup;
mod project_manager;
mod measurement;
mod shell;
mod test_ref;
#[cfg(test)]
mod test_cases;
#[cfg(all(test, windows))]
mod package_window_tests;
#[cfg(all(test, windows))]
mod tour_window_tests;
#[cfg(all(test, windows))]
mod interactive_bench;
mod kelvin_json;
mod simulator;
mod multiboard;
mod connect_agents;
mod first_run;
mod ai_switch;
mod ledger;
mod receipt;
mod support;
mod intro;
mod theme;
mod vcs;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

use kelvin_app::canvas::CanvasCompositor;
use rune::AppSpec;
use rune::compose::{Compositor, DeviceKey, Frame};

use shell::{State, Viewer3dGpu};

#[cfg(feature = "mem-probe")]
#[global_allocator]
static ALLOCATOR: kprobe::Counting = kprobe::Counting;

struct ShellCompositor {
    canvas: CanvasCompositor<State>,
    viewer3d: Viewer3dGpu,
    drawn: bool,
    seam_ack: bool,
    launch: Option<shell::launch::Probe>,
    smoke: Option<smoke::Smoke>,
    adapter: Option<(DeviceKey, u64)>,
}

impl Compositor<State> for ShellCompositor {
    fn features(&self) -> wgpu::Features {
        self.canvas.features()
    }

    fn animating(&self) -> bool {
        self.smoke.is_some() || self.canvas.animating() || self.viewer3d.animating()
    }

    fn summary(&mut self, device: &wgpu::Device) -> Option<String> {
        self.canvas.summary(device)
    }

    fn render(&mut self, f: &mut Frame<'_, State>) {
        if self.drawn && let Some(probe) = self.launch.take() {
            probe.finish(&mut f.rt.state);
        }
        self.viewer3d.render(f);
        let (device, queue) = (f.device, f.queue);
        let viewer3d = &mut self.viewer3d;
        self.canvas.render_with(f, &mut |pass, site| {
            viewer3d.composite(device, queue, pass, site);
        });
        if !self.drawn {
            self.drawn = true;
            if self.seam_ack {
                kelvin_engine::update::started();
            }
            if let Some(started) = shell::STARTED.get() {
                eprintln!("kelvin: first frame {:.0} ms after start", started.elapsed().as_secs_f64() * 1000.0);
                kelvin_engine::trace::mark("first frame");
                crate::usage::took(&f.rt.state, kelvin_engine::usage::Timed::Start, started.elapsed().as_millis() as u64);
            }
        }
        let key = f.device_key();
        if f.rt.state.ui.feedback.graphics.is_none() {
            let adapter = f.device.adapter_info();
            f.rt.state.ui.feedback.graphics = Some([adapter.name, format!("{:?}", adapter.backend), adapter.driver, adapter.driver_info].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", "));
        }
        let adapter = match self.adapter {
            Some((held, adapter)) if held == key => adapter,
            _ => {
                let mut hasher = DefaultHasher::new();
                format!("{:?}", f.device.adapter_info()).hash(&mut hasher);
                hasher.finish()
            }
        };
        self.adapter = Some((key, adapter));
        shell::after_frame(f.rt, adapter);
        embed::drawn(&f.rt.state);
        if let Some(probe) = &mut self.launch {
            probe.frame(&f.rt.state);
        }
        if let Some(smoke) = &mut self.smoke {
            smoke.frame(f);
        }
        #[cfg(feature = "mem-probe")]
        kprobe::frame(f.device);
        #[cfg(windows)]
        remote_panel::host::frame(f.rt);
    }
}

fn scroll_argv() -> Vec<String> {
    let mut argv: Vec<String> = embed::arguments().into_iter().skip(1).collect();
    if !argv.iter().any(|argument| argument == "--scroll-bars") {
        argv.push("--scroll-bars".into());
        argv.push("always".into());
    }
    argv
}

#[cfg(target_os = "linux")]
fn detach_background_stderr() {
    use std::io::IsTerminal;
    use std::os::fd::AsRawFd;

    let terminal = std::io::stderr().is_terminal();
    let foreground = unsafe { libc::tcgetpgrp(libc::STDERR_FILENO) };
    let hung_up = foreground == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EIO);
    let background = terminal && foreground != unsafe { libc::getpgrp() };
    if !hung_up && !background {
        return;
    }
    if let Ok(null) = std::fs::File::options().write(true).open("/dev/null") {
        unsafe { libc::dup2(null.as_raw_fd(), libc::STDERR_FILENO) };
    }
}

fn main() {
    #[cfg(target_os = "linux")]
    detach_background_stderr();
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "--bench-agent-host") {
        if let Err(error) = shell::benchmark_host() {
            eprintln!("Kelvin benchmark host: {error}");
            std::process::exit(1);
        }
        return;
    }
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "--list-scenes") {
        for (name, _) in shell::SCENES {
            println!("{name}");
        }
        return;
    }
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    embed::start();
    rune::set_app_id("dev.kelvin.Kelvin");
    let smoke = smoke::start();
    #[cfg(feature = "mem-probe")]
    kprobe::start();
    let _ = shell::STARTED.set(Instant::now());
    kelvin_engine::cache::hold_writes();
    kelvin_engine::trace::mark("main");
    kelvin_render::keep_compiled_shaders();
    if !std::env::args().any(|argument| argument == "--scene" || argument == "--snap") {
        preferences::adapter::apply_at_start();
    }
    if std::env::args().any(|argument| argument == "--scene") {
        kelvin_engine::offline::forbid_network();
    } else if std::env::args().any(|argument| argument == "--snap") {
        kelvin_engine::cache::turn_off();
    }
    let scripted = smoke.is_some() || std::env::args().any(|argument| argument == "--scene" || argument == "--snap");
    let arguments = embed::arguments();
    let paths: Vec<std::path::PathBuf> = arguments.iter().skip(1).filter(|argument| !argument.starts_with('-')).map(std::path::PathBuf::from).collect();
    let auxiliary = shell::launch::auxiliary_mode(&arguments, &paths, scripted, rune::is_headless());
    let seam = kelvin_engine::update::local_source().is_ok_and(|source| source.is_some());
    let updating = seam || !auxiliary;
    #[cfg(any(target_os = "windows", target_os = "linux"))]
    if !auxiliary && !rune::single_instance("dev.kelvin.Kelvin") {
        kelvin_engine::update::forwarded();
        return;
    }
    if updating {
        kelvin_engine::update::begin_launch(&kelvin_engine::update_check::running());
    } else if let Err(error) = kelvin_engine::update::present() {
        eprintln!("kelvin: {error}");
    }
    let saved = shell::frame::load();
    let spec = AppSpec {
        min_size: Some((960.0, 640.0)),
        scenes: shell::SCENES,
        fonts: theme::text::FONTS,
        families: theme::text::FAMILIES,
        setup: Some(shell::setup),
        poll: Some(shell::poll),
        on_key: Some(shell::on_key),
        on_text_menu: Some(shell::on_text_menu),
        hold: Some(shell::holds),
        hold_input: Some(shell::holds_input),
        ..AppSpec::new("Kelvin", (1440.0, 900.0), shell::init, shell::view)
    };
    let app = rune::App::new(spec).args(scroll_argv()).modifier_keys().standard_menus().guard_close(shell::leaving::holds, shell::leaving::asked).on_close(shell::leaving::left).on_quit(shell::leaving::left).on_open_file(shell::os_open::open_from_os).on_reopen(shell::os_open::reopened).on_frame_drawn({
        let mut announced = !updating;
        move |_| {
            if !announced {
                announced = true;
                kelvin_engine::update::started();
            }
        }
    });
    shell::leaving::connect(&app.handle());
    shell::native_menu::connect(&app.handle());
    let app = if cfg!(target_os = "macos") { app.titlebar(shell::titlebar::mac_titlebar()) } else { app };
    #[cfg(windows)]
    {
        rune::set_app_icon_resource(1);
        let handle = app.handle();
        remote_panel::host::connect(std::rc::Rc::new(move || handle.wake()));
    }
    let app = {
        let handle = app.handle();
        app.on_window(shell::frame::window_hook(handle))
    };
    let app = app.compositor(ShellCompositor { canvas: CanvasCompositor::new(shell::canvases, shell::workspace::parked_scenes), viewer3d: Viewer3dGpu::default(), drawn: false, seam_ack: seam && auxiliary, launch: shell::launch::Probe::start(), smoke, adapter: None });
    rune::fast_exit(crash::closed_normally);
    crash::watched(crash::record_dir(!auxiliary), move || rune::run_windows(move |displays| [rune::WindowSpec::from_app("main", shell::frame::placed(app, saved, displays))]));
}
