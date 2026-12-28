use std::collections::BTreeMap;

use kelvin_engine::parts::plan::{Connection, Evidence, Plan};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Material {
    pub references: Vec<String>,
    pub code: String,
    pub mpn: String,
    pub footprint: String,
    pub needed: u32,
    pub stock: u32,
    pub unit_usd_micros: u64,
    pub observed: String,
    pub datasheet: String,
    pub drawing: Option<String>,
    pub citations: Vec<Citation>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Citation {
    pub pin: String,
    pub signal: String,
    pub net: Option<String>,
    pub page: usize,
    pub line: Option<usize>,
    pub text: String,
}

pub(super) fn collect(plan: &Plan, proof: &Evidence, codes: &BTreeMap<String, String>) -> Result<Vec<Material>, String> {
    let mut materials = Vec::new();
    for offer in &proof.offers {
        let mut parts = plan.parts.iter().filter(|p| p.mpn == offer.mpn).peekable();
        let Some(first) = parts.peek().copied() else { return Err(format!("No placement for {}.", offer.mpn)) };
        let sheet = proof.datasheets.iter().find(|s| s.mpn == offer.mpn).ok_or_else(|| format!("No pin evidence for {}.", offer.mpn))?;
        let mut material = Material {
            references: Vec::new(), code: codes[&first.reference].clone(), mpn: first.mpn.clone(),
            footprint: first.footprint.clone(), needed: offer.quantity, stock: offer.stock, unit_usd_micros: offer.unit_price_micros,
            observed: offer.date.clone(), datasheet: sheet.source.clone(), drawing: sheet.pin_basis().map(str::to_owned),
            citations: Vec::new(),
        };
        for part in parts {
            material.references.push(part.reference.clone());
            for pin in &part.pins {
                let net = match &pin.connection { Connection::Net(net) => Some(net.clone()), Connection::NoConnect => None };
                material.citations.push(Citation {
                    pin: format!("{}.{}", part.reference, pin.number), signal: pin.signal.clone(), net,
                    page: pin.page, line: (pin.line > 0).then_some(pin.line), text: pin.quote.clone(),
                });
            }
        }
        materials.push(material);
    }
    materials.sort_by(|a, b| a.references.cmp(&b.references));
    Ok(materials)
}
