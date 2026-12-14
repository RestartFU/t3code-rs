use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::models::{
    delegated_child_is_working, present_thread_shell, thread_follows_connection,
    thread_runtime_is_active, ConnectionPhase, PendingSubagentRequest,
};
use crate::thread_sort::Row;
use crate::wire::{
    background_work_needs_user_action, thread_key, HandoffState, Lineage, Ms, RunStatus,
    ThreadShell,
};

fn is_child_run_live(thread: &ThreadShell) -> bool {
    match thread.activity_run_status {
        Some(status) => status.is_some(),
        None => matches!(
            thread.status,
            RunStatus::Preparing | RunStatus::Starting | RunStatus::Running | RunStatus::Waiting
        ),
    }
}

/// `isShownUnderParent`: a subagent, a side chat, or a delegated task whose parent the client
/// lists (`delegated_under_parent`, by `thread_key`).
pub fn is_shown_under_parent(
    environment_id: &str,
    thread_id: &str,
    lineage: &Lineage,
    delegated_under_parent: &HashSet<String>,
) -> bool {
    !lineage.is_listed()
        || (!delegated_under_parent.is_empty()
            && delegated_under_parent.contains(&thread_key(environment_id, thread_id)))
}

/// `movedThreadCopyKeys`: thread keys of departed copies whose continuation is also listed.
pub fn moved_thread_copy_keys(threads: &[Row]) -> HashSet<String> {
    let departed: Vec<(String, String)> = threads
        .iter()
        .filter_map(|thread| {
            let handoff = thread.handoff.as_ref()?;
            (handoff.state == HandoffState::Departed).then(|| {
                (
                    thread_key(&thread.environment_id, &thread.id),
                    thread_key(
                        &handoff.environment_id,
                        handoff.thread_id.as_deref().unwrap_or("undefined"),
                    ),
                )
            })
        })
        .collect();
    if departed.is_empty() {
        return HashSet::new();
    }
    let listed: HashSet<String> = threads
        .iter()
        .map(|thread| thread_key(&thread.environment_id, &thread.id))
        .collect();
    departed
        .into_iter()
        .filter(|(_, continues_as)| listed.contains(continues_as))
        .map(|(key, _)| key)
        .collect()
}

/// `resolveListedAncestorThreadRef`: the nearest listed ancestor of a subagent, side chat or
/// task delegated from a listed parent, as `(environment_id, thread_id)`. A broken chain
/// resolves to the thread itself.
pub fn resolve_listed_ancestor_thread_ref(
    environment_id: &str,
    thread_id: &str,
    threads: &[Row],
) -> (String, String) {
    let find = |environment_id: &str, thread_id: &str| {
        threads
            .iter()
            .find(|thread| thread.id == thread_id && thread.environment_id == environment_id)
    };
    let original = (environment_id.to_owned(), thread_id.to_owned());
    let mut visited = HashSet::new();
    let mut current = original.clone();
    let mut thread = find(environment_id, thread_id);
    while let Some(found) = thread {
        let parent = if !found.lineage.is_listed() {
            match &found.lineage.parent_thread_id {
                None => return original,
                Some(parent_id) => (found.environment_id.clone(), parent_id.clone()),
            }
        } else if let Some(from) = &found.delegated_from {
            let parent = (from.environment_id.clone(), from.thread_id.clone());
            match find(&parent.0, &parent.1) {
                Some(listed) if listed.archived_at.is_none() => {}
                _ => return current,
            }
            parent
        } else {
            return current;
        };
        if !visited.insert(thread_key(&current.0, &current.1)) {
            return original;
        }
        current = parent;
        thread = find(&current.0, &current.1);
    }
    original
}

fn request_of(thread: &ThreadShell) -> Option<PendingSubagentRequest> {
    let kind = thread.pending_runtime_request.as_ref()?.kind.as_str();
    match kind {
        "auth_refresh" => None,
        "user_input" => Some(PendingSubagentRequest::UserInput),
        _ => Some(PendingSubagentRequest::Approval),
    }
}

