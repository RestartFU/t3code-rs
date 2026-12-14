use serde_json::{json, Value};
use t3_provider_model::composer::{
    derive_effective_composer_model, derive_locked_provider, resolve_composer_provider_selection,
    resolve_model_picker_selected_model,
};
use t3_provider_model::instances::{
    apply_provider_instance_settings, derive_provider_instance_entries,
    resolve_selectable_provider_instance_entry, should_show_instance_badge,
};
use t3_provider_model::options::{
    get_app_model_options_for_instance, resolve_app_model_selection_for_instance, ResolutionOptions,
};
use t3_provider_model::{provider_instance_entries_for, ModelSelection};

fn provider(driver: &str, instance_id: &str, models: &[&str]) -> Value {
    json!({
        "instanceId": instance_id,
        "driver": driver,
        "enabled": true,
        "installed": true,
        "version": null,
        "status": "ready",
        "auth": { "status": "authenticated" },
        "checkedAt": "2026-01-01T00:00:00.000Z",
        "models": models.iter().map(|slug| json!({
            "slug": slug, "name": slug, "isCustom": false, "capabilities": {},
        })).collect::<Vec<_>>(),
        "slashCommands": [],
        "skills": [],
    })
}

fn with(base: Value, patch: Value) -> Value {
    let mut out = base;
    for (key, value) in patch.as_object().unwrap() {
        out[key] = value.clone();
    }
    out
}

fn settings_with_provider_instances() -> Value {
    json!({
        "providerInstances": {
            "claudeAgent": { "driver": "claudeAgent", "config": { "customModels": [] } },
            "claude_openrouter": { "driver": "claudeAgent", "config": { "customModels": ["openai/gpt-5.5"] } },
        },
        "projectSettingsOverrides": {},
    })
}

fn selectable(providers: &[Value], requested: Option<&str>) -> Option<String> {
    let entries = derive_provider_instance_entries(providers);
    let refs: Vec<_> = entries.iter().collect();
    resolve_selectable_provider_instance_entry(&refs, requested)
        .map(|entry| entry.instance_id.clone())
}

#[test]
fn uses_settings_when_a_streamed_snapshot_still_reports_a_disabled_default_as_enabled() {
    let entries = derive_provider_instance_entries(&[provider("codex", "codex", &[])]);
    let entries = apply_provider_instance_settings(
        entries,
        &json!({
            "providerInstances": { "codex": { "driver": "codex", "enabled": false } },
            "projectSettingsOverrides": {},
        }),
        None,
    );
    assert!(!entries[0].enabled);
}

#[test]
fn falls_back_to_the_first_enabled_and_available_instance() {
    let providers = [
        with(provider("codex", "codex", &[]), json!({ "enabled": false })),
        provider("claudeAgent", "claudeAgent", &[]),
    ];
    assert_eq!(
        selectable(&providers, Some("codex")).as_deref(),
        Some("claudeAgent")
    );
}

#[test]
fn prefers_a_ready_instance_over_an_enabled_one_whose_driver_cannot_start() {
    let providers = [
        with(
            provider("codex", "codex", &[]),
            json!({ "status": "error" }),
        ),
        provider("claudeAgent", "claudeAgent", &[]),
    ];
    assert_eq!(selectable(&providers, None).as_deref(), Some("claudeAgent"));
}

#[test]
fn keeps_a_requested_instance_even_when_its_probe_errored() {
    let providers = [
        with(
            provider("codex", "codex", &[]),
            json!({ "status": "error" }),
        ),
        provider("claudeAgent", "claudeAgent", &[]),
    ];
    assert_eq!(
        selectable(&providers, Some("codex")).as_deref(),
        Some("codex")
    );
}

#[test]
fn does_not_invent_an_errored_instance_as_a_new_user_default() {
    let providers = [with(
        provider("codex", "codex", &[]),
        json!({ "status": "error" }),
    )];
    assert_eq!(selectable(&providers, None), None);
}

#[test]
fn offers_a_warning_providers_models_on_its_usable_sub_providers_only() {
    let fx = |sub_provider: &str| {
        json!({
            "instanceId": "fx", "driver": "fx", "enabled": true, "installed": true,
            "status": "warning", "auth": { "status": "authenticated" },
            "models": [
                { "slug": "default", "name": "default", "isCustom": false, "isDefault": true },
                { "slug": "gpt-5.5", "name": "gpt-5.5", "isCustom": false, "subProvider": sub_provider },
            ],
            "subProviders": [
                { "name": "Gateway" },
                { "name": "Codex", "unavailableReason": "Signed out." },
            ],
        })
    };
    let claude = provider("claudeAgent", "claudeAgent", &[]);
    assert_eq!(
        selectable(&[fx("Gateway"), claude.clone()], None).as_deref(),
        Some("fx")
    );
    assert_eq!(
        selectable(&[fx("Codex"), claude], None).as_deref(),
        Some("claudeAgent")
    );
}

