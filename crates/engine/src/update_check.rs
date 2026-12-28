use serde_json::Value;

use kelvin_launcher::version::{Version, valid_version};

const LATEST: &str = "https://api.github.com/repos/hridaya423/kelvin/releases/latest";
const PAGES: &str = "https://github.com/hridaya423/kelvin/";
pub const DOWNLOADS: &str = "https://github.com/hridaya423/kelvin/releases/download/";

pub const RUNNING: &str = env!("CARGO_PKG_VERSION");

pub fn running() -> String {
    match (crate::update::local_source(), std::env::var("KELVIN_UPDATE_RUNNING_VERSION")) {
        (Ok(Some(_)), Ok(version)) => version,
        _ => RUNNING.to_owned(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub page: String,
    pub notes: Vec<String>,
    pub assets: Vec<Asset>,
}

pub fn is_later(version: &str, than: &str) -> bool {
    matches!((Version::parse(version), Version::parse(than)), (Some(version), Some(than)) if version > than)
}

pub fn is_newer(release: &Release, current: &str) -> bool {
    release.page.starts_with(PAGES) && is_later(&release.version, current)
}

fn notes_of(body: &str) -> Vec<String> {
    let listed = body.split_once("## release notes").map_or(body, |(_, listed)| listed);
    listed
        .lines()
        .map(|line| line.trim().trim_start_matches(['#', '-', '*', '>']).trim())
        .map(|line| line.split_once(". ").map_or(line, |(sentence, _)| sentence).replace("**", "").replace('`', ""))
        .filter(|line| !line.is_empty())
        .take(2)
        .collect()
}

fn assets_of(reply: &Value) -> Vec<Asset> {
    let Some(listed) = reply["assets"].as_array() else { return Vec::new() };
    listed
        .iter()
        .filter_map(|asset| Some(Asset { name: asset["name"].as_str()?.to_owned(), url: asset["browser_download_url"].as_str().filter(|url| url.starts_with(DOWNLOADS))?.to_owned() }))
        .filter(|asset| !asset.name.is_empty() && !asset.name.contains(['/', '\\']))
        .collect()
}

pub(crate) fn release_of(reply: &[u8]) -> Result<Release, String> {
    let reply: Value = serde_json::from_slice(reply).map_err(|error| error.to_string())?;
    let (Some(tag), Some(page)) = (reply["tag_name"].as_str(), reply["html_url"].as_str()) else {
        return Err("the reply names no release".to_owned());
    };
    let version = tag.strip_prefix('v').unwrap_or(tag);
    if !valid_version(version) {
        return Err(format!("the release tag {tag:?} is not a version"));
    }
    Ok(Release { version: version.to_owned(), page: page.to_owned(), notes: reply["body"].as_str().map_or_else(Vec::new, notes_of), assets: assets_of(&reply) })
}

pub fn latest_release() -> Result<Release, String> {
    if let Some(folder) = crate::update::local_source()? {
        return crate::update::local_release(&folder);
    }
    if crate::offline::network_is_forbidden() {
        return Err(crate::offline::REFUSAL.to_owned());
    }
    match crate::update::release_reply(LATEST)? {
        (200, reply) => release_of(&reply),
        (status, _) => Err(format!("GitHub answered {status}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str) -> Release {
        Release { version: version.to_owned(), page: format!("{PAGES}releases/tag/v{version}"), notes: Vec::new(), assets: Vec::new() }
    }

    #[test]
    fn only_a_later_version_from_the_projects_own_page_is_newer() {
        for (found, running, newer) in [
            ("0.2.1", "0.2.0", true),
            ("0.10.0", "0.9.9", true),
            ("0.2.0", "0.2.0", false),
            ("0.1.0-preview.1", "0.2.0", false),
            ("0.2.0", "0.2.0-preview.3", true),
            ("0.2.0-preview.10", "0.2.0-preview.9", true),
            ("0.2.0-preview.1", "0.2.0", false),
            ("nightly", "0.2.0", false),
            ("0.2.1+build", "0.2.0", false),
        ] {
            assert_eq!(is_newer(&release(found), running), newer, "{found} against {running}");
        }
        assert!(!is_newer(&Release { version: "9.0.0".to_owned(), page: "https://example.org/kelvin".to_owned(), notes: Vec::new(), assets: Vec::new() }, "0.2.0"));
    }

    #[test]
    fn the_notes_and_assets_of_a_real_github_reply_are_read_and_a_download_from_another_site_or_a_name_with_a_path_is_dropped() {
        let reply = br##"{"tag_name":"v0.2.0","html_url":"https://github.com/hridaya423/kelvin/releases/tag/v0.2.0","draft":false,"assets":[{"url":"https://api.github.com/repos/hridaya423/kelvin/releases/assets/898237595","id":898237595,"name":"Kelvin-macos-arm64.dmg","label":"","content_type":"application/x-apple-diskimage","state":"uploaded","size":139488891,"digest":"sha256:0eba7a82a9e953b2b187a92b816e0aa2a885a8a40968aca479646bbe37731e5f","download_count":151,"browser_download_url":"https://github.com/hridaya423/kelvin/releases/download/v0.2.0/Kelvin-macos-arm64.dmg"},{"url":"https://api.github.com/repos/hridaya423/kelvin/releases/assets/898237594","id":898237594,"name":"SHA256SUMS","label":"","content_type":"application/octet-stream","state":"uploaded","size":271,"digest":"sha256:c3344c4994a0baaee6380e96aeb047c56a3f4c31ce6f27da6b9d357184ae2b9d","download_count":64,"browser_download_url":"https://github.com/hridaya423/kelvin/releases/download/v0.2.0/SHA256SUMS"},{"name":"Kelvin-windows-x64.exe","browser_download_url":"https://downloads.example/Kelvin-windows-x64.exe"},{"name":"..\\Kelvin.dmg","browser_download_url":"https://github.com/hridaya423/kelvin/releases/download/v0.2.0/SHA256SUMS"}],"body":"# a title\n\nclick **Kelvin 0.2.0 is available**\n\n## release notes\n\n- a tutorial in nine steps. each step ticks itself off (#151)\n- press **Fab Bundle** or run `kelvin fab`\n- a third note"}"##;
        let release = release_of(reply).unwrap();
        assert_eq!(release.notes, ["a tutorial in nine steps", "press Fab Bundle or run kelvin fab"], "the card shows the first two notes, one sentence each and without marks");
        let listed: Vec<(&str, &str)> = release.assets.iter().map(|asset| (asset.name.as_str(), asset.url.as_str())).collect();
        assert_eq!(
            listed,
            [
                ("Kelvin-macos-arm64.dmg", "https://github.com/hridaya423/kelvin/releases/download/v0.2.0/Kelvin-macos-arm64.dmg"),
                ("SHA256SUMS", "https://github.com/hridaya423/kelvin/releases/download/v0.2.0/SHA256SUMS"),
            ]
        );
    }

    #[test]
    fn a_tag_that_is_not_a_plain_version_is_not_a_release_so_its_text_never_becomes_a_path() {
        for tag in ["v1.2.3+build", "v1.2", "v../../x", "vnightly", "v1.2.3-a/b", "v01.2.3", "1.2.3\\n"] {
            let reply = format!(r#"{{"tag_name":{tag:?},"html_url":"{PAGES}releases/tag/x"}}"#);
            assert!(release_of(reply.as_bytes()).is_err(), "{tag}");
        }
        let reply = format!(r#"{{"tag_name":"v1.2.3-rc.1","html_url":"{PAGES}releases/tag/v1.2.3-rc.1"}}"#);
        assert_eq!(release_of(reply.as_bytes()).unwrap().version, "1.2.3-rc.1");
    }
}
