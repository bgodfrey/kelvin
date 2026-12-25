// Port of zint 2.15.0.9 backend/qr.c (QR Code and Micro QR Code for one segment, without Structured Append and GS1; rMQR and UPNQR are
// not reached from PCB_BARCODE). The mode costing adapts Project Nayuki's QR Code generator (MIT).

use std::ops::Range;

use super::common::{is_digit, Symbol};
use super::eci::{is_eci_convertible, sjis_utf8, utf8_to_eci};
use super::qr_tables::*;
use super::reedsol::Rs;
use super::{error, ZintError};

const QR_MULT: u32 = 6;
const QR_MICROQR_MAX: u32 = 774;
const MAX_VERSION: usize = 40;

#[derive(Clone, Copy, PartialEq, Eq)]
enum EccLevel {
    L,
    M,
    Q,
    H,
}

impl EccLevel {
    fn requested(option_1: i32) -> Option<EccLevel> {
        match option_1 {
            1 => Some(EccLevel::L),
            2 => Some(EccLevel::M),
            3 => Some(EccLevel::Q),
            4 => Some(EccLevel::H),
            _ => None,
        }
    }

    fn name(self) -> char {
        match self {
            EccLevel::L => 'L',
            EccLevel::M => 'M',
            EccLevel::Q => 'Q',
            EccLevel::H => 'H',
        }
    }

    fn format_bits(self) -> usize {
        match self {
            EccLevel::L => 0x08,
            EccLevel::M => 0x00,
            EccLevel::Q => 0x18,
            EccLevel::H => 0x10,
        }
    }

    fn data_codewords(self, version: usize) -> usize {
        usize::from(QR_DATA_CODEWORDS[self as usize * MAX_VERSION + version - 1])
    }

    fn data_bits(self, version: usize) -> usize {
        self.data_codewords(version) * 8
    }

    fn blocks(self, version: usize) -> usize {
        usize::from(QR_BLOCKS[self as usize * MAX_VERSION + version - 1].unsigned_abs())
    }

    fn microqr_data(self, version: usize) -> MicroCapacity {
        let [bits, data_codewords, ecc_codewords] = MICROQR_DATA.as_chunks().0[self as usize * 4 + version].map(usize::from);
        MicroCapacity { bits, data_codewords, ecc_codewords }
    }
}

struct MicroCapacity {
    bits: usize,
    data_codewords: usize,
    ecc_codewords: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Numeric,
    Alpha,
    Byte,
    Kanji,
}

const MODES: [Mode; 4] = [Mode::Numeric, Mode::Alpha, Mode::Byte, Mode::Kanji];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Version {
    Qr(usize),
    Micro(usize),
}

impl Version {
    fn mode_bits(self) -> usize {
        match self {
            Version::Qr(_) => 4,
            Version::Micro(version) => version,
        }
    }

    fn cci_bits(self) -> [usize; 4] {
        match self {
            Version::Qr(..=9) => [10, 9, 8, 8],
            Version::Qr(..=26) => [12, 11, 16, 10],
            Version::Qr(_) => [14, 13, 16, 12],
            Version::Micro(0) => [3, 0, 0, 0],
            Version::Micro(1) => [4, 3, 0, 0],
            Version::Micro(2) => [5, 4, 4, 3],
            Version::Micro(_) => [6, 5, 5, 4],
        }
    }

    fn head_costs(self) -> [u32; 4] {
        self.cci_bits().map(|bits| if bits == 0 { QR_MICROQR_MAX } else { (bits + self.mode_bits()) as u32 * QR_MULT })
    }

    fn mode_indicator(self, mode: Mode) -> u32 {
        match self {
            Version::Qr(_) => 1 << mode as u32,
            Version::Micro(0) => 0,
            Version::Micro(_) => mode as u32,
        }
    }

    fn encodes(self, mode: Mode) -> bool {
        self.cci_bits()[mode as usize] != 0
    }
}

