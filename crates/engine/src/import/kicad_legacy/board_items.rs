// Port of KiCad 10.0.8 pcbnew/pcb_io/kicad_legacy/pcb_io_kicad_legacy.cpp: loadZONE_CONTAINER, loadDIMENSION and loadPCB_TARGET.

use crate::io_error::IoError;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::dimension::{Dimension, DimensionKind};
use crate::pcb::item::Drawing;
use crate::pcb::layer::*;
use crate::pcb::polyline::LineChain;
use crate::pcb::shape::ARC_HIGH_DEF;
use crate::pcb::target::Target;
use crate::pcb::zone::{CornerSmoothing, HatchStyle, Zone, ZoneConnection, ZoneFill, ZoneFillMode};
use super::cline::from_utf8;
use super::board::*;

impl LegacyBoard {
    pub(super) fn load_zone_container(&mut self) -> Result<(), IoError> {
        let mut zone = Zone::new();
        zone.clearance = self.zone_clearance;
        let mut outline_hatch = HatchStyle::NoHatch;
        let mut end_contour = false;
        let mut outline: Vec<LineChain> = Vec::new();
        let mut fill: Option<ShapePolySet> = None;
        while let Some(mut line) = self.read_line() {
            if line.testline("ZCorner") {
                let (x, end) = self.biu_parse(&line, 7)?;
                let (y, end) = self.biu_parse(&line, end)?;
                if outline.is_empty() {
                    outline.push(LineChain { closed: true, ..LineChain::default() });
                }
                if end_contour {
                    outline.push(LineChain { closed: true, ..LineChain::default() });
                }
                outline.last_mut().expect("an outline exists").append(V2 { x, y });
                end_contour = line.int_parse(end).0 != 0;
            } else if line.testline("ZInfo") {
                let mut save = 0;
                let uuid = line.strtok(Some(5), &mut save);
                let uuid = uuid.and_then(|at| Kiid::parse(&from_utf8(line.c_str(at)))).unwrap_or_else(Kiid::random);
                let (net_code, end) = line.int_parse(save);
                let (_, consumed) = line.read_delimited_text_limited(end, 1024);
                if consumed > 1024 {
                    return Err(IoError::new("ZInfo netname too long"));
                }
                zone.uuid = uuid;
                zone.net = self.connected_net(self.get_net_code(net_code), zone.is_on_copper_layer());
            } else if line.testline("ZLayer") {
                let layer = leg_layer2new(self.cu_count, line.int_parse(6).0);
                zone.set_layer_set(Lset::of(&[layer]));
            } else if line.testline("ZAux") {
                let (_, end) = line.int_parse(4);
                let mut save = end;
                let bad = || IoError::new("Bad ZAux for CZONE_CONTAINER ''");
                let hopt = line.strtok(Some(end), &mut save).ok_or_else(bad)?;
                outline_hatch = match line.at(hopt) {
                    b'N' => HatchStyle::NoHatch,
                    b'E' => HatchStyle::DiagonalEdge,
                    b'F' => HatchStyle::DiagonalFull,
                    _ => return Err(bad()),
                };
            } else if line.testline("ZSmoothing") {
                let (smoothing, end) = line.int_parse(10);
                let (radius, _) = self.biu_parse(&line, end)?;
                zone.corner_smoothing = match smoothing {
                    0 => CornerSmoothing::None,
                    1 => CornerSmoothing::Chamfer,
                    2 => CornerSmoothing::Fillet,
                    _ => return Err(IoError::new("Bad ZSmoothing for CZONE_CONTAINER ''")),
                };
                zone.corner_radius = radius;
            } else if line.testline("ZKeepout") {
                zone.is_rule_area = true;
                zone.do_not_allow_pads = false;
                zone.do_not_allow_footprints = false;
                let mut save = 0;
                let mut token = line.strtok(Some(8), &mut save);
                while let Some(at) = token {
                    let key = line.c_str(at).to_vec();
                    if matches!(key.as_slice(), b"tracks" | b"vias" | b"copperpour") {
                        let value = line.strtok(None, &mut save);
                        let not_allowed = value.is_some_and(|v| line.at(v) == b'N');
                        match key.as_slice() {
                            b"tracks" => zone.do_not_allow_tracks = not_allowed,
                            b"vias" => zone.do_not_allow_vias = not_allowed,
                            _ => zone.do_not_allow_zone_fills = not_allowed,
                        }
                    }
                    token = line.strtok(None, &mut save);
                }
            } else if line.testline("ZOptions") {
                let (fill_mode, end) = line.int_parse(8);
                let (_, end) = line.int_parse(end);
                if fill_mode != 0 && self.show_legacy_segment_zone_warning {
                    self.warnings.push(
                        "The legacy segment zone fill mode is no longer supported.\nZone fills will be converted on a best-effort basis.".into(),
                    );
                    self.show_legacy_segment_zone_warning = false;
                }
                let fill_state = line.at(end + 1);
                let (gap, end) = self.biu_parse(&line, end + 2)?;
                let (spoke, _) = self.biu_parse(&line, end)?;
                zone.fill_mode = ZoneFillMode::Polygons;
                zone.is_filled = fill_state == b'S';
                zone.thermal_gap = gap;
                zone.thermal_spoke_width = spoke;
            } else if line.testline("ZClearance") {
                let (clearance, end) = self.biu_parse(&line, 10)?;
                let mut save = end;
                let option = line.strtok(Some(end), &mut save).map_or(0, |at| line.at(at));
                zone.pad_connection = match option {
                    b'I' => ZoneConnection::Full,
                    b'T' => ZoneConnection::Thermal,
                    b'H' => ZoneConnection::ThtThermal,
                    b'X' => ZoneConnection::None,
                    _ => return Err(IoError::new("Bad ZClearance padoption for CZONE_CONTAINER ''")),
                };
                zone.clearance = clearance;
            } else if line.testline("ZMinThickness") {
                zone.min_thickness = self.biu_parse(&line, 13)?.0;
            } else if line.testline("ZPriority") {
                zone.priority = line.int_parse(9).0 as u32;
            } else if line.testline("$POLYSCORNERS") {
                let mut polys = ShapePolySet::new();
                let mut make_new_outline = true;
                while let Some(line) = self.read_line() {
                    if line.testline("$endPOLYSCORNERS") {
                        break;
                    }
                    let (x, end) = self.biu_parse(&line, 0)?;
                    let (y, end) = self.biu_parse(&line, end)?;
                    if make_new_outline {
                        polys.new_outline();
                    }
                    polys.append(V2 { x, y }, -1, -1);
                    make_new_outline = line.int_parse(end).0 != 0;
                }
                fill = Some(polys);
            } else if line.testline("$FILLSEGMENTS") {
                while let Some(line) = self.read_line() {
                    if line.testline("$endFILLSEGMENTS") {
                        break;
                    }
                    let (_, end) = self.biu_parse(&line, 0)?;
                    let (_, end) = self.biu_parse(&line, end)?;
                    let (_, end) = self.biu_parse(&line, end)?;
                    self.biu_parse(&line, end)?;
                }
            } else if line.testline("$endCZONE_OUTLINE") {
                if zone.is_rule_area {
                    zone.net = self.connected_net(0, zone.is_on_copper_layer());
                }
                let layer = zone.first_layer();
                if let Some(mut polys) = fill {
                    if zone.min_thickness > 0 {
                        polys.inflate_with_linked_holes(zone.min_thickness / 2, CornerStrategy::RoundAllCorners, ARC_HIGH_DEF / 2);
                    }
                    let outlines = (0..polys.outline_count())
                        .map(|i| {
                            let mut chain = LineChain { closed: true, ..LineChain::default() };
                            for point in polys.coutline(i).cpoints() {
                                chain.append(*point);
                            }
                            chain
                        })
                        .collect();
                    zone.fills.insert(layer, ZoneFill { outlines, ..ZoneFill::default() });
                }
                zone.outline = outline;
                if zone.total_vertices() > 2 {
                    if !zone.is_on_copper_layer() {
                        zone.fill_mode = ZoneFillMode::Polygons;
                        zone.net = self.connected_net(0, false);
                    }
                    zone.hatch_style = outline_hatch;
                    zone.hatch_pitch = ZONE_BORDER_HATCH_DIST.clamp(ZONE_BORDER_HATCH_MIN, ZONE_BORDER_HATCH_MAX);
                    self.board.zones.push(zone.into());
                }
                return Ok(());
            }
        }
        Err(IoError::new("Missing '$endCZONE_OUTLINE'"))
    }

