// Port of KiCad 10.0.8 common/advanced_config.cpp (the 89 entries of ADVANCED_CFG::loadSettings with their defaults and ranges, ADVANCED_CFG::Save), common/config_params.cpp (PARAM_CFG_INT, PARAM_CFG_BOOL, PARAM_CFG_DOUBLE and PARAM_CFG_WXSTRING reading and writing, ConfigBaseWriteDouble) and kicad/dialogs/dialog_edit_cfg.cpp (paramValueString, paramDefaultString, writeParam).

use std::path::Path;

use super::advanced_config::root_entries;
use crate::libeval::units::format_g;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bool,
    Int,
    Double,
    Text,
}

#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pub key: &'static str,
    pub kind: Kind,
    pub default: &'static str,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

pub static ENTRIES: [Entry; 89] = [
    Entry { key: "ExtraFillMargin", kind: Kind::Double, default: "0.0005", min: Some(0.0), max: Some(1.0) },
    Entry { key: "EnableCreepageSlot", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "DRCEpsilon", kind: Kind::Double, default: "0.0005", min: Some(0.0), max: Some(1.0) },
    Entry { key: "DRCSliverWidthTolerance", kind: Kind::Double, default: "0.08", min: Some(0.01), max: Some(0.25) },
    Entry { key: "DRCSliverMinimumLength", kind: Kind::Double, default: "0.0008", min: Some(1e-09), max: Some(10.0) },
    Entry { key: "DRCSliverAngleTolerance", kind: Kind::Double, default: "20.0", min: Some(1.0), max: Some(90.0) },
    Entry { key: "HoleWallPlatingThickness", kind: Kind::Double, default: "0.02", min: Some(0.0), max: Some(1.0) },
    Entry { key: "CoroutineStackSize", kind: Kind::Int, default: "1048576", min: Some(131072.0), max: Some(16777216.0) },
    Entry { key: "UpdateUIEventInterval", kind: Kind::Int, default: "50", min: Some(-1.0), max: Some(100000.0) },
    Entry { key: "ShowRouterDebugGraphics", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "EnableRouterDump", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "HyperZoom", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "CompactSave", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "DrawArcAccuracy", kind: Kind::Double, default: "10.0", min: Some(0.0), max: Some(100000.0) },
    Entry { key: "DrawArcCenterStartEndMaxAngle", kind: Kind::Double, default: "50.0", min: Some(0.0), max: Some(100000.0) },
    Entry { key: "MaxTangentTrackAngleDeviation", kind: Kind::Double, default: "1.0", min: Some(0.0), max: Some(90.0) },
    Entry { key: "MaxTrackLengthToKeep", kind: Kind::Double, default: "0.0005", min: Some(0.0), max: Some(1.0) },
    Entry { key: "ExtraZoneDisplayModes", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "StrokeTriangulation", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "MinPlotPenWidth", kind: Kind::Double, default: "0.0212", min: Some(0.0), max: Some(1.0) },
    Entry { key: "DebugZoneFiller", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "DebugPDFWriter", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "PDFStrokeFontWidthFactor", kind: Kind::Double, default: "0.12", min: None, max: None },
    Entry { key: "PDFStrokeFontXOffset", kind: Kind::Double, default: "0.1", min: None, max: None },
    Entry { key: "PDFStrokeFontYOffset", kind: Kind::Double, default: "0.35", min: None, max: None },
    Entry { key: "PDFStrokeFontBoldMultiplier", kind: Kind::Double, default: "1.8", min: None, max: None },
    Entry { key: "PDFStrokeFontKerningFactor", kind: Kind::Double, default: "1.0", min: None, max: None },
    Entry { key: "UsePdfPrint", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "SmallDrillMarkSize", kind: Kind::Double, default: "0.35", min: Some(0.0), max: Some(3.0) },
    Entry { key: "HotkeysDumper", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "DrawBoundingBoxes", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "GLSwapCopy", kind: Kind::Bool, default: "true", min: None, max: None },
    Entry { key: "ShowPcbnewExportNetlist", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "Skip3DModelFileCache", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "Skip3DModelMemoryCache", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "HideVersionFromTitle", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "ShowEventCounters", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "AllowManualCanvasScale", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "V3DRT_BevelHeight_um", kind: Kind::Int, default: "30", min: Some(0.0), max: Some(2147483647.0) },
    Entry { key: "V3DRT_BevelExtentFactor", kind: Kind::Double, default: "0.0625", min: Some(0.0), max: Some(100.0) },
    Entry { key: "3DConnexionDriver", kind: Kind::Bool, default: "true", min: None, max: None },
    Entry { key: "IncrementalConnectivity", kind: Kind::Bool, default: "true", min: None, max: None },
    Entry { key: "DisambiguationTime", kind: Kind::Int, default: "500", min: Some(50.0), max: Some(10000.0) },
    Entry { key: "EnablePcbDesignBlocks", kind: Kind::Bool, default: "true", min: None, max: None },
    Entry { key: "EnableGenerators", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "EnableAPILogging", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "EnableLibWithText", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "EnableLibDir", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "PcbSelectionVisibilityRatio", kind: Kind::Double, default: "1.0", min: Some(0.0), max: Some(1.0) },
    Entry { key: "FontErrorSize", kind: Kind::Double, default: "2.0", min: Some(0.01), max: Some(100.0) },
    Entry { key: "OcePluginLinearDeflection", kind: Kind::Double, default: "0.14", min: Some(0.01), max: Some(1.0) },
    Entry { key: "OcePluginAngularDeflection", kind: Kind::Double, default: "30.0", min: Some(0.01), max: Some(360.0) },
    Entry { key: "TriangulateSimplificationLevel", kind: Kind::Int, default: "50", min: Some(5.0), max: Some(1000.0) },
    Entry { key: "TriangulateMinimumArea", kind: Kind::Int, default: "1000", min: Some(25.0), max: Some(100000.0) },
    Entry { key: "EnableCacheFriendlyFracture", kind: Kind::Bool, default: "true", min: None, max: None },
    Entry { key: "MaxFileSystemWatchers", kind: Kind::Int, default: "16384", min: Some(0.0), max: Some(2147483647.0) },
    Entry { key: "MinorSchematicGraphSize", kind: Kind::Int, default: "10000", min: Some(0.0), max: Some(2147483647.0) },
    Entry { key: "ResolveTextRecursionDepth", kind: Kind::Int, default: "6", min: Some(0.0), max: Some(10.0) },
    Entry { key: "EnableExtensionSnaps", kind: Kind::Bool, default: "true", min: None, max: None },
    Entry { key: "ExtensionSnapTimeoutMs", kind: Kind::Int, default: "500", min: Some(0.0), max: None },
    Entry { key: "ExtensionSnapActivateOnHover", kind: Kind::Bool, default: "true", min: None, max: None },
    Entry { key: "EnableSnapAnchorsDebug", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "SnapHysteresis", kind: Kind::Int, default: "5", min: Some(0.0), max: Some(100.0) },
    Entry { key: "SnapToAnchorMargin", kind: Kind::Double, default: "1.1", min: Some(1.0), max: Some(2.0) },
    Entry { key: "MinParallelAngle", kind: Kind::Double, default: "0.001", min: Some(0.0), max: Some(45.0) },
    Entry { key: "HoleWallPaintingMultiplier", kind: Kind::Double, default: "1.5", min: Some(0.1), max: Some(100.0) },
    Entry { key: "MsgPanelShowUuids", kind: Kind::Int, default: "0", min: None, max: None },
    Entry { key: "MaximumThreads", kind: Kind::Int, default: "0", min: Some(0.0), max: Some(500.0) },
    Entry { key: "NetInspectorBulkUpdateOptimisationThreshold", kind: Kind::Int, default: "100", min: Some(0.0), max: Some(1000.0) },
    Entry { key: "ExcludeFromSimulationLineWidth", kind: Kind::Int, default: "25", min: Some(1.0), max: Some(100.0) },
    Entry { key: "SimulatorMultiRunCombinationLimit", kind: Kind::Int, default: "12", min: Some(1.0), max: Some(100.0) },
    Entry { key: "GitIconRefreshInterval", kind: Kind::Int, default: "10000", min: Some(0.0), max: Some(100000.0) },
    Entry { key: "MaxPastedTextLength", kind: Kind::Int, default: "100", min: Some(0.0), max: Some(100000.0) },
    Entry { key: "PNSProcessClusterTimeout", kind: Kind::Int, default: "100", min: Some(10.0), max: Some(10000.0) },
    Entry { key: "FollowBranchTimeoutMs", kind: Kind::Int, default: "500", min: Some(50.0), max: Some(5000.0) },
    Entry { key: "ImportSkipComponentBodies", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "ImportSkipLayerMapping", kind: Kind::Bool, default: "false", min: None, max: None },
    Entry { key: "ScreenDPI", kind: Kind::Int, default: "91", min: Some(50.0), max: Some(500.0) },
    Entry { key: "EnableUseAuiPerspective", kind: Kind::Bool, default: "true", min: None, max: None },
    Entry { key: "HistoryLockStaleTimeout", kind: Kind::Int, default: "300", min: Some(10.0), max: Some(86400.0) },
    Entry { key: "ZoneFillIterativeRefill", kind: Kind::Bool, default: "true", min: None, max: None },
    Entry { key: "PadsPcbTextHeightScale", kind: Kind::Double, default: "0.69", min: Some(0.1), max: Some(1.0) },
    Entry { key: "PadsPcbTextWidthScale", kind: Kind::Double, default: "0.64", min: Some(0.1), max: Some(1.0) },
    Entry { key: "PadsSchTextHeightScale", kind: Kind::Double, default: "0.5", min: Some(0.1), max: Some(1.0) },
    Entry { key: "PadsSchTextWidthScale", kind: Kind::Double, default: "0.46", min: Some(0.1), max: Some(1.0) },
    Entry { key: "PadsTextAnchorOffsetNm", kind: Kind::Int, default: "350000", min: Some(0.0), max: Some(1000000.0) },
    Entry { key: "PcbImportMinObjectSizeNm", kind: Kind::Int, default: "1000", min: Some(100.0), max: Some(1000000.0) },
    Entry { key: "EagleImportFieldsCanAutoplace", kind: Kind::Bool, default: "true", min: None, max: None },
    Entry { key: "TraceMasks", kind: Kind::Text, default: "", min: None, max: None },
];

