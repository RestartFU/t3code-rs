use serde_json::Value;

use crate::banner::has_provider_setup;
use crate::contracts::{
    is_provider_driver_kind, ModelSelection, ANTIGRAVITY_DEFAULT_MODEL, NO_PROVIDER_INSTANCE_ID,
    UNCONFIGURED_DRIVER_KIND,
};
use crate::instances::{
    provider_instance_entries_for, resolve_selectable_provider_instance_entry,
    should_show_instance_badge, text, ProviderInstanceEntry,
};
use crate::model::{
    get_display_model_name, get_trigger_display_model_name, normalize_model_slug, ModelOption,
};
use crate::options::{
    get_app_model_options_for_instance, resolve_app_model_selection,
    resolve_app_model_selection_for_instance, ResolutionOptions,
};

#[derive(Clone, Debug, PartialEq)]
pub struct ComposerProviderSelection<'a> {
    pub selected_entry: Option<&'a ProviderInstanceEntry>,
    pub requested_instance_id: Option<String>,
    pub requested_driver_kind: String,
    pub locked_continuation_group_key: Option<String>,
    pub unavailable_provider_instance_id: Option<String>,
}

pub fn resolve_composer_provider_selection<'a>(
    entries: &'a [ProviderInstanceEntry],
    candidate_instance_ids: &[Option<&str>],
    locked_provider: Option<&str>,
    locked_instance_id: Option<&str>,
) -> ComposerProviderSelection<'a> {
    let requested_instance_id = candidate_instance_ids
        .iter()
        .flatten()
        .find(|candidate| **candidate != NO_PROVIDER_INSTANCE_ID)
        .map(|candidate| (*candidate).to_owned());
    let requested_driver_kind = locked_provider
        .map(str::to_owned)
        .or_else(|| {
            entries
                .iter()
                .find(|entry| Some(&entry.instance_id) == requested_instance_id.as_ref())
                .map(|entry| entry.driver_kind.clone())
        })
        .or_else(|| entries.first().map(|entry| entry.driver_kind.clone()))
        .unwrap_or_else(|| UNCONFIGURED_DRIVER_KIND.to_owned());
    let locked_continuation_group_key = locked_provider.and_then(|_| {
        entries
            .iter()
            .find(|entry| Some(entry.instance_id.as_str()) == locked_instance_id)
            .and_then(|entry| entry.continuation_group_key.clone())
    });
    let requires_exact_instance = locked_provider == Some("antigravity")
        && locked_instance_id.is_some()
        && locked_continuation_group_key.is_none();
    let compatible: Vec<&ProviderInstanceEntry> = entries
        .iter()
        .filter(|entry| {
            locked_provider.is_none_or(|locked| entry.driver_kind == locked)
                && locked_continuation_group_key
                    .as_ref()
                    .is_none_or(|key| entry.continuation_group_key.as_ref() == Some(key))
                && (!requires_exact_instance
                    || Some(entry.instance_id.as_str()) == locked_instance_id)
        })
        .collect();
    let selected_entry = candidate_instance_ids
        .iter()
        .flatten()
        .find_map(|candidate| {
            compatible.iter().copied().find(|entry| {
                entry.instance_id == *candidate && entry.enabled && entry.is_available
            })
        })
        .or_else(|| {
            let same_driver: Vec<&ProviderInstanceEntry> = compatible
                .iter()
                .copied()
                .filter(|entry| entry.driver_kind == requested_driver_kind)
                .collect();
            resolve_selectable_provider_instance_entry(&same_driver, None)
        })
        .or_else(|| resolve_selectable_provider_instance_entry(&compatible, None));
    let unavailable_provider_instance_id = match selected_entry {
        Some(_) => None,
        None if locked_provider.is_some() => locked_instance_id
            .map(str::to_owned)
            .or_else(|| requested_instance_id.clone()),
        None => requested_instance_id.clone(),
    };
    ComposerProviderSelection {
        selected_entry,
        requested_instance_id,
        requested_driver_kind,
        locked_continuation_group_key,
        unavailable_provider_instance_id,
    }
}

