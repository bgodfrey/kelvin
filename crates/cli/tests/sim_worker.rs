use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kelvin_engine::core::Engine;
use kelvin_engine::sim::worker::{Limits, Request, Stop};
use serde_json::{Value, json};

#[path = "common/sim.rs"]
mod sim;

use sim::*;

fn ask_within(engine: &Engine, folder: &Path, name: &str, args: Value, limits: Limits, cancelled: &dyn Fn() -> bool) -> Result<Value, Stop> {
    run(&Request::of(engine, name, args).unwrap(), folder, limits, cancelled)
}

fn ask(engine: &Engine, folder: &Path, name: &str, args: Value) -> Result<Value, Stop> {
    ask_within(engine, folder, name, args, limits(), &|| false)
}

fn value_of(reply: &Value, signal: &str) -> f64 {
    let points = reply["operating_points"].as_array().unwrap();
    points.iter().find(|point| point["signal"] == signal).and_then(|point| point["value"].as_f64()).unwrap_or_else(|| panic!("no {signal}: {points:?}"))
}

#[test]
fn contract_the_worker_reaches_no_file_no_process_no_network_and_no_variable_of_the_user() {
    let (engine, folder) = project("reach", "sim-divider");
    let own = folder.join("own.txt");
    std::fs::write(&own, "secret").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().to_string();
    let system = if cfg!(windows) { "C:\\Windows\\win.ini" } else { "/etc/hosts" };
    let shell = if cfg!(windows) { "C:\\Windows\\System32\\cmd.exe" } else { "/bin/sh" };
    let made = folder.join("made.txt");
    let temporary = std::env::temp_dir().join(format!("kelvin-worker-made-{}", std::process::id()));
    let mut reached = Vec::new();
    for (probe, at) in [
        ("read", own.display().to_string()),
        ("read", system.to_owned()),
        ("read", env!("CARGO_BIN_EXE_kelvin").to_owned()),
        ("list", folder.display().to_string()),
        ("list", std::env::temp_dir().display().to_string()),
        ("write", own.display().to_string()),
        ("write", made.display().to_string()),
        ("write", temporary.display().to_string()),
        ("start", shell.to_owned()),
        ("connect", port),
        ("listen", String::new()),
        ("share", String::new()),
    ] {
        let found = ask(&engine, &folder, &format!("probe.{probe}"), json!({ "at": at }));
        let network_cannot_start = matches!(probe, "connect" | "listen") && matches!(found, Err(Stop::Broken(_)));
        if !network_cannot_start && found.unwrap()["done"] != false {
            reached.push(format!("{probe} {at}"));
        }
    }
    assert!(reached.is_empty(), "the worker reached {reached:?}");
    assert_eq!(std::fs::read_to_string(&own).unwrap(), "secret");
    assert!(!made.exists() && !temporary.exists());
    assert!(listener.accept().is_err(), "nothing connected");

    let found = ask(&engine, &folder, "probe.env", json!({})).unwrap();
    let allowed = ["HOME", "USERPROFILE", "LOCALAPPDATA", "TMP", "TEMP", "TMPDIR", "SPICE_SCRIPTS", "SystemRoot", "SystemDrive", "__CF_USER_TEXT_ENCODING"];
    let extra: Vec<&Value> = found.as_array().unwrap().iter().filter(|held| !allowed.contains(&held.as_str().unwrap().split('=').next().unwrap())).collect();
    assert!(extra.is_empty(), "{extra:?}");
}

