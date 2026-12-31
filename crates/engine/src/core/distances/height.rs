use super::{ArgDef, ArgKind, CommandDef, CommandError, Design, Distance};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeightLimit {
    pub name: String,
    pub bottom: bool,
    pub min_nm: [i32; 2],
    pub max_nm: [i32; 2],
    pub height_nm: i32,
}

impl Design {
    pub fn height_limits(&self) -> impl Iterator<Item = &HeightLimit> {
        self.distances.iter().filter_map(|entry| match entry {
            Distance::Height(limit) => Some(limit),
            Distance::Lock(_) => None,
        })
    }
}

pub(in crate::core) const SET_HEIGHT: CommandDef = CommandDef {
    name: "board.set_height_limit",
    title: "Set a component height limit",
    description: "Limit part height over the whole board, or over a rectangle. Reuse its name to change the limit. Run design checks to find parts that rise above it.",
    effects: &[],
    kicad_actions: &[],
    args: &[
        ArgDef::new("name", ArgKind::Text, "Area name, such as Under the lid.").required(),
        ArgDef::new("side", ArgKind::Text, "Board face.")
            .values(&["top", "bottom"])
            .default("\"top\""),
        ArgDef::new(
            "first",
            ArgKind::Point,
            "First corner of the rectangle. Leave both corners empty for the whole board.",
        ),
        ArgDef::new(
            "second",
            ArgKind::Point,
            "Opposite corner of the rectangle.",
        ),
        ArgDef::new(
            "height",
            ArgKind::Length,
            "Tallest part allowed above the board face, in mm.",
        )
        .required(),
    ],
    run: |commit, args| {
        let name = args.text("name").trim();
        let height_nm = args.length("height");
        if commit.design().board.is_none() {
            return Err(CommandError::Refused("Open a board first.".into()));
        }
        if name.is_empty() || height_nm < 0 {
            return Err(CommandError::Refused(
                "Name the area and enter a height of zero or more.".into(),
            ));
        }
        let corner = |[x, y]: [i64; 2]| match (i32::try_from(x), i32::try_from(y)) {
            (Ok(x), Ok(y)) => Ok([x, y]),
            _ => Err(CommandError::Refused("Choose a corner within the board coordinate range.".into())),
        };
        let (a, b) = match (args.opt_point("first"), args.opt_point("second")) {
            (None, None) => ([i32::MIN; 2], [i32::MAX; 2]),
            (Some(a), Some(b)) => (corner(a)?, corner(b)?),
            _ => return Err(CommandError::Refused("Give both corners, or leave both empty for the whole board.".into())),
        };
        if a[0] == b[0] || a[1] == b[1] {
            return Err(CommandError::Refused(
                "Choose opposite corners of a rectangle with width and height.".into(),
            ));
        }
        let mut entries = commit.design().distances.clone();
        entries.retain(|entry| !matches!(entry,Distance::Height(h) if h.name==name));
        entries.push(Distance::Height(HeightLimit {
            name: name.to_owned(),
            bottom: args.text("side") == "bottom",
            height_nm,
            min_nm: std::array::from_fn(|i| a[i].min(b[i])),
            max_nm: std::array::from_fn(|i| a[i].max(b[i])),
        }));
        commit.set_distances(entries);
        Ok(())
    },
};
