use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use std::{fs, thread};

static ENDED_WITH_ZERO: AtomicUsize = AtomicUsize::new(0);
static ENDED_WITH_OTHER: AtomicUsize = AtomicUsize::new(0);
static STOPPED_AT_LIMIT: AtomicUsize = AtomicUsize::new(0);

pub(crate) const KICAD_REFUSES_EXIT_CODE: i32 = 3;

const KICAD_REFUSES: [&str; 2] = ["issue24543.kicad_sch", "issue24544.kicad_sch"];

pub(crate) fn kicad_refuses(design: &Path) -> bool {
    design.file_name().is_some_and(|name| KICAD_REFUSES.iter().any(|refused| name == *refused))
}

pub(crate) fn child_process_line() -> String {
    format!(
        "child processes: {} ended with exit code 0, {} with another exit code, {} stopped at the time limit",
        ENDED_WITH_ZERO.load(Ordering::Relaxed),
        ENDED_WITH_OTHER.load(Ordering::Relaxed),
        STOPPED_AT_LIMIT.load(Ordering::Relaxed)
    )
}

pub(crate) fn count_child_end(status: Option<std::process::ExitStatus>) {
    let counter = match status {
        Some(status) if status.success() => &ENDED_WITH_ZERO,
        Some(_) => &ENDED_WITH_OTHER,
        None => &STOPPED_AT_LIMIT,
    };
    counter.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn run_child(command: &mut Command, limit: Duration) -> Result<i32, String> {
    let mut child = command.spawn().map_err(|e| {
        ENDED_WITH_OTHER.fetch_add(1, Ordering::Relaxed);
        format!("could not start: {e}")
    })?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                count_child_end(Some(status));
                return Ok(status.code().unwrap_or(-1));
            }
            Ok(None) if started.elapsed() < limit => {
                let elapsed = started.elapsed();
                let pause = if elapsed < Duration::from_secs(1) { 20 } else { 200 };
                thread::sleep(Duration::from_millis(pause).min(limit.saturating_sub(elapsed)));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                count_child_end(None);
                return Err(format!("stopped at the time limit of {} s", limit.as_secs()));
            }
        }
    }
}

pub(crate) fn run_oracle(command: &mut Command, limit: Duration, expected_codes: &[i32]) -> Result<(), String> {
    let code = run_child(command, limit)?;
    if expected_codes.contains(&code) { Ok(()) } else { Err(format!("ended with exit code {code}, the gate expects {expected_codes:?}")) }
}

pub(crate) fn json_output(path: &Path) -> Result<(), String> {
    let text = fs::read_to_string(path).map_err(|e| format!("output {} missing: {e}", path.display()))?;
    serde_json::from_str::<serde_json::Value>(&text).map(|_| ()).map_err(|e| format!("output {} is cut or not JSON: {e}", path.display()))
}

pub(crate) fn non_empty_output(path: &Path) -> Result<(), String> {
    match fs::metadata(path) {
        Ok(meta) if meta.len() > 0 => Ok(()),
        Ok(_) => Err(format!("output {} is empty", path.display())),
        Err(e) => Err(format!("output {} missing: {e}", path.display())),
    }
}

#[cfg(test)]
pub(crate) mod dying {
    use std::process::Command;

    pub(crate) fn exits_with(code: i32) -> Command {
        let text = format!("exit {code}");
        let mut command = if cfg!(windows) { Command::new("cmd") } else { Command::new("sh") };
        command.arg(if cfg!(windows) { "/C" } else { "-c" }).arg(text);
        command
    }