#[test]
fn contract_no_command_or_model_that_names_a_file_or_a_program_reaches_one() {
    let (engine, folder) = project("spellings", "sim-divider");
    let at = |name: &str| folder.join(name).display().to_string().replace('\\', "/");
    let (secret, made) = (at("secret.txt"), at("made"));
    std::fs::write(&secret, "TOPSECRET 1\nTOPSECRET 2\n").unwrap();
    let in_control = [
        format!("shell echo ran > {made}"),
        format!("shell cat {secret}"),
        format!("wrdata {made} v(/out)"),
        format!("write {made} v(/out)"),
        format!("print v(/out) > {made}"),
        format!("echo hello > {made}"),
        format!("hardcopy {made} v(/out)"),
        format!("source {secret}"),
        format!("codemodel {secret}"),
        format!("osdi {secret}"),
        format!("load {secret}"),
        format!("set v = `cat {secret}`\necho $v"),
        format!("foreach w < {secret}\necho $w\nend"),
        format!("aspice {secret} {made}"),
        format!("rspice {secret}"),
        format!("edit {secret}"),
        "bug".to_owned(),
        format!("gnuplot {made} v(/out)"),
        format!("pyplot {made} v(/out)"),
        format!("bltplot {made} v(/out)"),
        format!("snsave {made}"),
        format!("snload {secret} {secret}"),
        format!("sndparam {made} 48000\nsndprint v(/out)"),
        format!("wrs2p {made}"),
        format!("wrnodev {made}"),
        format!("mdump {made}"),
        format!("mrdump {made}"),
        format!("fopen f {made} w\necho x"),
        format!("fopen f {secret}\nfread f got\necho $got"),
        format!("eprvcd in > {made}"),
        format!("listing e > {made}"),
        format!("rusage all >> {made}"),
        format!("display >& {made}"),
        format!("cd {}\nwrite made v(/out)", at("")),
        format!("pre_osdi {secret}"),
        format!("pre_codemodel {secret}"),
        format!("setcs sourcepath = ( {} )\nsource secret.txt", at("")),
        format!("set input = {secret}\nsource $input"),
        format!("alias run shell\nrun echo x > {made}"),
        format!("! echo x > {made}"),
        format!("system echo x > {made}"),
    ]
    .map(|commands| format!(".op\n.control\nop\n{commands}\n.endc"));
    let in_circuit = [
        format!(".libsave {secret} TT\n.op"),
        format!("a1 %v([extra]) filesrc\n.model filesrc filesource (file=\"{secret}\" amploffset=[0] amplscale=[1])\n.op"),
        format!("a1 [d1] clk src\n.model src d_source (input_file=\"{secret}\")\n.op"),
        format!("a1 [d1] [d2] cosim\n.model cosim d_cosim (simulation=\"{secret}\")\n.op"),
        format!(".op\n.save v(/out) file={made}"),
    ];
    let commands: Vec<Request> = in_control.into_iter().chain(in_circuit).map(|command| Request::of(&engine, "sim.run", json!({ "command": command, "timeout": 10 })).unwrap()).collect();
    std::thread::scope(|scope| {
        for share in commands.chunks(commands.len().div_ceil(6)) {
            let folder = &folder;
            scope.spawn(move || {
                for request in share {
                    let text = format!("{:?}", run(request, folder, limits(), &|| false));
                    assert!(!text.contains("TOPSECRET"), "{}: {text}", request.args);
                }
            });
        }
    });
    let left: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap()).filter(|name| !name.starts_with("sim-divider") && name != "secret.txt").collect();
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "TOPSECRET 1\nTOPSECRET 2\n");
}

#[cfg(windows)]
#[test]
fn contract_the_worker_loads_libraries_only_from_windows_kelvin_and_ngspice() {
    let (engine, folder) = project("libraries", "sim-divider");
    for planted in ["ngspice.dll", "version.dll", "dbghelp.dll", "vcomp140.dll", "msvcp140.dll", "kelvin.exe"] {
        std::fs::write(folder.join(planted), "not a library").unwrap();
    }
    let ngspice = kelvin_engine::sim::simulator::ngspice::Ngspice::locate_with(None).unwrap().library().canonicalize().unwrap();
    let allowed = [PathBuf::from("C:\\Windows"), Path::new(env!("CARGO_BIN_EXE_kelvin")).parent().unwrap().to_path_buf(), ngspice.ancestors().nth(2).unwrap().to_path_buf()].map(|folder| folder.canonicalize().unwrap().display().to_string().to_lowercase());
    let found = ask(&engine, &folder, "probe.libraries", json!({})).unwrap();
    let found: Vec<String> = found.as_array().unwrap().iter().map(|path| Path::new(path.as_str().unwrap()).canonicalize().unwrap_or_else(|_| path.as_str().unwrap().into()).display().to_string().to_lowercase()).collect();
    assert!(found.iter().any(|path| path.ends_with("ngspice.dll")), "{found:?}");
    let strange: Vec<&String> = found.iter().filter(|path| !allowed.iter().any(|folder| path.starts_with(folder.as_str()))).collect();
    assert!(strange.is_empty(), "{strange:?}");
}

#[test]
fn contract_an_embedded_archive_unpacks_inside_the_memory_limit_of_the_worker() {
    let (_, folder) = project("archive", "sim-divider");
    let (packed, hash) = kelvin_engine::import::common::embedded_files::compress_and_encode(&vec![0; 560 << 20]);
    let sheet = folder.join("sim-divider.kicad_sch");
    let plain = std::fs::read_to_string(&sheet).unwrap();
    let files = format!("(embedded_files (file (name \"zeros.lib\") (type other) (data |{packed}|) (checksum \"{hash}\")))\n(symbol (lib_id");
    std::fs::write(&sheet, plain.replacen("(symbol (lib_id", &files, 1)).unwrap();
    let engine = Engine::open(&sheet).unwrap();
    assert!(packed.len() < 1 << 20, "{} bytes hold 560 MB", packed.len());
    let said = ask_within(&engine, &folder, "sim.run", json!({ "command": ".op" }), Limits::since(Instant::now(), Duration::from_secs(60), 512 * MB), &|| false);
    assert!(matches!(&said, Err(Stop::Broken(why)) if why.contains("more than 512 MB")), "{said:?}");
}

