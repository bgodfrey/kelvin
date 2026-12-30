// Port of KiCad 10.0.8 kicad/cli/command_jobset_run.cpp and kicad/jobs_runner.cpp.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use kelvin_engine::jobs::destinations::{copy_files_or_directory, handle_archive_outputs, handle_folder_outputs};
use kelvin_engine::jobs::jobset::{DestinationType, Jobset, JobsetDestination, JobsetJob};
use kelvin_engine::jobs::project_files::{fill_input_file, load_project};
use kelvin_engine::jobs::{
    Job, JobsetRun, SchPlotLevel, SpecialCopyFiles, SpecialExecute, expand_env_substitutions, expand_path_variables, project_path_variables,
};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board_cache::BoardCache;

use crate::access::shell_allows_programs;
use crate::cli::common::{ERR_ARGS, ERR_INVALID_INPUT_FILE, ERR_INVALID_OUTPUT_CONFLICT, ERR_JOBS_RUN_FAILED, ERR_RC_VIOLATIONS, ERR_UNKNOWN, EXIT_OK};
use crate::cli::{Outcome, run_job};

const OUTPUT_TMP_PATH_VAR_NAME: &str = "JOBSET_OUTPUT_WORK_PATH";

fn normalize(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut result = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            other => result.push(other),
        }
    }
    result
}

#[derive(Debug, Clone, PartialEq)]
pub struct JobRunLog {
    pub id: String,
    pub success: bool,
    pub messages: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DestinationRunLog {
    pub id: String,
    pub jobs: Vec<JobRunLog>,
}

struct Runner<'a> {
    board_cache: BoardCache,
    board_reads: usize,
    log: Vec<DestinationRunLog>,
    project: PathBuf,
    variables: BTreeMap<String, String>,
    bail: bool,
    out: &'a mut Outcome,
    schematic_plots: Vec<SchPlotLevel>,
}

fn resolve_project_path(path: &str, project: &Path, variables: &BTreeMap<String, String>) -> String {
    let expanded = expand_path_variables(&path.replace('\\', "/"), variables);
    if expanded.is_empty() || expanded.starts_with("${") {
        return expanded;
    }
    let directory = project.parent().map(Path::to_path_buf).unwrap_or_default();
    normalize(&directory.join(&expanded)).to_string_lossy().into_owned()
}

pub fn run(job: &JobsetRun, out: &mut Outcome) -> i32 {
    let project = normalize(Path::new(&job.project_file));
    if !load_project(&project.to_string_lossy()) {
        return ERR_INVALID_INPUT_FILE;
    }
    let jobset = fs::read_to_string(&job.jobset_file).ok().and_then(|text| Jobset::parse(&text).ok()).unwrap_or_else(|| Jobset::new(Vec::new(), Vec::new()));
    if jobset.jobs.iter().any(|entry| matches!(entry.job, Job::SpecialExecute(_)))
        && let Err(refused) = shell_allows_programs(&job.jobset_file)
    {
        out.err(&refused);
        return ERR_ARGS;
    }
    let variables = project_path_variables(&project, &Default::default());
    let selected: Vec<&JobsetDestination> = if job.output_key.is_empty() { jobset.destinations.iter().collect() } else { jobset.find_destination(&job.output_key).into_iter().collect() };
    let board_reads = selected.iter().map(|destination| jobset.jobs_for_destination(destination).iter().filter(|entry| reads_board(&entry.job)).count()).sum();
    let mut runner = Runner { board_reads, board_cache: BoardCache::default(), log: Vec::new(), project, variables, bail: job.stop_on_error, out, schematic_plots: Vec::new() };
    let mut code = EXIT_OK;
    if job.output_key.is_empty() {
        let mut success = true;
        for destination in &jobset.destinations {
            success &= runner.run_jobs_for_destination(&jobset, destination);
        }
        if !success {
            code = ERR_JOBS_RUN_FAILED;
        }
    } else {
        match jobset.find_destination(&job.output_key) {
            Some(destination) if runner.run_jobs_for_destination(&jobset, destination) => {}
            _ => code = ERR_JOBS_RUN_FAILED,
        }
    }
    runner.out.jobset_log = std::mem::take(&mut runner.log);
    code
}

