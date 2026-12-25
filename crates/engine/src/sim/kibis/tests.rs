// Port of KiCad 10.0.8 qa/tests/spice/test_kibis.cpp. KiCad's `Null` case tests the default constructor of KIBIS,
// which this port does not have.

use std::path::PathBuf;

use crate::sim::Reporter;

use super::ibis_types::*;
use super::Kibis;

fn library_path(base_name: &str) -> String {
    let reference = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml"));
    reference.join("kicad/qa/data/eeschema").join(format!("{base_name}.ibs")).to_string_lossy().into_owned()
}

fn close(actual: f64, expected: f64) {
    let difference = (actual - expected).abs();
    let fits = |base: f64| difference == 0.0 || difference <= 1e-15 * base.abs();
    assert!(fits(actual) && fits(expected), "{actual} is not {expected}");
}

#[test]
fn load_v1_1() {
    let mut reporter = Reporter::default();
    let top = Kibis::new(&library_path("ibis_v1_1"), &mut reporter);
    assert!(top.valid, "{}", reporter.text());
    let model = &top.models[top.get_model("Input").expect("model Input")];
    assert_eq!(model.name, "Input");
    assert_eq!(model.model_type, IbisModelType::InputStd);
    assert_eq!(model.polarity, IbisModelPolarity::NonInverting);
    assert!(model.has_gnd_clamp());
    let comp = &top.components[top.get_component("Virtual").expect("component Virtual")];
    assert_eq!(comp.name, "Virtual");
    assert_eq!(comp.pins.len(), 4);
}

