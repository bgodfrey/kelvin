use rune::TextStyle;

pub const FONTS: &[&[u8]] = &[
    include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/IBMPlexMono-Regular.ttf"),
];

pub const FAMILIES: (&str, &str) = ("Inter", "IBM Plex Mono");

pub const TNUM: &str = "'tnum' 1";

pub const BODY: TextStyle = TextStyle::new(13.0, 400.0).lh(20.0);
pub const BODY_MEDIUM: TextStyle = TextStyle::new(13.0, 500.0).lh(20.0);
pub const BODY_STRONG: TextStyle = TextStyle::new(13.0, 600.0).lh(20.0);
pub const LABEL: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);
pub const LABEL_STRONG: TextStyle = TextStyle::new(12.0, 500.0).lh(16.0);
pub const MICRO: TextStyle = TextStyle::new(11.0, 500.0).lh(14.0);
pub const PUNCTUATION_CAP: TextStyle = TextStyle::new(16.0, 500.0).lh(14.0).mono();
pub const FIGURE: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0).features(TNUM);
pub const MONO_STRONG: TextStyle = TextStyle::new(12.0, 700.0).lh(16.0).mono();
pub const MONO: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0).mono();
pub const SCRIPT: TextStyle = TextStyle::new(9.0, 400.0).lh(12.0).mono();
pub const ONBOARD: TextStyle = TextStyle::new(32.0, 600.0).lh(38.0).tracking(-0.75);
pub const ONBOARD_LEAD: TextStyle = TextStyle::new(15.0, 400.0).lh(23.0);
pub const HEADING: TextStyle = TextStyle::new(16.0, 600.0).lh(24.0);
pub const QUERY: TextStyle = TextStyle::new(15.0, 400.0).lh(22.0);
pub const SPECIMEN: TextStyle = TextStyle::new(11.0, 400.0).lh(14.0).mono();
pub const TITLE: TextStyle = TextStyle::new(22.0, 600.0).lh(28.0).tracking(-0.45);

pub const MESSAGE: TextStyle = TextStyle::new(14.0, 400.0).lh(21.0);
pub const CONTACT: TextStyle = TextStyle::new(14.0, 500.0).lh(20.0);
