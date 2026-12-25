// Port of KiCad 10.0.8 the board-file parsers of the page and the title block from pcbnew/pcb_io/kicad_sexpr/pcb_io_kicad_sexpr_parser.cpp.

use crate::drawing_sheet::{PageInfo, PageSizeType, TitleBlock};

use super::lexer::{Result, Tok};
use super::out::{quote, Out};
use super::parser::Parser;
use super::units::format_double2str;

const MIN_PAGE_SIZE_MM: f64 = 25.4;
const MAX_PAGE_SIZE_PCBNEW_MM: f64 = 48000.0 * 0.0254;

impl Parser<'_> {
    pub fn parse_page_info(&mut self) -> Result<PageInfo> {
        self.lx.need_symbol()?;
        let mut page = PageInfo::from_name(self.lx.text())
            .ok_or_else(|| self.lx.error(format!("Page type '{}' is not valid.", self.lx.text())))?;
        if page.page_type == PageSizeType::User {
            let width = self.parse_double("width")?.clamp(MIN_PAGE_SIZE_MM, MAX_PAGE_SIZE_PCBNEW_MM);
            let height = self.parse_double("height")?.clamp(MIN_PAGE_SIZE_MM, MAX_PAGE_SIZE_PCBNEW_MM);
            page.set_width_mils(width * 1000.0 / 25.4);
            page.set_height_mils(height * 1000.0 / 25.4);
        }
        self.next()?;
        if self.is("portrait") {
            page.set_portrait(true);
            self.need_right()?;
        } else if self.lx.cur_tok() != Tok::Right {
            return Err(self.lx.expecting("portrait|)"));
        }
        Ok(page)
    }

    pub fn parse_title_block(&mut self) -> Result<TitleBlock> {
        let mut block = TitleBlock::default();
        while self.next_list()? {
            let slot = if self.is("title") {
                &mut block.title
            } else if self.is("date") {
                &mut block.date
            } else if self.is("rev") {
                &mut block.revision
            } else if self.is("company") {
                &mut block.company
            } else if self.is("comment") {
                let number = self.parse_int("comment")?;
                if !(1..=9).contains(&number) {
                    return Err(self.lx.error(format!("{number} is not a valid title block comment number")));
                }
                &mut block.comments[number as usize - 1]
            } else {
                return Err(self.lx.expecting("title, date, rev, company, or comment"));
            };
            self.lx.next_tok()?;
            *slot = self.lx.text().to_string();
            self.need_right()?;
        }
        Ok(block)
    }
}

impl Out<'_> {
    pub fn format_page_info(&mut self, page: &PageInfo) {
        self.print(&format!("(paper {}", quote(page.type_as_string())));
        if page.page_type == PageSizeType::User {
            self.print(&format!(
                " {} {}",
                format_double2str(page.width_mils * 25.4 / 1000.0),
                format_double2str(page.height_mils * 25.4 / 1000.0)
            ));
        } else if page.portrait {
            self.print(" portrait");
        }
        self.print(")");
    }

    pub fn format_title_block(&mut self, block: &TitleBlock) {
        let texts = [&block.title, &block.date, &block.revision, &block.company].into_iter().chain(block.comments.iter());
        if texts.clone().all(String::is_empty) {
            return;
        }
        self.print("(title_block");
        for (key, value) in [("title", &block.title), ("date", &block.date), ("rev", &block.revision), ("company", &block.company)] {
            if !value.is_empty() {
                self.print(&format!("({key} {})", quote(value)));
            }
        }
        for (index, comment) in block.comments.iter().enumerate() {
            if !comment.is_empty() {
                self.print(&format!("(comment {} {})", index + 1, quote(comment)));
            }
        }
        self.print(")");
    }
}
