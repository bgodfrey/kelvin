// Port of zint 2.15.0.9 backend/library.c (ZBarcode_Encode_Segs and ZBarcode_Buffer_Vector for one segment and the five symbologies that
// KiCad's PCB_BARCODE::ComputeBarcode uses: Code 39, Code 128, Data Matrix, QR Code, Micro QR Code), as KiCad 10.0.8 vendors it in
// thirdparty/zint.
//
// libzint - the open source barcode library
// Copyright (C) 2008-2025 Robin Stuart <rstuart114@gmail.com>
// Parts: (C) 2004 Cliff Hones (Reed-Solomon encoder), (C) 2006 Kentaro Fukuchi (QR Code), (C) 2004 Adrian Kennard and (C) 2006 Stefan
// Schmidt (Data Matrix), (C) Project Nayuki (QR mode costing, MIT), (C) 2008-2009 Bjoern Hoehrmann (UTF-8 decoder, MIT).
//
// Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following
// conditions are met:
//
// 1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in
//    the documentation and/or other materials provided with the distribution.
// 3. Neither the name of the project nor the names of its contributors may be used to endorse or promote products derived from this
//    software without specific prior written permission.
//
// THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
// LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE
// COPYRIGHT OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
// (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
// INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR
// OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// SPDX-License-Identifier: BSD-3-Clause

mod bar_tables;
mod code;
mod code128;
mod common;
mod dmatrix;
mod dmatrix_tables;
mod eci;
mod qr;
mod qr_tables;
mod reedsol;
mod sjis_tables;
mod vector;

pub use vector::Rect;

use common::Symbol;

const ZINT_MAX_DATA_LEN: usize = 17400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Symbology {
    Code39,
    Code128,
    DataMatrix,
    QrCode,
    MicroQrCode,
}

impl Symbology {
    fn supports_eci(self) -> bool {
        matches!(self, Symbology::DataMatrix | Symbology::QrCode)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZintError(pub String);

impl std::fmt::Display for ZintError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

pub(crate) fn error(id: i32, message: impl AsRef<str>) -> ZintError {
    ZintError(format!("Error {id}: {}", message.as_ref()))
}

pub fn encode_vector(symbology: Symbology, option_1: Option<i32>, text: &[u8], eci: i32) -> Result<Vec<Rect>, ZintError> {
    let mut symbol = Symbol::new(symbology);
    if let Some(option_1) = option_1 {
        symbol.option_1 = option_1;
    }
    symbol.eci = eci;
    encode(&mut symbol, text)?;
    vector::plot_vector(&mut symbol)
}

fn encode(symbol: &mut Symbol, source: &[u8]) -> Result<(), ZintError> {
    if source.is_empty() {
        return Err(error(778, "No input data"));
    }
    if source.len() > ZINT_MAX_DATA_LEN {
        return Err(error(777, "Input too long"));
    }
    let eci = symbol.eci;
    if eci != 0 {
        if !symbol.symbology.supports_eci() {
            return Err(error(217, "Symbology does not support ECI switching"));
        }
        if eci < 0 || eci == 1 || eci == 2 || eci == 14 || eci == 19 || eci > 999999 {
            return Err(error(218, format!("ECI code '{eci}' out of range (0 to 999999, excluding 1, 2, 14 and 19)")));
        }
    }
    if std::str::from_utf8(source).is_err() {
        return Err(error(245, "Invalid UTF-8 in input"));
    }
    let local = source.strip_prefix(b"\xef\xbb\xbf").filter(|rest| !rest.is_empty()).unwrap_or(source);
    match symbol.symbology {
        Symbology::QrCode => qr::qrcode(symbol, local)?,
        Symbology::MicroQrCode => qr::microqr(symbol, local)?,
        Symbology::Code39 | Symbology::Code128 | Symbology::DataMatrix => reduced_charset(symbol, local)?,
    }
    if symbol.height < 0.5 {
        symbol.set_height(0.0, 50.0);
    }
    Ok(())
}

fn reduced_charset(symbol: &mut Symbol, source: &[u8]) -> Result<(), ZintError> {
    let mut converted = None;
    if eci::is_eci_convertible(symbol.eci) {
        match eci::utf8_to_eci(symbol.eci, source) {
            Ok(bytes) => converted = Some(bytes),
            Err(()) if symbol.eci != 0 => return Err(error(244, format!("Invalid character in input for ECI '{}'", symbol.eci))),
            Err(()) => return Err(error(204, "Invalid character in input (ISO/IEC 8859-1 only)")),
        }
    }
    let data = converted.as_deref().unwrap_or(source);
    match symbol.symbology {
        Symbology::Code39 => code::code39(symbol, data),
        Symbology::Code128 => code128::code128(symbol, data),
        Symbology::DataMatrix => dmatrix::datamatrix(symbol, data),
        Symbology::QrCode | Symbology::MicroQrCode => unreachable!("QR Code symbologies handle their own character sets"),
    }
}