impl Runner<'_> {
    fn run_jobs_for_destination(&mut self, jobset: &Jobset, destination: &JobsetDestination) -> bool {
        let jobs = jobset.jobs_for_destination(destination);
        let temp_directory = std::env::temp_dir().join(Kiid::random().to_string());
        let temp_path = format!("{}{}", temp_directory.to_string_lossy(), std::path::MAIN_SEPARATOR);
        if let Err(error) = fs::create_dir(&temp_directory) {
            self.out.err(&format!("A temporary folder could not be created: {error}."));
            return false;
        }
        if destination.output_path.is_empty() {
            self.out.err(&format!("The destination {} cannot be used: its output path is empty. Fix the destination, then run again.", destination.id));
            let _ = fs::remove_dir_all(&temp_directory);
            return false;
        }
        let mut message = String::new();
        message.push_str("|--------------------------------\n");
        message.push_str(&format!("| Running jobs for destination {}\n", destination.id));
        message.push_str("|--------------------------------\n");
        message.push_str(&format!("|{:<5} | {:<50}\n", "No.", "Description"));
        for (index, job) in jobs.iter().enumerate() {
            message.push_str(&format!("|{:<5} | {:<50}\n", index + 1, description(job)));
        }
        message.push_str("|--------------------------------\n\n\n");
        self.out.out(&message);

        let mut paths_with_overwrite_disallowed: Vec<PathBuf> = Vec::new();
        let mut generate_outputs = true;
        let mut success = true;
        let mut jobs_log = Vec::new();
        let (mut fail_count, mut success_count) = (0, 0);
        self.variables.insert(OUTPUT_TMP_PATH_VAR_NAME.to_owned(), temp_path.clone());
        for (index, job) in jobs.iter().enumerate() {
            self.out.out(&format!(
                "|--------------------------------\n| Running job {}: {}\n|--------------------------------\n",
                index + 1,
                description(job)
            ));
            let (stdout_from, stderr_from) = (self.out.stdout.len(), self.out.stderr.len());
            let result = self.run_job(job, &temp_path, &mut paths_with_overwrite_disallowed);
            let messages = format!("{}{}", &self.out.stdout[stdout_from..], &self.out.stderr[stderr_from..]);
            jobs_log.push(JobRunLog { id: job.id.clone(), success: result == EXIT_OK, messages: messages.trim().to_owned() });
            let banner = if result == EXIT_OK {
                success_count += 1;
                "\x1b[32;1mJob successful\x1b[0m\n"
            } else {
                fail_count += 1;
                "\x1b[31;1mJob failed\x1b[0m\n"
            };
            self.out.out(&format!("{banner}\n\n"));
            if result == ERR_RC_VIOLATIONS {
                success = false;
                if self.bail {
                    break;
                }
            } else if result != EXIT_OK {
                generate_outputs = false;
                success = false;
                if self.bail {
                    break;
                }
            }
        }
        self.variables.remove(OUTPUT_TMP_PATH_VAR_NAME);
        if generate_outputs {
            success &= self.handle_outputs(destination, &temp_directory, &paths_with_overwrite_disallowed);
        }
        let _ = fs::remove_dir_all(&temp_directory);
        self.log.push(DestinationRunLog { id: destination.id.clone(), jobs: jobs_log });
        self.out.out(&format!("\n\n\x1b[33;1m{success_count} jobs succeeded, {fail_count} job failed\x1b[0m\n"));
        success
    }

    fn handle_outputs(&mut self, destination: &JobsetDestination, temp_directory: &Path, paths_with_overwrite_disallowed: &[PathBuf]) -> bool {
        let output_path = resolve_project_path(&destination.output_path, &self.project, &self.variables);
        match destination.destination_type {
            DestinationType::Folder => handle_folder_outputs(temp_directory, Path::new(&output_path), paths_with_overwrite_disallowed).is_some(),
            DestinationType::Archive => handle_archive_outputs(temp_directory, &output_path).is_some(),
        }
    }

    fn run_job(&mut self, entry: &JobsetJob, temp_path: &str, paths_with_overwrite_disallowed: &mut Vec<PathBuf>) -> i32 {
        let mut job = entry.job.clone();
        if let Some(base) = job.base_mut() {
            base.temp_output_directory = temp_path.to_owned();
            base.path_variables = self.variables.clone();
            base.board_cache = Some(self.board_cache.clone());
        }
        if reads_board(&job) {
            self.board_reads = self.board_reads.saturating_sub(1);
            self.board_cache.keep_a_copy(self.board_reads > 0 && !refills_zones(&job));
        }
        match &mut job {
            Job::SpecialExecute(special) => {
                self.board_cache.forget_all();
                let result = self.special_execute(entry, special);
                self.board_cache.forget_all();
                result
            }
            Job::SpecialCopyFiles(special) => {
                self.board_cache.forget_all();
                let mut written = Vec::new();
                let result = self.special_copy_files(special, &mut written);
                if !special.overwrite_dest {
                    paths_with_overwrite_disallowed.extend(written);
                }
                self.board_cache.forget_all();
                result
            }
            Job::Unknown(_) | Job::JobsetRun(_) => {
                self.out.err(&format!("Unsupported job type '{}'", entry.job_type));
                ERR_UNKNOWN
            }
            Job::ExportSchPlot(plot) => {
                plot.earlier_plots = self.schematic_plots.clone();
                let level = plot.plot.clone();
                fill_input_file(&mut job, &self.project);
                let code = run_job(&job, self.out);
                if code != ERR_INVALID_INPUT_FILE {
                    self.schematic_plots.push(level);
                }
                code
            }
            other => {
                fill_input_file(other, &self.project);
                let rewrites_boards = match other {
                    Job::PcbDrc(drc) => drc.save_board,
                    _ => matches!(other, Job::PcbUpgrade(_) | Job::PcbImport(_) | Job::FpUpgrade(_) | Job::SymUpgrade(_) | Job::SchUpgrade(_)),
                };
                if rewrites_boards {
                    self.board_cache.forget_all();
                }
                let code = run_job(other, self.out);
                if rewrites_boards {
                    self.board_cache.forget_all();
                }
                code
            }
        }
    }

    fn special_execute(&mut self, entry: &JobsetJob, job: &mut SpecialExecute) -> i32 {
        let command = expand_env_substitutions(&job.command, &self.variables);
        self.out.out(&command);
        self.out.out("");
        let mut process = if cfg!(windows) {
            #[cfg_attr(not(windows), allow(unused_mut))]
            let mut process = Command::new("cmd.exe");
            #[cfg(windows)]
            std::os::windows::process::CommandExt::raw_arg(&mut process, format!("/d /s /c \"{command}\""));
            process
        } else {
            let mut process = Command::new("/bin/sh");
            process.arg("-c").arg(&command);
            process
        };
        if let Some(work_path) = self.variables.get(OUTPUT_TMP_PATH_VAR_NAME) {
            process.env(OUTPUT_TMP_PATH_VAR_NAME, work_path);
        }
        let result = match kelvin_engine::command_line::without_a_window(&mut process).output() {
            Ok(output) => {
                let lines = |bytes: &[u8]| -> Vec<String> {
                    String::from_utf8_lossy(bytes).split(['\r', '\n']).filter(|line| !line.is_empty()).map(str::to_owned).collect()
                };
                for line in lines(&output.stdout) {
                    self.out.out(&line);
                }
                for line in lines(&output.stderr) {
                    self.out.err(&line);
                }
                if job.record_output {
                    let base = &mut job.base;
                    if base.output_path.is_empty() {
                        base.set_configured_output_path(&format!("{}.log", entry.id));
                    }
                    if kelvin_engine::atomic_file::write_output(Path::new(&base.full_output_path()), &output.stdout).is_err() {
                        return ERR_INVALID_OUTPUT_CONFLICT;
                    }
                }
                output.status.code().unwrap_or(-1)
            }
            Err(_) => -1,
        };
        if job.ignore_exit_code { EXIT_OK } else { result }
    }

    fn special_copy_files(&mut self, job: &SpecialCopyFiles, written: &mut Vec<PathBuf>) -> i32 {
        let source = resolve_project_path(&job.source, &self.project, &self.variables);
        if source.is_empty() {
            return ERR_ARGS;
        }
        let mut destination = PathBuf::from(job.base.full_output_path());
        if !job.dest.is_empty() {
            destination.push(expand_path_variables(&job.dest, &self.variables));
        }
        if !copy_files_or_directory(&source, &destination, job.overwrite_dest, written) {
            return ERR_UNKNOWN;
        }
        if job.generate_error_on_no_copy && written.is_empty() {
            return ERR_UNKNOWN;
        }
        EXIT_OK
    }
}

