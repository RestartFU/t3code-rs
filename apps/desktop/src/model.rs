use gpui::SharedString;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StatusKind {
    Approval,
    Input,
    Request,
    Connecting,
    Working,
    Waiting,
    Failed,
    Limited,
    PlanReady,
    Done,
}

#[derive(Clone, Debug)]
pub struct StatusPill {
    pub kind: StatusKind,
    pub label: SharedString,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SectionKind {
    Pinned,
    Active,
    Working,
    Snoozed,
    Settled,
}

impl SectionKind {
    pub fn label(self) -> &'static str {
        match self {
            SectionKind::Pinned => "Pinned",
            SectionKind::Active => "Inbox",
            SectionKind::Working => "Working",
            SectionKind::Snoozed => "Snoozed",
            SectionKind::Settled => "Settled",
        }
    }

    pub fn is_shelf(self) -> bool {
        matches!(
            self,
            SectionKind::Working | SectionKind::Snoozed | SectionKind::Settled
        )
    }

    pub fn uses_slim_rows(self) -> bool {
        matches!(self, SectionKind::Snoozed | SectionKind::Settled)
    }
}

#[derive(Clone, Debug)]
pub struct SidebarRow {
    pub key: SharedString,
    pub title: SharedString,
    pub project_name: SharedString,
    pub environment: Option<SharedString>,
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

#[derive(Clone, Debug)]
pub enum TimelineEntry {
    User {
        text: SharedString,
        time: SharedString,
    },
    Assistant {
        text: SharedString,
    },
    Work {
        label: SharedString,
        detail: Option<SharedString>,
    },
    WorkedFor {
        label: SharedString,
    },
}

#[derive(Clone, Debug, Default)]
pub struct ThreadView {
    pub project_name: SharedString,
    pub title: SharedString,
    pub entries: Vec<TimelineEntry>,
    pub model_label: SharedString,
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
