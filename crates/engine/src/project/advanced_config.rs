// Port of KiCad 10.0.8 common/advanced_config.cpp (the file `kicad_advanced` of the user settings folder, read as a wxFileConfig, and the keys DrawBoundingBoxes, ExtraZoneDisplayModes, PcbSelectionVisibilityRatio, EnableLibWithText, EnableLibDir, EnablePcbDesignBlocks, EnableExtensionSnaps, ExtensionSnapTimeoutMs, ExtensionSnapActivateOnHover, ImportSkipLayerMapping, EnableSnapAnchorsDebug and 3DConnexionDriver; the other keys have no reader in Kelvin yet) and common/config_params.cpp (PARAM_CFG_BOOL and PARAM_CFG_DOUBLE reading).

use std::path::Path;

use super::user_settings_dir;

const FILE_NAME: &str = "kicad_advanced";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AdvancedConfig {
    pub draw_bounding_boxes: bool,
    pub extra_zone_display_modes: bool,
    pub pcb_selection_visibility_ratio: f64,
    pub enable_lib_with_text: bool,
    pub enable_lib_dir: bool,
    pub enable_pcb_design_blocks: bool,
    pub enable_extension_snaps: bool,
    pub extension_snap_timeout_ms: u32,
    pub extension_snap_activate_on_hover: bool,
    pub enable_snap_anchors_debug: bool,
    pub import_skip_layer_mapping: bool,
    pub use_3d_connexion_driver: bool,
}

impl Default for AdvancedConfig {
    fn default() -> AdvancedConfig {
        AdvancedConfig { draw_bounding_boxes: false, extra_zone_display_modes: false, pcb_selection_visibility_ratio: 1.0, enable_lib_with_text: false, enable_lib_dir: false, enable_pcb_design_blocks: true, enable_extension_snaps: true, extension_snap_timeout_ms: 500, extension_snap_activate_on_hover: true, import_skip_layer_mapping: false, enable_snap_anchors_debug: false, use_3d_connexion_driver: true }
    }
}

pub(super) fn root_entries(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines()
        .map(str::trim)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| !line.starts_with('#') && !line.starts_with(';'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim().trim_matches('"')))
}

impl AdvancedConfig {
    pub fn parse(text: &str) -> AdvancedConfig {
        let defaults = AdvancedConfig::default();
        let read = |key: &str| root_entries(text).filter(|(name, _)| *name == key).map(|(_, value)| value).last();
        let read_bool = |key: &str, default: bool| read(key).and_then(|value| value.parse::<i64>().ok()).map_or(default, |value| value != 0);
        let read_double = |key: &str, default: f64, min: f64, max: f64| {
            let value = read(key).and_then(|value| value.parse::<f64>().ok()).unwrap_or(default);
            if value < min || value > max { default } else { value }
        };
        AdvancedConfig {
            draw_bounding_boxes: read_bool("DrawBoundingBoxes", defaults.draw_bounding_boxes),
            extra_zone_display_modes: read_bool("ExtraZoneDisplayModes", defaults.extra_zone_display_modes),
            pcb_selection_visibility_ratio: read_double("PcbSelectionVisibilityRatio", defaults.pcb_selection_visibility_ratio, 0.0, 1.0),
            enable_lib_with_text: read_bool("EnableLibWithText", defaults.enable_lib_with_text),
            enable_lib_dir: read_bool("EnableLibDir", defaults.enable_lib_dir),
            enable_pcb_design_blocks: read_bool("EnablePcbDesignBlocks", defaults.enable_pcb_design_blocks),
            enable_extension_snaps: read_bool("EnableExtensionSnaps", defaults.enable_extension_snaps),
            extension_snap_timeout_ms: read_double("ExtensionSnapTimeoutMs", f64::from(defaults.extension_snap_timeout_ms), 0.0, f64::from(i32::MAX)) as u32,
            extension_snap_activate_on_hover: read_bool("ExtensionSnapActivateOnHover", defaults.extension_snap_activate_on_hover),
            enable_snap_anchors_debug: read_bool("EnableSnapAnchorsDebug", defaults.enable_snap_anchors_debug),
            import_skip_layer_mapping: read_bool("ImportSkipLayerMapping", defaults.import_skip_layer_mapping),
            use_3d_connexion_driver: read_bool("3DConnexionDriver", defaults.use_3d_connexion_driver),
        }
    }

