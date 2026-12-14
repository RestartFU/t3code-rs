use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::contracts::{
    default_instance_id_for_driver, default_model_by_provider, provider_instance_config,
    DEFAULT_MODEL,
};
use crate::instances::{derive_provider_instance_entries, text, ProviderInstanceEntry};
use crate::model::{
    normalize_custom_model_slug, provider_models, read_custom_model_entries,
    resolve_model_short_name, resolve_selectable_model, CustomModelDefinition, ModelOption,
};

pub const MAX_CUSTOM_MODEL_LENGTH: usize = 256;

pub fn has_runtime_model_catalog(driver: &str) -> bool {
    matches!(
        driver,
        "codex" | "opencode" | "antigravity" | "cursor" | "pi" | "acpRegistry"
    )
}

pub fn is_runtime_model_default_alias(driver: &str, model: Option<&str>) -> bool {
    matches!(driver, "antigravity" | "acpRegistry")
        && model.is_some()
        && model == default_model_by_provider(driver)
}

pub fn read_instance_custom_models(
    settings: &Value,
    instance_id: &str,
    driver: &str,
) -> Vec<CustomModelDefinition> {
    if driver == "antigravity" {
        return Vec::new();
    }
    let custom_models = provider_instance_config(settings, instance_id)
        .and_then(|instance| instance.get("config"))
        .filter(|config| config.is_object())
        .and_then(|config| config.get("customModels"));
    read_custom_model_entries(custom_models)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelPreferences {
    pub hidden_models: Vec<String>,
    pub model_order: Vec<String>,
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

pub fn read_instance_model_preferences(settings: &Value, instance_id: &str) -> ModelPreferences {
    let preferences = settings
        .get("providerModelPreferences")
        .and_then(|all| all.get(instance_id));
    match preferences {
        Some(preferences) if preferences.get("hiddenModels").is_some_and(Value::is_array) => {
            ModelPreferences {
                hidden_models: strings(preferences.get("hiddenModels")),
                model_order: strings(preferences.get("modelOrder")),
            }
        }
        _ => ModelPreferences::default(),
    }
}

fn to_app_model_option(model: &ModelOption, driver: &str) -> ModelOption {
    ModelOption {
        short_name: resolve_model_short_name(
            &model.name,
            model.short_name.as_deref(),
            Some(driver),
        ),
        is_unavailable: false,
        ..model.clone()
    }
}

pub fn sort_models_for_provider_instance(
    models: Vec<ModelOption>,
    model_order: &[String],
) -> Vec<ModelOption> {
    let order: HashMap<&str, usize> = model_order
        .iter()
        .enumerate()
        .map(|(index, slug)| (slug.as_str(), index))
        .collect();
    let original: HashMap<String, usize> = models
        .iter()
        .enumerate()
        .map(|(index, model)| (model.slug.clone(), index))
        .collect();
    let mut models = models;
    models.sort_by_key(|model| {
        (
            order
                .get(model.slug.as_str())
                .copied()
                .unwrap_or(usize::MAX),
            original.get(&model.slug).copied().unwrap_or(usize::MAX),
        )
    });
    models
}

fn apply_instance_model_preferences(
    options: Vec<ModelOption>,
    preferences: &ModelPreferences,
    kept_slug: Option<&str>,
) -> Vec<ModelOption> {
    let hidden: HashSet<&str> = preferences
        .hidden_models
        .iter()
        .map(String::as_str)
        .collect();
    let visible = options
        .into_iter()
        .filter(|option| {
            option.is_custom
                || !hidden.contains(option.slug.as_str())
                || Some(option.slug.as_str()) == kept_slug
        })
        .collect();
    sort_models_for_provider_instance(visible, &preferences.model_order)
}

fn normalize_custom_model_entries(
    models: Vec<CustomModelDefinition>,
    built_in_model_slugs: &HashSet<String>,
) -> Vec<CustomModelDefinition> {
    let mut seen = HashSet::new();
    models
        .into_iter()
        .filter(|candidate| {
            candidate.slug.encode_utf16().count() <= MAX_CUSTOM_MODEL_LENGTH
                && !built_in_model_slugs.contains(&candidate.slug)
                && seen.insert(candidate.slug.clone())
        })
        .collect()
}

fn append_unavailable_dynamic_model_selection(
    mut options: Vec<ModelOption>,
    raw_models: &[ModelOption],
    driver: &str,
    selected_model: Option<&str>,
    hidden_models: &[String],
) -> Vec<ModelOption> {
    if !has_runtime_model_catalog(driver) {
        return options;
    }
    let Some(slug) = normalize_custom_model_slug(selected_model) else {
        return options;
    };
    if is_runtime_model_default_alias(driver, Some(&slug))
        || resolve_selectable_model(driver, Some(&slug), raw_models).is_some()
        || hidden_models.contains(&slug)
        || options.iter().any(|option| option.slug == slug)
    {
        return options;
    }
    options.push(ModelOption {
        is_unavailable: true,
        ..ModelOption::named(slug)
    });
    options
}

fn build_model_options(
    settings: &Value,
    raw_models: &[ModelOption],
    instance_id: &str,
    driver: &str,
    selected_model: Option<&str>,
    kept_slug: Option<&str>,
) -> Vec<ModelOption> {
    let mut options: Vec<ModelOption> = raw_models
        .iter()
        .filter(|model| !model.is_custom)
        .map(|model| to_app_model_option(model, driver))
        .collect();
    let built_in: HashSet<String> = options.iter().map(|option| option.slug.clone()).collect();
    let mut seen = built_in.clone();
    let customs = read_instance_custom_models(settings, instance_id, driver);
    for custom in normalize_custom_model_entries(customs, &built_in) {
        if !seen.insert(custom.slug.clone()) {
            continue;
        }
        options.push(ModelOption {
            short_name: resolve_model_short_name(&custom.name, None, Some(driver)),
            is_custom: true,
            name: custom.name,
            ..ModelOption::named(custom.slug)
        });
    }
    let preferences = read_instance_model_preferences(settings, instance_id);
    append_unavailable_dynamic_model_selection(
        apply_instance_model_preferences(options, &preferences, kept_slug),
        raw_models,
        driver,
        selected_model,
        &preferences.hidden_models,
    )
}

pub fn get_app_model_options_for_instance(
    settings: &Value,
    entry: &ProviderInstanceEntry,
    selected_model: Option<&str>,
    keep_hidden_selection: bool,
) -> Vec<ModelOption> {
    build_model_options(
        settings,
        &entry.models,
        &entry.instance_id,
        &entry.driver_kind,
        selected_model,
        if keep_hidden_selection {
            selected_model
        } else {
            None
        },
    )
}

fn provider_snapshot<'a>(providers: &'a [Value], driver: &str) -> Option<&'a Value> {
    let default_instance_id = default_instance_id_for_driver(driver);
    providers
        .iter()
        .find(|candidate| text(candidate, "instanceId") == Some(default_instance_id))
}

