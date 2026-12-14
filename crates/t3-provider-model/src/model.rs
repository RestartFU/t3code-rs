use serde_json::Value;

use crate::contracts::{js_trim, model_slug_alias, provider_model_families};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelOption {
    pub slug: String,
    pub name: String,
    pub short_name: Option<String>,
    pub sub_provider: Option<String>,
    pub aliases: Vec<String>,
    pub badge: Option<String>,
    pub is_custom: bool,
    pub is_default: bool,
    pub is_legacy: bool,
    pub is_unavailable: bool,
}

impl ModelOption {
    pub fn named(slug: impl Into<String>) -> Self {
        let slug = slug.into();
        Self {
            name: slug.clone(),
            slug,
            ..Self::default()
        }
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        let flag = |key: &str| value.get(key).and_then(Value::as_bool).unwrap_or(false);
        Some(Self {
            slug: text("slug")?,
            name: text("name")?,
            short_name: text("shortName"),
            sub_provider: text("subProvider"),
            aliases: value
                .get("aliases")
                .and_then(Value::as_array)
                .map(|aliases| {
                    aliases
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            badge: text("badge"),
            is_custom: flag("isCustom"),
            is_default: flag("isDefault"),
            is_legacy: flag("isLegacy"),
            is_unavailable: false,
        })
    }
}

pub fn provider_models(provider: &Value) -> Vec<ModelOption> {
    provider
        .get("models")
        .and_then(Value::as_array)
        .map(|models| models.iter().filter_map(ModelOption::from_json).collect())
        .unwrap_or_default()
}

pub fn normalize_custom_model_slug(model: Option<&str>) -> Option<String> {
    let trimmed = js_trim(model?);
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub fn normalize_model_slug(model: Option<&str>, driver: &str) -> Option<String> {
    let trimmed = normalize_custom_model_slug(model)?;
    Some(
        model_slug_alias(driver, &trimmed)
            .map(str::to_owned)
            .unwrap_or(trimmed),
    )
}

pub fn resolve_selectable_model(
    driver: &str,
    value: Option<&str>,
    options: &[ModelOption],
) -> Option<String> {
    let trimmed = js_trim(value?);
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_lowercase();
    if let Some(direct) = options.iter().find(|option| option.slug == trimmed) {
        return Some(direct.slug.clone());
    }
    if let Some(by_name) = options
        .iter()
        .find(|option| option.name.to_lowercase() == lower)
    {
        return Some(by_name.slug.clone());
    }
    if let Some(by_alias) = options.iter().find(|option| {
        option
            .aliases
            .iter()
            .any(|alias| alias.to_lowercase() == lower)
    }) {
        return Some(by_alias.slug.clone());
    }
    let normalized = normalize_model_slug(Some(trimmed), driver)?;
    options
        .iter()
        .find(|option| option.slug == normalized)
        .map(|option| option.slug.clone())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomModelDefinition {
    pub slug: String,
    pub name: String,
}

pub fn read_custom_model_entries(value: Option<&Value>) -> Vec<CustomModelDefinition> {
    let Some(Value::Array(raw)) = value else {
        return Vec::new();
    };
    let mut entries: Vec<CustomModelDefinition> = Vec::new();
    for item in raw {
        let (slug, name) = match item {
            Value::String(slug) => (Some(slug.as_str()), None),
            Value::Object(record) => (
                record.get("slug").and_then(Value::as_str),
                record.get("name").and_then(Value::as_str),
            ),
            _ => continue,
        };
        let Some(slug) = normalize_custom_model_slug(slug) else {
            continue;
        };
        if entries.iter().any(|entry| entry.slug == slug) {
            continue;
        }
        let name = normalize_custom_model_slug(name).unwrap_or_else(|| slug.clone());
        entries.push(CustomModelDefinition { slug, name });
    }
    entries
}

const FAMILY_PREFIXES: [&str; 6] = ["Claude ", "GPT-", "GPT ", "Gemini ", "Muse ", "Grok "];

const VARIANT_WORDS: [&str; 29] = [
    "pro",
    "flash",
    "mini",
    "max",
    "lite",
    "nano",
    "ultra",
    "plus",
    "fast",
    "turbo",
    "preview",
    "latest",
    "thinking",
    "reasoning",
    "build",
    "code",
    "image",
    "vision",
    "audio",
    "live",
    "custom",
    "tools",
    "exp",
    "experimental",
    "chat",
    "tts",
    "stt",
    "non",
    "transcribe",
];

fn is_version(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    let mut rest = word.strip_prefix('v').unwrap_or(&word);
    if let Some(stripped) = rest.strip_suffix(|c: char| c.is_ascii_lowercase()) {
        rest = stripped;
    }
    !rest.is_empty()
        && rest
            .split('.')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

fn without_parentheses(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('(') {
        match rest[open + 1..].find(')') {
            Some(close) => {
                out.push_str(&rest[..open]);
                out.push(' ');
                rest = &rest[open + 1 + close + 1..];
            }
            None => break,
        }
    }
    out.push_str(rest);
    out
}

fn non_version_words(text: &str) -> Vec<String> {
    without_parentheses(text)
        .split(|c: char| c.is_whitespace() || c == '-')
        .filter(|word| !word.is_empty() && !is_version(word))
        .map(str::to_owned)
        .collect()
}

fn names_model(text: &str) -> bool {
    non_version_words(text)
        .iter()
        .any(|word| !VARIANT_WORDS.contains(&word.to_lowercase().as_str()))
}

fn strip_vendor_prefix(name: &str) -> &str {
    let mut chars = name.char_indices();
    if !chars.next().is_some_and(|(_, c)| c.is_ascii_uppercase()) {
        return name;
    }
    let in_class = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '&' | '-' | ' ');
    let mut count = 0;
    for (index, c) in chars {
        if in_class(c) {
            count += 1;
            if count > 24 {
                return name;
            }
            continue;
        }
        let rest = &name[index..];
        let Some(after) = rest.strip_prefix(": ") else {
            return name;
        };
        return match after.chars().next() {
            Some(next) if !next.is_whitespace() => after,
            _ => name,
        };
    }
    name
}

fn without_family(name: &str, native_families: &[&str]) -> Option<String> {
    let prefix = FAMILY_PREFIXES
        .iter()
        .find(|candidate| name.starts_with(**candidate))?;
    let rest = js_trim(&name[prefix.len()..]);
    let keep = if native_families.contains(prefix) {
        !non_version_words(rest).is_empty()
    } else {
        names_model(rest)
    };
    if !keep {
        return None;
    }
    Some(if rest.chars().any(char::is_whitespace) {
        rest.to_owned()
    } else {
        rest.replace('-', " ")
    })
}

pub fn model_short_name(name: &str, native_families: &[&str]) -> Option<String> {
    let unprefixed = strip_vendor_prefix(name);
    let short = without_family(unprefixed, native_families).unwrap_or_else(|| {
        if names_model(unprefixed) {
            unprefixed.to_owned()
        } else {
            name.to_owned()
        }
    });
    (short != name).then_some(short)
}

pub fn resolve_model_short_name(
    name: &str,
    short_name: Option<&str>,
    driver: Option<&str>,
) -> Option<String> {
    if let Some(short_name) = short_name.filter(|short| !short.is_empty()) {
        return Some(short_name.to_owned());
    }
    model_short_name(name, driver.map(provider_model_families).unwrap_or(&[]))
}

fn strip_leading_qualifier(value: &str, qualifier: Option<&str>) -> String {
    let Some(qualifier) = qualifier.map(js_trim).filter(|q| !q.is_empty()) else {
        return value.to_owned();
    };
    let mut value_chars = value.char_indices();
    for q in qualifier.chars() {
        match value_chars.next() {
            Some((_, v)) if v.to_lowercase().eq(q.to_lowercase()) => {}
            _ => return value.to_owned(),
        }
    }
    let rest_start = value_chars.next().map_or(value.len(), |(index, _)| index);
    let rest = &value[rest_start..];
    let after_space = rest.trim_start();
    let stripped = match after_space.chars().next() {
        Some(c @ ('.' | ':' | '/' | '-')) => Some(after_space[c.len_utf8()..].trim_start()),
        _ if after_space.len() < rest.len() => Some(after_space),
        _ => None,
    };
    match stripped {
        Some(stripped) => {
            let trimmed = js_trim(stripped);
            if trimmed.is_empty() {
                value.to_owned()
            } else {
                trimmed.to_owned()
            }
        }
        None => value.to_owned(),
    }
}

pub fn get_display_model_name(model: &ModelOption, prefer_short_name: bool) -> String {
    let name = match (&model.short_name, prefer_short_name) {
        (Some(short), true) if !short.is_empty() => short,
        _ => &model.name,
    };
    strip_leading_qualifier(name, model.sub_provider.as_deref())
}

pub fn get_trigger_display_model_name(model: &ModelOption, driver: Option<&str>) -> String {
    let short_name = resolve_model_short_name(&model.name, model.short_name.as_deref(), driver);
    get_display_model_name(
        &ModelOption {
            short_name,
            ..model.clone()
        },
        true,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn short_names_drop_native_family_prefixes() {
        assert_eq!(
            model_short_name("Claude Opus 5.5", &["Claude "]).as_deref(),
            Some("Opus 5.5")
        );
        assert_eq!(
            model_short_name("GPT-6.1-Sol", &["GPT-"]).as_deref(),
            Some("6.1 Sol")
        );
        assert_eq!(model_short_name("Grok 4 Pro", &[]), None);
        assert_eq!(model_short_name("GPT-5.5", &["GPT-"]), None);
    }

    #[test]
    fn short_names_drop_vendor_prefixes() {
        assert_eq!(
            model_short_name("Anthropic: Claude Opus 5", &[]).as_deref(),
            Some("Opus 5")
        );
        assert_eq!(
            model_short_name("Anthropic: Opus 5", &[]).as_deref(),
            Some("Opus 5")
        );
        assert_eq!(model_short_name("gpt-5.4", &["GPT-"]), None);
        assert_eq!(
            model_short_name("Claude Sonnet 4 (1M)", &["Claude "]).as_deref(),
            Some("Sonnet 4 (1M)")
        );
    }

    #[test]
    fn display_names_strip_their_sub_provider() {
        let model = ModelOption {
            sub_provider: Some("OpenAI".into()),
            ..ModelOption {
                name: "openai/gpt-5".into(),
                ..ModelOption::named("openai/gpt-5")
            }
        };
        assert_eq!(get_display_model_name(&model, false), "gpt-5");
        let spaced = ModelOption {
            name: "Gateway  GPT 5".into(),
            sub_provider: Some("gateway".into()),
            ..ModelOption::named("x")
        };
        assert_eq!(get_display_model_name(&spaced, false), "GPT 5");
        let whole = ModelOption {
            name: "Gateway".into(),
            sub_provider: Some("Gateway".into()),
            ..ModelOption::named("x")
        };
        assert_eq!(get_display_model_name(&whole, false), "Gateway");
    }

    #[test]
    fn trigger_names_prefer_short_names() {
        let opus = ModelOption {
            name: "Claude Opus 5.5".into(),
            ..ModelOption::named("claude-opus-5-5")
        };
        assert_eq!(
            get_trigger_display_model_name(&opus, Some("claudeAgent")),
            "Opus 5.5"
        );
        assert_eq!(get_display_model_name(&opus, false), "Claude Opus 5.5");
        assert_eq!(
            get_trigger_display_model_name(&ModelOption::named("gpt-5.4"), Some("codex")),
            "gpt-5.4"
        );
    }

    #[test]
    fn selectable_models_match_slug_name_alias_then_normalized_slug() {
        let options = vec![
            ModelOption {
                name: "GPT 5.4".into(),
                aliases: vec!["Flagship".into()],
                ..ModelOption::named("gpt-5.4")
            },
            ModelOption::named("gpt-5.3-codex"),
        ];
        let resolve = |value| resolve_selectable_model("codex", Some(value), &options);
        assert_eq!(resolve(" gpt-5.4 ").as_deref(), Some("gpt-5.4"));
        assert_eq!(resolve("gpt 5.4").as_deref(), Some("gpt-5.4"));
        assert_eq!(resolve("flagship").as_deref(), Some("gpt-5.4"));
        assert_eq!(resolve("5.3").as_deref(), Some("gpt-5.3-codex"));
        assert_eq!(resolve("gpt-9"), None);
        assert_eq!(
            resolve_selectable_model("codex", Some("  "), &options),
            None
        );
    }

    #[test]
    fn custom_model_entries_dedupe_and_default_their_names() {
        let entries = read_custom_model_entries(Some(&json!([
            " openai/gpt-5.5 ",
            { "slug": "local/qwen", "name": " Qwen " },
            "openai/gpt-5.5",
            { "name": "nameless" },
            7,
        ])));
        assert_eq!(
            entries,
            vec![
                CustomModelDefinition {
                    slug: "openai/gpt-5.5".into(),
                    name: "openai/gpt-5.5".into()
                },
                CustomModelDefinition {
                    slug: "local/qwen".into(),
                    name: "Qwen".into()
                },
            ]
        );
    }
}
