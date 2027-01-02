// Port of KiCad 10.0.8 kicad/tools/kicad_manager_control.cpp (NewFromRepository) and common/dialogs/git/dialog_git_repository.cpp.

use crate::shell::explain::{ErrorKind, Explained, explain, details};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use kelvin_engine::core::vcs_call;
use kelvin_engine::vcs::{ConnType, address_conn_type, has_key_password, is_private_key_encrypted, remote_user, repository_name};
use rune::{El, ScrollSpec, TextEdit, col, row, spacer, text, text_input};
use rune_kit::{Checkbox, SegmentedControl};
use serde_json::{Value, json};

use super::new::{button, field, well};
use super::{Pane, suggest_folder};
use crate::shell::chrome::{Cut, face};
use crate::shell::State;
use crate::theme::{Colors, kit, text as ty};
use crate::shell::feedback::Kind;

const CONNECTIONS: [&str; 3] = ["HTTPS", "SSH", "Local"];
const KINDS: [&str; 3] = ["https", "ssh", "local"];
pub(crate) const PASSWORD_HINT: &str = "Saved in the system credential store if the clone works";

struct Job {
    target: PathBuf,
    done: Receiver<Result<Value, String>>,
}

pub struct Form {
    pub url: TextEdit,
    pub user: TextEdit,
    pub kind: Option<usize>,
    pub password: TextEdit,
    pub key: TextEdit,
    pub key_password: TextEdit,
    pub name: TextEdit,
    pub name_typed: bool,
    pub key_readable: bool,
    pub key_encrypted: bool,
    pub error: Option<String>,
    details: Option<String>,
    job: Option<Job>,
}

impl Default for Form {
    fn default() -> Form {
        Form {
            url: TextEdit::new(""),
            user: TextEdit::new(""),
            kind: None,
            password: TextEdit::new(""),
            key: TextEdit::new(""),
            key_password: TextEdit::new(""),
            name: TextEdit::new(""),
            name_typed: false,
            key_readable: false,
            key_encrypted: false,
            error: None,
            details: None,
            job: None,
        }
    }
}

impl Form {
    fn failed(&mut self, issue: Explained) {
        self.error = Some(issue.cause);
        self.details = Some(issue.details);
    }

    pub fn connection(&self) -> usize {
        self.kind.unwrap_or_else(|| match address_conn_type(self.url.text.trim()) {
            ConnType::Https => 0,
            ConnType::Ssh => 1,
            ConnType::Local => 2,
        })
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn check_key(&mut self) {
        let text = std::fs::read_to_string(self.key.text.trim()).ok();
        self.key_readable = text.as_ref().is_some_and(|text| text.contains("PRIVATE KEY"));
        self.key_encrypted = text.as_deref().is_some_and(is_private_key_encrypted);
    }

    fn follow_address(&mut self) {
        if !self.name_typed {
            self.name = TextEdit::new(repository_name(self.url.text.trim()));
        }
    }

    pub fn block(&self, folder: &str, new_folder: bool) -> Option<&'static str> {
        let address = self.url.text.trim();
        let kind = self.connection();
        let key = self.key.text.trim();
        if address.is_empty() {
            Some("Enter the address of the repository")
        } else if kind == 0 && !self.password.text.is_empty() && self.user.text.trim().is_empty() && remote_user(address).is_empty() {
            Some("Enter the user name that the password belongs to")
        } else if kind == 1 && !key.is_empty() && !self.key_readable {
            Some("The key file cannot be read")
        } else if kind == 1 && self.key_encrypted && self.key_password.text.is_empty() && !has_key_password(key) {
            Some("The key is encrypted: enter its password")
        } else if new_folder && self.name.text.trim().is_empty() {
            Some("Enter a name for the project folder")
        } else if folder.trim().is_empty() {
            Some("Choose the folder to clone into")
        } else {
            None
        }
    }
}

pub fn show(s: &mut State) {
    suggest_folder(s);
    s.manager.cloning.error = None;
    s.manager.shown = true;
    s.manager.pane = Pane::Clone;
}

fn target(s: &State) -> PathBuf {
    let folder = Path::new(s.manager.folder.text.trim());
    if s.manager.new_folder { folder.join(s.manager.cloning.name.text.trim()) } else { folder.to_path_buf() }
}

fn arguments(form: &Form, target: &Path) -> Value {
    let kind = form.connection();
    let mut args = json!({ "url": form.url.text.trim(), "path": target, "type": KINDS[kind] });
    let user = form.user.text.trim();
    if kind != 2 && !user.is_empty() {
        args["username"] = user.into();
    }
    if kind == 0 && !form.password.text.is_empty() {
        args["password"] = form.password.text.clone().into();
    }
    if kind == 1 && !form.key.text.trim().is_empty() {
        args["ssh_key"] = form.key.text.trim().into();
        if !form.key_password.text.is_empty() {
            args["ssh_key_password"] = form.key_password.text.clone().into();
        }
    }
    args
}

