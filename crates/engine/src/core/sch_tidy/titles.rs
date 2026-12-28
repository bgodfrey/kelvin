use super::hues::volts;
use super::layout::Role;
use super::nets::Sheetwork;

const JOBS: [(&str, &str); 24] = [
    ("MCU_", "Microcontroller"),
    ("RF_Module", "Wireless module"),
    ("RF_GPS", "GPS receiver"),
    ("RF_", "Radio"),
    ("Driver_Motor", "Motor driver"),
    ("Driver_LED", "LED driver"),
    ("Driver_FET", "Gate driver"),
    ("Interface_CAN", "CAN bus"),
    ("Interface_USB", "USB interface"),
    ("Interface_UART", "Serial interface"),
    ("Interface_Ethernet", "Ethernet"),
    ("Interface_Expansion", "I/O expander"),
    ("Memory_Flash", "Flash memory"),
    ("Memory_EEPROM", "EEPROM"),
    ("Memory_", "Memory"),
    ("Sensor_Temperature", "Temperature sensor"),
    ("Sensor_Humidity", "Humidity sensor"),
    ("Sensor_Pressure", "Pressure sensor"),
    ("Sensor_Motion", "Motion sensor"),
    ("Sensor_Current", "Current sensor"),
    ("Sensor", "Sensor"),
    ("Amplifier_", "Amplifier"),
    ("Timer", "Timer"),
    ("Regulator_", "Power supply"),
];

pub(super) fn job(sheet: &Sheetwork, part: usize) -> String {
    if let Some(rail) = sheet.makes(part) {
        let name = sheet.net_name(rail);
        return volts(name).map_or_else(|| format!("{name} supply"), |level| format!("{level} V supply"));
    }
    if sheet.is_crystal(part) {
        return "Crystal".to_owned();
    }
    let value = sheet.value(part);
    if sheet.parts[part].role == Role::Port {
        let upper = value.to_ascii_uppercase();
        if ["SWD", "JTAG", "DEBUG"].iter().any(|word| upper.contains(word)) {
            return "Debug".to_owned();
        }
        let bare = upper.trim_end_matches('V');
        if bare.len() < upper.len() && bare.parse::<f64>().is_ok() {
            return format!("{bare} V input");
        }
        return value;
    }
    JOBS.iter().find(|(library, _)| sheet.library(part).starts_with(library)).map_or(value, |(_, words)| (*words).to_owned())
}
