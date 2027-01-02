use super::image::{ApertureKind, GerberImage, Shape};
use crate::geom::V2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HoleShape {
    Round { center: V2, diameter: i32 },
    Slot { start: V2, end: V2, width: i32 },
    Arc { start: V2, end: V2, center: V2, width: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hole {
    pub shape: HoleShape,
    pub plated: Option<bool>,
}

impl GerberImage {
    pub fn drill_plating(&self) -> Option<bool> {
        let function = self.drill_comment_function.as_ref().or(self.file_function.as_ref())?;
        match function.file_type() {
            kind if kind.eq_ignore_ascii_case("Plated") => Some(true),
            kind if kind.eq_ignore_ascii_case("NonPlated") => Some(false),
            _ => None,
        }
    }

    pub fn drill_plating_for(&self, name: &str) -> Option<bool> {
        self.drill_plating().or_else(|| {
            let stem = std::path::Path::new(name).file_stem()?.to_str()?.to_ascii_lowercase();
            let mut tags = stem.rsplit(['-', '_', '.', ' ']);
            match tags.next()? {
                "npth" | "nonplated" => Some(false),
                "pth" => Some(true),
                "plated" => Some(tags.next() != Some("non")),
                _ => None,
            }
        })
    }

    pub fn holes(&self) -> Vec<Hole> {
        let file_plating = self.drill_plating();
        let mut holes = Vec::new();
        for item in &self.items {
            let aperture = self.apertures.get(&item.dcode);
            let plating = aperture
                .and_then(|aperture| {
                    if aperture.function.starts_with("NonPlated") {
                        Some(false)
                    } else if aperture.function.starts_with("Plated") {
                        Some(true)
                    } else {
                        None
                    }
                })
                .or(file_plating);
            let shape = match item.shape {
                Shape::Flash { position } => {
                    let Some(aperture) = aperture else { continue };
                    if aperture.kind == ApertureKind::Oval && aperture.size.x != aperture.size.y {
                        let (long, short) = (aperture.size.x.max(aperture.size.y), aperture.size.x.min(aperture.size.y));
                        let half = (long - short) / 2;
                        let (start, end) = if aperture.size.x > aperture.size.y {
                            (V2::new(position.x - half, position.y), V2::new(position.x + half, position.y))
                        } else {
                            (V2::new(position.x, position.y - half), V2::new(position.x, position.y + half))
                        };
                        HoleShape::Slot { start, end, width: short }
                    } else {
                        HoleShape::Round { center: position, diameter: aperture.size.x }
                    }
                }
                Shape::Line { start, end } => {
                    let (start, end) = if (start.x, start.y) <= (end.x, end.y) { (start, end) } else { (end, start) };
                    HoleShape::Slot { start, end, width: item.size.x }
                }
                Shape::Arc { start, end, center } => HoleShape::Arc { start, end, center, width: item.size.x },
                Shape::Region { .. } => continue,
            };
            holes.push(Hole { shape, plated: plating });
        }
        holes.sort();
        holes
    }
}
