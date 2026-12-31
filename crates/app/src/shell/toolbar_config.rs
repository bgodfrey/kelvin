// Port of KiCad 10.0.8 common/tool/ui/toolbar_configuration.cpp and common/tool/action_toolbar.cpp (ACTION_TOOLBAR::RebuildToolbar: the strip of each editor reads its configuration).

use std::path::{Path, PathBuf};

use kelvin_engine::project::user_settings_dir;
use kelvin_engine::settings::eda_3d_viewer_settings::new_eda_3d_viewer_settings;
use kelvin_engine::settings::eeschema_settings::new_eeschema_settings;
use kelvin_engine::settings::footprint_editor_settings::new_footprint_editor_settings;
use kelvin_engine::settings::gerbview_settings::new_gerbview_settings;
use kelvin_engine::settings::pcbnew_settings::new_pcbnew_settings;
use kelvin_engine::settings::pl_editor_settings::new_pl_editor_settings;
use kelvin_engine::settings::symbol_editor_settings::new_symbol_editor_settings;
use kelvin_engine::settings::toolbar_settings::{ToolbarConfiguration, ToolbarItem, ToolbarLoc, ToolbarSettings, toolbar_config};

use super::keymap::{Action, Area};
use super::{State, board_strip, sheet_strip};
use crate::dialogs::{app_settings, session_only};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarEditor {
    Board,
    Footprint,
    Schematic,
    Gerber,
    Viewer3d,
    SymbolEditor,
    DrawingSheetEditor,
}

pub const EDITORS: [ToolbarEditor; 7] = [ToolbarEditor::Board, ToolbarEditor::Footprint, ToolbarEditor::Schematic, ToolbarEditor::Gerber, ToolbarEditor::Viewer3d, ToolbarEditor::SymbolEditor, ToolbarEditor::DrawingSheetEditor];

