use t3_thread_model::entries::Role;
use t3_thread_model::presentation::{live_work_entry_label, work_entry_display_label};
use t3_thread_model::{RowContent, TimelineRow};

use crate::model::TimelineEntry;

pub fn clock_label(iso: &str) -> String {
    let Some(ms) = t3_shell_model::iso::parse(iso) else {
        return String::new();
    };
    let seconds = (ms / 1000) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&seconds, &mut tm) }.is_null() {
        return String::new();
    }
    let hour = match tm.tm_hour % 12 {
        0 => 12,
        hour => hour,
    };
    let meridiem = if tm.tm_hour < 12 { "AM" } else { "PM" };
    format!("{hour}:{:02} {meridiem}", tm.tm_min)
}

pub fn entries(rows: &[TimelineRow], workspace_root: Option<&str>) -> Vec<TimelineEntry> {
    let mut entries = Vec::new();
    for row in rows {
        match &row.content {
            RowContent::Message(message) => {
                let message = &message.message;
                match message.role {
                    Role::User => entries.push(TimelineEntry::User {
                        text: message.text.clone().into(),
                        time: clock_label(&message.created_at).into(),
                    }),
                    Role::Assistant if !message.text.is_empty() => {
                        entries.push(TimelineEntry::Assistant {
                            text: message.text.clone().into(),
                        })
                    }
                    Role::Assistant => {}
                }
            }
            RowContent::ProposedPlan(plan) => entries.push(TimelineEntry::Assistant {
                text: plan.plan_markdown.clone().into(),
            }),
            RowContent::TurnFold { label, .. } | RowContent::AttemptFold { label, .. } => entries
                .push(TimelineEntry::WorkedFor {
                    label: label.clone().into(),
                }),
            RowContent::Working { label, .. } => entries.push(TimelineEntry::Working {
                label: label.clone().into(),
            }),
            RowContent::Thinking { label, .. } => entries.push(TimelineEntry::Working {
                label: label.clone().unwrap_or_else(|| "Thinking".into()).into(),
            }),
            RowContent::WorkToggle { summary, .. } => entries.push(TimelineEntry::Work {
                label: summary.clone().into(),
                detail: None,
            }),
            RowContent::WorkLive { entry, active, .. } => entries.push(TimelineEntry::Work {
                label: live_work_entry_label(entry, workspace_root, *active).into(),
                detail: entry.command.clone().map(Into::into),
            }),
            RowContent::Work {
                entries: work,
                display_label,
                ..
            } => {
                for entry in work {
                    let label = display_label
                        .clone()
                        .filter(|_| work.len() == 1)
                        .unwrap_or_else(|| work_entry_display_label(entry, workspace_root));
                    entries.push(TimelineEntry::Work {
                        label: label.into(),
                        detail: entry
                            .command
                            .clone()
                            .or_else(|| entry.detail.clone())
                            .map(Into::into),
                    });
                }
            }
            _ => {}
        }
    }
    entries
}
