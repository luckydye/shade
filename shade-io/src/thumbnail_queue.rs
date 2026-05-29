use std::collections::{HashMap, VecDeque};
use std::sync::{Condvar, Mutex};

/// A queued thumbnail request's reply channel. Lets the queue discard work whose
/// requester has gone away — e.g. a thumbnail that scrolled out of the viewport
/// and was cancelled before the (single, LIFO) worker reached it.
pub trait QueuedResponse {
    /// True when no one is waiting for this response anymore.
    fn is_abandoned(&self) -> bool;
}

pub struct ThumbnailJob<Response> {
    pub path: String,
    pub response: Response,
}

pub struct PendingThumbnailJob<Response> {
    pub path: String,
    pub responses: Vec<Response>,
}

pub struct ThumbnailQueue<Response> {
    pub jobs: Mutex<(VecDeque<String>, HashMap<String, Vec<Response>>)>,
    pub has_jobs: Condvar,
}

impl<Response: QueuedResponse> ThumbnailQueue<Response> {
    pub fn new() -> Self {
        Self {
            jobs: Mutex::new((VecDeque::new(), HashMap::new())),
            has_jobs: Condvar::new(),
        }
    }

    /// Drop requests whose every requester has gone away. Without this, cancelled
    /// jobs linger at the front of the LIFO deque (the worker pops newest-first
    /// and never reaches them while scrolling), so the queue grows unbounded.
    fn prune_abandoned(
        order: &mut VecDeque<String>,
        pending: &mut HashMap<String, Vec<Response>>,
    ) {
        pending.retain(|_, responses| {
            responses.retain(|response| !response.is_abandoned());
            !responses.is_empty()
        });
        order.retain(|path| pending.contains_key(path));
    }

    pub fn push(&self, job: ThumbnailJob<Response>) {
        let mut jobs = self.jobs.lock().expect("thumbnail queue lock poisoned");
        let (order, pending) = &mut *jobs;
        Self::prune_abandoned(order, pending);
        if let Some(responses) = pending.get_mut(&job.path) {
            responses.push(job.response);
            if let Some(existing_idx) = order.iter().position(|path| path == &job.path) {
                order.remove(existing_idx);
            }
            order.push_back(job.path);
        } else {
            pending.insert(job.path.clone(), vec![job.response]);
            order.push_back(job.path);
        }
        self.has_jobs.notify_one();
    }

    pub fn pop_latest(&self) -> PendingThumbnailJob<Response> {
        let mut jobs = self.jobs.lock().expect("thumbnail queue lock poisoned");
        loop {
            let (order, pending) = &mut *jobs;
            if let Some(path) = order.pop_back() {
                let responses = pending
                    .remove(&path)
                    .expect("thumbnail queue pending entry must exist");
                return PendingThumbnailJob { path, responses };
            }
            jobs = self
                .has_jobs
                .wait(jobs)
                .expect("thumbnail queue lock poisoned");
        }
    }
}