impl ToolbarEditor {
    pub fn file(self) -> &'static str {
        match self {
            ToolbarEditor::Board => "pcbnew-toolbars",
            ToolbarEditor::Footprint => "fpedit-toolbars",
            ToolbarEditor::Schematic => "eeschema-toolbars",
            ToolbarEditor::Gerber => "gerbview-toolbars",
            ToolbarEditor::Viewer3d => "3d_viewer-toolbars",
            ToolbarEditor::SymbolEditor => "symbol_editor-toolbars",
            ToolbarEditor::DrawingSheetEditor => "pl_editor-toolbars",
        }
    }

    pub fn loc(self) -> ToolbarLoc {
        match self {
            ToolbarEditor::Board | ToolbarEditor::Footprint | ToolbarEditor::Schematic | ToolbarEditor::SymbolEditor | ToolbarEditor::DrawingSheetEditor => ToolbarLoc::Right,
            ToolbarEditor::Gerber | ToolbarEditor::Viewer3d => ToolbarLoc::TopMain,
        }
    }

    pub fn area(self) -> Area {
        match self {
            ToolbarEditor::Board | ToolbarEditor::Footprint => Area::Board,
            ToolbarEditor::Schematic => Area::Schematic,
            ToolbarEditor::Gerber => Area::Gerber,
            ToolbarEditor::Viewer3d => Area::Viewer3d,
            ToolbarEditor::SymbolEditor => Area::Symbol,
            ToolbarEditor::DrawingSheetEditor => Area::DrawingSheet,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Toolbars {
    custom: [bool; 7],
    stored: [Option<ToolbarConfiguration>; 7],
}

fn directory() -> Option<PathBuf> {
    user_settings_dir().map(|dir| dir.join("toolbars"))
}

impl Toolbars {
    pub fn load() -> Toolbars {
        let mut toolbars = Toolbars::default();
        if session_only() {
            return toolbars;
        }
        toolbars.custom = [
            app_settings(new_pcbnew_settings).base.params.appearance_custom_toolbars,
            app_settings(new_footprint_editor_settings).base.params.appearance_custom_toolbars,
            app_settings(new_eeschema_settings).base.params.appearance_custom_toolbars,
            app_settings(new_gerbview_settings).base.params.appearance_custom_toolbars,
            app_settings(new_eda_3d_viewer_settings).base.params.appearance_custom_toolbars,
            app_settings(new_symbol_editor_settings).base.params.appearance_custom_toolbars,
            app_settings(new_pl_editor_settings).base.params.appearance_custom_toolbars,
        ];
        if let Some(dir) = directory() {
            toolbars.load_stored(&dir);
        }
        toolbars
    }

    pub(super) fn load_stored(&mut self, dir: &Path) {
        for editor in EDITORS {
            let mut file = ToolbarSettings::new(editor.file());
            if file.load(dir).is_ok() {
                self.stored[editor as usize] = file.stored_config(editor.loc());
            }
        }
    }

    pub fn save(&self, editor: ToolbarEditor) {
        if session_only() {
            return;
        }
        if let Some(dir) = directory() {
            self.save_to(&dir, editor);
        }
    }

    pub(super) fn save_to(&self, dir: &Path, editor: ToolbarEditor) {
        let _ = std::fs::create_dir_all(dir);
        let mut file = ToolbarSettings::new(editor.file());
        let _ = file.load(dir);
        match &self.stored[editor as usize] {
            Some(config) => file.set_stored_config(editor.loc(), config),
            None => file.remove_stored_config(editor.loc()),
        }
        file.save(dir);
    }

    pub fn custom(&self, editor: ToolbarEditor) -> bool {
        self.custom[editor as usize]
    }

    pub fn set_custom(&mut self, editor: ToolbarEditor, on: bool) {
        self.custom[editor as usize] = on;
    }

    pub fn stored(&self, editor: ToolbarEditor) -> Option<&ToolbarConfiguration> {
        self.stored[editor as usize].as_ref()
    }

    pub fn set_stored(&mut self, editor: ToolbarEditor, config: Option<ToolbarConfiguration>) {
        self.stored[editor as usize] = config;
    }

    pub fn customized(&self, editor: ToolbarEditor) -> bool {
        self.custom(editor) && self.stored(editor).is_some()
    }

    pub fn config(&self, editor: ToolbarEditor, default: ToolbarConfiguration) -> ToolbarConfiguration {
        toolbar_config(self.stored(editor).cloned(), self.custom(editor), default)
    }
}

pub enum Slot {
    Gap,
    Spacer(i32),
    Action(Action),
}

pub fn default_config(s: &State, editor: ToolbarEditor) -> ToolbarConfiguration {
    let groups: Vec<Vec<Action>> = match editor {
        ToolbarEditor::Board => board_strip::GROUPS.iter().map(|group| group.to_vec()).collect(),
        ToolbarEditor::Footprint => board_strip::FOOTPRINT_GROUPS.iter().map(|group| group.to_vec()).collect(),
        ToolbarEditor::Schematic => sheet_strip::GROUPS.iter().map(|group| group.iter().map(|kind| kind.action()).collect()).collect(),
        ToolbarEditor::Gerber => super::gerbview::strip::GROUPS.iter().map(|group| group.to_vec()).collect(),
        ToolbarEditor::Viewer3d => super::viewer3d::strip::GROUPS.iter().map(|group| group.to_vec()).collect(),
        ToolbarEditor::SymbolEditor => vec![super::symbol_editor::strip::KINDS.iter().map(|kind| kind.action()).collect()],
        ToolbarEditor::DrawingSheetEditor => vec![super::drawing_sheet_editor::tools::Kind::ALL.iter().map(|kind| kind.action()).collect()],
    };
    let leading_gap = matches!(editor, ToolbarEditor::Board | ToolbarEditor::Footprint | ToolbarEditor::Schematic);
    let mut config = ToolbarConfiguration::default();
    for (index, group) in groups.iter().enumerate() {
        if index > 0 || leading_gap {
            config.append_separator();
        }
        for &action in group {
            config.append_action(s.keymap.binding(action).id);
        }
    }
    config
}

pub fn action_of(s: &State, id: &str) -> Option<Action> {
    let area = s.area();
    let mut found = s.keymap.binds.iter().filter(|bind| bind.id == id);
    found.clone().find(|bind| bind.scope.applies(area)).or_else(|| found.next()).map(|bind| bind.action).or_else(|| super::keymap::action_named(id))
}

fn flatten(s: &State, items: &[ToolbarItem], slots: &mut Vec<Slot>) {
    for item in items {
        match item {
            ToolbarItem::Tool(id) => slots.extend(action_of(s, id).map(Slot::Action)),
            ToolbarItem::Group { items, .. } => flatten(s, items, slots),
            ToolbarItem::Spacer(size) => slots.push(Slot::Spacer(*size)),
            ToolbarItem::Separator => slots.push(Slot::Gap),
            ToolbarItem::Control(_) => {}
        }
    }
}

pub fn current_config(s: &State, editor: ToolbarEditor) -> ToolbarConfiguration {
    s.ui.toolbars.config(editor, default_config(s, editor))
}

pub fn slots(s: &State, editor: ToolbarEditor) -> Vec<Slot> {
    let mut slots = Vec::new();
    flatten(s, &current_config(s, editor).items, &mut slots);
    slots
}