const FILE_NAME: &str = "kicad_advanced";

#[derive(Debug, Clone, PartialEq)]
pub struct AdvancedEntries {
    values: Vec<String>,
}

fn shown_double(value: f64) -> String {
    format_g(value, 6)
}

fn is_true(text: &str) -> bool {
    matches!(text.to_ascii_lowercase().as_str(), "true" | "yes" | "1")
}

impl Entry {
    pub fn default_text(&self) -> String {
        match self.kind {
            Kind::Double => shown_double(self.default.parse().unwrap_or_default()),
            _ => self.default.to_owned(),
        }
    }

    fn read(&self, file_value: Option<&str>) -> String {
        let default = self.default_text();
        let Some(raw) = file_value else { return default };
        match self.kind {
            Kind::Bool => raw.parse::<i64>().map_or(default, |value| (value != 0).to_string()),
            Kind::Int => match raw.parse::<i64>() {
                Ok(value) if self.min.is_none_or(|min| value as f64 >= min) && self.max.is_none_or(|max| value as f64 <= max) => value.to_string(),
                _ => default,
            },
            Kind::Double => match raw.parse::<f64>() {
                Ok(value) if self.min.is_none_or(|min| value >= min) && self.max.is_none_or(|max| value <= max) => shown_double(value),
                _ => default,
            },
            Kind::Text => raw.to_owned(),
        }
    }

