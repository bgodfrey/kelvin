// Port of KiCad 10.0.8 eeschema/dialogs/dialog_field_properties.cpp (UpdateField, updateText) and eeschema/fields_grid_table.cpp (FIELDS_GRID_TABLE::SetValue).

use crate::core::args::set_if_given;
use crate::sch::common::{Color, HAlign, VAlign};
use crate::sch::field::Field;
use crate::properties::field_justify::{effective_horiz, effective_vert, set_effective_horiz, set_effective_vert};
use crate::properties::symbol_view::Owner;

use super::CommandError;
use super::args::Args;
use super::sch_global_edit::{MAX_TEXT_SIZE, MIN_TEXT_SIZE, parse_color};
use super::sch_create::to_iu;
use super::sch_draw::{h_align, v_align};

pub(super) struct FieldText {
    show_name: Option<bool>,
    can_autoplace: Option<bool>,
    private: Option<bool>,
    h_align: Option<HAlign>,
    v_align: Option<VAlign>,
    italic: Option<bool>,
    bold: Option<bool>,
    size: Option<i32>,
    vertical: Option<bool>,
    font: Option<String>,
    color: Option<Color>,
}

impl FieldText {
    pub(super) fn from_args(args: &Args) -> Result<FieldText, CommandError> {
        if let Some(nm) = args.opt_int("size")
            && !(MIN_TEXT_SIZE..=MAX_TEXT_SIZE).contains(&nm)
        {
            return Err(CommandError::argument("size", "must be from 1 mil to 10 inches".to_string()));
        }
        Ok(FieldText {
            show_name: args.opt_bool("show_name"),
            can_autoplace: args.opt_bool("can_autoplace"),
            private: args.opt_bool("private"),
            h_align: args.opt_text("h_align").map(h_align),
            v_align: args.opt_text("v_align").map(v_align),
            italic: args.opt_bool("italic"),
            bold: args.opt_bool("bold"),
            size: args.opt_int("size").map(|nm| to_iu("size", nm)).transpose()?,
            vertical: args.opt_text("orientation").map(|name| name == "vertical"),
            font: args.opt_text("font").map(str::to_owned),
            color: parse_color(args, "color")?,
        })
    }

    pub(super) fn apply(&self, field: &mut Field, owner: &Owner) -> bool {
        let before = (field.text.angle, effective_horiz(field, owner), effective_vert(field, owner));
        if let Some(size) = self.size {
            field.text.set_text_size(crate::geom::V2::new(size, size), false);
        }
        if let Some(vertical) = self.vertical {
            field.text.angle = if vertical { 90.0 } else { 0.0 };
        }
        if let Some(align) = self.h_align {
            set_effective_horiz(field, owner, align);
        }
        if let Some(align) = self.v_align {
            set_effective_vert(field, owner, align);
        }
        set_if_given(&mut field.text.italic, self.italic);
        set_if_given(&mut field.text.bold, self.bold);
        if let Some(font) = &self.font {
            field.text.font.clear();
            if font != DEFAULT_FONT_NAME {
                field.text.resolve_font(font);
            }
        }
        set_if_given(&mut field.text.color, self.color);
        set_if_given(&mut field.show_name, self.show_name);
        set_if_given(&mut field.can_autoplace, self.can_autoplace);
        set_if_given(&mut field.private, self.private);
        let vertical_changed = (before.0 == 90.0) != (field.text.angle == 90.0);
        vertical_changed || before.1 != effective_horiz(field, owner) || before.2 != effective_vert(field, owner)
    }
}

pub(super) const DEFAULT_FONT_NAME: &str = "Default Font";
