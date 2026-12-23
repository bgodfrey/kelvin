use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::http_lib::transport;
use crate::update_check::Asset;

pub(super) const CHUNK: u64 = 8 << 20;
pub(super) const MAX_ARCHIVE: u64 = 2 << 30;
const SMALL_LIMIT: usize = 1 << 20;
const MAX_HOPS: usize = 5;
const MAX_RESTARTS: u32 = 2;
pub(super) const PAUSES: [Duration; 3] = [Duration::from_secs(2), Duration::from_secs(8), Duration::from_secs(30)];
const HOSTS: [&str; 4] = ["github.com", "api.github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com"];

fn local_path(url: &str) -> Option<PathBuf> {
    url.strip_prefix("file:").map(PathBuf::from)
}

fn host_of(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    (!authority.is_empty() && !authority.contains(['@', ':', '\\'])).then_some(authority)
}

fn loopback(url: &str) -> bool {
    cfg!(test) && url.starts_with("http://127.0.0.1:")
}

pub(super) fn allowed(url: &str) -> bool {
    host_of(url).is_some_and(|host| HOSTS.contains(&host)) || loopback(url)
}

fn resolve(base: &str, location: &str) -> Result<String, String> {
    if location.starts_with("https://") || location.starts_with("http://") {
        return Ok(location.to_owned());
    }
    let scheme_end = base.find("://").ok_or("the download address is not a web address")? + 3;
    let authority_end = base[scheme_end..].find(['/', '?', '#']).map_or(base.len(), |at| scheme_end + at);
    match location.strip_prefix('/') {
        Some(path) if !location.starts_with("//") => Ok(format!("{}/{path}", &base[..authority_end])),
        _ => Err("the server sent the download to an address that is not allowed".to_owned()),
    }
}

type Answer = (u16, Vec<(String, String)>, Option<Vec<u8>>);

fn get(url: &str, headers: &[(String, String)], limit: u64) -> Result<Answer, String> {
    let mut current = url.to_owned();
    for _ in 0..=MAX_HOPS {
        if !allowed(&current) {
            return Err(format!("the download was sent to an address that is not GitHub's: {}", current.split(['?', '#']).next().unwrap_or("")));
        }
        if crate::offline::network_is_forbidden() && !loopback(&current) {
            return Err(crate::offline::REFUSAL.to_owned());
        }
        let (status, received, body) = transport::get_with_headers(&current, headers, false, limit)?;
        match (matches!(status, 301 | 302 | 303 | 307 | 308), received.iter().find(|(name, _)| name == "location")) {
            (true, Some((_, location))) => current = resolve(&current, location)?,
            _ => return Ok((status, received, body)),
        }
    }
    Err("the download was passed on too many times".to_owned())
}

pub(super) fn api_reply(url: &str) -> Result<(u16, Vec<u8>), String> {
    let accept = [("Accept".to_owned(), "application/vnd.github+json".to_owned())];
    match get(url, &accept, SMALL_LIMIT as u64 + 1)? {
        (status, _, Some(body)) if body.len() <= SMALL_LIMIT => Ok((status, body)),
        (_, _, Some(_)) | (200, _, None) => Err("the release information is larger than it can be".to_owned()),
        (status, ..) => Ok((status, Vec::new())),
    }
}

pub(super) fn small(asset: &Asset) -> Result<Vec<u8>, String> {
    let bytes = match local_path(&asset.url) {
        Some(path) => std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?,
        None => match get(&asset.url, &[], SMALL_LIMIT as u64 + 1)? {
            (200, _, Some(bytes)) => bytes,
            (status, ..) => return Err(format!("{} answered {status}", asset.name)),
        },
    };
    if bytes.len() > SMALL_LIMIT {
        return Err(format!("{} is larger than a checksum file can be", asset.name));
    }
    Ok(bytes)
}