fn is_alpha(glyph: u32) -> bool {
    u8::try_from(glyph).is_ok_and(|c| matches!(c, b'0'..=b'9' | b'A'..=b'Z' | b' ' | b'$' | b'%' | b'*' | b'+' | b'-' | b'.' | b'/' | b':'))
}

fn bin_append(bits: &mut Vec<bool>, arg: u32, length: usize) {
    bits.extend((0..length).rev().map(|i| arg >> i & 1 != 0));
}

fn pack_bits(bits: &[bool]) -> impl Iterator<Item = u8> + '_ {
    bits.chunks(8).map(|byte| byte.iter().zip([0x80, 0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0x01]).filter(|(set, _)| **set).map(|(_, bit)| bit).sum())
}

fn eci_bits(eci: u32) -> usize {
    match eci {
        ..=127 => 8,
        ..=16383 => 16,
        _ => 24,
    }
}

#[derive(Default)]
struct Run {
    end: usize,
    cost: u32,
}

impl Run {
    fn numeric(&mut self, ddata: &[u32], in_posn: usize) -> Option<u32> {
        if in_posn >= self.end {
            let digits = ddata.iter().skip(in_posn).take(3).take_while(|&&glyph| is_digit(glyph)).count();
            self.cost = match digits {
                0 => return None,
                1 => 24,
                2 => 21,
                _ => 20,
            };
            self.end = in_posn + digits;
        }
        Some(self.cost)
    }

    fn alpha(&mut self, ddata: &[u32], in_posn: usize) -> Option<u32> {
        let next = ddata.get(in_posn + 1);
        if in_posn < self.end {
            return Some(if next.is_some() { 33 } else { 36 });
        }
        if !is_alpha(ddata[in_posn]) {
            return None;
        }
        let two_alphas = next.is_some_and(|&glyph| is_alpha(glyph));
        self.end = in_posn + if two_alphas { 2 } else { 1 };
        Some(if two_alphas { 33 } else { 36 })
    }
}

fn define_mode(ddata: &[u32], version: Version) -> Vec<Mode> {
    let head = version.head_costs();
    let mode_cost = |mode: Mode, cost: u32| if version.encodes(mode) { cost } else { QR_MICROQR_MAX };
    let (mut numeric, mut alpha) = (Run::default(), Run::default());
    let mut prev_costs = head;
    let mut steps = Vec::with_capacity(ddata.len());
    for (i, &glyph) in ddata.iter().enumerate() {
        let added = if glyph > 0xFF {
            [None, None, Some(mode_cost(Mode::Byte, 96)), Some(mode_cost(Mode::Kanji, 78))]
        } else {
            let alpha = alpha.alpha(ddata, i).map(|cost| mode_cost(Mode::Alpha, cost));
            [numeric.numeric(ddata, i), alpha, Some(mode_cost(Mode::Byte, 48)), None]
        };
        let mut cheapest: [Option<(u32, Mode)>; 4] = [None; 4];
        for ((slot, mode), (added, previous)) in cheapest.iter_mut().zip(MODES).zip(added.into_iter().zip(prev_costs)) {
            *slot = added.map(|added| (previous + added, mode));
        }
        for (j, head) in head.into_iter().enumerate() {
            for (k, from) in MODES.into_iter().enumerate() {
                if j != k
                    && let Some((cost, _)) = cheapest[k]
                    && cheapest[j].is_none_or(|(current, _)| cost + head < current)
                {
                    cheapest[j] = Some((cost + head, from));
                }
            }
        }
        let cheapest = cheapest.map(|entry| entry.expect("the byte mode reaches every other mode"));
        prev_costs = cheapest.map(|(cost, _)| cost);
        steps.push(cheapest.map(|(_, mode)| mode));
    }
    let last = prev_costs.into_iter().zip(MODES).min_by_key(|&(cost, _)| cost);
    let mut mode = last.map_or(Mode::Numeric, |(_, mode)| mode);
    let mut modes: Vec<Mode> = steps
        .iter()
        .rev()
        .map(|from| {
            mode = from[mode as usize];
            mode
        })
        .collect();
    modes.reverse();
    modes
}

