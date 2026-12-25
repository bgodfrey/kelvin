// Port of KiCad 10.0.8 libs/kiplatform/os/windows/secrets.cpp, os/apple/secrets.mm, and os/unix/secrets.cpp
// (KIPLATFORM::SECRETS) and of the use of the secret in KIGIT_COMMON::GetPassword: the store of the secrets of the
// remotes, keyed by the service (the address of the remote) and the key (the user name).
//
// Windows uses the Credential Manager through windows-sys, as KiCad does. The macOS and Linux back ends call the
// `security` and `secret-tool` programs: no crate of the lock file binds the Keychain or libsecret. These two have
// not run on this machine, which has only Windows.

use super::remote::{ConnType, address_conn_type};
use super::Git;

#[cfg(windows)]
mod platform {
    use windows_sys::Win32::Security::Credentials::{CREDENTIALW, CRED_PERSIST_ENTERPRISE, CRED_TYPE_GENERIC, CredDeleteW, CredFree, CredReadW, CredWriteW};

    fn target(service: &str, key: &str) -> Vec<u16> {
        format!("{service}:{key}").encode_utf16().chain(Some(0)).collect()
    }

    pub fn store(service: &str, key: &str, secret: &str) -> bool {
        let mut name = target(service, key);
        let mut credential: CREDENTIALW = unsafe { std::mem::zeroed() };
        credential.Type = CRED_TYPE_GENERIC;
        credential.TargetName = name.as_mut_ptr();
        credential.CredentialBlobSize = secret.len() as u32;
        credential.CredentialBlob = secret.as_ptr().cast_mut();
        credential.Persist = CRED_PERSIST_ENTERPRISE;
        unsafe { CredWriteW(&credential, 0) != 0 }
    }

    pub fn get(service: &str, key: &str) -> Option<String> {
        let name = target(service, key);
        let mut credential: *mut CREDENTIALW = std::ptr::null_mut();
        if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) } == 0 {
            return None;
        }
        let (size, blob) = unsafe { ((*credential).CredentialBlobSize as usize, (*credential).CredentialBlob) };
        let bytes = if size == 0 { Vec::new() } else { unsafe { std::slice::from_raw_parts(blob, size) }.to_vec() };
        unsafe { CredFree(credential.cast()) };
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub fn delete(service: &str, key: &str) -> bool {
        unsafe { CredDeleteW(target(service, key).as_ptr(), CRED_TYPE_GENERIC, 0) != 0 }
    }
}

#[cfg(not(windows))]
mod platform {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};

    fn run(program: &str, args: &[&str], input: &[u8]) -> Option<Vec<u8>> {
        let mut child = Command::new(program).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        child.stdin.take()?.write_all(input).ok()?;
        let mut output = Vec::new();
        child.stdout.take()?.read_to_end(&mut output).ok()?;
        child.wait().ok()?.success().then_some(output)
    }

    pub fn store(service: &str, key: &str, secret: &str) -> bool {
        if cfg!(target_os = "macos") {
            run("security", &["add-generic-password", "-U", "-s", service, "-a", key, "-w", secret], b"").is_some()
        } else {
            run("secret-tool", &["store", &format!("--label={service}:{key}"), "service", service, "key", key], secret.as_bytes()).is_some()
        }
    }

    pub fn get(service: &str, key: &str) -> Option<String> {
        let output = if cfg!(target_os = "macos") {
            run("security", &["find-generic-password", "-s", service, "-a", key, "-w"], b"")?
        } else {
            run("secret-tool", &["lookup", "service", service, "key", key], b"")?
        };
        let text = String::from_utf8_lossy(&output).into_owned();
        Some(if cfg!(target_os = "macos") { text.strip_suffix('\n').unwrap_or(&text).to_string() } else { text })
    }

    pub fn delete(service: &str, key: &str) -> bool {
        if cfg!(target_os = "macos") {
            run("security", &["delete-generic-password", "-s", service, "-a", key], b"").is_some()
        } else {
            run("secret-tool", &["clear", "service", service, "key", key], b"").is_some()
        }
    }
}

pub fn store_secret(service: &str, key: &str, secret: &str) -> bool {
    platform::store(service, key, secret)
}

pub fn get_secret(service: &str, key: &str) -> Option<String> {
    platform::get(service, key)
}

pub fn delete_secret(service: &str, key: &str) -> bool {
    platform::delete(service, key)
}

fn user_of(url: &str) -> Option<&str> {
    let authority = url.split_once("://")?.1.split('/').next()?;
    let (userinfo, _) = authority.rsplit_once('@')?;
    let user = userinfo.split(':').next()?;
    (!user.is_empty()).then_some(user)
}

