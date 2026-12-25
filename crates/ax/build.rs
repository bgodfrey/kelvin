use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok().filter(|output| output.status.success())?;
    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn main() {
    drop_the_pdb_of_debug_builds();
    println!("cargo:rerun-if-changed=../../build/drop_pdb.rs");
    println!("cargo:rerun-if-env-changed=KELVIN_COMMIT_HASH");
    if let Some(hash) = std::env::var("KELVIN_COMMIT_HASH").ok().filter(|hash| !hash.is_empty()) {
        println!("cargo:rustc-env=KELVIN_COMMIT_HASH={hash}");
        return;
    }
    if std::env::var("PROFILE").as_deref() == Ok("debug") {
        return;
    }
    if let Some(hash) = git(&["rev-parse", "HEAD"]) {
        println!("cargo:rustc-env=KELVIN_COMMIT_HASH={hash}");
    }
    for path in [git(&["rev-parse", "--git-path", "HEAD"]), git(&["symbolic-ref", "-q", "HEAD"]).and_then(|head| git(&["rev-parse", "--git-path", &head]))]
        .into_iter()
        .flatten()
    {
        println!("cargo:rerun-if-changed={path}");
    }
}

include!("../../build/drop_pdb.rs");