fn mode_blocks<'a>(modes: &'a [Mode], ddata: &'a [u32]) -> impl Iterator<Item = (Mode, &'a [u32])> {
    let mut rest = ddata;
    modes.chunk_by(PartialEq::eq).map(move |run| (run[0], rest.split_off(..run.len()).unwrap_or_default()))
}

fn alphanumeric(glyph: u32) -> u32 {
    u32::from(QR_ALPHANUMERIC[glyph as usize - 32].unsigned_abs())
}

fn kanji_value(jis: u32) -> u32 {
    let jis = match jis {
        0x8140..=0x9ffc => jis - 0x8140,
        0xe040..=0xebbf => jis - 0xc140,
        _ => jis,
    };
    (jis >> 8) * 0xc0 + (jis & 0xff)
}

fn is_double_byte(glyph: u32) -> bool {
    glyph > 0xFF
}

fn binary(version: Version, modes: &[Mode], ddata: &[u32], eci: u32) -> Vec<bool> {
    let mut bits = Vec::new();
    if eci != 0 {
        bin_append(&mut bits, 7, 4);
        let prefix = match eci_bits(eci) {
            8 => 0,
            16 => 0x8000,
            _ => 0xC0_0000,
        };
        bin_append(&mut bits, prefix + eci, eci_bits(eci));
    }
    for (mode, block) in mode_blocks(modes, ddata) {
        bin_append(&mut bits, version.mode_indicator(mode), version.mode_bits());
        let double_bytes = if mode == Mode::Byte { block.iter().filter(|&&glyph| is_double_byte(glyph)).count() } else { 0 };
        bin_append(&mut bits, (block.len() + double_bytes) as u32, version.cci_bits()[mode as usize]);
        match mode {
            Mode::Kanji => block.iter().for_each(|&jis| bin_append(&mut bits, kanji_value(jis), 13)),
            Mode::Byte => block.iter().for_each(|&byte| bin_append(&mut bits, byte, if is_double_byte(byte) { 16 } else { 8 })),
            Mode::Alpha => {
                for pair in block.chunks(2) {
                    bin_append(&mut bits, pair.iter().fold(0, |prod, &glyph| prod * 45 + alphanumeric(glyph)), 1 + 5 * pair.len());
                }
            }
            Mode::Numeric => {
                for digits in block.chunks(3) {
                    bin_append(&mut bits, digits.iter().fold(0, |prod, &digit| prod * 10 + digit - u32::from('0')), 1 + 3 * digits.len());
                }
            }
        }
    }
    bits
}

fn binary_stream(version: Version, target_codewords: usize, modes: &[Mode], ddata: &[u32], eci: u32) -> Vec<u8> {
    let mut bits = binary(version, modes, ddata, eci);
    let used = bits.len();
    if used < target_codewords * 8 {
        bits.resize((used + 4).min(target_codewords * 8), false);
    }
    pack_bits(&bits).chain([0xec, 0x11].into_iter().cycle()).take(target_codewords).collect()
}

fn interleave<B: AsRef<[u8]>>(blocks: &[B]) -> impl Iterator<Item = u8> {
    let longest = blocks.iter().map(|block| block.as_ref().len()).max().unwrap_or(0);
    (0..longest).flat_map(move |j| blocks.iter().filter_map(move |block| block.as_ref().get(j).copied()))
}