    fn written(&self, value: &str) -> String {
        match self.kind {
            Kind::Bool => if is_true(value) { "1" } else { "0" }.to_owned(),
            Kind::Int => value.trim().parse::<i32>().unwrap_or_default().to_string(),
            Kind::Double => format_g(value.trim().parse().unwrap_or_default(), 16),
            Kind::Text => value.to_owned(),
        }
    }
}

impl AdvancedEntries {
    pub fn parse(text: &str) -> AdvancedEntries {
        let values = ENTRIES.iter().map(|entry| entry.read(root_entries(text).filter(|(name, _)| *name == entry.key).map(|(_, value)| value).last())).collect();
        AdvancedEntries { values }
    }

    pub fn load(settings_dir: Option<&Path>) -> AdvancedEntries {
        AdvancedEntries::parse(&settings_dir.and_then(|dir| std::fs::read_to_string(dir.join(FILE_NAME)).ok()).unwrap_or_default())
    }

    pub fn value(&self, key: &str) -> Option<&str> {
        ENTRIES.iter().position(|entry| entry.key == key).map(|at| self.values[at].as_str())
    }

    pub fn is_extant(&self, key: &str) -> bool {
        ENTRIES.iter().position(|entry| entry.key == key).is_some_and(|at| self.values[at] != ENTRIES[at].default_text())
    }

