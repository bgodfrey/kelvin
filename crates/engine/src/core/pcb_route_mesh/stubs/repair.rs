use super::super::negotiate::Mesh;
use super::super::web::Web;

impl Mesh<'_> {
    pub(in super::super) fn repair(&mut self) {
        if !(1..=4).contains(&self.open()) {
            return;
        }
        std::mem::swap(&mut self.history, &mut self.calm);
        for index in 0..self.nets.len() {
            let net = &self.nets[index];
            if net.poured || net.groups < 3 || self.job.cancelled() || Web::of(net, self.lattice, &net.paths).open() == 0 {
                continue;
            }
            self.lift(index);
            let before = std::mem::take(&mut self.nets[index].paths);
            let mut scratch = self.scratch[0].lock().expect("no search runs");
            let joined = self.connect(index, before.clone(), 60_000, &mut scratch);
            drop(scratch);
            self.nets[index].paths = joined.paths;
            self.place(index);
            let net = &self.nets[index];
            if self.is_sore(net) || Web::of(net, self.lattice, &net.paths).open() != 0 {
                self.lift(index);
                self.nets[index].paths = before;
                self.place(index);
            }
        }
        std::mem::swap(&mut self.history, &mut self.calm);
    }
}
