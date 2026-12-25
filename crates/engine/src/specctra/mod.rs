// Port of KiCad 10.0.8 pcbnew/specctra_import_export/specctra.h and specctra.cpp (SPECCTRA_DB: LoadPCB, LoadSESSION, ExportPCB, ExportSESSION).

pub mod error;
pub mod export;
mod export_image;
pub mod import;
pub mod lexer;
pub mod library;
pub mod model;
pub mod network;
pub mod out;
pub mod placement;
pub mod reader;
mod reader_net;
pub mod session;
pub mod tokens;

pub use error::ParseError;
pub use session::{Pcb, Session};

use out::Out;
use reader::Reader;

pub struct SpecctraDb {
    pub pcb: Option<Pcb>,
    pub session: Option<Session>,
    pub quote_char: char,
}

impl Default for SpecctraDb {
    fn default() -> SpecctraDb {
        SpecctraDb { pcb: None, session: None, quote_char: '"' }
    }
}

impl SpecctraDb {
    pub fn load_pcb(&mut self, text: &str) -> Result<(), ParseError> {
        let mut reader = Reader::new(text);
        let pcb = reader.load_pcb()?;
        self.quote_char = reader.quote_char.chars().next().expect("the quote character is never empty");
        self.pcb = Some(pcb);
        Ok(())
    }

    pub fn load_session(&mut self, text: &str) -> Result<(), ParseError> {
        let mut reader = Reader::new(text);
        let session = reader.load_session()?;
        self.quote_char = reader.quote_char.chars().next().expect("the quote character is never empty");
        self.session = Some(session);
        Ok(())
    }

    pub fn export_pcb(&self) -> Option<String> {
        let pcb = self.pcb.as_ref()?;
        let mut out = Out::new(self.quote_char);
        pcb.format(&mut out, 0);
        Some(out.finish())
    }

    pub fn export_session(&self) -> Option<String> {
        let session = self.session.as_ref()?;
        let mut out = Out::new(self.quote_char);
        session.format(&mut out, 0);
        Some(out.finish())
    }
}

