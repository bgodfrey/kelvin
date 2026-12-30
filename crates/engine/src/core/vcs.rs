use crate::core::FileArg;
use crate::core::{Effect, ReadScope};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::import::common::wx_log::WxLog;
use crate::vcs::three_way::{Clash, Side, Take, Version};
use crate::vcs::{self, InitResult, LocalHistory, Repo, VcsError};

use super::args::{ArgDef, ArgKind, Args};
use super::compare;
use super::queries::QueryDef;
use super::{CommandError, Engine, refused};

pub struct VcsCommandDef {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub args: &'static [ArgDef],
    pub run: fn(Option<&VcsProject>, &Args) -> Result<Value, CommandError>,
}

#[derive(Clone, Debug)]
pub struct VcsProject {
    pub dir: PathBuf,
    pub name: String,
    pub view_only: bool,
}

impl VcsProject {
    pub fn of(engine: &Engine) -> VcsProject {
        VcsProject { dir: engine.design().dir.clone(), name: engine.project.as_ref().map_or_else(String::new, |project| project.name.clone()), view_only: engine.view_only() }
    }
}

const PATHS: ArgDef = ArgDef::new("paths", ArgKind::Texts, "Paths from the root of the repository, with `/` as the separator.");
const COMMIT_PATHS: ArgDef = ArgDef::new("paths", ArgKind::Texts, "Files to stage first, from the root of the repository, such as [\"demo/demo.kicad_pcb\"]. Left out or [], the index is committed as it is.");
const AMEND_PATHS: ArgDef = ArgDef::new("paths", ArgKind::Texts, "Files from the root of the repository; the new commit is the parent's files plus these. Left out or [], the commit keeps its files and staged changes leave the index; files on disk stay.");
const REVERT_PATHS: ArgDef = ArgDef::new("paths", ArgKind::Texts, "Files to restore from HEAD, from the root of the repository. Left out or [], every tracked file in the project folder; a path named here is restored wherever it is in the repository. Uncommitted changes to restored files are lost; Undo does not bring them back.");
const TAKE: ArgDef = ArgDef::new("take", ArgKind::Json, "For clashes from a pull: \"ours\" or \"theirs\" for all of them, or an object from clash id to \"ours\" or \"theirs\". Left out, a pull with clashes changes nothing and lists them.");
const TIMEOUT: ArgDef = ArgDef::new("timeout", ArgKind::Integer, "Seconds to wait for the remote before the command stops.").default("120");
const MESSAGE: ArgDef = ArgDef::new("message", ArgKind::Text, "The commit message, stored as given.").required();
const AUTHOR_NAME: ArgDef = ArgDef::new("author_name", ArgKind::Text, "The author and committer name. Default: user.name of the Git configuration.");
const AUTHOR_EMAIL: ArgDef = ArgDef::new("author_email", ArgKind::Text, "The author and committer email. Default: user.email of the Git configuration.");

