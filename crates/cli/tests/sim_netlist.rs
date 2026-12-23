use std::path::PathBuf;
use std::process::{Command, Output};

const RLC: &str = "series RLC\nVin in 0 AC 1\nL1 in a 10m\nC1 a out 1u\nR1 out 0 10\n.ac dec 200 100 10k\n.print ac v(out)\n.end\n";

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("kelvin-sim-netlist-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("rlc.cir"), RLC).unwrap();
    folder
}

fn sim(folder: &PathBuf, library: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kelvin"));
    command.args(["sim", "netlist", "rlc.cir", "--signal", "V(out)"]).current_dir(folder).env_remove("KELVIN_LEVEL");
    if let Some(library) = library {
        command.env("KELVIN_NGSPICE", library);
    }
    command.output().expect("kelvin starts")
}

#[test]
fn contract_a_missing_simulator_is_an_error_and_gives_no_number() {
    let folder = folder("missing");
    let output = sim(&folder, Some("no-such-ngspice.dll"));
    std::fs::remove_dir_all(&folder).unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(error.contains("Simulator unavailable") && error.contains("nothing was estimated"), "{error}");
}

#[test]
#[ignore = "release: needs the ngspice shared library"]
fn contract_a_spiceinit_beside_the_netlist_is_refused_and_a_clean_folder_gives_the_resonance() {
    let folder = folder("real");
    let clean = sim(&folder, None);
    std::fs::write(folder.join(".spiceinit"), "echo kelvin_marker\n").unwrap();
    let planted = sim(&folder, None);
    std::fs::remove_dir_all(&folder).unwrap();
    let (text, error) = (String::from_utf8_lossy(&clean.stdout), String::from_utf8_lossy(&clean.stderr));
    assert!(clean.status.success(), "{error}");
    let peak: f64 = text.split("dBV) at ").nth(1).and_then(|rest| rest.split(' ').next()).and_then(|word| word.parse().ok()).unwrap_or_else(|| panic!("{text}"));
    let resonance = 1.0 / (2.0 * std::f64::consts::PI * (10e-3_f64 * 1e-6).sqrt());
    assert!((peak - resonance).abs() < 0.01 * resonance, "{text}");
    let printed = format!("{}{}", String::from_utf8_lossy(&planted.stdout), String::from_utf8_lossy(&planted.stderr));
    assert!(!planted.status.success() && planted.stdout.is_empty(), "{printed}");
    assert!(printed.contains("would run '.spiceinit'") && !printed.contains("kelvin_marker"), "{printed}");
}

#[test]
#[ignore = "release: needs the ngspice shared library"]
fn ac_gain_uses_complex_input_and_refuses_zero_reference_without_partial_output() {
    let dir = folder("gain");
    std::fs::write(dir.join("gain.cir"), "gain\nV1 a 0 AC 2 90\nV2 b 0 AC 1\nR1 a b 1k\n.ac dec 10 10 1k\n.end\n").unwrap();
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_kelvin"))
        .args(["sim", "netlist", "gain.cir", "--signal", "V(b) / V(A)"])
        .args(args).current_dir(&dir).env_remove("KELVIN_LEVEL").output().unwrap();
    let full = run(&["--signal", "V(a,b)/V(a)"]);
    let brief = run(&["--brief"]);
    let zero = run(&["--signal", "V(a)/V(b,b)"]);
    let dc = run(&["--analysis", ".op"]);
    std::fs::remove_dir_all(dir).unwrap();
    for measured in [&full, &brief] {
        let text = String::from_utf8_lossy(&measured.stdout);
        assert!(measured.status.success(), "{}", String::from_utf8_lossy(&measured.stderr));
        assert!(text.contains("V(b)/V(a): peak 0.5 V/V (-6.0206 dB)") && text.contains("phase -90 deg"), "{text}");
    }
    let both = String::from_utf8_lossy(&full.stdout);
    assert!(both.contains("V(a,b)/V(a): peak 1.11803 V/V") && both.contains("phase 26.5651 deg"), "{both}");
    assert!(!zero.status.success() && zero.stdout.is_empty() && String::from_utf8_lossy(&zero.stderr).contains("V(b,b) is zero at 10 Hz"));
    assert_eq!(dc.status.code(), Some(3));
    assert!(dc.stdout.is_empty() && String::from_utf8_lossy(&dc.stderr).contains("needs an AC sweep"));
}