fn waits_on_user(thread: &ThreadShell) -> bool {
    background_work_needs_user_action(&thread.pending_background_tasks)
}

fn user_only_request(thread: &ThreadShell) -> bool {
    thread
        .pending_runtime_request
        .as_ref()
        .is_some_and(|request| request.user_only == Some(true))
}

/// `subagentRequest`: what a subagent or delegated task asks its parent. Provider-native
/// subagents ask on their parent, so they ask nothing here.
pub fn subagent_request(thread: &ThreadShell) -> Option<PendingSubagentRequest> {
    if (!thread.lineage.is_subagent() && thread.delegated_from.is_none())
        || thread.is_provider_native_subagent()
    {
        return None;
    }
    (if is_child_run_live(thread) || user_only_request(thread) {
        request_of(thread)
    } else {
        None
    })
    .or_else(|| waits_on_user(thread).then_some(PendingSubagentRequest::UserInput))
}

/// A user-only card or wait keeps its mark through roll-ups; clients see it as user input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RolledUpRequest {
    UserInput,
    UserOnlyInput,
    Approval,
}

impl RolledUpRequest {
    pub fn pending(self) -> PendingSubagentRequest {
        match self {
            Self::Approval => PendingSubagentRequest::Approval,
            Self::UserInput | Self::UserOnlyInput => PendingSubagentRequest::UserInput,
        }
    }
}

impl From<PendingSubagentRequest> for RolledUpRequest {
    fn from(request: PendingSubagentRequest) -> Self {
        match request {
            PendingSubagentRequest::Approval => Self::Approval,
            PendingSubagentRequest::UserInput => Self::UserInput,
        }
    }
}

fn stronger(a: Option<RolledUpRequest>, b: Option<RolledUpRequest>) -> Option<RolledUpRequest> {
    match (a, b) {
        (None, b) => b,
        (Some(a), Some(b)) if b > a => Some(b),
        (a, _) => a,
    }
}

fn at_or_after(at: Option<Ms>, since: Ms) -> bool {
    at.is_some_and(|at| at >= since)
}

fn wake_is_pending(parent: &ThreadShell, asked_at: Ms) -> bool {
    parent.status == RunStatus::Queued
        || !(at_or_after(parent.latest_run_requested_at, asked_at)
            || (matches!(parent.status, RunStatus::Interrupted | RunStatus::Cancelled)
                && at_or_after(parent.latest_run_completed_at.flatten(), asked_at)))
}

fn rolled_up_request(
    thread: &ThreadShell,
    request: Option<PendingSubagentRequest>,
) -> Option<RolledUpRequest> {
    match request {
        Some(PendingSubagentRequest::UserInput)
            if user_only_request(thread) || waits_on_user(thread) =>
        {
            Some(RolledUpRequest::UserOnlyInput)
        }
        request => request.map(RolledUpRequest::from),
    }
}

fn side_chat_request(thread: &ThreadShell) -> Option<PendingSubagentRequest> {
    if !thread.lineage.is_side_chat() {
        return None;
    }
    request_of(thread)
        .or_else(|| waits_on_user(thread).then_some(PendingSubagentRequest::UserInput))
}

fn asks_parent(thread: &ThreadShell) -> bool {
    subagent_request(thread).is_some() || side_chat_request(thread).is_some()
}

/// A task this environment delegated to a linked environment, with what it, or anything it
/// delegated on, asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DelegatedRequest {
    pub parent_thread_id: String,
    pub request: RolledUpRequest,
}

