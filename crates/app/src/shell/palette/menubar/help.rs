use kelvin_engine::i18n::ABOUT_KELVIN;

use super::Item::*;
use super::Menu;

pub(super) const HELP: Menu = Menu(
    "Help",
    &[
        A("common.SuiteControl.help"),
        L("common.SuiteControl.gettingStarted", "Kelvin Manual"),
        A("common.SuiteControl.listHotKeys"),
        A("common.SuiteControl.getInvolved"),
        A("common.SuiteControl.donate"),
        L("common.SuiteControl.reportBug", "Report a problem"),
        Sep,
        L("kelvin.Shell.takeTour", "Take the tour"),
        L("kelvin.Shell.firstBoard", "Build your first board"),
        L("kelvin.Shell.restartFirstBoard", "Start the first board tutorial again"),
        L("kelvin.Shell.comingFromKicad", "Coming from KiCad"),
        L("kelvin.Shell.whatsNew", "What's new"),
        L("common.SuiteControl.about", ABOUT_KELVIN),
    ],
);