fn add_ecc(datastream: &[u8], version: usize, blocks: usize) -> Vec<u8> {
    let ecc_block_length = (usize::from(QR_TOTAL_CODEWORDS[version - 1]) - datastream.len()) / blocks;
    let short_data_block_length = datastream.len() / blocks;
    let qty_short_blocks = blocks - datastream.len() % blocks;
    let (short, long) = datastream.split_at(qty_short_blocks * short_data_block_length);
    let data_blocks: Vec<&[u8]> = short.chunks(short_data_block_length).chain(long.chunks(short_data_block_length + 1)).collect();
    let rs = Rs::new(0x11d, ecc_block_length, 0);
    let ecc_blocks: Vec<Vec<u8>> = data_blocks.iter().map(|block| rs.encode(block)).collect();
    interleave(&data_blocks).chain(interleave(&ecc_blocks)).collect()
}

struct Grid {
    size: usize,
    cells: Vec<u8>,
}

impl Grid {
    fn new(size: usize) -> Grid {
        Grid { size, cells: vec![0; size * size] }
    }

    fn at(&mut self, row: usize, column: usize) -> &mut u8 {
        &mut self.cells[row * self.size + column]
    }

    fn is_free(&self, row: usize, column: usize) -> bool {
        is_free(self.cells[row * self.size + column])
    }

    fn rows(&self) -> std::slice::ChunksExact<'_, u8> {
        self.cells.chunks_exact(self.size)
    }

    fn area(&mut self, rows: Range<usize>, columns: Range<usize>) -> impl Iterator<Item = &mut [u8]> {
        self.cells.chunks_exact_mut(self.size).take(rows.end).skip(rows.start).map(move |row| &mut row[columns.clone()])
    }

    fn fill(&mut self, rows: Range<usize>, columns: Range<usize>, value: u8) {
        self.area(rows, columns).for_each(|cells| cells.fill(value));
    }

    fn mark(&mut self, rows: Range<usize>, columns: Range<usize>, bits: u8) {
        self.area(rows, columns).flatten().for_each(|cell| *cell |= bits);
    }

    fn stamp<const N: usize>(&mut self, row: usize, column: usize, pattern: [u8; N]) {
        for (cells, bits) in self.area(row..row + N, column..column + N).zip(pattern) {
            for (xp, cell) in cells.iter_mut().rev().enumerate() {
                *cell = 0x10 | (bits >> xp & 1);
            }
        }
    }

    fn timing(&mut self, line: usize) {
        for i in 0..self.size {
            let value = if i.is_multiple_of(2) { 0x21 } else { 0x20 };
            *self.at(line, i) = value;
            *self.at(i, line) = value;
        }
    }

    fn mask_patterns(&self) -> Vec<u8> {
        let cells = self.cells.iter().enumerate();
        cells.map(|(i, &cell)| if is_free(cell) { mask_patterns(i / self.size, i % self.size) } else { 0 }).collect()
    }

    fn apply_mask(&mut self, mask: &[u8], pattern: usize) {
        for (cell, mask) in self.cells.iter_mut().zip(mask) {
            *cell ^= mask >> pattern & 1;
        }
    }

    fn write_symbol(&self, symbol: &mut Symbol) {
        symbol.width = self.size;
        symbol.rows = self.size;
        for (i, row) in self.rows().enumerate() {
            for (j, _) in row.iter().enumerate().filter(|(_, cell)| **cell & 0x01 != 0) {
                symbol.set_module(i, j);
            }
            symbol.set_row_height(i, 1.0);
        }
        symbol.height = self.size as f32;
    }
}

fn is_free(cell: u8) -> bool {
    cell & 0xf0 == 0
}

const FINDER: [u8; 7] = [0x7F, 0x41, 0x5D, 0x5D, 0x5D, 0x41, 0x7F];
const ALIGNMENT: [u8; 5] = [0x1F, 0x11, 0x15, 0x11, 0x1F];

