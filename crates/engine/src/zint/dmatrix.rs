// Port of zint 2.15.0.9 backend/dmatrix.c (Data Matrix ECC 200 with the default minimal encodation of dm_minimalenc; the FAST_MODE
// look-ahead encodation dm_isoenc, Structured Append, GS1, and Reader Initialisation are not reached from PCB_BARCODE).

use super::common::Symbol;
use super::dmatrix_tables::*;
use super::reedsol::Rs;
use super::{error, ZintError};

const DMSIZESCOUNT: usize = 48;
const DMINTSYMBOL144: usize = 47;
const MAX_CODEWORDS: usize = 1558;
const UNLATCH: u8 = 254;
const EDIFACT_UNLATCH: u8 = 31;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Ascii,
    C40,
    Text,
    X12,
    Edifact,
    Base256,
}

const DM_NUM_MODES: usize = 6;

impl Mode {
    fn returns_through_ascii(self) -> bool {
        !matches!(self, Mode::Ascii | Mode::Base256)
    }
}

struct Placement {
    array: Vec<usize>,
    nr: i32,
    nc: i32,
    next: usize,
}

impl Placement {
    const DARK: usize = 1;

    fn cell(&mut self, r: i32, c: i32) -> &mut usize {
        &mut self.array[(r * self.nc + c) as usize]
    }

    fn bit(&mut self, mut r: i32, mut c: i32, b: usize) {
        if r < 0 {
            r += self.nr;
            c += 4 - ((self.nr + 4) % 8);
        }
        if c < 0 {
            c += self.nc;
            r += 4 - ((self.nc + 4) % 8);
        }
        if r >= self.nr {
            r -= self.nr;
        }
        *self.cell(r, c) = (self.next << 3) + b;
    }

    fn codeword(&mut self, bits: [(i32, i32); 8]) {
        for ((r, c), b) in bits.into_iter().zip((0..8).rev()) {
            self.bit(r, c, b);
        }
        self.next += 1;
    }

    fn block(&mut self, r: i32, c: i32) {
        if (0..self.nr).contains(&r) && (0..self.nc).contains(&c) && *self.cell(r, c) == 0 {
            self.codeword([(r - 2, c - 2), (r - 2, c - 1), (r - 1, c - 2), (r - 1, c - 1), (r - 1, c), (r, c - 2), (r, c - 1), (r, c)]);
        }
    }

    fn corners(&mut self, r: i32, c: i32) {
        let (nr, nc) = (self.nr, self.nc);
        if r == nr && c == 0 {
            self.codeword([(nr - 1, 0), (nr - 1, 1), (nr - 1, 2), (0, nc - 2), (0, nc - 1), (1, nc - 1), (2, nc - 1), (3, nc - 1)]);
        }
        if r == nr - 2 && c == 0 && nc % 4 != 0 {
            self.codeword([(nr - 3, 0), (nr - 2, 0), (nr - 1, 0), (0, nc - 4), (0, nc - 3), (0, nc - 2), (0, nc - 1), (1, nc - 1)]);
        }
        if r == nr - 2 && c == 0 && nc % 8 == 4 {
            self.codeword([(nr - 3, 0), (nr - 2, 0), (nr - 1, 0), (0, nc - 2), (0, nc - 1), (1, nc - 1), (2, nc - 1), (3, nc - 1)]);
        }
        if r == nr + 4 && c == 2 && nc % 8 == 0 {
            self.codeword([(nr - 1, 0), (nr - 1, nc - 1), (0, nc - 3), (0, nc - 2), (0, nc - 1), (1, nc - 3), (1, nc - 2), (1, nc - 1)]);
        }
    }
}

fn placement(nr: i32, nc: i32) -> Vec<usize> {
    let mut places = Placement { array: vec![0; (nr * nc) as usize], nr, nc, next: 1 };
    let (mut r, mut c) = (4, 0);
    loop {
        places.corners(r, c);
        loop {
            places.block(r, c);
            r -= 2;
            c += 2;
            if r < 0 || c >= nc {
                break;
            }
        }
        r += 1;
        c += 3;
        loop {
            places.block(r, c);
            r += 2;
            c -= 2;
            if r >= nr || c < 0 {
                break;
            }
        }
        r += 3;
        c += 1;
        if r >= nr && c >= nc {
            break;
        }
    }
    if *places.cell(nr - 1, nc - 1) == 0 {
        *places.cell(nr - 1, nc - 1) = Placement::DARK;
        *places.cell(nr - 2, nc - 2) = Placement::DARK;
    }
    places.array
}

