use crate::io_error::IoError;
use crate::sch::netlist::spice::SpiceExporter;
use crate::sim::generator::SpiceGenerator;
use crate::sim::model::SimModel;
use crate::sim::spice_value::{PFX_NONE, SpiceValue};
use crate::sim::types::Type;
use crate::sim::value;

pub const NO_SOURCE: &str = "The circuit has no source, so every voltage is zero.";

const PERIODS: f64 = 5.0;
const POINTS: f64 = 1000.0;
const POINTS_A_PERIOD: f64 = 50.0;
const MOST_POINTS: f64 = 100_000.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Pace {
    slowest: f64,
    quickest: f64,
}

fn number(model: &SimModel, name: &str) -> Option<f64> {
    let text = value::to_spice(&model.find_param(name)?.value);
    let number = SpiceValue::parse(&text).to_double();
    (!text.is_empty() && number.is_finite() && number > 0.0).then_some(number)
}

fn pace_of(model: &SimModel) -> Option<Pace> {
    use Type::*;
    let periods: Vec<f64> = match model.get_type() {
        VSin | ISin => vec![number(model, "f")?.recip()],
        VPulse | IPulse => {
            let on = number(model, "tw");
            let period = number(model, "per").or_else(|| on.map(|on| 2.0 * on))?;
            std::iter::once(period).chain(on).collect()
        }
        VExp | IExp => {
            let times: Vec<f64> = ["td1", "tau1", "td2", "tau2"].iter().filter_map(|name| number(model, name)).collect();
            vec![times.iter().sum::<f64>() * 2.0].into_iter().filter(|total| *total > 0.0).collect()
        }
        VAm | IAm | VSffm | ISffm => ["fm", "fc"].iter().filter_map(|name| number(model, name)).map(f64::recip).collect(),
        VPwl | IPwl => {
            let points = value::to_spice(&model.get_param(0).value);
            let times: Vec<f64> = points.split([' ', ',', '(', ')', '\t', '\n']).filter(|word| !word.is_empty()).step_by(2).map(|word| SpiceValue::parse(word).to_double()).filter(|time| *time > 0.0).collect();
            let end = times.last()? / PERIODS * 1.2;
            vec![end]
        }
        VWhitenoise | IWhitenoise | VPinknoise | IPinknoise => vec![number(model, "dt")? * 100.0],
        VBurstnoise | IBurstnoise => ["tcapt", "temit"].iter().filter_map(|name| number(model, name)).collect(),
        VRanduniform | IRanduniform | VRandgaussian | IRandgaussian | VRandexp | IRandexp | VRandpoisson | IRandpoisson => vec![number(model, "ts")? * 10.0],
        _ => return Option::None,
    };
    let slowest = periods.iter().copied().fold(0.0, f64::max);
    let quickest = periods.iter().copied().fold(f64::INFINITY, f64::min);
    (slowest > 0.0 && slowest.is_finite()).then_some(Pace { slowest, quickest })
}

fn rounded(seconds: f64, up: bool) -> f64 {
    let decade = 10f64.powf(seconds.log10().floor());
    let steps = [1.0, 2.0, 5.0, 10.0];
    let lead = seconds / decade;
    let pick = if up { steps.into_iter().find(|step| *step >= lead * 0.999_999) } else { steps.into_iter().rev().find(|step| *step <= lead * 1.000_001) };
    decade * pick.unwrap_or(1.0)
}

fn runs_by_itself(model: &SimModel) -> bool {
    model.get_type() == Type::Subckt && model.subckt_spice_code().to_ascii_lowercase().contains("kelvin_timer")
}

fn is_source(item_name: &str, model: &SimModel) -> bool {
    item_name.starts_with(['V', 'I', 'v', 'i']) || (item_name.starts_with(['B', 'b', 'X', 'x']) && matches!(model.get_type(), Type::VBehavioral | Type::IBehavioral | Type::Subckt))
}

pub fn command_for_sources(exporter: &SpiceExporter) -> Result<String, IoError> {
    let items = exporter.items();
    let mut pace: Option<Pace> = None;
    for (_, model) in items {
        if let Some(found) = pace_of(model) {
            pace = Some(pace.map_or(found, |pace| Pace { slowest: pace.slowest.max(found.slowest), quickest: pace.quickest.min(found.quickest) }));
        }
    }
    if let Some(Pace { slowest, quickest }) = pace {
        let stop = rounded(slowest * PERIODS, true);
        let step = rounded((stop / POINTS).min(quickest / POINTS_A_PERIOD).max(stop / MOST_POINTS), false);
        let spice = |seconds: f64| SpiceValue::new(seconds, PFX_NONE).to_spice_string();
        return Ok(format!(".tran {} {}", spice(step), spice(stop)));
    }
    if items.iter().any(|(_, model)| matches!(model.get_type(), Type::V | Type::I) && number(model, "ac").is_some()) {
        return Ok(".ac dec 20 1 100Meg".to_string());
    }
    if items.iter().any(|(_, model)| runs_by_itself(model)) {
        return Ok(".tran 10u 20m".to_string());
    }
    if items.iter().any(|(item, model)| is_source(&SpiceGenerator::new(model).item_name(item), model)) { Ok(".op".to_string()) } else { Err(IoError::new(NO_SOURCE)) }
}