fn setup_grid(size: usize, version: usize) -> Grid {
    let mut grid = Grid::new(size);
    let far = size - 8;
    grid.timing(6);
    grid.stamp(0, 0, FINDER);
    grid.stamp(size - 7, 0, FINDER);
    grid.stamp(0, size - 7, FINDER);
    for (rows, columns) in [(7..8, 0..8), (0..8, 7..8), (7..8, far..size), (0..8, far..far + 1), (far..far + 1, 0..8), (far..size, 7..8)] {
        grid.fill(rows, columns, 0x10);
    }
    if version != 1 {
        let centres = &QR_TABLE_E1[(version - 2) * 7..][..usize::from(QR_ALIGN_LOOPSIZE[version - 1].unsigned_abs())];
        for x in centres.iter().copied().map(usize::from) {
            for y in centres.iter().copied().map(usize::from) {
                if *grid.at(y, x) & 0x10 == 0 {
                    grid.stamp(y - 2, x - 2, ALIGNMENT);
                }
            }
        }
    }
    grid.mark(8..9, 0..9, 0x20);
    grid.mark(0..8, 8..9, 0x20);
    grid.fill(8..9, far..size, 0x20);
    grid.fill(far..size, 8..9, 0x20);
    *grid.at(far, 8) = 0x21;
    if version >= 7 {
        grid.fill(size - 11..far, 0..6, 0x20);
        grid.fill(0..6, size - 11..far, 0x20);
    }
    grid
}

fn populate_grid(grid: &mut Grid, first_row: usize, timing_column: usize, bits: impl IntoIterator<Item = bool>) {
    let mut bits = bits.into_iter().map(u8::from);
    let columns = (1..grid.size).rev().step_by(2).map(|x| if x > timing_column { x } else { x - 1 });
    for (n, right) in columns.enumerate() {
        for step in 0..grid.size - first_row {
            let y = if n.is_multiple_of(2) { grid.size - 1 - step } else { first_row + step };
            for x in [right, right - 1] {
                if grid.is_free(y, x) {
                    let Some(bit) = bits.next() else { return };
                    *grid.at(y, x) = bit;
                }
            }
        }
    }
}

fn run_penalty(line: &[u8]) -> i32 {
    line.chunk_by(PartialEq::eq).map(|run| run.len() as i32).filter(|&block| block >= 5).map(|block| block - 2).sum()
}

fn finder_penalty(line: &[u8]) -> i32 {
    const H1011101: [u8; 7] = [1, 0, 1, 1, 1, 0, 1];
    let is_light = |cells: &[u8]| cells.iter().all(|&cell| cell == 0);
    let mut result = 0;
    let mut x = 0;
    while let Some((window, after)) = line.get(x..).and_then(<[u8]>::split_first_chunk) {
        if *window != H1011101 {
            x += 1;
            continue;
        }
        if is_light(&line[x.saturating_sub(4)..x]) || is_light(&after[..after.len().min(4)]) {
            result += 40;
        }
        x += 4;
    }
    result
}

fn evaluate(local: &Grid) -> i32 {
    let size = local.size;
    let columns: Vec<u8> = (0..size).flat_map(|x| local.cells.iter().skip(x).step_by(size)).copied().collect();
    let lines = local.rows().chain(columns.chunks_exact(size));
    let mut result: i32 = lines.map(|line| run_penalty(line) + finder_penalty(line)).sum();
    for (upper, lower) in local.rows().zip(local.rows().skip(1)) {
        let squares = upper.array_windows().zip(lower.array_windows());
        result += 3 * squares.filter(|(pair @ [a, b], other)| pair == other && a == b).count() as i32;
    }
    let dark_mods = local.cells.iter().filter(|&&cell| cell != 0).count();
    let percentage = (100.0 * dark_mods as f64) / (size * size) as f64;
    let k = ((percentage - 50.0).abs() / 5.0) as i32;
    result + 10 * k
}

