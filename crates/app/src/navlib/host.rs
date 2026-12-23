// Port of KiCad 10.0.8 3d-viewer/3d_navlib/nl_3d_viewer_plugin.cpp, 3d-viewer/3d_navlib/nl_footprint_properties_plugin_impl.cpp (the profile of the 3D preview of Footprint Properties: model extents 1.3 times the box, and the commands without pivotCenter, material, attribute and show), pcbnew/navlib/nl_pcbnew_plugin.cpp and eeschema/navlib/nl_schematic_plugin.cpp (the plugin of each frame: it connects when its canvas gets the focus, and it is on only when the advanced setting 3DConnexionDriver is on), common/navlib/navlib_safe_init.cpp (an init that fails is not tried again), and the exportCommandsAndImages of the three plugin implementations (the command tree: one category for each tool name, the commands with a menu label).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::c_long;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use kelvin_engine::action::{ACTIONS, Action};

use super::abi;
use super::loader::Library;
use super::plane::{self, Plane, Refused};
use super::session::{Answer, Command, CommandItem, CommandSet, Data, Mailbox, Profile, Session};
use super::spnav::{Event, Spnav};
use crate::shell::{BOARD, SHEET, State, View};
use crate::shell::viewer3d::navlib::{self as nav3d, NavError, NavlibPlugin};
use crate::shell::viewer3d::spnav as spnav3d;

#[derive(Default)]
pub struct Navlib {
    mailbox: Arc<Mailbox>,
    library: Option<Option<Arc<Library>>>,
    sessions: HashMap<Profile, Session>,
    refused: HashSet<Profile>,
    focused: Option<Profile>,
    viewer3d: Option<NavlibPlugin>,
    preview: Option<NavlibPlugin>,
    planes: HashMap<Profile, Plane>,
    spnav: Option<Option<Spnav>>,
}

impl Navlib {
    #[cfg(test)]
    pub fn with_library(library: Arc<Library>) -> Navlib {
        Navlib { library: Some(Some(library)), ..Navlib::default() }
    }

    #[cfg(test)]
    pub fn without_library() -> Navlib {
        Navlib { library: Some(None), spnav: Some(None), ..Navlib::default() }
    }

    fn library(&mut self) -> Option<Arc<Library>> {
        self.library.get_or_insert_with(|| Library::system().ok().map(Arc::new)).clone()
    }
}

fn profile_of(view: View) -> Option<Profile> {
    match view {
        View::Board3d => Some(Profile::Viewer3d),
        View::Board => Some(Profile::Pcbnew),
        View::Schematic => Some(Profile::Schematic),
        _ => None,
    }
}

fn refuse(code: c_long) -> c_long {
    abi::make_result_code(code)
}

fn nav_error(error: NavError) -> c_long {
    refuse(match error {
        NavError::InvalidOperation => abi::INVALID_OPERATION,
        NavError::NoDataAvailable => abi::NO_DATA_AVAILABLE,
        NavError::Error => abi::ERROR,
    })
}

fn plane_error(error: Refused) -> c_long {
    refuse(match error {
        Refused::Error => abi::ERROR,
    })
}

pub fn poll(s: &mut State) -> bool {
    let mut busy = connect(s) | spnav_events(s);
    for call in s.navlib.mailbox.take() {
        busy = true;
        let answer = dispatch(s, call.profile, call.name, call.write, &call.data);
        call.answer(answer);
    }
    busy
}