pub static VCS_QUERIES: &[QueryDef] = &[
    QueryDef {
        name: "vcs.repository",
        effects: &[Effect::RunsGit],
        scope: ReadScope::Any,
        title: "Repository",
        description: "Returns whether the project is in a Git repository and, if it is, the working directory, the branch, \
                      the upstream branch, the remote, whether the project has changed files, whether the branch has \
                      commits that the upstream branch lacks, the hash of HEAD, the author of the Git configuration, and \
                      the project files in the tree of HEAD.",
        args: &[],
        run: |engine, args| repository(&VcsProject::of(engine), args),
    },
    QueryDef {
        name: "vcs.status",
        effects: &[Effect::RunsGit],
        scope: ReadScope::Any,
        title: "Git status",
        description: "Lists the files of the project with their Git status: current, modified, added (new in the index or \
                      untracked), deleted, conflicted, ahead, or behind, with the libgit2 status bits. Ahead and behind \
                      mark a file that only the local commits or only the upstream commits changed.",
        args: &[ArgDef::new("scope", ArgKind::Text, "`project` lists the project directory; `repository` lists every file.")
            .values(&["project", "repository"])
            .default("\"project\"")],
        run: |engine, args| status(&VcsProject::of(engine), args),
    },
    QueryDef {
        name: "vcs.log",
        effects: &[Effect::RunsGit],
        scope: ReadScope::Any,
        title: "Git log",
        description: "Lists the commit history that a revision reaches, newest first, with hash, first line of the message, the \
                      whole message, author, and author time as seconds and as KiCad prints it (UTC).",
        args: &[
            ArgDef::new("rev", ArgKind::Text, "The branch, tag, or hash to start from.").default("\"HEAD\""),
            ArgDef::new("limit", ArgKind::Integer, "The largest number of commits to list.").default("50"),
        ],
        run: |engine, args| log(&VcsProject::of(engine), args),
    },
    QueryDef {
        name: "vcs.diff",
        effects: &[Effect::RunsGit],
        scope: ReadScope::Any,
        title: "Git diff",
        description: "Returns the changed files with their change letter (A, M, D, T, U) and the patch. With no revision it \
                      compares the working directory with the index; `staged` compares the index with HEAD; `from` and `to` \
                      compare two revisions, and `from` alone compares it with the working directory.",
        args: &[
            ArgDef::new("staged", ArgKind::Json, "A JSON boolean: true compares the index with HEAD, or with from. Do not give it with to. Left out, false.").default("false"),
            ArgDef::new("from", ArgKind::Text, "The older revision, a branch, tag or hash. Left out, the working directory is compared with the index, or with to when to is given."),
            ArgDef::new("to", ArgKind::Text, "The newer revision. Given without from, it is compared with the working directory. Left out, from is compared with the working directory."),
            ArgDef::new("paths", ArgKind::Texts, "Only these paths, from the root of the repository. Left out or [], every path."),
        ],
        run: |engine, args| diff(&VcsProject::of(engine), args),
    },
    QueryDef {
        name: "vcs.branches",
        effects: &[Effect::RunsGit],
        scope: ReadScope::Any,
        title: "Branches",
        description: "Lists the local branches as the branch menu of the project tree does: the current branch first, then \
                      the others from the newest tip to the oldest. A branch with the tip time of an earlier one is left out. \
                      `all` lists every local and remote branch by name as the switch dialog does, with the message, the \
                      commit time and the KiCad date of its tip.",
        args: &[],
        run: |engine, args| branches(&VcsProject::of(engine), args),
    },
    QueryDef {
        name: "vcs.changes",
        effects: &[Effect::RunsGit],
        scope: ReadScope::Any,
        title: "Commit candidates",
        description: "Lists the files that the commit dialog of the project tree offers, with their libgit2 status bits: \
                      changed files of the project without lock, backup, and ignored files. With `amend`, the files of \
                      the last commit join the list.",
        args: &[ArgDef::new("amend", ArgKind::Json, "A JSON boolean: true also lists the project's files of the last commit, for an amend. Left out, false.").default("false")],
        run: |engine, args| changes(&VcsProject::of(engine), args),
    },
    QueryDef {
        name: "vcs.history",
        effects: &[Effect::RunsGit],
        scope: ReadScope::Any,
        title: "Local history",
        description: "Lists the snapshots of the local history of the project (the repository `.history`), newest first: hash, \
                      time, title, the count of changed files, and one line for each changed file with the number of lines \
                      added, deleted, and changed.",
        args: &[],
        run: |engine, args| history(&VcsProject::of(engine), args),
    },
    QueryDef {
        name: "vcs.pcb_merge",
        effects: &[Effect::RunsGit],
        scope: ReadScope::Any,
        title: "Board merge conflicts",
        description: "Compares the ancestor, our, and their version of a conflicted board file by item UUID and lists the \
                      items that we modified and they deleted, that they modified and we deleted, and that both modified. \
                      KiCad stops the comparison when one board has no more items, so the items after that point are not \
                      compared.",
        args: &[ArgDef::new("path", ArgKind::Text, "The board file from the root of the repository.").file(FileArg::Path).required()],
        run: |engine, args| pcb_merge(&VcsProject::of(engine), args),
    },
    QueryDef {
        name: "vcs.compare",
        effects: &[Effect::RunsGit],
        scope: ReadScope::Any,
        title: "Compare versions",
        description: "Compares the board or the schematic of two versions item by item: what was added, removed, moved (with \
                      offset and rotation) or changed (with the properties), which nets were renamed, and which pins joined or \
                      left each net.",
        args: compare::COMPARE_ARGS,
        run: |engine, args| compare::compare(&VcsProject::of(engine), args),
    },
    QueryDef {
        name: "vcs.review",
        effects: &[Effect::RunsGit],
        scope: ReadScope::Any,
        title: "Review pins",
        description: "Lists the review pins of the project: notes with an author and a position on the board or a sheet, kept \
                      in a file beside the project that KiCad ignores.",
        args: compare::REVIEW_ARGS,
        run: |engine, args| compare::review(&VcsProject::of(engine), args),
    },
];

pub const REWRITES: &[&str] = &["vcs.switch", "vcs.pull", "vcs.revert", "vcs.reset_to_upstream", "vcs.rebase", "vcs.history_restore"];

