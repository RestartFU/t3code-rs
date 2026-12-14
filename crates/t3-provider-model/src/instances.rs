use serde_json::Value;

use crate::contracts::{
    default_instance_id_for_driver, humanize_slug, js_trim, provider_display_name,
    provider_instance_config, resolve_project_provider_instance_enabled,
};
use crate::model::{provider_models, ModelOption};

#[derive(Clone, Debug, PartialEq)]
pub struct ProviderInstanceEntry {
    pub instance_id: String,
    pub driver_kind: String,
    pub display_name: String,
    pub accent_color: Option<String>,
    pub acp_registry_agent_id: Option<String>,
    pub acp_registry_icon_url: Option<String>,
    pub continuation_group_key: Option<String>,
    pub enabled: bool,
    pub installed: bool,
    pub status: String,
    pub is_default: bool,
    pub is_available: bool,
    pub snapshot: Value,
    pub models: Vec<ModelOption>,
}

pub(crate) fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

pub(crate) fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

pub fn resolve_provider_instance_display_name(snapshot: &Value) -> String {
    let driver = text(snapshot, "driver").unwrap_or("");
    let instance_id = text(snapshot, "instanceId").unwrap_or("");
    let trimmed = text(snapshot, "displayName")
        .map(js_trim)
        .filter(|name| !name.is_empty());
    let kind_label = provider_display_name(driver)
        .map(str::to_owned)
        .unwrap_or_else(|| humanize_slug(driver));
    if let Some(name) = trimmed.filter(|name| *name != kind_label) {
        return name.to_owned();
    }
    if instance_id != default_instance_id_for_driver(driver) {
        let humanized = humanize_slug(instance_id);
        if !humanized.is_empty() {
            return humanized;
        }
    }
    trimmed.map(str::to_owned).unwrap_or(kind_label)
}

pub fn normalize_provider_accent_color(value: Option<&str>) -> Option<String> {
    let trimmed = js_trim(value?);
    let valid = trimmed.len() == 7
        && trimmed.starts_with('#')
        && trimmed[1..].chars().all(|c| c.is_ascii_hexdigit());
    valid.then(|| trimmed.to_owned())
}

pub fn derive_provider_instance_entries(providers: &[Value]) -> Vec<ProviderInstanceEntry> {
    providers
        .iter()
        .map(|snapshot| {
            let instance_id = text(snapshot, "instanceId").unwrap_or("").to_owned();
            let driver_kind = text(snapshot, "driver").unwrap_or("").to_owned();
            let is_default = instance_id == default_instance_id_for_driver(&driver_kind);
            ProviderInstanceEntry {
                display_name: resolve_provider_instance_display_name(snapshot),
                accent_color: normalize_provider_accent_color(text(snapshot, "accentColor")),
                acp_registry_agent_id: None,
                acp_registry_icon_url: (driver_kind == "acpRegistry")
                    .then(|| text(snapshot, "iconUrl").filter(|url| !url.is_empty()))
                    .flatten()
                    .map(str::to_owned),
                continuation_group_key: snapshot
                    .pointer("/continuation/groupKey")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                enabled: flag(snapshot, "enabled"),
                installed: flag(snapshot, "installed"),
                status: text(snapshot, "status").unwrap_or("").to_owned(),
                is_default,
                is_available: text(snapshot, "availability") != Some("unavailable"),
                models: provider_models(snapshot),
                snapshot: snapshot.clone(),
                instance_id,
                driver_kind,
            }
        })
        .collect()
}