fn add_format_info(grid: &mut Grid, ecc_level: EccLevel, pattern: usize) {
    let size = grid.size;
    let seq = QR_ANNEX_C[ecc_level.format_bits() | pattern];
    let bit = |n: usize| u8::from(seq >> n & 1 != 0);
    for i in 0..6 {
        *grid.at(i, 8) |= bit(i);
        *grid.at(8, 5 - i) |= bit(i + 9);
    }
    for i in 0..8 {
        *grid.at(8, size - i - 1) |= bit(i);
    }
    for i in 0..7 {
        *grid.at(size - 7 + i, 8) |= bit(i + 8);
    }
    *grid.at(7, 8) |= bit(6);
    *grid.at(8, 8) |= bit(7);
    *grid.at(8, 7) |= bit(8);
}

fn mask_patterns(y: usize, x: usize) -> u8 {
    let (sum, product) = (y + x, y * x);
    let conditions = [
        sum.is_multiple_of(2),
        y.is_multiple_of(2),
        x.is_multiple_of(3),
        sum.is_multiple_of(3),
        (y / 2 + x / 3).is_multiple_of(2),
        product.is_multiple_of(6),
        (product % 2 + product % 3).is_multiple_of(2),
        (sum % 2 + product % 3).is_multiple_of(2),
    ];
    conditions.into_iter().rev().fold(0, |mask, set| mask << 1 | u8::from(set))
}

fn apply_bitmask(grid: &mut Grid, ecc_level: EccLevel) -> usize {
    let mask = grid.mask_patterns();
    let penalty = |&pattern: &usize| {
        let mut local = Grid { size: grid.size, cells: grid.cells.iter().map(|cell| cell & 0x0f).collect() };
        local.apply_mask(&mask, pattern);
        add_format_info(&mut local, ecc_level, pattern);
        evaluate(&local)
    };
    let best_pattern = (0..8).min_by_key(penalty).unwrap_or(0);
    grid.apply_mask(&mask, best_pattern);
    best_pattern
}

fn add_version_info(grid: &mut Grid, version: usize) {
    let version_data = QR_ANNEX_D[version - 7];
    let start = grid.size - 11;
    for i in 0..6 {
        for j in 0..3 {
            let bit = u8::from(version_data >> (i * 3 + j) & 1 != 0);
            *grid.at(start + j, i) |= bit;
            *grid.at(i, start + j) |= bit;
        }
    }
}

fn calc_binlen(version: Version, ddata: &[u32], eci: u32) -> (Vec<Mode>, usize) {
    let modes = define_mode(ddata, version);
    let eci_length = if eci != 0 { 4 + eci_bits(eci) } else { 0 };
    let blocks = mode_blocks(&modes, ddata).map(|(mode, block)| {
        let length = block.len();
        let data = match mode {
            Mode::Kanji => length * 13,
            Mode::Byte => block.iter().map(|&glyph| if is_double_byte(glyph) { 16 } else { 8 }).sum(),
            Mode::Alpha => (length / 2) * 11 + (length % 2) * 6,
            Mode::Numeric => (length / 3) * 10 + if length.is_multiple_of(3) { 0 } else { (length % 3) * 3 + 1 },
        };
        version.mode_bits() + version.cci_bits()[mode as usize] + data
    });
    let binlen = eci_length + blocks.sum::<usize>();
    (modes, binlen)
}

fn prep_data(source: &[u8], eci: i32) -> Result<Vec<u32>, ZintError> {
    if is_eci_convertible(eci) {
        if let Ok(converted) = utf8_to_eci(eci, source) {
            return Ok(converted.into_iter().map(u32::from).collect());
        }
        if eci != 0 {
            return Err(error(575, format!("Invalid character in input for ECI '{eci}'")));
        }
        return sjis_utf8(source);
    }
    Ok(source.iter().map(|&b| u32::from(b)).collect())
}