fn spnav_events(s: &mut State) -> bool {
    let waker = s.waker.clone().unwrap_or_else(|| Arc::new(|| {}));
    let Some(spnav) = s.navlib.spnav.get_or_insert_with(|| Spnav::system(waker).ok()) else { return false };
    let events = spnav.take();
    let previewing = s.viewer3d.models_panel.is_some() && s.viewer3d.preview.built.is_some();
    let canvas = match s.ui.view {
        _ if previewing => None,
        View::Board3d => None,
        View::Board => Some(BOARD),
        View::Schematic => Some(SHEET),
        _ => return false,
    };
    let camera = if previewing { &mut s.viewer3d.preview.camera } else { &mut s.viewer3d.camera };
    for event in &events {
        match (*event, canvas) {
            (Event::Pan { x, y, z }, None) => spnav3d::on_pan(camera, &s.ui.common, x, y, z),
            (Event::Rotate { rx, ry, rz }, None) => spnav3d::on_rotate(camera, &s.ui.common, rx, ry, rz),
            (Event::Pan { x, y, z }, Some(canvas)) => plane::on_pan(&mut s.canvases[canvas], &s.ui.common, x, y, z),
            _ => {}
        }
    }
    !events.is_empty()
}

fn connect(s: &mut State) -> bool {
    if let Some(waker) = s.waker.clone() {
        s.navlib.mailbox.connect(waker);
    }
    let previewing = s.viewer3d.models_panel.is_some() && s.viewer3d.preview.built.is_some();
    let wanted = if !s.ui.advanced.use_3d_connexion_driver { None } else if previewing { Some(Profile::FootprintProperties) } else { profile_of(s.ui.view) };
    if wanted == s.navlib.focused {
        return false;
    }
    let before = s.navlib.focused;
    if let Some(previous) = s.navlib.focused.take() {
        if let Some(session) = s.navlib.sessions.get(&previous) {
            let _ = session.set_focus(false);
        }
    }
    let Some(profile) = wanted else { return true };
    if !s.navlib.sessions.contains_key(&profile) && !s.navlib.refused.contains(&profile) {
        match open_session(&mut s.navlib, profile) {
            Some(session) => {
                s.navlib.sessions.insert(profile, session);
            }
            None => {
                s.navlib.refused.insert(profile);
            }
        }
    }
    if let Some(session) = s.navlib.sessions.get(&profile) {
        let _ = session.set_focus(true);
        s.navlib.focused = Some(profile);
    }
    s.navlib.focused != before
}

fn open_session(navlib: &mut Navlib, profile: Profile) -> Option<Session> {
    let library = navlib.library()?;
    let mailbox = navlib.mailbox.clone();
    catch_unwind(AssertUnwindSafe(|| {
        let mut session = Session::open(library, profile, mailbox).ok()?;
        session.enable_navigation(true).ok()?;
        session.put_frame_timing_source_space_mouse().ok()?;
        session.add_command_set(&command_set(profile, ACTIONS.iter())).ok()?;
        Some(session)
    }))
    .ok()
    .flatten()
}

struct Category {
    id: String,
    label: String,
    items: Vec<Entry>,
}

enum Entry {
    Category(usize),
    Command(Command),
}

fn ensure_category(arena: &mut Vec<Category>, known: &mut BTreeMap<String, usize>, path: &str) -> usize {
    if let Some(at) = known.get(path) {
        return *at;
    }
    let (parent, name) = match path.rfind('.') {
        Some(dot) => (ensure_category(arena, known, &path[..dot]), &path[dot + 1..]),
        None => (0, path),
    };
    arena.push(Category { id: path.to_owned(), label: name.to_owned(), items: Vec::new() });
    let at = arena.len() - 1;
    known.insert(path.to_owned(), at);
    arena[parent].items.push(Entry::Category(at));
    at
}

fn items_of(arena: &[Category], at: usize) -> Vec<CommandItem> {
    arena[at]
        .items
        .iter()
        .map(|entry| match entry {
            Entry::Category(child) => CommandItem::Category { id: arena[*child].id.clone(), label: arena[*child].label.clone(), items: items_of(arena, *child) },
            Entry::Command(command) => CommandItem::Command(command.clone()),
        })
        .collect()
}

