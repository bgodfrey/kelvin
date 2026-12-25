// Port of zint 2.15.0.9 backend/qr.c (QR Code and Micro QR Code for one segment, without Structured Append and GS1; rMQR and UPNQR are
// not reached from PCB_BARCODE). The mode costing adapts Project Nayuki's QR Code generator (MIT).

use super::common::{is_digit, Symbol};
use super::eci::{is_eci_convertible, sjis_utf8, utf8_to_eci};
use super::qr_tables::*;
use super::reedsol::Rs;
use super::{error, ZintError};

const QR_LEVEL_L: usize = 0;
const QR_LEVEL_M: usize = 1;
const QR_LEVEL_Q: usize = 2;
const QR_LEVEL_H: usize = 3;
const QR_ECC_LEVEL_NAMES: [char; 4] = ['L', 'M', 'Q', 'H'];
const MICROQR_VERSION: i32 = 73;
const QR_MULT: u32 = 6;
const QR_MICROQR_MAX: u32 = 774;
const MODE_TYPES: [u8; 4] = [b'N', b'A', b'B', b'K'];
const QR_N: usize = 0;
const QR_A: usize = 1;
const QR_B: usize = 2;
const QR_K: usize = 3;

fn is_alpha(glyph: u32) -> bool {
    glyph < 0x80 && matches!(glyph as u8, b'0'..=b'9' | b'A'..=b'Z' | b' ' | b'$' | b'%' | b'*' | b'+' | b'-' | b'.' | b'/' | b':')
}

fn bin_append(bits: &mut Vec<bool>, arg: i32, length: usize) {
    for i in 0..length {
        bits.push((arg >> (length - 1 - i)) & 1 != 0);
    }
}

fn in_numeric(ddata: &[u32], in_posn: usize, end: &mut usize, cost: &mut u32) -> bool {
    if in_posn < *end {
        return true;
    }
    let mut i = in_posn;
    while i < ddata.len() && i < in_posn + 3 && is_digit(ddata[i]) {
        i += 1;
    }
    let digit_cnt = i - in_posn;
    if digit_cnt == 0 {
        *end = 0;
        return false;
    }
    *end = i;
    *cost = match digit_cnt {
        1 => 24,
        2 => 21,
        _ => 20,
    };
    true
}

fn in_alpha(ddata: &[u32], in_posn: usize, end: &mut usize, cost: &mut u32) -> bool {
    let last = in_posn + 1 == ddata.len();
    if in_posn < *end {
        *cost = if !last { 33 } else { 36 };
        return true;
    }
    if !is_alpha(ddata[in_posn]) {
        *end = 0;
        return false;
    }
    let two_alphas = !last && is_alpha(ddata[in_posn + 1]);
    *end = if two_alphas { in_posn + 2 } else { in_posn + 1 };
    *cost = if two_alphas { 33 } else { 36 };
    true
}

fn head_costs(version: i32) -> [u32; 4] {
    const HEAD: [[u32; 4]; 7] = [
        [(10 + 4) * QR_MULT, (9 + 4) * QR_MULT, (8 + 4) * QR_MULT, (8 + 4) * QR_MULT],
        [(12 + 4) * QR_MULT, (11 + 4) * QR_MULT, (16 + 4) * QR_MULT, (10 + 4) * QR_MULT],
        [(14 + 4) * QR_MULT, (13 + 4) * QR_MULT, (16 + 4) * QR_MULT, (12 + 4) * QR_MULT],
        [3 * QR_MULT, QR_MICROQR_MAX, QR_MICROQR_MAX, QR_MICROQR_MAX],
        [(4 + 1) * QR_MULT, (3 + 1) * QR_MULT, QR_MICROQR_MAX, QR_MICROQR_MAX],
        [(5 + 2) * QR_MULT, (4 + 2) * QR_MULT, (4 + 2) * QR_MULT, (3 + 2) * QR_MULT],
        [(6 + 3) * QR_MULT, (5 + 3) * QR_MULT, (5 + 3) * QR_MULT, (4 + 3) * QR_MULT],
    ];
    if version < 10 {
        HEAD[0]
    } else if version < 27 {
        HEAD[1]
    } else if version < MICROQR_VERSION {
        HEAD[2]
    } else {
        HEAD[3 + (version - MICROQR_VERSION) as usize]
    }
}