pub fn get_provider_models(providers: &[Value], driver: &str) -> Vec<ModelOption> {
    provider_snapshot(providers, driver)
        .map(provider_models)
        .unwrap_or_default()
}

fn get_app_model_options(
    settings: &Value,
    providers: &[Value],
    driver: &str,
    selected_model: Option<&str>,
) -> Vec<ModelOption> {
    build_model_options(
        settings,
        &get_provider_models(providers, driver),
        default_instance_id_for_driver(driver),
        driver,
        selected_model,
        None,
    )
}

pub fn get_default_server_model(providers: &[Value], driver: &str) -> String {
    let models = get_provider_models(providers, driver);
    models
        .iter()
        .find(|model| model.is_default && !model.is_custom)
        .or_else(|| models.iter().find(|model| !model.is_custom))
        .or_else(|| models.first())
        .map(|model| model.slug.clone())
        .or_else(|| default_model_by_provider(driver).map(str::to_owned))
        .unwrap_or_else(|| DEFAULT_MODEL.to_owned())
}

pub fn resolve_selectable_provider(providers: &[Value], provider: Option<&str>) -> String {
    let enabled = |candidate: &&Value| {
        candidate
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    let requested = providers
        .iter()
        .find(|candidate| provider.is_some() && text(candidate, "instanceId") == provider);
    if let Some(driver) = requested
        .filter(enabled)
        .and_then(|requested| text(requested, "driver"))
    {
        return driver.to_owned();
    }
    providers
        .iter()
        .find(enabled)
        .and_then(|candidate| text(candidate, "driver"))
        .unwrap_or("codex")
        .to_owned()
}

pub fn resolve_app_model_selection(
    driver: &str,
    settings: &Value,
    providers: &[Value],
    selected_model: Option<&str>,
) -> String {
    let resolved_provider = resolve_selectable_provider(providers, Some(driver));
    let options = get_app_model_options(settings, providers, &resolved_provider, selected_model);
    resolve_selectable_model(&resolved_provider, selected_model, &options)
        .unwrap_or_else(|| get_default_server_model(providers, &resolved_provider))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResolutionOptions {
    pub preserve_unavailable_selection: bool,
    pub preserve_hidden_selection: bool,
}

pub fn resolve_app_model_selection_for_instance(
    instance_id: &str,
    settings: &Value,
    providers: &[Value],
    selected_model: Option<&str>,
    resolution: ResolutionOptions,
) -> Option<String> {
    let entries = derive_provider_instance_entries(providers);
    let entry = entries
        .iter()
        .find(|candidate| candidate.instance_id == instance_id)?;
    let options = get_app_model_options_for_instance(
        settings,
        entry,
        if resolution.preserve_unavailable_selection || resolution.preserve_hidden_selection {
            selected_model
        } else {
            None
        },
        resolution.preserve_hidden_selection,
    );
    if let Some(resolved) = resolve_selectable_model(&entry.driver_kind, selected_model, &options) {
        return Some(resolved);
    }
    if resolution.preserve_unavailable_selection && has_runtime_model_catalog(&entry.driver_kind) {
        let unavailable = normalize_custom_model_slug(selected_model);
        let hidden = read_instance_model_preferences(settings, &entry.instance_id).hidden_models;
        if let Some(unavailable) = unavailable {
            if !hidden.contains(&unavailable)
                && resolve_selectable_model(&entry.driver_kind, selected_model, &entry.models)
                    .is_none()
                && !is_runtime_model_default_alias(&entry.driver_kind, Some(&unavailable))
            {
                return Some(unavailable);
            }
        }
    }
    options
        .iter()
        .find(|option| option.is_default)
        .or_else(|| options.first())
        .map(|option| option.slug.clone())
}
