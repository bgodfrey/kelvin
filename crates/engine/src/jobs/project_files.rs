// Port of the files that KiCad 10.0.8 common/settings/settings_manager.cpp (LoadProject, RegisterSettings) leaves
// beside a project that a job loaded.

use std::path::Path;

use crate::pcb::export::jobs::absolute;

use super::Job;

const DEFAULT_LOCAL_SETTINGS: &str = include_str!("default.kicad_prl");

pub fn input_file(job: &Job) -> Option<&str> {
    match job {
        Job::PcbDrc(job) => Some(&job.rc.filename),
        Job::SchErc(job) => Some(&job.rc.filename),
        Job::PcbRender(job) => Some(&job.filename),
        Job::PcbUpgrade(job) => Some(&job.filename),
        Job::SchUpgrade(job) => Some(&job.filename),
        Job::ExportPcbGerbers(job) => Some(&job.plot.filename),
        Job::ExportPcbDxf(job) => Some(&job.plot.filename),
        Job::ExportPcbPdf(job) => Some(&job.plot.filename),
        Job::ExportPcbPs(job) => Some(&job.plot.filename),
        Job::ExportPcbSvg(job) => Some(&job.plot.filename),
        Job::ExportPcbHpgl(job) => Some(&job.plot.filename),
        Job::ExportPcbDrill(job) => Some(&job.filename),
        Job::ExportPcb3d(job) => Some(&job.filename),
        Job::ExportPcbGencad(job) => Some(&job.filename),
        Job::ExportPcbIpc2581(job) => Some(&job.filename),
        Job::ExportPcbIpcd356(job) => Some(&job.filename),
        Job::ExportPcbOdb(job) => Some(&job.filename),
        Job::ExportPcbPos(job) => Some(&job.filename),
        Job::ExportPcbStats(job) => Some(&job.filename),
        Job::ExportSchPlot(job) => Some(&job.plot.filename),
        Job::ExportSchBom(job) => Some(&job.filename),
        Job::ExportSchNetlist(job) => Some(&job.filename),
        Job::ExportSchPythonBom(job) => Some(&job.filename),
        _ => None,
    }
}

pub fn input_file_mut(job: &mut Job) -> Option<&mut String> {
    match job {
        Job::PcbDrc(job) => Some(&mut job.rc.filename),
        Job::SchErc(job) => Some(&mut job.rc.filename),
        Job::PcbRender(job) => Some(&mut job.filename),
        Job::PcbUpgrade(job) => Some(&mut job.filename),
        Job::SchUpgrade(job) => Some(&mut job.filename),
        Job::ExportPcbGerbers(job) => Some(&mut job.plot.filename),
        Job::ExportPcbDxf(job) => Some(&mut job.plot.filename),
        Job::ExportPcbPdf(job) => Some(&mut job.plot.filename),
        Job::ExportPcbPs(job) => Some(&mut job.plot.filename),
        Job::ExportPcbSvg(job) => Some(&mut job.plot.filename),
        Job::ExportPcbHpgl(job) => Some(&mut job.plot.filename),
        Job::ExportPcbDrill(job) => Some(&mut job.filename),
        Job::ExportPcb3d(job) => Some(&mut job.filename),
        Job::ExportPcbGencad(job) => Some(&mut job.filename),
        Job::ExportPcbIpc2581(job) => Some(&mut job.filename),
        Job::ExportPcbIpcd356(job) => Some(&mut job.filename),
        Job::ExportPcbOdb(job) => Some(&mut job.filename),
        Job::ExportPcbPos(job) => Some(&mut job.filename),
        Job::ExportPcbStats(job) => Some(&mut job.filename),
        Job::ExportSchPlot(job) => Some(&mut job.plot.filename),
        Job::ExportSchBom(job) => Some(&mut job.filename),
        Job::ExportSchNetlist(job) => Some(&mut job.filename),
        Job::ExportSchPythonBom(job) => Some(&mut job.filename),
        _ => None,
    }
}

pub fn fill_input_file(job: &mut Job, project: &Path) {
    let extension = match job {
        Job::SchErc(_) | Job::SchUpgrade(_) | Job::ExportSchPlot(_) | Job::ExportSchBom(_) | Job::ExportSchNetlist(_) | Job::ExportSchPythonBom(_) => {
            "kicad_sch"
        }
        _ => "kicad_pcb",
    };
    let was_empty = input_file(job).is_some_and(str::is_empty);
    if let Job::PcbDrc(drc) = job {
        drc.input_was_empty = was_empty;
    }
    if let Some(filename) = input_file_mut(job).filter(|filename| filename.is_empty()) {
        *filename = project.with_extension(extension).to_string_lossy().into_owned();
    }
}

fn write_local_settings(project: &Path) {
    let local_settings = project.with_extension("kicad_prl");
    if local_settings.exists() {
        return;
    }
    let name = project.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let _ = crate::atomic_file::write(&local_settings, DEFAULT_LOCAL_SETTINGS.replace("{name}", &name).as_bytes());
}

pub fn open_project(input: &str) {
    let project = absolute(Path::new(input)).with_extension("kicad_pro");
    if project.is_file() {
        write_local_settings(&project);
    }
}

pub fn load_project(input: &str) -> bool {
    let project = absolute(Path::new(input)).with_extension("kicad_pro");
    write_local_settings(&project);
    project.is_file()
}