fn define_mode(ddata: &[u32], version: i32) -> Vec<u8> {
    let length = ddata.len();
    let head = head_costs(version);
    let (mut n_end, mut n_cost, mut a_end, mut a_cost) = (0usize, 0u32, 0usize, 0u32);
    let mut char_modes = vec![[0u8; 4]; length];
    let mut prev_costs = head;
    for i in 0..length {
        let mut cur_costs = [0u32; 4];
        let m1 = version == MICROQR_VERSION;
        let m2 = version == MICROQR_VERSION + 1;
        if ddata[i] > 0xFF {
            cur_costs[QR_B] = prev_costs[QR_B] + if m1 || m2 { QR_MICROQR_MAX } else { 96 };
            char_modes[i][QR_B] = b'B';
            cur_costs[QR_K] = prev_costs[QR_K] + if m1 || m2 { QR_MICROQR_MAX } else { 78 };
            char_modes[i][QR_K] = b'K';
        } else {
            if in_numeric(ddata, i, &mut n_end, &mut n_cost) {
                cur_costs[QR_N] = prev_costs[QR_N] + n_cost;
                char_modes[i][QR_N] = b'N';
            }
            if in_alpha(ddata, i, &mut a_end, &mut a_cost) {
                cur_costs[QR_A] = prev_costs[QR_A] + if m1 { QR_MICROQR_MAX } else { a_cost };
                char_modes[i][QR_A] = b'A';
            }
            cur_costs[QR_B] = prev_costs[QR_B] + if m1 || m2 { QR_MICROQR_MAX } else { 48 };
            char_modes[i][QR_B] = b'B';
        }
        for j in 0..4 {
            for k in 0..4 {
                if j != k && char_modes[i][k] != 0 {
                    let new_cost = cur_costs[k] + head[j];
                    if char_modes[i][j] == 0 || new_cost < cur_costs[j] {
                        cur_costs[j] = new_cost;
                        char_modes[i][j] = MODE_TYPES[k];
                    }
                }
            }
        }
        prev_costs = cur_costs;
    }
    let mut min_cost = prev_costs[0];
    let mut cur_mode = MODE_TYPES[0];
    for i in 1..4 {
        if prev_costs[i] < min_cost {
            min_cost = prev_costs[i];
            cur_mode = MODE_TYPES[i];
        }
    }
    let mut mode = vec![0u8; length];
    for i in (0..length).rev() {
        let j = MODE_TYPES.iter().position(|&m| m == cur_mode).unwrap();
        cur_mode = char_modes[i][j];
        mode[i] = cur_mode;
    }
    mode
}

fn mode_index(mode: u8) -> usize {
    MODE_TYPES.iter().position(|&m| m == mode).unwrap()
}

fn mode_indicator(version: i32, mode: u8) -> i32 {
    const INDICATORS: [[i32; 4]; 4] = [[1, 2, 4, 8], [0, 0, 0, 0], [0, 1, 0, 0], [0, 1, 2, 3]];
    let index = mode_index(mode);
    if version < MICROQR_VERSION {
        return INDICATORS[0][index];
    }
    match version - MICROQR_VERSION {
        0 => 0,
        1 => INDICATORS[2][index],
        _ => INDICATORS[3][index],
    }
}

fn mode_bits(version: i32) -> usize {
    if version < MICROQR_VERSION {
        4
    } else {
        (version - MICROQR_VERSION) as usize
    }
}

fn cci_bits(version: i32, mode: u8) -> usize {
    const CCI: [[usize; 4]; 7] =
        [[10, 9, 8, 8], [12, 11, 16, 10], [14, 13, 16, 12], [3, 0, 0, 0], [4, 3, 0, 0], [5, 4, 4, 3], [6, 5, 5, 4]];
    let index = mode_index(mode);
    if version < 10 {
        CCI[0][index]
    } else if version < 27 {
        CCI[1][index]
    } else if version < MICROQR_VERSION {
        CCI[2][index]
    } else {
        CCI[3 + (version - MICROQR_VERSION) as usize][index]
    }
}

fn terminator_bits(version: i32) -> usize {
    if version < MICROQR_VERSION {
        4
    } else {
        3 + (version - MICROQR_VERSION) as usize * 2
    }
}

fn binary(bits: &mut Vec<bool>, version: i32, mode: &[u8], ddata: &[u32], eci: i32) {
    let length = ddata.len();
    if eci != 0 {
        bin_append(bits, 7, 4);
        if eci <= 127 {
            bin_append(bits, eci, 8);
        } else if eci <= 16383 {
            bin_append(bits, 0x8000 + eci, 16);
        } else {
            bin_append(bits, 0xC00000 + eci, 24);
        }
    }
    let modebits = mode_bits(version);
    let mut position = 0;
    loop {
        let data_block = mode[position];
        let mut short_data_block_length = 0;
        let mut double_byte = 0;
        loop {
            if data_block == b'B' && ddata[position + short_data_block_length] > 0xFF {
                double_byte += 1;
            }
            short_data_block_length += 1;
            if !(short_data_block_length + position < length && mode[position + short_data_block_length] == data_block) {
                break;
            }
        }
        if modebits != 0 {
            bin_append(bits, mode_indicator(version, data_block), modebits);
        }
        match data_block {
            b'K' => {
                bin_append(bits, short_data_block_length as i32, cci_bits(version, data_block));
                for i in 0..short_data_block_length {
                    let mut jis = ddata[position + i];
                    if (0x8140..=0x9ffc).contains(&jis) {
                        jis -= 0x8140;
                    } else if (0xe040..=0xebbf).contains(&jis) {
                        jis -= 0xc140;
                    }
                    let prod = ((jis >> 8) * 0xc0) + (jis & 0xff);
                    bin_append(bits, prod as i32, 13);
                }
            }
            b'B' => {
                bin_append(bits, (short_data_block_length + double_byte) as i32, cci_bits(version, data_block));
                for i in 0..short_data_block_length {
                    let byte = ddata[position + i];
                    bin_append(bits, byte as i32, if byte > 0xFF { 16 } else { 8 });
                }
            }
            b'A' => {
                bin_append(bits, short_data_block_length as i32, cci_bits(version, data_block));
                let mut i = 0;
                while i < short_data_block_length {
                    let first = QR_ALPHANUMERIC[(ddata[position + i] - 32) as usize] as i32;
                    let mut count = 1;
                    i += 1;
                    let mut prod = first;
                    if i < short_data_block_length && mode[position + i] == b'A' {
                        let second = QR_ALPHANUMERIC[(ddata[position + i] - 32) as usize] as i32;
                        count = 2;
                        i += 1;
                        prod = first * 45 + second;
                    }
                    bin_append(bits, prod, 1 + 5 * count);
                }
            }
            b'N' => {
                bin_append(bits, short_data_block_length as i32, cci_bits(version, data_block));
                let mut i = 0;
                while i < short_data_block_length {
                    let mut count = 1;
                    let mut prod = (ddata[position + i] - '0' as u32) as i32;
                    if i + 1 < short_data_block_length && mode[position + i + 1] == b'N' {
                        count = 2;
                        prod = prod * 10 + (ddata[position + i + 1] - '0' as u32) as i32;
                        if i + 2 < short_data_block_length && mode[position + i + 2] == b'N' {
                            count = 3;
                            prod = prod * 10 + (ddata[position + i + 2] - '0' as u32) as i32;
                        }
                    }
                    bin_append(bits, prod, 1 + 3 * count);
                    i += count;
                }
            }
            _ => unreachable!(),
        }
        position += short_data_block_length;
        if position >= length {
            break;
        }
    }
}

