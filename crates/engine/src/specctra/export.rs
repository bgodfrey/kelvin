// Port of KiCad 10.0.8 pcbnew/specctra_import_export/specctra_export.cpp (ExportBoardToSpecctraFile, FromBOARD, fillBOUNDARY, exportNETCLASS, FlipFOOTPRINTs and the static helpers) and the board side of specctra.cpp (buildLayerMaps).

use std::collections::{BTreeMap, HashSet};

use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::stl_unordered_map::{hash_wstring, StlUnorderedMap};
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::geometry::zone_outline_poly_set;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_flip::flip_footprint;
use crate::pcb::layer::{LayerType, Lset, PcbLayerId, B_CU};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::netclass::{NetClass, DEFAULT};
use crate::pcb::track::BoardTrack;
use crate::pcb::trigo::{rotate_point, ANGLE_180};
use crate::pcb::units::IU_PER_MM;
use crate::pcb::zone::Zone;
use crate::project::project_file::ProjectFile;
use crate::sch::connectivity::graph::wx_cmp;
use crate::kiid::Kiid;

use super::library::{Image, Library, Padstack};
use super::model::{Keepout, Layer, Path, Point, Property, Rule, ShapeDescriptor, Structure, Window};
use super::network::{Class, Net, Network, PinRef, Wire, WireVia, Wiring};
use super::out::{g6, Out};
use super::placement::{Place, Placement};
use super::session::Pcb;
use super::tokens::T;

pub struct DsnExport {
    pub text: String,
    pub outline_ok: bool,
}

pub fn export_board_to_specctra_file(board: &Board, project: Option<&ProjectFile>, file_name: &str) -> DsnExport {
    let (outline_ok, brd_outlines) = board_polygon_outlines(board, true);

    let mut footprints: Vec<Footprint> = board.footprints.iter().map(|footprint| Footprint::clone(footprint)).collect();
    let mut flipped = Vec::with_capacity(footprints.len());
    for footprint in &mut footprints {
        let bottom = footprint.layer == B_CU;
        if bottom {
            flip_footprint(board, footprint);
        }
        flipped.push(bottom);
    }

    let net_settings = NetSettings::load(project, &board.legacy);
    let net_classes = net_settings.synchronize(&board.nets);

    let mut pcb = Pcb::make();
    let mut exporter = SpecctraExporter {
        board,
        hole_clearance: BoardDesignSettings::load(project, board).hole_clearance,
        structure: pcb.structure.take().expect("MakePCB creates the structure"),
        placement: pcb.placement.take().expect("MakePCB creates the placement"),
        library: pcb.library.take().expect("MakePCB creates the library"),
        network: pcb.network.take().expect("MakePCB creates the network"),
        wiring: pcb.wiring.take().expect("MakePCB creates the wiring"),
        layer_ids: Vec::new(),
        kicad_layer2pcb: BTreeMap::new(),
        pcb_layer2kicad: Vec::new(),
        padstackset: Vec::new(),
        image_hashes: Vec::new(),
        via_hashes: Vec::new(),
        brd_outlines,
        top_via_layer: 0,
        bot_via_layer: 0,
    };
    exporter.from_board(&mut pcb, &footprints, &flipped, &net_settings, &net_classes);

    pcb.structure = Some(exporter.structure);
    pcb.placement = Some(exporter.placement);
    pcb.library = Some(exporter.library);
    pcb.network = Some(exporter.network);
    pcb.wiring = Some(exporter.wiring);
    pcb.pcbname = file_name.to_string();

    let mut out = Out::new('"');
    pcb.format(&mut out, 0);
    DsnExport { text: out.finish(), outline_ok }
}

