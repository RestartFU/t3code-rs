use std::collections::HashSet;

use serde_json::Value;

use crate::contracts::{format_provider_driver_kind_label, js_trim};
use crate::instances::{flag, text};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompatibilityAdvisory {
    pub status: String,
    pub message: Option<String>,
}

fn auth_status(status: &Value) -> &str {
    status
        .pointer("/auth/status")
        .and_then(Value::as_str)
        .unwrap_or("")
}

fn state(status: &Value) -> &str {
    text(status, "status").unwrap_or("")
}

fn compatibility_advisory(status: &Value) -> Option<CompatibilityAdvisory> {
    let advisory = status.get("compatibilityAdvisory")?;
    Some(CompatibilityAdvisory {
        status: text(advisory, "status")?.to_owned(),
        message: text(advisory, "message").map(str::to_owned),
    })
}

fn setup_flag(status: &Value, key: &str) -> bool {
    status
        .get("setup")
        .and_then(|setup| setup.get(key))
        .and_then(Value::as_bool)
        == Some(true)
}

pub fn get_incompatible_version(status: &Value) -> Option<CompatibilityAdvisory> {
    if state(status) == "error" && auth_status(status) == "unauthenticated" {
        return None;
    }
    let advisory = compatibility_advisory(status)?;
    (advisory.status == "broken" || (state(status) == "ready" && advisory.status == "unsupported"))
        .then_some(advisory)
}

pub fn get_provider_status_banner_key(status: Option<&Value>) -> Option<String> {
    let status = status?;
    if state(status) == "disabled" {
        return None;
    }
    let instance_id = text(status, "instanceId").unwrap_or("");
    if let Some(incompatible) = get_incompatible_version(status) {
        return Some(
            [
                instance_id,
                &incompatible.status,
                text(status, "version").unwrap_or(""),
                incompatible.message.as_deref().unwrap_or(""),
            ]
            .join("\u{0}"),
        );
    }
    if state(status) == "ready" {
        return None;
    }
    if text(status, "driver") == Some("antigravity")
        && flag(status, "installed")
        && state(status) == "warning"
        && auth_status(status) == "unknown"
    {
        return None;
    }
    Some(
        [
            instance_id,
            state(status),
            auth_status(status),
            text(status, "message").unwrap_or(""),
        ]
        .join("\u{0}"),
    )
}

pub fn should_show_provider_status_banner(status: Option<&Value>, is_dismissed: bool) -> bool {
    get_provider_status_banner_key(status).is_some() && !is_dismissed
}