pub fn qrcode(symbol: &mut Symbol, source: &[u8]) -> Result<(), ZintError> {
    let ddata = prep_data(source, symbol.eci)?;
    let eci = symbol.eci.unsigned_abs();
    let mut estimate = calc_binlen(Version::Qr(MAX_VERSION), &ddata, eci);
    let requested = EccLevel::requested(symbol.option_1);
    let mut ecc_level = requested.unwrap_or(EccLevel::L);
    let max_cw = ecc_level.data_codewords(MAX_VERSION);
    if estimate.1 > 8 * max_cw {
        let needed = format!("requires {} codewords (maximum {max_cw})", estimate.1.div_ceil(8));
        return Err(if ecc_level == EccLevel::L {
            error(567, format!("Input too long, {needed}"))
        } else {
            error(561, format!("Input too long for ECC level {}, {needed}", ecc_level.name()))
        });
    }
    let mut version = (1..=MAX_VERSION).find(|&version| ecc_level.data_bits(version) >= estimate.1).unwrap_or(MAX_VERSION);
    if version != MAX_VERSION {
        let at_version = calc_binlen(Version::Qr(version), &ddata, eci);
        if at_version.1 <= estimate.1 {
            estimate = at_version;
        }
    }
    while version > 1 {
        let smaller = calc_binlen(Version::Qr(version - 1), &ddata, eci);
        if ecc_level.data_bits(version - 1) < smaller.1 {
            break;
        }
        estimate = smaller;
        version -= 1;
    }
    let (modes, est_binlen) = estimate;
    if requested.is_none() {
        let stronger = [EccLevel::H, EccLevel::Q, EccLevel::M].into_iter().find(|level| est_binlen <= level.data_bits(version));
        ecc_level = stronger.unwrap_or(ecc_level);
    }
    let datastream = binary_stream(Version::Qr(version), ecc_level.data_codewords(version), &modes, &ddata, eci);
    let fullstream = add_ecc(&datastream, version, ecc_level.blocks(version));
    let mut grid = setup_grid(usize::from(QR_SIZES[version - 1]), version);
    populate_grid(&mut grid, 0, 6, fullstream.iter().flat_map(|byte| (0..8).rev().map(move |i| byte >> i & 1 != 0)));
    if version >= 7 {
        add_version_info(&mut grid, version);
    }
    let bitmask = apply_bitmask(&mut grid, ecc_level);
    symbol.option_1 = ecc_level as i32 + 1;
    add_format_info(&mut grid, ecc_level, bitmask);
    grid.write_symbol(symbol);
    Ok(())
}

fn microqr_end(mut bits: Vec<bool>, ecc_level: EccLevel, version: usize) -> Vec<bool> {
    let capacity = ecc_level.microqr_data(version);
    let terminator = 3 + version * 2;
    let ends_in_nibble = version.is_multiple_of(2);
    bits.resize((bits.len() + terminator).min(capacity.bits), false);
    if ends_in_nibble && capacity.bits - bits.len() <= 4 {
        bits.resize(capacity.bits, false);
    }
    if bits.len() < capacity.bits {
        bits.resize(bits.len().next_multiple_of(8), false);
        let whole_bytes = (capacity.bits - if ends_in_nibble { 4 } else { 0 }).saturating_sub(bits.len()) / 8;
        for pad in [0xEC, 0x11].into_iter().cycle().take(whole_bytes) {
            bin_append(&mut bits, pad, 8);
        }
        bits.resize(capacity.bits, false);
    }
    let data_blocks: Vec<u8> = pack_bits(&bits).take(capacity.data_codewords).collect();
    for ecc in Rs::new(0x11d, capacity.ecc_codewords, 0).encode(&data_blocks) {
        bin_append(&mut bits, u32::from(ecc), 8);
    }
    bits
}

fn microqr_setup_grid(size: usize) -> Grid {
    let mut grid = Grid::new(size);
    grid.timing(0);
    grid.stamp(0, 0, FINDER);
    grid.fill(7..8, 0..8, 0x10);
    grid.fill(0..8, 7..8, 0x10);
    grid.mark(8..9, 0..9, 0x20);
    grid.mark(0..8, 8..9, 0x20);
    grid
}

