//! Which tools each access level may see and call (spec §8.3).
use crate::prefs::Level;

pub const READ_TOOLS: &[&str] = &["list_boards", "get_board", "get_card", "search_cards", "list_archive", "list_docs", "read_doc", "search_docs"];
pub const DELETE_TOOLS: &[&str] =
    &["delete_card", "delete_column", "delete_board", "delete_doc", "delete_priority", "delete_type", "delete_tag"];

/// Every tool that is neither a read nor a delete is a write tool.
pub fn allowed(level: Level, tool: &str) -> bool {
    match level {
        Level::ReadOnly => READ_TOOLS.contains(&tool),
        Level::Edit => !DELETE_TOOLS.contains(&tool),
        Level::Full => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_level_hides_delete_tools() {
        assert!(allowed(Level::Edit, "move_card"));
        assert!(allowed(Level::Edit, "get_board"));
        assert!(!allowed(Level::Edit, "delete_card"));
    }

    #[test]
    fn read_only_allows_only_reads() {
        assert!(allowed(Level::ReadOnly, "search_cards"));
        assert!(!allowed(Level::ReadOnly, "move_card"));
        assert!(!allowed(Level::ReadOnly, "delete_board"));
        assert!(allowed(Level::Full, "delete_board"));
    }
}
