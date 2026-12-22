// Port of KiCad 10.0.8 common/rc_item.cpp (RC_TREE_MODEL: rebuildTree, GetValue, PrevMarker, NextMarker).

use crate::geom::V2;
use crate::jobs::{RPT_SEVERITY_EXCLUSION, RPT_SEVERITY_WARNING};
use crate::kiid::Kiid;

pub const TREE_LIMIT: usize = 1000;

#[derive(Debug, Clone, PartialEq)]
pub struct ItemDetail {
    pub id: Kiid,
    pub text: String,
    pub at: V2,
    pub sheet: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MarkerNode {
    pub key: String,
    pub severity: i32,
    pub text: String,
    pub items: Vec<(Kiid, String)>,
    pub comment: Option<String>,
    message: String,
    code_severity: i32,
    normal: i32,
    excluded: bool,
}

impl MarkerNode {
    pub fn new(key: String, severity: i32, code_severity: i32, message: &str) -> MarkerNode {
        let prefix = if severity == RPT_SEVERITY_EXCLUSION {
            if code_severity == RPT_SEVERITY_WARNING { "Excluded warning: " } else { "Excluded error: " }
        } else if severity == RPT_SEVERITY_WARNING {
            "Warning: "
        } else {
            "Error: "
        };
        MarkerNode {
            key,
            severity,
            text: one_line(&format!("{prefix}{message}")),
            items: Vec::new(),
            comment: None,
            message: message.to_string(),
            code_severity,
            normal: if severity == RPT_SEVERITY_EXCLUSION { code_severity } else { severity },
            excluded: false,
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn code_severity(&self) -> i32 {
        self.code_severity
    }

    pub fn is_excluded(&self) -> bool {
        self.excluded
    }

    pub fn set_excluded(&mut self, excluded: bool, comment: &str) -> bool {
        let comment = (excluded && !comment.is_empty()).then(|| one_line(comment));
        if self.excluded == excluded && self.comment == comment {
            return false;
        }
        self.excluded = excluded;
        self.comment = comment;
        self.restyle();
        true
    }

    pub fn set_code_severity(&mut self, code_severity: i32, follows_test: bool) {
        self.code_severity = code_severity;
        if follows_test {
            self.normal = code_severity;
        }
        self.restyle();
    }

    fn restyle(&mut self) {
        let severity = if self.excluded { RPT_SEVERITY_EXCLUSION } else { self.normal };
        self.severity = severity;
        self.text = MarkerNode::new(String::new(), severity, self.code_severity, &self.message).text;
    }

    pub fn add_item(&mut self, uuid: Kiid, description: &str) {
        if uuid != Kiid::NIL {
            self.items.push((uuid, one_line(description)));
        }
    }

    pub fn set_comment(&mut self, excluded: bool, comment: &str) {
        self.excluded = excluded;
        if excluded && !comment.is_empty() {
            self.comment = Some(one_line(comment));
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub title: String,
    pub markers: Vec<MarkerNode>,
}

fn one_line(text: &str) -> String {
    text.replace('\n', " ")
}

pub fn next_marker(count: usize, current: Option<usize>) -> Option<usize> {
    let next = current.map_or(0, |index| index + 1);
    (next < count).then_some(next)
}

pub fn prev_marker(count: usize, current: Option<usize>) -> Option<usize> {
    match current {
        Some(index) => index.checked_sub(1),
        None => count.checked_sub(1),
    }
}

pub fn tab_title(template: &str, count: Option<usize>, overflowed: bool) -> String {
    match count {
        Some(count) => template.replace("%s", &format!("{count}{}", if overflowed { "+" } else { "" })),
        None => template.replace("(%s)", ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::RPT_SEVERITY_ERROR;

    #[test]
    fn navigation_stops_at_both_ends() {
        assert_eq!(next_marker(3, None), Some(0));
        assert_eq!(next_marker(3, Some(1)), Some(2));
        assert_eq!(next_marker(3, Some(2)), None);
        assert_eq!(prev_marker(3, None), Some(2));
        assert_eq!(prev_marker(3, Some(1)), Some(0));
        assert_eq!(prev_marker(3, Some(0)), None);
        assert_eq!(next_marker(0, None), None);
        assert_eq!(prev_marker(0, None), None);
    }

    #[test]
    fn exclusion_changes_the_text_and_goes_back() {
        let mut node = MarkerNode::new("key".into(), RPT_SEVERITY_WARNING, RPT_SEVERITY_WARNING, "Clearance violation");
        assert!(node.set_excluded(true, "checked by hand"));
        assert_eq!((node.severity, node.text.as_str(), node.comment.as_deref()), (RPT_SEVERITY_EXCLUSION, "Excluded warning: Clearance violation", Some("checked by hand")));
        assert!(!node.set_excluded(true, "checked by hand"));
        node.set_code_severity(RPT_SEVERITY_ERROR, true);
        assert_eq!(node.text, "Excluded error: Clearance violation");
        assert!(node.set_excluded(false, ""));
        assert_eq!((node.severity, node.text.as_str(), node.comment.as_deref()), (RPT_SEVERITY_ERROR, "Error: Clearance violation", None));
    }

}