    pub(crate) fn hangs() -> Command {
        if cfg!(windows) {
            let mut command = Command::new("ping");
            command.args(["-n", "30", "127.0.0.1"]);
            command
        } else {
            let mut command = Command::new("sleep");
            command.arg("30");
            command
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::dying::{exits_with, hangs};
    use super::*;

    #[test]
    fn a_drc_or_erc_oracle_run_that_ends_early_gives_no_report_and_a_named_failure() {
        let folder = fakes::scratch("oracle-json");
        let report = folder.join("oracle-report.json");
        let limit = Duration::from_secs(20);
        assert!(run_oracle_json(&mut exits_with(0), limit, &report).unwrap_err().contains("missing"));
        fs::write(&report, "{\"violations\": [").unwrap();
        assert!(run_oracle_json(&mut exits_with(0), limit, &report).unwrap_err().contains("cut"));
        assert!(run_oracle_json(&mut exits_with(1), limit, &report).unwrap_err().contains("exit code 1"));
        assert!(run_oracle_json(&mut hangs(), Duration::from_millis(800), &report).unwrap_err().contains("time limit"));
        fs::write(&report, "{\"violations\": []}").unwrap();
        assert_eq!(run_oracle_json(&mut exits_with(0), limit, &report), Ok(()));
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn an_oracle_run_that_ends_early_is_a_named_failure() {
        let log = std::env::temp_dir().join(format!("kelvin-run-logged-{}.log", std::process::id()));
        let limit = Duration::from_secs(60);
        let short = Duration::from_millis(300);
        assert!(run_logged(&mut exits_with(3), &log, limit).unwrap_err().starts_with("ended with exit code 3"));
        assert!(run_logged(&mut hangs(), &log, short).unwrap_err().contains("stopped at the time limit"));
        assert_eq!(run_logged(&mut exits_with(0), &log, limit), Ok(String::new()));
    }
}

fn marker(output: &Path) -> std::path::PathBuf {
    let mut name = output.file_name().expect("an oracle output has a name").to_os_string();
    name.push(".exit0");
    output.with_file_name(name)
}

fn discard(output: &Path) {
    let _ = fs::remove_file(marker(output));
    let _ = fs::remove_file(output);
}

pub(crate) fn stored(output: &Path) -> bool {
    output.is_file() && marker(output).is_file()
}

pub(crate) fn produce(command: &mut Command, limit: Duration, output: &Path) -> Result<(), String> {
    discard(output);
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    let result = run_oracle(command, limit, &[0]).and_then(|()| non_empty_output(output));
    match result {
        Ok(()) => fs::write(marker(output), "exit code 0\n").map_err(|e| format!("cannot mark {} as complete: {e}", output.display())),
        Err(reason) => {
            discard(output);
            Err(format!("kicad-cli {reason}"))
        }
    }
}

#[cfg(test)]
pub(crate) mod fakes {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    pub(crate) use super::dying::exits_with;

    pub(crate) fn never_ends() -> Command {
        super::dying::hangs()
    }

    #[cfg(windows)]
    pub(crate) fn writes_then_exits_with(path: &Path, code: i32) -> Command {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new("cmd");
        command.raw_arg(format!("/C echo cut>{} & exit {code}", path.display()));
        command
    }

    #[cfg(not(windows))]
    pub(crate) fn writes_then_exits_with(path: &Path, code: i32) -> Command {
        let mut command = Command::new("sh");
        command.arg("-c").arg(format!("echo cut > '{}'; exit {code}", path.display()));
        command
    }

    pub(crate) fn writes_and_ends(path: &Path) -> Command {
        writes_then_exits_with(path, 0)
    }

    pub(crate) fn scratch(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!("kelvin-oracle-run-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("create the scratch directory");
        directory
    }
}

#[cfg(test)]
mod produce_tests {
    use std::time::Duration;

    use super::*;

    const LIMIT: Duration = Duration::from_secs(20);

    #[test]
    fn an_oracle_file_is_stored_only_after_a_run_that_ended_with_exit_code_zero_and_wrote_it() {
        let work = fakes::scratch("produce");
        let output = work.join("kicad.svg");
        let error = produce(&mut fakes::writes_then_exits_with(&output, 3), LIMIT, &output).expect_err("exit code 3 fails");
        assert!(error.contains("ended with exit code 3"), "{error}");
        assert!(!output.exists() && !stored(&output), "the cut output is removed and not marked");
        let error = produce(&mut fakes::never_ends(), Duration::from_millis(300), &output).expect_err("a run that does not end fails");
        assert!(error.contains("stopped at the time limit"), "{error}");
        let error = produce(&mut fakes::exits_with(0), LIMIT, &output).expect_err("exit code 0 without a file fails");
        assert!(error.contains("missing"), "{error}");
        let error = produce(&mut Command::new("kelvin-no-such-program"), LIMIT, &output).expect_err("a missing program fails");
        assert!(error.contains("could not start"), "{error}");
        produce(&mut fakes::writes_and_ends(&output), LIMIT, &output).expect("a complete run succeeds");
        assert!(stored(&output));
        fs::remove_file(marker(&output)).expect("remove the marker");
        assert!(!stored(&output), "a file without the marker of a complete run is not stored");
    }
}

fn has_output_file(directory: &Path) -> bool {
    fs::read_dir(directory).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let path = entry.path();
            if path.is_dir() { has_output_file(&path) } else { !entry.file_name().to_string_lossy().starts_with('.') }
        })
    })
}

