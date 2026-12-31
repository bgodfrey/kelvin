use rune::{HelpLook, Shadow};
use rune_kit::{Kit, PaletteFocus, PaletteSeed};

mod colors;
mod layers;
mod ramp;
pub mod marks;
pub mod motion;
pub mod plot;
pub mod schematic;
pub mod text;

pub use colors::{Appearance, Colors};
pub use layers::LayerPalette;

pub fn srgb([r, g, b]: [f32; 3]) -> rune::Color {
    let [r, g, b] = [r, g, b].map(rune::color::srgb_decode);
    rune::Color { r, g, b, a: 1.0 }
}

pub mod radius {
    pub const INSET: f32 = 4.0;
    pub const PANEL: f32 = 12.0;
    pub const ROW: f32 = 6.0;
    pub const FIELD: f32 = 6.0;
    pub const BUTTON: f32 = 7.0;
    pub const SHEET: f32 = 14.0;
    pub const SHEET_INSET: f32 = 6.0;
    pub const SHEET_ROW: f32 = SHEET - SHEET_INSET;
    pub const TIP: f32 = 6.0;
    pub const KEYCAP: f32 = 4.0;
    pub const CONTROL: f32 = 10.0;
    pub const PLATE: f32 = 18.0;
    pub const MARK: f32 = 2.0;
    pub const CHECK: f32 = KEYCAP;
    pub const FULL: f32 = 1000.0;
    pub const CHIP: f32 = 8.0;
    pub const SEGMENTED: f32 = 9.0;
    pub const SEGMENT: f32 = 7.0;
    pub const CHOICE: f32 = 11.0;
}

pub mod space {
    pub const EDGE: f32 = 12.0;
    pub const CONTROL: f32 = 36.0;
    pub const ROW_H: f32 = 28.0;
    pub const ROW_PAD: f32 = 8.0;
    pub const RAIL_H: f32 = 26.0;
    pub const STATUS_H: f32 = RAIL_H;
    pub const ICON_BUTTON: f32 = 28.0;
    pub const FIELD_H: f32 = 24.0;
    pub const DIALOG_HEADER_H: f32 = 48.0;
    pub const HEADER_H: f32 = 40.0;
    pub const BUTTON_H: f32 = 26.0;
    pub const PRIMARY_H: f32 = 32.0;
    pub const DIALOG_FOOTER_H: f32 = 56.0;
    pub const DIALOG_PAD: f32 = 16.0;
    pub const BUTTON_GAP: f32 = 8.0;
    pub const STRIP_PAD: f32 = 4.0;
    pub const STRIP_GAP: f32 = 2.0;
    pub const DIVIDER_H: f32 = 16.0;
    pub const DIVIDER_MARGIN: f32 = 3.0;
    pub const RING_GAP: f32 = 3.0;
}

pub mod step {
    pub const HAIR: f32 = 1.0;
    pub const HALF: f32 = 2.0;
    pub const S1: f32 = 4.0;
    pub const S1H: f32 = 6.0;
    pub const S2: f32 = 8.0;
    pub const S2H: f32 = 10.0;
    pub const S3: f32 = 12.0;
    pub const S3H: f32 = 14.0;
    pub const S4: f32 = 16.0;
    pub const S5: f32 = 20.0;
    pub const S6: f32 = 24.0;
}

pub mod stroke {
    pub const FINE: f32 = 0.5;
    pub const HAIRLINE: f32 = 1.0;
    pub const RING: f32 = 1.5;
}

pub mod shadow {
    pub const DIALOG_Y: f32 = 24.0;
    pub const DIALOG_BLUR: f32 = 64.0;
}