pub fn derive_locked_provider(
    thread_started: bool,
    runtime_provider_name: Option<&str>,
    selected_provider: Option<&str>,
    thread_provider: Option<&str>,
    providers: &[Value],
) -> Option<String> {
    if !thread_started {
        return None;
    }
    if let Some(session) = runtime_provider_name.filter(|name| is_provider_driver_kind(name)) {
        return Some(session.to_owned());
    }
    fn driver_of<'a>(providers: &'a [Value], instance: Option<&'a str>) -> Option<&'a str> {
        let instance = instance?;
        Some(
            providers
                .iter()
                .find(|provider| text(provider, "instanceId") == Some(instance))
                .and_then(|provider| text(provider, "driver"))
                .unwrap_or(instance),
        )
    }
    driver_of(providers, thread_provider)
        .filter(|driver| is_provider_driver_kind(driver))
        .or_else(|| {
            driver_of(providers, selected_provider).filter(|driver| is_provider_driver_kind(driver))
        })
        .map(str::to_owned)
}

pub fn derive_effective_composer_model(
    thread_started: bool,
    providers: &[Value],
    selected_provider: &str,
    selected_instance_id: &str,
    thread_model_selection: Option<&ModelSelection>,
    project_model_selection: Option<&ModelSelection>,
    settings: &Value,
) -> String {
    let base_candidate = thread_model_selection
        .or(project_model_selection)
        .map(|selection| selection.model.as_str());
    let preserve_thread_model = thread_model_selection
        .is_some_and(|selection| selection.instance_id == selected_instance_id);
    resolve_app_model_selection_for_instance(
        selected_instance_id,
        settings,
        providers,
        base_candidate,
        ResolutionOptions {
            preserve_unavailable_selection: preserve_thread_model,
            preserve_hidden_selection: preserve_thread_model && thread_started,
        },
    )
    .or_else(|| (selected_provider == "antigravity").then(String::new))
    .unwrap_or_else(|| {
        resolve_app_model_selection(selected_provider, settings, providers, base_candidate)
    })
}

pub fn resolve_model_picker_selected_model<'a>(
    driver: Option<&str>,
    model: &str,
    options: &'a [ModelOption],
) -> Option<&'a ModelOption> {
    if driver == Some("antigravity") && model == ANTIGRAVITY_DEFAULT_MODEL {
        let available: Vec<&ModelOption> = options
            .iter()
            .filter(|option| option.slug != ANTIGRAVITY_DEFAULT_MODEL && !option.is_unavailable)
            .collect();
        return available
            .iter()
            .find(|option| {
                option
                    .aliases
                    .iter()
                    .any(|alias| alias == ANTIGRAVITY_DEFAULT_MODEL)
            })
            .or_else(|| available.iter().find(|option| option.is_default))
            .copied();
    }
    options.iter().find(|option| option.slug == model)
}

