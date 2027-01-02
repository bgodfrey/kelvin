// Port of KiCad 10.0.8 common/dialog_shim.cpp: whether a dialog keeps the window.

use super::{State, agentbar};

pub(crate) fn modal_open(s: &State) -> bool {
    s.simulator.as_ref().is_some_and(|simulator| simulator.expanded) || s.multiboard.is_some() || dialog_open(s)
}

pub(crate) fn dialog_open(s: &State) -> bool {
    agentbar::gallery::visible(s) || s.setup.is_some() || s.manager.prompt.is_some() || s.rule_editor.is_some() || s.pin_table.is_some() || s.symbol_checker.is_some() || s.lib_properties.is_some() || s.pad_table.is_some() || s.fp_fields.is_some() || s.lib_links.is_some() || s.lib_fields.is_some() || s.board_statistics.is_some() || s.embedded_files.is_some() || s.database_settings.is_some() || s.syntax_help.is_some() || s.image_converter.is_some() || s.pcm.is_some() || s.components.is_some() || s.remote_symbols.is_some() || s.check_job.is_some() || s.render_job.is_some() || s.job_settings.is_some() || s.destination_dialog.is_some() || s.preferences.is_some() || s.library_tables.is_some() || s.configure_paths.is_some() || s.edit_advanced_config.is_some() || s.bom_dialog.is_some() || s.sim_model_dialog.is_some() || s.assign.is_some() || s.footprint_viewer.is_some() || s.symbol_viewer.is_some() || s.viewer3d.export_dialog.is_some() || s.viewer3d.models_panel.is_some()
}
