use serde_json::{json, Value};
use t3_provider_model::{
    get_provider_status_banner_key, get_provider_status_dismissal_key, get_provider_status_message,
    provider_status_banner, should_show_provider_status_banner, welcome_setup_for, BannerRole,
    BannerVariant, DismissedProviderStatusBanners, ProviderStatusBanner, WelcomeSetup,
};

fn provider() -> Value {
    json!({
        "instanceId": "codex-work",
        "driver": "codex",
        "enabled": true,
        "installed": true,
        "version": "1.0.0",
        "status": "ready",
        "auth": { "status": "authenticated" },
        "checkedAt": "2026-09-22T00:00:00Z",
        "models": [],
        "skills": [],
        "slashCommands": [],
        "compatibilityAdvisory": {
            "status": "unsupported",
            "message": "Unsupported version. Use 2.0.0.",
            "recommendedVersion": "2.0.0",
            "recommendedRange": null,
        },
    })
}

fn with(base: &Value, patch: Value) -> Value {
    let mut out = base.clone();
    for (key, value) in patch.as_object().unwrap() {
        out[key] = value.clone();
    }
    out
}

fn without(base: &Value, key: &str) -> Value {
    let mut out = base.clone();
    out.as_object_mut().unwrap().remove(key);
    out
}

fn shown_after_dismissing(dismissed: &Value, shown: &Value) -> bool {
    should_show_provider_status_banner(
        Some(shown),
        get_provider_status_banner_key(Some(shown))
            == get_provider_status_banner_key(Some(dismissed)),
    )
}

#[test]
fn shows_and_dismisses_a_warning_on_a_healthy_provider_then_clears_it_after_policy_relaxation() {
    let provider = provider();
    assert!(should_show_provider_status_banner(Some(&provider), false));
    assert!(!shown_after_dismissing(&provider, &provider));
    assert!(shown_after_dismissing(
        &provider,
        &with(&provider, json!({ "version": "1.0.1" }))
    ));
    let relaxed = with(
        &provider,
        json!({ "compatibilityAdvisory": {
            "status": "supported", "message": null, "recommendedVersion": "2.0.0", "recommendedRange": null,
        } }),
    );
    assert_eq!(get_provider_status_banner_key(Some(&relaxed)), None);
    assert_eq!(
        get_provider_status_banner_key(Some(&with(&provider, json!({ "status": "disabled" })))),
        None
    );
    let graceful = with(
        &provider,
        json!({ "compatibilityAdvisory": {
            "status": "graceful", "message": "Unsupported version. Use 2.0.0.",
            "recommendedVersion": "2.0.0", "recommendedRange": null,
        } }),
    );
    assert_eq!(get_provider_status_banner_key(Some(&graceful)), None);
    assert_eq!(get_provider_status_banner_key(None), None);
}

#[test]
fn keeps_a_dismissed_status_hidden_in_other_views_until_the_status_changes() {
    let failing = with(
        &without(&provider(), "compatibilityAdvisory"),
        json!({
            "instanceId": "codex-dismissal",
            "status": "error",
            "message": "Could not start Codex CLI.",
        }),
    );
    let mut dismissed = DismissedProviderStatusBanners::default();
    let key = get_provider_status_dismissal_key(Some("environment-a"), Some(&failing));
    assert!(!dismissed.is_dismissed(key.as_deref()));

    assert!(dismissed.dismiss(key.as_deref()));

    assert!(dismissed.is_dismissed(
        get_provider_status_dismissal_key(Some("environment-a"), Some(&failing)).as_deref()
    ));
    assert!(!dismissed.is_dismissed(
        get_provider_status_dismissal_key(
            Some("environment-a"),
            Some(&with(&failing, json!({ "message": "Codex exited." })))
        )
        .as_deref()
    ));
    assert!(!dismissed.is_dismissed(
        get_provider_status_dismissal_key(Some("environment-b"), Some(&failing)).as_deref()
    ));
    assert!(!dismissed.dismiss(None));
}

#[test]
fn sends_a_missing_or_signed_out_cli_to_welcome_when_the_server_can_set_it_up() {
    let provider = provider();
    let can_set_up = json!({ "setup": { "canInstall": true, "canAuthenticate": true } });
    let missing = json!({ "installed": false, "status": "error", "auth": { "status": "unknown" } });
    let signed_out = json!({ "status": "error", "auth": { "status": "unauthenticated" } });
    let both = |a: &Value, b: &Value| with(&with(&provider, a.clone()), b.clone());
    assert_eq!(
        welcome_setup_for(&both(&missing, &can_set_up)),
        Some(WelcomeSetup::Install)
    );
    assert_eq!(
        welcome_setup_for(&both(&signed_out, &can_set_up)),
        Some(WelcomeSetup::SignIn)
    );
    assert_eq!(welcome_setup_for(&with(&provider, missing)), None);
    assert_eq!(welcome_setup_for(&with(&provider, signed_out)), None);
    assert_eq!(welcome_setup_for(&with(&provider, can_set_up)), None);
}

#[test]
fn antigravity_with_unknown_restart_auth_is_not_a_failure() {
    let antigravity = json!({
        "instanceId": "antigravity",
        "driver": "antigravity",
        "installed": true,
        "status": "warning",
        "auth": { "status": "unknown" },
    });
    assert_eq!(get_provider_status_banner_key(Some(&antigravity)), None);
    assert!(get_provider_status_banner_key(Some(&with(
        &antigravity,
        json!({ "installed": false })
    )))
    .is_some());
}

