use super::*;

const MAX_REPORT_BYTES: u64 = 4 * 1024 * 1024;

pub(super) struct Package {
    pub(super) reads: Vec<ReadFile>,
    pub(super) assembly: Vec<Value>,
    pub(super) bundle: Option<Bundle>,
    pub(super) findings: Findings,
}

pub(super) struct Bundle {
    archives: Vec<String>,
    reports: Vec<String>,
    report: Value,
    hashes: serde_json::Map<String, Value>,
}

fn refuse(cause: String) -> Failure {
    Failure::new("the fab package cannot be read", OP, cause, "pass a folder inside the project, such as \"fab\"")
}

fn listed(dir: &Path, prefix: &str) -> Result<Vec<String>, Failure> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|error| refuse(format!("{}: {error}", dir.display())))? {
        let entry = entry.map_err(|error| refuse(error.to_string()))?;
        if !entry.path().is_dir() {
            names.push(format!("{prefix}{}", entry.file_name().to_string_lossy()));
        }
    }
    Ok(names)
}

fn read_report(path: &Path) -> Value {
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path).and_then(|file| file.take(MAX_REPORT_BYTES + 1).read_to_end(&mut bytes));
    if read.is_ok() && bytes.len() as u64 <= MAX_REPORT_BYTES { serde_json::from_slice(&bytes).unwrap_or(Value::Null) } else { Value::Null }
}

fn read_image(read: Result<GerberImage, GerberError>) -> (Option<GerberImage>, Vec<String>, Option<Vec<anomalies::JobEntry>>) {
    match read {
        Ok(image) => {
            let messages = image.messages.clone();
            (Some(image), messages, None)
        }
        Err(error) => (None, vec![error.to_string()], None),
    }
}

pub(super) fn read(engine: &Engine, folder: &Path, board: &Board, brief: bool) -> Result<Package, Failure> {
    let mut names = listed(folder, "")?;
    let house = folder.join("gerbers");
    let archives: Vec<_> = names.iter().filter(|name| extension(name) == "zip").cloned().collect();
    let reports: Vec<_> = names.iter().filter(|name| name.ends_with("-report.json")).cloned().collect();
    let packaged = house.is_dir() || !archives.is_empty() || !reports.is_empty();
    if house.is_dir() {
        outputs::confined(engine, OP, &house)?;
        names.extend(listed(&house, "gerbers/")?);
    }
    names.sort();
    let mut hashes = serde_json::Map::new();
    let mut report = Value::Null;
    let mut reads: Vec<ReadFile> = Vec::new();
    let mut assembly = Vec::new();
    let mut problems: Vec<Value> = Vec::new();
    for name in &names {
        let path = folder.join(name);
        outputs::confined(engine, OP, &path)?;
        if extension(name) == "zip" {
            continue;
        }
        if reports.contains(name) {
            if reports.len() == 1 {
                report = read_report(&path);
            }
            continue;
        }
        let bytes_len = std::fs::metadata(&path).map_or(0, |data| data.len());
        if bytes_len > MAX_FILE_BYTES {
            reads.push(ReadFile { name: name.clone(), kind: classify_by_extension(name), bytes: bytes_len, skipped: true, ended: true, image: None, messages: Vec::new(), job_files: None });
            continue;
        }
        let mut bytes = Vec::new();
        std::fs::File::open(&path).and_then(|file| file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)).map_err(|error| refuse(format!("{}: {error}", path.display())))?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(refuse(format!("{name} grew beyond the file limit")));
        }
        if let Some(member) = name.strip_prefix("gerbers/") {
            hashes.insert(member.to_owned(), json!(bundle::digest(&bytes)));
        }
        if let Some(row) = assembly::coverage(name, &bytes, board, brief, &mut problems) {
            assembly.push(row);
        }
        let kind = classify(name, &bytes);
        let (image, messages, job_files) = match kind {
            "gerber" => read_image(read_gerber(&bytes)),
            "excellon" => read_image(read_excellon(&bytes, ExcellonDefaults::default())),
            "job" => match read_job_entries(&String::from_utf8_lossy(&bytes), anomalies::JobEntry::new) {
                JobFile::Files(paths) => (None, Vec::new(), Some(paths)),
                JobFile::Outdated => (None, vec![OUTDATED_JOB_FILE.to_owned()], None),
                JobFile::Unreadable => (None, vec!["the job file cannot be read".to_owned()], None),
            },
            _ => (None, Vec::new(), None),
        };
        let ended = has_end_of_file(kind, &bytes);
        reads.push(ReadFile { name: name.clone(), kind, bytes: bytes_len, skipped: false, ended, image, messages, job_files });
    }
    let fix = if !packaged {
        "export the Gerbers and drills to a new folder and check it".to_owned()
    } else if let Some(preset) = report["house"].as_str().and_then(House::from_id) {
        format!("export to a new folder with the original options and house: {:?}, then check the new bundle", preset.id())
    } else {
        "confirm the board house and export options, then rebuild the bundle in a new folder and check it".to_owned()
    };
    let bundle = packaged.then_some(Bundle { archives, reports, report, hashes });
    Ok(Package { reads, assembly, bundle, findings: Findings { problems, flags: Flags::new(), fix } })
}

