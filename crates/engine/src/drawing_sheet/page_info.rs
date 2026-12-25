// Port of KiCad 10.0.8 common/page_info.cpp and include/page_info.h.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageSizeType {
    A5,
    A4,
    A3,
    A2,
    A1,
    A0,
    A,
    B,
    C,
    D,
    E,
    Gerber,
    UsLetter,
    UsLegal,
    UsLedger,
    User,
}

const NAMES: [(PageSizeType, &str); 16] = [
    (PageSizeType::A5, "A5"),
    (PageSizeType::A4, "A4"),
    (PageSizeType::A3, "A3"),
    (PageSizeType::A2, "A2"),
    (PageSizeType::A1, "A1"),
    (PageSizeType::A0, "A0"),
    (PageSizeType::A, "A"),
    (PageSizeType::B, "B"),
    (PageSizeType::C, "C"),
    (PageSizeType::D, "D"),
    (PageSizeType::E, "E"),
    (PageSizeType::Gerber, "GERBER"),
    (PageSizeType::UsLetter, "USLetter"),
    (PageSizeType::UsLegal, "USLegal"),
    (PageSizeType::UsLedger, "USLedger"),
    (PageSizeType::User, "User"),
];

impl PageSizeType {
    pub fn name(self) -> &'static str {
        NAMES.iter().find(|(kind, _)| *kind == self).expect("every type has a name").1
    }

    pub fn names() -> Vec<&'static str> {
        NAMES.iter().map(|(_, name)| *name).collect()
    }

    pub fn from_name(name: &str) -> Option<PageSizeType> {
        NAMES.iter().find(|(_, candidate)| candidate.eq_ignore_ascii_case(name)).map(|(kind, _)| *kind)
    }

    fn landscape_size_mils(self) -> Option<(f64, f64)> {
        let mm = |x: f64, y: f64| (mm_to_mils(x), mm_to_mils(y));
        Some(match self {
            PageSizeType::A5 => mm(210.0, 148.0),
            PageSizeType::A4 => mm(297.0, 210.0),
            PageSizeType::A3 => mm(420.0, 297.0),
            PageSizeType::A2 => mm(594.0, 420.0),
            PageSizeType::A1 => mm(841.0, 594.0),
            PageSizeType::A0 => mm(1189.0, 841.0),
            PageSizeType::A | PageSizeType::UsLetter => (11000.0, 8500.0),
            PageSizeType::B | PageSizeType::UsLedger => (17000.0, 11000.0),
            PageSizeType::C => (22000.0, 17000.0),
            PageSizeType::D => (34000.0, 22000.0),
            PageSizeType::E => (44000.0, 34000.0),
            PageSizeType::Gerber => (32000.0, 32000.0),
            PageSizeType::UsLegal => (14000.0, 8500.0),
            PageSizeType::User => return None,
        })
    }
}

fn mm_to_mils(mm: f64) -> f64 {
    (mm * 1000.0 / 25.4).round()
}

pub const DEFAULT_USER_SIZE_MILS: (f64, f64) = (17000.0, 11000.0);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageInfo {
    pub page_type: PageSizeType,
    pub width_mils: f64,
    pub height_mils: f64,
    pub portrait: bool,
}

fn clamp_size(mils: f64) -> f64 {
    mils.max(10.0)
}

impl Default for PageInfo {
    fn default() -> PageInfo {
        PageInfo::standard(PageSizeType::A4, false)
    }
}

impl PageInfo {
    pub fn with_user_size(page_type: PageSizeType) -> PageInfo {
        let (width_mils, height_mils) = DEFAULT_USER_SIZE_MILS;
        PageInfo { page_type, width_mils, height_mils, portrait: false }
    }

    pub fn new(page_type: PageSizeType, portrait: bool, user_size_mils: (f64, f64)) -> PageInfo {
        let (width_mils, height_mils) = page_type.landscape_size_mils().unwrap_or(user_size_mils);
        let mut page = PageInfo { page_type, width_mils, height_mils, portrait: height_mils > width_mils };
        if portrait {
            std::mem::swap(&mut page.width_mils, &mut page.height_mils);
            page.portrait = page.height_mils > page.width_mils;
        }
        page
    }

    pub fn standard(page_type: PageSizeType, portrait: bool) -> PageInfo {
        PageInfo::new(page_type, portrait, DEFAULT_USER_SIZE_MILS)
    }

    pub fn from_name(name: &str) -> Option<PageInfo> {
        PageSizeType::from_name(name).map(|page_type| PageInfo::standard(page_type, false))
    }

    pub fn from_stored(page: &PageInfo) -> PageInfo {
        if page.is_custom() {
            PageInfo::new(page.page_type, false, (page.width_mils, page.height_mils))
        } else {
            PageInfo::standard(page.page_type, page.portrait)
        }
    }

    pub fn set_user_size_mm(&mut self, width: f64, height: f64) {
        self.width_mils = width * 1000.0 / 25.4;
        self.height_mils = height * 1000.0 / 25.4;
        self.portrait = self.height_mils > self.width_mils;
    }

    pub fn set_portrait(&mut self, portrait: bool) {
        if self.portrait != portrait {
            std::mem::swap(&mut self.width_mils, &mut self.height_mils);
            self.portrait = portrait;
        }
    }

    pub fn set_width_mils(&mut self, width_mils: f64) {
        if self.width_mils != width_mils {
            self.width_mils = clamp_size(width_mils);
            self.page_type = PageSizeType::User;
            self.portrait = self.height_mils > self.width_mils;
        }
    }

    pub fn set_height_mils(&mut self, height_mils: f64) {
        if self.height_mils != height_mils {
            self.height_mils = clamp_size(height_mils);
            self.page_type = PageSizeType::User;
            self.portrait = self.height_mils > self.width_mils;
        }
    }

    pub fn is_custom(&self) -> bool {
        self.page_type == PageSizeType::User
    }

    pub fn is_default(&self) -> bool {
        self.page_type == PageSizeType::A3 && !self.portrait
    }

    pub fn type_as_string(&self) -> &'static str {
        self.page_type.name()
    }

    pub fn width_mm(&self) -> f64 {
        self.width_mils * 25.4 / 1000.0
    }

    pub fn height_mm(&self) -> f64 {
        self.height_mils * 25.4 / 1000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_pages_take_the_given_size_and_clamp() {
        let page = PageInfo::new(PageSizeType::User, false, (5000.0, 7000.0));
        assert!(page.is_custom() && page.portrait);
        let mut page = PageInfo::standard(PageSizeType::A4, false);
        page.set_width_mils(5.0);
        assert_eq!((page.page_type, page.width_mils), (PageSizeType::User, 10.0));
    }
}
