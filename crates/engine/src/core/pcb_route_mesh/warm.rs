use std::collections::{BTreeMap, BTreeSet};

use crate::geom::V2;

use super::lattice::Lattice;
use super::negotiate::Mesh;
use super::nets::{Net, Path};
use super::stubs::Stub;

#[derive(Clone)]
pub(super) struct Warm {
    frame: (V2, i32, usize, usize),
    paths: BTreeMap<i32, Vec<(Path, Vec<Stub>)>>,
    history: Vec<u16>,
    calm: Vec<u16>,
}

fn frame(lattice: &Lattice) -> (V2, i32, usize, usize) {
    (lattice.origin, lattice.pitch, lattice.nx, lattice.ny)
}

impl Warm {
    pub(super) fn of(mesh: Mesh<'_>) -> Warm {
        let paths = mesh.nets.iter().map(|net| {
            let own = |path: &Path| path.stubs.iter().map(|&stub| net.stubs[stub].clone()).collect();
            (net.code, net.paths.iter().map(|path| (path.clone(), own(path))).collect())
        }).collect();
        Warm { frame: frame(mesh.lattice), paths, history: mesh.history, calm: mesh.calm }
    }

    pub(super) fn without(mut self, nets: &BTreeSet<i32>) -> Warm {
        self.paths.retain(|net, _| !nets.contains(net));
        self
    }

    pub(super) fn into(mut self, mesh: &mut Mesh<'_>) -> bool {
        if self.frame != frame(mesh.lattice) {
            return false;
        }
        for index in 0..mesh.nets.len() {
            let net = &mut mesh.nets[index];
            net.paths = self.paths.remove(&net.code).unwrap_or_default().into_iter().filter_map(|(path, stubs)| fitted(net, path, &stubs)).collect();
            mesh.place(index);
        }
        (mesh.history, mesh.calm) = (self.history, self.calm);
        true
    }
}

fn fitted(net: &Net, path: Path, stubs: &[Stub]) -> Option<Path> {
    let same = |stub: &Stub| net.stubs.iter().position(|own| (own.layer, own.node, own.thin, &own.points) == (stub.layer, stub.node, stub.thin, &stub.points));
    Some(Path { stubs: stubs.iter().map(same).collect::<Option<_>>()?, ..path })
}