pub static VCS_COMMANDS: &[VcsCommandDef] = &[
    VcsCommandDef {
        name: "vcs.init",
        title: "Initialize repository",
        description: "Creates a Git repository in the project directory and seeds its .gitignore with the paths that KiCad \
                      generates. Returns already_exists when the directory is a repository.",
        args: &[],
        run: init,
    },
    VcsCommandDef {
        name: "vcs.remove",
        title: "Remove repository",
        description: "Deletes the .git directory of the project, with all its history, and keeps the files. With \
                      delete_history false it changes nothing. With true it fails when the project folder has no .git \
                      directory of its own; a repository in a parent folder stays.",
        args: &[ArgDef::new("delete_history", ArgKind::Json, "A JSON boolean: true deletes the .git directory in the project folder with all its history; Undo does not restore it. Left out, false, which changes nothing.").default("false")],
        run: remove,
    },
    VcsCommandDef {
        name: "vcs.add",
        title: "Add to index",
        description: "Stages files, ignored files too. A path that the index holds already is skipped, and a missing file or \
                      a directory fails.",
        args: &[PATHS.required()],
        run: add,
    },
    VcsCommandDef {
        name: "vcs.remove_from_index",
        title: "Remove from index",
        description: "Takes files out of the index and keeps them on disk. A path that the index lacks is skipped.",
        args: &[PATHS.required()],
        run: remove_from_index,
    },
    VcsCommandDef {
        name: "vcs.commit",
        title: "Commit",
        description: "Stages the files, then commits the whole index on HEAD. A file that does not exist on disk fails, as \
                      in KiCad; stage a deletion with vcs.remove_from_index. It fails when nothing is staged that differs from HEAD.",
        args: &[COMMIT_PATHS, MESSAGE, AUTHOR_NAME, AUTHOR_EMAIL],
        run: commit,
    },
    VcsCommandDef {
        name: "vcs.amend",
        title: "Amend commit",
        description: "Replaces the last commit. With no files it keeps the tree of the commit and discards the index. With \
                      files its tree is the tree of the parent commit plus these files; a file that does not exist is removed.",
        args: &[AMEND_PATHS, MESSAGE, AUTHOR_NAME, AUTHOR_EMAIL],
        run: amend,
    },
    VcsCommandDef {
        name: "vcs.branch",
        title: "Create branch",
        description: "Creates a branch at HEAD and stays on the current branch.",
        args: &[ArgDef::new("name", ArgKind::Text, "The new branch name.").required()],
        run: branch,
    },
    VcsCommandDef {
        name: "vcs.switch",
        title: "Switch branch",
        description: "Checks out a branch, tag, or remote branch without overwriting local changes. A remote branch gets a \
                      local branch of the same name.",
        args: &[ArgDef::new("name", ArgKind::Text, "The branch, tag, or remote branch.").required()],
        run: switch,
    },
    VcsCommandDef {
        name: "vcs.revert",
        title: "Revert files",
        description: "Replaces files with their content in HEAD, on disk and in the index. With no path, every tracked file in \
                      the project folder.",
        args: &[REVERT_PATHS],
        run: revert,
    },
    VcsCommandDef {
        name: "vcs.remote",
        title: "Set remote",
        description: "Points the remote `origin` at an address, creating it when the repository has none. The address is \
                      built as KiCad builds it from the connection type; the system credential helper keeps passwords, \
                      so the address does not hold one.",
        args: &[
            ArgDef::new("url", ArgKind::Text, "The address of the remote repository.").required(),
            ArgDef::new("username", ArgKind::Text, "The user name to put in an HTTPS or SSH address. Left out, the address keeps the user it names, if any. A local address ignores it."),
            ArgDef::new("type", ArgKind::Text, "The connection type. Default: derived from the address.").values(&["https", "ssh", "local"]),
            ArgDef::new("password", ArgKind::Text, "HTTPS: the password or token; it needs a user name, in username or the address. It goes to the credential store of the system, never to a file. Left out, none is stored and the system credential helper answers a login."),
            ArgDef::new("ssh_key", ArgKind::Text, "SSH: the path of the private key file. Other connections ignore it. Left out, the stored key setting does not change.").file(FileArg::Reads),
            ArgDef::new("ssh_key_password", ArgKind::Text, "SSH: the password of an encrypted key, read only with ssh_key. It goes to the credential store of the system. Left out, a password already stored for the key is used; an encrypted key with none is refused."),
        ],
        run: remote,
    },
    VcsCommandDef {
        name: "vcs.fetch",
        title: "Fetch",
        description: "Fetches the remote of the current branch. The system credential helper answers a login; the command \
                      never prompts.",
        args: &[TIMEOUT],
        run: fetch,
    },
    VcsCommandDef {
        name: "vcs.pull",
        title: "Pull",
        description: "Fetches, then fast-forwards, merges, or (with pull.rebase) rebases the upstream branch into the current \
                      one. A board or schematic that both sides changed is joined item by item. Returns the result: \
                      up_to_date, fast_forward, success, conflict (nothing changed), dirty_workdir, merge_failed, or error. \
                      A conflict lists clashes, the items both changed in the same place: pull again with take. \
                      new_errors lists check errors that neither side had. A fast-forward lists the commits of the branch.",
        args: &[TIMEOUT, TAKE],
        run: pull,
    },
    VcsCommandDef {
        name: "vcs.push",
        title: "Push",
        description: "Pushes the current branch to its remote and makes the remote branch the upstream of a branch that has \
                      none. Returns success, non_fast_forward (the remote has commits that the branch lacks), or error. \
                      After non_fast_forward, replaceable is null when those commits may be another person's: pull, then \
                      push. It is a commit id when they are only old versions of commits that this clone pushed and then \
                      rewrote: push again with replace to overwrite them.",
        args: &[ArgDef::new("replace", ArgKind::Text, "The replaceable commit id of a refused push. The remote branch is overwritten only if it still is at that commit and holds no one else's work. Left out, nothing is overwritten."), TIMEOUT],
        run: push,
    },
    VcsCommandDef {
        name: "vcs.reset_to_upstream",
        title: "Reset to upstream",
        description: "Discards the local commits and changes: the branch, the index, and the files become the remote branch \
                      after the last fetch.",
        args: &[],
        run: reset_to_upstream,
    },
    VcsCommandDef {
        name: "vcs.rebase",
        title: "Rebase onto upstream",
        description: "Replays the local commits on the remote branch after the last fetch. A conflict stops the rebase and \
                      restores the branch.",
        args: &[],
        run: rebase,
    },
    VcsCommandDef {
        name: "vcs.clone",
        title: "Clone",
        description: "Clones a repository into a directory and returns the project folders that it holds, with the name of the repository. It needs no open project. The credentials are kept as `vcs.remote` keeps them.",
        args: &[
            ArgDef::new("url", ArgKind::Text, "The address of the repository.").required(),
            ArgDef::new("path", ArgKind::Text, "The directory to clone into.").file(FileArg::Path).required(),
            ArgDef::new("username", ArgKind::Text, "The user name to put in an HTTPS or SSH address. Left out, the address keeps the user it names, if any. A local address ignores it."),
            ArgDef::new("type", ArgKind::Text, "The connection type. Default: derived from the address.").values(&["https", "ssh", "local"]),
            ArgDef::new("password", ArgKind::Text, "HTTPS: the password or token; it needs a user name, in username or the address. It goes to the credential store of the system, never to a file. Left out, none is stored and the system credential helper answers a login."),
            ArgDef::new("ssh_key", ArgKind::Text, "SSH: the path of the private key file. Other connections ignore it. Left out, the stored key setting does not change.").file(FileArg::Reads),
            ArgDef::new("ssh_key_password", ArgKind::Text, "SSH: the password of an encrypted key, read only with ssh_key. It goes to the credential store of the system. Left out, a password already stored for the key is used; an encrypted key with none is refused."),
            TIMEOUT,
        ],
        run: clone,
    },
    VcsCommandDef {
        name: "vcs.history_snapshot",
        title: "Snapshot project",
        description: "Commits every KiCad file of the project to the local history, which it creates when needed. Returns \
                      committed false when no file changed since the last snapshot.",
        args: &[ArgDef::new("title", ArgKind::Text, "The title of the snapshot.").default("\"Manual snapshot\"")],
        run: history_snapshot,
    },
    VcsCommandDef {
        name: "vcs.history_restore",
        title: "Restore snapshot",
        description: "Overlays the files of a snapshot on the project. Snapshots before and after the restore let it be \
                      undone, and each replaced file is copied to a _restore_backup directory. It fails while another user \
                      holds a lock file.",
        args: &[ArgDef::new("hash", ArgKind::Text, "The hash of the snapshot.").required()],
        run: history_restore,
    },
    VcsCommandDef {
        name: "vcs.history_tag_save",
        title: "Tag save",
        description: "Tags the newest snapshot as Save_<type>_N and moves Last_Save_<type> to it.",
        args: &[ArgDef::new("type", ArgKind::Text, "The kind of file that the save wrote.").default("\"project\"")],
        run: history_tag_save,
    },
    VcsCommandDef {
        name: "vcs.pin_add",
        title: "Add review pin",
        description: "Places a review pin: a note at a position of the board or a sheet. The design files do not change.",
        args: compare::PIN_ADD_ARGS,
        run: compare::pin_add,
    },
    VcsCommandDef {
        name: "vcs.pin_resolve",
        title: "Resolve review pin",
        description: "Marks a review pin as resolved, or opens it again.",
        args: compare::PIN_RESOLVE_ARGS,
        run: compare::pin_resolve,
    },
    VcsCommandDef {
        name: "vcs.pin_remove",
        title: "Remove review pin",
        description: "Deletes a review pin.",
        args: compare::PIN_REMOVE_ARGS,
        run: compare::pin_remove,
    },
];

