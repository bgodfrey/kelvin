use std::path::Path;
use kelvin_engine::core::Engine;
use kelvin_render::export::{Composition, Photo, Shot};
use kelvin_render::model3d::pbr::{Preset, PHOTO_SAMPLES};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::Failure;
use crate::outputs::{self, Outputs, Reach};

const OP: &str = "kelvin.export.render3d";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Side {
    Top,
    Bottom,
}

impl Side {
    fn word(self) -> &'static str {
        match self {
            Side::Top => "top",
            Side::Bottom => "bottom",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Render3dArgs {
    side: Option<Side>,
    height: Option<u32>,
    shot: Option<String>,
    reference: Option<String>,
    preset: Option<String>,
    samples: Option<u32>,
    fill: Option<u8>,
    #[serde(alias = "chip_names")]
    dress_parts: Option<bool>,
    finish: Option<String>,
    glow: Option<bool>,
    #[serde(default)]
    file: String,
    #[serde(default = "wide")]
    width: u32,
    angled: Option<bool>,
    #[serde(default)]
    picture: bool,
}

fn wide() -> u32 {
    1600
}

fn options(args: &Render3dArgs) -> Result<(Shot, Photo<'_>), Failure> {
    let invalid = |reason| Failure::new("invalid Studio options", OP, reason, "use shot, or set side and angled");
    let manual = args.side.is_some() || args.angled.is_some();
    let preset = Preset::from_key(args.preset.as_deref().unwrap_or("auto")).ok_or_else(|| invalid("use auto, black-glass, stone, sun, colour, porcelain, dark, warm or diagonal"))?;
    let composition = match args.shot.as_deref() {
        Some(_) if manual => return Err(invalid("shot conflicts with side or angled")),
        None if manual => None,
        None if args.reference.is_some() => Some(Composition::Hero),
        None | Some("product") => Some(Composition::Product),
        Some("hero") => Some(Composition::Hero),
        Some("rim") => Some(Composition::Rim),
        Some("macro") => Some(Composition::Macro),
        Some("diagonal") => Some(Composition::Diagonal),
        Some("editorial") => Some(Composition::Editorial),
        _ => return Err(invalid("shot must be product, hero, rim, macro, diagonal or editorial")),
    };
    if args.reference.is_some() && composition != Some(Composition::Hero) {
        return Err(invalid("reference needs a hero shot"));
    }
    let black_mask = match args.finish.as_deref() {
        None | Some("as-built") => false,
        Some("black") => true,
        _ => return Err(invalid("finish must be as-built or black")),
    };
    if args.glow.is_some() && (manual || args.shot.as_deref().is_some_and(|shot| shot != "hero")) {
        return Err(invalid("glow needs a hero still"));
    }
    let effects = kelvin_render::model3d::pbr::Effects { black_mask, glow: args.glow };
    let fill = args.fill.unwrap_or(Composition::DEFAULT_FILL);
    if !(50..=95).contains(&fill) || (manual && args.fill.is_some()) {
        return Err(invalid("use fill from 50 to 95 with an automatic camera"));
    }
    let samples = args.samples.unwrap_or(PHOTO_SAMPLES);
    if !(1..=4096).contains(&samples) || args.height.is_some_and(|h| !(1..=4000).contains(&h)) {
        return Err(invalid("use 1 to 4096 samples and a height from 1 to 4000"));
    }
    let width = args.width.clamp(200, 4000);
    let height = args.height.or_else(|| composition.map(|_| (width * 9 + 8) / 16));
    let flat = Shot { width, height, tilt_degrees: 0.0, turn_degrees: 0.0, bottom: args.side == Some(Side::Bottom) };
    let shot = if args.angled.unwrap_or(false) { Shot { tilt_degrees: Shot::default().tilt_degrees, turn_degrees: Shot::default().turn_degrees, ..flat } } else { flat };
    Ok((shot, Photo { effects, reference: args.reference.as_deref(), composition, fill, preset, samples, dress_parts: args.dress_parts.unwrap_or(true) }))
}

pub(crate) fn render3d(engine: &Engine, reach: &Reach, written: &mut Outputs, args: Render3dArgs) -> Result<Value, Failure> {
    let board = outputs::board_path(engine, OP)?;
    let (shot, photo) = options(&args)?;
    let paired = args.shot.is_none() && args.reference.is_none() && args.side.is_none() && args.angled.is_none();
    let suffix = args.side.map_or(if photo.composition == Some(Composition::Hero) { "hero" } else { "studio" }, Side::word);
    let file = if args.file.is_empty() { format!("3d/{}-{suffix}.png", outputs::stem(&board)) } else { args.file.clone() };
    let root = outputs::project_dir(engine, OP)?;
    let target = outputs::target(engine, OP, &file, "png")?;
    let hero = if paired {
        let stem = target.file_stem().unwrap_or_default().to_string_lossy();
        let name = Path::new(&file).with_file_name(format!("{stem}-hero.png")).to_string_lossy().into_owned();
        Some((outputs::target(engine, OP, &name, "png")?, name))
    } else { None };
    if reach.dry {
        let mut preview = json!({ "would_write": file });
        if let Some((_, name)) = hero { preview["would_write_hero"] = json!(name); }
        return Ok(preview);
    }
    let draw = |photo| {
        let (image, bottom) = super::picture3d(engine, &board, shot, Some(photo)).map_err(|cause| Failure::new("the 3D render failed", OP, cause, "try a smaller width, or export the board with kelvin.export.model"))?;
        let png = photo.effects.png(&image.rgba, image.size);
        Ok::<_, Failure>((png, bottom, image.size))
    };
    let (png, bottom, size) = draw(photo)?;
    let side = if bottom { Side::Bottom } else { Side::Top }.word();
    let mut result = json!({ "file": super::shown(&root, &target), "side": side, "size": [size.0, size.1] });
    if let Some((path, _)) = hero {
        let (close, _, _) = draw(Photo { composition: Some(Composition::Hero), ..photo })?;
        written.write(OP, &path, &close)?;
        result["hero"] = json!(super::shown(&root, &path));
    }
    written.write(OP, &target, &png)?;
    if args.picture {
        written.picture = Some(png);
        written.asked_to_show = true;
    }
    Ok(result)
}
