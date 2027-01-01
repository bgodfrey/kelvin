use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use super::agents::{self, Agent, Like};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    SignedIn,
    SignedOut,
    Unknown,
    Unsupported,
}

fn root(config: &Path, like: Like) -> PathBuf {
    config.with_file_name("profiles").join(like.program())
}

fn valid(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.trim() == name && name.chars().all(|c| c.is_alphanumeric() || " -_".contains(c))
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit())
}

pub fn profile_id(agent: &Agent) -> Option<&str> {
    if agent.configured {
        return None;
    }
    let dir = Path::new(&agent.profile_env().first()?.1);
    let root = if agent.like == Like::OpenCode { dir.parent()? } else { dir };
    root.file_name()?.to_str().filter(|id| valid_id(id))
}

fn profile(mut agent: Agent, name: &str, path: &Path) -> io::Result<Agent> {
    let dir = path.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    agent.name = format!("{} · {name}", agent.like.shown());
    agent.env = match agent.like {
        Like::Claude => vec![("CLAUDE_CONFIG_DIR".into(), dir.into())],
        Like::Codex => vec![("CODEX_HOME".into(), dir.into())],
        Like::OpenCode => ["config", "data", "cache", "state"]
            .map(|part| (format!("XDG_{}_HOME", part.to_ascii_uppercase()), path.join(part).display().to_string()))
            .to_vec(),
        Like::Droid | Like::Acp => return Err(io::ErrorKind::Unsupported.into()),
    };
    Ok(agent)
}

fn check_dir(path: &Path) -> io::Result<()> {
    if !path.is_absolute() || !fs::symlink_metadata(path)?.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}

pub fn list(config: &Path, dirs: &[PathBuf]) -> io::Result<Vec<Agent>> {
    let mut found = agents::detect(dirs);
    let mut named = Vec::new();
    for agent in &found {
        if matches!(agent.like, Like::Droid | Like::Acp) {
            continue;
        }
        let dir = root(config, agent.like);
        let parent = dir.parent().unwrap();
        if !parent.try_exists()? {
            continue;
        }
        check_dir(parent)?;
        if !dir.try_exists()? {
            continue;
        }
        check_dir(&dir)?;
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let Ok(filename) = entry.file_name().into_string() else { continue };
            if let Some(name) = filename.strip_prefix("account-")
                && valid(name)
                && entry.file_type()?.is_dir()
            {
                let mut path = None;
                for child in fs::read_dir(entry.path())? {
                    let child = child?;
                    if child.file_name().to_str().is_some_and(valid_id) {
                        check_dir(&child.path())?;
                        if path.replace(child.path()).is_some() {
                            return Err(io::ErrorKind::InvalidData.into());
                        }
                    }
                }
                if let Some(path) = path {
                    named.push(profile(agent.clone(), name, &path)?);
                }
            }
        }
    }
    named.sort_by(|a, b| a.name.cmp(&b.name));
    found.extend(named);
    Ok(found)
}

pub fn add(config: &Path, dirs: &[PathBuf], like: Like, name: &str) -> io::Result<Agent> {
    if !valid(name) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let agent = agents::detect(dirs)
        .into_iter()
        .find(|agent| agent.like == like)
        .ok_or(io::ErrorKind::NotFound)?;
    let dir = root(config, like);
    let path = dir.join(format!("account-{name}"));
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    let private = path.join(format!("{:032x}", u128::from_le_bytes(bytes)));
    let profile = profile(agent, name, &private)?;
    let parent = dir.parent().unwrap();
    fs::create_dir_all(parent)?;
    check_dir(parent)?;
    fs::create_dir_all(&dir)?;
    check_dir(&dir)?;
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&path)?;
    if let Err(error) = builder.create(private) {
        fs::remove_dir(path)?;
        return Err(error);
    }
    Ok(profile)
}

fn quote(value: &str) -> String {
    let escape = if cfg!(windows) { "''" } else { "'\\''" };
    format!("'{}'", value.replace('\'', escape))
}