fn append_ecc(binary: &mut Vec<u8>, datablock: usize, rsblock: usize, skew: bool) {
    let bytes = binary.len();
    let blocks = (bytes + 2) / datablock;
    let rs = Rs::new(0x12d, rsblock, 1);
    binary.resize(bytes + rsblock * blocks, 0);
    let (data, ecc) = binary.split_at_mut(bytes);
    for b in 0..blocks {
        let block: Vec<u8> = data.iter().copied().skip(b).step_by(blocks).collect();
        let column = if skew { (b + 2) % blocks } else { b };
        for (target, codeword) in ecc.iter_mut().skip(column).step_by(blocks).zip(rs.encode(&block)) {
            *target = codeword;
        }
    }
}

fn is_c40(input: u8) -> bool {
    matches!(input, b'0'..=b'9' | b' ' | b'A'..=b'Z')
}

fn is_text(input: u8) -> bool {
    matches!(input, b'0'..=b'9' | b' ' | b'a'..=b'z')
}

fn is_c40text(current_mode: Mode, input: u8) -> bool {
    if current_mode == Mode::C40 { is_c40(input) } else { is_text(input) }
}

fn is_x12(input: u8) -> bool {
    is_c40(input) || matches!(input, b'\r' | b'*' | b'>')
}

fn is_edifact(input: u8) -> bool {
    (b' '..=b'^').contains(&input)
}

fn get_symbolsize(minimum: usize) -> usize {
    if minimum > 1304 {
        return if minimum <= MAX_CODEWORDS { DMSIZESCOUNT - 1 } else { 0 };
    }
    let first = if minimum >= 62 { 23 } else { 0 };
    let mut sizes = DM_MATRIXBYTES.into_iter().zip(DM_ISDMRE).enumerate().skip(first).skip_while(|(_, (bytes, _))| minimum > usize::from(*bytes));
    sizes.find(|(_, (_, is_dmre))| *is_dmre == 0).map_or(0, |(i, _)| i)
}

fn codewords_remaining(tp: usize, process_p: usize) -> i32 {
    i32::from(DM_MATRIXBYTES[get_symbolsize(tp + process_p)]) - tp as i32
}

fn shift_and_value(current_mode: Mode, input: u8) -> (u16, u16) {
    let (shift, value) = if current_mode == Mode::C40 { (&DM_C40_SHIFT, &DM_C40_VALUE) } else { (&DM_TEXT_SHIFT, &DM_TEXT_VALUE) };
    let index = usize::from(input & 0x7F);
    (u16::from(shift[index].unsigned_abs()), u16::from(value[index].unsigned_abs()))
}

fn c40text_cnt(current_mode: Mode, input: u8) -> i32 {
    let (shift, _) = shift_and_value(current_mode, input);
    1 + if input.is_ascii() { 0 } else { 2 } + i32::from(shift != 0)
}

#[derive(Clone, Copy)]
struct Edge {
    mode: Mode,
    end_mode: Mode,
    len: usize,
    size: i32,
    bytes: usize,
    previous: Option<(usize, usize)>,
}

fn last_ascii(rest: &[u8]) -> i32 {
    match rest {
        [a] => i32::from(a.is_ascii()),
        [a, b] if a.is_ascii_digit() && b.is_ascii_digit() => 1,
        [a, b] if a.is_ascii() && b.is_ascii() => 2,
        [a, b, c] if a.is_ascii_digit() && b.is_ascii_digit() && c.is_ascii() => 2,
        [a, b, c] if a.is_ascii() && b.is_ascii_digit() && c.is_ascii_digit() => 2,
        [_, _, _, _] if rest.iter().all(u8::is_ascii_digit) => 2,
        _ => 0,
    }
}

