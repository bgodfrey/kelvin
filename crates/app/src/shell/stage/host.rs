use super::*;

impl State {
    pub(crate) fn on_the_board(&self, id: Kiid) -> bool {
        self.pcb.as_ref().is_some_and(|pcb| !pcb.on_board(&std::sync::Arc::new(HashSet::from([id]))).is_empty())
    }

    pub(crate) fn highlight_for_the_host(&mut self, nets: &[i32], connection: &str) {
        self.set_net(nets.first().copied());
        self.also_nets = nets.iter().skip(1).copied().collect();
        self.highlight_schematic_net(connection);
        self.emphasize();
    }

    pub(crate) fn bounds_for_the_host(&self, view: View, nets: &[i32]) -> Option<(V2, V2)> {
        let on_nets = self.pcb.iter().filter(|_| view == View::Board).flat_map(|pcb| nets.iter().filter_map(|&net| pcb.net_bounds(&self.canvases[BOARD].scene, net)));
        self.selection_bounds_in(view).into_iter().chain(on_nets).reduce(super::super::sheets::join)
    }

    pub(crate) fn centre_of_items(&self, view: View, ids: &HashSet<Kiid>) -> Option<V2> {
        let (lo, hi) = match (view, &self.sheets, &self.pcb) {
            (View::Schematic, Some(sheets), _) => sheets.bounds(&self.canvases[SHEET].scene, ids),
            (View::Board, _, Some(pcb)) => pcb.bounds(&self.canvases[BOARD].scene, ids),
            _ => None,
        }?;
        Some(V2::new(lo.x + (hi.x - lo.x) / 2, lo.y + (hi.y - lo.y) / 2))
    }

    pub(crate) fn frame_for_the_host(&mut self, view: View, lo: V2, hi: V2) {
        self.frame(view.canvas(), lo, hi, false);
    }

    pub(crate) fn centre_for_the_host(&mut self, view: View, at: V2) {
        let insets = self.panel_insets(view);
        let canvas = &mut self.canvases[view.canvas()];
        if !canvas.pinned() {
            canvas.jump_to((canvas.centring(at, at, insets, canvas.points_per_nm), canvas.points_per_nm));
        }
    }
}
