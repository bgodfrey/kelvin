use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

use crate::io_error::IoError;
use super::PartError;
use crate::atomic_file::write as atomic_write;
use crate::http_lib::transport::{get_bytes_public, post_bytes_public};

pub const CACHE_VARIABLE: &str = "KELVIN_PARTS_CACHE";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    Forever,
    Day,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    pub bytes: Vec<u8>,
    pub stale_since: Option<SystemTime>,
}

#[derive(Debug, Clone)]
pub enum Request<'a> {
    Get(String),
    PostJson(&'a str, &'a str),
}

#[derive(Debug, Clone)]
pub struct Fetcher {
    pub cache: PathBuf,
    pub refresh: bool,
}

impl Fetcher {
    pub fn new(cache: PathBuf) -> Fetcher {
        Fetcher { cache, refresh: false }
    }

    pub fn default_cache() -> Option<PathBuf> {
        if let Some(dir) = std::env::var_os(CACHE_VARIABLE).filter(|dir| !dir.is_empty()) {
            return Some(PathBuf::from(dir));
        }
        if crate::project::user_settings_protected() {
            return None;
        }
        Some(crate::project::pcm::user_cache_base()?.join("kelvin").join("parts"))
    }

    pub fn for_user() -> Fetcher {
        Fetcher::new(Fetcher::default_cache().unwrap_or_else(private_cache))
    }

    pub fn path_of(&self, key: &str) -> PathBuf {
        self.cache.join(key)
    }

    pub fn cached(&self, key: &str) -> Option<(Vec<u8>, SystemTime)> {
        read_cached(&self.path_of(key))
    }

    pub fn fetch<'a, T>(
        &self,
        key: &str,
        what: &str,
        freshness: Freshness,
        request: impl FnOnce() -> Result<Request<'a>, PartError>,
        accept: impl Fn(&[u8]) -> Result<T, PartError>,
    ) -> Result<(T, Fetched), PartError> {
        let path = self.path_of(key);
        let cached = read_cached(&path);
        let offline = crate::offline::network_is_forbidden();
        if let Some((bytes, modified)) = &cached {
            let fresh = freshness == Freshness::Forever || modified.elapsed().is_ok_and(|age| age < DAY);
            if (fresh && !self.refresh) || offline {
                let stale_since = (!fresh).then_some(*modified);
                match accept(bytes) {
                    Ok(value) => return Ok((value, Fetched { bytes: bytes.clone(), stale_since })),
                    Err(error) if offline => return Err(error),
                    Err(_) => {}
                }
            }
        }
        if offline {
            return Err(PartError::Offline { what: what.to_string() });
        }
        match request().and_then(|request| send(request, what)).and_then(|bytes| accept(&bytes).map(|value| (value, bytes))) {
            Ok((value, bytes)) => {
                store(&path, &bytes)?;
                Ok((value, Fetched { bytes, stale_since: None }))
            }
            Err(error @ PartError::Network { .. }) => match cached.and_then(|(bytes, modified)| accept(&bytes).ok().map(|value| (value, Fetched { bytes, stale_since: Some(modified) }))) {
                Some(found) => Ok(found),
                None => Err(error),
            },
            Err(error) => Err(error),
        }
    }
}

fn private_cache() -> PathBuf {
    static CACHE: LazyLock<PathBuf> = LazyLock::new(|| {
        let process = std::process::id();
        let seed = RandomState::new().hash_one(process);
        let dir = std::env::temp_dir().join(format!("kelvin-parts-cache-{process}-{seed:016x}"));
        #[cfg(unix)]
        let made = std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700).create(&dir);
        #[cfg(not(unix))]
        let made = std::fs::create_dir(&dir);
        let _ = made;
        dir
    });
    CACHE.clone()
}

fn read_cached(path: &Path) -> Option<(Vec<u8>, SystemTime)> {
    let bytes = std::fs::read(path).ok()?;
    let modified = std::fs::metadata(path).and_then(|meta| meta.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    Some((bytes, modified))
}

fn store(path: &Path, bytes: &[u8]) -> Result<(), PartError> {
    let failed = |error: std::io::Error| PartError::Library { path: path.to_path_buf(), message: error.to_string() };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    atomic_write(path, bytes).map_err(failed)
}

fn send(request: Request, what: &str) -> Result<Vec<u8>, PartError> {
    let network = |error: IoError| PartError::Network { what: what.to_string(), message: error.into() };
    let headers = |extra: &[(&str, &str)]| -> Vec<(String, String)> {
        extra.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
    };
    let (status, body) = match request {
        Request::Get(url) => get_bytes_public(&url, &headers(&[("Accept", "*/*")])).map_err(network)?,
        Request::PostJson(url, body) => {
            post_bytes_public(url, &headers(&[("Accept", "application/json"), ("Content-Type", "application/json")]), body.as_bytes()).map_err(network)?
        }
    };
    match status {
        200..=299 => Ok(body),
        404 => Err(PartError::NotFound(what.to_string())),
        status => Err(network(format!("the server answered HTTP {status}").into())),
    }
}
