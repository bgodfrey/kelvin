// Port of KiCad 10.0.8 pcbnew/menubar_pcb_editor.cpp, pcbnew/menubar_footprint_editor.cpp, eeschema/menubar.cpp and eeschema/symbol_editor/menubar_symbol_editor.cpp, with EDA_BASE_FRAME::AddStandardHelpMenu.

use kelvin_engine::action::find_action;
use kelvin_engine::i18n::DEFAULT_LABEL;
use super::super::keymap::{Action, Preset, kicad_caps};
use super::super::{State, View};
use super::menu::{Pick, Row, target_of};
use super::{Group, Hit, Target, disabled};

#[derive(Clone, Copy)]
pub enum Item {
    A(&'static str),
    L(&'static str, &'static str),
    S(&'static str, &'static [Item]),
    Sep,
    Close,
    Language,
    Plugins,
    Layouts,
    ViewAsPng,
}

use Item::*;
pub(in crate::shell) mod manager;
mod help;
use help::HELP;
pub struct Menu(pub &'static str, pub &'static [Item]);

pub const STEP: &str = " \u{203a} ";

pub const BOARD: &[Menu] = &[
    Menu(
        "File",
        &[
            A("common.Control.new"),
            A("common.Control.open"),
            A("pcbnew.EditorControl.appendBoard"),
            Sep,
            A("common.Control.save"),
            A("common.Control.saveAs"),
            A("common.Control.saveCopy"),
            Layouts,
            A("common.Control.revert"),
            Sep,
            A("pcbnew.EditorControl.rescueAutosave"),
            Sep,
            S(
                "Import",
                &[
                    L("pcbnew.EditorControl.importNetlist", "Netlist..."),
                    L("pcbnew.EditorControl.importSpecctraSession", "Specctra Session..."),
                    L("pcbnew.InteractiveDrawing.placeImportedGraphics", "Graphics..."),
                    A("pcbnew.EditorControl.openNonKicadBoard"),
                ],
            ),
            S(
                "Export",
                &[
                    L("pcbnew.EditorControl.exportSpecctraDSN", "Specctra DSN..."),
                    L("pcbnew.EditorControl.exportGenCAD", "GenCAD..."),
                    L("pcbnew.EditorControl.exportVRML", "VRML..."),
                    L("pcbnew.EditorControl.exportIDF", "IDFv3..."),
                    L("pcbnew.EditorControl.exportSTEP", "STEP/GLB/BREP/XAO/PLY/STL..."),
                    L("pcbnew.EditorControl.exportFootprintAssociations", "Footprint Association (.cmp) File..."),
                    L("pcbnew.EditorControl.exportHyperlynx", "Hyperlynx..."),
                    Sep,
                    L("pcbnew.EditorControl.exportFootprints", "Footprints..."),
                ],
            ),
            S(
                "Fabrication Outputs",
                &[
                    A("pcbnew.EditorControl.generateGerbers"),
                    A("pcbnew.EditorControl.generateDrillFiles"),
                    A("pcbnew.EditorControl.generateIPC2581File"),
                    A("pcbnew.EditorControl.generateODBPPFile"),
                    A("pcbnew.EditorControl.generatePosFile"),
                    A("pcbnew.EditorControl.generateReportFile"),
                    A("pcbnew.EditorControl.generateD356File"),
                    A("pcbnew.EditorControl.generateBOM"), A("kelvin.Export.allVersions"),
                ],
            ),
            Sep,
            A("pcbnew.EditorControl.boardSetup"),
            Sep,
            A("common.Control.pageSettings"),
            A("common.Control.print"),
            A("common.Control.plot"),
            Sep,
            Close,
        ],
    ),
    Menu(
        "Edit",
        &[
            A("common.Interactive.undo"),
            A("common.Interactive.redo"),
            Sep,
            A("common.Interactive.cut"),
            A("common.Interactive.copy"),
            A("common.Interactive.paste"),
            A("common.Interactive.pasteSpecial"),
            A("common.Interactive.delete"),
            Sep,
            S("Select", &[A("common.Interactive.selectAll"), A("common.Interactive.unselectAll")]),
            Sep,
            A("common.Interactive.find"),
            Sep,
            A("pcbnew.GlobalEdit.editTracksAndVias"),
            A("pcbnew.GlobalEdit.editTextAndGraphics"),
            A("pcbnew.GlobalEdit.editTeardrops"),
            A("pcbnew.GlobalEdit.changeFootprints"),
            A("pcbnew.GlobalEdit.swapLayers"),
            A("common.Control.editGridOrigin"),
            Sep,
            A("pcbnew.ZoneFiller.zoneFillAll"),
            A("pcbnew.ZoneFiller.zoneUnfillAll"),
            A("pcbnew.Generator.showManager"),
            A("pcbnew.Generator.regenerateAllTuning"),
            Sep,
            A("common.Interactive.deleteTool"),
            A("pcbnew.GlobalEdit.globalDeletions"),
        ],
    ),
    Menu(
        "View",
        &[
            S(
                "Panels",
                &[
                    A("kelvin.Shell.showSidebar"), A("kelvin.Shell.projectFiles"),
                    L("common.Control.showProperties", "Show Inspector"),
                    A("kelvin.Shell.showBottomPanel"),
                    A("common.Control.showProperties"),
                    A("common.Interactive.search"),
                    A("pcbnew.Control.showLayersManager"),
                    A("pcbnew.Control.showNetInspector"),
                    L("pcbnew.PcbDesignBlockControl.showDesignBlockPanel", "Design Blocks"),
                ],
            ),
            Sep,
            A("common.Control.showFootprintBrowser"),
            A("common.Control.show3DViewer"), S("Split View", &split::SPLIT_MENU),
            Sep,
            A("common.Control.zoomInCenter"),
            A("common.Control.zoomOutCenter"),
            A("common.Control.zoomFitScreen"),
            A("common.Control.zoomFitObjects"),
            A("common.Control.zoomFitSelection"),
            A("common.Control.zoomTool"),
            A("common.Control.zoomRedraw"),
            Sep,
            S(
                "Drawing Mode",
                &[
                    A("pcbnew.Control.zoneDisplayEnable"),
                    A("pcbnew.Control.zoneDisplayDisable"),
                    A("pcbnew.Control.zoneDisplayOutlines"),
                    A("pcbnew.Control.zoneDisplayTesselation"),
                    Sep,
                    A("pcbnew.Control.padDisplayMode"),
                    A("pcbnew.Control.viaDisplayMode"),
                    A("pcbnew.Control.trackDisplayMode"),
                    Sep,
                    A("pcbnew.Control.graphicOutlines"),
                    A("pcbnew.Control.textOutlines"),
                ],
            ),
            S("Contrast Mode", &[A("common.Control.highContrastMode"), A("pcbnew.Control.layerAlphaDec"), A("pcbnew.Control.layerAlphaInc")]),
            A("pcbnew.Control.flipBoard"), S("Focus Lenses", &focus::FOCUS_MENU),
        ],
    ),
    Menu(
        "Place",
        &[
            A("pcbnew.EditorControl.placeFootprint"),
            A("pcbnew.InteractiveDrawing.via"),
            A("pcbnew.InteractiveDrawing.zone"),
            A("pcbnew.InteractiveDrawing.ruleArea"),
            S(
                "Draw Microwave Shapes",
                &[
                    A("pcbnew.MicrowaveTool.createLine"),
                    A("pcbnew.MicrowaveTool.createGap"),
                    A("pcbnew.MicrowaveTool.createStub"),
                    A("pcbnew.MicrowaveTool.createStubArc"),
                    A("pcbnew.MicrowaveTool.createFunctionShape"),
                ],
            ),
            Sep,
            A("pcbnew.InteractiveDrawing.line"),
            A("pcbnew.InteractiveDrawing.arc"),
            A("pcbnew.InteractiveDrawing.rectangle"),
            A("pcbnew.InteractiveDrawing.circle"),
            A("pcbnew.InteractiveDrawing.graphicPolygon"),
            A("pcbnew.InteractiveDrawing.bezier"),
            A("pcbnew.InteractiveDrawing.placeReferenceImage"),
            A("pcbnew.InteractiveDrawing.text"),
            A("pcbnew.InteractiveDrawing.textbox"),
            A("pcbnew.InteractiveDrawing.drawTable"),
            A("pcbnew.InteractiveDrawing.placePoint"),
            A("pcbnew.InteractiveDrawing.barcode"),
            Sep,
            S(
                "Draw Dimensions",
                &[
                    A("pcbnew.InteractiveDrawing.orthogonalDimension"),
                    A("pcbnew.InteractiveDrawing.alignedDimension"),
                    A("pcbnew.InteractiveDrawing.centerDimension"),
                    A("pcbnew.InteractiveDrawing.radialDimension"),
                    A("pcbnew.InteractiveDrawing.leader"),
                ],
            ),
            Sep,
            A("pcbnew.InteractiveDrawing.placeCharacteristics"),
            A("pcbnew.InteractiveDrawing.placeStackup"),
            Sep,
            A("pcbnew.EditorControl.drillOrigin"),
            A("pcbnew.EditorControl.drillResetOrigin"),
            A("common.Control.gridSetOrigin"),
            A("common.Control.gridResetOrigin"),
            Sep,
            S("Auto-Place Footprints", &[A("pcbnew.Autoplacer.autoplaceOffboard"), A("pcbnew.Autoplacer.autoplaceSelected")]),
        ],
    ),
    Menu(
        "Route",
        &[
            A("pcbnew.InteractiveRouter.SelectLayerPair"),
            Sep,
            A("pcbnew.InteractiveRouter.SingleTrack"),
            A("pcbnew.InteractiveRouter.DiffPair"),
            Sep,
            A("pcbnew.LengthTuner.TuneSingleTrack"),
            A("pcbnew.LengthTuner.TuneDiffPair"),
            A("pcbnew.LengthTuner.TuneDiffPairSkew"),
            Sep,
            A("pcbnew.InteractiveRouter.SettingsDialog"),
        ],
    ),
    Menu(
        "Inspect",
        &[
            A("pcbnew.InspectionTool.ShowBoardStatistics"),
            A("common.Interactive.measureTool"),
            Sep,
            A("pcbnew.DRCTool.runDRC"),
            A("common.Checker.prevMarker"),
            A("common.Checker.nextMarker"),
            A("common.Checker.excludeMarker"),
            Sep,
            A("pcbnew.InspectionTool.InspectClearance"),
            A("pcbnew.InspectionTool.InspectConstraints"),
            A("pcbnew.InspectionTool.ShowFootprintAssociations"),
            A("pcbnew.InspectionTool.DiffFootprint"), A("kelvin.View.compareVersions"),
        ],
    ),
    Menu(
        "Tools",
        &[
            A("common.Control.updatePcbFromSchematic"),
            A("pcbnew.EditorControl.showEeschema"),
            A("common.Control.showProjectManager"),
            A("common.Control.showCalculatorTools"),
            A(MULTI_BOARD),
            Sep,
            A("pcbnew.DRETool.drcRuleEditor"),
            Sep,
            A("common.Control.showFootprintEditor"),
            A("pcbnew.GlobalEdit.updateFootprints"),
            A("pcbnew.GlobalEdit.migrate3DModels"),
            Sep,
            A("pcbnew.Control.zonesManager"),
            Sep,
            A("pcbnew.GlobalEdit.cleanupTracksAndVias"),
            A("pcbnew.GlobalEdit.removeUnusedPads"),
            A("pcbnew.GlobalEdit.cleanupGraphics"),
            A("pcbnew.Control.repairBoard"),
            Sep,
            A("pcbnew.EditorControl.collect3DModels"),
            Sep,
            A("pcbnew.ReannotateTool.ShowReannotateDialog"),
            A("common.Control.updateSchematicFromPCB"),
            Sep,
            A("pcbnew.Control.showPythonConsole"),
            S("Multi-Channel", &[A("pcbnew.Multichannel.generatePlacementRuleAreas"), A("pcbnew.Multichannel.repeatLayout")]),
            Sep,
            S("External Plugins", &[A("common.API.pluginsReload"), A("pcbnew.ScriptingTool.pluginsShowFolder"), Sep, Plugins]),
        ],
    ),
    Menu(
        "Preferences",
        &[
            A("common.SuiteControl.configurePaths"),
            A("common.SuiteControl.showFootprintLibTable"),
            A("common.SuiteControl.showDesignBLockLibTable"),
            A("common.SuiteControl.openPreferences"),
            Sep,
            Language,
        ],
    ),
    HELP,
];

pub const SCHEMATIC: &[Menu] = &[
    Menu(
        "File",
        &[
            A("common.Control.new"),
            A("common.Control.open"),
            Sep,
            A("common.Control.save"),
            A("common.Control.saveAs"),
            A("eeschema.EditorControl.saveCurrSheetCopyAs"),
            A("common.Control.revert"),
            Sep,
            S(
                "Import",
                &[
                    L("eeschema.EditorControl.importNonKicadSchematic", "Non-KiCad Schematic..."),
                    L("eeschema.EditorControl.importFPAssignments", "Footprint Assignments..."),
                    L("eeschema.EditorControl.importGraphics", "Graphics..."),
                ],
            ),
            S(
                "Export",
                &[
                    L("eeschema.EditorControl.drawSheetOnClipboard", "Drawing to Clipboard"),
                    L("eeschema.EditorControl.exportNetlist", "Netlist..."),
                    L("eeschema.EditorControl.exportSymbolsToLibrary", "Symbols..."),
                ],
            ),
            Sep,
            A("eeschema.EditorControl.schematicSetup"),
            Sep,
            A("common.Control.pageSettings"),
            A("common.Control.print"),
            A("common.Control.plot"),
            Sep,
            Close,
        ],
    ),
    Menu(
        "Edit",
        &[
            A("common.Interactive.undo"),
            A("common.Interactive.redo"),
            Sep,
            A("common.Interactive.cut"),
            A("common.Interactive.copy"),
            A("common.Interactive.copyAsText"),
            A("common.Interactive.paste"),
            A("common.Interactive.pasteSpecial"),
            A("common.Interactive.delete"),
            Sep,
            A("common.Interactive.selectAll"),
            A("common.Interactive.unselectAll"),
            Sep,
            A("common.Interactive.find"),
            A("common.Interactive.findAndReplace"),
            Sep,
            A("common.Interactive.deleteTool"),
            A("eeschema.InteractiveEdit.editTextAndGraphics"),
            A("eeschema.InteractiveEdit.changeSymbols"),
            A("eeschema.EditorControl.editPageNumber"),
            S(
                "Attributes",
                &[
                    A("eeschema.EditorControl.setExcludeFromSimulation"),
                    A("eeschema.EditorControl.setExcludeFromBOM"),
                    A("eeschema.EditorControl.setExcludeFromBoard"),
                    A("eeschema.EditorControl.setExcludeFromPosFiles"),
                    A("eeschema.EditorControl.setDNP"),
                ],
            ),
        ],
    ),
    Menu(
        "View",
        &[
            S(
                "Panels",
                &[
                    A("kelvin.Shell.showSidebar"), A("kelvin.Shell.projectFiles"),
                    L("common.Control.showProperties", "Show Inspector"),
                    A("kelvin.Shell.showBottomPanel"),
                    A("common.Control.showProperties"),
                    A("common.Interactive.search"),
                    A("eeschema.EditorTool.showHierarchy"),
                    A("eeschema.EditorControl.showNetNavigator"),
                    A("eeschema.SchDesignBlockControl.showDesignBlockPanel"),
                    L("eeschema.RemoteSymbols.showPanel", "Remote Symbols"),
                ],
            ),
            Sep,
            A("common.Control.showSymbolBrowser"), S("Split View", &split::SPLIT_MENU),
            Sep,
            A("common.Control.zoomInCenter"),
            A("common.Control.zoomOutCenter"),
            A("common.Control.zoomFitScreen"),
            A("common.Control.zoomFitObjects"),
            A("common.Control.zoomFitSelection"),
            A("common.Control.zoomTool"),
            A("common.Control.zoomRedraw"),
            Sep,
            A("eeschema.NavigateTool.back"),
            A("eeschema.NavigateTool.up"),
            A("eeschema.NavigateTool.forward"),
            A("eeschema.NavigateTool.previous"),
            A("eeschema.NavigateTool.next"),
            Sep,
            A("eeschema.EditorControl.showHiddenPins"),
            A("eeschema.EditorControl.showHiddenFields"),
            A("eeschema.EditorControl.showDirectiveLabels"),
            A("eeschema.EditorControl.showERCErrors"),
            A("eeschema.EditorControl.showERCWarnings"),
            A("eeschema.EditorControl.showERCExclusions"),
            A("eeschema.EditorControl.markSimExclusions"),
            A("eeschema.EditorControl.showOperatingPointVoltages"),
            A("eeschema.EditorControl.showOperatingPointCurrents"),
            A("eeschema.EditorControl.togglePinAltIcons"),
        ],
    ),
    Menu(
        "Place",
        &[
            A("eeschema.InteractiveDrawing.placeSymbol"),
            A("eeschema.InteractiveDrawing.placePowerSymbol"),
            A("eeschema.InteractiveDrawingLineWireBus.drawWires"),
            A("eeschema.InteractiveDrawingLineWireBus.drawBuses"),
            A("eeschema.InteractiveDrawing.placeBusWireEntry"),
            A("eeschema.InteractiveDrawing.placeNoConnect"),
            A("eeschema.InteractiveDrawing.placeJunction"),
            A("eeschema.InteractiveDrawing.placeLabel"),
            A("eeschema.InteractiveDrawing.placeGlobalLabel"),
            A("eeschema.InteractiveDrawing.placeClassLabel"),
            A("eeschema.InteractiveDrawing.drawRuleArea"),
            Sep,
            A("eeschema.InteractiveDrawing.placeHierarchicalLabel"),
            A("eeschema.InteractiveDrawing.drawSheet"),
            A("eeschema.InteractiveDrawing.placeSheetPin"),
            A("eeschema.InteractiveDrawing.syncAllSheetsPins"),
            A("eeschema.InteractiveDrawing.importSheet"),
            Sep,
            A("eeschema.InteractiveDrawing.placeSchematicText"),
            A("eeschema.InteractiveDrawing.drawTextBox"),
            A("eeschema.InteractiveDrawing.drawTable"),
            A("eeschema.InteractiveDrawing.drawRectangle"),
            A("eeschema.InteractiveDrawing.drawCircle"),
            A("eeschema.InteractiveDrawing.drawArc"),
            A("eeschema.InteractiveDrawing.drawBezier"),
            A("eeschema.InteractiveDrawingLineWireBus.drawLines"),
            A("eeschema.InteractiveDrawing.placeImage"),
        ],
    ),
    Menu(
        "Inspect",
        &[
            A("eeschema.InspectionTool.showBusSyntaxHelp"),
            Sep,
            A("eeschema.InspectionTool.runERC"), A("common.Checker.prevMarker"),
            A("common.Checker.nextMarker"),
            A("common.Checker.excludeMarker"),
            Sep,
            A("eeschema.InspectionTool.diffSymbol"), A("kelvin.View.compareVersions"),
            Sep,
            A("eeschema.EditorControl.showSimulator"),
        ],
    ),
    Menu(
        "Tools",
        &[
            A("common.Control.updatePcbFromSchematic"),
            A("eeschema.EditorControl.showPcbNew"),
            A("common.Control.showProjectManager"),
            A("common.Control.showCalculatorTools"),
            A(MULTI_BOARD),
            Sep,
            A("common.Control.showSymbolEditor"),
            A("eeschema.InteractiveEdit.updateSymbols"),
            Sep,
            A("eeschema.EditorControl.rescueSymbols"),
            A("eeschema.EditorControl.remapSymbols"),
            Sep,
            A("eeschema.EditorControl.editSymbolFields"),
            A("eeschema.EditorControl.editSymbolLibraryLinks"),
            Sep,
            A("eeschema.EditorControl.annotate"),
            A("eeschema.EditorControl.incrementAnnotations"),
            Sep,
            A("eeschema.EditorControl.assignFootprints"),
            A("eeschema.EditorControl.generateBOM"),
            A("eeschema.EditorControl.generateBOMLegacy"),
            Sep,
            A("common.Control.updateSchematicFromPCB"),
            Sep,
            S(
                "Variants",
                &[A("eeschema.EditorControl.addVariant"), A("eeschema.EditorControl.removeVariant"), A("eeschema.EditorControl.editVariantDescription")],
            ),
            Sep,
            A("common.API.pluginsReload"),
        ],
    ),
    Menu(
        "Preferences",
        &[
            A("common.SuiteControl.configurePaths"),
            A("common.SuiteControl.showSymbolLibTable"),
            A("common.SuiteControl.showDesignBLockLibTable"),
            A("common.SuiteControl.openPreferences"),
            Sep,
            Language,
        ],
    ),
    HELP,
];

pub const SYMBOL: &[Menu] = &[
    Menu(
        "File",
        &[
            A("common.Control.newLibrary"),
            A("common.Control.addLibrary"),
            A("common.Control.pinLibrary"),
            A("common.Control.unpinLibrary"),
            A("eeschema.SymbolLibraryControl.saveLibraryAs"),
            A("eeschema.SymbolLibraryControl.newSymbol"),
            A("eeschema.EditorControl.editLibSymbolWithSymbolEditor"),
            Sep,
            A("common.Control.save"),
            A("eeschema.SymbolLibraryControl.saveSymbolAs"),
            A("eeschema.SymbolLibraryControl.saveSymbolCopyAs"),
            A("common.Control.saveAll"),
            A("common.Control.revert"),
            Sep,
            S("Import", &[L("eeschema.SymbolLibraryControl.importSymbol", "Symbol..."), L("eeschema.EditorControl.importGraphics", "Graphics...")]),
            S(
                "Export",
                &[
                    L("eeschema.SymbolLibraryControl.exportSymbol", "Symbol..."),
                    L("eeschema.SymbolLibraryControl.exportSymbolView", "View as PNG..."),
                    L("eeschema.SymbolLibraryControl.exportSymbolAsSVG", "Symbol as SVG..."),
                ],
            ),
            Sep,
            A("eeschema.InteractiveEdit.symbolProperties"),
            Sep,
            Close,
        ],
    ),
    Menu(
        "Edit",
        &[
            A("common.Interactive.undo"),
            A("common.Interactive.redo"),
            Sep,
            A("common.Interactive.cut"),
            A("common.Interactive.copy"),
            A("common.Interactive.copyAsText"),
            A("common.Interactive.paste"),
            A("common.Interactive.delete"),
            A("common.Interactive.duplicate"),
            Sep,
            A("common.Interactive.selectAll"),
            A("common.Interactive.unselectAll"),
            Sep,
            A("common.Interactive.find"),
            A("common.Interactive.findAndReplace"),
            Sep,
            A("eeschema.InteractiveEdit.pinTable"),
            A("eeschema.SymbolLibraryControl.toggleSyncedPinsMode"),
            A("eeschema.SymbolLibraryControl.updateSymbolFields"),
        ],
    ),
    Menu(
        "View",
        &[
            S("Panels", &[A("kelvin.Shell.showSidebar"), L("common.Control.showProperties", "Show Inspector"), A("kelvin.Shell.showBottomPanel"), A("common.Control.showProperties"), A("common.Control.showLibraryTree")]),
            A("common.Control.hideLibraryTree"),
            A("common.Control.libraryTreeSearch"),
            Sep,
            A("common.Control.showSymbolBrowser"),
            Sep,
            A("common.Control.zoomInCenter"),
            A("common.Control.zoomOutCenter"),
            A("common.Control.zoomFitScreen"),
            A("common.Control.zoomTool"),
            A("common.Control.zoomRedraw"),
            Sep,
            A("eeschema.SymbolLibraryControl.showHiddenPins"),
            A("eeschema.SymbolLibraryControl.showHiddenFields"),
            A("eeschema.SymbolLibraryControl.showElectricalTypes"),
            A("eeschema.SymbolLibraryControl.showPinNumbers"),
            A("eeschema.EditorControl.togglePinAltIcons"),
            Sep,
            A("eeschema.SymbolLibraryControl.previousSymbol"),
            A("eeschema.SymbolLibraryControl.nextSymbol"),
        ],
    ),
    Menu(
        "Place",
        &[
            A("eeschema.SymbolDrawing.placeSymbolPin"),
            A("eeschema.SymbolDrawing.placeSymbolText"),
            A("eeschema.SymbolDrawing.drawSymbolTextBox"),
            A("eeschema.InteractiveDrawing.drawRectangle"),
            A("eeschema.InteractiveDrawing.drawCircle"),
            A("eeschema.InteractiveDrawing.drawArc"),
            A("eeschema.InteractiveDrawing.drawBezier"),
            A("eeschema.SymbolDrawing.drawSymbolLines"),
            A("eeschema.SymbolDrawing.drawSymbolPolygon"),
        ],
    ),
    Menu("Inspect", &[A("common.Control.showDatasheet"), Sep, A("eeschema.InspectionTool.checkSymbol")]),
    Menu(
        "Preferences",
        &[A("common.SuiteControl.configurePaths"), A("common.SuiteControl.showSymbolLibTable"), A("common.SuiteControl.openPreferences"), Sep, Language],
    ),
    HELP,
];

pub const FOOTPRINT: &[Menu] = &[
    Menu(
        "File",
        &[
            A("common.Control.newLibrary"),
            A("common.Control.addLibrary"),
            A("pcbnew.ModuleEditor.newFootprint"),
            A("pcbnew.ModuleEditor.createFootprint"),
            A("pcbnew.EditorControl.EditLibFpInFpEditor"),
            Sep,
            A("common.Control.save"),
            A("common.Control.saveAs"),
            A("common.Control.revert"),
            Sep,
            S(
                "Import",
                &[L("pcbnew.ModuleEditor.importFootprint", "Footprint..."), L("pcbnew.InteractiveDrawing.placeImportedGraphics", "Graphics...")],
            ),
            S("Export", &[L("pcbnew.ModuleEditor.exportFootprint", "Footprint..."), ViewAsPng]),
            Sep,
            A("pcbnew.ModuleEditor.footprintProperties"),
            Sep,
            A("common.Control.print"),
            Sep,
            Close,
        ],
    ),
    Menu(
        "Edit",
        &[
            A("common.Interactive.undo"),
            A("common.Interactive.redo"),
            Sep,
            A("common.Interactive.cut"),
            A("common.Interactive.copy"),
            A("common.Interactive.paste"),
            A("common.Interactive.delete"),
            A("common.Interactive.duplicate"),
            Sep,
            S("Select", &[A("common.Interactive.selectAll"), A("common.Interactive.unselectAll")]),
            Sep,
            A("pcbnew.GlobalEdit.editTextAndGraphics"),
            A("pcbnew.ModuleEditor.padTable"),
            A("pcbnew.PadTool.defaultPadProperties"),
            A("pcbnew.PadTool.enumeratePads"),
            A("common.Control.editGridOrigin"),
        ],
    ),
    Menu(
        "View",
        &[
            S("Panels", &[A("kelvin.Shell.showSidebar"), L("common.Control.showProperties", "Show Inspector"), A("kelvin.Shell.showBottomPanel"), A("common.Control.showProperties"), A("common.Control.showLibraryTree"), A("pcbnew.Control.showLayersManager")]),
            Sep,
            A("common.Control.showFootprintBrowser"),
            A("common.Control.show3DViewer"),
            Sep,
            A("common.Control.zoomInCenter"),
            A("common.Control.zoomOutCenter"),
            A("common.Control.zoomFitScreen"),
            A("common.Control.zoomTool"),
            A("common.Control.zoomRedraw"),
            Sep,
            S("Drawing Mode", &[A("pcbnew.Control.padDisplayMode"), A("pcbnew.Control.graphicOutlines"), A("pcbnew.Control.textOutlines")]),
            S("Contrast Mode", &[A("common.Control.highContrastMode"), A("pcbnew.Control.layerAlphaDec"), A("pcbnew.Control.layerAlphaInc")]),
            A("pcbnew.Control.flipBoard"),
        ],
    ),
    Menu(
        "Place",
        &[
            A("pcbnew.PadTool.placePad"),
            A("pcbnew.InteractiveDrawing.ruleArea"),
            Sep,
            A("pcbnew.InteractiveDrawing.line"),
            A("pcbnew.InteractiveDrawing.arc"),
            A("pcbnew.InteractiveDrawing.rectangle"),
            A("pcbnew.InteractiveDrawing.circle"),
            A("pcbnew.InteractiveDrawing.graphicPolygon"),
            A("pcbnew.InteractiveDrawing.bezier"),
            A("pcbnew.InteractiveDrawing.placeReferenceImage"),
            A("pcbnew.InteractiveDrawing.text"),
            A("pcbnew.InteractiveDrawing.textbox"),
            A("pcbnew.InteractiveDrawing.drawTable"),
            A("pcbnew.InteractiveDrawing.placePoint"),
            A("pcbnew.InteractiveDrawing.barcode"),
            Sep,
            A("pcbnew.InteractiveDrawing.orthogonalDimension"),
            A("pcbnew.InteractiveDrawing.alignedDimension"),
            A("pcbnew.InteractiveDrawing.centerDimension"),
            A("pcbnew.InteractiveDrawing.radialDimension"),
            A("pcbnew.InteractiveDrawing.leader"),
            Sep,
            A("pcbnew.InteractiveDrawing.setAnchor"),
            A("common.Control.gridSetOrigin"),
            Sep,
            A("common.Control.gridResetOrigin"),
        ],
    ),
    Menu(
        "Inspect",
        &[A("common.Interactive.measureTool"), Sep, A("pcbnew.ModuleEditor.checkFootprint"), Sep, A("common.Control.showDatasheet")],
    ),
    Menu(
        "Tools",
        &[
            A("pcbnew.ModuleEditor.loadFootprintFromBoard"),
            A("pcbnew.ModuleEditor.saveFootprintToBoard"),
            Sep,
            A("pcbnew.GlobalEdit.cleanupGraphics"),
            A("pcbnew.ModuleEditor.repairFootprint"),
        ],
    ),
    Menu(
        "Preferences",
        &[
            A("common.SuiteControl.configurePaths"),
            A("common.SuiteControl.showFootprintLibTable"),
            A("common.SuiteControl.openPreferences"),
            Sep,
            Language,
        ],
    ),
    HELP,
];

const CHECKS: &[&str] = &[
    "3DViewer.Control.noGrid",
    "3DViewer.Control.show10mmGrid",
    "3DViewer.Control.show5mmGrid",
    "3DViewer.Control.show2_5mmGrid",
    "3DViewer.Control.show1mmGrid",
    "3DViewer.Control.showLayersManager",
    "3DViewer.Control.toggleRaytacing",
    "gerbview.Control.flashedDisplayOutlines",
    "gerbview.Control.linesDisplayOutlines",
    "gerbview.Control.polygonsDisplayOutlines",
    "gerbview.Control.dcodeDisplay",
    "gerbview.Control.negativeObjectDisplay",
    "gerbview.Control.toggleForceOpacityMode",
    "gerbview.Control.toggleXORMode",
    "gerbview.Control.flipGerberView",
    "gerbview.Control.toggleLayerManager",
    "common.Control.showProperties",
    "common.Control.toggleGrid",
    "common.Control.togglePolarCoords",
    "common.Control.imperialUnits",
    "common.Control.mils",
    "common.Control.metricUnits",
    "common.Control.showLibraryTree",
    "common.Interactive.search",
    "pcbnew.Control.showLayersManager",
    "pcbnew.Control.showNetInspector",
    "pcbnew.PcbDesignBlockControl.showDesignBlockPanel",
    "pcbnew.Control.zoneDisplayEnable",
    "pcbnew.Control.zoneDisplayDisable",
    "pcbnew.Control.padDisplayMode",
    "pcbnew.Control.viaDisplayMode",
    "pcbnew.Control.trackDisplayMode",
    "pcbnew.Control.graphicOutlines",
    "pcbnew.Control.textOutlines",
    "common.Control.highContrastMode",
    "pcbnew.Control.flipBoard",
    "eeschema.EditorControl.setExcludeFromSimulation",
    "eeschema.EditorControl.setExcludeFromBOM",
    "eeschema.EditorControl.setExcludeFromBoard",
    "eeschema.EditorControl.setExcludeFromPosFiles",
    "eeschema.EditorControl.setDNP",
    "eeschema.EditorTool.showHierarchy",
    "eeschema.EditorControl.showNetNavigator",
    "eeschema.RemoteSymbols.showPanel",
    "eeschema.EditorControl.showHiddenPins",
    "eeschema.EditorControl.showHiddenFields",
    "eeschema.EditorControl.showDirectiveLabels",
    "eeschema.EditorControl.showERCErrors",
    "eeschema.EditorControl.showERCWarnings",
    "eeschema.EditorControl.showERCExclusions",
    "eeschema.EditorControl.markSimExclusions",
    "eeschema.EditorControl.showOperatingPointVoltages",
    "eeschema.EditorControl.showOperatingPointCurrents",
    "eeschema.EditorControl.togglePinAltIcons",
    "eeschema.SymbolLibraryControl.showElectricalTypes",
    "eeschema.SymbolLibraryControl.showPinNumbers",
    "eeschema.SymbolLibraryControl.toggleSyncedPinsMode",
];

pub(in crate::shell) use super::menu::bar::checked;

mod split;
pub(crate) use split::split_rows;
pub const VIEWER3D: &[Menu] = &[
    Menu("File", &[A("3DViewer.Control.exportImage"), Sep, Close]),
    Menu("Edit", &[A("3DViewer.Control.copyToClipboard")]),
    Menu(
        "View",
        &[
            A("common.Control.zoomInCenter"),
            A("common.Control.zoomOutCenter"),
            A("common.Control.zoomFitScreen"),
            A("common.Control.zoomRedraw"),
            Sep,
            S(
                "3D Grid",
                &[
                    A("3DViewer.Control.noGrid"),
                    A("3DViewer.Control.show10mmGrid"),
                    A("3DViewer.Control.show5mmGrid"),
                    A("3DViewer.Control.show2_5mmGrid"),
                    A("3DViewer.Control.show1mmGrid"),
                ],
            ),
            Sep,
            A("3DViewer.Control.viewTop"),
            A("3DViewer.Control.viewBottom"),
            A("3DViewer.Control.viewRight"),
            A("3DViewer.Control.viewLeft"),
            A("3DViewer.Control.viewFront"),
            A("3DViewer.Control.viewBack"),
            Sep,
            S(
                "Rotate Board",
                &[
                    A("3DViewer.Control.rotateXclockwise"),
                    A("3DViewer.Control.rotateXcounterclockwise"),
                    Sep,
                    A("3DViewer.Control.rotateYclockwise"),
                    A("3DViewer.Control.rotateYcounterclockwise"),
                    Sep,
                    A("3DViewer.Control.rotateZclockwise"),
                    A("3DViewer.Control.rotateZcounterclockwise"),
                ],
            ),
            A("3DViewer.Control.flipView"),
            S(
                "Move Board",
                &[A("3DViewer.Control.moveLeft"), A("3DViewer.Control.moveRight"), A("3DViewer.Control.moveUp"), A("3DViewer.Control.moveDown")],
            ),
            Sep,
            A("3DViewer.Control.showLayersManager"),
            Sep,
            A("kelvin.Shell.showSidebar"),
            L("common.Control.showProperties", "Show Inspector"),
            A("kelvin.Shell.showBottomPanel"), S("Split View", &split::SPLIT_MENU),
        ],
    ),
    Menu("Preferences", &[A("3DViewer.Control.toggleRaytacing"), A("common.SuiteControl.openPreferences"), Sep, Language]),
    HELP,
];

pub const GERBVIEW: &[Menu] = &[
    Menu(
        "File",
        &[
            A("gerbview.Control.openAutodetected"),
            A("gerbview.Control.openGerber"),
            A("gerbview.Control.openDrillFile"),
            A("gerbview.Control.openJobFile"),
            A("gerbview.Control.openZipFile"),
            Sep,
            A("gerbview.Control.clearAllLayers"),
            A("gerbview.Control.reloadAllLayers"),
            Sep,
            A("gerbview.Control.exportToPcbnew"),
            Sep,
            A("common.Control.print"),
            Sep,
            Close,
        ],
    ),
    Menu(
        "View",
        &[
            A("common.Control.zoomInCenter"),
            A("common.Control.zoomOutCenter"),
            A("common.Control.zoomFitScreen"),
            A("common.Control.zoomTool"),
            A("common.Control.zoomRedraw"),
            Sep,
            A("common.Control.toggleGrid"),
            A("common.Control.togglePolarCoords"),
            S("Units", &[A("common.Control.imperialUnits"), A("common.Control.mils"), A("common.Control.metricUnits")]),
            Sep,
            A("gerbview.Control.flashedDisplayOutlines"),
            A("gerbview.Control.linesDisplayOutlines"),
            A("gerbview.Control.polygonsDisplayOutlines"),
            A("gerbview.Control.dcodeDisplay"),
            A("gerbview.Control.negativeObjectDisplay"),
            A("gerbview.Control.toggleForceOpacityMode"),
            A("gerbview.Control.toggleXORMode"),
            A("common.Control.highContrastMode"),
            A("gerbview.Control.flipGerberView"),
            Sep,
            A("gerbview.Control.toggleLayerManager"),
            Sep,
            A("kelvin.Shell.showSidebar"),
            L("common.Control.showProperties", "Show Inspector"),
            A("kelvin.Shell.showBottomPanel"),
        ],
    ),
    Menu(
        "Tools",
        &[A("gerbview.Inspection.showDCodes"), A("gerbview.Inspection.showSource"), A("common.Interactive.measureTool"), Sep, A("gerbview.Control.clearLayer")],
    ),
    Menu("Preferences", &[A("common.SuiteControl.openPreferences"), Sep, Language]),
    HELP,
];

pub fn bar(s: &State) -> &'static [Menu] {
    match s.ui.view {
        View::Schematic => SCHEMATIC,
        View::Board3d => VIEWER3D,
        View::Board => BOARD,
        View::Gerber => GERBVIEW,
        View::Footprint => FOOTPRINT,
        View::Symbol => SYMBOL,
    }
}