fn refills_zones(job: &Job) -> bool {
    match job {
        Job::PcbDrc(drc) => drc.refill_zones,
        Job::ExportPcbGerbers(job) => job.plot.check_zones_before_plot,
        Job::ExportPcbDxf(job) => job.plot.check_zones_before_plot,
        Job::ExportPcbPdf(job) => job.plot.check_zones_before_plot,
        Job::ExportPcbPs(job) => job.plot.check_zones_before_plot,
        Job::ExportPcbSvg(job) => job.plot.check_zones_before_plot,
        Job::ExportPcbOdb(job) => job.check_zones_before_export,
        _ => false,
    }
}

fn reads_board(job: &Job) -> bool {
    matches!(
        job,
        Job::PcbDrc(_)
            | Job::PcbRender(_)
            | Job::ExportPcbGerbers(_)
            | Job::ExportPcbDrill(_)
            | Job::ExportPcbDxf(_)
            | Job::ExportPcbPdf(_)
            | Job::ExportPcbPs(_)
            | Job::ExportPcbSvg(_)
            | Job::ExportPcb3d(_)
            | Job::ExportPcbGencad(_)
            | Job::ExportPcbIpc2581(_)
            | Job::ExportPcbIpcd356(_)
            | Job::ExportPcbOdb(_)
            | Job::ExportPcbPos(_)
            | Job::ExportPcbStats(_)
    )
}

fn description(job: &JobsetJob) -> String {
    if job.description.is_empty() { job.job.default_description() } else { job.description.clone() }
}
