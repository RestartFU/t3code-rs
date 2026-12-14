use serde_json::Value;

pub const DEFAULT_MODEL: &str = "gpt-6.3-astra";
pub const ANTIGRAVITY_DEFAULT_MODEL: &str = "antigravity-default";
pub const NO_PROVIDER_INSTANCE_ID: &str = "t3code_no_provider";
pub const UNCONFIGURED_DRIVER_KIND: &str = "unconfigured";

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ModelSelection {
    pub instance_id: String,
    pub model: String,
}

impl ModelSelection {
    pub fn new(instance_id: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            instance_id: instance_id.into(),
            model: model.into(),
        }
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        Some(Self::new(
            value.get("instanceId")?.as_str()?,
            value.get("model")?.as_str()?,
        ))
    }
}

pub fn default_model_by_provider(driver: &str) -> Option<&'static str> {
    Some(match driver {
        "codex" => DEFAULT_MODEL,
        "claudeAgent" => "claude-opus-5-5",
        "cursor" => "auto",
        "fx" | "kiro" | "acpRegistry" | "pi" | "muse" => "default",
        "opencode" => "openai/gpt-5",
        "antigravity" => ANTIGRAVITY_DEFAULT_MODEL,
        _ => return None,
    })
}

pub fn model_slug_alias(driver: &str, slug: &str) -> Option<&'static str> {
    Some(match (driver, slug) {
        ("codex", "gpt-5-codex" | "5.4") => "gpt-5.4",
        ("codex", "5.3" | "gpt-5.3") => "gpt-5.3-codex",
        ("codex", "5.3-spark" | "gpt-5.3-spark") => "gpt-5.3-codex-spark",
        ("cursor", "composer") => "composer-2.5",
        ("cursor", "composer-1.5" | "composer-1") => "composer-1.5",
        ("cursor", "opus-4.6-thinking" | "opus-4.6") => "claude-opus-4-6",
        ("cursor", "sonnet-4.6-thinking" | "sonnet-4.6") => "claude-sonnet-4-6",
        ("cursor", "opus-4.5-thinking" | "opus-4.5") => "claude-opus-4-5",
        _ => return None,
    })
}

pub fn provider_display_name(driver: &str) -> Option<&'static str> {
    Some(match driver {
        "antigravity" => "Antigravity",
        "codex" => "Codex",
        "claudeAgent" => "Claude",
        "cursor" => "Grok Build",
        "grok" => "Grok Build (legacy ACP)",
        "fx" => "fx",
        "kiro" => "Kiro",
        "muse" => "Muse Code",
        "acpRegistry" => "ACP Registry",
        "pi" => "Pi",
        "opencode" => "OpenCode",
        _ => return None,
    })
}

pub fn provider_model_families(driver: &str) -> &'static [&'static str] {
    match driver {
        "codex" => &["GPT-", "GPT "],
        "claudeAgent" => &["Claude "],
        "cursor" => &["Grok "],
        "antigravity" => &["Gemini "],
        "muse" => &["Muse "],
        _ => &[],
    }
}

pub fn default_instance_id_for_driver(driver: &str) -> &str {
    driver
}

pub fn is_provider_driver_kind(value: &str) -> bool {
    let mut chars = value.chars();
    value.chars().count() <= 64
        && chars
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn provider_instance_config_enabled_flag(config: Option<&Value>) -> Option<bool> {
    config?.as_object()?.get("enabled")?.as_bool()
}

fn default_enabled_for_driver(driver: &str) -> bool {
    !matches!(
        driver,
        "cursor" | "fx" | "kiro" | "muse" | "pi" | "opencode" | "antigravity"
    )
}

pub fn resolve_provider_instance_enabled(instance: &Value) -> bool {
    let driver = instance.get("driver").and_then(Value::as_str).unwrap_or("");
    if driver == "grok" {
        return false;
    }
    let config_enabled = provider_instance_config_enabled_flag(instance.get("config"));
    let enabled = instance.get("enabled").and_then(Value::as_bool);
    if enabled == Some(false) || config_enabled == Some(false) {
        return false;
    }
    enabled
        .or(config_enabled)
        .unwrap_or_else(|| default_enabled_for_driver(driver))
}

pub fn provider_instance_config<'a>(settings: &'a Value, instance_id: &str) -> Option<&'a Value> {
    settings
        .get("providerInstances")?
        .as_object()?
        .get(instance_id)
}