pub fn command_set<'a>(profile: Profile, actions: impl Iterator<Item = &'a Action>) -> CommandSet {
    let (id, label) = profile.command_set();
    let mut arena = vec![Category { id: id.to_owned(), label: label.to_owned(), items: Vec::new() }];
    let mut known = BTreeMap::new();
    let skipped = if matches!(profile, Profile::Viewer3d | Profile::FootprintProperties) { "pcbnew." } else { "3DViewer." };
    let unusable = ["3DViewer.Control.pivotCenter", "3DViewer.Control.material", "3DViewer.Control.attribute", "3DViewer.Control.show"];
    for action in actions {
        let label = action.get_menu_label();
        if label.is_empty() || action.name.starts_with(skipped) || (profile == Profile::FootprintProperties && unusable.iter().any(|prefix| action.name.starts_with(prefix))) {
            continue;
        }
        let category = ensure_category(&mut arena, &mut known, action.get_tool_name());
        arena[category].items.push(Entry::Command(Command { id: action.name.to_owned(), label: label.to_owned(), description: action.get_description().to_owned() }));
    }
    CommandSet { id: id.to_owned(), label: label.to_owned(), items: items_of(&arena, 0) }
}

fn dispatch(s: &mut State, profile: Profile, name: &str, write: bool, data: &Data) -> Answer {
    match profile {
        Profile::Viewer3d | Profile::FootprintProperties => viewer3d(s, profile, name, write, data),
        Profile::Pcbnew => plane_view(s, profile, BOARD, View::Board, name, write, data),
        Profile::Schematic => plane_view(s, profile, SHEET, View::Schematic, name, write, data),
    }
}

fn matrix(data: &Data) -> Result<plane::Matrix, c_long> {
    match data {
        Data::Matrix(matrix) => Ok(*matrix),
        _ => Err(refuse(abi::INVALID_ARGUMENT)),
    }
}

fn bounds(data: &Data) -> Result<plane::Box3, c_long> {
    match data {
        Data::Bounds(bounds) => Ok(*bounds),
        _ => Err(refuse(abi::INVALID_ARGUMENT)),
    }
}

fn point(data: &Data) -> Result<plane::Point, c_long> {
    match data {
        Data::Point(point) => Ok(*point),
        _ => Err(refuse(abi::INVALID_ARGUMENT)),
    }
}

fn flag(data: &Data) -> bool {
    matches!(data, Data::Bool(true))
}

fn done() -> Answer {
    Ok(Data::None)
}

const BOUNDING_BOX_SCALE_FACTOR: f32 = 1.3;