pub mod size {
    pub const CHAT_IMAGE_W: f32 = 100.0;
    pub const CHAT_IMAGE_H: f32 = 74.0;
    pub const VIEWER_MIN_W: f32 = 400.0;
    pub const VIEWER_MIN_H: f32 = 120.0;
    pub const DOT: f32 = 6.0;
    pub const STATUS_DOT: f32 = 8.0;
    pub const PANE_MARK: f32 = 2.0;
    pub const POPOVER_W: f32 = 460.0;
    pub const ABOUT_PAGE_H: f32 = 240.0;
    pub const TRANSCRIPT_H: f32 = 360.0;
    pub const TRANSCRIPT_REVIEW_MIN_H: f32 = 64.0;
    pub const GRIP_W: f32 = 4.0;
    pub const GRIP_H: f32 = 28.0;
    pub const COLUMN_S: f32 = 72.0;
    pub const COLUMN_M: f32 = 96.0;
    pub const COLUMN_L: f32 = 128.0;
    pub const COLUMN_XL: f32 = 168.0;
}

pub struct Theme {
    pub c: Colors,
    pub kit: Box<Kit>,
}

impl Theme {
    pub fn of(appearance: Appearance) -> Theme {
        let c = appearance.colors();
        Theme { kit: Box::new(kit(&c)), c }
    }
}

pub fn kit(c: &Colors) -> Kit {
    let mut kit = Kit::from_palette_focus(PaletteSeed { bg: c.raised, fg: c.ink, accent: c.accent }, PaletteFocus::Ink);
    kit.c.bg_accent = c.ink;
    kit.c.knob_on = c.raised;
    kit.c.submit_fg = c.primary_ink;
    kit.c.submit_icon = c.primary_ink;
    kit.c.bg_icon_button_contrast = c.primary_fill;
    kit.c.submit_highlight = rune::Color::TRANSPARENT;
    kit.elevation.button_contrast = Vec::new();
    kit.elevation.button_neutral = vec![rune::Shadow { spread: 1.0, color: c.ink.alpha(0.13), ..rune::Shadow::default() }];
    let lift = |y: f32, blur: f32| Shadow { y, blur, color: c.shadow, ..Shadow::default() };
    kit.elevation.md = vec![lift(1.0, 2.0), lift(6.0, 16.0)];
    kit.elevation.floating = kit.elevation.md.clone();
    kit.elevation.overlay = vec![lift(24.0, 64.0)];
    kit.c.hover = c.hover;
    kit.c.pressed = c.ink.alpha(0.154);
    kit.c.text_muted = c.ink_muted;
    if c.appearance == Appearance::Porcelain {
        kit.c.text_faint = c.ink_muted;
    }
    kit.c.icon_muted = c.ink_muted;
    kit.radius = rune_kit::Radius { xs: radius::KEYCAP, sm: radius::TIP, md: radius::ROW, lg: radius::PANEL, xl: radius::SHEET };
    kit.motion = rune_kit::Motion { control: motion::FAST, overlay: motion::MODERATE, disclosure: motion::MODERATE };
    kit.ty.ui = text::BODY;
    kit.ty.ui_medium = text::BODY_MEDIUM;
    kit.c.bg_button_neutral = c.overlay;
    kit.ty.ui_compact = text::BODY;
    kit.ty.small = text::MICRO;
    kit.ty.small_medium = text::MICRO;
    kit.ty.text_small = text::LABEL;
    kit.ty.text_small_medium = text::LABEL_STRONG;
    kit.ty.mono = text::MONO;
    kit
}

pub fn help_look(t: &Theme) -> HelpLook {
    let c = &t.c;
    HelpLook::system(true)
        .fill(c.ink)
        .ink(c.ground)
        .ring(0.0, c.ink)
        .radius(radius::TIP)
        .padding(8.0, 5.0)
        .font(text::LABEL)
        .gap(6.0)
        .delay(motion::TIP_DELAY)
        .skip_delay(0.3)
        .fade(motion::TIP_ENTER, motion::FAST_EXIT.into(), motion::TIP_SCALE)
        .keycaps(c.ground.alpha(0.08), c.ground.alpha(0.62), text::MICRO, false)
        .keycap_shape(16.0, 4.0, 3.0, 2.0, 8.0)
        .shadows([Shadow { y: 4.0, blur: 14.0, color: c.shadow, ..Shadow::default() }])
}
