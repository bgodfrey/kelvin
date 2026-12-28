use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::io_error::IoError;
use crate::http_lib::transport::{Reply, get_public_hop, resolve_location};
use crate::parts::datasheet::text::{Page, pages};
use crate::settings::settings_manager::{Platform, calculate_user_settings_path};
use crate::vcs::sha256::hash256_hex_string;

use super::CheckError;

const MOST_BYTES: u64 = 64 * 1024 * 1024;
const MOST_REDIRECTS: usize = 10;
const MOST_TIME: Duration = Duration::from_secs(120);
const STOP_TICK: Duration = Duration::from_millis(100);
const FOLDER: [&str; 2] = [".kelvin", "datasheets"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sheet {
    pub file: String,
    pub url: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Index {
    #[serde(default)]
    sheets: Vec<Sheet>,
}

pub fn folder(project: &Path) -> PathBuf {
    project.join(FOLDER[0]).join(FOLDER[1])
}

fn read_json<T: Default + for<'a> Deserialize<'a>>(path: &Path) -> T {
    std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn not_linked(path: &Path) -> Result<(), CheckError> {
    if path.symlink_metadata().is_ok_and(|data| data.file_type().is_symlink()) {
        return Err(CheckError::Linked(path.to_path_buf()));
    }
    Ok(())
}

fn own_folder(project: &Path) -> Result<PathBuf, CheckError> {
    let mut path = project.to_path_buf();
    for part in FOLDER {
        path.push(part);
        not_linked(&path)?;
    }
    Ok(path)
}

fn make_folder(project: &Path) -> Result<(), CheckError> {
    let path = own_folder(project)?;
    let io = |error: std::io::Error| CheckError::Io(path.clone(), error.to_string());
    std::fs::create_dir_all(&path).map_err(io)?;
    let ignore = path.join(".gitignore");
    not_linked(&ignore)?;
    if !ignore.exists() {
        std::fs::write(ignore, "*\n").map_err(io)?;
    }
    Ok(())
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), CheckError> {
    let io = |error: std::io::Error| CheckError::Io(path.to_path_buf(), error.to_string());
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    let text = serde_json::to_string_pretty(value).expect("the index serialises") + "\n";
    crate::atomic_file::write_text(path, &text).map_err(io)
}

fn write_own(project: &Path, path: &Path, value: &impl Serialize) -> Result<(), CheckError> {
    own_folder(project)?;
    not_linked(path)?;
    write_json(path, value)
}

fn write_index(project: &Path, index: &Index) -> Result<(), CheckError> {
    write_own(project, &index_file(project), index)
}

fn plain_name(name: &str) -> bool {
    !name.contains(['/', '\\']) && Path::new(name).file_name() == Some(name.as_ref()) && is_pdf(Path::new(name))
}

fn read_index(project: &Path) -> Index {
    let mut index: Index = read_json(&index_file(project));
    index.sheets.retain(|sheet| plain_name(&sheet.file));
    index
}

fn index_file(project: &Path) -> PathBuf {
    folder(project).join("index.json")
}

fn consent_file() -> PathBuf {
    calculate_user_settings_path(Platform::current(), &|name| std::env::var(name).ok(), true, true).join("datasheet-downloads.json")
}

fn consent_key(project: &Path) -> String {
    project.canonicalize().unwrap_or_else(|_| project.to_path_buf()).to_string_lossy().into_owned()
}

fn asked_file(project: &Path) -> PathBuf {
    folder(project).join("sites.json")
}

pub fn stored(project: &Path) -> Vec<Sheet> {
    read_index(project).sheets
}

pub fn downloads_allowed(project: &Path) -> bool {
    read_json::<Vec<String>>(&consent_file()).contains(&consent_key(project))
}

pub fn allow_downloads(project: &Path) -> Result<(), CheckError> {
    let mut allowed = read_json::<Vec<String>>(&consent_file());
    let key = consent_key(project);
    if allowed.contains(&key) {
        return Ok(());
    }
    allowed.push(key);
    write_json(&consent_file(), &allowed)
}

pub fn forget_downloads(project: &Path) -> Result<(), CheckError> {
    let mut allowed = read_json::<Vec<String>>(&consent_file());
    let (key, before) = (consent_key(project), allowed.len());
    allowed.retain(|known| *known != key);
    if allowed.len() == before { return Ok(()); }
    write_json(&consent_file(), &allowed)
}

fn downloaded(folder: &Path, project: &Path) -> std::collections::BTreeSet<PathBuf> {
    stored(project).into_iter().map(|sheet| folder.join(sheet.file)).collect()
}

pub fn size(project: &Path) -> u64 {
    let Ok(folder) = own_folder(project) else { return 0 };
    downloaded(&folder, project).iter().filter_map(|path| path.symlink_metadata().ok()).filter(std::fs::Metadata::is_file).map(|data| data.len()).sum()
}

pub fn clear(project: &Path) -> Result<(), CheckError> {
    let folder = own_folder(project)?;
    let mut ours = downloaded(&folder, project);
    ours.insert(index_file(project));
    for path in ours.iter().filter(|path| path.symlink_metadata().is_ok_and(|data| !data.is_dir())) {
        std::fs::remove_file(path).map_err(|error| CheckError::Io(path.clone(), error.to_string()))?;
    }
    Ok(())
}

fn is_pdf(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
}

pub fn sites(project: &Path) -> Vec<String> {
    read_json(&asked_file(project))
}

pub fn public_address(url: &str) -> bool {
    !url.chars().any(|c| c.is_whitespace() || c.is_control()) && host_of(url).is_ok()
}

fn host_of(url: &str) -> Result<String, CheckError> {
    let refused = |why: &str| CheckError::Url(url.to_owned(), why.to_owned());
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).ok_or_else(|| refused("it is not an http or https address"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return Err(refused("it holds a user name"));
    }
    let host = authority.split(':').next().unwrap_or_default().to_ascii_lowercase();
    let numeric = host.starts_with('[') || host.split('.').all(|part| part.parse::<u64>().is_ok());
    if host.is_empty() || !host.contains('.') || numeric || host.ends_with(".local") || host.ends_with(".localhost") || host.ends_with(".internal") {
        return Err(refused("it does not name a public site"));
    }
    Ok(host)
}

fn file_name(url: &str, hash: &str) -> String {
    let last = url.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    let stem = last.strip_suffix(".pdf").or_else(|| last.strip_suffix(".PDF")).unwrap_or(last);
    let clean: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' }).take(60).collect();
    let clean = clean.trim_start_matches('.');
    format!("{}-{}.pdf", if clean.is_empty() { "datasheet" } else { clean }, &hash[..8])
}

#[derive(Debug, Clone, Serialize)]
pub struct Fetched {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn remember_sites(project: &Path, urls: &[String]) -> Result<Vec<String>, CheckError> {
    let mut known = sites(project);
    for url in urls {
        if let Ok(host) = host_of(url)
            && !known.contains(&host)
        {
            known.push(host);
        }
    }
    known.sort();
    make_folder(project)?;
    write_own(project, &asked_file(project), &known)?;
    Ok(known)
}

fn within<T>(stop: &AtomicBool, until: Instant, work: impl FnOnce(&AtomicBool) -> Result<T, IoError>) -> Result<T, IoError> {
    let cut = AtomicBool::new(stop.load(Ordering::Relaxed) || Instant::now() >= until);
    let (working, ended) = channel::<()>();
    let done = std::thread::scope(|scope| {
        let cut = &cut;
        scope.spawn(move || {
            while matches!(ended.recv_timeout(STOP_TICK), Err(RecvTimeoutError::Timeout)) {
                if stop.load(Ordering::Relaxed) || Instant::now() >= until {
                    cut.store(true, Ordering::Relaxed);
                }
            }
        });
        let done = work(cut);
        drop(working);
        done
    });
    done.map_err(|why| if Instant::now() >= until { IoError::new("the download took longer than 2 minutes") } else { why })
}

pub fn fetch(project: &Path, urls: &[String], stop: &AtomicBool) -> Result<Vec<Fetched>, CheckError> {
    if !downloads_allowed(project) {
        return Err(CheckError::NotAllowed(remember_sites(project, urls)?));
    }
    remember_sites(project, urls)?;
    let mut index = read_index(project);
    let mut done = Vec::new();
    for url in urls {
        if let Some(sheet) = index.sheets.iter().find(|sheet| sheet.url == *url && folder(project).join(&sheet.file).is_file()) {
            done.push(Fetched { url: url.clone(), file: Some(relative(&sheet.file)), error: None });
            continue;
        }
        if stop.load(Ordering::Relaxed) {
            return Err(CheckError::Url(url.clone(), "the download was stopped".to_owned()));
        }
        let until = Instant::now() + MOST_TIME;
        match download(project, url, |hop| within(stop, until, |cut| get_public_hop(hop, MOST_BYTES, cut))) {
            Ok(bytes) => {
                let sha256 = hash256_hex_string(&bytes);
                let file = file_name(url, &sha256);
                let path = folder(project).join(&file);
                make_folder(project)?;
                not_linked(&path)?;
                crate::atomic_file::write(&path, &bytes).map_err(|error| CheckError::Io(path.clone(), error.to_string()))?;
                index.sheets.retain(|sheet| sheet.url != *url);
                index.sheets.push(Sheet { file: file.clone(), url: url.clone(), sha256 });
                write_index(project, &index)?;
                done.push(Fetched { url: url.clone(), file: Some(relative(&file)), error: None });
            }
            Err(error) => done.push(Fetched { url: url.clone(), file: None, error: Some(error.to_string()) }),
        }
    }
    Ok(done)
}

fn download(project: &Path, url: &str, mut get: impl FnMut(&str) -> Result<Reply, IoError>) -> Result<Vec<u8>, CheckError> {
    let mut current = url.to_owned();
    for _ in 0..=MOST_REDIRECTS {
        host_of(&current)?;
        remember_sites(project, std::slice::from_ref(&current))?;
        let failed = |why: IoError| CheckError::Url(current.clone(), why.into());
        let (status, headers, body) = get(&current).map_err(failed)?;
        if matches!(status, 301 | 302 | 303 | 307 | 308)
            && let Some((_, location)) = headers.iter().find(|(name, _)| name == "location")
        {
            current = resolve_location(&current, location).map_err(failed)?;
            continue;
        }
        if !(200..300).contains(&status) {
            return Err(failed(format!("the site answered HTTP {status}").into()));
        }
        let bytes = body.ok_or_else(|| failed("the file is too large".into()))?;
        if !bytes.starts_with(b"%PDF-") {
            return Err(failed("the site sent something that is not a PDF".into()));
        }
        return Ok(bytes);
    }
    Err(CheckError::Url(url.to_owned(), "it redirects too many times".to_owned()))
}

fn relative(file: &str) -> String {
    format!("{}/{}/{file}", FOLDER[0], FOLDER[1])
}

pub fn locate(project: &Path, name: &str) -> Option<PathBuf> {
    let asked = Path::new(name);
    if name.is_empty() || !asked.components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir)) {
        return None;
    }
    let found = [folder(project).join(asked), project.join(asked)].into_iter().find(|path| path.is_file())?;
    let real = found.canonicalize().ok()?;
    real.starts_with(project.canonicalize().ok()?).then_some(found)
}

pub fn starts_as_pdf(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0; 5];
    is_pdf(path) && path.canonicalize().is_ok_and(|real| is_pdf(&real)) && std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut head)).is_ok() && head == *b"%PDF-"
}