pub fn find_vcs_command(name: &str) -> Option<&'static VcsCommandDef> {
    VCS_COMMANDS.iter().find(|def| def.name == name)
}

fn repo(project: &VcsProject) -> Result<Repo, CommandError> {
    Repo::discover(&project.dir).map_err(|error| match error {
        VcsError::NotRepository(_) => CommandError::Refused("the project directory is not in a Git repository; vcs.init creates one".to_string()),
        other => refused(other),
    })
}

fn flag(args: &Args, name: &str) -> Result<bool, CommandError> {
    match args.json(name) {
        Value::Bool(value) => Ok(*value),
        other => Err(CommandError::argument(name, format!("expected true or false, found {other}"))),
    }
}

fn file_json(path: &str, status: &str, flags: u32) -> Value {
    json!({ "path": path, "status": status, "flags": flags })
}

fn repository(project: &VcsProject, _: &Args) -> Result<Value, CommandError> {
    let Ok(repo) = Repo::discover(&project.dir) else {
        return Ok(json!({ "repository": false, "directory": project.dir.to_string_lossy() }));
    };
    let user = repo.user_config();
    let remote = repo.remote_name();
    let remote_url = repo.git().try_run(&["remote", "get-url", &repo.remote_name_or_default()]).map(|url| url.trim().to_string()).unwrap_or_default();
    Ok(json!({
        "repository": true,
        "workdir": repo.workdir().to_string_lossy().replace('\\', "/"),
        "project_prefix": repo.prefix(),
        "branch": repo.current_branch_name(),
        "upstream": repo.upstream_shorthand(),
        "remote": remote,
        "remote_url": remote_url,
        "connection": vcs::address_conn_type(&remote_url).name(),
        "remote_user": vcs::remote_user(&remote_url),
        "has_password": vcs::stored_password(&remote_url),
        "ssh_key": vcs::repository_ssh_key(&remote_url).unwrap_or_default(),
        "ssh_key_has_password": vcs::repository_ssh_key(&remote_url).is_some_and(|key| vcs::has_key_password(&key)),
        "default_ssh_key": vcs::default_ssh_key().unwrap_or_default(),
        "has_remote": repo.has_push_and_pull_remote(),
        "has_changes": repo.has_changed_files(),
        "has_local_commits": repo.has_local_commits(),
        "head": repo.current_hash(false),
        "author": { "name": user.name, "email": user.email },
        "projects": repo.project_dirs(),
    }))
}