pub fn retained_model_while_provider_locked(
    entry: Option<&ProviderInstanceEntry>,
    model: &str,
) -> Option<ModelOption> {
    let entry = entry?;
    if (entry.enabled && entry.is_available) || model.is_empty() {
        return None;
    }
    if entry.driver_kind == "opencode" || entry.driver_kind == "antigravity" {
        return None;
    }
    Some(
        entry
            .models
            .iter()
            .find(|candidate| candidate.slug == model)
            .cloned()
            .unwrap_or_else(|| ModelOption::named(model)),
    )
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComposerThread {
    pub model_selection: Option<ModelSelection>,
    pub started: bool,
    pub runtime_provider_instance_id: Option<String>,
    pub runtime_provider_name: Option<String>,
    pub supports_provider_handoff: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ComposerContext<'a> {
    pub providers: Option<&'a [Value]>,
    pub settings: &'a Value,
    pub project_id: Option<&'a str>,
    pub project_default_model_selection: Option<&'a ModelSelection>,
    pub thread: Option<&'a ComposerThread>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TriggerProvider {
    pub instance_id: String,
    pub driver_kind: String,
    pub display_name: String,
    pub accent_color: Option<String>,
    pub acp_registry_agent_id: Option<String>,
    pub acp_registry_icon_url: Option<String>,
    pub show_instance_badge: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelPickerTrigger {
    pub instance_id: String,
    pub model: String,
    pub provider: Option<TriggerProvider>,
    pub selected_model: Option<ModelOption>,
    pub title: String,
    pub label: String,
    pub show_unavailable_badge: bool,
    pub disabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposerModelControl {
    Picker(Box<ModelPickerTrigger>),
    ProviderUnavailable {
        setup_instance_id: Option<String>,
        label: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ComposerProviderView {
    pub entries: Vec<ProviderInstanceEntry>,
    pub locked_provider: Option<String>,
    pub active_provider_status: Option<Value>,
    pub selected_instance_id: String,
    pub selected_provider: String,
    pub selected_model: String,
    pub model_options_by_instance: Vec<(String, Vec<ModelOption>)>,
    pub control: ComposerModelControl,
}

pub fn model_picker_trigger(
    entries: &[ProviderInstanceEntry],
    model_options_by_instance: &[(String, Vec<ModelOption>)],
    active_instance_id: &str,
    model: &str,
    disabled: bool,
) -> ModelPickerTrigger {
    let active_entry = entries
        .iter()
        .find(|entry| entry.instance_id == active_instance_id);
    let driver = active_entry.map(|entry| entry.driver_kind.as_str());
    let options = model_options_by_instance
        .iter()
        .find(|(instance_id, _)| instance_id == active_instance_id)
        .map(|(_, options)| options.as_slice())
        .unwrap_or_default();
    let selected_model = resolve_model_picker_selected_model(driver, model, options)
        .cloned()
        .or_else(|| retained_model_while_provider_locked(active_entry, model))
        .or_else(|| match driver {
            Some("opencode" | "antigravity") => None,
            _ => options.first().cloned(),
        });
    let title = match &selected_model {
        Some(selected) => get_trigger_display_model_name(selected, driver),
        None if model == ANTIGRAVITY_DEFAULT_MODEL || model.is_empty() => "Choose model".to_owned(),
        None => model.to_owned(),
    };
    let label = match &selected_model {
        Some(selected) => {
            let name = get_display_model_name(selected, false);
            if selected.is_unavailable {
                format!("{name} (Unavailable)")
            } else {
                name
            }
        }
        None => title.clone(),
    };
    ModelPickerTrigger {
        instance_id: active_instance_id.to_owned(),
        model: model.to_owned(),
        provider: active_entry.map(|entry| TriggerProvider {
            instance_id: entry.instance_id.clone(),
            driver_kind: entry.driver_kind.clone(),
            display_name: entry.display_name.clone(),
            accent_color: entry.accent_color.clone(),
            acp_registry_agent_id: entry.acp_registry_agent_id.clone(),
            acp_registry_icon_url: entry.acp_registry_icon_url.clone(),
            show_instance_badge: should_show_instance_badge(entry, entries),
        }),
        show_unavailable_badge: selected_model
            .as_ref()
            .is_some_and(|selected| selected.is_unavailable),
        selected_model,
        title,
        label,
        disabled,
    }
}

pub fn derive_composer_provider_view(context: ComposerContext<'_>) -> ComposerProviderView {
    let providers = context.providers.unwrap_or_default();
    let thread = context.thread;
    let thread_selection = thread.and_then(|thread| thread.model_selection.as_ref());
    let project_selection = context.project_default_model_selection;
    let started = thread.is_some_and(|thread| thread.started);
    let runtime_instance = thread.and_then(|thread| thread.runtime_provider_instance_id.as_deref());
    let thread_instance = thread_selection.map(|selection| selection.instance_id.as_str());
    let project_instance = project_selection.map(|selection| selection.instance_id.as_str());

    let entries = provider_instance_entries_for(providers, context.settings, context.project_id);
    let locked_provider = derive_locked_provider(
        started,
        thread.and_then(|thread| thread.runtime_provider_name.as_deref()),
        None,
        thread_instance.or(project_instance),
        providers,
    );
    let candidates = [runtime_instance, thread_instance, project_instance];
    let locked_instance_id = runtime_instance.or(thread_instance);
    let active_provider_status = resolve_composer_provider_selection(
        &entries,
        &candidates,
        locked_provider.as_deref(),
        locked_instance_id,
    )
    .selected_entry
    .map(|entry| entry.snapshot.clone());

    let composer_locked_provider = locked_provider
        .as_deref()
        .filter(|_| !thread.is_some_and(|thread| thread.supports_provider_handoff));
    let selection = resolve_composer_provider_selection(
        &entries,
        &candidates,
        composer_locked_provider,
        locked_instance_id,
    );
    let selected_instance_id = selection
        .selected_entry
        .map_or(NO_PROVIDER_INSTANCE_ID, |entry| entry.instance_id.as_str())
        .to_owned();
    let selected_provider = selection
        .selected_entry
        .map_or(selection.requested_driver_kind.as_str(), |entry| {
            entry.driver_kind.as_str()
        })
        .to_owned();
    let selected_model = derive_effective_composer_model(
        started,
        providers,
        &selected_provider,
        &selected_instance_id,
        thread_selection,
        project_selection,
        context.settings,
    );
    let model_options_by_instance: Vec<(String, Vec<ModelOption>)> = entries
        .iter()
        .map(|entry| {
            let selected =
                (entry.instance_id == selected_instance_id).then_some(selected_model.as_str());
            (
                entry.instance_id.clone(),
                get_app_model_options_for_instance(context.settings, entry, selected, true),
            )
        })
        .collect();
    let picker_model = if model_options_by_instance
        .iter()
        .find(|(instance_id, _)| *instance_id == selected_instance_id)
        .is_some_and(|(_, options)| options.iter().any(|option| option.slug == selected_model))
    {
        selected_model.clone()
    } else {
        normalize_model_slug(Some(&selected_model), &selected_provider)
            .unwrap_or_else(|| selected_model.clone())
    };

    let no_provider_available = selection.selected_entry.is_none();
    let provider_catalog_pending = no_provider_available && context.providers.is_none();
    let control = if no_provider_available && !provider_catalog_pending {
        let setup_instance_id = selection
            .unavailable_provider_instance_id
            .clone()
            .or_else(|| {
                composer_locked_provider
                    .is_none()
                    .then(|| {
                        entries
                            .iter()
                            .find(|entry| has_provider_setup(&entry.snapshot))
                            .map(|entry| entry.instance_id.clone())
                    })
                    .flatten()
            });
        ComposerModelControl::ProviderUnavailable {
            label: if setup_instance_id.is_some() {
                "Open provider settings"
            } else {
                "No provider available"
            }
            .to_owned(),
            setup_instance_id,
        }
    } else {
        let (active_instance_id, model) = if provider_catalog_pending {
            (
                thread_selection
                    .map_or(selected_instance_id.as_str(), |selection| {
                        selection.instance_id.as_str()
                    })
                    .to_owned(),
                thread_selection
                    .map_or(picker_model.as_str(), |selection| selection.model.as_str())
                    .to_owned(),
            )
        } else {
            (selected_instance_id.clone(), picker_model)
        };
        ComposerModelControl::Picker(Box::new(model_picker_trigger(
            &entries,
            &model_options_by_instance,
            &active_instance_id,
            &model,
            provider_catalog_pending,
        )))
    };

    ComposerProviderView {
        locked_provider,
        active_provider_status,
        selected_instance_id,
        selected_provider,
        selected_model,
        model_options_by_instance,
        control,
        entries,
    }
}
