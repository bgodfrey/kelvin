// Port of KiCad 10.0.8 common/dialogs/panel_image_editor.cpp (CheckValues, TransferToImage) and the greyscale of common/bitmap_base.cpp (ConvertToGreyscale) for the image of a schematic and the reference image of a board.

use crate::drawing_sheet::PngHeader;
use crate::kiid::Kiid;
use crate::pcb::item::Drawing;
use crate::properties::acc_image::set_image_scale;
use crate::properties::ItemMut;
use crate::sch::bitmap_base::greyscale_png;
use crate::sch::items::{base64_decode, base64_encode};
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args, set_if_given};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::Item;
use super::pcb_item::BoardItem;
use super::CommandError;

const MIN_SIZE: i32 = 15;
const MAX_SIZE: i32 = 6000;

pub(super) const IMAGE_EDIT: CommandDef = CommandDef {
    name: "image.edit",
    effects: &[],
    title: "Edit Image",
    description: "Sets the scale of a schematic image or a board reference image and converts its pixels to grey, as the image \
                  editor of KiCad's Image Properties dialog does when it closes with OK. The scale must not be negative and \
                  must give a side of at least 15 pixels at 300 pixels to the inch on the shorter side; an image whose \
                  longer side passes 6000 pixels needs `confirm_large`, which stands for the answer Yes to KiCad's question. \
                  The conversion keeps the resolution of the picture and its transparency.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The image or the reference image.").required(),
        ArgDef::new("scale", ArgKind::Number, "The new scale of the image; the scale of the image when it is not given."),
        ArgDef::new("greyscale", ArgKind::Bool, "Convert the pixels of the image to grey.").default("false"),
        ArgDef::new("confirm_large", ArgKind::Bool, "Accept a scale that makes the longer side more than 6000 pixels.").default("false"),
    ],
    kicad_actions: &[],
    run: edit_image,
};

fn reference_pixels(data: &str) -> Option<(i32, i32)> {
    let header = PngHeader::read(&base64_decode(data)?)?;
    Some((i32::try_from(header.width).ok()?, i32::try_from(header.height).ok()?))
}

fn check_scale(pixels: (i32, i32), scale: f64, confirmed: bool) -> Result<(), CommandError> {
    let refused = |message: String| Err(CommandError::argument("scale", message));
    if scale < 0.0 {
        return refused("Scale must be a positive number.".to_string());
    }
    let size_min = (f64::from(pixels.0) * scale).min(f64::from(pixels.1) * scale) as i32;
    if size_min < MIN_SIZE {
        return refused(format!(
            "This scale results in an image which is too small ({:.2} mm or {:.1} mil).",
            25.4 / 300.0 * f64::from(size_min),
            1000.0 / 300.0 * f64::from(size_min)
        ));
    }
    let size_max = (f64::from(pixels.0) * scale).max(f64::from(pixels.1) * scale) as i32;
    if size_max > MAX_SIZE && !confirmed {
        return refused(format!(
            "This scale results in an image which is very large ({:.1} mm or {:.2} in). Are you sure?",
            25.4 / 300.0 * f64::from(size_max),
            f64::from(size_max) / 300.0
        ));
    }
    Ok(())
}

fn edit_image(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let [id] = args.ids("ids") else { return Err(CommandError::argument("ids", "select one image".to_string())) };
    let (doc, slot) = commit.design().find_one(*id)?;
    let item = commit.design().get(doc, slot);
    let scale = args.opt_number("scale");
    let (greyscale, confirmed) = (args.bool("greyscale"), args.bool("confirm_large"));
    match item {
        Item::Sch(SchItem::Bitmap(bitmap)) => {
            let pixels = crate::sch::bounding_box::png_size(&bitmap.data).ok_or_else(|| not_an_image(*id))?;
            if let Some(scale) = scale {
                check_scale((pixels.x, pixels.y), scale, confirmed)?;
            }
            let data = if greyscale { Some(greyscale_png(&bitmap.data).ok_or_else(|| not_an_image(*id))?) } else { None };
            commit.modify(doc, *id, |item| {
                if let Item::Sch(SchItem::Bitmap(bitmap)) = item {
                    if let Some(scale) = scale {
                        set_image_scale(&mut ItemMut::SchBitmap(bitmap), scale);
                    }
                    set_if_given(&mut bitmap.data, data);
                }
            })
        }
        Item::Board(BoardItem::Drawing(Drawing::ReferenceImage(image))) => {
            let pixels = reference_pixels(&image.data).ok_or_else(|| not_an_image(*id))?;
            if let Some(scale) = scale {
                check_scale(pixels, scale, confirmed)?;
            }
            let data = if greyscale {
                Some(base64_encode(&greyscale_png(&base64_decode(&image.data).ok_or_else(|| not_an_image(*id))?).ok_or_else(|| not_an_image(*id))?))
            } else {
                None
            };
            commit.modify(doc, *id, |item| {
                if let Item::Board(BoardItem::Drawing(Drawing::ReferenceImage(image))) = item {
                    if let Some(scale) = scale {
                        set_image_scale(&mut ItemMut::ReferenceImage(image), scale);
                    }
                    set_if_given(&mut image.data, data);
                }
            })
        }
        _ => Err(CommandError::argument("ids", format!("{id} is not an image"))),
    }
}

fn not_an_image(id: Kiid) -> CommandError {
    CommandError::argument("ids", format!("the pixels of {id} cannot be read"))
}