fn status(project: &VcsProject, args: &Args) -> Result<Value, CommandError> {
    let repo = repo(project)?;
    let pathspec = if args.text("scope") == "project" { repo.prefix() } else { "" };
    let mut files = repo.file_status(pathspec).map_err(refused)?;
    let different = repo.different_files();
    vcs::update_remote_status(&different.ahead, &different.behind, &mut files);
    let files: Vec<Value> = files.values().map(|file| file_json(&file.path, file.status.name(), file.flags)).collect();
    Ok(json!({ "branch": repo.current_branch_name(), "upstream": repo.upstream_shorthand(), "files": files }))
}

fn log(project: &VcsProject, args: &Args) -> Result<Value, CommandError> {
    let repo = repo(project)?;
    let limit = args.int("limit").max(0) as usize;
    let commits = repo.log(args.text("rev"), limit).map_err(refused)?;
    let commits: Vec<Value> = commits
        .iter()
        .map(|commit| {
            json!({ "hash": commit.sha, "first_line": commit.first_line, "message": commit.message, "author": commit.author, "date": commit.date, "date_text": commit.date_text })
        })
        .collect();
    Ok(json!({ "commits": commits }))
}

fn diff(project: &VcsProject, args: &Args) -> Result<Value, CommandError> {
    let repo = repo(project)?;
    let (files, patch) = repo.diff(args.opt_text("from"), args.opt_text("to"), flag(args, "staged")?, args.texts("paths")).map_err(refused)?;
    let files: Vec<Value> = files.iter().map(|(path, change)| json!({ "path": path, "change": change })).collect();
    Ok(json!({ "files": files, "patch": patch }))
}

fn branches(project: &VcsProject, _: &Args) -> Result<Value, CommandError> {
    let repo = repo(project)?;
    let all: Vec<Value> = repo
        .switch_branches()
        .into_iter()
        .map(|(name, data)| {
            let date_text = vcs::format_commit_date(data.last_updated);
            json!({ "name": name, "message": data.commit_string, "date": data.last_updated, "date_text": date_text, "remote": data.is_remote })
        })
        .collect();
    Ok(json!({ "current": repo.current_branch_name(), "branches": repo.branch_names(), "all": all }))
}