    pub(super) fn load_dimension(&mut self) -> Result<(), IoError> {
        let mut dim = Dimension::new(DimensionKind::Aligned { height: 0, extension_height: 0 });
        let mut cross_bar_o = V2::default();
        let mut cross_bar_f = V2::default();
        while let Some(mut line) = self.read_line() {
            if line.testline("$endCOTATION") {
                let (crossbar_start, crossbar_end) = (cross_bar_f, cross_bar_o);
                let height = (f64::from(crossbar_start.x) - f64::from(dim.start.x), f64::from(crossbar_start.y) - f64::from(dim.start.y));
                let cross_bar =
                    (f64::from(crossbar_end.x) - f64::from(crossbar_start.x), f64::from(crossbar_end.y) - f64::from(crossbar_start.y));
                let norm = height.0.hypot(height.1);
                let value = if height.0 * cross_bar.1 - height.1 * cross_bar.0 > 0.0 { -norm } else { norm };
                if let DimensionKind::Aligned { extension_height, .. } = dim.kind {
                    dim.kind = DimensionKind::Aligned { height: value as i32, extension_height };
                }
                dim.update();
                self.board.drawings.push(Drawing::Dimension(Box::new(dim)));
                return Ok(());
            } else if line.testline("Va") {
                self.biu_parse(&line, 2)?;
            } else if line.testline("Ge") {
                let (_, end) = line.int_parse(2);
                let (layer_num, end) = line.int_parse(end);
                let mut save = end;
                let uuid = line.strtok(Some(end), &mut save);
                dim.text.layer = leg_layer2new(self.cu_count, layer_num);
                dim.text.uuid = uuid.and_then(|at| Kiid::parse(&from_utf8(line.c_str(at)))).unwrap_or_else(Kiid::random);
            } else if line.testline("Te") {
                let text = from_utf8(&line.read_delimited_text_limited(2, 2048).0);
                dim.override_text = Some(text);
                dim.units_format = 0;
                dim.auto_units = true;
            } else if line.testline("Po") {
                let (pos_x, end) = self.biu_parse(&line, 2)?;
                let (pos_y, end) = self.biu_parse(&line, end)?;
                let (width, end) = self.biu_parse(&line, end)?;
                let (height, end) = self.biu_parse(&line, end)?;
                let (thickness, end) = self.biu_parse(&line, end)?;
                let (orient, end) = self.deg_parse(&line, end)?;
                let mut save = end;
                let mirror = line.strtok(Some(end), &mut save);
                dim.text.base.pos = V2 { x: pos_x, y: pos_y };
                dim.text.base.set_text_size(V2 { x: width, y: height });
                dim.text.base.mirrored = mirror.is_some_and(|at| line.at(at) == b'0');
                dim.text.base.stroke_width = thickness;
                dim.text.base.set_text_angle(orient);
            } else if line.testline("Sb") {
                let (_, end) = self.biu_parse(&line, 2)?;
                let (ox, end) = self.biu_parse(&line, end)?;
                let (oy, end) = self.biu_parse(&line, end)?;
                let (fx, end) = self.biu_parse(&line, end)?;
                let (fy, end) = self.biu_parse(&line, end)?;
                let (width, _) = self.biu_parse(&line, end)?;
                dim.line_thickness = width;
                cross_bar_o = V2 { x: ox, y: oy };
                cross_bar_f = V2 { x: fx, y: fy };
            } else if line.testline("Sd") || line.testline("Sg") {
                let (_, end) = line.int_parse(2);
                let (x, end) = self.biu_parse(&line, end)?;
                let (y, end) = self.biu_parse(&line, end)?;
                let (_, end) = self.biu_parse(&line, end)?;
                self.biu_parse(&line, end)?;
                if line.testline("Sd") {
                    dim.start = V2 { x, y };
                } else {
                    dim.end = V2 { x, y };
                }
            } else if ["S1", "S2", "S3", "S4"].iter().any(|key| line.testline(key)) {
                let (_, end) = line.int_parse(2);
                let (_, end) = self.biu_parse(&line, end)?;
                let (_, end) = self.biu_parse(&line, end)?;
                let (_, end) = self.biu_parse(&line, end)?;
                self.biu_parse(&line, end)?;
            }
        }
        Err(IoError::new("Missing '$endCOTATION'"))
    }

