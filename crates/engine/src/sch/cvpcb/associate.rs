// Port of KiCad 10.0.8 cvpcb/cvpcb_mainframe.cpp (AssociateFootprint, UndoAssociation, RedoAssociation,
// SetFootprintFilter's list), cvpcb/auto_associate.cpp (AutomaticFootprintMatching), cvpcb/cvpcb_association.h, and
// cvpcb/tools/cvpcb_association_tool.cpp (the selection arguments of the tools).

use crate::io_error::IoError;
use crate::sch::erc::library::wildcard_match;

use super::LibId;
use super::equ::{FootprintEquivalence, sort_by_component_value};
use super::footprints::{FootprintFilter, FootprintInfo, FootprintList};
use super::netlist::{Component, Netlist};

#[derive(Debug, Clone, PartialEq)]
pub struct Association {
    pub component: usize,
    pub new_footprint: LibId,
    pub old_footprint: LibId,
}

impl Association {
    pub fn new(component: usize, footprint: &str) -> Association {
        let parsed = |text: &str| LibId::parse(text, false).unwrap_or_else(|_| LibId { library: text.split_once(':').map_or("", |(library, _)| library).to_string(), item: String::new() });
        Association { component, new_footprint: parsed(footprint), old_footprint: LibId::default() }
    }