fn changes(project: &VcsProject, args: &Args) -> Result<Value, CommandError> {
    let repo = repo(project)?;
    let files = repo.commit_candidates(&project.name, flag(args, "amend")?).map_err(refused)?;
    let files: Vec<Value> = files.iter().map(|(path, flags)| file_json(path, vcs::convert_status(*flags).name(), *flags)).collect();
    Ok(json!({ "files": files }))
}

fn init(project: Option<&VcsProject>, _: &Args) -> Result<Value, CommandError> {
    let mut log = WxLog::untimed();
    let result = vcs::initialize_repository(&project_of(project)?.dir, &mut log).map_err(refused)?;
    let mut reply = json!({ "result": result.name(), "success": result == InitResult::Success });
    if !log.lines.is_empty() {
        reply["errors"] = log.lines.iter().map(|line| line.trim_end()).collect();
    }
    Ok(reply)
}

fn remove(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    let delete = flag(args, "delete_history")?;
    vcs::remove_vcs(&project_of(project)?.dir, delete).map_err(refused)?;
    Ok(json!({ "deleted": delete }))
}

fn index_change(change: vcs::IndexChange) -> Value {
    json!({ "done": change.done, "skipped": change.skipped, "failed": change.failed })
}

fn add(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    Ok(index_change(repo(project_of(project)?)?.add_to_index(args.texts("paths"))))
}

fn remove_from_index(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    Ok(index_change(repo(project_of(project)?)?.remove_from_index(args.texts("paths"))))
}

fn author(repo: &Repo, args: &Args) -> (String, String) {
    let user = repo.user_config();
    let pick = |name: &str, configured: Option<String>| args.opt_text(name).map(str::to_string).or(configured).unwrap_or_default();
    (pick("author_name", user.name), pick("author_email", user.email))
}

fn committed(repo: &Repo) -> Value {
    json!({ "head": repo.current_hash(false), "branch": repo.current_branch_name() })
}

fn commit(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    let repo = repo(project_of(project)?)?;
    let (name, email) = author(&repo, args);
    repo.commit(args.texts("paths"), args.text("message"), &name, &email).map_err(refused)?;
    Ok(committed(&repo))
}

fn amend(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    let repo = repo(project_of(project)?)?;
    let (name, email) = author(&repo, args);
    repo.amend(args.texts("paths"), args.text("message"), &name, &email).map_err(refused)?;
    Ok(committed(&repo))
}

fn branch(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    let repo = repo(project_of(project)?)?;
    repo.create_branch(args.text("name")).map_err(refused)?;
    Ok(json!({ "branch": args.text("name") }))
}

fn switch(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    let repo = repo(project_of(project)?)?;
    repo.switch_to_branch(args.text("name")).map_err(refused)?;
    Ok(json!({ "branch": repo.current_branch_name(), "head": repo.current_hash(false) }))
}

fn revert(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    repo(project_of(project)?)?.revert(args.texts("paths")).map_err(refused)?;
    Ok(json!({}))
}

pub(super) fn project_of(project: Option<&VcsProject>) -> Result<&VcsProject, CommandError> {
    project.ok_or_else(|| CommandError::Refused("no project is open; call open first".to_string()))
}

fn limit(args: &Args) -> Duration {
    Duration::from_secs(args.int("timeout").max(1) as u64)
}

fn outcome(repo: &Repo, outcome: vcs::PullOutcome) -> Value {
    let fetched: Vec<Value> = outcome
        .fetched
        .iter()
        .map(|(branch, commits)| {
            let shown: Vec<Value> = commits.iter().take(100).map(|commit| json!({ "hash": commit.sha, "first_line": commit.first_line, "author": commit.author, "date_text": commit.date_text })).collect();
            json!({ "branch": branch, "total": commits.len(), "commits": shown })
        })
        .collect();
    let mut value = json!({ "result": outcome.result.name(), "success": outcome.result.is_success(), "message": outcome.message, "fetched": fetched, "head": repo.current_hash(false) });
    if !outcome.clashes.is_empty() {
        value["clashes"] = outcome.clashes.iter().map(|(file, clash)| clash_json(file, clash)).collect();
        value["theirs_rev"] = json!(outcome.theirs);
    }
    if !outcome.new_errors.is_empty() {
        value["new_errors"] = json!(outcome.new_errors);
    }
    value
}