fn stopped(stop: &AtomicBool) -> Result<(), String> {
    if stop.load(Ordering::Relaxed) { Err("the download was stopped".to_owned()) } else { Ok(()) }
}

fn sleep_unless_stopped(pause: Duration, stop: &AtomicBool) -> Result<(), String> {
    let mut left = pause;
    while !left.is_zero() {
        stopped(stop)?;
        let step = left.min(Duration::from_millis(100));
        std::thread::sleep(step);
        left -= step;
    }
    Ok(())
}

enum Reply {
    Part { from: u64, to: u64, total: u64, body: Vec<u8> },
    Whole(Vec<u8>),
    Beyond { total: u64 },
}

fn content_range(headers: &[(String, String)]) -> Option<(u64, u64, u64)> {
    let value = &headers.iter().find(|(name, _)| name == "content-range")?.1;
    let (range, total) = value.strip_prefix("bytes ")?.split_once('/')?;
    let (from, to) = range.split_once('-')?;
    Some((from.parse().ok()?, to.parse().ok()?, total.parse().ok()?))
}

fn ask(url: &str, from: u64, chunk: u64) -> Result<Reply, (bool, String)> {
    let headers = [("Range".to_owned(), format!("bytes={from}-{}", from + chunk - 1))];
    let (status, received, body) = get(url, &headers, chunk + 65_536).map_err(|error| (!error.contains(crate::offline::REFUSAL) && !error.contains("not GitHub's"), error))?;
    match (status, body) {
        (206, Some(body)) => {
            let (start, to, total) = content_range(&received).ok_or((false, "the server answered a range request without its range".to_owned()))?;
            Ok(Reply::Part { from: start, to, total, body })
        }
        (200, Some(body)) if from == 0 => Ok(Reply::Whole(body)),
        (200, _) => Err((false, "the server does not serve partial downloads".to_owned())),
        (416, _) => {
            let total = received.iter().find(|(name, _)| name == "content-range").and_then(|(_, value)| value.rsplit('/').next()?.parse().ok()).ok_or((false, "the server refused the range".to_owned()))?;
            Ok(Reply::Beyond { total })
        }
        (status, _) => Err((status >= 500 || status == 429, format!("the server answered {status}"))),
    }
}

fn ask_again(url: &str, from: u64, chunk: u64, pauses: &[Duration], stop: &AtomicBool) -> Result<Reply, String> {
    let mut failed = 0;
    loop {
        stopped(stop)?;
        match ask(url, from, chunk) {
            Ok(reply) => return Ok(reply),
            Err((true, error)) if failed < pauses.len() => {
                eprintln!("kelvin: the update download will try again: {error}");
                sleep_unless_stopped(pauses[failed], stop)?;
                failed += 1;
            }
            Err((_, error)) => return Err(error),
        }
    }
}

fn write_at(part: &Path, from: u64, bytes: &[u8]) -> Result<(), String> {
    let mut file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(part).map_err(|error| format!("{}: {error}", part.display()))?;
    file.set_len(from).and_then(|()| file.seek(SeekFrom::Start(from))).and_then(|_| file.write_all(bytes)).and_then(|()| file.flush()).map_err(|error| format!("{}: {error}", part.display()))
}

pub(super) fn download(asset: &Asset, target: &Path, stop: &AtomicBool, chunk: u64, pauses: &[Duration]) -> Result<(), String> {
    download_up_to(asset, target, stop, chunk, pauses, MAX_ARCHIVE)
}

