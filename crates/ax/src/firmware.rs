mod binding;
mod startup;
pub use startup::Startup;
pub use binding::checked_pins;

use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const UNO: &str = include_str!("firmware/uno.s");
const LIMIT: u64 = 4096;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub name: String,
    pub digital: u8,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Program {
    board: String,
    sensor: String,
    pins: Vec<Pin>,
    self_test: String,
}

#[derive(Debug)]
pub struct Build {
    project: PathBuf,
    source: Vec<u8>,
    image: Vec<u8>,
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    Source,
    Unsupported,
    Platform,
    PinPlan,
    Compiler,
    Stale,
    Confirmation,
    Transfer,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Io(e) => return e.fmt(f),
            Self::Platform => "The AVR build tools require Linux or macOS",
            Self::Source => "Expected a regular firmware/main.json file up to 4096 bytes",
            Self::Unsupported => {
                "Only Uno with the Adafruit BME280 breakout at 0x77 and LED self-test is supported"
            }
            Self::PinPlan => "Expected LED on D13, SDA on A4 and SCL on A5 in both pin plans",
            Self::Compiler => "Clang could not assemble the ATmega328P program",
            Self::Stale => "Firmware changed since the build",
            Self::Confirmation => "Confirm Uno and a local USB serial port",
            Self::Transfer => "AVRDUDE could not write and verify the image",
        })
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

fn checked_source(project: &Path, pins: &[Pin]) -> Result<Vec<u8>, Error> {
    let dir = project.join("firmware");
    let path = dir.join("main.json");
    if !dir.symlink_metadata()?.is_dir() || !path.symlink_metadata()?.is_file() {
        return Err(Error::Source);
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(Error::Source);
    }
    let program: Program = serde_json::from_slice(&bytes).map_err(|_| Error::Source)?;
    validate(&program, pins)?;
    Ok(bytes)
}

fn validate(program: &Program, pins: &[Pin]) -> Result<(), Error> {
    if program.board != "uno" || program.sensor != "adafruit-bme280" || program.self_test != "LED" {
        return Err(Error::Unsupported);
    }
    for plan in [pins, &program.pins] {
        let required = [("LED", 13), ("SDA", 18), ("SCL", 19)];
        if plan.len() != required.len()
            || required.iter().any(|&(name, digital)| {
                !plan
                    .iter()
                    .any(|pin| pin.name == name && pin.digital == digital)
            })
        {
            return Err(Error::PinPlan);
        }
    }
    Ok(())
}

fn avr_text(elf: &[u8]) -> Option<Vec<u8>> {
    let word = |offset: usize| {
        Some(u32::from_le_bytes(elf.get(offset..offset + 4)?.try_into().ok()?) as usize)
    };
    if elf.get(..6)? != b"\x7fELF\x01\x01" || elf.get(18..20)? != [83, 0] {
        return None;
    }
    let count = u16::from_le_bytes(elf.get(48..50)?.try_into().ok()?) as usize;
    let table = word(32)?;
    let mut image = None;
    for i in 0..count {
        let section = table.checked_add(i * 40)?;
        match word(section + 4)? {
            4 | 9 => return None,
            1 if word(section + 8)? == 6 => {
                let offset = word(section + 16)?;
                let size = word(section + 20)?;
                if image.is_some() || size != 266 {
                    return None;
                }
                image = Some(elf.get(offset..offset + size)?.to_vec());
            }
            _ => {}
        }
    }
    image
}

fn build(project: &Path, pins: &[Pin]) -> Result<Build, Error> {
    let project = project.canonicalize()?;
    let source = checked_source(&project, pins)?;
    assemble(project, source)
}

fn assemble(project: PathBuf, source: Vec<u8>) -> Result<Build, Error> {
    if !cfg!(any(target_os = "linux", target_os = "macos")) {
        return Err(Error::Platform);
    }
    let clang = if cfg!(target_os = "macos") {
        "/opt/homebrew/opt/llvm/bin/clang"
    } else {
        "/usr/bin/clang"
    };
    let mut child = Command::new(clang)
        .env_clear()
        .current_dir("/")
        .args([
            "-cc1as",
            "-triple",
            "avr",
            "-target-cpu",
            "atmega328p",
            "-filetype",
            "obj",
            "-o",
            "-",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let written = child.stdin.take().unwrap().write_all(UNO.as_bytes());
    let output = child.wait_with_output()?;
    if !output.status.success() || written.is_err() {
        return Err(Error::Compiler);
    }
    let image = avr_text(&output.stdout).ok_or(Error::Compiler)?;
    Ok(Build {
        project,
        source,
        image,
    })
}

impl Build {
    pub fn assembly(&self) -> &str {
        UNO
    }

    pub fn image(&self) -> &[u8] {
        &self.image
    }

    fn transfer(&self, pins: &[Pin], port: &str) -> Result<(), Error> {
        if checked_source(&self.project, pins)? != self.source {
            return Err(Error::Stale);
        }
        if !valid_port(port) {
            return Err(Error::Confirmation);
        }
        let tool = if cfg!(target_os = "macos") {
            "/opt/homebrew/bin/avrdude"
        } else {
            "/usr/bin/avrdude"
        };
        let mut child = Command::new(tool)
            .env_clear()
            .current_dir("/")
            .args([
                "-N",
                "-p",
                "m328p",
                "-c",
                "arduino",
                "-P",
                port,
                "-b",
                "115200",
                "-D",
                "-U",
                "flash:w:-:r",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let written = child.stdin.take().unwrap().write_all(&self.image);
        if !child.wait()?.success() || written.is_err() {
            return Err(Error::Transfer);
        }
        Ok(())
    }
}

pub fn valid_port(port: &str) -> bool {
    ["/dev/ttyACM", "/dev/ttyUSB", "/dev/cu.usbmodem"]
        .iter()
        .any(|prefix| {
            port.strip_prefix(prefix).is_some_and(|s| {
                !s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_alphanumeric())
            })
        })
}