#[test]
fn falls_back_when_the_selected_model_is_hidden() {
    let providers = [provider(
        "claudeAgent",
        "claudeAgent",
        &["claude-opus-4-6", "claude-sonnet-4-6"],
    )];
    let mut settings = settings_with_provider_instances();
    settings["providerModelPreferences"] =
        json!({ "claudeAgent": { "hiddenModels": ["claude-opus-4-6"], "modelOrder": [] } });
    for preserve_unavailable_selection in [false, true] {
        assert_eq!(
            resolve_app_model_selection_for_instance(
                "claudeAgent",
                &settings,
                &providers,
                Some("claude-opus-4-6"),
                ResolutionOptions {
                    preserve_unavailable_selection,
                    preserve_hidden_selection: false,
                },
            )
            .as_deref(),
            Some("claude-sonnet-4-6")
        );
    }
}

#[test]
fn falls_back_instead_of_resolving_a_custom_slug_against_the_wrong_instance() {
    let providers = [
        provider("claudeAgent", "claudeAgent", &["claude-sonnet-4-6"]),
        provider("claudeAgent", "claude_openrouter", &["claude-sonnet-4-6"]),
    ];
    assert_eq!(
        resolve_app_model_selection_for_instance(
            "claudeAgent",
            &settings_with_provider_instances(),
            &providers,
            Some("openai/gpt-5.5"),
            ResolutionOptions::default(),
        )
        .as_deref(),
        Some("claude-sonnet-4-6")
    );
}

#[test]
fn preserves_a_selected_model_when_a_catalog_refresh_no_longer_contains_it() {
    for (driver, available, missing) in [
        ("pi", "default", "anthropic/claude-sonnet-4"),
        ("acpRegistry", "default", "gateway/chosen-model"),
        ("opencode", "opencode/big-pickle", "opencode/kimi-k3"),
        ("antigravity", "gemini-3.1-pro", "gemini-3.1-pro-high"),
        ("cursor", "auto-smart", "claude-opus-5-5"),
    ] {
        let providers = [provider(driver, driver, &[available])];
        let resolve = |preserve_unavailable_selection| {
            resolve_app_model_selection_for_instance(
                driver,
                &settings_with_provider_instances(),
                &providers,
                Some(missing),
                ResolutionOptions {
                    preserve_unavailable_selection,
                    preserve_hidden_selection: false,
                },
            )
        };
        assert_eq!(resolve(true).as_deref(), Some(missing), "{driver}");
        assert_eq!(resolve(false).as_deref(), Some(available), "{driver}");
    }
}

#[test]
fn keeps_a_codex_threads_stored_model_when_a_catalog_refresh_omits_it() {
    let mut codex = provider("codex", "codex", &["gpt-6-astra"]);
    codex["models"][0]["isDefault"] = json!(true);
    let stored = ModelSelection::new("codex", "gpt-6.2-sol");
    assert_eq!(
        derive_effective_composer_model(
            true,
            &[codex],
            "codex",
            "codex",
            Some(&stored),
            None,
            &settings_with_provider_instances(),
        ),
        "gpt-6.2-sol"
    );
}

#[test]
fn keeps_a_started_threads_saved_model_after_the_user_hides_it() {
    let mut codex = provider("codex", "codex", &["gpt-6.1-sol", "gpt-6-astra"]);
    codex["models"][1]["isDefault"] = json!(true);
    let providers = [codex];
    let mut settings = settings_with_provider_instances();
    settings["providerModelPreferences"] =
        json!({ "codex": { "hiddenModels": ["gpt-6.1-sol"], "modelOrder": [] } });
    let stored = ModelSelection::new("codex", "gpt-6.1-sol");
    let selected = derive_effective_composer_model(
        true,
        &providers,
        "codex",
        "codex",
        Some(&stored),
        None,
        &settings,
    );
    assert_eq!(selected, "gpt-6.1-sol");
    let entry = &derive_provider_instance_entries(&providers)[0];
    let options = get_app_model_options_for_instance(&settings, entry, Some(&selected), true);
    assert_eq!(
        resolve_model_picker_selected_model(Some("codex"), &selected, &options)
            .map(|model| model.slug.as_str()),
        Some("gpt-6.1-sol")
    );
    let slugs: Vec<String> =
        get_app_model_options_for_instance(&settings, entry, Some("gpt-6-astra"), true)
            .into_iter()
            .map(|option| option.slug)
            .collect();
    assert_eq!(slugs, ["gpt-6-astra"]);
}