pub fn address_without_user(url: &str) -> String {
    match (url.split_once("://"), user_of(url)) {
        (Some((scheme, rest)), Some(_)) => {
            let (authority, path) = rest.split_once('/').map_or((rest, None), |(authority, path)| (authority, Some(path)));
            let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
            format!("{scheme}://{host}{}", path.map(|path| format!("/{path}")).unwrap_or_default())
        }
        _ => url.to_string(),
    }
}

pub fn remote_user(url: &str) -> String {
    user_of(url).unwrap_or_default().to_string()
}

pub fn stored_password(url: &str) -> bool {
    stored_login(url).is_some()
}

pub(super) fn stored_login(url: &str) -> Option<(String, String)> {
    if address_conn_type(url) != ConnType::Https {
        return None;
    }
    let user = user_of(url)?;
    let secret = get_secret(url, user).or_else(|| get_secret(&address_without_user(url), user))?;
    Some((user.to_string(), secret))
}

pub(super) fn login_arguments(url: &str) -> Option<(Vec<String>, Vec<(String, String)>)> {
    let (user, secret) = stored_login(url)?;
    Some(login_helper(user, secret))
}

pub(super) fn login_helper(user: String, secret: String) -> (Vec<String>, Vec<(String, String)>) {
    let helper = r#"credential.helper=!f() { test "$1" = get && printf 'username=%s\npassword=%s\n' "$KELVIN_GIT_USER" "$KELVIN_GIT_SECRET"; }; f"#;
    (vec!["-c".into(), "credential.helper=".into(), "-c".into(), helper.into()], vec![("KELVIN_GIT_USER".into(), user), ("KELVIN_GIT_SECRET".into(), secret)])
}

pub(super) fn address_of(git: &Git, args: &[&str]) -> Option<String> {
    match args {
        ["clone", "--", url, ..] => Some((*url).to_string()),
        [_, remote, ..] => git.try_run(&["remote", "get-url", remote]).map(|url| url.trim().to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_of_an_address_is_its_user_information() {
        assert_eq!(user_of("https://alice@example.com/x/y.git"), Some("alice"));
        assert_eq!(user_of("https://alice:secret@example.com/x.git"), Some("alice"));
        assert_eq!(user_of("https://example.com/x.git"), None);
        assert_eq!(user_of("https://@example.com/x.git"), None);
        assert_eq!(user_of("git@example.com:x/y.git"), None);
        assert_eq!(address_without_user("https://alice@example.com/x/y.git"), "https://example.com/x/y.git");
        assert_eq!(address_without_user("https://alice:secret@example.com"), "https://example.com");
        assert_eq!(address_without_user("https://example.com/x.git"), "https://example.com/x.git");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "writes to the Credential Manager of the user who runs the tests"]
    fn a_secret_goes_to_the_credential_manager_and_back() {
        let service = format!("kelvin-test-{}", std::process::id());
        assert_eq!(get_secret(&service, "alice"), None);
        assert!(!delete_secret(&service, "alice"));
        assert!(store_secret(&service, "alice", "p\u{e4}ssw\u{f6}rd \u{2713}"));
        assert_eq!(get_secret(&service, "alice"), Some("p\u{e4}ssw\u{f6}rd \u{2713}".to_string()));
        assert!(store_secret(&service, "alice", "second"));
        assert_eq!(get_secret(&service, "alice"), Some("second".to_string()));
        assert_eq!(get_secret(&service, "bob"), None);
        assert!(delete_secret(&service, "alice"));
        assert_eq!(get_secret(&service, "alice"), None);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "writes to the Credential Manager of the user who runs the tests"]
    fn git_gets_the_stored_login_from_the_environment_and_nothing_on_the_command_line() {
        let url = format!("https://alice@kelvin-test-{}.invalid/x.git", std::process::id());
        assert!(login_arguments(&url).is_none());
        assert!(store_secret(&url, "alice", "s3cret with space"));
        let (config, variables) = login_arguments(&url).unwrap();
        assert!(config.iter().all(|argument| !argument.contains("s3cret")));
        let mut command = std::process::Command::new("git");
        command.args(&config).args(["credential", "fill"]).envs(variables).env("GIT_TERMINAL_PROMPT", "0");
        command.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped());
        let host = url.split('@').nth(1).unwrap().split('/').next().unwrap().to_string();
        let mut child = command.spawn().unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), format!("protocol=https\nhost={host}\nusername=alice\n\n").as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        delete_secret(&url, "alice");
        let text = String::from_utf8_lossy(&output.stdout).replace('\r', "");
        assert!(text.contains("username=alice\n") && text.contains("password=s3cret with space\n"), "{text}");
    }
}