pub(crate) fn oracle_stored(directory: &Path, exit_code_is_the_result: bool) -> bool {
    let Ok(done) = fs::read_to_string(directory.join(".done")) else { return false };
    exit_code_is_the_result || ((done.is_empty() || done.lines().next().is_some_and(|line| line.trim() == "0")) && has_output_file(directory))
}

pub(crate) fn recorded_failure(directory: &Path) -> Option<String> {
    let record = fs::read_to_string(directory.join(".failed")).ok()?;
    let reason = record.lines().next().unwrap_or("no reason recorded");
    Some(format!("a run ended early before ({reason}); delete {} to run it again", directory.join(".failed").display()))
}

pub(crate) fn store_run(command: &mut Command, limit: Duration, directory: &Path, exit_code_is_the_result: bool) -> Result<(), String> {
    let _ = fs::remove_dir_all(directory);
    fs::create_dir_all(directory).map_err(|e| format!("cannot create {}: {e}", directory.display()))?;
    let (stdout_path, stderr_path) = (directory.with_extension("stdout"), directory.with_extension("stderr"));
    let capture = |path: &Path| fs::File::create(path).map_err(|e| format!("cannot create {}: {e}", path.display()));
    command.stdin(std::process::Stdio::null()).stdout(capture(&stdout_path)?).stderr(capture(&stderr_path)?);
    let result = run_child(command, limit);
    let stdout = fs::read_to_string(&stdout_path).unwrap_or_default();
    let stderr = fs::read_to_string(&stderr_path).unwrap_or_default();
    let _ = fs::remove_file(&stdout_path);
    let _ = fs::remove_file(&stderr_path);
    let code_text = result.as_ref().map_or_else(Clone::clone, std::string::ToString::to_string);
    let record = format!("{code_text}\n--- stdout\n{stdout}--- stderr\n{stderr}");
    let failure = match result {
        Err(reason) => Some(reason),
        Ok(code) if !exit_code_is_the_result && code != 0 => Some(format!("ended with exit code {code}")),
        Ok(_) if !exit_code_is_the_result && !has_output_file(directory) => Some("ended with exit code 0 and wrote no file".to_string()),
        Ok(_) => None,
    };
    let (marker, outcome, record) = match failure {
        None => (".done", Ok(()), record),
        Some(reason) => {
            let failed_record = format!("{reason}\n{}", record.split_once('\n').map_or("", |(_, rest)| rest));
            (".failed", Err(reason), failed_record)
        }
    };
    fs::write(directory.join(marker), record).map_err(|e| format!("cannot write {marker} in {}: {e}", directory.display()))?;
    outcome
}

#[cfg(test)]
mod store_tests {
    use std::time::Duration;

    use super::*;

    const LIMIT: Duration = Duration::from_secs(20);