#[test]
fn messages_explain_what_to_do() {
    let base = without(&provider(), "compatibilityAdvisory");
    let message = |patch: Value| get_provider_status_message(&with(&base, patch));
    assert_eq!(
        message(json!({ "message": "Codex exited." })),
        "Codex exited."
    );
    assert_eq!(
        message(
            json!({ "installed": false, "setup": { "canInstall": true, "canAuthenticate": false } })
        ),
        "Open provider setup to install Codex on this environment."
    );
    assert_eq!(
        message(
            json!({ "auth": { "status": "unauthenticated" }, "setup": { "canInstall": false, "canAuthenticate": true } })
        ),
        "Open provider setup to sign in."
    );
    assert_eq!(
        message(json!({ "auth": { "status": "unauthenticated" } })),
        "Sign in via the CLI to authenticate again."
    );
    assert_eq!(
        message(json!({ "status": "error", "displayName": "  Work  " })),
        "Work provider is unavailable."
    );
    assert_eq!(
        message(json!({ "status": "warning", "driver": "claudeAgent" })),
        "Claude Agent provider has limited availability."
    );
    assert_eq!(
        message(json!({})),
        "No models are available for this provider."
    );
    assert_eq!(
        message(json!({
            "message": "Codex exited.",
            "compatibilityAdvisory": { "status": "broken", "message": "Broken release." },
        })),
        "Broken release."
    );
    assert_eq!(
        message(json!({
            "auth": { "status": "unauthenticated" },
            "compatibilityAdvisory": { "status": "broken", "message": "Broken release." },
        })),
        "Sign in via the CLI to authenticate again."
    );
}

#[test]
fn setup_banners_name_the_computer_only_for_providers_the_viewer_can_manage() {
    let missing = with(
        &without(&provider(), "compatibilityAdvisory"),
        json!({
            "instanceId": "codex",
            "installed": false,
            "status": "error",
            "auth": { "status": "unknown" },
            "setup": { "canInstall": true, "canAuthenticate": true },
        }),
    );
    assert_eq!(
        provider_status_banner(Some(&missing), Some("task"), true),
        Some(ProviderStatusBanner::Setup {
            instance_id: "codex".into(),
            setup: WelcomeSetup::Install,
            title: "Codex is not set up on task".into(),
            description: "Install it and sign in. It takes about a minute.".into(),
            button: "Set up Codex".into(),
            dismiss_label: "Dismiss Codex setup".into(),
        })
    );
    let signed_out = with(
        &missing,
        json!({ "installed": true, "auth": { "status": "unauthenticated" } }),
    );
    let Some(ProviderStatusBanner::Setup {
        title, description, ..
    }) = provider_status_banner(Some(&signed_out), None, true)
    else {
        panic!("expected a setup banner");
    };
    assert_eq!(title, "Codex is not signed in on this computer");
    assert_eq!(description, "Sign in to use it here.");

    assert_eq!(
        provider_status_banner(Some(&missing), Some("task"), false),
        Some(ProviderStatusBanner::Status {
            instance_id: "codex".into(),
            variant: BannerVariant::Error,
            role: BannerRole::Alert,
            title: "Codex provider status".into(),
            message: "Open provider setup to install Codex on this environment.".into(),
            show_open_provider_setup: true,
            refresh_label: "Refresh".into(),
            refresh_aria_label: "Refresh Codex provider status".into(),
            dismiss_label: "Dismiss Codex provider error".into(),
        })
    );
}

#[test]
fn status_banners_follow_compatibility_and_auth() {
    let unsupported = provider();
    let Some(ProviderStatusBanner::Status {
        variant,
        role,
        title,
        message,
        show_open_provider_setup,
        dismiss_label,
        ..
    }) = provider_status_banner(Some(&unsupported), Some("task"), true)
    else {
        panic!("expected a status banner");
    };
    assert_eq!(variant, BannerVariant::Warning);
    assert_eq!(role, BannerRole::Status);
    assert_eq!(title, "Codex 1.0.0 is unsupported");
    assert_eq!(message, "Unsupported version. Use 2.0.0.");
    assert!(!show_open_provider_setup);
    assert_eq!(dismiss_label, "Dismiss Codex provider ready");

    let broken = with(
        &unsupported,
        json!({
            "status": "warning",
            "compatibilityAdvisory": { "status": "broken", "message": null,
                "recommendedVersion": null, "recommendedRange": null },
            "message": "Codex 1.0.0 crashes on start.",
        }),
    );
    let Some(ProviderStatusBanner::Status {
        variant,
        role,
        title,
        message,
        ..
    }) = provider_status_banner(Some(&broken), None, false)
    else {
        panic!("expected a status banner");
    };
    assert_eq!(variant, BannerVariant::Error);
    assert_eq!(role, BannerRole::Alert);
    assert_eq!(title, "Codex 1.0.0 is known to be broken");
    assert_eq!(message, "Codex 1.0.0 crashes on start.");

    let unauthenticated = with(
        &without(&unsupported, "compatibilityAdvisory"),
        json!({ "status": "error", "auth": { "status": "unauthenticated" }, "driver": "antigravity", "displayName": "Google" }),
    );
    let Some(ProviderStatusBanner::Status {
        title,
        message,
        show_open_provider_setup,
        ..
    }) = provider_status_banner(Some(&unauthenticated), None, false)
    else {
        panic!("expected a status banner");
    };
    assert_eq!(title, "Google is unauthenticated");
    assert_eq!(message, "Open provider setup to sign in with Google.");
    assert!(show_open_provider_setup);

    assert_eq!(
        provider_status_banner(
            Some(&without(&unsupported, "compatibilityAdvisory")),
            None,
            true
        ),
        None
    );
}