pub fn start(s: &mut State) {
    s.manager.cloning.details = None;
    if s.manager.cloning.busy() {
        return;
    }
    if let Some(reason) = s.manager.cloning.block(&s.manager.folder.text, s.manager.new_folder) {
        s.manager.cloning.error = Some(reason.to_owned());
        return;
    }
    if kelvin_engine::flatpak::kept_private(Path::new(s.manager.folder.text.trim())) {
        s.manager.cloning.error = Some("Choose the folder with Browse. Flatpak would keep this one in Kelvin's private data.".to_owned());
        return;
    }
    let target = target(s);
    if target.read_dir().is_ok_and(|mut entries| entries.next().is_some()) {
        s.manager.cloning.error = Some("The selected folder is not empty. Choose an empty folder.".to_owned());
        return;
    }
    if let Err(error) = std::fs::create_dir_all(&target) {
        s.manager.cloning.failed(explain(ErrorKind::CannotWrite, &error.to_string(), Some(&target)));
        return;
    }
    let args = arguments(&s.manager.cloning, &target);
    let (send, done) = channel();
    let folder = target.to_string_lossy().into_owned();
    s.manager.cloning.error = None;
    s.manager.cloning.job = Some(Job { target, done });
    let monitor = s.background_jobs.clone();
    let background = monitor.create("Cloning repository");
    background.report(&folder);
    let work = move || {
        let result = vcs_call(None, "vcs.clone", &args).map_err(|error| error.to_string());
        monitor.remove(&background);
        let _ = send.send(result);
    };
    if rune::is_headless() || cfg!(test) {
        work();
        take(s);
        return;
    }
    let waker = s.waker.clone();
    std::thread::Builder::new()
        .name("kelvin-clone".into())
        .spawn(move || {
            work();
            if let Some(waker) = waker {
                waker();
            }
        })
        .expect("the clone thread starts");
}

pub fn take(s: &mut State) -> bool {
    let Some(job) = &s.manager.cloning.job else { return false };
    let result = match job.done.try_recv() {
        Ok(result) => result,
        Err(TryRecvError::Empty) => return false,
        Err(TryRecvError::Disconnected) => Err("The clone thread stopped.".to_owned()),
    };
    let target = job.target.clone();
    s.manager.cloning.job = None;
    match result {
        Err(error) => s.manager.cloning.failed(explain(ErrorKind::Network, &error, None)),
        Ok(value) => {
            let first = value["projects"].as_array().and_then(|projects| projects.first()).and_then(Value::as_str).map(str::to_owned);
            match first {
                None => s.manager.cloning.error = Some("No project files were found in the repository.".to_owned()),
                Some(project) => {
                    let name = value["name"].as_str().unwrap_or_default();
                    s.manager.cloning = Box::default();
                    super::open(s, &target.join(project), false);
                    s.say(Kind::Info, "Clone Project from Git Repository", format!("Cloned {name}."));
                }
            }
        }
    }
    true
}

fn input(edit: &TextEdit, key: &str, label: &str, placeholder: &str, c: &Colors) -> El {
    text_input(edit, ty::BODY).color(c.ink).key(key).label(label).single_line().grow(1.0).shrink().min_w(0.0).placeholder(placeholder, c.ink_muted).caret(c.accent, c.text_selection)
}

fn sign_in(s: &State, c: &Colors) -> El {
    let f = &s.manager.cloning;
    let user = field(
        "User name",
        well(c).child(input(&f.user, "clone-user", "User name", if f.connection() == 1 { "git" } else { "Needed for a password or token" }, c).on_edit(|s: &mut State| &mut s.manager.cloning.user)),
        c,
    );
    match f.connection() {
        0 => col().gap(16.0).child(user).child(col().gap(4.0).child(field(
            "Password or token",
            well(c).child(input(&f.password, "clone-password", "Password or token", "Leave empty if the repository is public", c).secure().on_edit(|s: &mut State| &mut s.manager.cloning.password)),
            c,
        )).child(text(PASSWORD_HINT).font(ty::LABEL).color(c.ink_muted))),
        1 => {
            let key = input(&f.key, "clone-key", "Private key file", "No key: use the SSH agent", c)
                .on_edit(|s: &mut State| &mut s.manager.cloning.key)
                .on_input_change(|s: &mut State, _| s.manager.cloning.check_key());
            let browse = button("clone-key-browse", "Browse\u{2026}", false, &s.theme.kit).on_press_tx(|_: &mut State, tx| pick_key(tx));
            let missing = (!f.key.text.trim().is_empty() && !f.key_readable).then(|| text("This file is missing or is not a private key.").font(ty::LABEL).color(c.error).wrap());
            let key_password = f.key_encrypted.then(|| {
                col().gap(4.0).child(field(
                    "Key password",
                    well(c).child(input(&f.key_password, "clone-key-password", "Key password", "Enter the key password", c).secure().on_edit(|s: &mut State| &mut s.manager.cloning.key_password)),
                    c,
                )).child(text(PASSWORD_HINT).font(ty::LABEL).color(c.ink_muted))
            });
            col().gap(16.0)
                .child(user)
                .child(field("Private key file", row().gap(8.0).child(well(c).grow(1.0).shrink().min_w(0.0).child(key)).child(browse), c))
                .children(missing)
                .children(key_password)
        }
        _ => col().child(text("A folder path needs no sign-in.").font(ty::LABEL).color(c.ink_muted)),
    }
}

