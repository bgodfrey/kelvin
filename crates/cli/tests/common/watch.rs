use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

pub const WORKER_IS_GONE_WITHIN: Duration = Duration::from_secs(10);

pub struct WorkerWatch(pub Receiver<Instant>);

fn watcher() -> Command {
    let own = std::process::id();
    if cfg!(windows) {
        let script = format!(
            "$ErrorActionPreference='Stop'; $until = (Get-Date).AddSeconds(60); do {{ if ((Get-Date) -gt $until) {{ throw 'no worker' }}; $w = @(Get-CimInstance Win32_Process -Filter \"ParentProcessId={own} AND Name='kelvin.exe'\") }} until ($w.Count); if ($w.Count -ne 1) {{ throw 'more than one worker' }}; $p = [Diagnostics.Process]::GetProcessById($w[0].ProcessId); $null = $p.Handle; 'held'; $p.WaitForExit(); 'ended'"
        );
        let mut command = Command::new("powershell.exe");
        command.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
        command
    } else {
        let script = format!("n=0; until w=$(pgrep -P {own} -f [s]im-worker); do n=$((n+1)); [ $n -gt 1200 ] && exit 1; sleep 0.05; done; [ $(echo \"$w\" | wc -l) -eq 1 ] || exit 1; echo held; while [ -n \"$(ps -o pid= -p $w)\" ]; do sleep 0.02; done; echo ended");
        let mut command = Command::new("/bin/sh");
        command.args(["-c", &script]);
        command
    }
}

impl WorkerWatch {
    pub fn of_the_running_worker() -> WorkerWatch {
        let mut child = watcher().stdin(Stdio::null()).stdout(Stdio::piped()).spawn().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        assert_eq!(lines.next().and_then(Result::ok).as_deref(), Some("held"), "one worker runs");
        let (say, ended) = channel();
        std::thread::spawn(move || {
            if lines.next().and_then(Result::ok).as_deref() == Some("ended") {
                let _ = say.send(Instant::now());
            }
            drop(child.wait());
        });
        WorkerWatch(ended)
    }

    pub fn ended_since(&self, asked: Instant) -> Duration {
        let ended = self.0.recv_timeout(WORKER_IS_GONE_WITHIN).expect("the worker process is gone");
        ended.saturating_duration_since(asked)
    }
}
