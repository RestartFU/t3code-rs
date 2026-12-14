use serde_json::{json, Value};
use t3_provider_model::{
    derive_composer_provider_view, get_provider_status_dismissal_key, provider_status_banner,
    should_show_provider_status_banner, ComposerContext, ComposerModelControl, ComposerThread,
    ModelOption, ModelPickerTrigger, ModelSelection, ProviderStatusBanner, TriggerProvider,
    WelcomeSetup,
};

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/upstream-0.1.16.json")).unwrap()
}

fn codex_thread(started: bool) -> ComposerThread {
    ComposerThread {
        model_selection: Some(ModelSelection::new("codex", "gpt-5.4")),
        started,
        ..ComposerThread::default()
    }
}

fn unavailable_codex_trigger(disabled: bool) -> ModelPickerTrigger {
    ModelPickerTrigger {
        instance_id: "codex".into(),
        model: "gpt-5.4".into(),
        provider: Some(TriggerProvider {
            instance_id: "codex".into(),
            driver_kind: "codex".into(),
            display_name: "Codex".into(),
            accent_color: None,
            acp_registry_agent_id: None,
            acp_registry_icon_url: None,
            show_instance_badge: false,
        }),
        selected_model: Some(ModelOption {
            is_unavailable: true,
            ..ModelOption::named("gpt-5.4")
        }),
        title: "gpt-5.4".into(),
        label: "gpt-5.4 (Unavailable)".into(),
        show_unavailable_badge: true,
        disabled,
    }
}

#[test]
fn a_machine_without_codex_shows_the_setup_banner_and_an_unavailable_model() {
    let fixture = fixture();
    let providers = fixture["providers"].as_array().unwrap();
    for started in [false, true] {
        let thread = codex_thread(started);
        let view = derive_composer_provider_view(ComposerContext {
            providers: Some(providers),
            settings: &fixture["settings"],
            project_id: None,
            project_default_model_selection: None,
            thread: Some(&thread),
        });

        let order: Vec<&str> = view
            .entries
            .iter()
            .map(|entry| entry.instance_id.as_str())
            .collect();
        assert_eq!(
            order,
            [
                "codex",
                "claudeAgent",
                "cursor",
                "opencode",
                "antigravity",
                "fx",
                "kiro",
                "muse",
                "pi"
            ]
        );
        assert_eq!(view.selected_instance_id, "codex");
        assert_eq!(view.selected_model, "gpt-5.4");
        assert_eq!(
            view.control,
            ComposerModelControl::Picker(Box::new(unavailable_codex_trigger(false)))
        );

        let status = view.active_provider_status.as_ref();
        assert!(should_show_provider_status_banner(status, false));
        assert_eq!(
            provider_status_banner(status, fixture["environmentLabel"].as_str(), true),
            Some(ProviderStatusBanner::Setup {
                instance_id: "codex".into(),
                setup: WelcomeSetup::Install,
                title: "Codex is not set up on task".into(),
                description: "Install it and sign in. It takes about a minute.".into(),
                button: "Set up Codex".into(),
                dismiss_label: "Dismiss Codex setup".into(),
            })
        );
        assert_eq!(
            get_provider_status_dismissal_key(Some("environment-a"), status).as_deref(),
            Some(
                "environment-a\u{0}codex\u{0}error\u{0}unknown\u{0}Could not start Codex CLI (`codex`). Check Settings → Providers → Codex → Binary path on the server. Installing ChatGPT or Codex desktop may not add codex to PATH."
            )
        );
    }
}

#[test]
fn a_viewer_who_cannot_manage_providers_gets_the_error_banner() {
    let fixture = fixture();
    let codex = &fixture["providers"][0];
    let Some(ProviderStatusBanner::Status {
        title,
        message,
        show_open_provider_setup,
        ..
    }) = provider_status_banner(Some(codex), Some("task"), false)
    else {
        panic!("expected a status banner");
    };
    assert_eq!(title, "Codex provider status");
    assert!(message.starts_with("Could not start Codex CLI (`codex`)."));
    assert!(show_open_provider_setup);
}

#[test]
fn before_the_server_config_arrives_the_trigger_shows_the_threads_model() {
    let thread = codex_thread(true);
    let view = derive_composer_provider_view(ComposerContext {
        providers: None,
        settings: &json!({}),
        project_id: None,
        project_default_model_selection: None,
        thread: Some(&thread),
    });
    let ComposerModelControl::Picker(trigger) = view.control else {
        panic!("expected the picker");
    };
    assert_eq!(trigger.instance_id, "codex");
    assert_eq!(trigger.model, "gpt-5.4");
    assert_eq!(trigger.provider, None);
    assert_eq!(trigger.title, "gpt-5.4");
    assert!(!trigger.show_unavailable_badge);
    assert!(trigger.disabled);
    assert_eq!(view.active_provider_status, None);
}

#[test]
fn with_codex_turned_off_no_provider_is_left_to_pick() {
    let fixture = fixture();
    let providers = fixture["providers"].as_array().unwrap();
    let settings =
        json!({ "providerInstances": { "codex": { "driver": "codex", "enabled": false } } });
    let thread = codex_thread(false);
    let view = derive_composer_provider_view(ComposerContext {
        providers: Some(providers),
        settings: &settings,
        project_id: None,
        project_default_model_selection: None,
        thread: Some(&thread),
    });
    assert_eq!(
        view.control,
        ComposerModelControl::ProviderUnavailable {
            setup_instance_id: Some("codex".into()),
            label: "Open provider settings".into(),
        }
    );
    assert_eq!(view.active_provider_status, None);
}
