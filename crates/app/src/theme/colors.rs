use rune::{Color, oklch, oklcha};

const HUE: f32 = 258.0;
const PORCELAIN_HUE: f32 = 85.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Appearance {
    #[default]
    Porcelain,
    Cold,
}

impl Appearance {
    pub fn colors(self) -> Colors {
        match self {
            Appearance::Porcelain => Colors::porcelain(),
            Appearance::Cold => Colors::cold(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Hash)]
pub struct Colors {
    pub appearance: Appearance,
    pub ground: Color,
    pub substrate: Color,
    pub panel: Color,
    pub raised: Color,
    pub overlay: Color,
    pub edge: Color,
    pub rule: Color,
    pub hover: Color,
    pub active: Color,
    pub pressed: Color,
    pub selected_wash: Color,
    pub selected_bar: Color,
    pub disabled_ink: Color,
    pub read_only_ink: Color,
    pub edited_dot: Color,
    pub focus_ring: Color,
    pub well: Color,
    pub ink: Color,
    pub ink_muted: Color,
    pub keycap_ink: Color,
    pub accent: Color,
    pub accent_ink: Color,
    pub accent_wash: Color,
    pub text_selection: Color,
    pub primary_fill: Color,
    pub primary_ink: Color,
    pub error: Color,
    pub warning: Color,
    pub guide: Color,
    pub guide_ink: Color,
    pub wire: Color,
    pub bus: Color,
    pub shadow: Color,
    pub scrim: Color,
    pub axes: [[u8; 3]; 3],
}

impl Colors {
    pub fn cold() -> Colors {
        let ground = oklch(0.16, 0.013, HUE);
        let ink = oklch(0.935, 0.006, HUE);
        Colors {
            appearance: Appearance::Cold,
            ground,
            substrate: oklch(0.185, 0.011, HUE),
            panel: oklch(0.215, 0.014, HUE),
            raised: oklch(0.25, 0.015, HUE),
            overlay: oklch(0.29, 0.016, HUE),
            edge: ink.alpha(0.14),
            rule: ink.alpha(0.06),
            hover: ink.alpha(0.05),
            active: ink.alpha(0.07),
            pressed: ink.alpha(0.08),
            selected_wash: ink.alpha(0.076),
            selected_bar: ink,
            disabled_ink: ink.alpha(0.45),
            read_only_ink: ink,
            edited_dot: oklch(0.715, 0.014, HUE),
            focus_ring: ink,
            well: oklch(0.185, 0.013, HUE),
            ink,
            ink_muted: oklch(0.83, 0.014, HUE),
            keycap_ink: ink.alpha(0.92),
            accent: oklch(0.74, 0.12, 48.0),
            accent_ink: oklch(0.22, 0.035, 48.0),
            accent_wash: oklcha(0.74, 0.12, 48.0, 0.14),
            text_selection: oklcha(0.74, 0.12, 48.0, 0.3),
            primary_fill: ink,
            primary_ink: ground,
            error: oklch(0.7, 0.16, 22.0),
            warning: oklch(0.82, 0.13, 82.0),
            guide: oklch(0.76, 0.22, 345.0),
            guide_ink: oklch(0.18, 0.05, 345.0),
            wire: oklch(0.78, 0.1, 160.0),
            bus: oklch(0.72, 0.11, 262.0),
            shadow: oklcha(0.08, 0.02, HUE, 0.16),
            scrim: oklcha(0.1, 0.015, HUE, 0.5),
            axes: [[224, 107, 97], [115, 194, 133], [115, 158, 242]],
        }
    }

    pub fn porcelain() -> Colors {
        let ground = oklch(0.972, 0.004, PORCELAIN_HUE);
        let ink = oklch(0.215, 0.006, PORCELAIN_HUE);
        Colors {
            appearance: Appearance::Porcelain,
            ground,
            substrate: oklch(0.958, 0.005, PORCELAIN_HUE),
            panel: oklch(0.985, 0.003, PORCELAIN_HUE),
            raised: oklch(0.995, 0.002, PORCELAIN_HUE),
            overlay: oklch(1.0, 0.0, PORCELAIN_HUE),
            edge: ink.alpha(0.11),
            rule: ink.alpha(0.075),
            hover: ink.alpha(0.04),
            active: ink.alpha(0.07),
            pressed: ink.alpha(0.09),
            selected_wash: ink.alpha(0.07),
            selected_bar: ink,
            disabled_ink: ink.alpha(0.45),
            read_only_ink: ink,
            edited_dot: oklch(0.52, 0.008, PORCELAIN_HUE),
            focus_ring: ink,
            well: oklch(0.948, 0.006, PORCELAIN_HUE),
            ink,
            ink_muted: oklch(0.52, 0.008, PORCELAIN_HUE),
            keycap_ink: oklch(0.52, 0.008, PORCELAIN_HUE),
            accent: oklch(0.62, 0.135, 48.0),
            accent_ink: oklch(0.99, 0.004, PORCELAIN_HUE),
            accent_wash: ink.alpha(0.07),
            text_selection: oklcha(0.62, 0.135, 48.0, 0.3),
            primary_fill: ink,
            primary_ink: ground,
            error: oklch(0.55, 0.19, 25.0),
            warning: oklch(0.62, 0.13, 70.0),
            guide: oklch(0.55, 0.25, 350.0),
            guide_ink: oklch(0.99, 0.004, 350.0),
            wire: oklch(0.52, 0.12, 155.0),
            bus: oklch(0.5, 0.13, 262.0),
            shadow: oklcha(0.3, 0.02, PORCELAIN_HUE, 0.16),
            scrim: oklcha(0.3, 0.01, PORCELAIN_HUE, 0.28),
            axes: [[189, 77, 56], [56, 138, 87], [56, 107, 184]],
        }
    }
}
