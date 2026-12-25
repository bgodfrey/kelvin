// Port of KiCad 10.0.8 pcbnew/pcb_group.cpp and common/eda_group.cpp, with parseGROUP and resolveGroups from pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp and format( const PCB_GROUP* ) of pcb_io_kicad_sexpr.cpp, and BOARD::GroupsSanityCheck of pcbnew/board.cpp in its repair mode.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::kiid::Kiid;

use super::footprint::LibId;
use super::generator::Generator;
use super::layer::Lset;
use super::lexer::{Result, Tok};
use super::out::{quote, Out};
use super::parser::Parser;
use super::sort::stable_sort_by_less;

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    pub uuid: Kiid,
    pub locked: bool,
    pub lib_id: Option<String>,
    pub members: Vec<Kiid>,
}

impl Group {
    pub fn layer_set(&self, items: &HashMap<Kiid, Lset>, groups: &HashMap<Kiid, &Group>, depth: usize) -> Lset {
        let mut layers = Lset::EMPTY;
        for member in &self.members {
            if let Some(group) = groups.get(member).filter(|_| depth < groups.len()) {
                layers = layers.or(group.layer_set(items, groups, depth + 1));
            } else if let Some(set) = items.get(member) {
                layers = layers.or(*set);
            }
        }
        layers
    }
}

impl super::board::Board {
    pub fn group_locked_items(&self) -> HashSet<Kiid> {
        let owners = self.groups.iter().map(|group| (group.uuid, group.locked, &group.members));
        let owners = owners.chain(self.generators.iter().map(|generator| (generator.uuid, generator.locked, &generator.members)));
        let footprint_groups = self.footprints.iter().flat_map(|footprint| &footprint.groups);
        let owners: Vec<(Kiid, bool, &Vec<Kiid>)> =
            owners.chain(footprint_groups.map(|group| (group.uuid, group.locked, &group.members))).collect();
        let mut locked = HashSet::new();
        loop {
            let before = locked.len();
            for (uuid, own, members) in &owners {
                if *own || locked.contains(uuid) {
                    locked.extend(members.iter().copied());
                }
            }
            if locked.len() == before {
                return locked;
            }
        }
    }
}

pub fn resolve_groups(groups: &mut [Group], generators: &mut [Generator], scope: &HashSet<Kiid>) {
    let mut entries: Vec<(Kiid, &mut Vec<Kiid>)> = groups
        .iter_mut()
        .map(|group| (group.uuid, &mut group.members))
        .chain(generators.iter_mut().map(|generator| (generator.uuid, &mut generator.members)))
        .collect();
    let mut group_index: HashMap<Kiid, usize> = HashMap::new();
    for (index, (uuid, _)) in entries.iter().enumerate() {
        group_index.entry(*uuid).or_insert(index);
    }
    let listed: Vec<Vec<Kiid>> = entries.iter_mut().map(|(_, members)| std::mem::take(*members)).collect();
    let mut joined: Vec<BTreeSet<Kiid>> = vec![BTreeSet::new(); entries.len()];
    let mut owner: HashMap<Kiid, usize> = HashMap::new();
    for (index, members) in listed.iter().enumerate() {
        let target = group_index[&entries[index].0];
        let target_uuid = entries[target].0;
        for member in members {
            let member_group = group_index.get(member).copied();
            if member_group.is_none() && !scope.contains(member) {
                continue;
            }
            if *member == target_uuid || member_group.is_some_and(|g| joined[g].contains(&target_uuid)) {
                continue;
            }
            if let Some(previous) = owner.insert(*member, target) {
                joined[previous].remove(member);
            }
            joined[target].insert(*member);
        }
    }
    for ((_, slot), members) in entries.iter_mut().zip(joined) {
        **slot = members.into_iter().collect();
    }
}

pub fn chosen_or_in_chosen<'a>(groups: impl Iterator<Item = &'a Group> + Clone, chosen: &HashSet<Kiid>, id: Kiid) -> bool {
    let mut member = id;
    while !chosen.contains(&member) {
        let Some(group) = groups.clone().find(|group| group.members.contains(&member)) else { return false };
        member = group.uuid;
    }
    true
}

pub fn groups_sanity_check(groups: &mut Vec<Group>, generators: &mut Vec<Generator>) {
    while let Some(looped) = group_cycle(groups, generators) {
        groups.retain(|group| group.uuid != looped);
        generators.retain(|generator| generator.uuid != looped);
        for members in groups.iter_mut().map(|group| &mut group.members).chain(generators.iter_mut().map(|generator| &mut generator.members)) {
            members.retain(|member| *member != looped);
        }
    }
}

fn group_cycle(groups: &[Group], generators: &[Generator]) -> Option<Kiid> {
    let entries = || groups.iter().map(|group| (group.uuid, &group.members)).chain(generators.iter().map(|generator| (generator.uuid, &generator.members)));
    let uuids: HashSet<Kiid> = entries().map(|(uuid, _)| uuid).collect();
    let parent: HashMap<Kiid, Kiid> = entries().flat_map(|(uuid, members)| members.iter().filter(|member| uuids.contains(member)).map(move |member| (*member, uuid))).collect();
    let mut cycle_free = HashSet::new();
    for (start, _) in entries() {
        let mut chain = HashSet::new();
        let mut group = Some(start);
        while let Some(uuid) = group.filter(|uuid| !cycle_free.contains(uuid)) {
            if !chain.insert(uuid) {
                return Some(uuid);
            }
            group = parent.get(&uuid).copied();
        }
        cycle_free.extend(chain);
    }
    None
}