pub fn clash_json(file: &str, clash: &Clash) -> Value {
    let at = |version: &Version| version.at.map(|(x, y)| json!([x, y]));
    let [ours, theirs] = clash.excerpts();
    json!({ "id": format!("{file}:{}", clash.id), "file": file, "name": clash.name, "summary": clash.summary(), "ours": ours, "theirs": theirs, "ours_at": at(&clash.ours), "theirs_at": at(&clash.theirs) })
}

pub fn take_of(value: Option<&Value>) -> Result<Take, CommandError> {
    let side = |value: &Value| match value.as_str() {
        Some("ours") => Ok(Side::Ours),
        Some("theirs") => Ok(Side::Theirs),
        _ => Err(refused(format!("{value} is not a side: give \"ours\" or \"theirs\""))),
    };
    match value {
        None | Some(Value::Null) => Ok(Take::default()),
        Some(Value::Object(each)) => Ok(Take { all: None, each: each.iter().map(|(id, value)| Ok((id.clone(), side(value)?))).collect::<Result<_, CommandError>>()? }),
        Some(all) => Ok(Take::all(side(all)?)),
    }
}

struct WrittenSecret {
    service: String,
    key: String,
    previous: Option<String>,
}

fn keep_secret(service: &str, key: &str, secret: &str, written: &mut Vec<WrittenSecret>) -> bool {
    let previous = vcs::get_secret(service, key);
    let kept = vcs::store_secret(service, key, secret);
    if kept {
        written.push(WrittenSecret { service: service.to_string(), key: key.to_string(), previous });
    }
    kept
}

fn undo_secrets(written: &[WrittenSecret]) {
    for secret in written.iter().rev() {
        match &secret.previous {
            Some(previous) => vcs::store_secret(&secret.service, &secret.key, previous),
            None => vcs::delete_secret(&secret.service, &secret.key),
        };
    }
}

fn store_credentials(args: &Args, written: &mut Vec<WrittenSecret>, keep_password: bool) -> Result<(String, Option<(String, String)>), CommandError> {
    let typed = args.text("url").trim();
    let conn_type = args.opt_text("type").and_then(vcs::ConnType::from_name).unwrap_or_else(|| vcs::address_conn_type(typed));
    let (url, username) = match (conn_type, args.opt_text("username").unwrap_or_default()) {
        (vcs::ConnType::Https, "") => (vcs::address_without_user(typed), vcs::remote_user(typed)),
        (vcs::ConnType::Https, username) => (vcs::address_without_user(typed), username.to_string()),
        (_, username) => (typed.to_string(), username.to_string()),
    };
    let (url, username) = (url.as_str(), username.as_str());
    let full = vcs::remote_url(url, username, conn_type);
    let password = args.opt_text("password").unwrap_or_default();
    let key = args.opt_text("ssh_key").unwrap_or_default();
    let key_password = args.opt_text("ssh_key_password").unwrap_or_default();
    match conn_type {
        vcs::ConnType::Https if !password.is_empty() => {
            if username.is_empty() {
                return Err(refused("A password needs the user name that it belongs to."));
            }
            if !keep_password {
                return Ok((full, Some((username.to_string(), password.to_string()))));
            }
            if !keep_secret(&full, username, password, written) {
                return Err(refused("The credential store of the system did not keep the password."));
            }
        }
        vcs::ConnType::Ssh if !key.is_empty() => {
            let text = std::fs::read_to_string(key).map_err(|_| refused(format!("The key file {key} cannot be read.")))?;
            if !text.contains("PRIVATE KEY") {
                return Err(refused(format!("{key} is not a valid SSH private key.")));
            }
            if vcs::is_private_key_encrypted(&text) && key_password.is_empty() && !vcs::has_key_password(key) {
                return Err(refused(format!("The key {key} is encrypted: enter its password.")));
            }
            if !key_password.is_empty() && !keep_secret(key, vcs::KEY_PASSWORD_ACCOUNT, key_password, written) {
                return Err(refused("The credential store of the system did not keep the key password."));
            }
            vcs::set_repository_login(&full, "ssh", username, key).map_err(refused)?;
        }
        _ => {}
    }
    Ok((full, None))
}

fn remote(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    let repo = repo(project_of(project)?)?;
    let (full, _) = store_credentials(args, &mut Vec::new(), true)?;
    repo.setup_remote(&full).map_err(refused)?;
    Ok(json!({ "origin": full }))
}

fn fetch(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    let repo = repo(project_of(project)?)?;
    repo.fetch(limit(args)).map_err(refused)?;
    Ok(json!({ "remote": repo.remote_name_or_default() }))
}

fn pull(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    let repo = repo(project_of(project)?)?;
    Ok(outcome(&repo, repo.pull_taking(limit(args), &take_of(args.opt_json("take"))?)))
}

