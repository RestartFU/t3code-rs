use t3_thread_model::entries::Role;
use t3_thread_model::presentation::{live_work_entry_label, work_entry_display_label};
use t3_thread_model::{RowContent, TimelineRow};

use crate::model::{Disclosure, TimelineEntry};

pub fn clock_label(iso: &str) -> String {
    let Some(ms) = t3_shell_model::iso::parse(iso) else {
        return String::new();
    };
    let Ok(timestamp) = jiff::Timestamp::from_millisecond(ms) else {
        return String::new();
    };
    let local = timestamp.to_zoned(jiff::tz::TimeZone::system());
    let hour = match local.hour() % 12 {
        0 => 12,
        hour => hour,
    };
    let meridiem = if local.hour() < 12 { "AM" } else { "PM" };
    format!("{hour}:{:02} {meridiem}", local.minute())
}

pub fn entries(rows: &[TimelineRow], workspace_root: Option<&str>) -> Vec<TimelineEntry> {
    let mut entries = Vec::new();
    for row in rows {
        match &row.content {
            RowContent::Message(message) => {
                let message = &message.message;
                match message.role {
                    Role::User => entries.push(TimelineEntry::user(
                        &message.text,
                        clock_label(&message.created_at),
                    )),
                    Role::Assistant if !message.text.is_empty() => {
                        entries.push(TimelineEntry::assistant(&message.text))
                    }
                    Role::Assistant => {}
                }
            }
            RowContent::ProposedPlan(plan) => {
                entries.push(TimelineEntry::assistant(&plan.plan_markdown))
            }
            RowContent::TurnFold {
                label,
                run_id,
                expanded,
                ..
            } => entries.push(TimelineEntry::WorkedFor {
                label: label.clone().into(),
                toggle: Some((Disclosure::Run(run_id.clone()), *expanded)),
            }),
            RowContent::AttemptFold {
                label,
                attempt_id,
                expanded,
                ..
            } => entries.push(TimelineEntry::WorkedFor {
                label: label.clone().into(),
                toggle: Some((Disclosure::Attempt(attempt_id.clone()), *expanded)),
            }),
            RowContent::Working { label, .. } => entries.push(TimelineEntry::Working {
                label: label.clone().into(),
            }),
            RowContent::Thinking { label, .. } => entries.push(TimelineEntry::Working {
                label: label.clone().unwrap_or_else(|| "Thinking".into()).into(),
            }),
            RowContent::WorkToggle {
                summary,
                group_id,
                expanded,
                ..
            } => entries.push(TimelineEntry::Work {
                label: summary.clone().into(),
                detail: None,
                toggle: Some((Disclosure::Group(group_id.clone()), *expanded)),
            }),
            RowContent::WorkLive { entry, active, .. } => entries.push(TimelineEntry::Work {
                label: live_work_entry_label(entry, workspace_root, *active).into(),
                detail: entry.command.clone().map(Into::into),
                toggle: None,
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
                        toggle: None,
                    });
                }
            }
            _ => {}
        }
    }
    entries
}