impl Bundle {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn check(&self, folder: &Path, board_path: &Path, board: &Board, reads: &[ReadFile], saved_design: bool, status: &mut Status, findings: &mut Findings) {
        let Bundle { archives, reports, report, hashes } = self;
        let current = saved_design
            && report["board"].as_str() == board_path.file_name().and_then(|name| name.to_str())
            && bundle::revision(board_path).is_ok_and(|revision| revision == report["revision_blake3"]);
        if !current || !report["files_blake3"].is_object() {
            findings.add("revision_unchecked", "The export report is missing or does not match the saved board and settings", []);
            if status.folder == "passed" {
                status.folder = "unchecked";
            }
            return;
        }
        status.board = if report["board_preflight"] == "failed" { "failed" } else { "unchecked" };
        status.export_drc_run = report["drc_run"].as_bool();
        let failed = report["checks"].as_array().into_iter().flatten().filter(|row| row["level"] == "fail");
        let titles: Vec<&str> = failed.filter_map(|row| row["title"].as_str()).take(4).collect();
        if status.board == "failed" || !titles.is_empty() || report["counts"]["fail"].as_u64().unwrap_or(0) > 0 {
            let reason = if titles.is_empty() { "export checks failed".to_owned() } else { titles.join(", ") };
            findings.add_with_fix("export_preflight", &format!("{} reports failed checks: {reason}", reports[0]), "resolve the failed checks in the export report, then export again", [reports[0].as_str()]);
        }
        let exported = &report["files_blake3"];
        let mut differing: Vec<String> = hashes.iter().filter(|(member, hash)| exported[member.as_str()] != **hash).map(|(member, _)| format!("gerbers/{member}")).collect();
        differing.extend(exported.as_object().into_iter().flatten().filter(|(member, _)| !hashes.contains_key(member.as_str())).map(|(member, _)| format!("gerbers/{member}")));
        differing.extend(reads.iter().filter(|read| read.skipped && read.name.starts_with("gerbers/")).map(|read| read.name.clone()));
        if !differing.is_empty() {
            status.folder = "failed";
            findings.add("folder_differs", &format!("{} file(s) in the Gerber folder differ from the export report: changed, missing or extra", differing.len()), differing.iter().map(String::as_str));
        }
        match (archives.as_slice(), report["zip_blake3"].as_str()) {
            ([name], Some(hash)) if report["zip"].as_str() == Some(name.as_str()) => {
                match bundle::verify_zip(board, &folder.join(name), &report["files_blake3"], hash) {
                    Ok(()) => status.zip = "passed",
                    Err(error) => {
                        status.zip = "failed";
                        findings.add("zip_differs", &error.to_string(), [name.as_str()]);
                    }
                }
            }
            _ => {
                findings.add("zip_unchecked", "Expected one ZIP matching the export report", archives.iter().map(String::as_str));
            }
        }
    }
}
