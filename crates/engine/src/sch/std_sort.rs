// Port of KiCad 10.0.8 eeschema's std::sort: Microsoft's order, as KiCad on Windows, and with the Backplane switch the order of
// libstdc++, as backplane-kicad-v10.99.0-bp.17.3 on Linux.

pub use crate::geom::stl_sort::{stable_sort_by, stable_sort_by_less};

pub fn sort_by<T>(v: &mut [T], less: impl Fn(&T, &T) -> bool) {
    if crate::backplane::compatible() {
        super::std_sort_gnu::sort_by(v, &less);
        return;
    }
    crate::geom::stl_sort::sort_by(v, less);
}
