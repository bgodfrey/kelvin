// Port of KiCad 10.0.8 common/dialogs/panel_image_editor.cpp (the scale, the resolution and the conversion to greyscale of the image of a schematic or of a board).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::drawing_sheet::PngHeader;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::sch::items::base64_decode;
use kelvin_engine::sch::screen::SchItem;
use serde_json::json;

use crate::dialogs::{Button, Control, Dialog, Values};
use crate::shell::State;
use crate::shell::palette::form::Form;

static CONTROLS: [Control; 3] = [
    Control::new(ArgDef::new("scale", ArgKind::Number, "").required(), "Scale", ""),
    Control::new(ArgDef::new("greyscale", ArgKind::Bool, "").default("false"), "Convert to greyscale", "").help("The pixels turn grey when you press OK."),
    Control::new(ArgDef::new("confirm_large", ArgKind::Bool, "").default("false"), "Accept a very large image", "")
        .help("Needed when the scale makes the longer side more than 6000 pixels (20 inches)."),
];

pub static IMAGE_PROPERTIES: Dialog = Dialog {
    report: "Picture",
    title: "Image Properties",
    command: "image.edit",
    controls: &CONTROLS,
    args,
    shown,
    apply: "Save image changes",
    buttons: &[Button { label: "Set minimum size", press: set_minimum_size }],
    selection: true,
    load,
    beside: true,
    ..Dialog::PLAIN
};

fn shown(_: &Values, _: &str) -> bool {
    true
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = values.clone();
    if let Some(id) = form.ids.first() {
        args.insert("ids".into(), json!([id]));
    }
    args
}

fn image_pixels(s: &State, id: Kiid) -> Option<(u32, u32)> {
    let engine = s.engine.as_ref()?;
    let design = engine.design();
    design
        .schematic()
        .screens
        .iter()
        .flat_map(|loaded| loaded.screen.items.iter())
        .find_map(|item| match item {
            SchItem::Bitmap(bitmap) if bitmap.uuid == id => PngHeader::read(&bitmap.data),
            _ => None,
        })
        .or_else(|| {
            design.pcb().drawings.iter().find_map(|drawing| match drawing {
                Drawing::ReferenceImage(image) if image.uuid == id => base64_decode(&image.data).and_then(|bytes| PngHeader::read(&bytes)),
                _ => None,
            })
        })
        .map(|header| (header.width, header.height))
}

fn set_minimum_size(s: &mut State) {
    let Some(id) = s.palette.form.as_ref().and_then(|form| form.ids.first().and_then(|id| Kiid::parse(id))) else { return };
    let Some((width, height)) = image_pixels(s, id) else { return };
    let shortest = f64::from(width.min(height)).max(1.0);
    let mut scale = (15_000.0 / shortest).ceil() / 1000.0;
    while shortest * scale < 15.0 {
        scale += 0.001;
    }
    if let Some(form) = s.palette.form.as_mut() {
        form.fill_number("scale", scale);
    }
    crate::shell::palette::form::check(s);
}

fn load(s: &State, form: &mut Form) {
    form.toggle("greyscale", false);
    form.toggle("confirm_large", false);
    let Some(id) = form.ids.first().and_then(|id| Kiid::parse(id)) else { return };
    let Some(engine) = s.engine.as_ref() else { return };
    let design = engine.design();
    let found = design
        .schematic()
        .screens
        .iter()
        .flat_map(|loaded| loaded.screen.items.iter())
        .find_map(|item| match item {
            SchItem::Bitmap(bitmap) if bitmap.uuid == id => Some((bitmap.scale, bitmap.ppi)),
            _ => None,
        })
        .or_else(|| {
            design.pcb().drawings.iter().find_map(|drawing| match drawing {
                Drawing::ReferenceImage(image) if image.uuid == id => {
                    Some((image.scale, base64_decode(&image.data).and_then(|data| PngHeader::read(&data)).map_or(300, |header| image.ppi(&header) as i32)))
                }
                _ => None,
            })
        });
    let Some((scale, ppi)) = found else { return };
    form.subject = format!("Image \u{b7} {ppi} ppi");
    form.fill_number("scale", scale);
    form.messages.clear();
    form.messages.push(("info".into(), format!("Pixels per inch of the picture: {ppi}")));
}