fn binary_stream(version: i32, target_codewords: usize, mode: &[u8], ddata: &[u32], eci: i32) -> Vec<u8> {
    let mut bits = Vec::new();
    binary(&mut bits, version, mode, ddata, eci);
    let mut bp = bits.len();
    let mut termbits = 8 - bp % 8;
    if termbits == 8 {
        termbits = 0;
    }
    let mut current_bytes = (bp + termbits) / 8;
    if termbits != 0 || current_bytes < target_codewords {
        let max_termbits = terminator_bits(version);
        termbits = if termbits < max_termbits && current_bytes == target_codewords { termbits } else { max_termbits };
        bits.resize(bp + termbits, false);
        bp += termbits;
    }
    let mut padbits = 8 - bp % 8;
    if padbits == 8 {
        padbits = 0;
    }
    if padbits != 0 {
        current_bytes = (bp + padbits) / 8;
        bits.resize(bp + padbits, false);
    }
    let mut datastream = vec![0u8; target_codewords];
    for i in 0..current_bytes {
        for p in 0..8 {
            if bits.get(i * 8 + p).copied().unwrap_or(false) {
                datastream[i] |= 0x80 >> p;
            }
        }
    }
    let mut toggle = false;
    for i in current_bytes..target_codewords {
        datastream[i] = if toggle { 0x11 } else { 0xec };
        toggle = !toggle;
    }
    datastream
}

fn add_ecc(datastream: &[u8], version: i32, data_cw: usize, blocks: usize) -> Vec<u8> {
    let ecc_cw = QR_TOTAL_CODEWORDS[version as usize - 1] as usize - data_cw;
    let short_data_block_length = data_cw / blocks;
    let qty_long_blocks = data_cw % blocks;
    let qty_short_blocks = blocks - qty_long_blocks;
    let ecc_block_length = ecc_cw / blocks;
    let rs = Rs::new(0x11d, ecc_block_length, 0);
    let mut interleaved_data = vec![0u8; data_cw];
    let mut interleaved_ecc = vec![0u8; ecc_cw];
    let mut in_posn = 0;
    for i in 0..blocks {
        let length_this_block = if i < qty_short_blocks { short_data_block_length } else { short_data_block_length + 1 };
        let data_block = &datastream[in_posn..in_posn + length_this_block];
        let ecc_block = rs.encode(data_block);
        for j in 0..short_data_block_length {
            interleaved_data[j * blocks + i] = data_block[j];
        }
        if i >= qty_short_blocks {
            interleaved_data[short_data_block_length * blocks + (i - qty_short_blocks)] = data_block[short_data_block_length];
        }
        for j in 0..ecc_block_length {
            interleaved_ecc[j * blocks + i] = ecc_block[j];
        }
        in_posn += length_this_block;
    }
    let mut fullstream = interleaved_data;
    fullstream.extend(interleaved_ecc);
    fullstream
}

fn place_finder(grid: &mut [u8], size: usize, x: usize, y: usize) {
    const FINDER: [u8; 7] = [0x7F, 0x41, 0x5D, 0x5D, 0x5D, 0x41, 0x7F];
    for xp in 0..7 {
        for yp in 0..7 {
            grid[(yp + y) * size + (xp + x)] = if FINDER[yp] & (0x40 >> xp) != 0 { 0x11 } else { 0x10 };
        }
    }
}

