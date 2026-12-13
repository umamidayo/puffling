const ALPHABET: [char; 36] = [
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i',
    'j', 'k', 'l', 'm', 'n', 'o', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z',
];

/// A new random id: 10 characters from `0-9a-z`.
pub fn new_id() -> String {
    nanoid::nanoid!(10, &ALPHABET)
}

/// Whether an id from someone else can be a folder or file name on any computer. No capitals: Windows doesn't tell
/// them apart.
pub fn is_safe(id: &str) -> bool {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_';
    !id.is_empty() && id.len() <= 64 && id.chars().all(plain) && crate::ops::docs::sanitize_title(id) == id
}

#[cfg(test)]
mod tests {
    #[test]
    fn ids_are_10_lowercase_alnum() {
        let id = super::new_id();
        assert_eq!(id.len(), 10);
        assert!(id.chars().all(|c| c.is_ascii_digit() || c.is_ascii_lowercase()));
    }
}