pub fn sign_in(agent: &Agent) -> Option<String> {
    if agent.configured {
        return None;
    }
    let args = match agent.like {
        Like::Claude | Like::OpenCode => " auth login",
        Like::Codex => " login",
        Like::Droid => "",
        Like::Acp if agent.lists_models() => " login",
        Like::Acp => return None,
    };
    let program = quote(agent.program.to_str()?);
    let mut allowed = agents::PASSED_ENV.to_vec();
    if agent.profile_env().is_empty() {
        allowed.extend_from_slice(agent.like.own_variables());
    }
    let mut command = String::new();
    if cfg!(windows) {
        let keys = allowed.iter().map(|key| quote(key)).collect::<Vec<_>>().join(",");
        let mut body = format!("Get-ChildItem Env: | Where-Object {{ $_.Name -notin @({keys}) -and $_.Name -notlike 'LC_*' }} | Remove-Item; ");
        for (key, value) in agent.profile_env() {
            body.push_str(&format!("$env:{key}={}; ", quote(value)));
        }
        command.push_str("powershell.exe -NoProfile -Command ");
        command.push_str(&quote(&format!("{body}& {program}{args}")));
    } else {
        command.push_str("/usr/bin/env -i ");
        for key in allowed {
            command.push_str(&format!(r#"${{{key}+"{key}=${key}"}} "#));
        }
        for (key, value) in agent.profile_env() {
            command.push_str(&format!("{key}={} ", quote(value)));
        }
        command.push_str(&program);
        command.push_str(args);
    }
    Some(command)
}

pub fn status(agent: &Agent) -> Status {
    if agent.configured {
        return Status::Unsupported;
    }
    let args = match agent.like {
        Like::Claude => ["auth", "status"],
        Like::Codex => ["login", "status"],
        Like::Droid | Like::OpenCode | Like::Acp => return Status::Unsupported,
    };
    let claude = agent.like == Like::Claude;
    let env = agent.environment(std::env::vars_os().filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))).collect());
    let mut cmd = super::run::command(&agent.program, &args, &env);
    cmd
        .stdout(if claude { Stdio::piped() } else { Stdio::null() })
        .stderr(if claude { Stdio::null() } else { Stdio::piped() });
    if let Some(dir) = agent.profile_env().first().and_then(|(_, value)| Path::new(value).parent()) {
        cmd.current_dir(dir);
    } else if let Some(dir) = std::env::home_dir() {
        cmd.current_dir(dir);
    } else {
        return Status::Unknown;
    }
    let Ok(mut child) = cmd.spawn() else { return Status::Unknown };
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut stream: Box<dyn Read + Send> = if claude {
        Box::new(child.stdout.take().unwrap())
    } else {
        Box::new(child.stderr.take().unwrap())
    };
    let (send, recv) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        #[derive(serde::Deserialize)]
        struct Auth {
            #[serde(rename = "loggedIn")]
            logged_in: bool,
        }
        let mut bytes = Vec::new();
        let evidence = match stream.by_ref().take(8193).read_to_end(&mut bytes) {
            Ok(0..=8192) if claude => serde_json::from_slice::<Auth>(&bytes).ok().map(|auth| auth.logged_in),
            Ok(0..=8192) if bytes.trim_ascii().eq_ignore_ascii_case(b"Not logged in") => Some(false),
            _ => None,
        };
        let _ = send.send(evidence);
    });
    loop {
        match child.try_wait() {
            Ok(Some(exit)) if !claude && exit.success() => return Status::SignedIn,
            Ok(Some(exit)) => {
                let evidence = recv.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok().flatten();
                return match (exit.code(), evidence) {
                    (Some(0), Some(true)) => Status::SignedIn,
                    (Some(1), Some(false)) => Status::SignedOut,
                    _ => Status::Unknown,
                };
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Status::Unknown;
            }
        }
    }
}

pub fn limited(failure: &str) -> bool {
    let lower = failure.to_ascii_lowercase();
    [
        "rate limit",
        "rate_limit",
        "usage limit",
        "usage_limit",
        "quota exceeded",
        "insufficient_quota",
        "too many requests",
        "http 429",
        "status 429",
        "hit your limit",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase))
}