fn number_of_c40_words(rest: &[u8], mode: Mode) -> Option<(i32, usize)> {
    let mut thirds_count = 0;
    for (i, &ci) in rest.iter().enumerate() {
        thirds_count += match (is_c40text(mode, ci & 0x7F), ci.is_ascii()) {
            (true, true) => 1,
            (false, true) => 2,
            (true, false) => 3,
            (false, false) => 4,
        };
        let remainder = thirds_count % 3;
        if remainder == 0 || (remainder == 2 && i + 1 == rest.len()) {
            return Some((((thirds_count + 2) / 3) * 2, i + 1));
        }
    }
    None
}

struct Encodation<'a> {
    source: &'a [u8],
    edges: Vec<[Option<Edge>; DM_NUM_MODES]>,
}

impl Encodation<'_> {
    fn edge(&self, (vertex, mode): (usize, usize)) -> Option<Edge> {
        self.edges[vertex][mode]
    }

    fn new_edge(&self, mode: Mode, from: usize, len: usize, previous: Option<(usize, usize)>, cwds: i32) -> Edge {
        let source = self.source;
        let before = previous.and_then(|index| self.edge(index));
        let (previous_mode, mut size) = before.map_or((Mode::Ascii, 0), |edge| (edge.end_mode, edge.size));
        let mut bytes = 0;
        let mut end_mode = mode;
        let latch = if previous_mode == mode { 0 } else { 1 + i32::from(previous_mode.returns_through_ascii()) };
        let rest = source.get(from + len..).unwrap_or_default();
        let near_end = rest.len() <= 2;
        match mode {
            Mode::Ascii => {
                size += 1 + i32::from(!source[from].is_ascii()) + i32::from(previous_mode.returns_through_ascii());
            }
            Mode::Base256 => {
                size += 1 + latch;
                match before.filter(|_| previous_mode == Mode::Base256) {
                    Some(edge) => {
                        bytes = 1 + edge.bytes;
                        size += i32::from(bytes == 250);
                    }
                    None => {
                        bytes = 1;
                        size += 1;
                    }
                }
            }
            Mode::C40 | Mode::Text => {
                size += cwds + latch;
                if near_end && codewords_remaining((size + last_ascii(rest)) as usize, 0) > 0 {
                    size += 1;
                }
            }
            Mode::X12 => {
                size += 2 + latch;
                let last = last_ascii(rest);
                if near_end && (last == 2 || codewords_remaining((size + last) as usize, 0) > 0) {
                    size += 1;
                }
            }
            Mode::Edifact => {
                size += 3 + latch;
                let last = last_ascii(rest);
                if len < 4 || (last != 0 && codewords_remaining((size + last) as usize, 0) <= 2 - last) {
                    end_mode = Mode::Ascii;
                }
            }
        }
        Edge { mode, end_mode, len, size, bytes, previous }
    }

    fn add_edge(&mut self, mode: Mode, from: usize, len: usize, previous: Option<(usize, usize)>, cwds: i32) {
        let edge = self.new_edge(mode, from, len, previous, cwds);
        let slot = &mut self.edges[from + len][edge.end_mode as usize];
        if slot.is_none_or(|current| current.size > edge.size) {
            *slot = Some(edge);
        }
    }

    fn add_edges(&mut self, from: usize, previous: Option<(usize, usize)>) {
        let rest = &self.source[from..];
        let before = previous.and_then(|index| self.edge(index));
        if before.is_none_or(|edge| edge.end_mode != Mode::Edifact) {
            if matches!(rest, [a, b, ..] if a.is_ascii_digit() && b.is_ascii_digit()) {
                self.add_edge(Mode::Ascii, from, 2, previous, 0);
                if before.is_some_and(|edge| edge.mode == Mode::Ascii) {
                    return;
                }
            } else {
                self.add_edge(Mode::Ascii, from, 1, previous, 0);
            }
            for mode in [Mode::C40, Mode::Text] {
                if let Some((cwds, len)) = number_of_c40_words(rest, mode) {
                    self.add_edge(mode, from, len, previous, cwds);
                }
            }
            if rest.first_chunk::<3>().is_some_and(|three| three.iter().all(|&c| is_x12(c))) {
                self.add_edge(Mode::X12, from, 3, previous, 0);
            }
            self.add_edge(Mode::Base256, from, 1, previous, 0);
        }
        let edifact = rest.iter().take(4).take_while(|&&c| is_edifact(c)).count();
        for len in 2..=edifact {
            self.add_edge(Mode::Edifact, from, len, previous, 0);
        }
    }
}

