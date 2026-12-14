//! Background task engine (TARGET_ARCHITECTURE §7).
//!
//! Long-running work runs on its own thread and reports progress, log lines and a
//! final result through a [`TaskSink`]. Tasks holding the same resource key are
//! mutually exclusive (e.g. only one APT operation at a time).

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::Value;

use crate::cancel::CancelToken;
use crate::error::{CoreError, CoreResult, ErrorCode};
use crate::redact::redact;

pub type TaskId = u64;

const HISTORY: usize = 200;
const LOG_LINES: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskStatus {
    Running,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSnapshot {
    pub id: TaskId,
    pub title: String,
    pub kind: String,
    pub resource: Option<String>,
    pub status: TaskStatus,
    /// 0.0–1.0, or `None` for indeterminate.
    pub progress: Option<f32>,
    pub message: Option<String>,
    pub log: VecDeque<String>,
    pub started_ms: u64,
    pub finished_ms: Option<u64>,
    pub error: Option<CoreError>,
    pub result: Option<Value>,
}

/// Incremental update delivered to the UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskUpdate {
    pub task: TaskSnapshotHeader,
    /// New log lines since the previous update.
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSnapshotHeader {
    pub id: TaskId,
    pub title: String,
    pub kind: String,
    pub resource: Option<String>,
    pub status: TaskStatus,
    pub progress: Option<f32>,
    pub message: Option<String>,
    pub started_ms: u64,
    pub finished_ms: Option<u64>,
    pub error: Option<CoreError>,
    pub result: Option<Value>,
}

impl TaskSnapshot {
    fn header(&self) -> TaskSnapshotHeader {
        TaskSnapshotHeader {
            id: self.id,
            title: self.title.clone(),
            kind: self.kind.clone(),
            resource: self.resource.clone(),
            status: self.status,
            progress: self.progress,
            message: self.message.clone(),
            started_ms: self.started_ms,
            finished_ms: self.finished_ms,
            error: self.error.clone(),
            result: self.result.clone(),
        }
    }
}

pub trait TaskSink: Send + Sync {
    fn emit(&self, update: &TaskUpdate);
}

/// Sink that discards updates (CLI, tests that only inspect snapshots).
pub struct NullSink;
impl TaskSink for NullSink {
    fn emit(&self, _update: &TaskUpdate) {}
}

struct Record {
    snapshot: TaskSnapshot,
    cancel: CancelToken,
}

#[derive(Default)]
struct State {
    records: VecDeque<Record>,
    locks: HashSet<String>,
}

struct Inner {
    state: Mutex<State>,
    finished: Condvar,
    sink: Arc<dyn TaskSink>,
    next_id: AtomicU64,
}

#[derive(Clone)]
pub struct TaskManager {
    inner: Arc<Inner>,
}

/// Handle given to a running job.
pub struct TaskContext {
    id: TaskId,
    cancel: CancelToken,
    inner: Arc<Inner>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

impl Inner {
    fn update(&self, id: TaskId, lines: Vec<String>, change: impl FnOnce(&mut TaskSnapshot)) {
        let update = {
            let mut state = self.state.lock().unwrap();
            let Some(record) = state.records.iter_mut().find(|r| r.snapshot.id == id) else {
                return;
            };
            change(&mut record.snapshot);
            for line in &lines {
                if record.snapshot.log.len() == LOG_LINES {
                    record.snapshot.log.pop_front();
                }
                record.snapshot.log.push_back(line.clone());
            }
            TaskUpdate {
                task: record.snapshot.header(),
                lines,
            }
        };
        self.sink.emit(&update);
    }
}

impl TaskContext {
    pub fn id(&self) -> TaskId {
        self.id
    }
    pub fn cancel_token(&self) -> &CancelToken {
        &self.cancel
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
    pub fn check_cancelled(&self) -> CoreResult<()> {
        if self.cancel.is_cancelled() {
            Err(CoreError::cancelled())
        } else {
            Ok(())
        }
    }
    /// Append a (redacted) output line.
    pub fn line(&self, text: &str) {
        self.inner.update(self.id, vec![redact(text)], |_| {});
    }
    pub fn progress(&self, fraction: Option<f32>, message: impl Into<String>) {
        let message = redact(&message.into());
        self.inner.update(self.id, vec![], |s| {
            s.progress = fraction.map(|f| f.clamp(0.0, 1.0));
            s.message = Some(message);
        });
    }
}

impl TaskManager {
    pub fn new(sink: Arc<dyn TaskSink>) -> Self {
        Self {
            inner: Arc::new(Inner {
                state: Mutex::new(State::default()),
                finished: Condvar::new(),
                sink,
                next_id: AtomicU64::new(1),
            }),
        }
    }

    /// Start `job` in the background. Fails with `Conflict` if `resource` is held.
    pub fn spawn<F>(
        &self,
        title: impl Into<String>,
        kind: impl Into<String>,
        resource: Option<String>,
        job: F,
    ) -> CoreResult<TaskId>
    where
        F: FnOnce(&TaskContext) -> CoreResult<Value> + Send + 'static,
    {
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let cancel = CancelToken::new();
        let snapshot = TaskSnapshot {
            id,
            title: title.into(),
            kind: kind.into(),
            resource: resource.clone(),
            status: TaskStatus::Running,
            progress: None,
            message: None,
            log: VecDeque::new(),
            started_ms: now_ms(),
            finished_ms: None,
            error: None,
            result: None,
        };
        let header = {
            let mut state = self.inner.state.lock().unwrap();
            if let Some(key) = &resource {
                if !state.locks.insert(key.clone()) {
                    let running = state
                        .records
                        .iter()
                        .find(|r| {
                            r.snapshot.status == TaskStatus::Running
                                && r.snapshot.resource.as_ref() == Some(key)
                        })
                        .map(|r| r.snapshot.title.clone())
                        .unwrap_or_default();
                    return Err(CoreError::conflict(format!(
                        "Another operation is already running: {running}"
                    ))
                    .with_hint("Wait for it to finish or cancel it from Activity."));
                }
            }
            if state.records.len() >= HISTORY {
                if let Some(pos) = state
                    .records
                    .iter()
                    .position(|r| r.snapshot.status != TaskStatus::Running)
                {
                    state.records.remove(pos);
                }
            }
            let header = snapshot.header();
            state.records.push_back(Record {
                snapshot,
                cancel: cancel.clone(),
            });
            header
        };
        self.inner.sink.emit(&TaskUpdate {
            task: header,
            lines: vec![],
        });

        let inner = Arc::clone(&self.inner);
        thread::Builder::new()
            .name(format!("devpilot-task-{id}"))
            .spawn(move || {
                let ctx = TaskContext {
                    id,
                    cancel,
                    inner: Arc::clone(&inner),
                };
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&ctx)))
                    .unwrap_or_else(|_| {
                        Err(CoreError::new(
                            ErrorCode::Io,
                            "The operation stopped unexpectedly (internal error).",
                        ))
                    });
                inner.update(id, vec![], |s| {
                    s.finished_ms = Some(now_ms());
                    match outcome {
                        Ok(value) => {
                            s.status = TaskStatus::Succeeded;
                            s.progress = Some(1.0);
                            s.result = Some(value);
                        }
                        Err(err) if err.code == ErrorCode::Cancelled => {
                            s.status = TaskStatus::Cancelled;
                            s.error = Some(err);
                        }
                        Err(err) => {
                            s.status = TaskStatus::Failed;
                            s.error = Some(err);
                        }
                    }
                });
                let mut state = inner.state.lock().unwrap();
                if let Some(key) = resource {
                    state.locks.remove(&key);
                }
                drop(state);
                inner.finished.notify_all();
            })
            .map_err(CoreError::from)?;
        Ok(id)
    }

    pub fn cancel(&self, id: TaskId) -> CoreResult<()> {
        let state = self.inner.state.lock().unwrap();
        let record = state
            .records
            .iter()
            .find(|r| r.snapshot.id == id)
            .ok_or_else(|| CoreError::not_found("That operation no longer exists."))?;
        record.cancel.cancel();
        Ok(())
    }

    pub fn list(&self) -> Vec<TaskSnapshot> {
        let state = self.inner.state.lock().unwrap();
        state
            .records
            .iter()
            .rev()
            .map(|r| r.snapshot.clone())
            .collect()
    }

    pub fn get(&self, id: TaskId) -> Option<TaskSnapshot> {
        let state = self.inner.state.lock().unwrap();
        state
            .records
            .iter()
            .find(|r| r.snapshot.id == id)
            .map(|r| r.snapshot.clone())
    }

    /// Block until the task finishes (tests and CLI use).
    pub fn wait(&self, id: TaskId) -> Option<TaskSnapshot> {
        let mut state = self.inner.state.lock().unwrap();
        loop {
            match state.records.iter().find(|r| r.snapshot.id == id) {
                None => return None,
                Some(r) if r.snapshot.status != TaskStatus::Running => {
                    return Some(r.snapshot.clone());
                }
                Some(_) => state = self.inner.finished.wait(state).unwrap(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    struct Collect(Mutex<Vec<TaskUpdate>>);
    impl TaskSink for Collect {
        fn emit(&self, update: &TaskUpdate) {
            self.0.lock().unwrap().push(update.clone());
        }
    }

    #[test]
    fn reports_lines_progress_and_result() {
        let sink = Arc::new(Collect(Mutex::new(vec![])));
        let tasks = TaskManager::new(sink.clone());
        let id = tasks
            .spawn("Demo", "test", None, |ctx| {
                ctx.progress(Some(0.5), "halfway");
                ctx.line("password=hunter2");
                Ok(serde_json::json!({"ok": true}))
            })
            .unwrap();
        let done = tasks.wait(id).unwrap();
        assert_eq!(done.status, TaskStatus::Succeeded);
        assert_eq!(done.result.unwrap()["ok"], true);
        assert_eq!(
            done.log.back().unwrap(),
            "password=••••••",
            "lines are redacted"
        );
        let updates = sink.0.lock().unwrap();
        assert!(
            updates
                .iter()
                .any(|u| u.task.message.as_deref() == Some("halfway"))
        );
        assert_eq!(updates.last().unwrap().task.status, TaskStatus::Succeeded);
    }

    #[test]
    fn resource_lock_rejects_concurrent_tasks_and_releases_on_finish() {
        let tasks = TaskManager::new(Arc::new(NullSink));
        let (release, wait) = mpsc::channel::<()>();
        let first = tasks
            .spawn("APT 1", "apt", Some("apt".into()), move |_| {
                wait.recv_timeout(Duration::from_secs(5)).ok();
                Ok(Value::Null)
            })
            .unwrap();
        let err = tasks
            .spawn("APT 2", "apt", Some("apt".into()), |_| Ok(Value::Null))
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Conflict);
        assert!(err.message.contains("APT 1"));
        release.send(()).unwrap();
        tasks.wait(first);
        let second = tasks
            .spawn("APT 2", "apt", Some("apt".into()), |_| Ok(Value::Null))
            .unwrap();
        assert_eq!(tasks.wait(second).unwrap().status, TaskStatus::Succeeded);
    }

    #[test]
    fn cancellation_and_failures_are_distinguished() {
        let tasks = TaskManager::new(Arc::new(NullSink));
        let id = tasks
            .spawn("Loop", "test", None, |ctx| {
                loop {
                    ctx.check_cancelled()?;
                    thread::sleep(Duration::from_millis(5));
                }
            })
            .unwrap();
        tasks.cancel(id).unwrap();
        assert_eq!(tasks.wait(id).unwrap().status, TaskStatus::Cancelled);
        let failed = tasks
            .spawn("Fail", "test", None, |_| Err(CoreError::invalid("nope")))
            .unwrap();
        let snap = tasks.wait(failed).unwrap();
        assert_eq!(snap.status, TaskStatus::Failed);
        assert_eq!(snap.error.unwrap().message, "nope");
    }

    #[test]
    fn panics_become_failed_tasks_and_release_locks() {
        let tasks = TaskManager::new(Arc::new(NullSink));
        let id = tasks
            .spawn("Boom", "test", Some("r".into()), |_| panic!("boom"))
            .unwrap();
        assert_eq!(tasks.wait(id).unwrap().status, TaskStatus::Failed);
        assert!(
            tasks
                .spawn("Again", "test", Some("r".into()), |_| Ok(Value::Null))
                .is_ok()
        );
    }

    #[test]
    fn list_is_newest_first() {
        let tasks = TaskManager::new(Arc::new(NullSink));
        let a = tasks.spawn("A", "t", None, |_| Ok(Value::Null)).unwrap();
        tasks.wait(a);
        let b = tasks.spawn("B", "t", None, |_| Ok(Value::Null)).unwrap();
        tasks.wait(b);
        let titles: Vec<_> = tasks.list().into_iter().map(|t| t.title).collect();
        assert_eq!(titles, vec!["B", "A"]);
    }
}
