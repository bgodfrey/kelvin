use kelvin_engine::datasheet_check::{Finding, Listed, Unchecked};
use kelvin_engine::fab::ready::Made;
use kelvin_engine::fab::parts_order::{Line, Order, Supply, Swap};

use super::super::super::State;
use super::Found;

#[derive(Clone, Copy, PartialEq)]
pub(in super::super::super) enum Stage {
    Found,
    Clean,
    Refused,
    Files,
}

fn supply(number: &str, mpn: &str, package: &str, stock: u64, basic: bool, prices: &[(u64, f64)]) -> Supply {
    Supply { number: number.into(), mpn: mpn.into(), maker: String::new(), package: package.into(), stock, basic, prices: prices.to_vec() }
}

fn line(parts: &[&str], value: &str, supply: Supply) -> Line {
    Line { parts: parts.iter().map(|part| (*part).into()).collect(), value: value.into(), number: supply.number.clone(), supply: Some(supply) }
}

fn fault(id: u32, parts: &[&str], pins: &[&str], claim: &str, fix: &str, proof: Option<(usize, &str)>) -> Listed {
    let words = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
    Listed {
        id, dismissed: false, out_of_date: false, unfitted: Vec::new(),
        finding: Finding {
            parts: words(parts), pins: words(pins), claim: claim.into(), why: String::new(), fix: fix.into(), datasheet: String::new(), url: "https://example.com/datasheet.pdf".into(),
            page: proof.map(|(page, _)| page), quote: proof.map(|(_, quote)| quote.to_owned()).unwrap_or_default(), confidence: None,
            unproven: proof.is_none().then(|| "No page says this".to_owned()), circuit: String::new(), reason: None,
        },
    }
}

fn lines() -> Vec<Line> {
    vec![
        line(&["C2", "C3", "C4", "C8"], "10uF", supply("C15850", "CL21A106KAYNNNE", "0805", 5_214_000, true, &[(1, 0.0161), (500, 0.0118)])),
        line(&["C1", "C12", "C16", "C17", "C19", "C24", "C25"], "100nF", supply("C14663", "CC0603KRX7R9BB104", "0603", 41_000_000, true, &[(1, 0.0029)])),
        line(&["L1"], "2.2uH", supply("C408412", "MLP2016H2R2MT0S1", "0806", 13, false, &[(1, 0.2874), (100, 0.2210)])),
        line(&["J3"], "USB_C_Receptacle", supply("C165948", "TYPE-C-31-M-12", "SMD", 184_220, false, &[(1, 0.4120), (150, 0.1689)])),
        line(&["SW1", "SW2"], "SW_Push", supply("C318884", "B3U-1000P", "SMD", 9_310, false, &[(1, 0.7421), (50, 0.5608)])),
        line(&["D3"], "LED_ARGB", supply("C2874885", "WS2812B-2020", "SMD2020", 77_400, false, &[(1, 0.1096)])),
    ]
}

pub(in super::super::super) fn stage(s: &mut State, stage: Stage) {
    let words = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
    let clean = matches!(stage, Stage::Clean | Stage::Files);
    let mut order = Order { at: u64::MAX, boards: 30, allowed: stage != Stage::Refused, lines: lines(), swaps: Vec::new(), unnumbered: words(&["J1", "J2"]) };
    let inductor = supply("C167800", "LQM2MPN2R2MG0L", "0806", 41_880, false, &[(1, 0.1130), (150, 0.0884)]);
    let button = supply("C2888493", "TS-1088-AR02016", "SMD-2P", 162_300, true, &[(1, 0.0361), (500, 0.0290)]);
    if clean {
        order.lines[2] = line(&["L1"], "2.2uH", inductor);
        order.lines[4] = line(&["SW1", "SW2"], "SW_Push", button);
    } else {
        order.swaps = vec![
            Swap { parts: words(&["L1"]), from: "C408412".into(), to: inductor, why: "Same size and value, and it carries 1.2 A. The regulator needs 0.9 A.".into(), same_package: true },
            Swap { parts: words(&["SW1", "SW2"]), from: "C318884".into(), to: button, why: "It has the same press force, and JLCPCB keeps it loaded, so there is no $3 loading fee.".into(), same_package: false },
        ];
    }
    let faults = if clean { Vec::new() } else {
        vec![
            fault(1, &["J8"], &["J8.3"], "The debug connector's reset pin isn't connected", "Connect J8 pin 3 to the RESET net at R2.", Some((14, "nRESET must be routed to the debug connector to recover a locked device."))),
            fault(2, &["C18", "C20"], &[], "The crystal's capacitors look too large", "Change C18 and C20 to 8 pF.", None),
        ]
    };
    let unchecked = vec![Unchecked { parts: words(&["J4", "J5"]), why: "The maker's site has no datasheet for them.".into() }];
    if stage == Stage::Files {
        let folder = s.engine.as_ref().map(|engine| engine.design().dir.join("order")).unwrap_or_default();
        let made = Made {
            files: [("Gerbers", "RoyalBlue54L-Feather-gerbers.zip"), ("Parts list", "RoyalBlue54L-Feather-bom.csv"), ("Part positions", "RoyalBlue54L-Feather-cpl.csv")].map(|(label, name)| (label, folder.join(name))).to_vec(),
            sheet: [("Layers", "4"), ("Size", "22.9 × 50.8 mm"), ("Board thickness", "1.6 mm"), ("Surface finish", "ENIG"), ("Assembly side", "Top")].map(|(label, value)| (label.to_owned(), value.to_owned())).to_vec(),
            problems: Vec::new(), grid: Some((4, 1)), folder,
        };
        s.bots.thread.order.files.made = super::files::key(s).map(|key| (key, made));
    }
    s.bots.thread.order.landing = true;
    s.bots.thread.order.found = Some(Found { order, faults, unchecked });
}