fn place_align(grid: &mut [u8], size: usize, x: usize, y: usize) {
    const ALIGNMENT: [u8; 5] = [0x1F, 0x11, 0x15, 0x11, 0x1F];
    let (x, y) = (x - 2, y - 2);
    for xp in 0..5 {
        for yp in 0..5 {
            grid[(yp + y) * size + (xp + x)] = if ALIGNMENT[yp] & (0x10 >> xp) != 0 { 0x11 } else { 0x10 };
        }
    }
}

fn setup_grid(grid: &mut [u8], size: usize, version: i32) {
    let mut toggle = true;
    for i in 0..size {
        let value = if toggle { 0x21 } else { 0x20 };
        grid[6 * size + i] = value;
        grid[i * size + 6] = value;
        toggle = !toggle;
    }
    place_finder(grid, size, 0, 0);
    place_finder(grid, size, 0, size - 7);
    place_finder(grid, size, size - 7, 0);
    for i in 0..7 {
        grid[7 * size + i] = 0x10;
        grid[i * size + 7] = 0x10;
        grid[7 * size + (size - 1 - i)] = 0x10;
        grid[i * size + (size - 8)] = 0x10;
        grid[(size - 8) * size + i] = 0x10;
        grid[(size - 1 - i) * size + 7] = 0x10;
    }
    grid[7 * size + 7] = 0x10;
    grid[7 * size + (size - 8)] = 0x10;
    grid[(size - 8) * size + 7] = 0x10;
    if version != 1 {
        let loopsize = QR_ALIGN_LOOPSIZE[version as usize - 1] as usize;
        for x in 0..loopsize {
            for y in 0..loopsize {
                let xcoord = QR_TABLE_E1[(version as usize - 2) * 7 + x] as usize;
                let ycoord = QR_TABLE_E1[(version as usize - 2) * 7 + y] as usize;
                if grid[ycoord * size + xcoord] & 0x10 == 0 {
                    place_align(grid, size, xcoord, ycoord);
                }
            }
        }
    }
    for i in 0..8 {
        grid[8 * size + i] |= 0x20;
        grid[i * size + 8] |= 0x20;
        grid[8 * size + (size - 1 - i)] = 0x20;
        grid[(size - 1 - i) * size + 8] = 0x20;
    }
    grid[8 * size + 8] |= 0x20;
    grid[(size - 1 - 7) * size + 8] = 0x21;
    if version >= 7 {
        for i in 0..6 {
            grid[(size - 9) * size + i] = 0x20;
            grid[(size - 10) * size + i] = 0x20;
            grid[(size - 11) * size + i] = 0x20;
            grid[i * size + (size - 9)] = 0x20;
            grid[i * size + (size - 10)] = 0x20;
            grid[i * size + (size - 11)] = 0x20;
        }
    }
}

fn cwbit(fullstream: &[u8], i: usize) -> u8 {
    (fullstream[i >> 3] & (0x80 >> (i & 0x07)) != 0) as u8
}

fn populate_grid(grid: &mut [u8], size: usize, fullstream: &[u8], cw: usize) {
    let x_start = size as i32 - 2;
    let mut direction = true;
    let mut row = 0;
    let n = cw * 8;
    let mut y = size as i32 - 1;
    let mut i = 0;
    while i < n {
        let mut x = x_start - row * 2;
        let r = y as usize * size;
        if x < 6 {
            x -= 1;
        }
        let x = x as usize;
        if grid[r + x + 1] & 0xf0 == 0 {
            grid[r + x + 1] = cwbit(fullstream, i);
            i += 1;
        }
        if i < n && grid[r + x] & 0xf0 == 0 {
            grid[r + x] = cwbit(fullstream, i);
            i += 1;
        }
        if direction {
            y -= 1;
            if y == -1 {
                row += 1;
                y = 0;
                direction = false;
            }
        } else {
            y += 1;
            if y == size as i32 {
                row += 1;
                y = size as i32 - 1;
                direction = true;
            }
        }
    }
}

fn evaluate(local: &[u8], size: usize) -> i32 {
    const H1011101: [u8; 7] = [1, 0, 1, 1, 1, 0, 1];
    let mut result = 0;
    for x in 0..size {
        let mut block = 0;
        let mut state = 0;
        for y in 0..size {
            if local[y * size + x] == state {
                block += 1;
            } else {
                if block >= 5 {
                    result += block - 2;
                }
                block = 1;
                state = local[y * size + x];
            }
        }
        if block >= 5 {
            result += block - 2;
        }
    }
    let mut dark_mods = 0;
    for y in 0..size {
        let r = y * size;
        let mut block = 0;
        let mut state = 0;
        for x in 0..size {
            if local[r + x] == state {
                block += 1;
            } else {
                if block >= 5 {
                    result += block - 2;
                }
                block = 1;
                state = local[r + x];
            }
            if state != 0 {
                dark_mods += 1;
            }
        }
        if block >= 5 {
            result += block - 2;
        }
    }
    for x in 0..size - 1 {
        for y in 0..size - 1 {
            let k = local[y * size + x];
            if k == local[(y + 1) * size + x] && k == local[y * size + (x + 1)] && k == local[(y + 1) * size + (x + 1)] {
                result += 3;
            }
        }
    }
    let size_i = size as i32;
    for x in 0..size {
        let mut y = 0i32;
        while y <= size_i - 7 {
            let at = |dy: i32| local[(y + dy) as usize * size + x];
            if at(0) != 0 && at(1) == 0 && at(2) != 0 && at(3) != 0 && at(4) != 0 && at(5) == 0 && at(6) != 0 {
                let light = |b: i32| local[b as usize * size + x] == 0;
                if ((y - 4).max(0)..y).all(light) || (y + 7..(y + 11).min(size_i)).all(light) {
                    result += 40;
                }
                y += 3;
            }
            y += 1;
        }
    }
    for y in 0..size {
        let r = y * size;
        let mut x = 0i32;
        while x <= size_i - 7 {
            if local[r + x as usize..r + x as usize + 7] == H1011101 {
                let light = |b: i32| local[r + b as usize] == 0;
                if ((x - 4).max(0)..x).all(light) || (x + 7..(x + 11).min(size_i)).all(light) {
                    result += 40;
                }
                x += 3;
            }
            x += 1;
        }
    }
    let percentage = (100.0 * dark_mods as f64) / (size * size) as f64;
    let k = ((percentage - 50.0).abs() / 5.0) as i32;
    result + 10 * k
}

