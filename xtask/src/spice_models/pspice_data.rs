use std::collections::BTreeMap;

pub(super) struct Traces {
    pub(super) sweep: Vec<f64>,
    pub(super) by_name: BTreeMap<String, Vec<f64>>,
}

fn word<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn int(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(word(bytes, at)?) as usize)
}

fn long(bytes: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u64::from_le_bytes(word(bytes, at)?)).ok()
}

fn column(bytes: &[u8], mut block: usize) -> Option<Vec<f64>> {
    let mut values = Vec::new();
    while block != 0 {
        let (next, rows) = (long(bytes, block)?, long(bytes, block + 8)?);
        for row in 0..rows {
            values.push(f64::from_le_bytes(word(bytes, block + 32 + row * 8)?));
        }
        if next != 0 && next <= block {
            return None;
        }
        block = next;
    }
    Some(values)
}

pub(super) fn read(bytes: &[u8]) -> Option<Traces> {
    const LAST_PROPERTY: &[u8] = b"SweepMode\0";
    let mut at = bytes.windows(LAST_PROPERTY.len()).position(|part| part == LAST_PROPERTY)? + LAST_PROPERTY.len() + 4;
    let count = int(bytes, at)?;
    at += 4;
    let mut names = Vec::new();
    for _ in 0..count {
        if int(bytes, at + 4)? != 8 {
            return None;
        }
        let aliases = int(bytes, at + 8)?;
        at += 12;
        let mut own = Vec::new();
        for _ in 0..aliases {
            let length = int(bytes, at)?;
            own.push(String::from_utf8_lossy(bytes.get(at + 4..at + 4 + length)?).to_uppercase());
            at += 5 + length;
        }
        names.push(own);
    }
    let mut sweep = Vec::new();
    let mut by_name = BTreeMap::new();
    for (index, own) in names.into_iter().enumerate() {
        let values = column(bytes, long(bytes, at + 8 * (index + 1))?)?;
        if index == 0 {
            sweep = values;
            continue;
        }
        if values.len() != sweep.len() {
            return None;
        }
        by_name.extend(own.into_iter().map(|name| (name, values.clone())));
    }
    Some(Traces { sweep, by_name })
}
