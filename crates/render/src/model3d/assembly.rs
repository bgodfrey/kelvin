use std::collections::BTreeMap;

use kelvin_engine::assembly::{Loaded, Report};
use kelvin_engine::pcb::model3d::cache::ModelCache;

pub type Caches = BTreeMap<String, ModelCache>;

pub fn caches(loaded: &Loaded) -> Caches {
    loaded
        .boards
        .iter()
        .map(|(id, one)| {
            let folder = one.file.parent().unwrap_or(&loaded.dir);
            (
                id.clone(),
                ModelCache::new(one.project.as_deref(), folder)
                    .substituting_missing_wrl()
                    .with_installed_libraries(),
            )
        })
        .collect()
}

mod check;
mod distance;
pub use check::Clearance;

pub fn clearances(loaded: &Loaded, caches: &mut Caches) -> Vec<Clearance> {
    scene(loaded, caches).clearances(&loaded.assembly)
}

pub fn fit(loaded: &Loaded, caches: &mut Caches) -> Report {
    scene(loaded, caches).fit(loaded)
}

#[derive(Clone)]
pub struct Shot {
    pub size: (u32, u32),
    pub tilt_degrees: f32,
    pub turn_degrees: f32,
    pub hidden: Vec<String>,
    pub marked: Vec<String>,
    pub apart: f64,
}

pub fn picture(loaded: &Loaded, caches: &mut Caches, shot: &Shot) -> Result<Vec<u8>, String> {
    scene(loaded, caches).picture(&loaded.assembly, shot)
}

mod drawing;
use super::fit::{Solid, Tree, block, load_case, plate, solid};
use distance::Transform;
use kelvin_engine::assembly::{Assembly, PartRef, Place, Pose, Role, Shape};
use kelvin_engine::pcb::model3d::placement::model_instances;
use std::sync::Arc;

type Point = [f64; 3];
type Triangle = [Point; 3];

struct Body {
    place: Place,
    index: usize,
    mesh: Arc<Solid>,
    local: Option<Transform>,
    color: [u8; 3],
}

impl Body {
    fn id(&self) -> &str {
        match &self.place {
            Place::Board(id) | Place::Thing(id) => id,
            Place::Part(part) => &part.board,
            _ => unreachable!(),
        }
    }

    fn transform(&self, pose: Pose) -> Transform {
        self.local
            .map_or_else(|| Transform::new(pose), |map| map.placed(pose))
    }

    fn pose(&self, assembly: &Assembly) -> Option<Pose> {
        if let Place::Thing(id) = &self.place {
            assembly
                .things
                .iter()
                .find(|t| &t.id == id)?
                .places
                .get(self.index)
                .copied()
        } else {
            assembly
                .boards
                .iter()
                .find(|b| b.id == self.id())
                .map(|b| b.pose)
        }
    }
}

pub struct Scene {
    bodies: Vec<Body>,
    missing: Vec<Place>,
    surfaces: BTreeMap<String, Vec<(Triangle, [u8; 3])>>,
}

fn ring(tris: &mut Vec<Triangle>, outer: f64, inner: f64, bottom: f64, top: f64) {
    let section = |i: usize| {
        let (s, c) = ((i % 64) as f64 * std::f64::consts::TAU / 64.).sin_cos();
        [(outer, bottom), (outer, top), (inner, top), (inner, bottom)]
            .map(|(d, z)| [c * d / 2., s * d / 2., z])
    };
    for i in 0..64 {
        let (a, b) = (section(i), section(i + 1));
        for j in 0..4 {
            let k = (j + 1) % 4;
            if a[j] != b[j] {
                tris.push([a[j], b[j], a[k]]);
            }
            if a[k] != b[k] {
                tris.push([b[j], b[k], a[k]]);
            }
        }
    }
}

