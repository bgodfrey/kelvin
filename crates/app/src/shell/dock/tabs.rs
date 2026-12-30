use super::*;

const BOARD_TABS: [BottomTab; 4] = [BottomTab::Autoroute, BottomTab::Search, BottomTab::NetInspector, BottomTab::Console];
const BOARD_TABS_AND_PLAN: [BottomTab; 5] = [BottomTab::Autoroute, BottomTab::Search, BottomTab::NetInspector, BottomTab::Console, BottomTab::Plan];
const BOARD_TABS_IN_THE_HOST: [BottomTab; 6] = [BottomTab::Autoroute, BottomTab::Search, BottomTab::NetInspector, BottomTab::Console, BottomTab::Plan, BottomTab::Agents];
const SCHEMATIC_TABS_IN_THE_HOST: [BottomTab; 4] = [BottomTab::Search, BottomTab::Console, BottomTab::Parts, BottomTab::Agents];
const SCHEMATIC_TABS: [BottomTab; 3] = [BottomTab::Search, BottomTab::Console, BottomTab::Parts];
const LIBRARY_TABS: [BottomTab; 2] = [BottomTab::Search, BottomTab::Console];
const NO_TABS: [BottomTab; 0] = [];

pub(super) fn tabs_of(view: View) -> &'static [BottomTab] {
    match view {
        View::Board if crate::embed::on() => &BOARD_TABS_IN_THE_HOST,
        View::Schematic if crate::embed::on() => &SCHEMATIC_TABS_IN_THE_HOST,
        View::Board if kelvin_engine::backplane::compatible() => &BOARD_TABS_AND_PLAN,
        View::Board => &BOARD_TABS,
        View::Schematic => &SCHEMATIC_TABS,
        View::Footprint | View::Symbol => &LIBRARY_TABS,
        View::Gerber | View::Board3d => &NO_TABS,
    }
}
