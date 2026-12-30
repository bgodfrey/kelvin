use kelvin_api::plugin::setup::parse_version;
use kelvin_engine::project::pcm::{KICAD_VERSION, meets_api_version, platform};
use kelvin_engine::project::pcm_data::{Package, PackageRuntime, PackageType, PackageVersion};

pub use kelvin_api::plugin::setup::{Installed, Probe};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readiness {
    Ready,
    Needed,
    Blocked,
    Unknown,
}

pub struct Check {
    pub name: String,
    pub state: Readiness,
    pub detail: String,
}

pub fn is_plugin(package: &Package) -> bool {
    matches!(package.kind, PackageType::Plugin | PackageType::Fab)
}

fn check(name: &str, state: Readiness, detail: impl Into<String>) -> Check {
    Check { name: name.to_owned(), state, detail: detail.into() }
}

pub fn needs_wx(package: &Package, version: &PackageVersion) -> bool {
    version.runtime != Some(PackageRuntime::Ipc)
        || matches!(package.identifier.as_str(), "com.github.sijah.center-silk-ref" | "com.gitlab.opsfreetools.board-revision-report")
        || (cfg!(target_os = "linux") && matches!(package.identifier.as_str(), "com.github.jOaSbA.via-stitching" | "com.github.jOaSbA.localize-dependencies"))
}

pub fn checks(package: &Package, version: &PackageVersion, probe: Option<&Probe>, java: Option<u32>, installed: Option<&Installed>) -> Vec<Check> {
    use Readiness::{Blocked, Needed, Ready, Unknown};
    let mut list = Vec::new();
    if !version.platforms.is_empty() {
        if version.platforms.iter().any(|p| p == platform()) {
            list.push(check("Platform", Ready, "Ready"));
        } else {
            list.push(check("Platform", Blocked, format!("Only for {}", version.platforms.join(", "))));
        }
    }
    if meets_api_version(version) {
        list.push(check("KiCad API", Ready, "Ready"));
    } else {
        let (major, minor, patch) = KICAD_VERSION;
        let range = match &version.kicad_version_max {
            Some(max) => format!("{} to {max}", version.kicad_version),
            None => format!("{} or newer", version.kicad_version),
        };
        list.push(check("KiCad API", Blocked, format!("Needs {range}. Kelvin provides {major}.{minor}.{patch}")));
    }
    if !is_plugin(package) {
        return list;
    }
    if let Some(problem) = installed.and_then(|i| i.problem.as_deref()) {
        list.push(check("Files", Blocked, problem));
    } else if let Some(plugin) = installed.filter(|i| !i.programs.is_empty()) {
        for (program, ok) in &plugin.programs {
            list.push(check(program, if *ok { Ready } else { Blocked }, if *ok { "Ready" } else { "Missing or not executable" }));
        }
        return list;
    }
    let minimum = installed.and_then(|i| i.min_python.as_deref());
    let python = match probe {
        None => check("Python", Unknown, "Checking…"),
        Some(Probe { python: None, .. }) => check("Python", Needed, "Python 3 is missing or could not start."),
        Some(Probe { python: Some(found), .. }) if minimum.and_then(parse_version).is_some_and(|wanted| *found < wanted) => {
            check("Python", Needed, format!("Needs {} or newer", minimum.unwrap_or_default()))
        }
        Some(Probe { python: Some((a, b, c)), .. }) => check("Python", Ready, format!("{a}.{b}.{c}")),
    };
    list.push(python);
    if let Some(probe) = probe.filter(|probe| probe.python.is_some()) {
        if version.runtime != Some(PackageRuntime::Ipc) && !probe.bridge {
            list.push(check("Plugin API", Needed, "Kelvin could not load pcbnew and kicad-python."));
        }
        if needs_wx(package, version) {
            let hint = "Cannot open the plugin window.";
            list.push(if probe.wx { check("wxPython", Ready, "Ready") } else { check("wxPython", Needed, hint) });
        }
        if package.identifier == "com.github.yaqwsx.kikit" {
            list.push(if probe.kikit { check("KiKit", Ready, "Ready") } else { check("KiKit", Needed, format!("In a terminal, run \"{}\" -m pip install kikit", probe.interpreter.display())) });
        }
    }
    if package.identifier == "app.freerouting.kicad-plugin" && probe.is_some() {
        list.push(match java {
            Some(major) if major >= 25 => check("Java", Ready, format!("Version {major}")),
            _ => check("Java", Needed, "Freerouting needs Java 25 or newer."),
        });
    }
    if let Some(installed) = installed.filter(|i| i.ipc_identifier.is_some()) {
        let (state, detail) = match &installed.setup {
            Some(Ok(())) => (Ready, "Ready".to_owned()),
            Some(Err(why)) => (Needed, why.lines().last().unwrap_or("Setup failed").to_owned()),
            None => (Unknown, "Waiting for setup".to_owned()),
        };
        list.push(check("Packages", state, detail));
    }
    list
}
