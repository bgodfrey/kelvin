use super::field::Field;
use super::flow::Flow;
use super::lattice::{FREE, SHUT};
use super::search::Path;

pub(crate) struct Most {
    pub(crate) paths: Vec<Option<Path>>,
    pub(crate) behind: Vec<usize>,
    pub(crate) cut: Vec<usize>,
}

struct Graph {
    flow: Flow,
    enter: Vec<Option<usize>>,
    pins: Vec<Vec<(usize, usize)>>,
    pin_arcs: Vec<usize>,
    nodes: usize,
}

impl Graph {
    const SOURCE: usize = 0;
    const SINK: usize = 1;

    fn way_in(node: usize) -> usize {
        2 + 2 * node
    }

    fn way_out(node: usize) -> usize {
        3 + 2 * node
    }

    fn pin(&self, pin: usize) -> usize {
        2 + 2 * self.nodes + pin
    }

    fn new(field: &Field, starts: &[Vec<usize>]) -> Graph {
        let nodes = field.len();
        let mut graph = Graph { flow: Flow::new(2 + 2 * nodes + starts.len(), 5 * nodes), enter: vec![None; nodes], pins: Vec::new(), pin_arcs: Vec::new(), nodes };
        for node in 0..nodes {
            let owner = field.owner(node);
            if owner == SHUT {
                continue;
            }
            graph.enter[node] = Some(graph.flow.join(Graph::way_in(node), Graph::way_out(node), 1));
            if owner == FREE && field.is_exit(node) {
                graph.flow.join(Graph::way_out(node), Graph::SINK, 1);
                continue;
            }
            for (next, way) in field.neighbours(node) {
                let after = field.owner(next);
                let own = owner != FREE;
                if (after == FREE || own && after == owner) && (way == FREE || own && way == owner) {
                    graph.flow.join(Graph::way_out(node), Graph::way_in(next), 1);
                }
            }
        }
        for (pin, starts) in starts.iter().enumerate() {
            let hub = graph.pin(pin);
            let arc = graph.flow.join(Graph::SOURCE, hub, u32::from(!starts.is_empty()));
            graph.pin_arcs.push(arc);
            let arcs = starts.iter().map(|&node| (node, graph.flow.join(hub, Graph::way_in(node), 1))).collect();
            graph.pins.push(arcs);
        }
        graph
    }

    fn follow(&mut self, pin: usize, path: &Path) {
        let start = path[0] as usize;
        let Some(&(_, arc)) = self.pins[pin].iter().find(|(node, _)| *node == start) else { return };
        self.flow.push(self.pin_arcs[pin]);
        self.flow.push(arc);
        for (index, &node) in path.iter().enumerate() {
            self.flow.push(self.enter[node as usize].expect("a path runs over open nodes"));
            let next = path.get(index + 1).map_or(Graph::SINK, |&next| Graph::way_in(next as usize));
            let arc = self.flow.arc(Graph::way_out(node as usize), next);
            self.flow.push(arc);
        }
    }

    fn path(&self, pin: usize) -> Option<Path> {
        let mut node = self.pins[pin].iter().find(|&&(_, arc)| self.flow.used(arc))?.0;
        let mut path = vec![node as u32];
        loop {
            let next = self.flow.next_used(Graph::way_out(node)).expect("flow that enters a node leaves it");
            if next == Graph::SINK {
                return Some(path);
            }
            node = (next - 2) / 2;
            path.push(node as u32);
        }
    }
}

pub(crate) fn most(field: &Field, starts: &[Vec<usize>], paths: &[Option<Path>]) -> Most {
    if paths.iter().zip(starts).all(|(path, starts)| path.is_some() || starts.is_empty()) {
        return Most { paths: paths.to_vec(), behind: Vec::new(), cut: Vec::new() };
    }
    let mut graph = Graph::new(field, starts);
    for (pin, path) in paths.iter().enumerate() {
        if let Some(path) = path {
            graph.follow(pin, path);
        }
    }
    let added = graph.flow.fill(Graph::SOURCE, Graph::SINK);
    let found = if added == 0 { paths.to_vec() } else { (0..starts.len()).map(|pin| graph.path(pin)).collect() };
    let reached = graph.flow.reached(Graph::SOURCE);
    let behind = (0..starts.len()).filter(|&pin| !starts[pin].is_empty() && reached[graph.pin(pin)]).collect();
    let cut = (0..graph.nodes).filter(|&node| reached[Graph::way_in(node)] && !reached[Graph::way_out(node)]).collect();
    Most { paths: found, behind, cut }
}