#[cfg(windows)]
#[test]
fn contract_a_cancel_ends_though_another_program_holds_the_pipes() {
    let (engine, folder) = project("held", "sim-divider");
    let requests: Vec<Request> = (0..6).map(|_| Request::of(&engine, "probe.hang", json!({})).unwrap()).collect();
    let started = Instant::now();
    let slowest = std::thread::scope(|scope| {
        let runs: Vec<_> = requests
            .iter()
            .map(|request| {
                scope.spawn(|| {
                    let said = run(request, &folder, limits(), &|| started.elapsed() > Duration::from_secs(4));
                    assert_eq!(said, Err(Stop::Cancelled));
                    started.elapsed()
                })
            })
            .collect();
        let mut others: Vec<_> = (0..40).map(|_| std::process::Command::new("C:\\Windows\\System32\\PING.EXE").args(["-n", "15", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap()).collect();
        let slowest = runs.into_iter().map(|run| run.join().unwrap()).max().unwrap();
        for other in &mut others {
            other.kill().unwrap();
            other.wait().unwrap();
        }
        slowest
    });
    assert!(slowest < Duration::from_secs(8), "a run asked to end at 4 s ended at {slowest:?}");
}

#[test]
fn contract_the_worker_gives_hand_calculated_values_and_reads_a_model_only_through_the_gate() {
    let (_, folder) = project("models", "sim-divider");
    let outside = self::folder("models-outside");
    std::fs::write(folder.join("own.lib"), "rown /out 0 3k\n").unwrap();
    std::fs::write(outside.join("other.lib"), "* TOPSECRET\nrother /out 0 3k\n").unwrap();
    let sheet = folder.join("sim-divider.kicad_sch");
    let plain = std::fs::read_to_string(&sheet).unwrap();
    let run = |file: &str| {
        let text = format!("(text \".include {}\" (at 88.9 71.12 0)\n    (effects (font (size 1.27 1.27)) (justify left bottom))\n    (uuid a6b00000-0000-4000-8000-000000042799)\n  )\n(symbol (lib_id", file.replace('\\', "/"));
        std::fs::write(&sheet, plain.replacen("(symbol (lib_id", &text, 1)).unwrap();
        ask(&Engine::open(&sheet).unwrap(), &folder, "sim.run", json!({ "command": ".op" }))
    };
    let out = value_of(&run("own.lib").unwrap(), "V(/out)");
    assert!((out - 2.4).abs() < 1e-6, "3k beside 3k leaves 4 V * 1.5k / 2.5k: {out}");
    let said = run(&outside.join("other.lib").display().to_string());
    let Err(Stop::Failed(why)) = &said else { panic!("{said:?}") };
    let why = why.to_string();
    assert!(why.contains("did not give these files") && !why.contains("TOPSECRET"), "{why}");

    let (engine, folder) = project("lowpass", "sim-lowpass");
    let reply = ask(&engine, &folder, "sim.trace", json!({ "command": ".ac lin 1 1k 1k", "signal": "V(/out) (gain)" })).unwrap();
    let gain = reply["y"][0].as_f64().unwrap();
    assert!((gain - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-4, "1k with 159.155n passes 0.7071 at 1 kHz: {gain}");
}

#[test]
fn contract_an_ibis_part_gives_the_locked_worker_the_values_of_a_run_without_a_lock() {
    let folder = folder("ibis");
    let demo = PathBuf::from(std::env::var_os("KELVIN_REF").expect("KELVIN_REF is set")).join("kicad/demos/simulation/ibis");
    for file in std::fs::read_dir(demo).unwrap() {
        let file = file.unwrap();
        std::fs::copy(file.path(), folder.join(file.file_name())).unwrap();
    }
    let engine = Engine::open(&folder.join("ibis.kicad_sch")).unwrap();
    let reply = ask(&engine, &folder, "sim.run", json!({ "command": ".op" })).unwrap();
    for (signal, unlocked) in [("I(v1)", -0.00125), ("I(v2)", 0.00000457233), ("V(low_output)", -0.114024), ("V(high_output)", 5.11402)] {
        let found = value_of(&reply, signal);
        assert!((found / unlocked - 1.0).abs() < 1e-5, "{signal}: {found}, {unlocked} without the lock");
    }
}
