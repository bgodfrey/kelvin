// Port of BackplaneWorks/Backplane_KiCad bp.17.3 NETLIST_EXPORTER_BASE::resolvePadNumbers and footprintPads of
// eeschema/netlist_exporters/netlist_exporter_base.cpp, with getFootprintPadNumbers of cvpcb/cvpcb.cpp.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use crate::library::footprint::read_footprint;
use crate::pcb::drc::library_parity::{FootprintLibraries, Lookup};
use crate::sch::common::LibId;
use crate::sch::connectivity::items::expand_stacked_pin_notation;

pub(super) struct FootprintPads {
    libraries: FootprintLibraries,
    cache: Mutex<HashMap<String, Arc<HashSet<String>>>>,
}

impl FootprintPads {
    pub(super) fn new(project_dir: &Path) -> FootprintPads {
        FootprintPads::of(FootprintLibraries::load(project_dir))
    }

    fn of(libraries: FootprintLibraries) -> FootprintPads {
        FootprintPads { libraries, cache: Mutex::new(HashMap::new()) }
    }

    pub(super) fn resolve(&self, footprint: &str, pin_number: &str) -> Vec<String> {
        let (numbers, valid) = expand_stacked_pin_notation(pin_number);
        let pads = self.pads(footprint);
        if pads.is_empty() || pads.contains(pin_number) || (valid && numbers.iter().any(|number| pads.contains(number))) {
            return numbers;
        }
        Vec::new()
    }

    fn pads(&self, footprint: &str) -> Arc<HashSet<String>> {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.entry(footprint.to_string()).or_insert_with(|| Arc::new(self.read(footprint).unwrap_or_default())).clone()
    }

    fn read(&self, footprint: &str) -> Option<HashSet<String>> {
        let id = LibId::parse(footprint).ok()?;
        let Lookup::Loaded(dir) = self.libraries.lookup(&id.lib_nickname) else { return None };
        let found = read_footprint(&id.lib_nickname, &id.item_name, &dir.join(format!("{}.kicad_mod", id.item_name))).ok()?;
        Some(found.pads.iter().map(|pad| pad.number.clone()).filter(|number| !number.is_empty()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pin_without_a_pad_in_its_footprint_gives_no_pad_number() {
        let folder = crate::test_ref::scratch("netlist-footprint-pads");
        let library = folder.join("Jack.pretty");
        std::fs::create_dir_all(&library).unwrap();
        let pads: String = ["1", "2", "S1"].iter().map(|n| format!("(pad \"{n}\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\"))")).collect();
        std::fs::write(library.join("Two.kicad_mod"), format!("(footprint \"Two\" (version 20241229) (generator \"pcbnew\") (layer \"F.Cu\") {pads})\n")).unwrap();
        let uri = library.to_string_lossy().replace('\\', "/");
        std::fs::write(folder.join("fp-lib-table"), format!("(fp_lib_table (version 7) (lib (name \"Jack\") (type \"KiCad\") (uri \"{uri}\") (options \"\") (descr \"\")))\n")).unwrap();
        let pads = FootprintPads::of(FootprintLibraries::with_settings(&folder, None));
        assert_eq!(pads.resolve("Jack:Two", "1"), ["1"]);
        assert!(pads.resolve("Jack:Two", "3").is_empty());
        assert_eq!(pads.resolve("Jack:Two", "[S1,S2]"), ["S1", "S2"]);
        assert_eq!(pads.resolve("Jack:Missing", "3"), ["3"]);
        assert_eq!(pads.resolve("", "3"), ["3"]);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
