// Port of BackplaneWorks/Backplane_KiCad bp.17.3 gerbview/files.cpp (EmbedOpenFiles) and gerbview/gerbview_frame.cpp (UpdateTitleAndInfo).

use std::path::PathBuf;

use super::load::{self, Report, Step};
use super::{Gerbview, State};
use crate::shell::View;

impl Gerbview {
    fn open_one(&mut self, path: PathBuf) -> Result<(), String> {
        if !path.is_file() {
            return Err("no such file".to_owned());
        }
        let grouped = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("gbrjob") || extension.eq_ignore_ascii_case("zip"));
        let steps = if grouped { load::open_files(&[path], self.room()) } else { load::open_list(&[path], load::Kind::Detect, self.room()) };
        let read = steps.iter().any(|step| match step {
            Step::Files { files, .. } | Step::Zip(files) | Step::Job(files) => !files.is_empty(),
            Step::Report(_) => false,
        });
        let why: Vec<String> = self
            .apply(steps)
            .into_iter()
            .flat_map(|report| match report {
                Report::Failure(issue) => vec![issue.cause],
                Report::Messages { lines, .. } => lines,
            })
            .collect();
        match why.is_empty() {
            _ if read => Ok(()),
            true => Err("could not be read".to_owned()),
            false => Err(why.join("; ")),
        }
    }
}

impl State {
    pub(crate) fn open_gerbers_for_the_host(&mut self, files: &[String]) -> Vec<Result<(), String>> {
        self.gerbview.loading = None;
        self.gerbview.clear_all();
        let outcomes = files.iter().map(|file| self.gerbview.open_one(PathBuf::from(file))).collect();
        self.rebuild_gerbers();
        self.fit(View::Gerber, false);
        outcomes
    }

    pub(crate) fn gerber_title(&self) -> String {
        let viewer = "Gerber Viewer";
        self.gerbview.file_at(self.gerbview.active).map_or_else(
            || viewer.to_owned(),
            |file| {
                let name = std::path::Path::new(&file.name).file_name().unwrap_or_default().to_string_lossy();
                format!("{name}{} \u{2014} {viewer}", if file.image.is_x2 { " (with X2 attributes)" } else { "" })
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_file_the_host_names_is_loaded_or_refused_with_a_reason() {
        let folder = std::env::temp_dir().join(format!("kelvin-host-gerbers-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let write = |name: &str, text: &str| {
            std::fs::write(folder.join(name), text).unwrap();
            folder.join(name)
        };
        let plot = write("a.gtl", "%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.5*%\nD10*\nX0Y0D03*\nM02*\n");
        let text = write("b.gbr", "hello\n");
        let mut viewer = Gerbview::default();
        assert_eq!(viewer.open_one(plot), Ok(()));
        assert_eq!(viewer.open_one(text), Err("Not loaded: b.gbr".to_owned()));
        assert_eq!(viewer.open_one(folder.join("c.gbr")), Err("no such file".to_owned()));
        assert_eq!(viewer.loaded(), 1);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