#[test]
fn load_v5_1() {
    let mut reporter = Reporter::default();
    let top = Kibis::new(&library_path("ibis_v5_1"), &mut reporter);

    assert!(top.valid);

    let comp = &top.components[top.get_component("Virtual").expect("component Virtual")];

    assert_eq!(comp.name, "Virtual");
    assert_eq!(comp.manufacturer, "KiCad");
    assert_eq!(comp.pins.len(), 4);

    let pin = &comp.pins[comp.get_pin("A1").expect("pin A1")];

    assert_eq!(pin.signal_name, "VSS");
    assert_eq!(pin.pin_number, "A1");
    close(pin.rpin.value[0], 0.246);
    close(pin.rpin.value[1], 0.165);
    close(pin.rpin.value[2], 0.377);
    close(pin.lpin.value[0], 1.49e-9);
    close(pin.lpin.value[1], 0.98e-9);
    close(pin.lpin.value[2], 2.23e-9);
    close(pin.cpin.value[0], 0.40e-12);
    close(pin.cpin.value[1], 0.29e-12);
    close(pin.cpin.value[2], 0.56e-12);
    assert_eq!(pin.models.len(), 0);

    let pin = &comp.pins[comp.get_pin("B2").expect("pin B2")];

    assert_eq!(pin.signal_name, "DQ0");
    assert_eq!(pin.pin_number, "B2");
    close(pin.rpin.value[0], 0.214);
    close(pin.rpin.value[1], 0.214);
    close(pin.rpin.value[2], 0.214);
    close(pin.lpin.value[0], 1.05e-9);
    close(pin.lpin.value[1], 1.05e-9);
    close(pin.lpin.value[2], 1.05e-9);
    close(pin.cpin.value[0], 0.39e-12);
    close(pin.cpin.value[1], 0.39e-12);
    close(pin.cpin.value[2], 0.39e-12);
    assert_eq!(pin.models.len(), 2);
    assert_eq!(top.models[pin.models[0]].name, "DQ40");
    assert_eq!(top.models[pin.models[1]].name, "DQ40_ODT40");

    let model = &top.models[top.get_model("AC40").expect("model AC40")];

    assert_eq!(model.name, "AC40");
    assert_eq!(model.model_type, IbisModelType::Output);
    assert_eq!(model.polarity, IbisModelPolarity::NonInverting);
    close(model.vmeas, 0.675);
    close(model.cref, 5e-12);
    close(model.rref, 50.0);
    close(model.vref, 0.675);
    close(model.c_comp.value[0], 2.68e-12);
    close(model.c_comp.value[1], 2.64e-12);
    close(model.c_comp.value[2], 2.75e-12);
    close(model.voltage_range.value[0], 1.35);
    close(model.voltage_range.value[1], 1.28);
    close(model.voltage_range.value[2], 1.42);
    close(model.temperature_range.value[0], 50.0);
    close(model.temperature_range.value[1], 100.0);
    close(model.temperature_range.value[2], 0.0);

    assert!(model.has_gnd_clamp());
    assert_eq!(model.gnd_clamp.entries.len(), 4);
    close(model.gnd_clamp.entries[0].v, -1.35);
    close(model.gnd_clamp.entries[0].i.value[0], -26.89e-3);
    close(model.gnd_clamp.entries[0].i.value[1], -20.44e-3);
    close(model.gnd_clamp.entries[0].i.value[2], -35.94e-3);

    assert!(model.has_power_clamp());
    assert_eq!(model.power_clamp.entries.len(), 4);
    close(model.power_clamp.entries[0].v, -1.35);
    close(model.power_clamp.entries[0].i.value[0], 55.06e-3);
    close(model.power_clamp.entries[0].i.value[1], 46.76e-3);
    close(model.power_clamp.entries[0].i.value[2], 74.09e-3);

    assert!(model.has_pullup());
    assert_eq!(model.pullup.entries.len(), 4);
    close(model.pullup.entries[0].v, -1.35);
    close(model.pullup.entries[0].i.value[0], 18.04e-3);
    close(model.pullup.entries[0].i.value[1], 16.15e-3);
    close(model.pullup.entries[0].i.value[2], 17.46e-3);

    assert!(model.has_pulldown());
    assert_eq!(model.pulldown.entries.len(), 4);
    close(model.pulldown.entries[0].v, -1.35);
    close(model.pulldown.entries[0].i.value[0], -23.01e-3);
    close(model.pulldown.entries[0].i.value[1], -20.02e-3);
    close(model.pulldown.entries[0].i.value[2], -20.46e-3);

    close(model.ramp.r_load, 50.0);
    close(model.ramp.rising.value[0].dv, 0.462);
    close(model.ramp.rising.value[0].dt, 0.131e-9);
    close(model.ramp.rising.value[1].dv, 0.439);
    close(model.ramp.rising.value[1].dt, 0.138e-9);
    close(model.ramp.rising.value[2].dv, 0.462);
    close(model.ramp.rising.value[2].dt, 0.158e-9);
    close(model.ramp.falling.value[0].dv, 0.465);
    close(model.ramp.falling.value[0].dt, 0.116e-9);
    close(model.ramp.falling.value[1].dv, 0.438);
    close(model.ramp.falling.value[1].dt, 0.126e-9);
    close(model.ramp.falling.value[2].dv, 0.468);
    close(model.ramp.falling.value[2].dt, 0.117e-9);

    assert_eq!(model.rising_waveforms.len(), 2);
    assert_eq!(model.rising_waveforms[1].waveform_type, IbisWaveformType::Rising);
    close(model.rising_waveforms[1].r_fixture, 50.0);
    close(model.rising_waveforms[1].v_fixture, 1.35);
    close(model.rising_waveforms[1].v_fixture_min, 1.28);
    close(model.rising_waveforms[1].v_fixture_max, 1.42);
    assert_eq!(model.rising_waveforms[1].table.entries.len(), 5);
    close(model.rising_waveforms[1].table.entries[0].t, 0.0);
    close(model.rising_waveforms[1].table.entries[0].v.value[0], 0.573);
    close(model.rising_waveforms[1].table.entries[0].v.value[1], 0.550);
    close(model.rising_waveforms[1].table.entries[0].v.value[2], 0.636);

    assert_eq!(model.falling_waveforms.len(), 2);
    assert_eq!(model.falling_waveforms[1].waveform_type, IbisWaveformType::Falling);
    close(model.falling_waveforms[1].r_fixture, 50.0);
    close(model.falling_waveforms[1].v_fixture, 1.35);
    close(model.falling_waveforms[1].v_fixture_min, 1.28);
    close(model.falling_waveforms[1].v_fixture_max, 1.42);
    assert_eq!(model.falling_waveforms[1].table.entries.len(), 5);
    close(model.falling_waveforms[1].table.entries[0].t, 0.0);
    close(model.falling_waveforms[1].table.entries[0].v.value[0], 1.349);
    close(model.falling_waveforms[1].table.entries[0].v.value[1], 1.282);
    close(model.falling_waveforms[1].table.entries[0].v.value[2], 1.417);

    assert_eq!(model.submodels.len(), 0);

    let model = &top.models[top.get_model("DQ40_ODT40").expect("model DQ40_ODT40")];

    assert_eq!(model.name, "DQ40_ODT40");
    assert_eq!(model.model_type, IbisModelType::Io);
    close(model.vinl, 0.515);
    close(model.vinh, 0.835);
    close(model.vmeas, 0.675);
    close(model.cref, 0.0);
    close(model.rref, 25.0);
    close(model.vref, 0.675);
    close(model.c_comp.value[0], 1.36e-12);
    close(model.c_comp.value[1], 1.26e-12);
    close(model.c_comp.value[2], 1.46e-12);
    close(model.voltage_range.value[0], 1.35);
    close(model.voltage_range.value[1], 1.28);
    close(model.voltage_range.value[2], 1.42);
    close(model.temperature_range.value[0], 50.0);
    close(model.temperature_range.value[1], 100.0);
    close(model.temperature_range.value[2], 0.0);

    assert!(model.has_gnd_clamp());
    assert_eq!(model.gnd_clamp.entries.len(), 4);
    close(model.gnd_clamp.entries[1].v, -0.175);
    assert!(model.gnd_clamp.entries[1].i.value[0].is_nan());
    assert!(model.gnd_clamp.entries[1].i.value[1].is_nan());
    close(model.gnd_clamp.entries[1].i.value[2], 0.0);

    assert!(model.has_power_clamp());
    assert_eq!(model.power_clamp.entries.len(), 4);
    close(model.power_clamp.entries[1].v, -0.28);
    assert!(model.power_clamp.entries[1].i.value[0].is_nan());
    close(model.power_clamp.entries[1].i.value[1], 0.0);
    assert!(model.power_clamp.entries[1].i.value[2].is_nan());

    assert!(model.has_pullup());
    assert_eq!(model.pullup.entries.len(), 4);
    close(model.pullup.entries[0].v, -1.35);
    close(model.pullup.entries[0].i.value[0], 7.027e-3);
    close(model.pullup.entries[0].i.value[1], 7.411e-3);
    close(model.pullup.entries[0].i.value[2], 8.620e-3);

    assert!(model.has_pulldown());
    assert_eq!(model.pulldown.entries.len(), 4);
    close(model.pulldown.entries[0].v, -1.35);
    close(model.pulldown.entries[0].i.value[0], -13.96e-3);
    close(model.pulldown.entries[0].i.value[1], -12.59e-3);
    close(model.pulldown.entries[0].i.value[2], -15.56e-3);

    close(model.ramp.r_load, 50.0);
    close(model.ramp.rising.value[0].dv, 0.451);
    close(model.ramp.rising.value[0].dt, 134e-12);
    close(model.ramp.rising.value[1].dv, 0.424);
    close(model.ramp.rising.value[1].dt, 184e-12);
    close(model.ramp.rising.value[2].dv, 0.495);
    close(model.ramp.rising.value[2].dt, 103e-12);
    close(model.ramp.falling.value[0].dv, 0.438);
    close(model.ramp.falling.value[0].dt, 120e-12);
    close(model.ramp.falling.value[1].dv, 0.411);
    close(model.ramp.falling.value[1].dt, 159e-12);
    close(model.ramp.falling.value[2].dv, 0.475);
    close(model.ramp.falling.value[2].dt, 90e-12);

    assert_eq!(model.rising_waveforms.len(), 2);
    assert_eq!(model.rising_waveforms[0].waveform_type, IbisWaveformType::Rising);
    close(model.rising_waveforms[0].r_fixture, 50.0);
    close(model.rising_waveforms[0].v_fixture, 1.35);
    close(model.rising_waveforms[0].v_fixture_min, 1.28);
    close(model.rising_waveforms[0].v_fixture_max, 1.42);
    assert_eq!(model.rising_waveforms[0].table.entries.len(), 4);
    close(model.rising_waveforms[0].table.entries[0].t, 0.0);
    close(model.rising_waveforms[0].table.entries[0].v.value[0], 0.6179);
    close(model.rising_waveforms[0].table.entries[0].v.value[1], 0.5969);
    close(model.rising_waveforms[0].table.entries[0].v.value[2], 0.6325);

    assert_eq!(model.falling_waveforms.len(), 2);
    assert_eq!(model.falling_waveforms[0].waveform_type, IbisWaveformType::Falling);
    close(model.falling_waveforms[0].r_fixture, 50.0);
    close(model.falling_waveforms[0].v_fixture, 1.35);
    close(model.falling_waveforms[0].v_fixture_min, 1.28);
    close(model.falling_waveforms[0].v_fixture_max, 1.42);
    assert_eq!(model.falling_waveforms[0].table.entries.len(), 4);
    close(model.falling_waveforms[0].table.entries[0].t, 0.0);
    close(model.falling_waveforms[0].table.entries[0].v.value[0], 1.349);
    close(model.falling_waveforms[0].table.entries[0].v.value[1], 1.282);
    close(model.falling_waveforms[0].table.entries[0].v.value[2], 1.424);

    assert_eq!(model.submodels.len(), 1);
    assert_eq!(model.submodels[0].name, "40ohm_ODT");
    assert_eq!(model.submodels[0].submodel_type, IbisSubmodelType::DynamicClamp);
    assert_eq!(model.submodels[0].mode, IbisSubmodelMode::NonDriving);

    assert!(model.submodels[0].has_gnd_clamp());
    assert_eq!(model.submodels[0].gnd_clamp.entries.len(), 4);
    close(model.submodels[0].gnd_clamp.entries[0].v, -1.35);
    close(model.submodels[0].gnd_clamp.entries[0].i.value[0], -6.975e-3);
    close(model.submodels[0].gnd_clamp.entries[0].i.value[1], -6.287e-3);
    close(model.submodels[0].gnd_clamp.entries[0].i.value[2], -7.776e-3);

    assert!(model.submodels[0].has_power_clamp());
    assert_eq!(model.submodels[0].power_clamp.entries.len(), 4);
    close(model.submodels[0].power_clamp.entries[0].v, -1.35);
    close(model.submodels[0].power_clamp.entries[0].i.value[0], 3.515e-3);
    close(model.submodels[0].power_clamp.entries[0].i.value[1], 3.706e-3);
    close(model.submodels[0].power_clamp.entries[0].i.value[2], 4.312e-3);
}
