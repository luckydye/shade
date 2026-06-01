//! Aggregate progress for in-flight thumbnail generation, surfaced to the
//! frontend like library scan/sync progress.
//!
//! Unlike a scan, the thumbnail "queue" is open-ended — work is enqueued as the
//! user scrolls. We model a *burst*: `total` counts everything started since the
//! queue was last idle, `pending` is what's still in flight, and the frontend
//! renders `completed = total - pending` out of `total`. When `pending` returns
//! to zero the burst is considered drained and `total` resets, so the next
//! scroll starts a fresh bar.
//!
//! Only genuine generation work is counted: callers invoke [`ThumbnailProgress::begin`]
//! *after* a cache miss, so instant cache hits never show up. Emissions are
//! throttled to avoid flooding the IPC channel while hundreds of thumbnails
//! churn, except the first job of a burst and the final drain, which always fire
//! so the panel appears and disappears promptly.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::channel_protocol::ChannelMessage;
use crate::channel_server::CoordinationChannel;

const EMIT_THROTTLE: Duration = Duration::from_millis(50);

struct Counts {
    pending: u64,
    total: u64,
    last_emit: Option<Instant>,
    /// Monotonic across the whole lifetime (never reset, even on drain) so the
    /// frontend can discard out-of-order deliveries.
    seq: u64,
}

pub struct ThumbnailProgress {
    channel: Arc<CoordinationChannel>,
    counts: Mutex<Counts>,
}

impl ThumbnailProgress {
    pub fn new(channel: Arc<CoordinationChannel>) -> Arc<Self> {
        Arc::new(Self {
            channel,
            counts: Mutex::new(Counts {
                pending: 0,
                total: 0,
                last_emit: None,
                seq: 0,
            }),
        })
    }

    /// Mark one thumbnail generation as started. The returned guard records the
    /// completion when dropped — including on error or a cancelled request, since
    /// dropping the in-flight future drops the guard.
    pub fn begin(self: &Arc<Self>) -> ThumbnailProgressGuard {
        let emit = {
            let mut counts = self.lock();
            counts.pending += 1;
            counts.total += 1;
            // Force the first job of a burst so the panel shows up immediately.
            let force = counts.pending == 1;
            Self::take_emit(&mut counts, force)
        };
        self.emit(emit);
        ThumbnailProgressGuard {
            progress: self.clone(),
        }
    }

    fn finish_one(&self) {
        let emit = {
            let mut counts = self.lock();
            counts.pending = counts.pending.saturating_sub(1);
            let drained = counts.pending == 0;
            if drained {
                // Burst done — reset so the next scroll starts a fresh bar.
                counts.total = 0;
                counts.last_emit = None;
            }
            // Always emit the drain so the frontend hides the panel.
            Self::take_emit(&mut counts, drained)
        };
        self.emit(emit);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Counts> {
        self.counts
            .lock()
            .expect("thumbnail progress lock poisoned")
    }

    /// Decide whether to emit now. Returns the `(completed, total, seq)` to send,
    /// or `None` if throttled. Records the emit time and bumps `seq` on emit.
    fn take_emit(counts: &mut Counts, force: bool) -> Option<(u64, u64, u64)> {
        let now = Instant::now();
        let due = force
            || counts
                .last_emit
                .is_none_or(|last| now.duration_since(last) >= EMIT_THROTTLE);
        if !due {
            return None;
        }
        counts.last_emit = Some(now);
        counts.seq += 1;
        let completed = counts.total.saturating_sub(counts.pending);
        Some((completed, counts.total, counts.seq))
    }

    fn emit(&self, payload: Option<(u64, u64, u64)>) {
        if let Some((completed, total, seq)) = payload {
            self.channel
                .send_blocking(ChannelMessage::ThumbnailProgress {
                    completed,
                    total,
                    seq,
                });
        }
    }
}

/// Held for the lifetime of one thumbnail generation; records completion on drop.
pub struct ThumbnailProgressGuard {
    progress: Arc<ThumbnailProgress>,
}

impl Drop for ThumbnailProgressGuard {
    fn drop(&mut self) {
        self.progress.finish_one();
    }
}