fn viewer3d(s: &mut State, profile: Profile, name: &str, write: bool, data: &Data) -> Answer {
    let previewing = profile == Profile::FootprintProperties;
    let bounding_box = if previewing {
        s.viewer3d.preview.built.as_ref().map(|built| {
            let (min, max) = (built.adapter.board_bounding_box.min, built.adapter.board_bounding_box.max);
            let diff = [0, 1, 2].map(|axis| (BOUNDING_BOX_SCALE_FACTOR - 1.0) / 2.0 * (max[axis] - min[axis]));
            ([0, 1, 2].map(|axis| min[axis] - diff[axis]), [0, 1, 2].map(|axis| max[axis] + diff[axis]))
        })
    } else {
        s.viewer3d.built.as_ref().map(|built| (built.adapter.board_bounding_box.min, built.adapter.board_bounding_box.max))
    };
    if name == abi::COMMANDS_ACTIVE_COMMAND {
        let Data::Text(command) = data else { return Err(refuse(abi::INVALID_ARGUMENT)) };
        if previewing {
            return Err(refuse(abi::INVALID_OPERATION));
        }
        return nav3d::set_active_command(s, command).map(|()| Data::None).map_err(nav_error);
    }
    let (slot, camera) = if previewing { (&mut s.navlib.preview, &mut s.viewer3d.preview.camera) } else { (&mut s.navlib.viewer3d, &mut s.viewer3d.camera) };
    let plugin = slot.get_or_insert_with(|| NavlibPlugin::new(&*camera));
    let not_supported = || Err(refuse(abi::FUNCTION_NOT_SUPPORTED));
    match (name, write) {
        (abi::MOTION, true) => {
            plugin.moving = flag(data);
            done()
        }
        (abi::TRANSACTION, true) => done(),
        (abi::COORDINATE_SYSTEM, false) => Ok(Data::Matrix(nav3d::COORDINATE_SYSTEM)),
        (abi::VIEWS_FRONT, false) => Ok(Data::Matrix(nav3d::FRONT_VIEW)),
        (abi::VIEW_AFFINE, false) => Ok(Data::Matrix(plugin.get_camera_matrix(camera))),
        (abi::VIEW_AFFINE, true) => plugin.set_camera_matrix(camera, &matrix(data)?).map(|()| Data::None).map_err(nav_error),
        (abi::VIEW_CONSTRUCTION_PLANE, false) | (abi::VIEW_TARGET, false) | (abi::SELECTION_EXTENTS, false) | (abi::SELECTION_AFFINE, false) => Err(refuse(abi::NO_DATA_AVAILABLE)),
        (abi::VIEW_EXTENTS, false) => plugin.get_view_extents(camera).map(Data::Bounds).map_err(nav_error),
        (abi::VIEW_EXTENTS, true) => plugin.set_view_extents(camera, &bounds(data)?).map(|()| Data::None).map_err(nav_error),
        (abi::VIEW_FOV, false) => Ok(Data::Double(plugin.get_view_fov(camera))),
        (abi::VIEW_FOV, true) | (abi::VIEW_TARGET, true) | (abi::POINTER_POSITION, true) | (abi::HIT_APERTURE, true) | (abi::HIT_SELECTION_ONLY, true) | (abi::EVENTS_KEY_PRESS, true) | (abi::EVENTS_KEY_RELEASE, true) => not_supported(),
        (abi::VIEW_FRUSTUM, false) => plugin.get_view_frustum(camera).map(Data::Bounds).map_err(nav_error),
        (abi::VIEW_FRUSTUM, true) => Err(refuse(abi::PERMISSION_DENIED)),
        (abi::VIEW_PERSPECTIVE, false) => Ok(Data::Bool(plugin.is_view_perspective(camera))),
        (abi::VIEW_ROTATABLE, false) => Ok(Data::Bool(true)),
        (abi::POINTER_POSITION, false) => plugin.get_pointer_position(camera).map(Data::Point).ok_or_else(|| refuse(abi::NO_DATA_AVAILABLE)),
        (abi::PIVOT_POSITION, false) => Ok(Data::Point(plugin.get_pivot_position(camera))),
        (abi::PIVOT_POSITION, true) => {
            plugin.set_pivot_position(camera, &point(data)?);
            done()
        }
        (abi::PIVOT_USER, false) => Ok(Data::Bool(false)),
        (abi::PIVOT_VISIBLE, false) => Ok(Data::Bool(plugin.pivot_visible)),
        (abi::PIVOT_VISIBLE, true) => {
            plugin.pivot_visible = flag(data);
            done()
        }
        (abi::HIT_LOOKFROM, true) => {
            plugin.set_hit_look_from(&point(data)?);
            done()
        }
        (abi::HIT_DIRECTION, true) => {
            plugin.set_hit_direction(&point(data)?);
            done()
        }
        (abi::HIT_LOOKAT, false) => plugin.get_hit_look_at(bounding_box.ok_or_else(|| refuse(abi::NO_DATA_AVAILABLE))?).map(Data::Point).map_err(nav_error),
        (abi::MODEL_EXTENTS, false) => bounding_box.map(|extent| Data::Bounds(plugin.get_model_extents(extent))).ok_or_else(|| refuse(abi::NO_DATA_AVAILABLE)),
        (abi::SELECTION_EMPTY, false) => Ok(Data::Bool(true)),
        (abi::SELECTION_AFFINE, true) => Err(refuse(abi::INVALID_OPERATION)),
        (abi::SETTINGS_CHANGED, true) => done(),
        _ => Err(refuse(abi::PROPERTY_NOT_FOUND)),
    }
}