fn shape_mesh(shape: &Shape, loaded: &Loaded) -> Option<Solid> {
    let mut tris = Vec::new();
    match *shape {
        Shape::Step { ref file } => return solid(&load_case(&loaded.dir.join(file)).ok()?, None),
        Shape::Block { size: [x, y, z] } => {
            return Some(block([[-x / 2., -y / 2., 0.], [x / 2., y / 2., z]]));
        }
        Shape::Tube {
            outer,
            inner,
            length,
        } => ring(&mut tris, outer, inner, 0., length),
        Shape::Screw {
            thread,
            length,
            head,
            head_height,
        } => {
            ring(&mut tris, thread, 0., -length, 0.);
            ring(&mut tris, head, 0., 0., head_height);
        }
    }
    let tree = Tree::build(&mut tris);
    Some(Solid { tris, tree })
}

pub fn scene(loaded: &Loaded, caches: &mut Caches) -> Scene {
    let mut bodies = Vec::new();
    let mut meshes = BTreeMap::new();
    let mut missing = Vec::new();
    for link in &loaded.assembly.boards {
        let Some(one) = loaded.boards.get(&link.id) else {
            continue;
        };
        let board = &one.board;
        let half = f64::from(board.design.board_thickness) / 2e6;
        let [x, y] = link.origin;
        if let Some(mesh) = plate(board, 0.) {
            bodies.push(Body {
                place: Place::Board(link.id.clone()),
                index: 0,
                mesh: Arc::new(mesh),
                local: Some(Transform::new(Pose {
                    at: [-x, y, -half],
                    turn: [0.; 3],
                })),
                color: [36, 119, 99],
            });
        } else {
            missing.push(Place::Board(link.id.clone()));
        }
        let cache = caches.entry(link.id.clone()).or_insert_with(|| {
            ModelCache::new(
                one.project.as_deref(),
                one.file.parent().unwrap_or(&loaded.dir),
            )
            .substituting_missing_wrl()
            .with_installed_libraries()
        });
        let mut instances = model_instances(board, (x, y)).into_iter().peekable();
        for (index, fp) in board.footprints.iter().enumerate() {
            let place = Place::Part(PartRef {
                board: link.id.clone(),
                reference: fp.reference().to_owned(),
            });
            let origin = cache.origin(board, fp);
            let mut found = false;
            let mut failed = false;
            while let Some(mut instance) = instances.next_if(|m| m.footprint == index) {
                if instance.dnp {
                    continue;
                }
                instance.translation[2] -= half;
                let Some(path) = cache.resolve_loadable(&instance.filename, &origin) else {
                    failed = true;
                    continue;
                };
                if instance.scale.contains(&0.) {
                    failed = true;
                    continue;
                }
                let Some((mesh, color)) = meshes
                    .entry(path)
                    .or_insert_with_key(|path| {
                        let model = cache.resolved_model(
                            path,
                            path.metadata().and_then(|m| m.modified()).ok(),
                        )?;
                        let mesh = solid(model, None)?;
                        let color = model
                            .meshes
                            .iter()
                            .max_by_key(|m| m.face_idx.len())
                            .and_then(|m| model.materials.get(m.material_idx as usize))
                            .map_or([82, 89, 99], |m| m.diffuse.map(|c| (34. + c * 190.) as u8));
                        Some((Arc::new(mesh), color))
                    })
                    .as_ref()
                else {
                    failed = true;
                    continue;
                };
                bodies.push(Body {
                    place: place.clone(),
                    index,
                    mesh: mesh.clone(),
                    color: *color,
                    local: Some(Transform::model(&instance)),
                });
                found = true;
            }
            let name = fp.fpid.format();
            if !fp.is_dnp() && (failed || !found) && !super::fit::bare(&name) {
                missing.push(place);
            }
        }
    }
    for thing in &loaded.assembly.things {
        let Some(shape) = &thing.shape else { continue };
        let place = Place::Thing(thing.id.clone());
        let Some(mesh) = shape_mesh(shape, loaded).map(Arc::new) else {
            missing.push(place);
            continue;
        };
        let color = match thing.role {
            Role::Case => [194, 204, 215],
            Role::Insert | Role::Standoff => [202, 155, 79],
            Role::Cable | Role::Battery => [59, 68, 84],
            _ => [144, 158, 173],
        };
        for index in 0..thing.places.len() {
            bodies.push(Body {
                place: place.clone(),
                index,
                mesh: mesh.clone(),
                local: None,
                color,
            });
        }
    }
    Scene {
        bodies,
        missing,
        surfaces: BTreeMap::new(),
    }
}