    pub(super) fn load_pcb_target(&mut self) -> Result<(), IoError> {
        while let Some(mut line) = self.read_line() {
            if line.testline("$EndPCB_TARGET") || line.testline("$EndMIREPCB") {
                return Ok(());
            } else if line.testline("Po") {
                let (shape, end) = line.int_parse(2);
                let (layer_num, end) = line.int_parse(end);
                let (pos_x, end) = self.biu_parse(&line, end)?;
                let (pos_y, end) = self.biu_parse(&line, end)?;
                let (size, end) = self.biu_parse(&line, end)?;
                let (width, end) = self.biu_parse(&line, end)?;
                let mut save = end;
                let uuid = line.strtok(Some(end), &mut save);
                let layer_num = layer_num.clamp(FIRST_NON_COPPER_LAYER, LAST_NON_COPPER_LAYER);
                self.board.drawings.push(Drawing::Target(Target {
                    is_x: shape != 0,
                    pos: V2 { x: pos_x, y: pos_y },
                    size,
                    width,
                    layer: leg_layer2new(self.cu_count, layer_num),
                    locked: false,
                    uuid: uuid.and_then(|at| Kiid::parse(&from_utf8(line.c_str(at)))).unwrap_or_else(Kiid::random),
                }));
            }
        }
        Err(IoError::new("Missing '$EndDIMENSION'"))
    }
}
