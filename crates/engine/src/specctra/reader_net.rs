// Port of KiCad 10.0.8 pcbnew/specctra_import_export/specctra.cpp: SPECCTRA_DB readers from NET to SESSION, readCOMPnPIN, readTIME.

use super::lexer::{atoi, is_symbol};
use super::model::*;
use super::network::{Class, CompOrder, Connect, FromTo, Net, Network, PinRef, Topology, Wire, WireVia, Wiring};
use super::reader::{PResult, Reader};
use super::session::{Ancestor, History, NetOut, PinPair, Route, Session, SupplyPin, Timestamp, WasIs};
use super::tokens::T;
use super::library::Library;
use super::placement::Placement;

const PIN_DEF: &str = "<pin_reference>::=<component_id>-<pin_id>";

impl Reader<'_> {
    pub fn load_session(&mut self) -> PResult<Session> {
        self.need_tok(T::LEFT)?;
        self.need_tok(T::session)?;
        self.read(Session::default(), Self::do_session)
    }

    fn read_comp_n_pin(&mut self) -> PResult<PinRef> {
        let mut pin_ref = PinRef::default();

        if !is_symbol(self.lex.cur_tok()) {
            return Err(self.lex.expecting(PIN_DEF));
        }

        if self.lex.cur_tok() != T::STRING {
            let text = self.text();
            let Some((component, pin)) = text.split_once('-') else {
                return Err(self.lex.expecting(PIN_DEF));
            };
            pin_ref.component_id = component.to_string();
            pin_ref.pin_id = pin.to_string();
        } else {
            pin_ref.component_id = self.text();

            if self.next()? != T::DASH {
                return Err(self.lex.expecting(PIN_DEF));
            }

            self.next()?;
            pin_ref.pin_id = self.text();
        }
        Ok(pin_ref)
    }

    fn read_time(&mut self) -> PResult<Timestamp> {
        const TIME_TOKS: &str =
            "<month> <day> <hour> : <minute> : <second> <year> or <month> <day> <hour>:<minute>:<second> <year>";
        const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

        let mut time = Timestamp { month: 0, day: 0, hour: 0, minute: 0, second: 0, year: 0 };

        self.lex.need_symbol()?;
        let month = self.text();
        time.month = MONTHS.iter().position(|name| name.eq_ignore_ascii_case(&month)).unwrap_or(0);

        if self.next()? != T::NUMBER {
            return Err(self.lex.expecting(TIME_TOKS));
        }
        time.day = self.lex.atoi();

        let tok = self.next()?;

        if tok == T::NUMBER {
            time.hour = self.lex.atoi();
            self.need_colon()?;

            if self.next()? != T::NUMBER {
                return Err(self.lex.expecting(TIME_TOKS));
            }
            time.minute = self.lex.atoi();
            self.need_colon()?;

            if self.next()? != T::NUMBER {
                return Err(self.lex.expecting(TIME_TOKS));
            }
            time.second = self.lex.atoi();
        } else if tok == T::SYMBOL {
            let parts: Vec<&str> = self.lex.cur_text().split(':').collect();
            if parts.len() != 3 {
                return Err(self.lex.expecting(TIME_TOKS));
            }
            time.hour = atoi(parts[0]);
            time.minute = atoi(parts[1]);
            time.second = atoi(parts[2]);
        }

        if self.next()? != T::NUMBER {
            return Err(self.lex.expecting(TIME_TOKS));
        }
        time.year = self.lex.atoi();
        Ok(time)
    }

    fn need_colon(&mut self) -> PResult<()> {
        self.lex.need_symbol()?;
        if self.lex.cur_text() != ":" {
            return Err(self.lex.expecting(
                "<month> <day> <hour> : <minute> : <second> <year> or <month> <day> <hour>:<minute>:<second> <year>",
            ));
        }
        Ok(())
    }

    pub fn do_net(&mut self, growth: &mut Net) -> PResult<()> {
        let tok = self.next()?;

        if !is_symbol(tok) {
            return Err(self.lex.expecting("net_id"));
        }

        growth.net_id = self.text();

        while let Some(tok) = self.next_section()? {
            match tok {
                T::unassigned => {
                    growth.unassigned = true;
                    self.need_right()?;
                }
                T::net_number => {
                    growth.net_number = self.need_int()?;
                    self.need_right()?;
                }
                T::pins | T::order | T::expose | T::noexpose | T::source | T::load | T::terminator => {
                    let mut pin_refs = Vec::new();
                    loop {
                        if self.next()? == T::RIGHT {
                            break;
                        }
                        pin_refs.push(self.read_comp_n_pin()?);
                    }
                    match tok {
                        T::pins | T::order => {
                            growth.pins_type = tok;
                            growth.pins.extend(pin_refs);
                        }
                        T::expose => growth.expose.extend(pin_refs),
                        T::noexpose => growth.noexpose.extend(pin_refs),
                        T::source => growth.source.extend(pin_refs),
                        T::load => growth.load.extend(pin_refs),
                        _ => growth.terminator.extend(pin_refs),
                    }
                }
                T::comp_order => self.read_once(&mut growth.comp_order, tok, CompOrder::default(), Self::do_comp_order)?,
                T::type_ => {
                    growth.net_type = self.need_one_of(&[T::fix, T::normal], "fix|normal")?;
                    self.need_right()?;
                }
                T::rule => self.read_once(&mut growth.rules, tok, Rule::new(T::rule), Self::do_rule)?,
                T::layer_rule => growth.layer_rules.push(self.read(LayerRule::default(), Self::do_layer_rule)?),
                T::fromto => growth.fromtos.push(self.read(FromTo::default(), Self::do_fromto)?),
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    fn do_topology(&mut self, growth: &mut Topology) -> PResult<()> {
        while let Some(tok) = self.next_section()? {
            match tok {
                T::fromto => growth.fromtos.push(self.read(FromTo::default(), Self::do_fromto)?),
                T::comp_order => growth.comp_orders.push(self.read(CompOrder::default(), Self::do_comp_order)?),
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    pub fn do_class(&mut self, growth: &mut Class) -> PResult<()> {
        growth.class_id = self.need_symbol()?;

        let mut tok;
        loop {
            tok = self.next()?;
            if !is_symbol(tok) {
                break;
            }
            growth.net_ids.push(self.text());
        }

        while tok != T::RIGHT {
            self.expecting_left(tok)?;
            tok = self.next()?;

            match tok {
                T::rule => self.read_once(&mut growth.rules, tok, Rule::new(T::rule), Self::do_rule)?,
                T::layer_rule => growth.layer_rules.push(self.read(LayerRule::default(), Self::do_layer_rule)?),
                T::topology => self.read_once(&mut growth.topology, tok, Topology::default(), Self::do_topology)?,
                T::circuit => {
                    let mut builder = String::new();
                    let mut bracket_nesting = 1;
                    tok = T::NONE;

                    while bracket_nesting != 0 && tok != T::EOF {
                        tok = self.next()?;

                        if tok == T::LEFT {
                            bracket_nesting += 1;
                        } else if tok == T::RIGHT {
                            bracket_nesting -= 1;
                        }

                        if bracket_nesting >= 1 {
                            let previous_tok = self.lex.prev_tok();

                            if previous_tok != T::LEFT && previous_tok != T::circuit && tok != T::RIGHT {
                                builder.push(' ');
                            }

                            if tok == T::STRING {
                                builder.push_str(&self.quote_char);
                            }
                            builder.push_str(self.lex.cur_text());
                            if tok == T::STRING {
                                builder.push_str(&self.quote_char);
                            }
                        }

                        if bracket_nesting == 0 {
                            growth.circuit.push(builder);
                            break;
                        }
                    }

                    if tok == T::EOF {
                        return Err(self.lex.unexpected_tok(T::EOF));
                    }
                }
                _ => return Err(self.unexpected_cur()),
            }

            tok = self.next()?;
        }
        Ok(())
    }

    pub fn do_network(&mut self, growth: &mut Network) -> PResult<()> {
        while let Some(tok) = self.next_section()? {
            match tok {
                T::net => growth.nets.push(self.read(Net::default(), Self::do_net)?),
                T::class => growth.classes.push(self.read(Class::default(), Self::do_class)?),
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    fn do_comp_order(&mut self, growth: &mut CompOrder) -> PResult<()> {
        let mut tok;
        loop {
            tok = self.next()?;
            if !is_symbol(tok) {
                break;
            }
            growth.placement_ids.push(self.text());
        }

        if tok != T::RIGHT {
            return Err(self.lex.expecting_tok(T::RIGHT));
        }
        Ok(())
    }

    fn do_fromto(&mut self, growth: &mut FromTo) -> PResult<()> {
        let old = self.lex.set_string_delimiter(0);

        let first = self.next()?;
        if !is_symbol(first) {
            self.lex.set_string_delimiter(old);
            return Err(self.lex.expecting_tok(T::SYMBOL));
        }
        growth.from_text = self.text();

        let second = self.next()?;
        if !is_symbol(second) {
            self.lex.set_string_delimiter(old);
            return Err(self.lex.expecting_tok(T::SYMBOL));
        }
        growth.to_text = self.text();

        self.lex.set_string_delimiter(old);

        while let Some(tok) = self.next_section()? {
            match tok {
                T::type_ => {
                    growth.fromto_type = self.need_one_of(&[T::fix, T::normal, T::soft], "fix|normal|soft")?;
                    self.need_right()?;
                }
                T::rule => self.read_once(&mut growth.rules, tok, Rule::new(T::rule), Self::do_rule)?,
                T::layer_rule => growth.layer_rules.push(self.read(LayerRule::default(), Self::do_layer_rule)?),
                T::net => {
                    if !growth.net_id.is_empty() {
                        return Err(self.lex.unexpected_tok(tok));
                    }
                    growth.net_id = self.need_symbol()?;
                    self.need_right()?;
                }
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    pub fn do_wire(&mut self, growth: &mut Wire) -> PResult<()> {
        while let Some(tok) = self.next_section()? {
            match tok {
                T::net => {
                    growth.net_id = self.need_symbol_or_number()?;
                    self.need_right()?;
                }
                T::turret => {
                    growth.turret = self.need_int()?;
                    self.need_right()?;
                }
                T::type_ => {
                    growth.wire_type = self.need_one_of(&[T::fix, T::route, T::normal, T::protect], "fix|route|normal|protect")?;
                    self.need_right()?;
                }
                T::attr => {
                    growth.attr = self.need_one_of(&[T::test, T::fanout, T::bus, T::jumper], "test|fanout|bus|jumper")?;
                    self.need_right()?;
                }
                T::shield => {
                    growth.shield = self.need_symbol()?;
                    self.need_right()?;
                }
                T::window => growth.windows.push(self.read(Window::default(), Self::do_window)?),
                T::connect => {
                    if growth.connect.is_some() {
                        return Err(self.lex.unexpected_tok(tok));
                    }
                    self.do_connect()?;
                    growth.connect = Some(Connect);
                }
                T::supply => {
                    growth.supply = true;
                    self.need_right()?;
                }
                _ => {
                    if !self.do_shape_descriptor(tok, &mut growth.shape)? {
                        return Err(self.unexpected_cur());
                    }
                }
            }
        }
        Ok(())
    }

    pub fn do_wire_via(&mut self, growth: &mut WireVia) -> PResult<()> {
        growth.padstack_id = self.need_symbol()?;

        let mut tok;
        loop {
            tok = self.next()?;
            if tok != T::NUMBER {
                break;
            }
            let x = self.double()?;

            if self.next()? != T::NUMBER {
                return Err(self.lex.expecting("vertex.y"));
            }
            let y = self.double()?;

            growth.vertexes.push(Point { x, y });
        }

        while tok != T::RIGHT {
            self.expecting_left(tok)?;
            tok = self.next()?;

            match tok {
                T::net => {
                    growth.net_id = self.need_symbol()?;
                    self.need_right()?;
                }
                T::via_number => {
                    if self.next()? != T::NUMBER {
                        return Err(self.lex.expecting("<via#>"));
                    }
                    growth.via_number = self.lex.atoi();
                    self.need_right()?;
                }
                T::type_ => {
                    growth.via_type = self.need_one_of(&[T::fix, T::route, T::normal, T::protect], "fix|route|normal|protect")?;
                    self.need_right()?;
                }
                T::attr => {
                    growth.attr = self.need_one_of(&[T::test, T::fanout, T::jumper, T::virtual_pin], "test|fanout|jumper|virtual_pin")?;

                    if growth.attr == T::virtual_pin {
                        growth.virtual_pin_name = self.need_symbol()?;
                    }

                    self.need_right()?;
                }
                T::contact => {
                    self.lex.need_symbol()?;
                    let mut tok = T::SYMBOL;

                    while is_symbol(tok) {
                        growth.contact_layers.push(self.text());
                        tok = self.next()?;
                    }

                    if tok != T::RIGHT {
                        return Err(self.lex.expecting_tok(T::RIGHT));
                    }
                }
                T::supply => {
                    growth.supply = true;
                    self.need_right()?;
                }
                _ => return Err(self.unexpected_cur()),
            }

            tok = self.next()?;
        }
        Ok(())
    }

    pub fn do_wiring(&mut self, growth: &mut Wiring) -> PResult<()> {
        while let Some(tok) = self.next_section()? {
            match tok {
                T::unit => self.read_once(&mut growth.unit, tok, UnitRes::new(tok), Self::do_unit)?,
                T::resolution => self.read_once(&mut growth.unit, tok, UnitRes::new(tok), Self::do_resolution)?,
                T::wire => growth.wires.push(self.read(Wire::default(), Self::do_wire)?),
                T::via => growth.wire_vias.push(self.read(WireVia::default(), Self::do_wire_via)?),
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    fn do_ancestor(&mut self, growth: &mut Ancestor) -> PResult<()> {
        growth.filename = self.need_symbol()?;

        while let Some(tok) = self.next_section()? {
            match tok {
                T::created_time => {
                    growth.time_stamp = self.read_time()?;
                    self.need_right()?;
                }
                T::comment => {
                    growth.comment = self.need_symbol()?;
                    self.need_right()?;
                }
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    fn do_history(&mut self, growth: &mut History) -> PResult<()> {
        while let Some(tok) = self.next_section()? {
            match tok {
                T::ancestor => growth.ancestors.push(self.read(Ancestor::default(), Self::do_ancestor)?),
                T::self_ => while let Some(tok) = self.next_section()? {
                    match tok {
                        T::created_time => {
                            growth.time_stamp = self.read_time()?;
                            self.need_right()?;
                        }
                        T::comment => {
                            growth.comments.push(self.need_symbol()?);
                            self.need_right()?;
                        }
                        _ => return Err(self.unexpected_cur()),
                    }
                },
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    fn do_session(&mut self, growth: &mut Session) -> PResult<()> {
        let mut full_path = self.need_symbol()?;

        let mut tok;
        loop {
            tok = self.next()?;
            if tok == T::LEFT {
                break;
            }
            if tok == T::EOF {
                return Err(self.lex.unexpected_tok(tok));
            }
            full_path.push(' ');
            full_path.push_str(self.lex.cur_text());
        }

        growth.session_id = full_path;

        loop {
            self.expecting_left(tok)?;
            tok = self.next()?;

            match tok {
                T::base_design => {
                    growth.base_design = self.need_symbol()?;
                    self.need_right()?;
                }
                T::history => self.read_once(&mut growth.history, tok, History::default(), Self::do_history)?,
                T::structure => self.read_once(&mut growth.structure, tok, Structure::default(), Self::do_structure)?,
                T::placement => self.read_once(&mut growth.placement, tok, Placement::default(), Self::do_placement)?,
                T::was_is => self.read_once(&mut growth.was_is, tok, WasIs::default(), Self::do_was_is)?,
                T::routes => self.read_once(&mut growth.route, tok, Route::default(), Self::do_route)?,
                _ => return Err(self.unexpected_cur()),
            }

            tok = self.next()?;
            if tok == T::RIGHT {
                return Ok(());
            }
        }
    }

    fn do_was_is(&mut self, growth: &mut WasIs) -> PResult<()> {
        while let Some(tok) = self.next_section()? {
            match tok {
                T::pins => {
                    self.lex.need_symbol()?;
                    let was = self.read_comp_n_pin()?;

                    self.lex.need_symbol()?;
                    let is = self.read_comp_n_pin()?;

                    growth.pin_pairs.push(PinPair { was, is });

                    self.need_right()?;
                }
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    fn do_route(&mut self, growth: &mut Route) -> PResult<()> {
        while let Some(tok) = self.next_section()? {
            match tok {
                T::resolution => self.read_once(&mut growth.resolution, tok, UnitRes::new(tok), Self::do_resolution)?,
                T::parser => {
                    growth.parser = Some(self.read(Parser::new(), Self::do_parser)?);
                }
                T::structure_out => self.read_once(&mut growth.structure_out, tok, StructureOut::default(), Self::do_structure_out)?,
                T::library_out => self.read_once(&mut growth.library, tok, Library::new(tok), Self::do_library)?,
                T::network_out => while let Some(tok) = self.next_section()? {
                    if tok != T::net && !(tok == T::SYMBOL && self.lex.cur_text() == "Net") {
                        return Err(self.unexpected_cur());
                    }

                    growth.net_outs.push(self.read(NetOut::default(), Self::do_net_out)?);
                },
                T::test_points => {
                    if self.next()? != T::RIGHT {
                        return Err(self.unexpected_cur());
                    }
                }
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    fn do_net_out(&mut self, growth: &mut NetOut) -> PResult<()> {
        growth.net_id = self.need_symbol_or_number()?;

        while let Some(tok) = self.next_section()? {
            match tok {
                T::net_number => {
                    growth.net_number = self.need_int()?;
                    self.need_right()?;
                }
                T::rule => self.read_once(&mut growth.rules, tok, Rule::new(tok), Self::do_rule)?,
                T::wire => growth.wires.push(self.read(Wire::default(), Self::do_wire)?),
                T::via => growth.wire_vias.push(self.read(WireVia::default(), Self::do_wire_via)?),
                T::supply_pin => growth.supply_pins.push(self.read(SupplyPin::default(), Self::do_supply_pin)?),
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    fn do_supply_pin(&mut self, growth: &mut SupplyPin) -> PResult<()> {
        growth.net_id = self.need_symbol()?;

        loop {
            let tok = self.next()?;
            if tok == T::RIGHT {
                return Ok(());
            }

            if is_symbol(tok) {
                let pin_ref = self.read_comp_n_pin()?;
                growth.pin_refs.push(pin_ref);
            } else if tok == T::LEFT {
                let tok = self.next()?;

                if tok != T::net {
                    return Err(self.lex.expecting_tok(T::net));
                }

                growth.net_id = self.text();
                self.need_right()?;
            } else {
                return Err(self.unexpected_cur());
            }
        }
    }
}
