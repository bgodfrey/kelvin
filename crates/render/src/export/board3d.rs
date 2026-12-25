use std::sync::Arc;

use kelvin_engine::geom::convert_basic_shapes_to_polygon::transform_circle_to_polygon;
use kelvin_engine::geom::shape::ErrorLoc;
use kelvin_engine::geom::shape_poly_set::ShapePolySet;
use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::export::vrml::loaded_board;
use kelvin_engine::pcb::export::{Reporter, Severity};
use kelvin_engine::pcb::footprint_hull::transform_hole_to_polygon;
use kelvin_engine::pcb::item_bbox::footprint_bbox;
use kelvin_engine::pcb::layer::{PcbLayerId, B_CU, B_MASK, B_PASTE, B_SILKS, F_CU, F_MASK, F_PASTE, F_SILKS};
use kelvin_engine::pcb::model3d::viewer::board_adapter::BoardAdapter;
use kelvin_engine::pcb::pad::PadAttrib;
use kelvin_engine::pcb::track::{BoardTrack, ViaType};
use kelvin_engine::project::Project;
use kelvin_engine::settings::eda_3d_viewer_settings::Eda3dViewerSettings;
use kelvin_engine::settings::layer_ids::{LAYER_3D_BOARD, LAYER_3D_SILKSCREEN_BOTTOM, LAYER_3D_SILKSCREEN_TOP, LAYER_3D_SOLDERMASK_BOTTOM, LAYER_3D_SOLDERMASK_TOP, LAYER_3D_SOLDERPASTE};

use super::ExportError;
use crate::model3d::dimension_shapes;

const HOLE_ERROR: i32 = 8_000;
const MINIMUM_STANDOFF_MM: f32 = 0.005;

pub struct Face {
    pub copper: ShapePolySet,
    pub exposed: ShapePolySet,
    pub openings: ShapePolySet,
    pub silk: ShapePolySet,
    pub paste: ShapePolySet,
    pub solid: ShapePolySet,
    pub mask_colour: [f32; 4],
    pub silk_colour: [f32; 3],
    pub z: f32,
    pub component_z: f32,
}

pub struct TentedCap {
    pub outline: ShapePolySet,
    pub front: bool,
}

pub struct BoardShape {
    pub front: Face,
    pub back: Face,
    pub substrate: ShapePolySet,
    pub holes: ShapePolySet,
    pub caps: Vec<TentedCap>,
    pub finish_colour: [f32; 3],
    pub min: [f64; 2],
    pub max: [f64; 2],
}

impl BoardShape {
    pub fn centre(&self) -> [f64; 2] {
        [(self.min[0] + self.max[0]) / 2.0, (self.min[1] + self.max[1]) / 2.0]
    }

    pub fn local(&self, point: V2, z: f32) -> [f32; 3] {
        let [cx, cy] = self.centre();
        [((f64::from(point.x) - cx) / 1e6) as f32, (-(f64::from(point.y) - cy) / 1e6) as f32, z]
    }
}

pub fn adapter(board: &Board, project: Option<&Project>, include_dnp: bool, reporter: &mut Reporter) -> Result<BoardAdapter, ExportError> {
    prepared(board, project, include_dnp, true, reporter)
}

pub fn viewer_adapter(board: &Board, project: Option<&Project>, include_dnp: bool, reporter: &mut Reporter) -> Result<BoardAdapter, ExportError> {
    prepared(board, project, include_dnp, false, reporter)
}

fn prepared(board: &Board, project: Option<&Project>, include_dnp: bool, outer_polygons_only: bool, reporter: &mut Reporter) -> Result<BoardAdapter, ExportError> {
    let (board, connectivity) = loaded_board(board, project.map(|project| &project.file));
    let cfg = Eda3dViewerSettings {
        render_engine: 0,
        render_opengl_copper_thickness: true,
        render_plated_and_bare_copper: true,
        render_use_board_editor_copper_colors: false,
        use_stackup_colors: true,
        render_show_zones: true,
        render_show_footprints_normal: true,
        render_show_footprints_insert: true,
        render_show_footprints_virtual: true,
        render_show_footprints_not_in_posfile: true,
        render_show_footprints_dnp: include_dnp,
        ..Eda3dViewerSettings::default()
    };
    let mut adapter = BoardAdapter::new(Arc::new(board), Arc::new(connectivity), dimension_shapes, cfg);
    adapter.outer_polygons_only = outer_polygons_only;
    let mut visible = adapter.visible_layers();
    for layer in [LAYER_3D_BOARD, LAYER_3D_SILKSCREEN_TOP, LAYER_3D_SILKSCREEN_BOTTOM, LAYER_3D_SOLDERMASK_TOP, LAYER_3D_SOLDERMASK_BOTTOM, LAYER_3D_SOLDERPASTE] {
        visible.set(layer, true);
    }
    adapter.set_visible_layers(&visible);
    let board = adapter.board.clone();
    let footprint_box = |index: usize| footprint_bbox(&board, &board.footprints[index], true).unwrap_or_default();
    adapter.init_settings(&footprint_box, reporter).map_err(|error| ExportError::Board(error.message))?;
    Ok(adapter)
}