fn pick_key(tx: &mut rune::Tx) {
    let options = rune::FileDialogOptions { title: "Choose the SSH private key".into(), ..rune::FileDialogOptions::default() };
    tx.open_file(options, |s: &mut State, result, _| {
        if let Ok(Some(path)) = result {
            s.manager.cloning.key = TextEdit::new(path.to_string_lossy().replace('\\', "/"));
            s.manager.cloning.check_key();
        }
    });
}

pub fn pane(s: &State, height: f32) -> El {
    let c = &s.theme.c;
    let f = &s.manager.cloning;
    let k = kit(c);
    let address = input(&f.url, "clone-url", "Repository address", "https://, ssh:// or a folder path", c)
        .autofocus()
        .on_edit(|s: &mut State| &mut s.manager.cloning.url)
        .on_input_change(|s: &mut State, _| {
            s.manager.cloning.error = None;
            s.manager.cloning.follow_address();
            if s.manager.cloning.kind.is_none() {
                s.manager.cloning.check_key();
            }
        })
        .on_input_key(|s: &mut State, ev, _| {
            let enter = ev.key == rune::Key::Enter;
            if enter {
                start(s);
            }
            enter
        });
    let connection = SegmentedControl::new(&CONNECTIONS, Some(f.connection()))
        .label("Connection")
        .width(None)
        .on_pick(|s: &mut State, i, _| {
            s.manager.cloning.kind = Some(i);
            s.manager.cloning.error = None;
            s.manager.cloning.check_key();
        })
        .build(&k)
        .key("clone-kind");
    let name = input(&f.name, "clone-name", "Project folder name", "my-board", c).on_edit(|s: &mut State| &mut s.manager.cloning.name).on_input_change(|s: &mut State, _| {
        s.manager.cloning.name_typed = true;
        s.manager.cloning.error = None;
    });
    let folder = input(&s.manager.folder, "clone-folder", "Folder", "", c).on_edit(|s: &mut State| &mut s.manager.folder);
    let browse = button("clone-browse-folder", "Browse\u{2026}", false, &s.theme.kit).on_press(|s: &mut State| super::ask_folder(s));
    let shown = if s.manager.new_folder { target(s) } else { PathBuf::from(s.manager.folder.text.trim()) };
    let location = Cut::Middle.text(if f.name.text.trim().is_empty() && s.manager.new_folder { "Enter the address of the repository.".to_owned() } else { shown.display().to_string() }).font(ty::MICRO).color(c.ink_muted);
    let error = f.error.clone().map(|e| row().gap(crate::theme::space::ROW_PAD).child(text(e).font(ty::LABEL).color(c.error).shrink().wrap()).children(f.details.as_deref().map(|raw| details(raw, c))));
    let label = if f.busy() { "Cloning\u{2026}" } else { "Clone" };
    let go = button("clone-start", label, true, &s.theme.kit).on_press(|s: &mut State| start(s));
    let form = col()
        .key("clone-form")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .padding(20.0)
        .gap(16.0)
        .child(text("Clone Project from Git Repository").font(ty::BODY_STRONG).color(c.ink))
        .child(text("Kelvin clones the repository into a new folder and opens the first project that it finds.").font(ty::LABEL).color(c.ink_muted).wrap())
        .child(field("Repository address", well(c).child(address), c))
        .children((!f.url.text.trim().is_empty()).then(|| field("Connection", connection, c)))
        .children((!f.url.text.trim().is_empty()).then(|| sign_in(s, c)))
        .child(field("Project folder name", well(c).child(name), c))
        .child(field("Folder", row().gap(8.0).child(well(c).grow(1.0).shrink().min_w(0.0).child(folder)).child(browse), c))
        .child(Checkbox::new(s.manager.new_folder).label("Create a new folder for the project").on_toggle(|s: &mut State| s.manager.new_folder = !s.manager.new_folder).build(&s.theme.kit).key("new-folder"));
    let footer = col().key("clone-footer").px(20.0).pt(12.0).pb(12.0).gap(8.0).border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .children(error)
        .child(row().gap(12.0).items_center().child(location.shrink().min_w(0.0)).child(spacer()).child(go));
    face(col(), "pane-clone").key("pane-clone").h(height).child(col().key("clone-scroll").grow(1.0).shrink().child(form).scroll(ScrollSpec { stick_bottom: false }).scroll_edge_fade(24.0)).child(footer)
}

pub fn scene(s: &mut State, name: &str) {
    show(s);
    let f = &mut s.manager.cloning;
    let address = match name {
        "clone-ssh" => "ssh://git@git.example.com/studio/pic-programmer.git",
        "clone-local" => "/projects/pic-programmer-remote",
        "clone-error" => "/projects/no-such-repository",
        _ => "https://git.example.com/studio/pic-programmer.git",
    };
    f.url = TextEdit::new(address);
    f.follow_address();
    if name == "clone-error" {
        f.failed(explain(ErrorKind::Network, "fatal: repository '/projects/no-such-repository' does not exist", None));
    }
}