fn add_format_info(grid: &mut [u8], size: usize, ecc_level: usize, pattern: usize) {
    let mut format = pattern;
    match ecc_level {
        QR_LEVEL_L => format |= 0x08,
        QR_LEVEL_Q => format |= 0x18,
        QR_LEVEL_H => format |= 0x10,
        _ => {}
    }
    let seq = QR_ANNEX_C[format] as u32;
    let bit = |n: usize| ((seq >> n) & 0x01) as u8;
    for i in 0..6 {
        grid[i * size + 8] |= bit(i);
    }
    for i in 0..8 {
        grid[8 * size + (size - i - 1)] |= bit(i);
    }
    for i in 0..6 {
        grid[8 * size + (5 - i)] |= bit(i + 9);
    }
    for i in 0..7 {
        grid[((size - 7) + i) * size + 8] |= bit(i + 8);
    }
    grid[7 * size + 8] |= bit(6);
    grid[8 * size + 8] |= bit(7);
    grid[8 * size + 7] |= bit(8);
}

fn apply_bitmask(grid: &mut [u8], size: usize, ecc_level: usize) -> usize {
    let size_squared = size * size;
    let mut mask = vec![0u8; size_squared];
    for y in 0..size {
        let r = y * size;
        for x in 0..size {
            if grid[r + x] & 0xf0 == 0 {
                if (y + x) & 1 == 0 {
                    mask[r + x] |= 0x01;
                }
                if y & 1 == 0 {
                    mask[r + x] |= 0x02;
                }
                if x % 3 == 0 {
                    mask[r + x] |= 0x04;
                }
                if (y + x) % 3 == 0 {
                    mask[r + x] |= 0x08;
                }
                if ((y / 2) + (x / 3)) & 1 == 0 {
                    mask[r + x] |= 0x10;
                }
                if (y * x) % 6 == 0 {
                    mask[r + x] |= 0x20;
                }
                if (((y * x) & 1) + ((y * x) % 3)) & 1 == 0 {
                    mask[r + x] |= 0x40;
                }
                if (((y + x) & 1) + ((y * x) % 3)) & 1 == 0 {
                    mask[r + x] |= 0x80;
                }
            }
        }
    }
    let mut local = vec![0u8; size_squared];
    let mut penalty = [0i32; 8];
    let mut best_pattern = 0;
    for pattern in 0..8 {
        let bit = 1u8 << pattern;
        for k in 0..size_squared {
            local[k] = if mask[k] & bit != 0 { grid[k] ^ 0x01 } else { grid[k] & 0x0f };
        }
        add_format_info(&mut local, size, ecc_level, pattern);
        penalty[pattern] = evaluate(&local, size);
        if penalty[pattern] < penalty[best_pattern] {
            best_pattern = pattern;
        }
    }
    if best_pattern == 7 {
        grid.copy_from_slice(&local);
    } else {
        let bit = 1u8 << best_pattern;
        for y in 0..size_squared {
            if mask[y] & bit != 0 {
                grid[y] ^= 0x01;
            }
        }
    }
    best_pattern
}

fn add_version_info(grid: &mut [u8], size: usize, version: i32) {
    let version_data = QR_ANNEX_D[version as usize - 7];
    let bit = |n: usize| ((version_data >> n) & 1) as u8;
    for i in 0..6 {
        grid[(size - 11) * size + i] |= bit(i * 3);
        grid[(size - 10) * size + i] |= bit(i * 3 + 1);
        grid[(size - 9) * size + i] |= bit(i * 3 + 2);
        grid[i * size + (size - 11)] |= bit(i * 3);
        grid[i * size + (size - 10)] |= bit(i * 3 + 1);
        grid[i * size + (size - 9)] |= bit(i * 3 + 2);
    }
}

fn block_length(start: usize, mode: &[u8]) -> usize {
    let mut count = 0;
    loop {
        count += 1;
        if !(start + count < mode.len() && mode[start + count] == mode[start]) {
            return count;
        }
    }
}

