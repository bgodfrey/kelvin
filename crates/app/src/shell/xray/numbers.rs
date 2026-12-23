pub(super) const LIMIT: f64 = 0.05;
pub(super) const WARM_C: f64 = 40.0;
pub(super) const HOT_END_C: f64 = 100.0;

pub(super) fn percent_of(lost: f64, volts: f64) -> f64 {
    if volts > 0.0 { lost / volts * 100.0 } else { 0.0 }
}

pub(super) fn too_little(lost: f64, volts: f64) -> bool {
    percent_of(lost, volts) > LIMIT * 100.0
}
