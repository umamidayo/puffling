use crate::ids::new_id;
use crate::model::{Column, Entry, Settings};

/// Starting set of priorities and types for a new board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Preset {
    #[default]
    Software,
    Personal,
    Simple,
}

/// (name, color, icon) rows of a preset list.
type Rows = &'static [(&'static str, &'static str, Option<&'static str>)];

fn entries(list: Rows) -> Vec<Entry> {
    list.iter()
        .map(|(name, color, icon)| Entry {
            id: new_id(),
            name: name.to_string(),
            color: color.to_string(),
            icon: icon.map(|i| format!("builtin:{i}")),
        })
        .collect()
}

impl Preset {
    /// Fresh ids on every call.
    pub fn settings(self) -> Settings {
        let (pris, types): (Rows, Rows) = match self {
            Preset::Software => (
                &[("Urgent", "red", None), ("High", "orange", None), ("Medium", "yellow", None), ("Low", "blue", None)],
                &[
                    ("Task", "slate", Some("diamond")),
                    ("Feature", "violet", Some("sparkles")),
                    ("Bug", "red", Some("bug")),
                    ("Docs", "cyan", Some("pencil")),
                    ("Research", "yellow", Some("search")),
                ],
            ),
            Preset::Personal => (
                &[("Today", "red", None), ("This week", "yellow", None), ("Someday", "slate", None)],
                &[("Errand", "green", Some("house")), ("Bill", "orange", Some("mail")), ("Idea", "violet", Some("lightbulb"))],
            ),
            Preset::Simple => (&[("High", "red", None), ("Low", "blue", None)], &[]),
        };
        Settings { priorities: entries(pris), types: entries(types), tags: Vec::new() }
    }
}

/// What a new board can start as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Template {
    Empty,
    #[default]
    Simple,
    Bugs,
    Week,
    Ideas,
}

impl Template {
    pub const ALL: [Template; 5] = [Template::Empty, Template::Simple, Template::Bugs, Template::Week, Template::Ideas];

    pub fn name(self) -> &'static str {
        match self {
            Template::Empty => "Empty board",
            Template::Simple => "Simple board",
            Template::Bugs => "Bug list",
            Template::Week => "Week plan",
            Template::Ideas => "Ideas",
        }
    }

    /// What its types and priorities are.
    pub fn preset(self) -> Preset {
        match self {
            Template::Empty | Template::Simple | Template::Bugs => Preset::Software,
            Template::Week => Preset::Personal,
            Template::Ideas => Preset::Simple,
        }
    }

    /// (name, color); the last column is where finished cards go.
    pub fn columns(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Template::Empty => &[],
            Template::Simple => &[("To do", "blue"), ("Doing", "yellow"), ("Done", "green")],
            Template::Bugs => &[("New", "red"), ("Fixing", "yellow"), ("Fixed", "green")],
            Template::Week => &[("Mon", "violet"), ("Tue", "blue"), ("Wed", "cyan"), ("Thu", "yellow"), ("Fri", "orange"), ("Done", "green")],
            Template::Ideas => &[("Maybe", "pink"), ("Next", "violet"), ("Building", "yellow"), ("Done", "green")],
        }
    }
}

/// Columns a new board starts with.
pub fn default_columns() -> Vec<Column> {
    columns(Template::Simple)
}

/// Fresh ids on every call.
pub fn columns(t: Template) -> Vec<Column> {
    t.columns()
        .iter()
        .map(|(name, color)| Column {
            id: new_id(),
            name: name.to_string(),
            color: color.to_string(),
            icon: None,
            wip_limit: None,
            cards: Vec::new(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Entry;

    #[test]
    fn software_preset_matches_spec() {
        let s = Preset::Software.settings();
        let n = |v: &Vec<Entry>| v.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        assert_eq!(n(&s.priorities), ["Urgent", "High", "Medium", "Low"]);
        assert_eq!(n(&s.types), ["Task", "Feature", "Bug", "Docs", "Research"]);
        assert!(s.tags.is_empty());
        assert_eq!(s.types[2].icon.as_deref(), Some("builtin:bug"));
    }

    #[test]
    fn personal_and_simple_presets() {
        let p = Preset::Personal.settings();
        assert_eq!(p.priorities.iter().map(|e| &*e.name).collect::<Vec<_>>(), ["Today", "This week", "Someday"]);
        assert_eq!(p.types.iter().map(|e| &*e.name).collect::<Vec<_>>(), ["Errand", "Bill", "Idea"]);
        let s = Preset::Simple.settings();
        assert_eq!(s.priorities.len(), 2);
        assert!(s.types.is_empty());
    }

    #[test]
    fn default_columns_are_todo_doing_done() {
        assert_eq!(default_columns().iter().map(|c| &*c.name).collect::<Vec<_>>(), ["To do", "Doing", "Done"]);
    }
}
