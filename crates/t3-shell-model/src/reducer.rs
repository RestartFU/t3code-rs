use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use crate::wire::{Decoded, Location, Project, ShellSnapshot, ShellStreamEvent, ThreadShell};

/// `applyShellStreamThreadPatch`: every key in the patch replaces the row's, null included.
/// `None` when the row is unchanged.
pub fn apply_thread_patch(
    existing: &ThreadShell,
    patch: &Map<String, Value>,
) -> Decoded<Option<ThreadShell>> {
    let mut raw = existing.raw.clone();
    let Some(obj) = raw.as_object_mut() else {
        return Ok(None);
    };
    for (key, value) in patch {
        if key != "id" {
            obj.insert(key.clone(), value.clone());
        }
    }
    if raw == existing.raw {
        return Ok(None);
    }
    ThreadShell::decode(&raw).map(Some)
}

fn retain_repository_identity(previous: Option<&Project>, next: Project) -> Project {
    match previous {
        Some(previous)
            if next.repository_identity.is_none()
                && previous.repository_identity.is_some()
                && previous.workspace_root == next.workspace_root =>
        {
            next.with_repository_identity(previous.repository_identity.clone())
        }
        _ => next,
    }
}

/// `mergeShellSnapshotProjects`. `resolved_roots` is set for a metadata-only enrichment
/// refresh, which keeps everything but the projects' repository identities.
pub fn merge_shell_snapshot_projects(
    previous: Option<&ShellSnapshot>,
    next: ShellSnapshot,
    resolved_roots: Option<&[String]>,
) -> ShellSnapshot {
    let Some(previous) = previous else {
        return next;
    };
    if let Some(resolved_roots) = resolved_roots {
        let resolved: HashSet<&str> = resolved_roots.iter().map(String::as_str).collect();
        let next_by_id: HashMap<&str, &Project> = next
            .projects
            .iter()
            .map(|project| (project.id.as_str(), project))
            .collect();
        let projects = previous
            .projects
            .iter()
            .map(|project| {
                let Some(candidate) = next_by_id.get(project.id.as_str()) else {
                    return project.clone();
                };
                if candidate.workspace_root != project.workspace_root {
                    return project.clone();
                }
                if resolved.contains(project.workspace_root.as_str()) {
                    if project.repository_identity == candidate.repository_identity {
                        return project.clone();
                    }
                    return project.with_repository_identity(candidate.repository_identity.clone());
                }
                if project.repository_identity.is_none() && candidate.repository_identity.is_some()
                {
                    return project.with_repository_identity(candidate.repository_identity.clone());
                }
                project.clone()
            })
            .collect();
        return ShellSnapshot {
            projects,
            ..previous.clone()
        };
    }
    let previous_by_id: HashMap<&str, &Project> = previous
        .projects
        .iter()
        .map(|project| (project.id.as_str(), project))
        .collect();
    let projects = next
        .projects
        .iter()
        .map(|project| {
            retain_repository_identity(
                previous_by_id.get(project.id.as_str()).copied(),
                project.clone(),
            )
        })
        .collect();
    ShellSnapshot { projects, ..next }
}

fn upsert<T: Clone>(rows: &mut Vec<T>, id: impl Fn(&T) -> &str, row: T) {
    match rows.iter().position(|candidate| id(candidate) == id(&row)) {
        Some(index) => rows[index] = row,
        None => rows.push(row),
    }
}

fn without(rows: &mut Vec<ThreadShell>, thread_id: &str) {
    rows.retain(|thread| thread.id != thread_id);
}

/// `applyShellStreamEvent`, in place. A patch for an active row this snapshot lacks leaves it
/// untouched; `apply_shell_stream_events` reports that case.
pub fn apply_shell_stream_event(
    snapshot: &mut ShellSnapshot,
    event: &ShellStreamEvent,
) -> Decoded<()> {
    let sequence = event.sequence();
    if sequence <= snapshot.snapshot_sequence {
        return Ok(());
    }
    match event {
        ShellStreamEvent::Cursor { .. } => {}
        ShellStreamEvent::ProjectUpdated { project, .. } => {
            let previous = snapshot.projects.iter().find(|row| row.id == project.id);
            let project = retain_repository_identity(previous, project.clone());
            upsert(&mut snapshot.projects, |row| &row.id, project);
        }
        ShellStreamEvent::ProjectRemoved { project_id, .. } => {
            snapshot
                .projects
                .retain(|project| &project.id != project_id);
        }
        ShellStreamEvent::ThreadUpdated {
            location, thread, ..
        } => {
            let unchanged = *location == Location::Active
                && snapshot
                    .threads
                    .iter()
                    .any(|row| row.id == thread.id && row.raw == thread.raw);
            if !unchanged {
                if *location == Location::Active {
                    upsert(&mut snapshot.threads, |row| &row.id, (**thread).clone());
                } else {
                    without(&mut snapshot.threads, &thread.id);
                }
                without(&mut snapshot.archived_threads, &thread.id);
            }
        }
        ShellStreamEvent::ThreadPatched {
            location,
            thread_id,
            patch,
            ..
        } => {
            if *location != Location::Active {
                without(&mut snapshot.threads, thread_id);
                without(&mut snapshot.archived_threads, thread_id);
            } else {
                let Some(existing) = snapshot.threads.iter().find(|row| &row.id == thread_id)
                else {
                    return Ok(());
                };
                if let Some(patched) = apply_thread_patch(existing, patch)? {
                    upsert(&mut snapshot.threads, |row| &row.id, patched);
                    without(&mut snapshot.archived_threads, thread_id);
                }
            }
        }
        ShellStreamEvent::ThreadRemoved { thread_id, .. } => {
            without(&mut snapshot.threads, thread_id);
            without(&mut snapshot.archived_threads, thread_id);
        }
    }
    snapshot.snapshot_sequence = sequence;
    Ok(())
}

