use super::{Build, Pin, Program, assemble, build, checked_pins, validate};
use crate::package::revision;
use kelvin_engine::{fs_retry, kiid::Kiid};
use kelvin_engine::core::Engine;
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

pub struct Startup {
    file: PathBuf,
    revision: String,
    pins: Vec<Pin>,
    build: Build,
    saved: bool,
}

impl Startup {
    pub fn prepare(file: &Path, current: &Engine) -> Result<Self, String> {
        let before = revision(file)?;
        let engine = Engine::open(file).map_err(|e| e.to_string())?;
        if !engine.load_errors().is_empty() || !engine.modified().is_empty() {
            return Err("Reopen a complete, saved schematic and board before building.".into());
        }
        let pins = checked_pins(current)?;
        if current.project.as_ref().is_none_or(|project| project.path != file) || pins != checked_pins(&engine)? {
            return Err("The saved wiring differs from the editor. Reload the project first.".into());
        }
        let project = file.parent().ok_or("Missing project folder.")?;
        let dir = project.join("firmware");
        let saved = match dir.symlink_metadata() {
            Ok(metadata) if metadata.is_dir() => true,
            Err(e) if e.kind() == ErrorKind::NotFound => false,
            _ => return Err("Choose a project with a regular firmware folder.".into()),
        };
        let build = if saved {
            build(project, &pins).map_err(|e| format!("Kept the existing firmware folder. {e}"))?
        } else {
            let program = Program {
                board: "uno".into(),
                sensor: "adafruit-bme280".into(),
                self_test: "LED".into(),
                pins: pins.clone(),
            };
            validate(&program, &pins).map_err(|e| e.to_string())?;
            let source = serde_json::to_vec_pretty(&program).map_err(|e| e.to_string())?;
            assemble(project.to_owned(), source).map_err(|e| format!("Could not build the startup test with AVR Clang. {e}"))?
        };
        let startup = Self { file: file.to_owned(), revision: before, pins, build, saved };
        startup.check()?;
        Ok(startup)
    }

    pub fn program(&self) -> &Build { &self.build }

    pub fn saved(&self) -> bool { self.saved }

    fn files(&self) -> [(&'static str, &[u8]); 4] {
        [
            ("main.json", &self.build.source),
            ("startup.S", self.build.assembly().as_bytes()),
            ("startup.bin", self.build.image()),
            ("README.md", include_bytes!("README.md")),
        ]
    }

    fn check(&self) -> Result<(), String> {
        if revision(&self.file)? != self.revision {
            return Err("The design changed since the build. Check the pins again.".into());
        }
        if self.saved {
            let dir = self.build.project.join("firmware");
            if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                return Err("The firmware folder changed. Build again before uploading.".into());
            }
            for (name, expected) in self.files() {
                let path = dir.join(name);
                let mut bytes = Vec::new();
                if !path.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() == expected.len() as u64)
                    || File::open(path).and_then(|file| file.take(expected.len() as u64 + 1).read_to_end(&mut bytes)).is_err()
                    || bytes != expected
                {
                    return Err(format!("The existing firmware/{name} differs from this build. I left the folder unchanged."));
                }
            }
        }
        Ok(())
    }

    fn install(&self, stage: &Path) -> Result<(), String> {
        for (name, bytes) in self.files() {
            File::create_new(stage.join(name)).and_then(|mut file| {
                file.write_all(bytes)?;
                file.sync_all()
            }).map_err(|e| format!("Could not write {name}. {e}"))?;
        }
        self.check()?;
        fs_retry::rename_new(stage, &self.build.project.join("firmware"))
            .map_err(|e| format!("Could not create firmware. {e}"))
    }

    pub fn save(mut self) -> Result<Self, String> {
        self.check()?;
        if self.saved { return Ok(self); }
        let stage = self.build.project.join(format!(".kelvin-firmware-{}", Kiid::random()));
        fs::create_dir(&stage).map_err(|e| format!("Could not stage the program. {e}"))?;
        if let Err(error) = self.install(&stage) {
            return match fs::remove_dir_all(&stage) {
                Ok(()) => Err(error),
                Err(e) => Err(format!("{error} Could not remove {}. {e}", stage.display())),
            };
        }
        self.saved = true;
        self.check()?;
        Ok(self)
    }

    pub fn upload_to_uno(&self, port: &str) -> Result<(), String> {
        if !self.saved { return Err("Save the program before uploading.".into()); }
        self.check()?;
        self.build.transfer(&self.pins, port)
            .map_err(|e| e.to_string())
    }
}