fn label_of(item: &Item) -> Option<(&'static str, &'static str)> {
    match *item {
        A(name) => find_action(name).map(|a| (name, a.get_menu_label())),
        L(name, label) => Some((name, label)),
        Close => Some(("common.Control.quit", "Close")),
        Language => Some(("", "Set Language")),
        Plugins | Layouts => None,
        ViewAsPng => Some(("", "View as PNG...")),
        S(..) | Sep => None,
    }
}

const PCB_DESIGN_BLOCK_PANEL: &str = "pcbnew.PcbDesignBlockControl.showDesignBlockPanel";

pub(crate) const EXTRA_ZONE_DISPLAY_MODES: [&str; 2] = ["pcbnew.Control.zoneDisplayOutlines", "pcbnew.Control.zoneDisplayTesselation"];

pub const BUTTON: &str = "menu-bar";
const MULTI_BOARD: &str = "kelvin.Workspace.multiBoard";

fn shown(s: &State, name: &str) -> bool {
    (name != MULTI_BOARD || kelvin_engine::backplane::compatible()) && split::offered(s, name) && !(EXTRA_ZONE_DISPLAY_MODES.contains(&name) && !s.ui.advanced.extra_zone_display_modes) && !(name == PCB_DESIGN_BLOCK_PANEL && !s.ui.advanced.enable_pcb_design_blocks)
}

