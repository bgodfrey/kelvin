pub mod backplane;
pub mod board;
pub mod coedit;
pub mod common;
pub mod editor;
pub mod embed;
pub mod enums;
pub mod net_classes;
pub mod nng;
pub mod multiboard {
    pub use crate::pcb::multiboard::UnsavedMultiBoard;
}
pub mod pcb;
pub mod plugin;
mod proto_merge;
pub mod sch;
pub mod server;
pub mod text;
pub mod utils;

#[cfg(test)]
mod tests;

#[allow(clippy::all, clippy::pedantic)]
pub mod kiapi {
    pub mod backplane {
        include!(concat!(env!("OUT_DIR"), "/kiapi.backplane.rs"));
        pub mod embed {
            include!(concat!(env!("OUT_DIR"), "/kiapi.backplane.embed.rs"));
        }
        pub mod plan {
            include!(concat!(env!("OUT_DIR"), "/kiapi.backplane.plan.rs"));
        }
        pub mod coedit {
            include!(concat!(env!("OUT_DIR"), "/kiapi.backplane.coedit.rs"));
        }
        pub mod assembly {
            include!(concat!(env!("OUT_DIR"), "/kiapi.backplane.assembly.rs"));
        }
        pub mod openems {
            include!(concat!(env!("OUT_DIR"), "/kiapi.backplane.openems.rs"));
        }
        pub mod sim {
            include!(concat!(env!("OUT_DIR"), "/kiapi.backplane.sim.rs"));
        }
    }
    pub mod common {
        include!(concat!(env!("OUT_DIR"), "/kiapi.common.rs"));
        pub mod types {
            include!(concat!(env!("OUT_DIR"), "/kiapi.common.types.rs"));
        }
        pub mod commands {
            include!(concat!(env!("OUT_DIR"), "/kiapi.common.commands.rs"));
        }
        pub mod project {
            include!(concat!(env!("OUT_DIR"), "/kiapi.common.project.rs"));
        }
    }
    pub mod board {
        include!(concat!(env!("OUT_DIR"), "/kiapi.board.rs"));
        pub mod types {
            include!(concat!(env!("OUT_DIR"), "/kiapi.board.types.rs"));
        }
        pub mod commands {
            include!(concat!(env!("OUT_DIR"), "/kiapi.board.commands.rs"));
        }
    }
    pub mod schematic {
        pub mod types {
            include!(concat!(env!("OUT_DIR"), "/kiapi.schematic.types.rs"));
        }
        pub mod commands {
            include!(concat!(env!("OUT_DIR"), "/kiapi.schematic.commands.rs"));
        }
    }
}