pub(super) struct SpecctraExporter<'a> {
    pub(super) board: &'a Board,
    pub(super) hole_clearance: i32,
    pub(super) structure: Structure,
    placement: Placement,
    pub(super) library: Library,
    network: Network,
    wiring: Wiring,
    pub(super) layer_ids: Vec<String>,
    pub(super) kicad_layer2pcb: BTreeMap<PcbLayerId, usize>,
    pub(super) pcb_layer2kicad: Vec<PcbLayerId>,
    pub(super) padstackset: Vec<(String, Padstack)>,
    image_hashes: Vec<String>,
    via_hashes: Vec<String>,
    brd_outlines: ShapePolySet,
    pub(super) top_via_layer: usize,
    pub(super) bot_via_layer: usize,
}

pub(super) fn scale(kicad_dist: i32) -> f64 {
    f64::from(kicad_dist) / (IU_PER_MM / 1000.0)
}

pub(super) fn iu2um(kicad_dist: i32) -> f64 {
    f64::from(kicad_dist) * (1000.0 / IU_PER_MM)
}

pub(super) fn map_pt(pt: V2) -> Point {
    let mut ret = Point::new(scale(pt.x), -scale(pt.y));
    ret.fix_negative_zero();
    ret
}

pub(super) fn map_pt_fp(pt: V2, footprint: &Footprint) -> Point {
    map_pt(rotate_point(pt - footprint.pos, -footprint.orient))
}

fn sanitize_for_dsn_string(value: &str) -> String {
    value.replace('"', "''")
}

pub(super) fn keepout_type(zone: &Zone) -> T {
    match (zone.do_not_allow_vias, zone.do_not_allow_tracks) {
        (true, false) => T::via_keepout,
        (false, true) => T::wire_keepout,
        _ => T::keepout,
    }
}

pub(super) fn zone_keepout(kind: T, poly: &ShapePolySet, map: &dyn Fn(V2) -> Point, main_layer: &str, window_layer: &str) -> Keepout {
    let mut contours = poly.cpolygons().iter().flatten();
    let mut main_polygon = Path::new(T::polygon);
    main_polygon.layer_id = main_layer.to_string();
    if let Some(contour) = contours.next() {
        main_polygon.points = closed_points(contour, map);
    }
    let mut keepout = Keepout::new(kind);
    keepout.shape = Some(ShapeDescriptor::Path(main_polygon));
    for contour in contours {
        let mut cutout = Path::new(T::polygon);
        cutout.layer_id = window_layer.to_string();
        cutout.points = closed_points(contour, map);
        keepout.windows.push(Window { shape: Some(ShapeDescriptor::Path(cutout)) });
    }
    keepout
}

fn closed_points(chain: &ShapeLineChain, map: &dyn Fn(V2) -> Point) -> Vec<Point> {
    let mut points: Vec<Point> = chain.cpoints().iter().map(|&point| map(point)).collect();
    if let Some(&first) = points.first() {
        points.push(first);
    }
    points
}

fn component_ids(footprints: &[Footprint]) -> Vec<String> {
    let mut used = HashSet::new();
    footprints
        .iter()
        .map(|footprint| {
            let reference = if footprint.reference().is_empty() { "REF**" } else { footprint.reference() };
            let mut unique = reference.to_string();
            let mut suffix = 1;
            while !used.insert(unique.to_lowercase()) {
                unique = format!("{reference}_{suffix}");
                suffix += 1;
            }
            unique
        })
        .collect()
}

pub(super) fn locked_by_group(board: &Board) -> HashSet<Kiid> {
    let groups = board.groups.iter().map(|group| (group.uuid, group.locked, &group.members));
    let generators = board.generators.iter().map(|generator| (generator.uuid, generator.locked, &generator.members));
    let parents: Vec<_> = groups.chain(generators).collect();
    let mut locked = HashSet::new();
    let mut pending: Vec<_> = parents.iter().filter(|(_, is_locked, _)| *is_locked).collect();
    while let Some((_, _, members)) = pending.pop() {
        for member in *members {
            if locked.insert(*member)
                && let Some(parent) = parents.iter().find(|(uuid, _, _)| uuid == member)
            {
                pending.push(parent);
            }
        }
    }
    locked
}