/// `pendingSubagentRequestsByThread`: the threads to flag for a child's live request, up its
/// subagent chain and through a side chat to its parent.
pub fn pending_subagent_requests_by_thread<T: AsRef<ThreadShell>>(
    threads: &[T],
    delegated: &[DelegatedRequest],
) -> HashMap<String, RolledUpRequest> {
    let by_id: HashMap<&str, &ThreadShell> = threads
        .iter()
        .map(|thread| (thread.as_ref().id.as_str(), thread.as_ref()))
        .collect();
    let mut requests: HashMap<String, RolledUpRequest> = HashMap::new();
    let flag = |requests: &mut HashMap<String, RolledUpRequest>,
                first_parent_id: Option<&str>,
                request: RolledUpRequest,
                seen: &mut HashSet<String>| {
        let mut parent_id = first_parent_id.map(str::to_owned);
        while let Some(id) = parent_id {
            if !seen.insert(id.clone()) {
                return;
            }
            let parent = by_id.get(id.as_str()).copied();
            if request == RolledUpRequest::UserInput
                && match parent {
                    None => true,
                    Some(parent) => is_child_run_live(parent),
                }
            {
                return;
            }
            let next = stronger(requests.get(&id).copied(), Some(request)).unwrap_or(request);
            requests.insert(id, next);
            parent_id = parent
                .filter(|parent| parent.lineage.is_subagent() || parent.lineage.is_side_chat())
                .and_then(|parent| parent.lineage.parent_thread_id.clone());
        }
    };
    for child in threads {
        let child = child.as_ref();
        let parent_id = child.lineage.parent_thread_id.as_deref();
        if child.lineage.is_side_chat() {
            if let (Some(parent_id), Some(request)) = (parent_id, side_chat_request(child)) {
                let next = stronger(requests.get(parent_id).copied(), Some(request.into()))
                    .unwrap_or(request.into());
                requests.insert(parent_id.to_owned(), next);
            }
            continue;
        }
        if !child.lineage.is_subagent() {
            continue;
        }
        let Some(request) = rolled_up_request(child, subagent_request(child)) else {
            continue;
        };
        let parent = parent_id.and_then(|id| by_id.get(id).copied());
        let asked_at = child
            .pending_runtime_request
            .as_ref()
            .map(|request| request.created_at);
        if request == RolledUpRequest::UserInput {
            if let (Some(parent), Some(asked_at)) = (parent, asked_at) {
                if wake_is_pending(parent, asked_at) {
                    continue;
                }
            }
        }
        flag(
            &mut requests,
            parent_id,
            request,
            &mut HashSet::from([child.id.clone()]),
        );
    }
    for task in delegated {
        flag(
            &mut requests,
            Some(&task.parent_thread_id),
            task.request,
            &mut HashSet::new(),
        );
    }
    requests
}

/// `childThreadInputsTitle`.
pub fn child_thread_inputs_title(children: &[Row]) -> String {
    let approvals = children
        .iter()
        .filter(|child| child.has_pending_approvals)
        .count();
    let need = if approvals == 0 {
        "input"
    } else if approvals == children.len() {
        "approval"
    } else {
        "you"
    };
    let side_chats = children
        .iter()
        .filter(|child| child.lineage.is_side_chat())
        .count();
    let count = children.len();
    if count == 1 {
        let kind = if side_chats == count {
            "Side chat"
        } else {
            "Subagent"
        };
        return format!("{kind} needs {need}");
    }
    let kind = if side_chats == count {
        "side chats"
    } else if side_chats == 0 {
        "subagents"
    } else {
        "threads"
    };
    format!("{count} {kind} need {need}")
}

/// One enabled environment's shell, in catalog order.
#[derive(Clone, Debug)]
pub struct EnvironmentShellInput<'a> {
    pub environment_id: &'a str,
    /// The snapshot's (active) threads.
    pub threads: &'a [ThreadShell],
    pub connection_phase: Option<ConnectionPhase>,
    /// While off, the environment's threads read as having no group.
    pub thread_groups_enabled: bool,
}

#[derive(Clone, Debug)]
struct EnvironmentThreads {
    environment_id: String,
    connection_phase: Option<ConnectionPhase>,
    threads: Vec<Arc<ThreadShell>>,
    index: HashMap<String, usize>,
    requests: HashMap<String, PendingSubagentRequest>,
}