fn push(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    let repo = repo(project_of(project)?)?;
    let (result, message) = repo.push(args.opt_text("replace"), limit(args));
    let replaceable = (result == vcs::PushResult::NonFastForward).then(|| repo.replaceable(limit(args))).flatten();
    Ok(json!({ "result": result.name(), "success": result == vcs::PushResult::Success, "message": message, "upstream": repo.upstream_shorthand(), "replaceable": replaceable }))
}

fn reset_to_upstream(project: Option<&VcsProject>, _: &Args) -> Result<Value, CommandError> {
    let repo = repo(project_of(project)?)?;
    repo.reset_to_upstream().map_err(refused)?;
    Ok(json!({ "head": repo.current_hash(false) }))
}

fn rebase(project: Option<&VcsProject>, _: &Args) -> Result<Value, CommandError> {
    let repo = repo(project_of(project)?)?;
    Ok(outcome(&repo, repo.rebase_onto_upstream()))
}

fn pcb_merge(project: &VcsProject, args: &Args) -> Result<Value, CommandError> {
    let merge = repo(project)?.pcb_merge(args.text("path")).map_err(refused)?;
    Ok(json!({
        "we_modified_they_deleted": merge.we_modified_they_deleted,
        "they_modified_we_deleted": merge.they_modified_we_deleted,
        "both_modified": merge.both_modified,
    }))
}

fn history(project: &VcsProject, _: &Args) -> Result<Value, CommandError> {
    let snapshots: Vec<Value> = LocalHistory::new(&project.dir)
        .snapshots()
        .iter()
        .map(|snapshot| {
            json!({
                "hash": snapshot.hash,
                "date": snapshot.date,
                "date_text": vcs::format_commit_date(snapshot.date),
                "iso_text": vcs::format_iso_combined(snapshot.date),
                "summary": snapshot.summary,
                "files_changed": snapshot.files_changed,
                "changed_files": snapshot.changed_files,
            })
        })
        .collect();
    Ok(json!({ "snapshots": snapshots }))
}

fn history_snapshot(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    let history = LocalHistory::new(&project_of(project)?.dir);
    Ok(json!({ "committed": history.commit_full_project_snapshot(args.text("title")), "head": history.head_hash() }))
}

fn history_restore(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    let history = LocalHistory::new(&project_of(project)?.dir);
    history.restore_commit(args.text("hash")).map_err(refused)?;
    Ok(json!({ "head": history.head_hash() }))
}

fn history_tag_save(project: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    let tagged = LocalHistory::new(&project_of(project)?.dir).tag_save(args.text("type"));
    Ok(json!({ "tagged": tagged }))
}

fn clone(_: Option<&VcsProject>, args: &Args) -> Result<Value, CommandError> {
    let mut written = Vec::new();
    let (full, login) = store_credentials(args, &mut written, false).inspect_err(|_| undo_secrets(&written))?;
    if let Err(error) = vcs::clone_repository(&full, Path::new(args.text("path")), limit(args), login.clone()) {
        undo_secrets(&written);
        return Err(refused(error));
    }
    if let Some((username, password)) = login {
        vcs::store_secret(&full, &username, &password);
    }
    let projects = Repo::discover(Path::new(args.text("path"))).map(|repo| repo.project_dirs()).unwrap_or_default();
    Ok(json!({ "path": args.text("path"), "name": vcs::repository_name(args.text("url")), "projects": projects }))
}

pub fn vcs_command(engine: Option<&Engine>, name: &str, args: &Value) -> Result<Value, CommandError> {
    vcs_call(engine.map(VcsProject::of).as_ref(), name, args)
}

pub fn vcs_call(project: Option<&VcsProject>, name: &str, args: &Value) -> Result<Value, CommandError> {
    if let Some(def) = find_vcs_command(name) {
        if project.is_some_and(|project| project.view_only) {
            return Err(CommandError::Refused(super::VIEW_ONLY.to_string()));
        }
        return (def.run)(project, &Args::parse(def.args, args)?);
    }
    let def = VCS_QUERIES.iter().find(|def| def.name == name).ok_or_else(|| CommandError::UnknownCommand(name.to_string()))?;
    let args = Args::parse(def.args, args)?;
    let project = project_of(project)?;
    match name {
        "vcs.repository" => repository(project, &args),
        "vcs.status" => status(project, &args),
        "vcs.log" => log(project, &args),
        "vcs.diff" => diff(project, &args),
        "vcs.branches" => branches(project, &args),
        "vcs.changes" => changes(project, &args),
        "vcs.history" => history(project, &args),
        "vcs.pcb_merge" => pcb_merge(project, &args),
        "vcs.compare" => compare::compare(project, &args),
        "vcs.review" => compare::review(project, &args),
        _ => unreachable!("every query of VCS_QUERIES has a body"),
    }
}