impl SpecctraExporter<'_> {
    fn build_layer_maps(&mut self) {
        self.layer_ids.clear();
        for (pcb_layer, ki_layer) in Lset::all_cu_mask(self.board.copper_layer_count).cu_stack().into_iter().enumerate() {
            self.kicad_layer2pcb.insert(ki_layer, pcb_layer);
            self.pcb_layer2kicad.push(ki_layer);
            self.layer_ids.push(self.board.layer_name(ki_layer));
        }
    }

    fn fill_boundary(&mut self) -> super::model::Boundary {
        let mut boundary = super::model::Boundary::new(T::boundary);
        for cnt in 0..self.brd_outlines.outline_count() {
            let mut path = Path::new(T::path);
            path.layer_id = "pcb".to_string();
            path.points = closed_points(self.brd_outlines.coutline(cnt), &map_pt);
            boundary.paths.push(path);

            for ii in 0..self.brd_outlines.hole_count(cnt) {
                let mut poly_ko = Path::new(T::polygon);
                poly_ko.layer_id = "signal".to_string();
                poly_ko.points = closed_points(self.brd_outlines.chole(cnt, ii), &map_pt);
                let mut keepout = Keepout::new(T::keepout);
                keepout.shape = Some(ShapeDescriptor::Path(poly_ko));
                self.structure.keepouts.push(keepout);
            }
        }
        boundary
    }

    fn layer_id(&self, layer: PcbLayerId) -> &str {
        &self.layer_ids[self.kicad_layer2pcb[&layer]]
    }

    fn from_board(&mut self, pcb: &mut Pcb, footprints: &[Footprint], flipped: &[bool], net_settings: &NetSettings, net_classes: &[NetClass]) {
        let board = self.board;
        let component_ids = component_ids(footprints);
        let copper_count = board.copper_layer_count;

        self.build_layer_maps();
        for (pcb_ndx, &ki_layer) in self.pcb_layer2kicad.iter().enumerate() {
            let layer_type = match board.layer_type(ki_layer) {
                LayerType::Power => T::power,
                LayerType::Jumper => T::jumper,
                _ => T::signal,
            };
            self.structure.layers.push(Layer {
                name: self.layer_ids[pcb_ndx].clone(),
                layer_type,
                properties: vec![Property { name: "index".to_string(), value: pcb_ndx.to_string() }],
                ..Layer::default()
            });
        }

        let parser = pcb.parser.as_mut().expect("MakePCB creates the parser");
        parser.space_in_quoted_tokens = true;
        pcb.unit.as_mut().expect("MakePCB creates the unit").units = T::um;
        let resolution = pcb.resolution.as_mut().expect("MakePCB creates the resolution");
        resolution.units = T::um;
        resolution.value = 10;

        let boundary = self.fill_boundary();
        self.structure.boundary = Some(boundary);

        let default_class = &net_settings.default_net_class;
        let default_clearance = default_class.clearance.value.unwrap_or(-1);
        let mut rules = Rule::new(T::rule);
        rules.rules.push(format!("(width {})", g6(scale(default_class.track_width.value.unwrap_or(-1)))));
        rules.rules.push(format!("(clearance {})", g6(scale(default_clearance))));
        rules.rules.push(format!("(clearance {} (type smd_smd))", g6(scale(default_clearance) / 4.0)));
        self.structure.rules = Some(rules);

        let all_cu = Lset::all_cu_mask(copper_count);
        let mut netless_zones = 0;
        for zone in board.zones.iter().filter(|zone| !zone.is_rule_area && zone.is_on_copper_layer()) {
            let poly = zone_outline_poly_set(zone);
            for layer in zone.layers.and(all_cu).seq() {
                let mut name = board.net_name(zone.net).to_string();
                if name.is_empty() {
                    name = format!("@:no_net_{netless_zones}");
                    netless_zones += 1;
                    self.network.nets.push(Net { net_id: name.clone(), ..Net::default() });
                }
                let layer_id = self.layer_id(layer);
                let mut plane = zone_keepout(T::plane, &poly, &map_pt, layer_id, layer_id);
                plane.name = name;
                self.structure.planes.push(plane);
            }
        }

        for zone in board.zones.iter().filter(|zone| zone.is_rule_area) {
            let poly = zone_outline_poly_set(zone);
            for layer in zone.layers.and(all_cu).seq() {
                let layer_id = self.layer_id(layer);
                let keepout = zone_keepout(keepout_type(zone), &poly, &map_pt, layer_id, layer_id);
                self.structure.keepouts.push(keepout);
            }
        }

        let mut nets: Vec<Net> = board.nets.iter().map(|_| Net::default()).collect();
        for (code, name) in board.nets.iter().enumerate().skip(1) {
            nets[code].net_id = sanitize_for_dsn_string(name);
        }

        for (index, footprint) in footprints.iter().enumerate() {
            let image = self.make_image(footprint);
            let component_id = &component_ids[index];

            for pin in &image.pins {
                if pin.ki_net_code > 0 {
                    nets[pin.ki_net_code as usize].pins.push(PinRef { component_id: component_id.clone(), pin_id: pin.pin_id.clone() });
                }
            }

            let image_id = self.lookup_image(image);
            let mut place = Place { component_id: component_id.clone(), part_number: sanitize_for_dsn_string(footprint.value()), ..Place::default() };
            place.set_rotation(footprint.orient.degrees());
            place.set_vertex(map_pt(footprint.pos));
            if flipped[index] {
                place.set_rotation((ANGLE_180 - footprint.orient).normalized().degrees());
                place.side = T::back;
            }
            self.placement.lookup_component(&image_id).places.push(place);
        }

        for (_, padstack) in std::mem::take(&mut self.padstackset) {
            self.library.append_padstack(padstack);
        }

        for net in nets.into_iter().skip(1) {
            if !net.pins.is_empty() {
                self.network.nets.push(net);
            }
        }

        let mut by_name: Vec<usize> = (0..board.nets.len()).collect();
        by_name.sort_by(|&a, &b| wx_cmp(&board.nets[a], &board.nets[b]));

        let mut netclasses_in_use: StlUnorderedMap<String, NetClass> = StlUnorderedMap::new(|name: &String| hash_wstring(name));
        for &code in &by_name {
            let netclass = &net_classes[code];
            let name = netclass.name();
            if name != DEFAULT {
                netclasses_in_use.entry(name, || netclass.clone());
            }
        }

        self.top_via_layer = 0;
        self.bot_via_layer = copper_count as usize - 1;
        let via = self.make_via(default_class.via_diameter.value.unwrap_or(-1), default_class.via_drill.value.unwrap_or(-1), self.top_via_layer, self.bot_via_layer);
        self.via_hashes.push(via.hash());
        self.library.append_via(via);
        for (_, netclass) in netclasses_in_use.iter() {
            let via = self.make_via(netclass.via_diameter.value.unwrap_or(-1), netclass.via_drill.value.unwrap_or(-1), self.top_via_layer, self.bot_via_layer);
            self.lookup_via(via);
        }

        self.export_wires();
        self.export_vias();

        let via_descriptor = self.structure.via.as_mut().expect("MakePCB creates the via descriptor");
        via_descriptor.padstacks.extend(self.library.vias.iter().map(|via| via.padstack_id.clone()));

        self.export_netclass(default_class, &by_name, net_classes);
        for (_, netclass) in netclasses_in_use.iter() {
            self.export_netclass(netclass, &by_name, net_classes);
        }
    }

    fn lookup_image(&mut self, mut image: Image) -> String {
        let hash = image.hash();
        if let Some(index) = self.image_hashes.iter().position(|other| *other == hash) {
            return self.library.images[index].get_image_id();
        }
        let duplicates = self.library.images.iter().filter(|other| other.image_id == image.image_id).count();
        if duplicates > 0 {
            image.duplicated = duplicates as i32;
        }
        let image_id = image.get_image_id();
        self.image_hashes.push(hash);
        self.library.append_image(image);
        image_id
    }

    fn lookup_via(&mut self, via: Padstack) -> String {
        let hash = via.hash();
        let found = self.via_hashes.iter().zip(&self.library.vias).find(|(other, registered)| **other == hash && registered.padstack_id == via.padstack_id);
        if let Some((_, registered)) = found {
            return registered.padstack_id.clone();
        }
        let padstack_id = via.padstack_id.clone();
        self.via_hashes.push(hash);
        self.library.append_via(via);
        padstack_id
    }

    fn export_wires(&mut self) {
        let board = self.board;
        let locked_by_group = locked_by_group(board);
        let mut netname = String::new();
        let (mut old_netcode, mut old_width, mut old_layer) = (-1, -1, None);

        for track in &board.tracks {
            let BoardTrack::Track(track) = track else { continue };
            if track.net == 0 {
                continue;
            }
            let last_point = self.wiring.wires.last().and_then(|wire| match &wire.shape {
                Some(ShapeDescriptor::Path(path)) => path.points.last().copied(),
                _ => None,
            });
            if old_netcode != track.net || old_width != track.width || old_layer != Some(track.layer) || last_point.is_some_and(|point| point != map_pt(track.start)) {
                old_width = track.width;
                old_layer = Some(track.layer);
                if old_netcode != track.net {
                    old_netcode = track.net;
                    netname = board.net_name(track.net).to_string();
                }
                let locked = track.locked || locked_by_group.contains(&track.uuid);
                let mut path = Path::new(T::path);
                path.layer_id = self.layer_id(track.layer).to_string();
                path.aperture_width = scale(old_width);
                path.points.push(map_pt(track.start));
                self.wiring.wires.push(Wire {
                    shape: Some(ShapeDescriptor::Path(path)),
                    net_id: netname.clone(),
                    wire_type: if locked { T::fix } else { T::route },
                    ..Wire::default()
                });
            }
            if let Some(Wire { shape: Some(ShapeDescriptor::Path(path)), .. }) = self.wiring.wires.last_mut() {
                path.points.push(map_pt(track.end));
            }
        }
    }

    fn export_vias(&mut self) {
        let board = self.board;
        let locked_by_group = locked_by_group(board);
        for track in &board.tracks {
            let BoardTrack::Via(via) = track else { continue };
            if via.net == 0 {
                continue;
            }
            let padstack = self.make_board_via(via);
            let padstack_id = self.lookup_via(padstack);
            let locked = via.locked || locked_by_group.contains(&via.uuid);
            self.wiring.wire_vias.push(WireVia {
                padstack_id,
                vertexes: vec![map_pt(via.pos)],
                net_id: board.net_name(via.net).to_string(),
                via_type: if locked { T::fix } else { T::route },
                ..WireVia::default()
            });
        }
    }

    fn export_netclass(&mut self, net_class: &NetClass, by_name: &[usize], net_classes: &[NetClass]) {
        let board = self.board;
        let name = net_class.name();
        let net_ids = by_name.iter().filter(|&&code| net_classes[code].name() == name).map(|&code| board.nets[code].clone()).collect();

        let mut rules = Rule::new(T::rule);
        rules.rules.push(format!("(width {})", g6(scale(net_class.track_width.value.unwrap_or(-1)))));
        rules.rules.push(format!("(clearance {})", g6(scale(net_class.clearance.value.unwrap_or(-1)))));

        let via = self.make_via(net_class.via_diameter.value.unwrap_or(-1), net_class.via_drill.value.unwrap_or(-1), self.top_via_layer, self.bot_via_layer);

        self.network.classes.push(Class {
            class_id: if name == DEFAULT { "kicad_default".to_string() } else { name },
            net_ids,
            circuit: vec![format!("(use_via \"{}\")", via.padstack_id)],
            rules: Some(rules),
            ..Class::default()
        });
    }
}