fn download_up_to(asset: &Asset, target: &Path, stop: &AtomicBool, chunk: u64, pauses: &[Duration], max: u64) -> Result<(), String> {
    let mut part_name = target.file_name().ok_or("the download has no file name")?.to_os_string();
    part_name.push(".part");
    let part = target.with_file_name(part_name);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
    }
    if let Some(source) = local_path(&asset.url) {
        std::fs::copy(&source, &part).map_err(|error| format!("{}: {error}", source.display()))?;
        return std::fs::rename(&part, target).map_err(|error| format!("{}: {error}", target.display()));
    }
    let mut have = std::fs::metadata(&part).map_or(0, |meta| meta.len());
    if have > max {
        let _ = std::fs::remove_file(&part);
        have = 0;
    }
    let (mut total, mut restarts, mut requests) = (None, 0, 0u64);
    while total != Some(have) {
        requests += 1;
        if requests > max / chunk.max(1) + u64::from(MAX_RESTARTS) * 2 + 8 {
            return Err("the download does not come to an end".to_owned());
        }
        match ask_again(&asset.url, have, chunk, pauses, stop)? {
            Reply::Part { from, to, total: size, body } => {
                let held = total.is_none_or(|known| known == size);
                let wanted_end = (have + chunk - 1).min(size.saturating_sub(1));
                if from != have || body.is_empty() || to != from + body.len() as u64 - 1 || to != wanted_end || size > max || !held {
                    return Err("the server's answer does not fit the file that was asked for".to_owned());
                }
                write_at(&part, have, &body)?;
                have += body.len() as u64;
                total = Some(size);
            }
            Reply::Whole(body) => {
                if body.len() as u64 > max {
                    return Err("the file is larger than a Kelvin package can be".to_owned());
                }
                write_at(&part, 0, &body)?;
                have = body.len() as u64;
                total = Some(have);
            }
            Reply::Beyond { total: size } if total.is_some_and(|known| known != size) => return Err("the server's answers disagree about the size of the file".to_owned()),
            Reply::Beyond { total: size } if size == have && size <= max => total = Some(size),
            Reply::Beyond { .. } => {
                restarts += 1;
                if restarts > MAX_RESTARTS {
                    return Err("the server keeps answering that the file changed".to_owned());
                }
                let _ = std::fs::remove_file(&part);
                have = 0;
                total = None;
                sleep_unless_stopped(pauses.get(restarts as usize - 1).copied().unwrap_or_default(), stop)?;
            }
        }
    }
    std::fs::rename(&part, target).map_err(|error| format!("{}: {error}", target.display()))
}

