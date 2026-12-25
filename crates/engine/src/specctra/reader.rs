// Port of KiCad 10.0.8 pcbnew/specctra_import_export/specctra.cpp: SPECCTRA_DB::LoadPCB, LoadSESSION, and the do* readers from PCB to PLACEMENT, PADSTACK, SHAPE, IMAGE, PIN, LIBRARY.

use super::lexer::{is_symbol, Lexer};
use super::library::{Image, Library, Padstack, Pin, Shape};
use super::model::*;
use super::placement::{Component, Place, Placement};
use super::tokens::T;
use super::{ParseError, Pcb};

pub type PResult<V> = Result<V, ParseError>;

pub struct Reader<'a> {
    pub lex: Lexer<'a>,
    pub quote_char: String,
}

impl<'a> Reader<'a> {
    pub fn new(src: &'a str) -> Reader<'a> {
        Reader { lex: Lexer::new(src), quote_char: "\"".to_string() }
    }

    pub fn next(&mut self) -> PResult<T> {
        self.lex.next_tok()
    }

    pub fn text(&self) -> String {
        self.lex.cur_text().to_string()
    }

    pub fn double(&self) -> PResult<f64> {
        self.lex.parse_double()
    }

    pub fn need_number(&mut self) -> PResult<f64> {
        self.need_tok(T::NUMBER)?;
        self.double()
    }

    pub fn need_int(&mut self) -> PResult<i32> {
        self.need_tok(T::NUMBER)?;
        Ok(self.lex.atoi())
    }

    pub fn need_tok(&mut self, wanted: T) -> PResult<()> {
        if self.next()? != wanted {
            return Err(self.lex.expecting_tok(wanted));
        }
        Ok(())
    }

    pub fn need_one_of(&mut self, wanted: &[T], names: &str) -> PResult<T> {
        let tok = self.next()?;
        if !wanted.contains(&tok) {
            return Err(self.lex.expecting(names));
        }
        Ok(tok)
    }

    pub fn next_section(&mut self) -> PResult<Option<T>> {
        let tok = self.next()?;
        if tok == T::RIGHT {
            return Ok(None);
        }
        self.expecting_left(tok)?;
        self.next().map(Some)
    }

    pub fn read<V>(&mut self, mut growth: V, read: fn(&mut Self, &mut V) -> PResult<()>) -> PResult<V> {
        read(self, &mut growth)?;
        Ok(growth)
    }

    pub fn read_once<V>(&mut self, slot: &mut Option<V>, tok: T, growth: V, read: fn(&mut Self, &mut V) -> PResult<()>) -> PResult<()> {
        if slot.is_some() {
            return Err(self.lex.unexpected_tok(tok));
        }
        *slot = Some(self.read(growth, read)?);
        Ok(())
    }

    pub fn need_right(&mut self) -> PResult<()> {
        self.lex.need_right()
    }

    pub fn need_symbol(&mut self) -> PResult<String> {
        self.lex.need_symbol()?;
        Ok(self.text())
    }

    pub fn need_symbol_or_number(&mut self) -> PResult<String> {
        self.lex.need_symbol_or_number()?;
        Ok(self.text())
    }

    pub fn expecting_left(&self, tok: T) -> PResult<()> {
        if tok != T::LEFT {
            return Err(self.lex.expecting_tok(T::LEFT));
        }
        Ok(())
    }

    pub fn unexpected_cur(&self) -> ParseError {
        self.lex.unexpected(self.lex.cur_text())
    }

    pub fn on_off(&mut self) -> PResult<bool> {
        Ok(self.on_off_token()? == T::on)
    }

    pub fn load_pcb(&mut self) -> PResult<Pcb> {
        self.need_tok(T::LEFT)?;
        self.need_tok(T::pcb)?;
        self.read(Pcb::new(), Self::do_pcb)
    }

    fn do_pcb(&mut self, growth: &mut Pcb) -> PResult<()> {
        growth.pcbname = self.need_symbol()?;

        while let Some(tok) = self.next_section()? {
            match tok {
                T::parser => self.read_once(&mut growth.parser, tok, Parser::new(), Self::do_parser)?,
                T::unit => self.read_once(&mut growth.unit, tok, UnitRes::new(tok), Self::do_unit)?,
                T::resolution => self.read_once(&mut growth.resolution, tok, UnitRes::new(tok), Self::do_resolution)?,
                T::structure => self.read_once(&mut growth.structure, tok, Structure::default(), Self::do_structure)?,
                T::placement => self.read_once(&mut growth.placement, tok, Placement::default(), Self::do_placement)?,
                T::library => self.read_once(&mut growth.library, tok, Library::new(T::library), Self::do_library)?,
                T::network => self.read_once(&mut growth.network, tok, super::network::Network::default(), Self::do_network)?,
                T::wiring => self.read_once(&mut growth.wiring, tok, super::network::Wiring::default(), Self::do_wiring)?,
                _ => return Err(self.unexpected_cur()),
            }
        }

        self.need_tok(T::EOF)?;
        Ok(())
    }

    pub fn do_parser(&mut self, growth: &mut Parser) -> PResult<()> {
        while let Some(tok) = self.next_section()? {
            match tok {
                T::STRING_QUOTE => {
                    self.need_tok(T::QUOTE_DEF)?;
                    let quote = self.text();
                    self.lex.set_string_delimiter(quote.as_bytes()[0]);
                    growth.string_quote = quote.chars().next().expect("a quote definition is one character");
                    self.quote_char = quote;
                    self.need_right()?;
                }
                T::space_in_quoted_tokens => {
                    let on = self.on_off()?;
                    self.lex.set_space_in_quoted_tokens(on);
                    growth.space_in_quoted_tokens = on;
                    self.need_right()?;
                }
                T::host_cad => {
                    growth.host_cad = self.need_symbol()?;
                    self.need_right()?;
                }
                T::host_version => {
                    growth.host_version = self.need_symbol_or_number()?;
                    self.need_right()?;
                }
                T::constant => {
                    let const1 = self.need_symbol_or_number()?;
                    let const2 = self.need_symbol_or_number()?;
                    self.need_right()?;
                    growth.constants.push(const1);
                    growth.constants.push(const2);
                }
                T::write_resolution => loop {
                    let tok = self.next()?;
                    if tok == T::RIGHT {
                        break;
                    }
                    if tok != T::SYMBOL {
                        return Err(self.lex.expecting_tok(T::SYMBOL));
                    }
                    self.need_tok(T::NUMBER)?;
                },
                T::routes_include => loop {
                    let tok = self.next()?;
                    match tok {
                        T::RIGHT => break,
                        T::testpoint => growth.routes_include_testpoint = true,
                        T::guide => growth.routes_include_guides = true,
                        T::image_conductor => growth.routes_include_image_conductor = true,
                        _ => return Err(self.lex.expecting("testpoint|guides|image_conductor")),
                    }
                },
                T::wires_include => {
                    self.need_tok(T::testpoint)?;
                    growth.routes_include_testpoint = true;
                    self.need_right()?;
                }
                T::case_sensitive => {
                    growth.case_sensitive = self.on_off()?;
                    self.need_right()?;
                }
                T::via_rotate_first => {
                    growth.via_rotate_first = self.on_off()?;
                    self.need_right()?;
                }
                T::generated_by_freeroute => {
                    growth.generated_by_freeroute = true;
                    self.need_right()?;
                }
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    pub fn do_resolution(&mut self, growth: &mut UnitRes) -> PResult<()> {
        self.next()?;
        growth.units = match self.lex.cur_text().to_lowercase().as_str() {
            "inch" => T::inch,
            "mil" => T::mil,
            "cm" => T::cm,
            "mm" => T::mm,
            "um" => T::um,
            _ => return Err(self.lex.expecting("inch|mil|cm|mm|um")),
        };

        growth.value = self.need_int()?;
        self.need_right()
    }

    pub fn do_unit(&mut self, growth: &mut UnitRes) -> PResult<()> {
        let tok = self.next()?;
        match tok {
            T::inch | T::mil | T::cm | T::mm | T::um => growth.units = tok,
            _ => return Err(self.lex.expecting("inch|mil|cm|mm|um")),
        }
        self.need_right()
    }

    fn do_specctra_layer_pair(&mut self, growth: &mut SpecctraLayerPair) -> PResult<()> {
        growth.layer_id0 = self.need_symbol()?;
        growth.layer_id1 = self.need_symbol()?;
        growth.layer_weight = self.need_number()?;
        self.need_right()
    }

    fn do_layer_noise_weight(&mut self, growth: &mut LayerNoiseWeight) -> PResult<()> {
        loop {
            let tok = self.next()?;
            if tok == T::RIGHT {
                return Ok(());
            }
            self.expecting_left(tok)?;
            self.need_tok(T::layer_pair)?;
            growth.layer_pairs.push(self.read(SpecctraLayerPair::default(), Self::do_specctra_layer_pair)?);
        }
    }

    pub fn do_structure(&mut self, growth: &mut Structure) -> PResult<()> {
        while let Some(tok) = self.next_section()? {
            match tok {
                T::unit => self.read_once(&mut growth.unit, tok, UnitRes::new(tok), Self::do_unit)?,
                T::resolution => self.read_once(&mut growth.unit, tok, UnitRes::new(tok), Self::do_resolution)?,
                T::layer_noise_weight => self.read_once(&mut growth.layer_noise_weight, tok, LayerNoiseWeight::default(), Self::do_layer_noise_weight)?,
                T::boundary if growth.boundary.is_none() => growth.boundary = Some(self.read(Boundary::new(T::boundary), Self::do_boundary)?),
                T::place_boundary | T::boundary => {
                    self.read_once(&mut growth.place_boundary, tok, Boundary::new(T::place_boundary), Self::do_boundary)?;
                }
                T::plane => growth.planes.push(self.read(Keepout::new(T::plane), Self::do_keepout)?),
                T::region => growth.regions.push(self.read(Region::default(), Self::do_region)?),
                T::snap_angle => growth.kids.push(self.read(StringProp { kind: T::snap_angle, value: String::new() }, Self::do_stringprop)?),
                T::via => self.read_once(&mut growth.via, tok, Via::default(), Self::do_via)?,
                T::control => self.read_once(&mut growth.control, tok, Control::default(), Self::do_control)?,
                T::layer => growth.layers.push(self.read(Layer::default(), Self::do_layer)?),
                T::rule => self.read_once(&mut growth.rules, tok, Rule::new(T::rule), Self::do_rule)?,
                T::place_rule => self.read_once(&mut growth.place_rules, tok, Rule::new(T::place_rule), Self::do_rule)?,
                T::keepout | T::place_keepout | T::via_keepout | T::wire_keepout | T::bend_keepout | T::elongate_keepout => growth.keepouts.push(self.read(Keepout::new(tok), Self::do_keepout)?),
                T::grid => growth.grids.push(self.read(Grid::default(), Self::do_grid)?),
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    pub fn do_structure_out(&mut self, growth: &mut StructureOut) -> PResult<()> {
        while let Some(tok) = self.next_section()? {
            match tok {
                T::layer => growth.layers.push(self.read(Layer::default(), Self::do_layer)?),
                T::rule => self.read_once(&mut growth.rules, tok, Rule::new(T::rule), Self::do_rule)?,
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    pub fn do_shape_descriptor(&mut self, tok: T, slot: &mut Option<ShapeDescriptor>) -> PResult<bool> {
        let tok = match tok {
            T::polyline_path => T::path,
            T::rect | T::circle | T::path | T::polygon | T::qarc => tok,
            _ => return Ok(false),
        };
        if slot.is_some() {
            return Err(self.lex.unexpected_tok(tok));
        }
        *slot = Some(self.read_shape_descriptor(tok)?);
        Ok(true)
    }

    fn read_shape_descriptor(&mut self, tok: T) -> PResult<ShapeDescriptor> {
        Ok(match tok {
            T::rect => ShapeDescriptor::Rect(self.read(Rectangle::default(), Self::do_rectangle)?),
            T::circle => ShapeDescriptor::Circle(self.read(Circle::default(), Self::do_circle)?),
            T::qarc => ShapeDescriptor::Qarc(self.read(Qarc::default(), Self::do_qarc)?),
            _ => ShapeDescriptor::Path(self.read(Path::new(tok), Self::do_path)?),
        })
    }

    pub fn do_keepout(&mut self, growth: &mut Keepout) -> PResult<()> {
        let mut tok = self.next()?;

        if is_symbol(tok) {
            growth.name = self.text();
            tok = self.next()?;
        }

        self.expecting_left(tok)?;

        while tok != T::RIGHT {
            self.expecting_left(tok)?;
            tok = self.next()?;

            match tok {
                T::sequence_number => {
                    growth.sequence_number = self.need_int()?;
                    self.need_right()?;
                }
                T::rule => self.read_once(&mut growth.rules, tok, Rule::new(T::rule), Self::do_rule)?,
                T::place_rule => self.read_once(&mut growth.place_rules, tok, Rule::new(T::place_rule), Self::do_rule)?,
                T::window => growth.windows.push(self.read(Window::default(), Self::do_window)?),
                _ => {
                    if !self.do_shape_descriptor(tok, &mut growth.shape)? {
                        return Err(self.unexpected_cur());
                    }
                }
            }

            tok = self.next()?;
        }
        Ok(())
    }

    pub fn do_connect(&mut self) -> PResult<()> {
        while let Some(tok) = self.next_section()? {
            match tok {
                T::terminal => loop {
                    let tok = self.next()?;
                    if tok == T::RIGHT || tok == T::EOF {
                        break;
                    }
                },
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    pub fn do_window(&mut self, growth: &mut Window) -> PResult<()> {
        while let Some(tok) = self.next_section()? {
            if !self.do_shape_descriptor(tok, &mut growth.shape)? {
                return Err(self.unexpected_cur());
            }
        }
        Ok(())
    }

    fn do_boundary(&mut self, growth: &mut Boundary) -> PResult<()> {
        let tok = self.next()?;
        self.expecting_left(tok)?;
        let mut tok = self.next()?;

        if tok == T::rect {
            if !growth.paths.is_empty() {
                return Err(self.lex.unexpected("rect when path already encountered"));
            }
            growth.rectangle = Some(self.read(Rectangle::default(), Self::do_rectangle)?);
            self.need_right()?;
        } else if tok == T::path {
            if growth.rectangle.is_some() {
                return Err(self.lex.unexpected("path when rect already encountered"));
            }

            loop {
                if tok != T::path {
                    return Err(self.lex.expecting_tok(T::path));
                }

                growth.paths.push(self.read(Path::new(T::path), Self::do_path)?);

                tok = self.next()?;
                if tok == T::RIGHT {
                    break;
                }
                self.expecting_left(tok)?;
                tok = self.next()?;
            }
        } else {
            return Err(self.lex.expecting("rect|path"));
        }
        Ok(())
    }

    pub fn do_path(&mut self, growth: &mut Path) -> PResult<()> {
        let tok = self.next()?;

        if !is_symbol(tok) && tok != T::NUMBER {
            return Err(self.lex.expecting("layer_id"));
        }

        growth.layer_id = self.text();

        if self.next()? != T::NUMBER {
            return Err(self.lex.expecting("aperture_width"));
        }
        growth.aperture_width = self.double()?;

        let mut tok = self.next()?;

        loop {
            if tok != T::NUMBER {
                return Err(self.lex.expecting_tok(T::NUMBER));
            }
            let x = self.double()?;
            let y = self.need_number()?;
            growth.points.push(Point { x, y });

            tok = self.next()?;
            if tok == T::RIGHT || tok == T::LEFT {
                break;
            }
        }

        if tok == T::LEFT {
            self.need_tok(T::aperture_type)?;
            growth.aperture_type = self.need_one_of(&[T::round, T::square], "round|square")?;
            self.need_right()?;
        }
        Ok(())
    }

    pub fn do_rectangle(&mut self, growth: &mut Rectangle) -> PResult<()> {
        growth.layer_id = self.need_symbol()?;
        growth.point0.x = self.need_number()?;
        growth.point0.y = self.need_number()?;
        growth.point1.x = self.need_number()?;
        growth.point1.y = self.need_number()?;
        self.need_right()
    }

    pub fn do_circle(&mut self, growth: &mut Circle) -> PResult<()> {
        growth.layer_id = self.need_symbol_or_number()?;
        growth.diameter = self.need_number()?;

        let mut tok = self.next()?;

        if tok == T::NUMBER {
            growth.vertex.x = self.double()?;
            growth.vertex.y = self.need_number()?;
            tok = self.next()?;
        }

        if tok != T::RIGHT {
            return Err(self.lex.expecting_tok(T::RIGHT));
        }
        Ok(())
    }

    pub fn do_qarc(&mut self, growth: &mut Qarc) -> PResult<()> {
        growth.layer_id = self.need_symbol()?;
        growth.aperture_width = self.need_number()?;

        for vertex in &mut growth.vertex {
            vertex.x = self.need_number()?;
            vertex.y = self.need_number()?;
        }

        self.need_right()
    }

    pub fn do_stringprop(&mut self, growth: &mut StringProp) -> PResult<()> {
        growth.value = self.need_symbol()?;
        self.need_right()
    }

    pub fn do_tokprop(&mut self, growth: &mut TokProp) -> PResult<()> {
        let tok = self.next()?;

        if !tok.is_keyword() {
            return Err(self.unexpected_cur());
        }

        growth.value = tok;
        self.need_right()
    }

    pub fn do_via(&mut self, growth: &mut Via) -> PResult<()> {
        loop {
            let tok = self.next()?;
            if tok == T::RIGHT {
                return Ok(());
            }

            if tok == T::LEFT {
                self.need_tok(T::spare)?;

                loop {
                    let tok = self.next()?;
                    if tok == T::RIGHT {
                        break;
                    }
                    if !is_symbol(tok) {
                        return Err(self.lex.expecting_tok(T::SYMBOL));
                    }
                    growth.spares.push(self.text());
                }
            } else if is_symbol(tok) {
                growth.padstacks.push(self.text());
            } else {
                return Err(self.unexpected_cur());
            }
        }
    }

    pub fn do_control(&mut self, growth: &mut Control) -> PResult<()> {
        while let Some(tok) = self.next_section()? {
            match tok {
                T::via_at_smd => {
                    growth.via_at_smd = self.on_off()?;
                    self.need_right()?;
                }
                T::off_grid
                | T::route_to_fanout_only
                | T::force_to_terminal_point
                | T::same_net_checking
                | T::checking_trim_by_pin
                | T::noise_calculation
                | T::noise_accumulation
                | T::include_pins_in_crosstalk
                | T::bbv_ctr2ctr
                | T::average_pair_length
                | T::crosstalk_model
                | T::roundoff_rotation
                | T::microvia
                | T::reroute_order_viols => growth.kids.push(self.read(TokProp { kind: tok, value: T::NONE }, Self::do_tokprop)?),
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    pub fn do_properties(&mut self, growth: &mut Vec<Property>) -> PResult<()> {
        loop {
            let tok = self.next()?;
            if tok == T::RIGHT {
                return Ok(());
            }
            self.expecting_left(tok)?;

            let name = self.need_symbol_or_number()?;
            let value = self.need_symbol_or_number()?;
            growth.push(Property { name, value });

            self.need_right()?;
        }
    }

    pub fn do_layer(&mut self, growth: &mut Layer) -> PResult<()> {
        let tok = self.next()?;

        if !is_symbol(tok) {
            return Err(self.lex.expecting_tok(T::SYMBOL));
        }

        growth.name = self.text();

        while let Some(tok) = self.next_section()? {
            match tok {
                T::type_ => {
                    growth.layer_type = self.need_one_of(&[T::signal, T::power, T::mixed, T::jumper], "signal|power|mixed|jumper")?;
                    self.need_right()?;
                }
                T::rule => {
                    growth.rules = Some(self.read(Rule::new(T::rule), Self::do_rule)?);
                }
                T::property => self.do_properties(&mut growth.properties)?,
                T::direction => {
                    let tok = self.next()?;

                    match tok {
                        T::horizontal | T::vertical | T::orthogonal | T::positive_diagonal | T::negative_diagonal | T::diagonal | T::off => {
                            growth.direction = tok;
                        }
                        _ => match self.lex.cur_text() {
                            "hori" => growth.direction = T::horizontal,
                            "vert" => growth.direction = T::vertical,
                            _ => {
                                return Err(self.lex.expecting(
                                    "horizontal|vertical|orthogonal|positive_diagonal|negative_diagonal|diagonal|off",
                                ))
                            }
                        },
                    }

                    self.need_right()?;
                }
                T::cost => {
                    let tok = self.next()?;

                    match tok {
                        T::forbidden | T::high | T::medium | T::low | T::free => growth.cost = tok.dsn_code(),
                        T::NUMBER => growth.cost = -self.lex.atoi(),
                        _ => return Err(self.lex.expecting("forbidden|high|medium|low|free|<positive_integer>|-1")),
                    }

                    let mut tok = self.next()?;

                    if tok == T::LEFT {
                        if self.next()? != T::type_ {
                            return Err(self.unexpected_cur());
                        }

                        let kind = self.next()?;
                        if kind != T::length && kind != T::way {
                            return Err(self.lex.expecting("length|way"));
                        }
                        growth.cost_type = kind;
                        self.need_right()?;
                        tok = self.next()?;
                    }

                    if tok != T::RIGHT {
                        return Err(self.lex.expecting_tok(T::RIGHT));
                    }
                }
                T::use_net => loop {
                    let tok = self.next()?;
                    if tok == T::RIGHT {
                        break;
                    }
                    if !is_symbol(tok) {
                        return Err(self.lex.expecting_tok(T::SYMBOL));
                    }
                    growth.use_net.push(self.text());
                },
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    pub fn do_rule(&mut self, growth: &mut Rule) -> PResult<()> {
        let mut builder = String::new();
        let mut bracket_nesting = 1;
        let mut tok = T::NONE;

        while bracket_nesting != 0 && tok != T::EOF {
            tok = self.next()?;

            if tok == T::LEFT {
                bracket_nesting += 1;
            } else if tok == T::RIGHT {
                bracket_nesting -= 1;
            }

            if bracket_nesting >= 1 {
                if self.lex.prev_tok() != T::LEFT && tok != T::RIGHT && (tok != T::LEFT || bracket_nesting > 2) {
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

            if bracket_nesting == 1 {
                growth.rules.push(std::mem::take(&mut builder));
            }
        }

        if tok == T::EOF {
            return Err(self.lex.unexpected_tok(T::EOF));
        }
        Ok(())
    }

    pub fn do_region(&mut self, growth: &mut Region) -> PResult<()> {
        let mut tok = self.next()?;

        if is_symbol(tok) {
            growth.region_id = self.text();
            tok = self.next()?;
        }

        loop {
            self.expecting_left(tok)?;
            tok = self.next()?;

            match tok {
                T::rect => self.read_once(&mut growth.rectangle, tok, Rectangle::default(), Self::do_rectangle)?,
                T::polygon => self.read_once(&mut growth.polygon, tok, Path::new(T::polygon), Self::do_path)?,
                T::region_net | T::region_class => {
                    growth.kids.push(RegionKid::StringProp(self.read(StringProp { kind: tok, value: String::new() }, Self::do_stringprop)?));
                }
                T::region_class_class => {
                    growth.kids.push(RegionKid::ClassClass(self.read(ClassClass::new(tok), Self::do_class_class)?));
                }
                T::rule => self.read_once(&mut growth.rules, tok, Rule::new(T::rule), Self::do_rule)?,
                _ => return Err(self.unexpected_cur()),
            }

            tok = self.next()?;

            if tok == T::RIGHT {
                if growth.rules.is_none() {
                    return Err(self.lex.expecting_tok(T::rule));
                }
                return Ok(());
            }
        }
    }

    pub fn do_class_class(&mut self, growth: &mut ClassClass) -> PResult<()> {
        let tok = self.next()?;
        self.expecting_left(tok)?;

        loop {
            let tok = self.next()?;
            if tok == T::RIGHT {
                return Ok(());
            }

            match tok {
                T::classes => self.read_once(&mut growth.classes, tok, Classes::default(), Self::do_classes)?,
                T::rule => {
                    if growth.kind == T::region_class_class {
                        return Err(self.lex.unexpected_tok(tok));
                    }
                    growth.kids.push(ClassClassKid::Rule(self.read(Rule::new(T::rule), Self::do_rule)?));
                }
                T::layer_rule => {
                    if growth.kind == T::region_class_class {
                        return Err(self.lex.unexpected_tok(tok));
                    }
                    growth.kids.push(ClassClassKid::LayerRule(self.read(LayerRule::default(), Self::do_layer_rule)?));
                }
                _ => return Err(self.lex.unexpected_tok(tok)),
            }
        }
    }

    fn do_classes(&mut self, growth: &mut Classes) -> PResult<()> {
        let tok = self.next()?;

        if !is_symbol(tok) {
            return Err(self.lex.expecting("class_id"));
        }

        growth.class_ids.push(self.text());

        loop {
            let tok = self.next()?;

            if !is_symbol(tok) {
                return Err(self.lex.expecting("class_id"));
            }

            growth.class_ids.push(self.text());

            if self.next()? == T::RIGHT {
                return Ok(());
            }
        }
    }

    fn do_grid(&mut self, growth: &mut Grid) -> PResult<()> {
        let tok = self.next()?;

        match tok {
            T::via | T::wire | T::via_keepout | T::snap | T::place => {
                growth.grid_type = tok;
                growth.dimension = self.need_number()?;
                let mut tok = self.next()?;

                if tok == T::LEFT {
                    loop {
                        tok = self.next()?;
                        if tok == T::RIGHT {
                            break;
                        }
                        if tok == T::EOF {
                            return Err(self.lex.unexpected_tok(tok));
                        }

                        if tok == T::direction {
                            if growth.grid_type == T::place {
                                return Err(self.lex.unexpected_tok(tok));
                            }
                            tok = self.next()?;
                            if tok != T::x && tok != T::y {
                                return Err(self.unexpected_cur());
                            }
                            growth.direction = tok;
                            self.need_right()?;
                        } else if tok == T::offset {
                            if growth.grid_type == T::place {
                                return Err(self.lex.unexpected_tok(tok));
                            }
                            growth.offset = self.need_number()?;
                            self.need_right()?;
                        } else if tok == T::image_type {
                            if growth.grid_type != T::place {
                                return Err(self.lex.unexpected_tok(tok));
                            }
                            tok = self.next()?;
                            if tok != T::smd && tok != T::pin {
                                return Err(self.unexpected_cur());
                            }
                            growth.image_type = tok;
                            self.need_right()?;
                        }
                    }
                }
                Ok(())
            }
            _ => Err(self.lex.unexpected_tok(tok)),
        }
    }

    pub fn do_layer_rule(&mut self, growth: &mut LayerRule) -> PResult<()> {
        self.lex.need_symbol()?;

        let tok = loop {
            growth.layer_ids.push(self.text());
            let tok = self.next()?;
            if !is_symbol(tok) {
                break tok;
            }
        };

        self.expecting_left(tok)?;

        self.need_tok(T::rule)?;

        growth.rule = Some(self.read(Rule::new(T::rule), Self::do_rule)?);

        self.need_right()
    }

    fn do_place(&mut self, growth: &mut Place) -> PResult<()> {
        let tok = self.next()?;

        if !is_symbol(tok) {
            return Err(self.lex.expecting("component_id"));
        }

        growth.component_id = self.text();

        let tok = self.next()?;

        if tok == T::NUMBER {
            let x = self.double()?;
            let y = self.need_number()?;
            growth.set_vertex(Point { x, y });

            growth.side = self.need_one_of(&[T::front, T::back], "front|back")?;

            if self.next()? != T::NUMBER {
                return Err(self.lex.expecting("rotation"));
            }
            growth.set_rotation(self.double()?);
        }

        while let Some(tok) = self.next_section()? {
            match tok {
                T::mirror => {
                    growth.mirror = self.need_one_of(&[T::x, T::y, T::xy, T::off], "x|y|xy|off")?;
                }
                T::status => {
                    growth.status = self.need_one_of(&[T::added, T::deleted, T::substituted], "added|deleted|substituted")?;
                }
                T::logical_part => {
                    if !growth.logical_part.is_empty() {
                        return Err(self.lex.unexpected_tok(tok));
                    }
                    let tok = self.next()?;
                    if !is_symbol(tok) {
                        return Err(self.lex.expecting("logical_part_id"));
                    }
                    growth.logical_part = self.text();
                }
                T::place_rule => self.read_once(&mut growth.place_rules, tok, Rule::new(T::place_rule), Self::do_rule)?,
                T::property => {
                    if !growth.properties.is_empty() {
                        return Err(self.lex.unexpected_tok(tok));
                    }
                    self.do_properties(&mut growth.properties)?;
                }
                T::lock_type => {
                    growth.lock_type = self.need_one_of(&[T::position, T::gate, T::subgate, T::pin], "position|gate|subgate|pin")?;
                }
                T::rule => {
                    if growth.rules.is_some() || growth.region.is_some() {
                        return Err(self.lex.unexpected_tok(tok));
                    }
                    growth.rules = Some(self.read(Rule::new(T::rule), Self::do_rule)?);
                }
                T::region => {
                    if growth.rules.is_some() || growth.region.is_some() {
                        return Err(self.lex.unexpected_tok(tok));
                    }
                    growth.region = Some(self.read(Region::default(), Self::do_region)?);
                }
                T::pn => {
                    if !growth.part_number.is_empty() {
                        return Err(self.lex.unexpected_tok(tok));
                    }
                    growth.part_number = self.need_symbol_or_number()?;
                    self.need_right()?;
                }
                _ => return Err(self.lex.unexpected_tok(tok)),
            }
        }
        Ok(())
    }

    fn do_component(&mut self, growth: &mut Component) -> PResult<()> {
        let tok = self.next()?;

        if !is_symbol(tok) && tok != T::NUMBER {
            return Err(self.lex.expecting("image_id"));
        }

        growth.image_id = self.text();

        while let Some(tok) = self.next_section()? {
            match tok {
                T::place => growth.places.push(self.read(Place::default(), Self::do_place)?),
                _ => return Err(self.lex.unexpected_tok(tok)),
            }
        }
        Ok(())
    }

    pub fn do_placement(&mut self, growth: &mut Placement) -> PResult<()> {
        loop {
            let tok = self.next()?;
            if tok == T::RIGHT {
                return Ok(());
            }
            if tok == T::EOF {
                return Err(self.lex.unexpected_tok(tok));
            }
            self.expecting_left(tok)?;
            let tok = self.next()?;

            match tok {
                T::unit | T::resolution => {
                    let mut unit = UnitRes::new(tok);
                    if tok == T::resolution {
                        self.do_resolution(&mut unit)?;
                    } else {
                        self.do_unit(&mut unit)?;
                    }
                    growth.unit = Some(unit);
                }
                T::place_control => {
                    self.need_right()?;
                    let tok = self.next()?;
                    if tok != T::flip_style {
                        return Err(self.lex.expecting_tok(T::flip_style));
                    }

                    growth.flip_style = self.need_one_of(&[T::mirror_first, T::rotate_first], "mirror_first|rotate_first")?;

                    self.need_right()?;
                    self.need_right()?;
                }
                T::component => growth.components.push(self.read(Component::default(), Self::do_component)?),
                _ => return Err(self.lex.unexpected_tok(tok)),
            }
        }
    }

    fn do_padstack(&mut self, growth: &mut Padstack) -> PResult<()> {
        let tok = self.next()?;

        if !is_symbol(tok) && tok != T::NUMBER {
            return Err(self.lex.expecting("m_padstack_id"));
        }

        growth.padstack_id = self.text();

        while let Some(tok) = self.next_section()? {
            match tok {
                T::unit => self.read_once(&mut growth.unit, tok, UnitRes::new(tok), Self::do_unit)?,
                T::rotate => {
                    growth.rotate = self.on_off_token()?;
                    self.need_right()?;
                }
                T::absolute => {
                    growth.absolute = self.on_off_token()?;
                    self.need_right()?;
                }
                T::shape => growth.kids.push(self.read(Shape::new(T::shape), Self::do_shape)?),
                T::attach => {
                    growth.attach = self.need_one_of(&[T::off, T::on], "off|on")?;
                    let tok = self.next()?;

                    if tok == T::LEFT {
                        self.need_tok(T::use_via)?;

                        growth.via_id = self.need_symbol()?;

                        self.need_right()?;
                        self.need_right()?;
                    }
                }
                T::rule => self.read_once(&mut growth.rules, tok, Rule::new(T::rule), Self::do_rule)?,
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    fn on_off_token(&mut self) -> PResult<T> {
        self.need_one_of(&[T::on, T::off], "on|off")
    }

    fn do_shape(&mut self, growth: &mut Shape) -> PResult<()> {
        while let Some(mut tok) = self.next_section()? {
            match tok {
                T::polyline_path => tok = T::path,
                T::rect | T::circle | T::path | T::polygon | T::qarc => {}
                _ => {
                    if self.lex.cur_text() == "circ" {
                        tok = T::circle;
                    }
                }
            }
            if matches!(tok, T::rect | T::circle | T::path | T::polygon | T::qarc) && growth.shape.is_some() {
                return Err(self.lex.unexpected_tok(tok));
            }

            match tok {
                T::rect | T::circle | T::path | T::polygon | T::qarc => {
                    growth.shape = Some(self.read_shape_descriptor(tok)?);
                }
                T::connect => {
                    growth.connect = self.on_off_token()?;
                    self.need_right()?;
                }
                T::window => growth.windows.push(self.read(Window::default(), Self::do_window)?),
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    fn do_image(&mut self, growth: &mut Image) -> PResult<()> {
        let tok = self.next()?;

        if !is_symbol(tok) && tok != T::NUMBER {
            return Err(self.lex.expecting("image_id"));
        }

        growth.image_id = self.text();

        while let Some(tok) = self.next_section()? {
            match tok {
                T::unit => self.read_once(&mut growth.unit, tok, UnitRes::new(tok), Self::do_unit)?,
                T::side => {
                    growth.side = self.need_one_of(&[T::front, T::back, T::both], "front|back|both")?;
                    self.need_right()?;
                }
                T::outline => growth.kids.push(self.read(Shape::new(T::outline), Self::do_shape)?),
                T::pin => growth.pins.push(self.read(Pin::default(), Self::do_pin)?),
                T::rule => self.read_once(&mut growth.rules, tok, Rule::new(tok), Self::do_rule)?,
                T::place_rule => self.read_once(&mut growth.place_rules, tok, Rule::new(tok), Self::do_rule)?,
                T::keepout | T::place_keepout | T::via_keepout | T::wire_keepout | T::bend_keepout | T::elongate_keepout => growth.keepouts.push(self.read(Keepout::new(tok), Self::do_keepout)?),
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }

    fn do_pin(&mut self, growth: &mut Pin) -> PResult<()> {
        let tok = self.next()?;

        if !is_symbol(tok) && tok != T::NUMBER {
            return Err(self.lex.expecting("m_padstack_id"));
        }

        growth.padstack_id = self.text();

        loop {
            let tok = self.next()?;
            if tok == T::RIGHT {
                return Ok(());
            }

            if tok == T::LEFT {
                let tok = self.next()?;
                if tok != T::rotate {
                    return Err(self.lex.expecting_tok(T::rotate));
                }

                growth.set_rotation(self.need_number()?);
                self.need_right()?;
            } else {
                if !is_symbol(tok) && tok != T::NUMBER {
                    return Err(self.lex.expecting("pin_id"));
                }

                growth.pin_id = self.text();
                growth.vertex.x = self.need_number()?;
                growth.vertex.y = self.need_number()?;
            }
        }
    }

    pub fn do_library(&mut self, growth: &mut Library) -> PResult<()> {
        while let Some(tok) = self.next_section()? {
            match tok {
                T::unit => self.read_once(&mut growth.unit, tok, UnitRes::new(tok), Self::do_unit)?,
                T::padstack => growth.padstacks.push(self.read(Padstack::default(), Self::do_padstack)?),
                T::image => growth.images.push(self.read(Image::default(), Self::do_image)?),
                _ => return Err(self.unexpected_cur()),
            }
        }
        Ok(())
    }
}