pub fn resolve_project_provider_instance_enabled(
    settings: &Value,
    project_id: Option<&str>,
    instance_id: &str,
) -> bool {
    let instance_config = provider_instance_config(settings, instance_id);
    if instance_config
        .and_then(|config| config.get("driver"))
        .and_then(Value::as_str)
        == Some("grok")
    {
        return false;
    }
    let project_override = project_id.and_then(|project_id| {
        settings
            .get("projectSettingsOverrides")?
            .get(project_id)?
            .get("providerInstances")?
            .get(instance_id)?
            .get("enabled")?
            .as_bool()
    });
    if let Some(enabled) = project_override {
        return enabled;
    }
    match instance_config {
        Some(config) => resolve_provider_instance_enabled(config),
        None => matches!(instance_id, "codex" | "claudeAgent"),
    }
}

pub(crate) fn humanize_slug(slug: &str) -> String {
    let mut spaced = String::with_capacity(slug.len() + 4);
    let mut previous: Option<char> = None;
    for c in slug.chars() {
        if previous.is_some_and(|p| p.is_ascii_lowercase()) && c.is_ascii_uppercase() {
            spaced.push(' ');
        }
        spaced.push(c);
        previous = Some(c);
    }
    let mut collapsed = String::with_capacity(spaced.len());
    let mut in_run = false;
    for c in spaced.chars() {
        if c == '_' || c == '-' {
            if !in_run {
                collapsed.push(' ');
            }
            in_run = true;
        } else {
            collapsed.push(c);
            in_run = false;
        }
    }
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::with_capacity(collapsed.len());
    let mut previous_word = false;
    for c in js_trim(&collapsed).chars() {
        out.push(if !previous_word && is_word(c) {
            c.to_ascii_uppercase()
        } else {
            c
        });
        previous_word = is_word(c);
    }
    out
}

pub fn format_provider_driver_kind_label(driver: &str) -> String {
    humanize_slug(driver)
}

pub(crate) fn js_trim(value: &str) -> &str {
    value.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn driver_labels_split_words() {
        assert_eq!(format_provider_driver_kind_label("codex"), "Codex");
        assert_eq!(
            format_provider_driver_kind_label("claudeAgent"),
            "Claude Agent"
        );
        assert_eq!(
            format_provider_driver_kind_label("acpRegistry"),
            "Acp Registry"
        );
        assert_eq!(
            format_provider_driver_kind_label("my_custom-kind"),
            "My Custom Kind"
        );
        assert_eq!(
            format_provider_driver_kind_label("codex__work"),
            "Codex Work"
        );
    }

    #[test]
    fn driver_kinds_are_slugs() {
        assert!(is_provider_driver_kind("claudeAgent"));
        assert!(is_provider_driver_kind("local_models-2"));
        assert!(!is_provider_driver_kind(""));
        assert!(!is_provider_driver_kind("2codex"));
        assert!(!is_provider_driver_kind("codex work"));
    }

    #[test]
    fn instance_enablement_follows_project_then_machine_then_defaults() {
        let settings = json!({
            "providerInstances": {
                "codex": { "driver": "codex", "enabled": false },
                "cursor": { "driver": "cursor" },
                "pi_work": { "driver": "pi", "config": { "enabled": true } },
                "legacy": { "driver": "grok", "enabled": true },
            },
            "projectSettingsOverrides": {
                "project-1": { "providerInstances": { "codex": { "enabled": true } } },
            },
        });
        assert!(!resolve_project_provider_instance_enabled(
            &settings, None, "codex"
        ));
        assert!(resolve_project_provider_instance_enabled(
            &settings,
            Some("project-1"),
            "codex"
        ));
        assert!(!resolve_project_provider_instance_enabled(
            &settings, None, "cursor"
        ));
        assert!(resolve_project_provider_instance_enabled(
            &settings, None, "pi_work"
        ));
        assert!(!resolve_project_provider_instance_enabled(
            &settings, None, "legacy"
        ));
        assert!(resolve_project_provider_instance_enabled(
            &settings,
            None,
            "claudeAgent"
        ));
        assert!(!resolve_project_provider_instance_enabled(
            &settings, None, "opencode"
        ));
    }
}
