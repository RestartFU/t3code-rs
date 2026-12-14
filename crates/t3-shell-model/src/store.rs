use std::collections::HashMap;

use serde_json::Value;

use crate::reducer::{apply_shell_stream_events, merge_shell_snapshot_projects};
use crate::wire::{
    Decoded, Project, ShellSnapshot, ShellStreamEvent, ShellStreamItem, ThreadShell,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShellStatus {
    #[default]
    Empty,
    Cached,
    Synchronizing,
    Live,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyOutcome {
    Applied,
    /// The rows stay, but the subscription cannot continue: load a fresh snapshot and subscribe
    /// again (`snapshot-required`, a patch for a row this client lacks, or `synchronized` before
    /// any snapshot).
    SnapshotRequired,
}

/// One environment's shell, fed by `orchestration.subscribeShell` (`shell.ts` `applyLocked`).
#[derive(Clone, Debug, Default)]
pub struct ShellStore {
    snapshot: Option<ShellSnapshot>,
    status: ShellStatus,
    awaiting_completion: bool,
    resuming: bool,
    removed_at: HashMap<String, u64>,
    generation: u64,
}

impl ShellStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts from rows saved by an earlier session; the shell stays `Cached` until a
    /// subscription catches up.
    pub fn from_cache(snapshot: ShellSnapshot) -> Self {
        Self {
            snapshot: Some(snapshot),
            status: ShellStatus::Cached,
            ..Self::default()
        }
    }

    /// Call when a subscription opens. `after_sequence` is the cursor it resumes from, if any:
    /// a resume that catches up may then take `synchronized.throughSequence` as its cursor.
    pub fn begin_subscription(&mut self, after_sequence: Option<u64>) {
        self.awaiting_completion = true;
        self.resuming = after_sequence.is_some();
        if self.status == ShellStatus::Live {
            self.status = ShellStatus::Synchronizing;
        }
    }

    pub fn snapshot(&self) -> Option<&ShellSnapshot> {
        self.snapshot.as_ref()
    }

    pub fn status(&self) -> ShellStatus {
        self.status
    }

    pub fn is_live(&self) -> bool {
        self.status == ShellStatus::Live
    }

    /// The cursor to resume from.
    pub fn sequence(&self) -> Option<u64> {
        self.snapshot
            .as_ref()
            .map(|snapshot| snapshot.snapshot_sequence)
    }

    /// Increments with every authoritative snapshot.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Threads this generation saw removed, by id, with the removal's sequence.
    pub fn removed_at(&self) -> &HashMap<String, u64> {
        &self.removed_at
    }

    pub fn projects(&self) -> &[Project] {
        self.snapshot
            .as_ref()
            .map_or(&[], |snapshot| snapshot.projects.as_slice())
    }

    pub fn threads(&self) -> &[ThreadShell] {
        self.snapshot
            .as_ref()
            .map_or(&[], |snapshot| snapshot.threads.as_slice())
    }

    pub fn archived_threads(&self) -> &[ThreadShell] {
        self.snapshot
            .as_ref()
            .map_or(&[], |snapshot| snapshot.archived_threads.as_slice())
    }

    pub fn apply(&mut self, item: &Value) -> Decoded<ApplyOutcome> {
        self.apply_items(std::slice::from_ref(item))
    }

    /// Applies stream items in arrival order. Nothing applies when one fails to decode.
    pub fn apply_items(&mut self, items: &[Value]) -> Decoded<ApplyOutcome> {
        let decoded = items
            .iter()
            .map(ShellStreamItem::decode)
            .collect::<Decoded<Vec<_>>>()?;
        self.apply_decoded(decoded)
    }

    pub fn apply_decoded(&mut self, items: Vec<ShellStreamItem>) -> Decoded<ApplyOutcome> {
        let mut waiting = self.awaiting_completion;
        let mut received_authoritative = false;
        let mut snapshot_required = false;
        let mut deltas: Vec<ShellStreamEvent> = Vec::new();
        for item in items {
            let event = match item {
                ShellStreamItem::SnapshotRequired => {
                    snapshot_required = true;
                    deltas.clear();
                    break;
                }
                ShellStreamItem::Event(event) => {
                    deltas.push(event);
                    continue;
                }
                other => other,
            };
            self.flush(&mut deltas, waiting, &mut snapshot_required)?;
            if snapshot_required {
                break;
            }
            match event {
                ShellStreamItem::Synchronized { through_sequence } => {
                    let Some(snapshot) = self.snapshot.as_mut() else {
                        snapshot_required = true;
                        continue;
                    };
                    let was_waiting = waiting;
                    waiting = false;
                    if let Some(through) = through_sequence {
                        if was_waiting
                            && self.resuming
                            && !received_authoritative
                            && through > snapshot.snapshot_sequence
                        {
                            snapshot.snapshot_sequence = through;
                        }
                    }
                    self.status = ShellStatus::Live;
                    if self.generation == 0 {
                        self.generation = 1;
                    }
                }
                ShellStreamItem::Snapshot {
                    snapshot,
                    resolved_repository_identity_roots,
                } => {
                    let authoritative = resolved_repository_identity_roots.is_none();
                    let next = merge_shell_snapshot_projects(
                        self.snapshot.as_ref(),
                        *snapshot,
                        resolved_repository_identity_roots.as_deref(),
                    );
                    if authoritative {
                        received_authoritative = true;
                        self.generation += 1;
                        self.removed_at.clear();
                    }
                    self.snapshot = Some(next);
                    self.status = if waiting {
                        ShellStatus::Synchronizing
                    } else {
                        ShellStatus::Live
                    };
                }
                ShellStreamItem::SnapshotRequired | ShellStreamItem::Event(_) => {}
            }
        }
        self.flush(&mut deltas, waiting, &mut snapshot_required)?;
        self.awaiting_completion = waiting;
        if received_authoritative {
            self.resuming = false;
        }
        Ok(if snapshot_required {
            ApplyOutcome::SnapshotRequired
        } else {
            ApplyOutcome::Applied
        })
    }

    fn flush(
        &mut self,
        deltas: &mut Vec<ShellStreamEvent>,
        waiting: bool,
        snapshot_required: &mut bool,
    ) -> Decoded<()> {
        let pending = std::mem::take(deltas);
        let Some(snapshot) = self.snapshot.as_mut() else {
            return Ok(());
        };
        if pending.is_empty() {
            return Ok(());
        }
        let before = snapshot.snapshot_sequence;
        if apply_shell_stream_events(snapshot, &pending)? {
            *snapshot_required = true;
            return Ok(());
        }
        let applied = snapshot.snapshot_sequence;
        let mut sequence = before;
        for delta in &pending {
            let at = delta.sequence();
            if at <= sequence || at > applied {
                continue;
            }
            if let ShellStreamEvent::ThreadRemoved { thread_id, .. } = delta {
                self.removed_at.insert(thread_id.clone(), at);
            }
            sequence = at;
        }
        self.status = if waiting {
            ShellStatus::Synchronizing
        } else {
            ShellStatus::Live
        };
        Ok(())
    }
}