fn plane_view(s: &mut State, profile: Profile, canvas: usize, view: View, name: &str, write: bool, data: &Data) -> Answer {
    if name == abi::COMMANDS_ACTIVE_COMMAND {
        let Data::Text(command) = data else { return Err(refuse(abi::INVALID_ARGUMENT)) };
        return nav3d::set_active_command(s, command).map(|()| Data::None).map_err(nav_error);
    }
    let extent = s.view_extent(view);
    let pointer = s.ui.pointer;
    let plane = s.navlib.planes.entry(profile).or_insert_with(|| Plane::new(&s.canvases[canvas]));
    let canvas = &mut s.canvases[canvas];
    let invalid = || Err(refuse(abi::INVALID_OPERATION));
    match (name, write) {
        (abi::MOTION, true) => {
            plane.moving = flag(data);
            done()
        }
        (abi::TRANSACTION, true) => done(),
        (abi::COORDINATE_SYSTEM, false) => Ok(Data::Matrix(plane::COORDINATE_SYSTEM)),
        (abi::VIEWS_FRONT, false) => Ok(Data::Matrix(plane::FRONT_VIEW)),
        (abi::VIEW_AFFINE, false) => Ok(Data::Matrix(plane.camera_matrix(canvas))),
        (abi::VIEW_AFFINE, true) => plane.set_camera_matrix(canvas, &matrix(data)?).map(|()| Data::None).map_err(plane_error),
        (abi::VIEW_EXTENTS, false) => Ok(Data::Bounds(plane.view_extents(canvas))),
        (abi::VIEW_EXTENTS, true) => plane.set_view_extents(canvas, &bounds(data)?).map(|()| Data::None).map_err(plane_error),
        (abi::VIEW_PERSPECTIVE, false) | (abi::VIEW_ROTATABLE, false) | (abi::SELECTION_EMPTY, false) => Ok(Data::Bool(name == abi::SELECTION_EMPTY)),
        (abi::POINTER_POSITION, false) => Ok(Data::Point(plane.pointer_position(canvas, pointer))),
        (abi::MODEL_EXTENTS, false) => Plane::model_extents(canvas, extent).map(Data::Bounds).ok_or_else(|| refuse(abi::NO_DATA_AVAILABLE)),
        (abi::VIEW_CONSTRUCTION_PLANE, false) | (abi::VIEW_TARGET, false) | (abi::HIT_LOOKAT, false) | (abi::SELECTION_EXTENTS, false) | (abi::SELECTION_AFFINE, false) => Err(refuse(abi::NO_DATA_AVAILABLE)),
        (abi::VIEW_FOV, _) | (abi::VIEW_FRUSTUM, _) | (abi::VIEW_TARGET, true) | (abi::PIVOT_POSITION, _) | (abi::PIVOT_USER, false) | (abi::PIVOT_VISIBLE, _) | (abi::HIT_LOOKFROM, true) | (abi::HIT_DIRECTION, true) | (abi::HIT_APERTURE, true) | (abi::HIT_SELECTION_ONLY, true) | (abi::SELECTION_AFFINE, true) => invalid(),
        (abi::POINTER_POSITION, true) | (abi::EVENTS_KEY_PRESS, true) | (abi::EVENTS_KEY_RELEASE, true) => Err(refuse(abi::FUNCTION_NOT_SUPPORTED)),
        (abi::SETTINGS_CHANGED, true) => done(),
        _ => Err(refuse(abi::PROPERTY_NOT_FOUND)),
    }
}