pub fn read(path: &Path) -> Result<(Vec<Page>, String), CheckError> {
    let io = |why: String| CheckError::Io(path.to_path_buf(), why);
    let bytes = std::fs::read(path).map_err(|error| io(error.to_string()))?;
    let read = pages(&bytes).map_err(|error| io(error.to_string()))?;
    Ok((read, hash256_hex_string(&bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_downloaded_before_the_user_allows_it_and_the_sites_asked_are_listed() {
        let project = crate::test_ref::scratch("check-sheets-consent");
        let urls = ["https://www.ti.com/lit/ds/x.pdf".to_owned(), "https://ww1.microchip.com/y.pdf".to_owned()];
        let Err(CheckError::NotAllowed(asked)) = fetch(&project, &urls, &AtomicBool::new(false)) else { panic!("a download went ahead without the user's permission") };
        assert_eq!(asked, ["ww1.microchip.com", "www.ti.com"]);
        assert_eq!(sites(&project), asked);
        assert!(stored(&project).is_empty());
    }

    #[test]
    fn a_private_or_local_address_is_never_asked_for() {
        for url in ["http://127.0.0.1/a.pdf", "http://localhost/a.pdf", "https://10.0.0.1/a.pdf", "http://printer.local/a.pdf", "file:///etc/passwd", "http://user@ti.com/a.pdf", "http://2130706433/a.pdf"] {
            assert!(host_of(url).is_err(), "{url}");
        }
        assert_eq!(host_of("https://www.ti.com:443/a?b").unwrap(), "www.ti.com");
    }

    #[test]
    fn a_redirect_is_checked_like_the_first_address_and_its_site_is_listed() {
        let project = crate::test_ref::scratch("check-sheets-redirect");
        let moved = |to: &str| (302, vec![("location".to_owned(), to.to_owned())], Some(Vec::new()));
        let mut asked = Vec::new();
        let found = download(&project, "https://www.ti.com/a.pdf", |url| {
            asked.push(url.to_owned());
            Ok(if url.contains("www.ti.com") { moved("https://cdn.example.com/b.pdf") } else { (200, Vec::new(), Some(b"%PDF-1.4".to_vec())) })
        });
        assert!(found.is_ok(), "{found:?}");
        assert_eq!(sites(&project), ["cdn.example.com", "www.ti.com"]);
        for target in ["http://127.0.0.1/x.pdf", "https://10.0.0.1/x.pdf", "//printer.local/x.pdf", "https://user@cdn.example.com/x.pdf"] {
            let mut asked = 0;
            let found = download(&project, "https://www.ti.com/a.pdf", |_| {
                asked += 1;
                Ok(moved(target))
            });
            assert!(found.is_err() && asked == 1, "{target}: {found:?} after {asked} requests");
        }
    }

    #[test]
    fn a_download_ends_at_its_time_limit_or_at_stop_however_the_server_trickles() {
        let trickle = |cut: &AtomicBool| {
            let started = Instant::now();
            while !cut.load(Ordering::Relaxed) {
                assert!(started.elapsed() < Duration::from_secs(10), "the download was never cut");
                std::thread::sleep(Duration::from_millis(5));
            }
            Err::<(), _>(IoError::new("the download was stopped"))
        };
        let found = within(&AtomicBool::new(false), Instant::now() + Duration::from_millis(300), trickle);
        assert_eq!(found.unwrap_err().message(), "the download took longer than 2 minutes");
        let stop = AtomicBool::new(false);
        let found = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(300));
                stop.store(true, Ordering::Relaxed);
            });
            within(&stop, Instant::now() + Duration::from_secs(60), trickle)
        });
        assert_eq!(found.unwrap_err().message(), "the download was stopped");
    }

    #[test]
    fn a_project_cannot_grant_itself_downloads_and_the_datasheets_stay_out_of_git() {
        crate::project::protect_user_settings();
        let project = crate::test_ref::scratch("check-sheets-own-consent");
        std::fs::create_dir_all(folder(&project)).unwrap();
        std::fs::write(folder(&project).join("downloads-allowed"), "yes\n").unwrap();
        assert!(!downloads_allowed(&project), "a file that came with the project allowed downloads");
        allow_downloads(&project).unwrap();
        assert!(downloads_allowed(&project));
        remember_sites(&project, &["https://www.ti.com/a.pdf".to_owned()]).unwrap();
        std::fs::write(folder(&project).join("a.pdf"), b"%PDF-").unwrap();
        listed(&project, &["a.pdf"]);
        let git = crate::vcs::Git::new(&project);
        git.run(&["init", "--quiet"]).unwrap();
        assert_eq!(git.run(&["status", "--porcelain", "--untracked-files=all"]).unwrap(), "");
        assert_eq!(size(&project), 5);
        clear(&project).unwrap();
        assert_eq!(size(&project), 0);
        assert_eq!(sites(&project), ["www.ti.com"]);
    }

    fn listed(project: &Path, files: &[&str]) {
        let sheets = files.iter().map(|file| Sheet { file: (*file).to_owned(), url: format!("https://www.ti.com/{file}"), sha256: String::new() }).collect();
        std::fs::create_dir_all(folder(project)).unwrap();
        std::fs::write(index_file(project), serde_json::to_string(&Index { sheets }).unwrap()).unwrap();
    }

    fn link_folder(target: &Path, link: &Path) {
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(link).arg(target).status().unwrap().success());
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    #[test]
    fn clear_deletes_only_what_kelvin_downloaded_and_never_a_file_the_index_points_at_elsewhere() {
        let project = crate::test_ref::scratch("check-sheets-clear");
        listed(&project, &["got.pdf", "../../mine.pdf", "nested/deep.pdf"]);
        let kept = [folder(&project).join("put-here-by-the-user.pdf"), project.join("mine.pdf"), folder(&project).join("nested").join("deep.pdf")];
        std::fs::create_dir_all(folder(&project).join("nested")).unwrap();
        for file in kept.iter().chain([&folder(&project).join("got.pdf")]) {
            std::fs::write(file, b"%PDF-").unwrap();
        }
        assert_eq!(stored(&project).iter().map(|sheet| sheet.file.as_str()).collect::<Vec<_>>(), ["got.pdf"]);
        assert_eq!(size(&project), 5);
        clear(&project).unwrap();
        assert!(!folder(&project).join("got.pdf").exists());
        for file in &kept {
            assert!(file.exists(), "{}", file.display());
        }
    }

    #[test]
    fn a_linked_datasheet_folder_is_neither_cleared_nor_written_to() {
        for linked in [".kelvin", ".kelvin/datasheets"] {
            let scratch = crate::test_ref::scratch("check-sheets-linked");
            let (project, outside) = (scratch.join("project"), scratch.join("outside"));
            std::fs::create_dir_all(&project).unwrap();
            let target = if linked == ".kelvin" { outside.join("datasheets") } else { outside.clone() };
            std::fs::create_dir_all(&target).unwrap();
            std::fs::write(target.join("theirs.pdf"), b"%PDF-").unwrap();
            link_folder(&outside, &linked.split('/').fold(project.clone(), |path, part| path.join(part)));
            listed(&project, &["theirs.pdf"]);
            let before = std::fs::read(target.join("index.json")).unwrap();
            let urls = ["https://www.ti.com/a.pdf".to_owned()];
            assert_eq!(size(&project), 0, "{linked}");
            assert!(clear(&project).is_err_and(|error| error.to_string().contains("link")), "{linked}");
            assert!(remember_sites(&project, &urls).is_err(), "{linked}");
            assert!(target.join("theirs.pdf").exists() && std::fs::read(target.join("index.json")).unwrap() == before, "{linked}");
            assert!(!target.join("sites.json").exists() && !target.join(".gitignore").exists(), "{linked}");
        }
    }

    #[test]
    fn a_linked_file_in_the_datasheet_folder_is_never_written_through() {
        for name in ["index.json", "sites.json", ".gitignore"] {
            let scratch = crate::test_ref::scratch("check-sheets-linked-file");
            let (project, outside) = (scratch.join("project"), scratch.join("outside.txt"));
            std::fs::create_dir_all(folder(&project)).unwrap();
            #[cfg(windows)]
            std::os::windows::fs::symlink_file(&outside, folder(&project).join(name)).unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink(&outside, folder(&project).join(name)).unwrap();
            if name != ".gitignore" {
                std::fs::write(&outside, "theirs").unwrap();
            }
            let found = remember_sites(&project, &["https://www.ti.com/a.pdf".to_owned()]);
            if name == "index.json" {
                assert!(write_index(&project, &Index::default()).is_err(), "{name}");
            } else {
                assert!(found.is_err_and(|error| error.to_string().contains("link")), "{name}");
            }
            assert_eq!(std::fs::read_to_string(&outside).ok().as_deref(), (name != ".gitignore").then_some("theirs"), "{name}");
        }
    }

    #[test]
    fn a_datasheet_name_cannot_leave_the_project() {
        let project = crate::test_ref::scratch("check-sheets-locate");
        std::fs::create_dir_all(folder(&project)).unwrap();
        std::fs::write(folder(&project).join("a.pdf"), b"%PDF-").unwrap();
        std::fs::write(project.join(".kelvin").join("b.pdf"), b"%PDF-").unwrap();
        assert!(locate(&project, "a.pdf").is_some());
        assert!(locate(&project, "../b.pdf").is_none());
        assert!(locate(&project, project.join("x").to_str().unwrap()).is_none());
    }
}