fn item_row(s: &State, label: String, target: Target, checked: Option<bool>) -> Row {
    let keys = match target {
        Target::Command(action) => s.keymap.caps(action),
        Target::Menu(name) if s.keymap.preset == Preset::KiCad => kicad_caps(name),
        _ => Vec::new(),
    };
    Row::Item { label, keys, disabled: disabled(s, &target), pick: Pick::Run(target), checked }
}

fn menu_rows(s: &State, items: &'static [Item]) -> Vec<Row> {
    let mut rows = Vec::new();
    for item in items {
        match *item {
            Sep if !matches!(rows.last(), None | Some(Row::Separator)) => rows.push(Row::Separator),
            Sep => {}
            S(title, sub) => {
                let sub = menu_rows(s, sub);
                if !sub.is_empty() {
                    rows.push(Row::Submenu { title, rows: sub });
                }
            }
            Language => rows.push(language_rows(s)),
            Layouts => rows.extend(super::super::layouts::submenu(s)),
            Plugins => {
                for (entry, _) in crate::shell::plugin_runner::ordered(&s.plugins.entries, &s.ui.pcbnew.action_plugins) {
                    rows.push(item_row(s, entry.name, Target::Plugin(entry.index), None));
                }
            }
            ViewAsPng => rows.push(item_row(s, s.tr("View as PNG...").to_owned(), Target::Command(Action::FootprintExportView), None)),
            _ => {
                let Some((name, label)) = label_of(item) else { continue };
                if !shown(s, name) {
                    continue;
                }
                let target = target_of(s, name).unwrap_or(Target::Menu(name));
                let checked = match target {
                    Target::Command(action) if CHECKS.contains(&name) => checked(s, action),
                    Target::Command(action) => split::paired(s, action),
                    _ => None,
                };
                rows.push(item_row(s, s.tr(label).to_owned(), target, checked));
            }
        }
    }
    if rows.last() == Some(&Row::Separator) {
        rows.pop();
    }
    rows
}