fn apply_provider_instance_branding(
    mut entry: ProviderInstanceEntry,
    settings: &Value,
) -> ProviderInstanceEntry {
    let Some(explicit) = provider_instance_config(settings, &entry.instance_id) else {
        return entry;
    };
    if entry.driver_kind != "acpRegistry" {
        return entry;
    }
    let config = explicit.get("config").filter(|config| config.is_object());
    if config.and_then(|config| text(config, "source")) == Some("local") {
        entry.acp_registry_agent_id = None;
        entry.acp_registry_icon_url = None;
        return entry;
    }
    let trimmed = |key: &str| {
        config
            .and_then(|config| text(config, key))
            .map(js_trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    if let Some(agent_id) = trimmed("agentId") {
        entry.acp_registry_agent_id = Some(agent_id);
    }
    if let Some(icon_url) = trimmed("registryIconUrl") {
        entry.acp_registry_icon_url = Some(icon_url);
    }
    entry
}

pub fn brand_provider_instance_entries(
    entries: Vec<ProviderInstanceEntry>,
    settings: &Value,
) -> Vec<ProviderInstanceEntry> {
    entries
        .into_iter()
        .map(|entry| apply_provider_instance_branding(entry, settings))
        .collect()
}

pub fn apply_provider_instance_settings(
    entries: Vec<ProviderInstanceEntry>,
    settings: &Value,
    project_id: Option<&str>,
) -> Vec<ProviderInstanceEntry> {
    entries
        .into_iter()
        .map(|mut entry| {
            entry.enabled =
                resolve_project_provider_instance_enabled(settings, project_id, &entry.instance_id);
            apply_provider_instance_branding(entry, settings)
        })
        .collect()
}

fn sort_provider_instance_entries(
    entries: Vec<ProviderInstanceEntry>,
) -> Vec<ProviderInstanceEntry> {
    let mut buckets: Vec<(String, Vec<ProviderInstanceEntry>)> = Vec::new();
    for entry in entries {
        match buckets
            .iter_mut()
            .find(|(driver, _)| *driver == entry.driver_kind)
        {
            Some((_, bucket)) => bucket.push(entry),
            None => buckets.push((entry.driver_kind.clone(), vec![entry])),
        }
    }
    buckets
        .into_iter()
        .flat_map(|(_, bucket)| {
            let (defaults, customs): (Vec<_>, Vec<_>) =
                bucket.into_iter().partition(|entry| entry.is_default);
            defaults.into_iter().chain(customs)
        })
        .collect()
}

pub fn provider_instance_entries_for(
    providers: &[Value],
    settings: &Value,
    project_id: Option<&str>,
) -> Vec<ProviderInstanceEntry> {
    sort_provider_instance_entries(apply_provider_instance_settings(
        derive_provider_instance_entries(providers),
        settings,
        project_id,
    ))
}

pub fn is_provider_instance_healthy(entry: &ProviderInstanceEntry) -> bool {
    if !entry.enabled || !entry.is_available {
        return false;
    }
    match entry.status.as_str() {
        "ready" => true,
        "warning" => {
            let usable: Vec<&str> = entry
                .snapshot
                .get("subProviders")
                .and_then(Value::as_array)
                .map(|subs| {
                    subs.iter()
                        .filter(|sub| sub.get("unavailableReason").is_none())
                        .filter_map(|sub| text(sub, "name"))
                        .collect()
                })
                .unwrap_or_default();
            entry.models.iter().any(|model| {
                model
                    .sub_provider
                    .as_deref()
                    .is_some_and(|sub| usable.contains(&sub))
            })
        }
        _ => false,
    }
}

fn is_selectable_provider_instance_entry(entry: &ProviderInstanceEntry) -> bool {
    entry.enabled && entry.is_available
}

pub fn resolve_selectable_provider_instance_entry<'a>(
    entries: &[&'a ProviderInstanceEntry],
    instance_id: Option<&str>,
) -> Option<&'a ProviderInstanceEntry> {
    if let Some(instance_id) = instance_id {
        if let Some(requested) = entries
            .iter()
            .find(|entry| entry.instance_id == instance_id)
        {
            if is_selectable_provider_instance_entry(requested) {
                return Some(requested);
            }
        }
    }
    entries
        .iter()
        .find(|entry| is_provider_instance_healthy(entry))
        .or_else(|| {
            entries.iter().find(|entry| {
                is_selectable_provider_instance_entry(entry) && entry.status != "error"
            })
        })
        .copied()
}

pub fn should_show_instance_badge(
    entry: &ProviderInstanceEntry,
    entries: &[ProviderInstanceEntry],
) -> bool {
    if normalize_provider_accent_color(entry.accent_color.as_deref()).is_some() {
        return true;
    }
    let mut shared = 0;
    for candidate in entries {
        if candidate.driver_kind != entry.driver_kind {
            continue;
        }
        if entry.enabled && !candidate.enabled {
            continue;
        }
        if entry.driver_kind == "acpRegistry"
            && candidate.acp_registry_agent_id != entry.acp_registry_agent_id
        {
            continue;
        }
        shared += 1;
        if shared > 1 {
            return true;
        }
    }
    false
}