fn define_mode(source: &[u8]) -> Vec<Mode> {
    let length = source.len();
    let mut encodation = Encodation { source, edges: vec![[None; DM_NUM_MODES]; length + 1] };
    encodation.add_edges(0, None);
    for i in 1..length {
        for j in 0..DM_NUM_MODES {
            if encodation.edge((i, j)).is_some() {
                encodation.add_edges(i, Some((i, j)));
            }
        }
    }
    let last = encodation.edges[length].into_iter().flatten().min_by_key(|edge| edge.size);
    let path = std::iter::successors(last, |edge| edge.previous.and_then(|index| encodation.edge(index)));
    let mut modes: Vec<Mode> = path.flat_map(|edge| std::iter::repeat_n(edge.mode, edge.len)).collect();
    modes.reverse();
    modes
}

#[derive(Default)]
struct Codewords {
    target: Vec<u8>,
    process: Vec<u16>,
    b256_start: usize,
}

impl Codewords {
    fn push_c40_triplets(&mut self) {
        let (triplets, rest) = self.process.as_chunks();
        self.target.extend(triplets.iter().flat_map(|&[a, b, c]| (1600 * a + 40 * b + c + 1).to_be_bytes()));
        let used = self.process.len() - rest.len();
        self.process.drain(..used);
    }

    fn push_edifact(&mut self, empty: bool) {
        let complete = self.process.len() / 4 * 4;
        let end = if empty { self.process.len() } else { complete };
        for values in self.process[..end].chunks(4) {
            let word = values.iter().zip([18, 12, 6, 0]).fold(0, |word, (&value, shift)| word | u32::from(value) << shift);
            let [_, bytes @ ..] = word.to_be_bytes();
            self.target.extend(bytes.iter().take(values.len()));
        }
        self.process.drain(..end);
    }

    fn update_b256_field_length(&mut self) {
        let b256_count = self.target.len() - (self.b256_start + 1);
        if b256_count <= 249 {
            self.target[self.b256_start] = b256_count as u8;
        } else {
            self.target.insert(self.b256_start + 1, (b256_count % 250) as u8);
            self.target[self.b256_start] = (249 + b256_count / 250) as u8;
        }
    }

    fn randomize_b256(&mut self) {
        for (i, byte) in self.target.iter_mut().enumerate().skip(self.b256_start) {
            let prn = (149 * (i + 1)) % 255 + 1;
            *byte = byte.wrapping_add(prn as u8);
        }
    }

    fn latch(&mut self, next_mode: Mode) {
        match next_mode {
            Mode::Ascii => {}
            Mode::C40 => self.target.push(230),
            Mode::Text => self.target.push(239),
            Mode::X12 => self.target.push(238),
            Mode::Edifact => self.target.push(240),
            Mode::Base256 => {
                self.target.push(231);
                self.b256_start = self.target.len();
                self.target.push(0);
            }
        }
    }

    fn leave(&mut self, mode: Mode, rest: &[u8]) {
        match mode {
            Mode::Ascii => {}
            Mode::C40 | Mode::Text | Mode::X12 => {
                self.process.clear();
                self.target.push(UNLATCH);
            }
            Mode::Edifact => {
                let last = last_ascii(rest);
                if last == 0 || codewords_remaining(self.target.len() + last as usize, self.process.len()) > 2 - last {
                    self.process.push(u16::from(EDIFACT_UNLATCH));
                }
                self.push_edifact(true);
            }
            Mode::Base256 => {
                self.update_b256_field_length();
                self.randomize_b256();
            }
        }
    }