fn picks_of(rows: &[Row], out: &mut Vec<Pick>) {
    for row in rows {
        match row {
            Row::Item { pick, .. } => out.push(pick.clone()),
            Row::Submenu { rows, .. } => picks_of(rows, out),
            Row::Separator | Row::Project(_) | Row::Heading(_) => {}
        }
    }
}

pub fn bar_rows(s: &State) -> Vec<Row> {
    let mut rows: Vec<Row> = crate::shell::plan::in_the_view_menu(s, bar(s).iter().map(|menu| Row::Submenu { title: menu.0, rows: menu_rows(s, menu.1) }).filter(|row| !matches!(row, Row::Submenu { rows, .. } if rows.is_empty())).collect());
    let mut elsewhere = Vec::new();
    picks_of(&rows, &mut elsewhere);
    let selection = super::menu::selection_rows(s, &elsewhere);
    if !selection.is_empty() {
        let edit = rows.iter().position(|row| matches!(row, Row::Submenu { title: "Edit", .. })).map_or(rows.len(), |at| at + 1);
        rows.insert(edit, Row::Submenu { title: super::menu::SELECTION_MENU, rows: selection });
    }
    rows
}

pub use search::groups;

mod focus; mod paths; mod languages;
use {languages::language_rows, super::super::language};
mod search;
pub(super) use paths::path_of;
