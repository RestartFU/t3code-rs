use std::sync::Arc;

use gpui::SharedString;

use crate::markdown::{self, Document};
pub use t3_shell_model::sections::SectionKind;
pub use t3_shell_model::thread_status::{ThreadStatusIcon, ThreadStatusTone};

#[derive(Clone, Debug)]
pub struct StatusPill {
    pub icon: ThreadStatusIcon,
    pub tone: ThreadStatusTone,
    pub label: SharedString,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnvironmentInfo {
    pub id: String,
    pub label: String,
    pub machine: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SidebarRow {
    pub key: SharedString,
    pub thread_id: SharedString,
    pub title: SharedString,
    pub project_name: SharedString,
    pub project_monogram: SharedString,
    pub project_color: &'static str,
    pub environment: Option<SharedString>,
    pub machine: Option<SharedString>,
    pub model: SharedString,
    pub provider: SharedString,
    pub runtime_mode: SharedString,
    pub branch: Option<SharedString>,
    pub time: SharedString,
    pub status: Option<StatusPill>,
    pub pinned: bool,
    pub recedes: bool,
    pub pull_request: Option<u64>,
    pub issues: usize,
    pub subagents: u32,
    pub terminals: u32,
}

#[derive(Clone, Debug)]
pub struct SidebarSection {
    pub kind: SectionKind,
    pub rows: Vec<SidebarRow>,
    pub total: usize,
    pub expanded: bool,
}

#[derive(Clone, Debug, Default)]
pub struct SidebarModel {
    pub sections: Vec<SidebarSection>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Disclosure {
    Run(String),
    Attempt(String),
    Group(String),
}

#[derive(Clone, Debug)]
pub enum TimelineEntry {
    User {
        document: Document,
        time: SharedString,
    },
    Assistant {
        document: Document,
    },
    Work {
        label: SharedString,
        detail: Option<SharedString>,
        toggle: Option<(Disclosure, bool)>,
    },
    WorkedFor {
        label: SharedString,
        toggle: Option<(Disclosure, bool)>,
    },
    Working {
        label: SharedString,
    },
}

impl TimelineEntry {
    pub fn user(text: &str, time: impl Into<SharedString>) -> Self {
        Self::User {
            document: Arc::new(markdown::parse(text)),
            time: time.into(),
        }
    }

    pub fn assistant(text: &str) -> Self {
        Self::Assistant {
            document: Arc::new(markdown::parse(text)),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ThreadView {
    pub project_name: SharedString,
    pub project_monogram: SharedString,
    pub project_color: &'static str,
    pub title: SharedString,
    pub entries: Vec<TimelineEntry>,
    pub model_label: SharedString,
    pub model_unavailable: bool,
    pub provider: SharedString,
    pub banner: Option<t3_provider_model::ProviderStatusBanner>,
    pub banner_dismissal_key: Option<String>,
    pub runtime_mode: SharedString,
    pub branch: Option<SharedString>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    Disconnected,
    Connecting,
    Connected,
    Reconnecting { attempt: u32 },
}