fn calc_binlen(version: i32, mode: &mut Vec<u8>, ddata: &[u32], eci: i32) -> usize {
    *mode = define_mode(ddata, version);
    let length = ddata.len();
    let mut count = 0;
    let mut current_mode = b' ';
    if eci != 0 {
        count += 4;
        count += if eci <= 127 {
            8
        } else if eci <= 16383 {
            16
        } else {
            24
        };
    }
    for i in 0..length {
        if mode[i] != current_mode {
            count += mode_bits(version) + cci_bits(version, mode[i]);
            let blocklength = block_length(i, mode);
            match mode[i] {
                b'K' => count += blocklength * 13,
                b'B' => {
                    for j in i..i + blocklength {
                        count += if ddata[j] > 0xff { 16 } else { 8 };
                    }
                }
                b'A' => {
                    count += (blocklength / 2) * 11;
                    if blocklength % 2 == 1 {
                        count += 6;
                    }
                }
                b'N' => match blocklength % 3 {
                    0 => count += (blocklength / 3) * 10,
                    1 => count += ((blocklength - 1) / 3) * 10 + 4,
                    _ => count += ((blocklength - 2) / 3) * 10 + 7,
                },
                _ => unreachable!(),
            }
            current_mode = mode[i];
        }
    }
    count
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
    Ok(source.iter().map(|&b| b as u32).collect())
}

pub fn qrcode(symbol: &mut Symbol, source: &[u8]) -> Result<(), ZintError> {
    let eci = symbol.eci;
    let ddata = prep_data(source, eci)?;
    let mut mode = Vec::new();
    let mut est_binlen = calc_binlen(40, &mut mode, &ddata, eci);
    let mut ecc_level = if (1..=4).contains(&symbol.option_1) { (symbol.option_1 - 1) as usize } else { QR_LEVEL_L };
    let max_cw = QR_DATA_CODEWORDS[ecc_level * 40 + 39] as usize;
    if est_binlen > 8 * max_cw {
        if ecc_level == QR_LEVEL_L {
            return Err(error(567, format!("Input too long, requires {} codewords (maximum {})", (est_binlen + 7) / 8, max_cw)));
        }
        return Err(error(
            561,
            format!(
                "Input too long for ECC level {}, requires {} codewords (maximum {})",
                QR_ECC_LEVEL_NAMES[ecc_level],
                (est_binlen + 7) / 8,
                max_cw
            ),
        ));
    }
    let mut autosize = 40;
    for i in (0..40).rev() {
        if 8 * QR_DATA_CODEWORDS[ecc_level * 40 + i] as usize >= est_binlen {
            autosize = i + 1;
        }
    }
    if autosize != 40 {
        let prev_est_binlen = est_binlen;
        est_binlen = calc_binlen(autosize as i32, &mut mode, &ddata, eci);
        if prev_est_binlen < est_binlen {
            est_binlen = calc_binlen(40, &mut mode, &ddata, eci);
        }
    }
    loop {
        if autosize == 1 {
            break;
        }
        let prev_est_binlen = est_binlen;
        let prev_mode = mode.clone();
        est_binlen = calc_binlen(autosize as i32 - 1, &mut mode, &ddata, eci);
        if 8 * (QR_DATA_CODEWORDS[ecc_level * 40 + autosize - 2] as usize) < est_binlen {
            est_binlen = prev_est_binlen;
            mode = prev_mode;
            break;
        }
        autosize -= 1;
    }
    let version = autosize;
    if symbol.option_1 == -1 || (symbol.option_1 - 1) as usize != ecc_level {
        if est_binlen <= QR_DATA_CODEWORDS[QR_LEVEL_H * 40 + version - 1] as usize * 8 {
            ecc_level = QR_LEVEL_H;
        } else if est_binlen <= QR_DATA_CODEWORDS[QR_LEVEL_Q * 40 + version - 1] as usize * 8 {
            ecc_level = QR_LEVEL_Q;
        } else if est_binlen <= QR_DATA_CODEWORDS[QR_LEVEL_M * 40 + version - 1] as usize * 8 {
            ecc_level = QR_LEVEL_M;
        }
    }
    let target_codewords = QR_DATA_CODEWORDS[ecc_level * 40 + version - 1] as usize;
    let blocks = QR_BLOCKS[ecc_level * 40 + version - 1] as usize;
    let version = version as i32;
    let datastream = binary_stream(version, target_codewords, &mode, &ddata, eci);
    let fullstream = add_ecc(&datastream, version, target_codewords, blocks);
    let size = QR_SIZES[version as usize - 1] as usize;
    let mut grid = vec![0u8; size * size];
    setup_grid(&mut grid, size, version);
    populate_grid(&mut grid, size, &fullstream, QR_TOTAL_CODEWORDS[version as usize - 1] as usize);
    if version >= 7 {
        add_version_info(&mut grid, size, version);
    }
    let bitmask = apply_bitmask(&mut grid, size, ecc_level);
    symbol.option_1 = ecc_level as i32 + 1;
    add_format_info(&mut grid, size, ecc_level, bitmask);
    write_symbol(symbol, &grid, size);
    Ok(())
}

