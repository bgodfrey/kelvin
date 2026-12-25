use kelvin_engine::library::LibraryManager;
use kelvin_render::library::{Preview, footprint_preview, symbol_preview};
use kelvin_render::render_png;

use crate::cli::Outcome;

pub const USAGE: &str = "usage: kelvin render (--symbol LIB_ID [--unit N] [--body-style N] | --footprint LIB_ID) --snap OUT.png [--size WxH]";

struct Request {
    symbol: Option<String>,
    footprint: Option<String>,
    unit: i32,
    body_style: i32,
    snap: String,
    size: (u32, u32),
}

fn parse(args: &[String]) -> Result<Request, String> {
    let mut request = Request { symbol: None, footprint: None, unit: 1, body_style: 1, snap: String::new(), size: (512, 512) };
    let mut words = args.iter();
    while let Some(flag) = words.next() {
        let mut value = || words.next().cloned().ok_or_else(|| format!("{flag} needs a value\n{USAGE}"));
        match flag.as_str() {
            "--symbol" => request.symbol = Some(value()?),
            "--footprint" => request.footprint = Some(value()?),
            "--unit" => request.unit = value()?.parse().map_err(|_| format!("--unit needs a number\n{USAGE}"))?,
            "--body-style" => request.body_style = value()?.parse().map_err(|_| format!("--body-style needs a number\n{USAGE}"))?,
            "--snap" => request.snap = value()?,
            "--size" => {
                let text = value()?;
                let size = text.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
                let size = size.filter(|s| s.0 >= 1 && s.0 <= kelvin_render::MAX_PICTURE_SIDE && s.1 >= 1 && s.1 <= kelvin_render::MAX_PICTURE_SIDE);
                request.size = size.ok_or_else(|| format!("--size needs WIDTHxHEIGHT with each side from 1 to {}\n{USAGE}", kelvin_render::MAX_PICTURE_SIDE))?;
            }
            other => return Err(format!("unknown option {other}\n{USAGE}")),
        }
    }
    if request.snap.is_empty() || request.symbol.is_some() == request.footprint.is_some() {
        return Err(USAGE.to_string());
    }
    Ok(request)
}

fn draw(request: &Request) -> Result<Preview, String> {
    let libraries = LibraryManager::for_directory(None);
    let preview = match (&request.symbol, &request.footprint) {
        (Some(lib_id), _) => {
            let symbol = libraries.symbol(lib_id).map_err(|error| error.to_string())?;
            symbol_preview(&symbol, request.unit, request.body_style, request.size, |_| {})
        }
        (_, Some(lib_id)) => {
            let footprint = libraries.footprint(lib_id).map_err(|error| error.to_string())?;
            footprint_preview(&footprint, kelvin_render::pcb::Palette::Kelvin, request.size)
        }
        _ => unreachable!("parse needs exactly one of the two"),
    };
    preview.ok_or_else(|| "the item draws nothing".to_string())
}

pub fn run(args: &[String]) -> Outcome {
    let result = parse(args).and_then(|request| {
        let preview = draw(&request)?;
        let png = render_png(&preview.scene, &preview.camera, request.size);
        std::fs::write(&request.snap, png).map_err(|error| format!("{}: {error}", request.snap))
    });
    match result {
        Ok(()) => Outcome::default(),
        Err(message) => Outcome::failed(1, message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(size: &str) -> Result<Request, String> {
        parse(&["--symbol".to_string(), "Device:R".to_string(), "--snap".to_string(), "out.png".to_string(), "--size".to_string(), size.to_string()])
    }

    #[test]
    fn an_oversized_or_empty_render_size_is_a_usage_error() {
        for size in ["0x0", "0x10", "10x0", "8193x10", "10x8193", "99999x99999"] {
            let error = request(size).err().unwrap_or_else(|| panic!("{size} is accepted"));
            assert_eq!(error, format!("--size needs WIDTHxHEIGHT with each side from 1 to {}\n{USAGE}", kelvin_render::MAX_PICTURE_SIDE), "{size}");
        }
        assert_eq!(request("8192x8192").map(|requested| requested.size).unwrap(), (8192, 8192));
        assert_eq!(request("1x1").map(|requested| requested.size).unwrap(), (1, 1));
    }
}