    fn push_ascii(&mut self, source: &[u8]) -> usize {
        match *source {
            [a, b, ..] if a.is_ascii_digit() && b.is_ascii_digit() => {
                self.target.push(10 * (a - b'0') + (b - b'0') + 130);
                2
            }
            [c, ..] => {
                if !c.is_ascii() {
                    self.target.push(235);
                }
                self.target.push((c & 0x7F) + 1);
                1
            }
            [] => 0,
        }
    }

    fn push_all_ascii(&mut self, mut source: &[u8]) {
        while !source.is_empty() {
            let used = self.push_ascii(source);
            source = &source[used..];
        }
    }

    fn push_plain(&mut self, source: &[u8]) {
        self.target.extend(source.iter().map(|c| c + 1));
    }

    fn encode_next(&mut self, mode: Mode, rest: &[u8]) -> usize {
        let c = rest[0];
        match mode {
            Mode::Ascii => return self.push_ascii(rest),
            Mode::C40 | Mode::Text => {
                if !c.is_ascii() {
                    self.process.extend([1, 30]);
                }
                let (shift_set, value) = shift_and_value(mode, c);
                self.process.extend(shift_set.checked_sub(1));
                self.process.push(value);
                self.push_c40_triplets();
            }
            Mode::X12 => {
                self.process.push(match c {
                    b'\r' => 0,
                    b'*' => 1,
                    b'>' => 2,
                    b' ' => 3,
                    b'0'..=b'9' => u16::from(c - b'0') + 4,
                    _ => u16::from(c - b'A') + 14,
                });
                self.push_c40_triplets();
            }
            Mode::Edifact => {
                self.process.push(u16::from(c & 0x3F));
                self.push_edifact(false);
            }
            Mode::Base256 => self.target.push(c),
        }
        1
    }

    fn minimalenc(&mut self, source: &[u8]) -> Result<Mode, ZintError> {
        let modes = if source.is_empty() { Vec::new() } else { define_mode(source) };
        let mut current_mode = Mode::Ascii;
        let mut sp = 0;
        while let Some(&mode) = modes.get(sp) {
            let rest = &source[sp..];
            if mode != current_mode {
                self.leave(current_mode, rest);
                self.latch(mode);
            }
            current_mode = mode;
            sp += self.encode_next(mode, rest);
            if self.target.len() > MAX_CODEWORDS {
                return Err(error(729, "Input too long, requires too many codewords (maximum 1558)"));
            }
        }
        Ok(current_mode)
    }

    fn push_eci(&mut self, eci: i32) {
        if eci <= 0 {
            return;
        }
        self.target.push(241);
        if eci <= 126 {
            self.target.push((eci + 1) as u8);
        } else if eci <= 16382 {
            self.target.extend([(eci - 127) / 254 + 128, (eci - 127) % 254 + 1].map(|value| value as u8));
        } else {
            let eci = eci - 16383;
            self.target.extend([eci / 64516 + 192, (eci / 254) % 254 + 1, eci % 254 + 1].map(|value| value as u8));
        }
    }

    fn encode(&mut self, source: &[u8], eci: i32) -> Result<(), ZintError> {
        self.push_eci(eci);
        let current_mode = self.minimalenc(source)?;
        let symbols_left = codewords_remaining(self.target.len(), self.process.len());
        let process_p = self.process.len();
        let tail = |count: usize| &source[source.len().saturating_sub(count)..];
        match current_mode {
            Mode::Ascii => {}
            Mode::C40 | Mode::Text => match (process_p, tail(1)) {
                (0, _) => {
                    if symbols_left > 0 {
                        self.target.push(UNLATCH);
                    }
                }
                (2, _) if symbols_left == 2 => {
                    self.process.push(0);
                    self.push_c40_triplets();
                }
                (1, &[last]) if symbols_left <= 2 && is_c40text(current_mode, last) => {
                    if symbols_left > 1 {
                        self.target.push(UNLATCH);
                    }
                    self.target.push(last + 1);
                }
                _ => self.reencode_as_ascii(source, current_mode),
            },
            Mode::X12 => {
                if symbols_left > 0 && (symbols_left, process_p) != (1, 1) {
                    self.target.push(UNLATCH);
                }
                self.push_plain(tail(process_p));
            }
            Mode::Edifact => {
                if symbols_left <= 2 && process_p as i32 <= symbols_left {
                    self.push_plain(tail(process_p));
                } else {
                    self.process.push(u16::from(EDIFACT_UNLATCH));
                    self.push_edifact(true);
                }
            }
            Mode::Base256 => {
                if symbols_left > 0 {
                    self.update_b256_field_length();
                }
                self.randomize_b256();
            }
        }
        Ok(())
    }