fn write_symbol(symbol: &mut Symbol, grid: &[u8], size: usize) {
    symbol.width = size;
    symbol.rows = size;
    for i in 0..size {
        for j in 0..size {
            if grid[i * size + j] & 0x01 != 0 {
                symbol.set_module(i, j);
            }
        }
        symbol.set_row_height(i, 1.0);
    }
    symbol.height = size as f32;
}

fn microqr_data(ecc_level: usize, version: usize, k: usize) -> usize {
    MICROQR_DATA[ecc_level * 12 + version * 3 + k] as usize
}

fn microqr_end(mut bits: Vec<bool>, ecc_level: usize, version: usize) -> Vec<bool> {
    let terminator = terminator_bits(MICROQR_VERSION + version as i32);
    let bits_total = microqr_data(ecc_level, version, 0) as i32;
    let data_codewords = microqr_data(ecc_level, version, 1);
    let ecc_codewords = microqr_data(ecc_level, version, 2);
    let bits_end = if version == 0 || version == 2 { 4 } else { 8 };
    let mut bits_left = bits_total - bits.len() as i32;
    if bits_left <= terminator as i32 {
        if bits_left != 0 {
            bin_append(&mut bits, 0, bits_left as usize);
            bits_left = 0;
        }
    } else {
        bin_append(&mut bits, 0, terminator);
        bits_left -= terminator as i32;
    }
    if bits_end == 4 && bits_left != 0 && bits_left <= 4 {
        bin_append(&mut bits, 0, bits_left as usize);
        bits_left = 0;
    }
    if bits_left != 0 {
        let mut remainder = 8 - (bits.len() % 8) as i32;
        if remainder != 8 {
            bin_append(&mut bits, 0, remainder as usize);
            bits_left -= remainder;
        }
        if bits_end == 4 && bits_left > 4 {
            bits_left -= 4;
        }
        remainder = bits_left / 8;
        for i in 0..remainder {
            bin_append(&mut bits, if i & 1 != 0 { 0x11 } else { 0xEC }, 8);
        }
        if bits_end == 4 {
            bin_append(&mut bits, 0, 4);
        }
    }
    let mut data_blocks = vec![0u8; data_codewords];
    for i in 0..data_codewords {
        let n = if i + 1 == data_codewords { bits_end } else { 8 };
        for j in 0..n {
            if bits[i * 8 + j] {
                data_blocks[i] |= 0x80 >> j;
            }
        }
    }
    let ecc_blocks = Rs::new(0x11d, ecc_codewords, 0).encode(&data_blocks);
    for ecc in ecc_blocks {
        bin_append(&mut bits, ecc as i32, 8);
    }
    bits
}

fn microqr_setup_grid(grid: &mut [u8], size: usize) {
    let mut toggle = true;
    for i in 0..size {
        let value = if toggle { 0x21 } else { 0x20 };
        grid[i] = value;
        grid[i * size] = value;
        toggle = !toggle;
    }
    place_finder(grid, size, 0, 0);
    for i in 0..7 {
        grid[7 * size + i] = 0x10;
        grid[i * size + 7] = 0x10;
    }
    grid[7 * size + 7] = 0x10;
    for i in 0..8 {
        grid[8 * size + i] |= 0x20;
        grid[i * size + 8] |= 0x20;
    }
    grid[8 * size + 8] |= 20;
}

fn microqr_populate_grid(grid: &mut [u8], size: usize, full_stream: &[bool]) {
    let bp = full_stream.len();
    let mut direction = true;
    let mut row = 0;
    let mut y = size as i32 - 1;
    let mut i = 0;
    loop {
        let x = (size as i32 - 2) - row * 2;
        let (yu, xu) = (y as usize, x as usize);
        if grid[yu * size + xu + 1] & 0xf0 == 0 {
            grid[yu * size + xu + 1] = full_stream[i] as u8;
            i += 1;
        }
        if i < bp && grid[yu * size + xu] & 0xf0 == 0 {
            grid[yu * size + xu] = full_stream[i] as u8;
            i += 1;
        }
        if direction {
            y -= 1;
        } else {
            y += 1;
        }
        if y == 0 {
            row += 1;
            y = 1;
            direction = false;
        }
        if y == size as i32 {
            row += 1;
            y = size as i32 - 1;
            direction = true;
        }
        if i >= bp {
            break;
        }
    }
}

fn microqr_evaluate(grid: &[u8], size: usize, pattern: usize) -> i32 {
    let filter = 1u8 << pattern;
    let (mut sum1, mut sum2) = (0, 0);
    for i in 1..size {
        if grid[i * size + size - 1] & filter != 0 {
            sum1 += 1;
        }
        if grid[(size - 1) * size + i] & filter != 0 {
            sum2 += 1;
        }
    }
    if sum1 <= sum2 {
        sum1 * 16 + sum2
    } else {
        sum2 * 16 + sum1
    }
}