impl Parser<'_> {
    pub fn parse_group(&mut self) -> Result<Group> {
        let mut group = Group { name: String::new(), uuid: Kiid::random(), locked: false, lib_id: None, members: Vec::new() };
        let mut tok = self.next()?;
        while tok != Tok::Left {
            if tok == Tok::String {
                group.name = self.text();
            } else if self.is("locked") {
                group.locked = true;
            } else {
                return Err(self.lx.expecting("group name or locked"));
            }
            tok = self.next()?;
        }
        while tok != Tok::Right {
            if tok != Tok::Left {
                return Err(self.lx.expecting("("));
            }
            self.next()?;
            let key = self.text();
            match key.as_str() {
                "id" | "uuid" => group.uuid = self.parse_uuid()?,
                "lib_id" => {
                    let tok = self.next()?;
                    if !super::lexer::Lexer::is_symbol(tok) && tok != Tok::Number {
                        return Err(self.lx.expecting("symbol|number"));
                    }
                    let name = self.text().replace("{slash}", "/");
                    let lib_id = LibId::parse(&name);
                    if lib_id.format() != name {
                        return Err(self.lx.error(format!("Group library link {name} contains an invalid character")));
                    }
                    if !lib_id.library.is_empty() && !lib_id.item.is_empty() {
                        group.lib_id = Some(name);
                    }
                    self.need_right()?;
                }
                "locked" => group.locked = self.closing(Self::parse_bool)?,
                "members" => {
                    while self.next()? != Tok::Right {
                        group.members.push(self.cur_str_to_kiid());
                    }
                }
                _ => return Err(self.lx.expecting("uuid, locked, lib_id, or members")),
            }
            tok = self.next()?;
        }
        Ok(group)
    }
}

fn ptr_cmp_groups(a: &(&Group, Lset), b: &(&Group, Lset)) -> bool {
    if a.1 != b.1 {
        return a.1.seq().lt(b.1.seq());
    }
    a.0.uuid < b.0.uuid
}

impl Out<'_> {
    pub fn format_groups(&mut self, groups: &[Group], items: &HashMap<Kiid, Lset>) {
        let by_uuid: HashMap<Kiid, &Group> = groups.iter().map(|group| (group.uuid, group)).collect();
        let mut sorted: Vec<(&Group, Lset)> = groups.iter().map(|group| (group, group.layer_set(items, &by_uuid, 0))).collect();
        stable_sort_by_less(&mut sorted, &ptr_cmp_groups);
        for (group, _) in sorted {
            self.format_group(group);
        }
    }

    fn format_group(&mut self, group: &Group) {
        if group.members.is_empty() {
            return;
        }
        self.print(&format!("(group {}", quote(&group.name)));
        self.format_uuid(&group.uuid);
        if group.locked || self.group_locked.contains(&group.uuid) {
            self.format_bool("locked", true);
        }
        if let Some(lib_id) = &group.lib_id {
            self.print(&format!("(lib_id \"{lib_id}\")"));
        }
        let mut ids: Vec<String> = group.members.iter().map(Kiid::to_string).collect();
        ids.sort();
        self.print("(members");
        for id in &ids {
            self.print(&format!(" {}", quote(id)));
        }
        self.print("))");
    }
}

#[cfg(test)]
mod tests {
    use crate::kiid::Kiid;
    use crate::pcb::board::Board;

    fn id(n: u8) -> String {
        format!("aaaaaaaa-0000-4000-8000-0000000000{n:02}")
    }

    fn loaded(groups: &[(u8, &[u8])]) -> Board {
        let groups: String = groups
            .iter()
            .map(|(group, members)| format!("(group \"\" (uuid \"{}\") (members {}))", id(*group), members.iter().map(|&n| format!("\"{}\"", id(n))).collect::<Vec<_>>().join(" ")))
            .collect();
        let text = format!(
            "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") \
             (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (setup (pad_to_mask_clearance 0)) \
             (segment (start 0 0) (end 1 0) (width 0.2) (layer \"F.Cu\") (uuid \"{}\")) {groups})",
            id(9)
        );
        crate::pcb::parse_board(&text).expect("the board loads")
    }

    fn members(board: &Board) -> Vec<(Kiid, Vec<Kiid>)> {
        board.groups.iter().map(|group| (group.uuid, group.members.clone())).collect()
    }

    fn kiid(n: u8) -> Kiid {
        Kiid::parse(&id(n)).expect("a uuid")
    }

    #[test]
    fn group_ring_cut_cases() {
        let cases: [(&str, fn()); 2] = [
            ("a_ring_of_three_groups_loses_the_group_that_kicad_removes", || {
                let board = loaded(&[(1, &[2, 9]), (2, &[3]), (3, &[1])]);
                assert_eq!(members(&board), [(kiid(2), vec![kiid(3)]), (kiid(3), vec![])]);
            }),
            ("a_ring_behind_a_chain_is_cut_and_the_chain_stays", || {
                let board = loaded(&[(4, &[9]), (1, &[2, 4]), (2, &[3]), (3, &[1])]);
                assert_eq!(members(&board), [(kiid(4), vec![kiid(9)]), (kiid(2), vec![kiid(3)]), (kiid(3), vec![])]);
            }),
        ];
        crate::test_ref::run_cases(&cases);
    }

}