#[test]
fn orders_options_by_the_instances_model_order_and_appends_custom_models() {
    let providers = [provider(
        "claudeAgent",
        "claude_openrouter",
        &["a", "b", "c"],
    )];
    let mut settings = settings_with_provider_instances();
    settings["providerModelPreferences"] =
        json!({ "claude_openrouter": { "hiddenModels": ["b"], "modelOrder": ["c"] } });
    let entry = &derive_provider_instance_entries(&providers)[0];
    let options = get_app_model_options_for_instance(&settings, entry, None, false);
    let slugs: Vec<(&str, bool)> = options
        .iter()
        .map(|option| (option.slug.as_str(), option.is_custom))
        .collect();
    assert_eq!(
        slugs,
        [("c", false), ("a", false), ("openai/gpt-5.5", true)]
    );
}

fn entry_value(driver: &str, instance_id: &str, patch: Value) -> Value {
    with(provider(driver, instance_id, &[]), patch)
}

#[test]
fn keeps_imported_history_selectable_through_its_custom_instance() {
    let providers = [
        entry_value("codex", "codex", json!({})),
        entry_value("claudeAgent", "claude_work", json!({})),
    ];
    let entries = derive_provider_instance_entries(&providers);
    let locked = derive_locked_provider(true, None, Some("codex"), Some("claude_work"), &providers);
    assert_eq!(locked.as_deref(), Some("claudeAgent"));
    let selection = resolve_composer_provider_selection(
        &entries,
        &[Some("claude_work")],
        locked.as_deref(),
        Some("claude_work"),
    );
    assert_eq!(
        selection
            .selected_entry
            .map(|entry| entry.instance_id.as_str()),
        Some("claude_work")
    );
}

#[test]
fn keeps_the_session_driver_authoritative_over_instance_and_draft_selections() {
    let providers = [
        entry_value("claudeAgent", "claude_work", json!({})),
        entry_value("ollama", "local_models", json!({})),
    ];
    assert_eq!(
        derive_locked_provider(
            true,
            Some("ollama"),
            Some("claude_work"),
            Some("claude_work"),
            &providers
        )
        .as_deref(),
        Some("ollama")
    );
    assert_eq!(
        derive_locked_provider(false, Some("ollama"), None, Some("claude_work"), &providers),
        None
    );
}

#[test]
fn keeps_a_signed_out_selection_instead_of_silently_switching_providers() {
    let providers = [
        entry_value("codex", "codex", json!({})),
        entry_value(
            "antigravity",
            "google_work",
            json!({
                "status": "error",
                "auth": { "status": "unauthenticated" },
                "models": [{ "slug": "gemini-pro", "name": "Gemini Pro", "isCustom": false, "capabilities": null }],
            }),
        ),
    ];
    let entries = derive_provider_instance_entries(&providers);
    let selection =
        resolve_composer_provider_selection(&entries, &[Some("google_work")], None, None);
    assert_eq!(
        selection
            .selected_entry
            .map(|entry| entry.instance_id.as_str()),
        Some("google_work")
    );
}

#[test]
fn does_not_continue_an_existing_antigravity_thread_in_another_profile_after_deletion() {
    let entries =
        derive_provider_instance_entries(&[entry_value("antigravity", "antigravity", json!({}))]);
    let selection = resolve_composer_provider_selection(
        &entries,
        &[Some("google_work")],
        Some("antigravity"),
        Some("google_work"),
    );
    assert!(selection.selected_entry.is_none());
    assert_eq!(
        selection.unavailable_provider_instance_id.as_deref(),
        Some("google_work")
    );
}

#[test]
fn sorts_each_drivers_default_instance_before_its_custom_instances() {
    let providers = [
        provider("claudeAgent", "claude_work", &[]),
        provider("codex", "codex", &[]),
        provider("claudeAgent", "claudeAgent", &[]),
        provider("codex", "codex_personal", &[]),
    ];
    let order: Vec<String> = provider_instance_entries_for(&providers, &json!({}), None)
        .into_iter()
        .map(|entry| entry.instance_id)
        .collect();
    assert_eq!(
        order,
        ["claudeAgent", "claude_work", "codex", "codex_personal"]
    );
}

#[test]
fn badges_instances_that_share_a_driver_or_carry_an_accent() {
    let providers = [
        provider("codex", "codex", &[]),
        provider("codex", "codex_personal", &[]),
        with(
            provider("claudeAgent", "claudeAgent", &[]),
            json!({ "accentColor": " #12abEF " }),
        ),
        provider("cursor", "cursor", &[]),
    ];
    let entries = derive_provider_instance_entries(&providers);
    let badges: Vec<bool> = entries
        .iter()
        .map(|entry| should_show_instance_badge(entry, &entries))
        .collect();
    assert_eq!(badges, [true, true, true, false]);
    assert_eq!(entries[1].display_name, "Codex Personal");
    assert_eq!(entries[2].accent_color.as_deref(), Some("#12abEF"));
}
