use std::fs::File;
use std::io::{self, Write};
use std::path::PathBuf;

use serde_json::{Value, json};

use super::agents::{Agent, Ask, Launch, Like, user_line};
use super::run::{Process, Waker};

pub(super) struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = kelvin_engine::fs_retry::remove_dir_all(&self.0);
    }
}

pub(super) fn claude_line(prompt: &str, images: &[&[u8]]) -> String {
    if images.is_empty() { return user_line(prompt); }
    let mut content: Vec<Value> = images.iter().map(|png| json!({
        "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": crate::ax::base64(png) }
    })).collect();
    if !prompt.is_empty() { content.push(json!({ "type": "text", "text": prompt })); }
    format!("{}\n", json!({ "type": "user", "message": { "role": "user", "content": content } }))
}

fn attach(launch: &mut Launch, like: Like, prompt: &str, images: &[&[u8]]) -> io::Result<Option<Folder>> {
    if images.is_empty() { return Ok(None); }
    let flag = match like {
        Like::Claude => {
            launch.stdin = claude_line(prompt, images);
            return Ok(None);
        }
        Like::Acp => {
            let opening = launch.acp.as_mut().ok_or(io::ErrorKind::InvalidInput)?;
            opening.images = images.iter().map(|png| crate::ax::base64(png)).collect();
            return Ok(None);
        }
        Like::Droid => return Err(io::Error::new(io::ErrorKind::Unsupported, "Droid's text input cannot take images")),
        Like::Codex => "--image",
        Like::OpenCode => "--file",
    };
    let dir = std::env::temp_dir().join(format!("kelvin-images-{}", kelvin_engine::kiid::Kiid::random()));
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700).create(&dir)?;
    #[cfg(not(unix))]
    std::fs::create_dir(&dir)?;
    let folder = Folder(dir);
    let mut args = Vec::new();
    for (i, png) in images.iter().enumerate() {
        let path = folder.0.join(format!("image-{}.png", i + 1));
        File::create_new(&path)?.write_all(png)?;
        args.push(flag.to_owned());
        args.push(path.to_str().ok_or(io::ErrorKind::InvalidInput)?.to_owned());
    }
    if like == Like::Codex {
        let stdin = launch.args.pop().ok_or(io::ErrorKind::InvalidInput)?;
        let prompt = if launch.stdin.is_empty() { String::new() } else { stdin };
        args.extend(["--".to_owned(), prompt]);
    }
    launch.args.extend(args);
    Ok(Some(folder))
}

impl Process {
    pub fn start_editor(agent: &Agent, ask: &Ask<'_>, vars: Vec<(String, String)>, images: &[&[u8]], waker: Option<Waker>) -> io::Result<Self> {
        Self::start_with_images(agent.launch(ask, vars), agent.like, ask.prompt, ask.work, images, waker)
    }

    pub(crate) fn start_with_images(mut launch: Launch, like: Like, prompt: &str, work: &std::path::Path, images: &[&[u8]], waker: Option<Waker>) -> io::Result<Self> {
        let folder = attach(&mut launch, like, prompt, images)?;
        let mut process = Self::start(launch, work, waker)?;
        process.images = folder;
        Ok(process)
    }
}

#[cfg(test)]
pub(super) fn check_image_launches(choice: &super::models::Choice) {
    use super::agents::Target;
    use std::path::Path;

    for like in [Like::Codex, Like::OpenCode] {
        for (session, prompt) in [(None, "inspect"), (Some("abc"), "inspect"), (Some("abc"), "")] {
            let agent = Agent { name: "Test".into(), like, program: "test".into(), args: Vec::new(), env: Vec::new(), configured: true };
            let ask = Ask { choice, prompt, session, kelvin: Path::new("/kelvin"), target: Target::Editor { port: 1, token: "secret" }, run: "test", work: Path::new("/work"), search: false };
            let mut launch = agent.launch(&ask, Vec::new());
            let mut plain = launch.args.clone();
            if like == Like::Codex { assert_eq!(plain.pop().as_deref(), Some("-")); }
            let folder = attach(&mut launch, like, ask.prompt, &[b"one", b"two"]).unwrap().unwrap();
            assert!(launch.args.starts_with(&plain));
            let flag = if like == Like::Codex { "--image" } else { "--file" };
            let files: Vec<_> = launch.args.windows(2).filter(|pair| pair[0] == flag).map(|pair| Path::new(&pair[1])).collect();
            assert_eq!(files.len(), 2);
            assert_eq!(std::fs::read(files[0]).unwrap(), b"one");
            assert_eq!(std::fs::read(files[1]).unwrap(), b"two");
            if like == Like::Codex {
                assert_eq!(launch.args.last().unwrap(), if prompt.is_empty() { "" } else { "-" });
                if session.is_some() { assert!(launch.args.windows(3).any(|args| args == ["resume", "abc", "--image"])); }
            }
            assert!(launch.stdin.ends_with(ask.prompt));
            drop(folder);
            assert!(files.iter().all(|path| !path.exists()));
        }
    }
}