struct Rows<T> {
    slots: Vec<Option<T>>,
    index: HashMap<String, usize>,
    changed: bool,
}

impl<T: Clone> Rows<T> {
    fn new(rows: &[T], id: impl Fn(&T) -> &str) -> Self {
        let mut index = HashMap::new();
        for (position, row) in rows.iter().enumerate() {
            index.insert(id(row).to_owned(), position);
        }
        Self {
            slots: rows.iter().cloned().map(Some).collect(),
            index,
            changed: false,
        }
    }

    fn get(&self, id: &str) -> Option<&T> {
        self.index.get(id).and_then(|&at| self.slots[at].as_ref())
    }

    fn set(&mut self, id: &str, row: T) {
        match self.index.get(id) {
            Some(&at) => self.slots[at] = Some(row),
            None => {
                self.index.insert(id.to_owned(), self.slots.len());
                self.slots.push(Some(row));
            }
        }
        self.changed = true;
    }

    fn remove(&mut self, id: &str) {
        if let Some(at) = self.index.remove(id) {
            self.slots[at] = None;
            self.changed = true;
        }
    }

    fn finish(self, original: &mut Vec<T>) {
        if self.changed {
            *original = self.slots.into_iter().flatten().collect();
        }
    }
}

/// `applyShellStreamEventsWithStatus`: applies ordered deltas and returns whether a patch arrived
/// for an active row the snapshot lacks. Application stops before that patch.
pub fn apply_shell_stream_events(
    snapshot: &mut ShellSnapshot,
    events: &[ShellStreamEvent],
) -> Decoded<bool> {
    if let [event] = events {
        if let ShellStreamEvent::ThreadPatched {
            sequence,
            location: Location::Active,
            thread_id,
            ..
        } = event
        {
            if *sequence > snapshot.snapshot_sequence
                && !snapshot.threads.iter().any(|row| &row.id == thread_id)
            {
                return Ok(true);
            }
        }
        apply_shell_stream_event(snapshot, event)?;
        return Ok(false);
    }
    let mut projects = Rows::new(&snapshot.projects, |row: &Project| &row.id);
    let mut threads = Rows::new(&snapshot.threads, |row: &ThreadShell| &row.id);
    let mut archived = Rows::new(&snapshot.archived_threads, |row: &ThreadShell| &row.id);
    let mut sequence = snapshot.snapshot_sequence;
    let mut missing_patch_target = false;
    for event in events {
        if event.sequence() <= sequence {
            continue;
        }
        match event {
            ShellStreamEvent::Cursor { .. } => {}
            ShellStreamEvent::ProjectUpdated { project, .. } => {
                let project =
                    retain_repository_identity(projects.get(&project.id), project.clone());
                projects.set(&project.id.clone(), project);
            }
            ShellStreamEvent::ProjectRemoved { project_id, .. } => projects.remove(project_id),
            ShellStreamEvent::ThreadUpdated {
                location, thread, ..
            } => {
                if *location == Location::Active {
                    let unchanged = threads
                        .get(&thread.id)
                        .is_some_and(|previous| previous.raw == thread.raw);
                    if !unchanged {
                        threads.set(&thread.id, (**thread).clone());
                        archived.remove(&thread.id);
                    }
                } else {
                    threads.remove(&thread.id);
                    archived.remove(&thread.id);
                }
            }
            ShellStreamEvent::ThreadPatched {
                location,
                thread_id,
                patch,
                ..
            } => {
                if *location == Location::Active {
                    let Some(previous) = threads.get(thread_id) else {
                        missing_patch_target = true;
                        break;
                    };
                    if let Some(patched) = apply_thread_patch(previous, patch)? {
                        threads.set(thread_id, patched);
                    }
                } else {
                    threads.remove(thread_id);
                }
                archived.remove(thread_id);
            }
            ShellStreamEvent::ThreadRemoved { thread_id, .. } => {
                threads.remove(thread_id);
                archived.remove(thread_id);
            }
        }
        sequence = event.sequence();
    }
    if sequence == snapshot.snapshot_sequence {
        return Ok(missing_patch_target);
    }
    snapshot.snapshot_sequence = sequence;
    projects.finish(&mut snapshot.projects);
    threads.finish(&mut snapshot.threads);
    archived.finish(&mut snapshot.archived_threads);
    Ok(missing_patch_target)
}