fn microqr_evaluate(grid: &Grid, mask: &[u8], pattern: usize) -> i32 {
    let size = grid.size;
    let is_dark = |i: usize| (grid.cells[i] ^ (mask[i] >> pattern)) & 1 != 0;
    let sum1 = (1..size).filter(|&i| is_dark(i * size + size - 1)).count() as i32;
    let sum2 = (1..size).filter(|&i| is_dark((size - 1) * size + i)).count() as i32;
    sum1.min(sum2) * 16 + sum1.max(sum2)
}

fn microqr_apply_bitmask(grid: &mut Grid) -> usize {
    const QR_PATTERNS: [usize; 4] = [1, 4, 6, 7];
    let mask = grid.mask_patterns();
    let (best, pattern) = QR_PATTERNS
        .into_iter()
        .enumerate()
        .rev()
        .max_by_key(|&(_, pattern)| microqr_evaluate(grid, &mask, pattern))
        .expect("there are four patterns");
    grid.apply_mask(&mask, pattern);
    best
}

pub fn microqr(symbol: &mut Symbol, source: &[u8]) -> Result<(), ZintError> {
    let length = source.len();
    if length > 35 {
        return Err(error(562, format!("Input length {length} too long (maximum 35)")));
    }
    let requested = EccLevel::requested(symbol.option_1);
    let mut ecc_level = requested.unwrap_or(EccLevel::L);
    if ecc_level == EccLevel::H {
        return Err(error(566, "Error correction level H not available"));
    }
    let ddata: Vec<u32> = match utf8_to_eci(3, source) {
        Ok(converted) => converted.into_iter().map(u32::from).collect(),
        Err(()) => sjis_utf8(source)?,
    };
    let smallest_for_data = if ddata.iter().all(|&glyph| is_digit(glyph)) {
        0
    } else if ddata.iter().all(|&glyph| is_alpha(glyph)) {
        1
    } else {
        2
    };
    let smallest_for_ecc = match ecc_level {
        EccLevel::L => 0,
        EccLevel::M => 1,
        EccLevel::Q | EccLevel::H => 3,
    };
    let binary_count = |version: usize| calc_binlen(Version::Micro(version), &ddata, 0).1;
    let largest = ecc_level.microqr_data(3);
    if binary_count(3) > largest.bits {
        return Err(error(
            565,
            format!(
                "Input too long for Version M4-{}, requires {} codewords (maximum {})",
                ecc_level.name(),
                binary_count(3).div_ceil(8),
                largest.data_codewords
            ),
        ));
    }
    let version = (smallest_for_data.max(smallest_for_ecc)..3).find(|&version| binary_count(version) <= ecc_level.microqr_data(version).bits).unwrap_or(3);
    if version != 0 && requested.is_none() {
        let count = binary_count(version);
        let stronger = [EccLevel::Q, EccLevel::M].into_iter().find(|level| count <= level.microqr_data(version).bits);
        ecc_level = stronger.unwrap_or(ecc_level);
    }
    let modes = define_mode(&ddata, Version::Micro(version));
    let full_stream = microqr_end(binary(Version::Micro(version), &modes, &ddata, 0), ecc_level, version);
    let mut grid = microqr_setup_grid(usize::from(MICROQR_SIZES[version].unsigned_abs()));
    populate_grid(&mut grid, 1, 0, full_stream);
    let bitmask = microqr_apply_bitmask(&mut grid);
    let format = if version != 0 { (version - 1) * 2 + ecc_level as usize + 1 } else { 0 };
    let format_full = QR_ANNEX_C1[(format << 2) + bitmask];
    let bit = |n: usize| u8::from(format_full >> n & 1 != 0);
    for i in 1..=8 {
        *grid.at(8, i) |= bit(15 - i);
    }
    for i in 1..=7 {
        *grid.at(i, 8) |= bit(i - 1);
    }
    grid.write_symbol(symbol);
    Ok(())
}