impl EnvironmentThreads {
    fn get(&self, thread_id: &str) -> Option<&Arc<ThreadShell>> {
        self.index.get(thread_id).map(|&at| &self.threads[at])
    }
}

/// The thread shells of every enabled environment, presented for the client: the port of
/// `createEnvironmentThreadShellAtoms`, rebuilt whenever a shell or connection changes.
#[derive(Clone, Debug, Default)]
pub struct ThreadShells {
    environments: Vec<EnvironmentThreads>,
    remote_work: HashSet<String>,
    delegated_under_parent: HashSet<String>,
}

impl ThreadShells {
    pub fn build(inputs: &[EnvironmentShellInput<'_>]) -> Self {
        let mut environments: Vec<EnvironmentThreads> = inputs
            .iter()
            .map(|input| {
                let threads: Vec<Arc<ThreadShell>> = input
                    .threads
                    .iter()
                    .map(|thread| {
                        let mut thread = thread.clone();
                        if !input.thread_groups_enabled {
                            thread.group = None;
                        }
                        Arc::new(thread)
                    })
                    .collect();
                let index = threads
                    .iter()
                    .enumerate()
                    .map(|(at, thread)| (thread.id.clone(), at))
                    .collect();
                EnvironmentThreads {
                    environment_id: input.environment_id.to_owned(),
                    connection_phase: input.connection_phase,
                    threads,
                    index,
                    requests: HashMap::new(),
                }
            })
            .collect();
        let enabled: HashSet<&str> = environments
            .iter()
            .map(|environment| environment.environment_id.as_str())
            .collect();
        let position = |environment_id: &str| {
            environments
                .iter()
                .position(|environment| environment.environment_id == environment_id)
        };

        let mut remote_work = HashSet::new();
        for environment in &environments {
            if environment.connection_phase != Some(ConnectionPhase::Connected) {
                continue;
            }
            for thread in &environment.threads {
                if let Some(parent) = &thread.delegated_from {
                    if parent.environment_id != environment.environment_id
                        && thread.archived_at.is_none()
                        && delegated_child_is_working(thread)
                    {
                        remote_work.insert(thread_key(&parent.environment_id, &parent.thread_id));
                    }
                }
            }
        }

        let mut delegated_under_parent = HashSet::new();
        for environment in &environments {
            for thread in &environment.threads {
                let Some(parent) = &thread.delegated_from else {
                    continue;
                };
                let parent_listed = enabled.contains(parent.environment_id.as_str())
                    && position(&parent.environment_id)
                        .and_then(|at| environments[at].get(&parent.thread_id))
                        .is_some_and(|parent| parent.archived_at.is_none());
                if parent_listed {
                    delegated_under_parent
                        .insert(thread_key(&environment.environment_id, &thread.id));
                }
            }
        }

        let local: Vec<HashMap<String, RolledUpRequest>> = environments
            .iter()
            .map(|environment| pending_subagent_requests_by_thread(&environment.threads, &[]))
            .collect();
        let rolled_up = delegated_subagent_requests(&environments, &local);
        let resolved: Vec<HashMap<String, PendingSubagentRequest>> = environments
            .iter()
            .enumerate()
            .map(|(at, environment)| {
                rolled_up
                    .get(&environment.environment_id)
                    .unwrap_or(&local[at])
                    .iter()
                    .map(|(thread_id, request)| (thread_id.clone(), request.pending()))
                    .collect()
            })
            .collect();
        for (environment, requests) in environments.iter_mut().zip(resolved) {
            environment.requests = requests;
        }

        Self {
            environments,
            remote_work,
            delegated_under_parent,
        }
    }

    fn environment(&self, environment_id: &str) -> Option<&EnvironmentThreads> {
        self.environments
            .iter()
            .find(|environment| environment.environment_id == environment_id)
    }

    fn scoped(
        &self,
        environment: &EnvironmentThreads,
        thread: &Arc<ThreadShell>,
        with_remote_work: bool,
    ) -> Row {
        let mut shell = present_thread_shell(
            &environment.environment_id,
            thread,
            environment.requests.get(&thread.id).copied(),
        );
        let remote = with_remote_work
            && self
                .remote_work
                .contains(&thread_key(&environment.environment_id, &thread.id));
        let own_state = thread_runtime_is_active(shell.runtime.as_ref())
            || matches!(
                shell.runtime.as_ref().map(|runtime| runtime.status),
                Some(RunStatus::Idle | RunStatus::Failed)
            );
        shell.remote_working = remote && !own_state;
        if let Some(phase) = environment.connection_phase {
            if thread_follows_connection(&shell) {
                shell.connection_phase = Some(phase);
            }
        }
        Arc::new(shell)
    }

    /// The environment ids, in catalog order.
    pub fn environment_ids(&self) -> impl Iterator<Item = &str> {
        self.environments
            .iter()
            .map(|environment| environment.environment_id.as_str())
    }

    /// The source threads of one environment, after the Thread groups setting.
    pub fn environment_threads(&self, environment_id: &str) -> &[Arc<ThreadShell>] {
        self.environment(environment_id)
            .map(|environment| environment.threads.as_slice())
            .unwrap_or_default()
    }

    /// `threadShellAtom`.
    pub fn thread_shell(&self, environment_id: &str, thread_id: &str) -> Option<Row> {
        let environment = self.environment(environment_id)?;
        let thread = environment.get(thread_id)?;
        Some(self.scoped(environment, thread, true))
    }

    /// `threadShellsAtom`: every thread of every environment.
    pub fn thread_shells(&self) -> Vec<Row> {
        self.environments
            .iter()
            .flat_map(|environment| {
                environment
                    .threads
                    .iter()
                    .map(move |thread| self.scoped(environment, thread, true))
            })
            .collect()
    }

    /// `visibleThreadShellsAtom`: without hidden threads and gone moved copies (thread keys).
    pub fn visible_thread_shells(
        &self,
        hidden: &HashSet<String>,
        moved_copies: &HashSet<String>,
    ) -> Vec<Row> {
        let mut threads = self.thread_shells();
        if !hidden.is_empty() || !moved_copies.is_empty() {
            threads.retain(|thread| {
                let key = thread.thread_key();
                !hidden.contains(&key) && !moved_copies.contains(&key)
            });
        }
        threads
    }

    /// `threadShellsForProjectRefsAtom`, from `(environment_id, project_id)` refs.
    pub fn thread_shells_for_projects(&self, project_refs: &[(String, String)]) -> Vec<Row> {
        let mut seen = HashSet::new();
        let mut next = Vec::new();
        for (environment_id, project_id) in project_refs {
            let Some(environment) = self.environment(environment_id) else {
                continue;
            };
            for thread in &environment.threads {
                if &thread.project_id != project_id
                    || !seen.insert(thread_key(environment_id, &thread.id))
                {
                    continue;
                }
                next.push(self.scoped(environment, thread, true));
            }
        }
        next
    }

    /// `delegatedUnderParentAtom`: thread keys of delegated tasks whose parent is listed here.
    pub fn delegated_under_parent(&self) -> &HashSet<String> {
        &self.delegated_under_parent
    }

    /// `remoteWorkAtom`: thread keys of parents with a task at work on another connected
    /// environment.
    pub fn remote_work(&self) -> &HashSet<String> {
        &self.remote_work
    }

    /// `pendingSubagentRequestsAtom`.
    pub fn pending_subagent_requests(
        &self,
        environment_id: &str,
    ) -> Option<&HashMap<String, PendingSubagentRequest>> {
        self.environment(environment_id)
            .map(|environment| &environment.requests)
    }

    /// `movedCopyKeysAtom`: copies whose continuation is gone. `continuation_gone(environment,
    /// thread)` answers for a destination the shell lacks: whether that shell is live and either
    /// removed the thread this generation or reads its family without it.
    pub fn moved_copy_keys(
        &self,
        continuation_gone: &dyn Fn(&str, &str) -> bool,
    ) -> HashSet<String> {
        let mut keys = HashSet::new();
        for environment in &self.environments {
            for thread in &environment.threads {
                let Some(handoff) = &thread.handoff else {
                    continue;
                };
                let Some(destination_thread) = &handoff.thread_id else {
                    continue;
                };
                if handoff.state == HandoffState::Departed
                    && self
                        .environment(&handoff.environment_id)
                        .is_some_and(|destination| destination.get(destination_thread).is_none())
                    && continuation_gone(&handoff.environment_id, destination_thread)
                {
                    keys.insert(thread_key(&environment.environment_id, &thread.id));
                }
            }
        }
        keys
    }

    /// `liveNavigationThreadShellsAtom`: the threads lists arrange. `hidden` and
    /// `moved_copies` hold thread keys (the tag filter and `moved_copy_keys`).
    pub fn navigation_thread_shells(
        &self,
        hidden: &HashSet<String>,
        moved_copies: &HashSet<String>,
    ) -> Vec<Row> {
        let mut next = Vec::new();
        for environment in &self.environments {
            for thread in &environment.threads {
                let key = thread_key(&environment.environment_id, &thread.id);
                if thread.archived_at.is_some()
                    || is_shown_under_parent(
                        &environment.environment_id,
                        &thread.id,
                        &thread.lineage,
                        &self.delegated_under_parent,
                    )
                    || hidden.contains(&key)
                    || moved_copies.contains(&key)
                {
                    continue;
                }
                next.push(self.scoped(environment, thread, true));
            }
        }
        let listed_copies = moved_thread_copy_keys(&next);
        if !listed_copies.is_empty() {
            next.retain(|thread| !listed_copies.contains(&thread.thread_key()));
        }
        next
    }

    /// `childThreadInputsAtom`: descendants (subagents, side chats and delegated tasks, across
    /// environments) that ask the user something.
    pub fn child_thread_inputs(&self, environment_id: &str, thread_id: &str) -> Vec<Row> {
        let mut children: HashMap<String, Vec<(&EnvironmentThreads, &Arc<ThreadShell>)>> =
            HashMap::new();
        for environment in &self.environments {
            for thread in &environment.threads {
                let parent = match (&thread.lineage.parent_thread_id, &thread.delegated_from) {
                    (Some(parent), _)
                        if thread.lineage.is_subagent() || thread.lineage.is_side_chat() =>
                    {
                        thread_key(&environment.environment_id, parent)
                    }
                    (_, Some(from)) => thread_key(&from.environment_id, &from.thread_id),
                    _ => continue,
                };
                children
                    .entry(parent)
                    .or_default()
                    .push((environment, thread));
            }
        }
        let root = thread_key(environment_id, thread_id);
        let mut seen = HashSet::from([root.clone()]);
        let mut pending = vec![root];
        let mut next = Vec::new();
        let mut at = 0;
        while at < pending.len() {
            let parent = pending[at].clone();
            at += 1;
            for (environment, thread) in children.get(&parent).into_iter().flatten() {
                let child_key = thread_key(&environment.environment_id, &thread.id);
                if !seen.insert(child_key.clone()) {
                    continue;
                }
                pending.push(child_key);
                if asks_parent(thread) {
                    next.push(self.scoped(environment, thread, false));
                }
            }
        }
        next
    }

    /// `sideChatsAtom`.
    pub fn side_chats(&self, environment_id: &str, thread_id: &str) -> Vec<Row> {
        let Some(environment) = self.environment(environment_id) else {
            return Vec::new();
        };
        environment
            .threads
            .iter()
            .filter(|thread| {
                thread.lineage.is_side_chat()
                    && thread.lineage.parent_thread_id.as_deref() == Some(thread_id)
            })
            .map(|thread| self.scoped(environment, thread, false))
            .collect()
    }

    /// `descendantSubagentsAtom`: subagents under a thread, nested ones included.
    pub fn descendant_subagents(
        &self,
        environment_id: &str,
        thread_id: &str,
    ) -> Vec<Arc<ThreadShell>> {
        let Some(environment) = self.environment(environment_id) else {
            return Vec::new();
        };
        let mut by_parent: HashMap<&str, Vec<&Arc<ThreadShell>>> = HashMap::new();
        for thread in &environment.threads {
            if !thread.lineage.is_subagent() || thread.lineage.is_side_chat() {
                continue;
            }
            match thread.lineage.parent_thread_id.as_deref() {
                Some(parent) if parent != thread.id => {
                    by_parent.entry(parent).or_default().push(thread)
                }
                _ => {}
            }
        }
        let mut seen = HashSet::from([thread_id.to_owned()]);
        let mut queue = vec![thread_id.to_owned()];
        let mut next = Vec::new();
        let mut at = 0;
        while at < queue.len() {
            let parent = queue[at].clone();
            at += 1;
            for child in by_parent.get(parent.as_str()).into_iter().flatten() {
                if !seen.insert(child.id.clone()) {
                    continue;
                }
                next.push(Arc::clone(child));
                queue.push(child.id.clone());
            }
        }
        next
    }
}

impl AsRef<ThreadShell> for ThreadShell {
    fn as_ref(&self) -> &ThreadShell {
        self
    }
}

type DelegatedTask<'a> = (usize, &'a Arc<ThreadShell>, String);