pub fn get_provider_status_dismissal_key(
    environment_id: Option<&str>,
    status: Option<&Value>,
) -> Option<String> {
    let banner_key = get_provider_status_banner_key(status)?;
    Some(format!("{}\u{0}{banner_key}", environment_id.unwrap_or("")))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DismissedProviderStatusBanners(HashSet<String>);

impl DismissedProviderStatusBanners {
    pub fn dismiss(&mut self, dismissal_key: Option<&str>) -> bool {
        dismissal_key.is_some_and(|key| self.0.insert(key.to_owned()))
    }

    pub fn is_dismissed(&self, dismissal_key: Option<&str>) -> bool {
        dismissal_key.is_some_and(|key| self.0.contains(key))
    }
}

pub fn has_provider_setup(status: &Value) -> bool {
    text(status, "driver") == Some("antigravity")
        || setup_flag(status, "canAuthenticate")
        || setup_flag(status, "canInstall")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WelcomeSetup {
    Install,
    SignIn,
}

pub fn welcome_setup_for(status: &Value) -> Option<WelcomeSetup> {
    if !flag(status, "installed") {
        return setup_flag(status, "canInstall").then_some(WelcomeSetup::Install);
    }
    (auth_status(status) == "unauthenticated" && setup_flag(status, "canAuthenticate"))
        .then_some(WelcomeSetup::SignIn)
}

pub fn provider_name(status: &Value) -> String {
    text(status, "displayName")
        .map(js_trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format_provider_driver_kind_label(text(status, "driver").unwrap_or("")))
}

pub fn get_provider_status_message(status: &Value) -> String {
    if auth_status(status) != "unauthenticated" {
        if let Some(message) = compatibility_advisory(status)
            .filter(|advisory| advisory.status == "broken")
            .and_then(|advisory| advisory.message)
        {
            return message;
        }
    }
    if let Some(message) = text(status, "message") {
        return message.to_owned();
    }
    let name = provider_name(status);
    if !flag(status, "installed") && has_provider_setup(status) {
        return format!(
            "Open provider setup to install {} on this environment.",
            format_provider_driver_kind_label(text(status, "driver").unwrap_or(""))
        );
    }
    if auth_status(status) == "unauthenticated" {
        if has_provider_setup(status) {
            return if text(status, "driver") == Some("antigravity") {
                "Open provider setup to sign in with Google."
            } else {
                "Open provider setup to sign in."
            }
            .to_owned();
        }
        return "Sign in via the CLI to authenticate again.".to_owned();
    }
    match state(status) {
        "ready" => "No models are available for this provider.".to_owned(),
        "error" => format!("{name} provider is unavailable."),
        _ => format!("{name} provider has limited availability."),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerVariant {
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerRole {
    Status,
    Alert,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderStatusBanner {
    Setup {
        instance_id: String,
        setup: WelcomeSetup,
        title: String,
        description: String,
        button: String,
        dismiss_label: String,
    },
    Status {
        instance_id: String,
        variant: BannerVariant,
        role: BannerRole,
        title: String,
        message: String,
        show_open_provider_setup: bool,
        refresh_label: String,
        refresh_aria_label: String,
        dismiss_label: String,
    },
}

pub fn provider_status_banner(
    status: Option<&Value>,
    environment_label: Option<&str>,
    can_manage_providers: bool,
) -> Option<ProviderStatusBanner> {
    let status = status?;
    get_provider_status_banner_key(Some(status))?;
    let provider = provider_name(status);
    let instance_id = text(status, "instanceId").unwrap_or("").to_owned();
    if let Some(setup) = can_manage_providers
        .then(|| welcome_setup_for(status))
        .flatten()
    {
        let computer = environment_label.unwrap_or("this computer");
        let (title, description) = match setup {
            WelcomeSetup::Install => (
                format!("{provider} is not set up on {computer}"),
                "Install it and sign in. It takes about a minute.",
            ),
            WelcomeSetup::SignIn => (
                format!("{provider} is not signed in on {computer}"),
                "Sign in to use it here.",
            ),
        };
        return Some(ProviderStatusBanner::Setup {
            instance_id,
            setup,
            title,
            description: description.to_owned(),
            button: format!("Set up {provider}"),
            dismiss_label: format!("Dismiss {provider} setup"),
        });
    }
    let is_unauthenticated = state(status) == "error" && auth_status(status) == "unauthenticated";
    let incompatible = get_incompatible_version(status);
    let version = text(status, "version").unwrap_or("");
    let title = if is_unauthenticated {
        format!("{provider} is unauthenticated")
    } else {
        match &incompatible {
            Some(advisory) if advisory.status == "broken" => {
                format!("{provider} {version} is known to be broken")
            }
            Some(_) => format!("{provider} {version} is unsupported"),
            None => format!("{provider} provider status"),
        }
    };
    let message = incompatible
        .as_ref()
        .and_then(|advisory| advisory.message.clone())
        .unwrap_or_else(|| get_provider_status_message(status));
    let broken = incompatible
        .as_ref()
        .is_some_and(|advisory| advisory.status == "broken");
    let is_warning = !broken && (state(status) == "warning" || incompatible.is_some());
    let dismiss_label = match state(status) {
        "error" => format!("Dismiss {provider} provider error"),
        "warning" => format!("Dismiss {provider} provider warning"),
        "ready" => format!("Dismiss {provider} provider ready"),
        _ => format!("Dismiss {provider} provider disabled"),
    };
    Some(ProviderStatusBanner::Status {
        instance_id,
        variant: if is_warning {
            BannerVariant::Warning
        } else {
            BannerVariant::Error
        },
        role: if incompatible.is_some() && !broken {
            BannerRole::Status
        } else {
            BannerRole::Alert
        },
        title,
        message,
        show_open_provider_setup: has_provider_setup(status),
        refresh_label: "Refresh".to_owned(),
        refresh_aria_label: format!("Refresh {provider} provider status"),
        dismiss_label,
    })
}