    pub fn load(settings_dir: Option<&Path>) -> AdvancedConfig {
        settings_dir.and_then(|dir| std::fs::read_to_string(dir.join(FILE_NAME)).ok()).map_or_else(AdvancedConfig::default, |text| AdvancedConfig::parse(&text))
    }

    pub fn from_user_settings() -> AdvancedConfig {
        AdvancedConfig::load(user_settings_dir().as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advanced_config_parse_cases() {
        let cases: [(&str, fn()); 3] = [
            ("a_missing_file_and_missing_keys_give_the_defaults", || {
                assert_eq!(AdvancedConfig::load(None), AdvancedConfig::default());
                assert_eq!(AdvancedConfig::load(Some(Path::new("D:/kelvin/no-such-folder"))), AdvancedConfig::default());
                assert_eq!(AdvancedConfig::parse("# nothing\nHyperZoom=1\n"), AdvancedConfig::default());
            }),
            ("the_3dconnexion_driver_is_on_unless_the_file_turns_it_off", || {
                assert!(AdvancedConfig::default().use_3d_connexion_driver);
                assert!(!AdvancedConfig::parse("3DConnexionDriver=0
").use_3d_connexion_driver);
            }),
            ("keys_are_read_as_a_file_config_reads_them", || {
                let text = "# comment\n; comment\nDrawBoundingBoxes = 1\nExtraZoneDisplayModes=0\nPcbSelectionVisibilityRatio=0.25\n[G_3DV_RayTracing]\nDrawBoundingBoxes=0\n";
                let config = AdvancedConfig::parse(text);
                assert_eq!((config.draw_bounding_boxes, config.extra_zone_display_modes, config.pcb_selection_visibility_ratio), (true, false, 0.25), "a key inside a group is not a key of the root");
                assert!(AdvancedConfig::parse("DrawBoundingBoxes=7").draw_bounding_boxes, "a bool is an integer and any value but 0 is true");
                assert!(!AdvancedConfig::parse("DrawBoundingBoxes=true").draw_bounding_boxes, "a word is not an integer: the default stays");
                assert_eq!(AdvancedConfig::parse("PcbSelectionVisibilityRatio=1.5").pcb_selection_visibility_ratio, 1.0, "a value out of range gives the default");
                assert_eq!(AdvancedConfig::parse("PcbSelectionVisibilityRatio=-0.1").pcb_selection_visibility_ratio, 1.0);
                let libraries = AdvancedConfig::parse("EnableLibWithText=1
EnableLibDir=1");
                assert!(libraries.enable_lib_with_text && libraries.enable_lib_dir && !AdvancedConfig::default().enable_lib_dir);
                assert!(AdvancedConfig::default().enable_pcb_design_blocks && !AdvancedConfig::parse("EnablePcbDesignBlocks=0").enable_pcb_design_blocks);
                let stock = AdvancedConfig::default();
                assert!(stock.enable_extension_snaps && stock.extension_snap_activate_on_hover && stock.extension_snap_timeout_ms == 500);
                let changed = AdvancedConfig::parse("EnableExtensionSnaps=0\nExtensionSnapTimeoutMs=120\nExtensionSnapActivateOnHover=0\nEnableSnapAnchorsDebug=1");
                assert!(changed.enable_snap_anchors_debug && !stock.enable_snap_anchors_debug);
                assert!(!changed.enable_extension_snaps && !changed.extension_snap_activate_on_hover && changed.extension_snap_timeout_ms == 120);
                assert!(!stock.import_skip_layer_mapping && AdvancedConfig::parse("ImportSkipLayerMapping=1").import_skip_layer_mapping);
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
