use serde_json::json;

use crate::project::project_file::ProjectFile;

use super::house::House;
use super::stackup::Preset;

pub struct Choice {
    pub stackup: &'static Preset,
}

pub fn read(file: &ProjectFile) -> Option<Choice> {
    let id = file.get("kelvin.fab.stackup")?.as_str()?;
    Preset::find(id).map(|stackup| Choice { stackup })
}

pub fn write(file: &mut ProjectFile, preset: &Preset) {
    file.set("kelvin.fab.stackup", json!(preset.id));
}

impl Choice {
    pub fn house(&self) -> House {
        self.stackup.house
    }
}