    pub fn reverse(&self) -> Association {
        Association { component: self.component, new_footprint: self.old_footprint.clone(), old_footprint: self.new_footprint.clone() }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FilterOptions {
    pub by_footprint_filters: bool,
    pub by_pin_count: bool,
    pub by_library: bool,
}

pub struct Assignments {
    pub netlist: Netlist,
    pub footprints: FootprintList,
    undo: Vec<Vec<Association>>,
    redo: Vec<Vec<Association>>,
    pub modified: bool,
}

#[derive(Debug, Default, PartialEq)]
pub struct AutoMatch {
    pub equivalences_found: usize,
    pub errors: Vec<String>,
    pub associated: Vec<usize>,
}

impl Assignments {
    pub fn new(netlist: Netlist, footprints: FootprintList) -> Assignments {
        Assignments { netlist, footprints, undo: Vec::new(), redo: Vec::new(), modified: false }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn associate_footprint(&mut self, association: &Association, new_entry: bool, add_undo_item: bool) -> Result<(), IoError> {
        if self.netlist.components.is_empty() {
            return Ok(());
        }
        let Some(symbol) = self.netlist.components.get(association.component) else { return Ok(()) };
        let fpid = association.new_footprint.clone();
        let old_fpid = symbol.fpid.clone();
        if !fpid.is_empty() && !fpid.is_valid() {
            return Err(IoError::new(format!("'{}' is not a valid footprint.", fpid.format())));
        }
        let id = symbol.kiids.first().cloned();
        for candidate in &mut self.netlist.components {
            if id.as_ref().is_some_and(|id| candidate.kiids.contains(id)) {
                candidate.fpid = fpid.clone();
            }
        }
        self.modified = true;
        if !add_undo_item {
            return Ok(());
        }
        let entry = Association { component: association.component, new_footprint: old_fpid, old_footprint: association.new_footprint.clone() };
        if new_entry {
            self.undo.push(vec![entry]);
            self.redo.clear();
        } else if let Some(last) = self.undo.last_mut() {
            last.push(entry);
        }
        Ok(())
    }

    pub fn undo_association(&mut self) {
        let Some(entry) = self.undo.pop() else { return };
        let mut redo_entries = Vec::new();
        for association in &entry {
            let _ = self.associate_footprint(association, true, false);
            redo_entries.push(association.reverse());
        }
        self.redo.push(redo_entries);
    }

    pub fn redo_association(&mut self) {
        let Some(entry) = self.redo.pop() else { return };
        let mut first = true;
        for association in &entry {
            let _ = self.associate_footprint(association, first, true);
            first = false;
        }
    }

    pub fn candidates(&self, component: Option<&Component>, library: &str, text: &str, options: FilterOptions) -> Vec<&FootprintInfo> {
        let mut filter = FootprintFilter::new();
        if let Some(component) = component {
            if options.by_footprint_filters {
                filter.filter_by_footprint_filters(&component.footprint_filters);
            }
            if options.by_pin_count {
                filter.filter_by_pin_count(component.pin_count);
            }
        }
        if options.by_library {
            filter.filter_by_library(library);
        }
        if !text.is_empty() {
            filter.filter_by_text_pattern(text);
        }
        filter.apply(&self.footprints)
    }

    pub fn automatic_footprint_matching(&mut self, mut equivalences: Vec<FootprintEquivalence>) -> AutoMatch {
        let mut result = AutoMatch::default();
        if self.netlist.components.is_empty() {
            return result;
        }
        sort_by_component_value(&mut equivalences);
        result.equivalences_found = equivalences.len();
        let mut first_association = true;
        let before: Vec<LibId> = self.netlist.components.iter().map(|component| component.fpid.clone()).collect();
        for kk in 0..self.netlist.components.len() {
            let component = self.netlist.components[kk].clone();
            if !component.fpid.is_empty() {
                continue;
            }
            let mut found = false;
            let mut candidate = String::new();
            let mut chosen: Option<String> = None;
            for (idx, equivalence) in equivalences.iter().enumerate() {
                if equivalence.component_value.to_lowercase() != component.value.to_lowercase() {
                    continue;
                }
                let info = self.footprints.footprint_info(&equivalence.footprint_fpid);
                let same_value = |other: Option<&FootprintEquivalence>| other.is_some_and(|other| other.component_value == equivalence.component_value);
                let unique = !(same_value(equivalences.get(idx + 1)) || (idx > 0 && same_value(equivalences.get(idx - 1))));
                if info.is_some() && unique {
                    chosen = Some(equivalence.footprint_fpid.clone());
                    break;
                }
                if info.is_some() && candidate.is_empty() {
                    candidate = equivalence.footprint_fpid.clone();
                }
                if let Some(info) = info {
                    let filters = &component.footprint_filters;
                    found = filters.is_empty() || filters.iter().any(|filter| wildcard_match(&info.name, filter));
                } else {
                    result.errors.push(format!(
                        "Component {}: footprint {} not found in any of the project footprint libraries.",
                        component.reference, equivalence.footprint_fpid
                    ));
                }
                if found {
                    chosen = Some(equivalence.footprint_fpid.clone());
                    break;
                }
            }
            if chosen.is_none() && !candidate.is_empty() {
                chosen = Some(candidate);
            }
            if chosen.is_none() && component.footprint_filters.len() == 1 && self.footprints.footprint_info(&component.footprint_filters[0]).is_some() {
                chosen = Some(component.footprint_filters[0].clone());
            }
            if let Some(footprint) = chosen {
                let _ = self.associate_footprint(&Association::new(kk, &footprint), first_association, true);
                first_association = false;
            }
        }
        result.associated = (0..self.netlist.components.len()).filter(|&index| self.netlist.components[index].fpid != before[index]).collect();
        result
    }

    pub fn missing_footprints(&self) -> Vec<usize> {
        let missing = |component: &Component| self.footprints.footprint_info(&component.fpid.format()).is_none();
        (0..self.netlist.components.len()).filter(|&index| missing(&self.netlist.components[index])).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn netlist(components: &[(&str, &str, &str, &[&str])]) -> Netlist {
        let components = components
            .iter()
            .enumerate()
            .map(|(index, (reference, value, footprint, filters))| Component {
                reference: reference.to_string(),
                value: value.to_string(),
                fpid: LibId::parse(footprint, true).unwrap(),
                footprint_filters: filters.iter().map(|filter| filter.to_string()).collect(),
                kiids: vec![format!("id{index}")],
                ..Component::default()
            })
            .collect();
        Netlist { components }
    }

    #[test]
    fn an_association_is_one_undo_entry_and_undo_restores_it() {
        let mut assignments = Assignments::new(netlist(&[("R1", "10k", "", &[]), ("R2", "10k", "", &[])]), FootprintList::read(&[]));
        assignments.associate_footprint(&Association::new(0, "Lib:A"), true, true).unwrap();
        assignments.associate_footprint(&Association::new(1, "Lib:A"), false, true).unwrap();
        assert_eq!(assignments.netlist.components[1].fpid.format(), "Lib:A");
        assignments.undo_association();
        assert!(assignments.netlist.components.iter().all(|component| component.fpid.is_empty()));
        assignments.redo_association();
        assert!(assignments.netlist.components.iter().all(|component| component.fpid.format() == "Lib:A"));
        assert!(assignments.associate_footprint(&Association::new(0, "NoLibrary"), true, true).is_err());
    }

}

#[cfg(test)]
mod library_tests {
    use super::*;

    #[test]
    fn a_footprint_filter_chooses_among_equivalent_footprints() {
        let dir = crate::test_ref::scratch("cvpcb-test").join("L.pretty");
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["C_0603", "CP_Radial"] {
            let text = format!("(footprint \"{name}\" (version 20241229) (generator \"pcbnew\") (layer \"F.Cu\"))\n");
            std::fs::write(dir.join(format!("{name}.kicad_mod")), text).unwrap();
        }
        let row = crate::library::tables::LibraryRow {
            nickname: "L".to_string(),
            library_type: "KiCad".to_string(),
            uri: dir.to_string_lossy().into_owned(),
            path: dir,
            options: String::new(),
            description: String::new(),
            disabled: false,
            hidden: false,
            scope: crate::library::tables::LibraryScopeName::Project,
            table: std::path::PathBuf::new(),
        };
        let libraries = [crate::library::footprint::FootprintLibrary::load(&row).map(std::sync::Arc::new).map_err(|error| IoError::new(error.to_string()))];
        let component = |reference: &str, filters: &[&str], id: &str| Component {
            reference: reference.to_string(),
            value: "1u".to_string(),
            footprint_filters: filters.iter().map(|filter| filter.to_string()).collect(),
            kiids: vec![id.to_string()],
            ..Component::default()
        };
        let netlist = Netlist { components: vec![component("C1", &[], "a"), component("C2", &["CP_*"], "b"), component("C3", &["X*"], "c")] };
        let mut assignments = Assignments::new(netlist, FootprintList::read(&libraries));
        let equivalences = vec![
            FootprintEquivalence { component_value: "1U".to_string(), footprint_fpid: "L:C_0603".to_string() },
            FootprintEquivalence { component_value: "1U".to_string(), footprint_fpid: "L:CP_Radial".to_string() },
        ];
        let result = assignments.automatic_footprint_matching(equivalences);
        let given: Vec<String> = assignments.netlist.components.iter().map(|component| component.fpid.format()).collect();
        assert_eq!(given, ["L:C_0603", "L:CP_Radial", "L:C_0603"]);
        assert_eq!(result.associated, [0, 1, 2]);
        let footprints = &assignments.footprints;
        assert_eq!(footprints.guess_nickname("CP_Radial"), super::super::footprints::Guess::Found("L".to_string()));
        assert_eq!(footprints.guess_nickname("R_0402"), super::super::footprints::Guess::NotFound);
    }
}