fn microqr_apply_bitmask(grid: &mut [u8], size: usize) -> usize {
    let size_squared = size * size;
    let mut mask = vec![0u8; size_squared];
    for y in 0..size {
        let r = y * size;
        for x in 0..size {
            if grid[r + x] & 0xf0 == 0 {
                if y & 1 == 0 {
                    mask[r + x] |= 0x01;
                }
                if ((y / 2) + (x / 3)) & 1 == 0 {
                    mask[r + x] |= 0x02;
                }
                if (((y * x) & 1) + ((y * x) % 3)) & 1 == 0 {
                    mask[r + x] |= 0x04;
                }
                if (((y + x) & 1) + ((y * x) % 3)) & 1 == 0 {
                    mask[r + x] |= 0x08;
                }
            }
        }
    }
    let eval: Vec<u8> = (0..size_squared).map(|k| if grid[k] & 0x01 != 0 { mask[k] ^ 0xff } else { mask[k] }).collect();
    let mut value = [0i32; 4];
    let mut best_pattern = 0;
    for pattern in 0..4 {
        value[pattern] = microqr_evaluate(&eval, size, pattern);
        if value[pattern] > value[best_pattern] {
            best_pattern = pattern;
        }
    }
    let bit = 1u8 << best_pattern;
    for k in 0..size_squared {
        if mask[k] & bit != 0 {
            grid[k] ^= 0x01;
        }
    }
    best_pattern
}

pub fn microqr(symbol: &mut Symbol, source: &[u8]) -> Result<(), ZintError> {
    let length = source.len();
    if length > 35 {
        return Err(error(562, format!("Input length {length} too long (maximum 35)")));
    }
    let mut ecc_level = QR_LEVEL_L;
    if (1..=4).contains(&symbol.option_1) {
        if symbol.option_1 == 4 {
            return Err(error(566, "Error correction level H not available"));
        }
        ecc_level = (symbol.option_1 - 1) as usize;
    }
    let ddata = match utf8_to_eci(3, source) {
        Ok(converted) => converted.into_iter().map(u32::from).collect(),
        Err(()) => sjis_utf8(source)?,
    };
    let length = ddata.len();
    let (mut alpha_used, mut byte_or_kanji_used) = (false, false);
    let mut i = 0;
    while i < length && (!alpha_used || !byte_or_kanji_used) {
        if !is_digit(ddata[i]) {
            if is_alpha(ddata[i]) {
                alpha_used = true;
            } else {
                byte_or_kanji_used = true;
            }
        }
        i += 1;
    }
    let mut version_valid = [true; 4];
    if byte_or_kanji_used {
        version_valid[0] = false;
        version_valid[1] = false;
    } else if alpha_used {
        version_valid[0] = false;
    }
    if ecc_level == QR_LEVEL_Q {
        version_valid[0] = false;
        version_valid[1] = false;
        version_valid[2] = false;
    } else if ecc_level == QR_LEVEL_M {
        version_valid[0] = false;
    }
    let mut mode = Vec::new();
    let mut binary_count = [0usize; 4];
    for i in 0..4 {
        binary_count[i] = if version_valid[i] { calc_binlen(MICROQR_VERSION + i as i32, &mut mode, &ddata, 0) } else { 128 + 1 };
    }
    if binary_count[3] > microqr_data(ecc_level, 3, 0) {
        return Err(error(
            565,
            format!(
                "Input too long for Version M4-{}, requires {} codewords (maximum {})",
                QR_ECC_LEVEL_NAMES[ecc_level],
                (binary_count[3] + 7) / 8,
                microqr_data(ecc_level, 3, 1)
            ),
        ));
    }
    for i in 0..3 {
        if binary_count[i] > microqr_data(ecc_level, i, 0) {
            version_valid[i] = false;
        }
    }
    let mut version = 3;
    if version_valid[2] {
        version = 2;
    }
    if version_valid[1] {
        version = 1;
    }
    if version_valid[0] {
        version = 0;
    }
    if version != 0 && (symbol.option_1 == -1 || (symbol.option_1 - 1) as usize != ecc_level) {
        if binary_count[version] <= microqr_data(QR_LEVEL_Q, version, 0) {
            ecc_level = QR_LEVEL_Q;
        } else if binary_count[version] <= microqr_data(QR_LEVEL_M, version, 0) {
            ecc_level = QR_LEVEL_M;
        }
    }
    let mode = define_mode(&ddata, MICROQR_VERSION + version as i32);
    let mut bits = Vec::new();
    binary(&mut bits, MICROQR_VERSION + version as i32, &mode, &ddata, 0);
    let full_stream = microqr_end(bits, ecc_level, version);
    let size = MICROQR_SIZES[version] as usize;
    let mut grid = vec![0u8; size * size];
    microqr_setup_grid(&mut grid, size);
    microqr_populate_grid(&mut grid, size, &full_stream);
    let bitmask = microqr_apply_bitmask(&mut grid, size);
    let format = if version != 0 { (version - 1) * 2 + ecc_level + 1 } else { 0 };
    let format_full = QR_ANNEX_C1[(format << 2) + bitmask] as u32;
    for i in 1..=8 {
        grid[8 * size + i] |= ((format_full >> (15 - i)) & 0x01) as u8;
    }
    for i in (1..=7).rev() {
        grid[i * size + 8] |= ((format_full >> (i - 1)) & 0x01) as u8;
    }
    write_symbol(symbol, &grid, size);
    Ok(())
}
