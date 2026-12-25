// Port of KiCad 10.0.8 eeschema/sim: simulation values, models, SPICE libraries and the SPICE netlist generators.

pub mod behavioral;
pub mod files;
pub mod generator;
pub mod ibis;
pub mod ideal;
pub mod kibis;
pub mod includes;
pub mod infer;
pub mod l_mutual;
pub mod library;
pub mod lib_mgr;
pub mod migrate;
pub mod model;
pub mod ngspice;
pub mod ngspice_data;
pub mod peg;
pub mod r_pot;
pub mod raw_spice;
pub mod serializer;
pub mod simulator;
pub mod source;
pub mod spice;
pub mod spice_grammar;
pub mod spice_model_parser;
pub mod spice_value;
pub mod subckt;
pub mod switch;
#[cfg(test)]
mod tests;
pub mod tline;
pub mod types;
pub mod value;
pub mod worker;
pub mod xspice_parser;

#[derive(Debug, Clone, PartialEq)]
pub struct SimError(pub String);

impl std::fmt::Display for SimError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SimError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Undefined,
    Info,
    Action,
    Warning,
    Error,
}

#[derive(Debug, Clone, Default)]
pub struct Reporter {
    pub messages: Vec<(Severity, String)>,
}

impl Reporter {
    pub fn report(&mut self, text: &str, severity: Severity) {
        self.messages.push((severity, text.to_string()));
    }

    pub fn has_message(&self) -> bool {
        !self.messages.is_empty()
    }

    pub fn has_error(&self) -> bool {
        self.messages.iter().any(|(severity, _)| matches!(severity, Severity::Undefined | Severity::Error))
    }

    pub fn text(&self) -> String {
        self.messages.iter().map(|(_, m)| m.as_str()).collect::<Vec<_>>().join("\n")
    }
}