    #[test]
    fn an_oracle_directory_is_stored_only_when_the_run_ended_with_exit_code_zero_and_wrote_a_file() {
        let work = fakes::scratch("store");
        let out = work.join("run");
        let written = out.join("kicad.svg");
        let error = store_run(&mut fakes::writes_then_exits_with(&written, 3), LIMIT, &out, false).expect_err("exit code 3 fails");
        assert!(error.contains("exit code 3"), "{error}");
        assert!(!oracle_stored(&out, false) && !oracle_stored(&out, true) && out.join(".failed").is_file(), "the failed run has no .done");
        assert!(recorded_failure(&out).is_some_and(|text| text.contains("exit code 3")), "the failure is recorded");
        let error = store_run(&mut fakes::never_ends(), Duration::from_millis(300), &out, false).expect_err("a run that does not end fails");
        assert!(error.contains("time limit"), "{error}");
        assert!(!oracle_stored(&out, true));
        let error = store_run(&mut fakes::exits_with(0), LIMIT, &out, false).expect_err("exit code 0 without a file fails");
        assert!(error.contains("no file"), "{error}");
        assert!(!oracle_stored(&out, false));
        store_run(&mut fakes::writes_and_ends(&written), LIMIT, &out, false).expect("a complete run is stored");
        assert!(oracle_stored(&out, false));
        store_run(&mut fakes::exits_with(3), LIMIT, &out, true).expect("a refusal case stores its exit code");
        assert!(oracle_stored(&out, true) && !oracle_stored(&out, false), "exit code 3 counts as the result of a refusal case only");
        let _ = fs::remove_dir_all(&work);
    }
}

pub(crate) fn count_child_code(code: Option<i32>) {
    let counter = match code {
        Some(0) => &ENDED_WITH_ZERO,
        Some(_) => &ENDED_WITH_OTHER,
        None => &STOPPED_AT_LIMIT,
    };
    counter.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn oracle_for(label: &str, directory: &Path, command: &mut Command, limit: Duration, exit_code_is_the_result: bool) -> Result<std::path::PathBuf, String> {
    if oracle_stored(directory, exit_code_is_the_result) {
        return Ok(directory.to_path_buf());
    }
    if let Some(reason) = recorded_failure(directory) {
        return Err(format!("{label}: {reason}"));
    }
    let started = std::time::Instant::now();
    let result = store_run(command, limit, directory, exit_code_is_the_result);
    println!("oracle {label}: {}, {:.1} s", result.as_ref().map_or_else(Clone::clone, |()| "stored".to_string()), started.elapsed().as_secs_f64());
    result.map(|()| directory.to_path_buf()).map_err(|reason| format!("{label}: {reason}"))
}

pub(crate) const KICAD_BOARD_LOAD_CRASH_EXIT_CODE: i32 = 0xC000_0005_u32 as i32;

pub(crate) const KICAD_FOOTPRINT_UPGRADE_REFUSES_EXIT_CODE: i32 = 2;

const KNOWN_FAILURES: &str = include_str!("known_oracle_failures.txt");

pub(crate) fn run_logged(command: &mut Command, log: &Path, limit: Duration) -> Result<String, String> {
    let file = fs::File::create(log).map_err(|e| format!("could not make the log {}: {e}", log.display()))?;
    let copy = file.try_clone().map_err(|e| format!("could not share the log {}: {e}", log.display()))?;
    command.stdin(Stdio::null()).stdout(file).stderr(copy);
    let ended = run_child(command, limit);
    let text = fs::read(log).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
    let _ = fs::remove_file(log);
    match ended? {
        0 => Ok(text),
        code => Err(format!("ended with exit code {code}: {}", text.trim())),
    }
}

pub(crate) fn is_known_failure(gate: &str, file: &str) -> bool {
    KNOWN_FAILURES.lines().any(|line| line.strip_prefix(gate).and_then(|rest| rest.strip_prefix(' ')) == Some(file))
}

pub(crate) fn run_oracle_writing(command: &mut Command, limit: Duration, output: &Path) -> Result<(), String> {
    run_oracle(command, limit, &[0])?;
    non_empty_output(output)
}

pub(crate) fn run_oracle_json(command: &mut Command, limit: Duration, output: &Path) -> Result<(), String> {
    run_oracle(command, limit, &[0])?;
    json_output(output)
}