    pub fn set(&mut self, key: &str, value: &str) {
        let Some(at) = ENTRIES.iter().position(|entry| entry.key == key) else { return };
        self.values[at] = match ENTRIES[at].kind {
            Kind::Bool => is_true(value).to_string(),
            Kind::Int => value.trim().parse::<i32>().unwrap_or_default().to_string(),
            Kind::Double => shown_double(value.trim().parse().unwrap_or_default()),
            Kind::Text => value.to_owned(),
        };
    }

    pub fn reset(&mut self, key: &str) {
        if let Some(at) = ENTRIES.iter().position(|entry| entry.key == key) {
            self.values[at] = ENTRIES[at].default_text();
        }
    }

    pub fn text_for(&self, existing: &str) -> String {
        let mut lines: Vec<String> = existing.lines().map(str::to_owned).collect();
        let root_end = lines.iter().position(|line| line.trim().starts_with('[')).unwrap_or(lines.len());
        let mut insert_at = lines[..root_end].iter().rposition(|line| !line.trim().is_empty()).map_or(0, |at| at + 1);
        for (entry, value) in ENTRIES.iter().zip(&self.values) {
            let line = format!("{}={}", entry.key, entry.written(value));
            let current = lines[..root_end].iter().position(|line| !line.trim_start().starts_with(['#', ';']) && line.split_once('=').is_some_and(|(name, _)| name.trim() == entry.key));
            match current {
                Some(at) => lines[at] = line,
                None => {
                    lines.insert(insert_at, line);
                    insert_at += 1;
                }
            }
        }
        let mut text = lines.join("\n");
        text.push('\n');
        text
    }

    pub fn save(&self, settings_dir: &Path) -> std::io::Result<()> {
        let path = settings_dir.join(FILE_NAME);
        let existing = std::fs::read_to_string(&path).unwrap_or_default();
        std::fs::create_dir_all(settings_dir)?;
        std::fs::write(path, self.text_for(&existing))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_writes_every_entry_keeps_the_other_lines_and_a_reload_gives_the_same_values() {
        let mut entries = AdvancedEntries::parse("# my notes\nHyperZoom=0\nUnknownKey=5\n[Group]\nHyperZoom=1\n");
        entries.set("HyperZoom", "yes");
        entries.set("DRCEpsilon", "0.25");
        entries.set("ScreenDPI", "120");
        entries.set("EnableCreepageSlot", "garbage");
        let text = entries.text_for("# my notes\nHyperZoom=0\nUnknownKey=5\n[Group]\nHyperZoom=1\n");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "# my notes");
        assert!(lines.contains(&"HyperZoom=1") && lines.contains(&"UnknownKey=5") && lines.contains(&"DRCEpsilon=0.25") && lines.contains(&"ScreenDPI=120") && lines.contains(&"EnableCreepageSlot=0"));
        assert_eq!(lines.iter().filter(|line| line.contains('=')).count(), 89 + 2, "the 89 entries, the unknown key and the key of the group");
        let group = lines.iter().position(|line| *line == "[Group]").unwrap();
        assert!(lines[..group].contains(&"DRCEpsilon=0.25"), "new keys go in the root part of the file");
        assert_eq!(AdvancedEntries::parse(&text), entries);
        entries.reset("DRCEpsilon");
        assert_eq!(entries.value("DRCEpsilon"), Some("0.0005"));
    }

}
