#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    Everywhere,
    Board,
    BoardOrGerber,
    Schematic,
    Sheet,
    Symbol,
    Manager,
    Gerber,
    DrawingSheet,
    Viewer3d,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Board,
    Schematic,
    Symbol,
    Manager,
    Gerber,
    DrawingSheet,
    Viewer3d,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preset {
    Kelvin,
    KiCad,
    Altium,
    Eagle,
}