fn delegated_subagent_requests(
    environments: &[EnvironmentThreads],
    local: &[HashMap<String, RolledUpRequest>],
) -> HashMap<String, HashMap<String, RolledUpRequest>> {
    let mut tasks_by_delegator: Vec<(String, Vec<DelegatedTask<'_>>)> = Vec::new();
    for (runs_in, environment) in environments.iter().enumerate() {
        for thread in &environment.threads {
            let Some(from) = &thread.delegated_from else {
                continue;
            };
            if from.environment_id == environment.environment_id {
                continue;
            }
            let task = (runs_in, thread, from.thread_id.clone());
            match tasks_by_delegator
                .iter_mut()
                .find(|(delegator, _)| *delegator == from.environment_id)
            {
                Some((_, tasks)) => tasks.push(task),
                None => tasks_by_delegator.push((from.environment_id.clone(), vec![task])),
            }
        }
    }
    let empty = HashMap::new();
    let position = |environment_id: &str| {
        environments
            .iter()
            .position(|environment| environment.environment_id == environment_id)
    };
    let mut flags: HashMap<String, HashMap<String, RolledUpRequest>> = HashMap::new();
    let mut changed = !tasks_by_delegator.is_empty();
    while changed {
        changed = false;
        let mut next = flags.clone();
        for (environment_id, tasks) in &tasks_by_delegator {
            let requests_of = |environment_id: &str| {
                flags
                    .get(environment_id)
                    .or_else(|| position(environment_id).map(|at| &local[at]))
                    .unwrap_or(&empty)
            };
            let delegated: Vec<DelegatedRequest> = tasks
                .iter()
                .filter_map(|(runs_in, thread, parent_thread_id)| {
                    let request = stronger(
                        requests_of(&environments[*runs_in].environment_id)
                            .get(&thread.id)
                            .copied(),
                        rolled_up_request(thread, subagent_request(thread)),
                    )?;
                    Some(DelegatedRequest {
                        parent_thread_id: parent_thread_id.clone(),
                        request,
                    })
                })
                .collect();
            if delegated.is_empty() {
                continue;
            }
            let delegator_threads = position(environment_id)
                .map(|at| environments[at].threads.as_slice())
                .unwrap_or_default();
            let requests = pending_subagent_requests_by_thread(delegator_threads, &delegated);
            if *requests_of(environment_id) == requests {
                continue;
            }
            next.insert(environment_id.clone(), requests);
            changed = true;
        }
        flags = next;
    }
    flags
}