#[derive(Default)]
struct Drills {
    front: ShapePolySet,
    back: ShapePolySet,
    any: ShapePolySet,
    caps: Vec<TentedCap>,
}

fn drills(board: &Board) -> Drills {
    let mut drills = Drills::default();
    for footprint in &board.footprints {
        for pad in &footprint.pads {
            if pad.attribute == PadAttrib::Npth || !(pad.is_on_layer(F_CU) || pad.is_on_layer(B_CU)) {
                continue;
            }
            let mut hole = ShapePolySet::new();
            transform_hole_to_polygon(pad, &mut hole, 0, HOLE_ERROR, ErrorLoc::Outside);
            drills.front.append_set(&hole);
            drills.back.append_set(&hole);
            drills.any.append_set(&hole);
        }
    }
    for track in &board.tracks {
        let BoardTrack::Via(via) = track else { continue };
        if via.via_type != ViaType::Through || via.padstack.drill.is_filled == Some(true) || via.padstack.drill.is_capped == Some(true) {
            continue;
        }
        let diameter = via.drill_value(&board.legacy, board.net_name(via.net));
        if diameter <= 0 {
            continue;
        }
        let (front, back) = (!via.is_tented(F_MASK, board), !via.is_tented(B_MASK, board));
        if !front && !back {
            continue;
        }
        let mut hole = ShapePolySet::new();
        transform_circle_to_polygon(&mut hole, via.pos, diameter / 2, HOLE_ERROR, ErrorLoc::Outside);
        drills.any.append_set(&hole);
        if front {
            drills.front.append_set(&hole);
        }
        if back {
            drills.back.append_set(&hole);
        }
        if front != back {
            drills.caps.push(TentedCap { outline: hole, front: !front });
        }
    }
    drills.front.simplify();
    drills.back.simplify();
    drills.any.simplify();
    drills
}

fn layer(adapter: &BoardAdapter, id: PcbLayerId) -> ShapePolySet {
    adapter.layers.layers_poly.get(&id).cloned().unwrap_or_default()
}

pub fn shape(adapter: &BoardAdapter, reporter: &mut Reporter) -> Result<BoardShape, ExportError> {
    let outline = &adapter.board_poly;
    if outline.outline_count() == 0 {
        return Err(ExportError::NoOutline);
    }
    let bounds = outline.bbox(0);
    let biu = adapter.biu_to_3d_units;
    let millimetres = |units: f32| (f64::from(units) / biu / 1e6) as f32;
    let body = millimetres(adapter.board_body_thickness_3du);
    let front_face = body / 2.0 + millimetres(adapter.front_copper_thickness_3du) + millimetres(adapter.front_mask_thickness_3du);
    let back_face = -body / 2.0 - millimetres(adapter.back_copper_thickness_3du) - millimetres(adapter.back_mask_thickness_3du);
    let drills = drills(&adapter.board);
    if drills.any.outline_count() > 5_000 {
        reporter.report(format!("{} drilled holes are cut", drills.any.outline_count()), Severity::Info);
    }
    let cut = |holes: &ShapePolySet| {
        let mut set = outline.clone();
        if holes.outline_count() > 0 {
            set.boolean_subtract(holes);
        }
        set
    };
    let (front_solid, (back_solid, substrate)) = rayon::join(|| cut(&drills.front), || rayon::join(|| cut(&drills.back), || cut(&drills.any)));
    let rgb = |c: [f32; 4]| [c[0], c[1], c[2]];
    let standoff = (millimetres(adapter.footprint_z_pos(false)) - front_face).max(MINIMUM_STANDOFF_MM);
    let face = |copper: PcbLayerId, mask: PcbLayerId, silk: PcbLayerId, paste: PcbLayerId, front: bool, solid: ShapePolySet| {
        let exposed = if front { adapter.layers.front_plated_copper_polys.clone() } else { adapter.layers.back_plated_copper_polys.clone() }.unwrap_or_default();
        Face {
            copper: layer(adapter, copper),
            exposed,
            openings: layer(adapter, mask),
            silk: layer(adapter, silk),
            paste: layer(adapter, paste),
            solid,
            mask_colour: if front { adapter.solder_mask_color_top } else { adapter.solder_mask_color_bot },
            silk_colour: rgb(if front { adapter.silk_screen_color_top } else { adapter.silk_screen_color_bot }),
            z: if front { front_face } else { back_face },
            component_z: if front { front_face + standoff } else { back_face - standoff },
        }
    };
    Ok(BoardShape {
        front: face(F_CU, F_MASK, F_SILKS, F_PASTE, true, front_solid),
        back: face(B_CU, B_MASK, B_SILKS, B_PASTE, false, back_solid),
        substrate,
        holes: drills.any,
        caps: drills.caps,
        finish_colour: rgb(adapter.copper_color),
        min: [f64::from(bounds.left()), f64::from(bounds.top())],
        max: [f64::from(bounds.right()), f64::from(bounds.bottom())],
    })
}