#[cfg(test)]
pub(in crate::update) mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use super::*;

    pub(in crate::update) struct Server {
        pub(in crate::update) port: u16,
        pub(in crate::update) requests: Arc<Mutex<Vec<String>>>,
    }

    type Handler = Box<dyn Fn(&str, Option<(usize, usize)>, usize) -> Vec<u8> + Send>;

    fn serve_with(handler: Handler) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        std::thread::spawn(move || {
            for (count, mut stream) in listener.incoming().flatten().enumerate() {
                let mut head = Vec::new();
                let mut chunk = [0u8; 1024];
                while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => head.extend_from_slice(&chunk[..read]),
                    }
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let path = head.lines().next().and_then(|line| line.split(' ').nth(1)).unwrap_or("/").to_owned();
                let range = head.lines().find_map(|line| line.strip_prefix("Range: bytes=")).unwrap_or("").to_owned();
                log.lock().unwrap().push(range.clone());
                let parsed = range.split_once('-').and_then(|(from, to)| Some((from.parse().ok()?, to.parse().ok()?)));
                let _ = stream.write_all(&handler(&path, parsed, count));
            }
        });
        Server { port, requests }
    }

    fn answer(file: &[u8], range: Option<(usize, usize)>) -> Vec<u8> {
        match range {
            Some((from, _)) if from >= file.len() => format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", file.len()).into_bytes(),
            Some((from, to)) => {
                let to = to.min(file.len() - 1);
                let mut reply = format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{to}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", file.len(), to - from + 1).into_bytes();
                reply.extend_from_slice(&file[from..=to]);
                reply
            }
            None => b"HTTP/1.1 400 Bad\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        }
    }

    fn bare(status: &str) -> Vec<u8> {
        format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes()
    }

    pub(in crate::update) fn serve(file: Vec<u8>, fail_first_of_each: bool) -> Server {
        let failed = Mutex::new(std::collections::HashSet::new());
        serve_with(Box::new(move |_, range, _| {
            if fail_first_of_each && failed.lock().unwrap().insert(range) { bare("503 Busy") } else { answer(&file, range) }
        }))
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("kelvin-fetch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn bytes(count: usize) -> Vec<u8> {
        (0..count).map(|at| (at * 7 % 251) as u8).collect()
    }

    fn asset(server: &Server) -> Asset {
        Asset { name: "Kelvin-test.bin".to_owned(), url: format!("http://127.0.0.1:{}/Kelvin-test.bin", server.port) }
    }

    fn fetch(server: &Server, directory: &Path, stop: &AtomicBool, max: u64) -> Result<(), String> {
        download_up_to(&asset(server), &directory.join("Kelvin-test.bin"), stop, 1_000, &[], max)
    }

    #[test]
    fn a_file_longer_than_one_chunk_arrives_whole_in_ranged_requests() {
        let (directory, file) = (folder("whole"), bytes(5_500));
        let server = serve(file.clone(), false);
        download(&asset(&server), &directory.join("Kelvin-test.bin"), &AtomicBool::new(false), 1_000, &[]).unwrap();
        assert_eq!(std::fs::read(directory.join("Kelvin-test.bin")).unwrap(), file);
        assert_eq!(*server.requests.lock().unwrap(), ["0-999", "1000-1999", "2000-2999", "3000-3999", "4000-4999", "5000-5999"]);
        assert!(!directory.join("Kelvin-test.bin.part").exists());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_partial_file_from_an_earlier_run_is_continued_and_not_started_again() {
        let (directory, file) = (folder("resume"), bytes(3_200));
        let server = serve(file.clone(), false);
        std::fs::write(directory.join("Kelvin-test.bin.part"), &file[..2_000]).unwrap();
        download(&asset(&server), &directory.join("Kelvin-test.bin"), &AtomicBool::new(false), 1_000, &[]).unwrap();
        assert_eq!(std::fs::read(directory.join("Kelvin-test.bin")).unwrap(), file);
        assert_eq!(*server.requests.lock().unwrap(), ["2000-2999", "3000-3999"]);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_part_file_that_is_longer_than_the_file_starts_again_from_the_beginning() {
        let (directory, file) = (folder("longer"), bytes(1_500));
        let server = serve(file.clone(), false);
        std::fs::write(directory.join("Kelvin-test.bin.part"), vec![9u8; 4_000]).unwrap();
        download(&asset(&server), &directory.join("Kelvin-test.bin"), &AtomicBool::new(false), 1_000, &[]).unwrap();
        assert_eq!(std::fs::read(directory.join("Kelvin-test.bin")).unwrap(), file);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_busy_server_is_asked_again_and_a_missing_file_is_asked_for_only_once() {
        let (directory, file) = (folder("busy"), bytes(2_300));
        let server = serve(file.clone(), true);
        download(&asset(&server), &directory.join("Kelvin-test.bin"), &AtomicBool::new(false), 1_000, &[Duration::ZERO; 2]).unwrap();
        assert_eq!(std::fs::read(directory.join("Kelvin-test.bin")).unwrap(), file);
        assert_eq!(*server.requests.lock().unwrap(), ["0-999", "0-999", "1000-1999", "1000-1999", "2000-2999", "2000-2999"]);

        let missing = serve_with(Box::new(|_, _, _| bare("404 Not Found")));
        let error = download(&asset(&missing), &directory.join("never.bin"), &AtomicBool::new(false), 1_000, &[Duration::ZERO; 2]).unwrap_err();
        assert!(error.contains("404"), "{error}");
        assert_eq!(missing.requests.lock().unwrap().len(), 1, "a missing file is not asked for again");
        assert!(!directory.join("never.bin").exists());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_download_stopped_after_one_saved_chunk_keeps_it_and_the_next_run_continues_from_there() {
        let (directory, file) = (folder("stopped"), bytes(3_500));
        let stop = Arc::new(AtomicBool::new(false));
        let raise = stop.clone();
        let content = file.clone();
        let server = serve_with(Box::new(move |_, range, _| {
            raise.store(true, Ordering::Relaxed);
            answer(&content, range)
        }));
        assert!(fetch(&server, &directory, &stop, MAX_ARCHIVE).unwrap_err().contains("stopped"));
        assert_eq!(std::fs::read(directory.join("Kelvin-test.bin.part")).unwrap(), &file[..1_000]);
        assert!(!directory.join("Kelvin-test.bin").exists());
        let before = server.requests.lock().unwrap().len();
        stop.store(false, Ordering::Relaxed);
        assert!(fetch(&server, &directory, &stop, MAX_ARCHIVE).unwrap_err().contains("stopped"));
        assert_eq!(server.requests.lock().unwrap()[before], "1000-1999");
        assert_eq!(std::fs::read(directory.join("Kelvin-test.bin.part")).unwrap(), &file[..2_000]);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_file_larger_than_the_limit_is_refused_at_its_first_reply_and_nothing_is_kept() {
        let (directory, file) = (folder("big"), bytes(5_500));
        let server = serve(file, false);
        let error = fetch(&server, &directory, &AtomicBool::new(false), 4_000).unwrap_err();
        assert!(error.contains("does not fit"), "{error}");
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_total_that_grows_between_replies_or_a_range_that_is_not_the_one_asked_for_is_refused() {
        let directory = folder("lies");
        let file = bytes(3_000);
        let growing = serve_with(Box::new(move |_, range, count| {
            let reply = answer(&file, range);
            if count == 0 {
                return reply;
            }
            let end = reply.windows(4).position(|window| window == b"\r\n\r\n").unwrap();
            let mut grown = String::from_utf8_lossy(&reply[..end]).replace("/3000", "/4000").into_bytes();
            grown.extend_from_slice(&reply[end..]);
            grown
        }));
        assert!(fetch(&growing, &directory, &AtomicBool::new(false), MAX_ARCHIVE).unwrap_err().contains("does not fit"));

        let other = bytes(3_000);
        let wrong = serve_with(Box::new(move |_, _, _| answer(&other, Some((0, 999)))));
        let error = fetch(&wrong, &directory, &AtomicBool::new(false), MAX_ARCHIVE).unwrap_err();
        assert!(error.contains("does not fit"), "{error}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn an_answer_that_runs_past_the_range_that_was_asked_for_and_a_refusal_that_contradicts_the_size_are_both_refused() {
        let directory = folder("past");
        let file = bytes(3_000);
        let more = file.clone();
        let generous = serve_with(Box::new(move |_, range, _| answer(&more, range.map(|(from, _)| (from, from + 1_999)))));
        let error = fetch(&generous, &directory, &AtomicBool::new(false), MAX_ARCHIVE).unwrap_err();
        assert!(error.contains("does not fit"), "a self-consistent answer for more than was asked is not accepted: {error}");
        assert!(!directory.join("Kelvin-test.bin").exists());

        let contradicting = serve_with(Box::new(move |_, range, count| {
            if count == 0 { answer(&file, range) } else { b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */1000\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec() }
        }));
        let error = fetch(&contradicting, &directory, &AtomicBool::new(false), MAX_ARCHIVE).unwrap_err();
        assert!(error.contains("disagree"), "{error}");
        assert!(!directory.join("Kelvin-test.bin").exists(), "a partial file is never finished on the word of a contradicting server");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_server_that_keeps_saying_the_file_changed_is_asked_a_bounded_number_of_times() {
        let directory = folder("loop");
        let server = serve_with(Box::new(|_, _, _| b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */5000\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()));
        let error = fetch(&server, &directory, &AtomicBool::new(false), MAX_ARCHIVE).unwrap_err();
        assert!(error.contains("keeps answering"), "{error}");
        assert_eq!(server.requests.lock().unwrap().len(), usize::try_from(MAX_RESTARTS).unwrap() + 1);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_redirect_is_followed_inside_the_server_and_refused_towards_any_other_host() {
        let file = bytes(300);
        let server = serve_with(Box::new(move |path, range, _| match path {
            "/start" => b"HTTP/1.1 302 Found\r\nLocation: /final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
            "/away" => b"HTTP/1.1 302 Found\r\nLocation: https://evil.example/Kelvin-test.bin\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
            "/plain" => b"HTTP/1.1 302 Found\r\nLocation: http://github.com/Kelvin-test.bin\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
            "/scheme-relative" => b"HTTP/1.1 302 Found\r\nLocation: //evil.example/x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
            _ => answer(&file, range),
        }));
        let url = |path: &str| format!("http://127.0.0.1:{}{path}", server.port);
        let headers = [("Range".to_owned(), "bytes=0-999".to_owned())];
        assert_eq!(get(&url("/start"), &headers, 4_096).unwrap().0, 206);
        for path in ["/away", "/plain", "/scheme-relative"] {
            let error = get(&url(path), &headers, 4_096).unwrap_err();
            assert!(error.contains("not GitHub's") || error.contains("not allowed"), "{path}: {error}");
        }
    }

    #[test]
    fn only_https_addresses_on_githubs_download_hosts_are_allowed() {
        for allowed_url in ["https://github.com/hridaya423/kelvin/releases/download/v1/x", "https://api.github.com/repos/hridaya423/kelvin/releases/latest", "https://release-assets.githubusercontent.com/a?b=c", "https://objects.githubusercontent.com/x"] {
            assert!(allowed(allowed_url), "{allowed_url}");
        }
        for refused in ["http://github.com/x", "https://github.com.evil.example/x", "https://evil.example/github.com", "https://user@github.com/x", "https://github.com:8443/x", "https://github.com@evil.example/x", "ftp://github.com/x", "file:/etc/passwd", "https://github.com\\@evil.example/", "https://"] {
            assert!(!allowed(refused), "{refused}");
        }
    }

    #[test]
    fn offline_mode_never_downloads_leaves_no_file_and_records_no_attempt() {
        crate::offline::forbid_network();
        let log = std::env::temp_dir().join(crate::offline::LOG_NAME);
        let mine = format!("thread {}", std::thread::current().name().unwrap_or("unnamed"));
        let attempts = || std::fs::read_to_string(&log).unwrap_or_default().lines().filter(|line| line.contains(&mine)).count();
        let before = attempts();
        let directory = folder("offline");
        let asset = Asset { name: "Kelvin-test.bin".to_owned(), url: "https://github.com/hridaya423/kelvin/releases/download/v9.9.9/Kelvin-test.bin".to_owned() };
        let error = download(&asset, &directory.join("Kelvin-test.bin"), &AtomicBool::new(false), 1_000, &[]).unwrap_err();
        assert!(error.contains(crate::offline::REFUSAL), "{error}");
        assert!(small(&asset).unwrap_err().contains(crate::offline::REFUSAL));
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 0);
        assert_eq!(attempts(), before, "a refusal before the transport is not a recorded attempt");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_local_source_is_copied_whole() {
        let directory = folder("local");
        std::fs::write(directory.join("from.bin"), bytes(300)).unwrap();
        let asset = Asset { name: "from.bin".to_owned(), url: format!("file:{}", directory.join("from.bin").display()) };
        download(&asset, &directory.join("into").join("to.bin"), &AtomicBool::new(false), 1_000, &[]).unwrap();
        assert_eq!(std::fs::read(directory.join("into").join("to.bin")).unwrap(), bytes(300));
        let _ = std::fs::remove_dir_all(&directory);
    }
}