    fn reencode_as_ascii(&mut self, source: &[u8], current_mode: Mode) {
        let mut process_p = self.process.len() as i32;
        let mut total_cnt = 0;
        let mut sp = source.len();
        while sp > 0 && process_p % 3 != 0 {
            sp -= 1;
            let cnt = c40text_cnt(current_mode, source[sp]);
            total_cnt += cnt;
            process_p -= cnt;
        }
        self.target.truncate(self.target.len() - (total_cnt / 3) as usize * 2);
        self.target.push(UNLATCH);
        self.push_all_ascii(&source[sp..]);
    }
}

fn encode_segs(source: &[u8], eci: i32) -> Result<Vec<u8>, ZintError> {
    if source.len() > 3116 {
        return Err(error(719, format!("Input length {} too long (maximum 3116)", source.len())));
    }
    let mut codewords = Codewords::default();
    let data = match source {
        [b'[', b')', b'>', 0x1e, b'0', format @ (b'5' | b'6'), 0x1d, data @ .., 0x1e, 0x04] => {
            codewords.target.push(if *format == b'5' { 236 } else { 237 });
            data
        }
        _ => source,
    };
    codewords.encode(data, eci)?;
    Ok(codewords.target)
}

fn pad(binary: &mut Vec<u8>, bytes: usize) {
    if binary.len() < bytes {
        binary.push(129);
    }
    for tp in binary.len()..bytes {
        let value = 129 + (149 * (tp + 1)) % 253 + 1;
        binary.push(if value <= 254 { value } else { value - 254 } as u8);
    }
}

pub fn datamatrix(symbol: &mut Symbol, source: &[u8]) -> Result<(), ZintError> {
    let mut binary = encode_segs(source, symbol.eci)?;
    let binlen = binary.len();
    let symbolsize = get_symbolsize(binlen);
    let bytes = usize::from(DM_MATRIXBYTES[symbolsize]);
    if binlen > bytes {
        return Err(error(523, format!("Input too long, requires {binlen} codewords (maximum 1558)")));
    }
    let [h, w, fh, fw, datablock, rsblock] =
        [&DM_MATRIXH, &DM_MATRIXW, &DM_MATRIXFH, &DM_MATRIXFW, &DM_MATRIXDATABLOCK, &DM_MATRIXRSBLOCK].map(|table| usize::from(table[symbolsize]));
    pad(&mut binary, bytes);
    append_ecc(&mut binary, datablock, rsblock, symbolsize == DMINTSYMBOL144);

    let nc = w - 2 * (w / fw);
    let nr = h - 2 * (h / fh);
    for y in (0..h).step_by(fh) {
        (0..w).for_each(|x| symbol.set_module(h - y - 1, x));
        (0..w).step_by(2).for_each(|x| symbol.set_module(y, x));
    }
    for x in (0..w).step_by(fw) {
        (0..h).for_each(|y| symbol.set_module(y, x));
        (0..h).step_by(2).for_each(|y| symbol.set_module(h - y - 1, x + fw - 1));
    }
    for (y, row) in placement(nr as i32, nc as i32).chunks_exact(nc).rev().enumerate() {
        for (x, &place) in row.iter().enumerate() {
            let is_dark = match place >> 3 {
                0 => place == Placement::DARK,
                codeword => binary[codeword - 1] >> (place & 7) & 1 != 0,
            };
            if is_dark {
                symbol.set_module(h - (1 + y + 2 * (y / (fh - 2))) - 1, 1 + x + 2 * (x / (fw - 2)));
            }
        }
    }
    (0..h).for_each(|y| symbol.set_row_height(y, 1.0));
    symbol.height = h as f32;
    symbol.rows = h;
    symbol.width = w;
    Ok(())
}
