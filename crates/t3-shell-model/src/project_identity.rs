pub const PROJECT_ICON_COLORS: [&str; 18] = [
    "gray", "red", "orange", "amber", "yellow", "lime", "green", "emerald", "teal", "cyan", "sky",
    "blue", "indigo", "violet", "purple", "fuchsia", "pink", "rose",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectIdentity {
    pub monogram: String,
    pub color: &'static str,
}

pub fn project_color(project_name: &str) -> &'static str {
    let lowered = project_name.trim().to_lowercase();
    let seed = if lowered.is_empty() {
        "project"
    } else {
        &lowered
    };
    let count = PROJECT_ICON_COLORS.len() as u64;
    let index = seed
        .chars()
        .fold(0u64, |index, glyph| (index * 31 + glyph as u64) % count);
    PROJECT_ICON_COLORS[index as usize]
}

fn single_glyph_script(glyph: char) -> bool {
    matches!(glyph as u32,
        0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
        | 0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF | 0x20000..=0x2FA1F)
}

fn words(name: &str) -> Vec<Vec<char>> {
    let mut words = Vec::new();
    let mut current = Vec::new();
    for glyph in name.trim().chars() {
        if glyph.is_alphanumeric() {
            current.push(glyph);
        } else if !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

fn upper(glyph: char) -> char {
    glyph.to_uppercase().next().unwrap_or(glyph)
}

pub fn project_monogram(project_name: &str) -> String {
    let words = words(project_name);
    let Some(first_word) = words.first() else {
        return "PR".into();
    };
    let first = first_word[0];
    if single_glyph_script(first) {
        return first.to_string();
    }
    let second = first_word[1..]
        .iter()
        .copied()
        .find(char::is_ascii_digit)
        .or_else(|| {
            if words.len() > 1 {
                words.last().map(|word| word[0])
            } else {
                first_word.last().copied()
            }
        })
        .unwrap_or(first);
    format!("{}{}", upper(first), upper(second))
}

pub fn derive_project_identity(project_name: &str) -> ProjectIdentity {
    ProjectIdentity {
        monogram: project_monogram(project_name),
        color: project_color(project_name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monograms_follow_upstream() {
        assert_eq!(project_monogram("t3code-rs"), "T3");
        assert_eq!(project_monogram("upstream"), "UM");
        assert_eq!(project_monogram("my cool app"), "MA");
        assert_eq!(project_monogram("  "), "PR");
        assert_eq!(project_monogram("東京"), "東");
    }

    #[test]
    fn colors_hash_the_lowercased_name() {
        assert_eq!(project_color("t3code-rs"), "indigo");
        assert_eq!(project_color("upstream"), "rose");
        assert_eq!(project_color("T3CODE-RS"), project_color("t3code-rs"));
        assert_eq!(project_color(""), project_color("project"));
    }
}
