use std::cmp::Ordering;

const PUNCTUATION_ORDER: &str = "\t\n\u{b}\u{c}\r _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$0123456789";

fn primary(character: char) -> u32 {
    if let Some(index) = PUNCTUATION_ORDER.find(character) {
        return index as u32;
    }
    if character.is_ascii_alphabetic() {
        return 100 + u32::from(character.to_ascii_lowercase() as u8 - b'a');
    }
    1000 + character as u32
}

/// `String.prototype.localeCompare` under the root collation, for the ASCII ids and keys rows
/// carry: punctuation, then digits, then letters case-insensitively, lowercase first on ties.
/// Other characters sort after letters by code point.
pub fn locale_compare(left: &str, right: &str) -> Ordering {
    left.chars()
        .map(primary)
        .cmp(right.chars().map(primary))
        .then_with(|| {
            left.chars()
                .map(|character| character.is_uppercase())
                .cmp(right.chars().map(|character| character.is_uppercase()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_like_the_root_collation() {
        assert_eq!(locale_compare("a", "B"), Ordering::Less);
        assert_eq!(locale_compare("b", "A"), Ordering::Greater);
        assert_eq!(locale_compare("a", "A"), Ordering::Less);
        assert_eq!(locale_compare("thread-1", "thread_1"), Ordering::Greater);
        assert_eq!(locale_compare("9", "a"), Ordering::Less);
        assert_eq!(locale_compare("same", "same"), Ordering::Equal);
        assert_eq!(locale_compare("ab", "abc"), Ordering::Less);
    }
}
