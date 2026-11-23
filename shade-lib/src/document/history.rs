//! Undo / redo over whole layer-stack snapshots. Changes recorded within
//! [`HISTORY_MERGE_MS`] of the previous change merge into one step, so a
//! slider drag undoes as a unit. Pure: the caller supplies the clock.

use crate::LayerStack;

/// Changes recorded closer together than this merge into one undo step.
pub const HISTORY_MERGE_MS: f64 = 500.0;
/// Undo steps kept.
pub const HISTORY_LIMIT: usize = 100;

#[derive(Default)]
pub(crate) struct History {
    pub undo: Vec<LayerStack>,
    pub redo: Vec<LayerStack>,
    /// The state the document is in, as last recorded or restored.
    pub current: Option<LayerStack>,
    /// When the last merged change was recorded; `None` after reset / undo / redo.
    pub last_change_ms: Option<f64>,
}

impl History {
    /// Forget all steps; `stack` becomes the baseline.
    pub fn reset(&mut self, stack: &LayerStack) {
        *self = History {
            current: Some(stack.clone()),
            ..History::default()
        };
    }

    /// Record `stack` if it changed (by generation) since the current state.
    /// Changes within [`HISTORY_MERGE_MS`] of the previous one merge into its
    /// step (slider drags).
    pub fn record(&mut self, stack: &LayerStack, now_ms: f64) {
        self.record_with(stack, now_ms, true);
    }

    /// Record `stack` if it changed as its own undo step. Discrete gestures
    /// (a brush stroke) must never merge with the step before them.
    pub fn record_step(&mut self, stack: &LayerStack, now_ms: f64) {
        self.record_with(stack, now_ms, false);
    }

    fn record_with(&mut self, stack: &LayerStack, now_ms: f64, merge_allowed: bool) {
        let Some(current) = &self.current else {
            self.reset(stack);
            return;
        };
        if current.generation == stack.generation {
            return;
        }
        let merge = merge_allowed
            && self
                .last_change_ms
                .is_some_and(|last| now_ms - last < HISTORY_MERGE_MS);
        let previous = self.current.replace(stack.clone()).expect("checked above");
        if !merge {
            self.undo.push(previous);
            if self.undo.len() > HISTORY_LIMIT {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        // A step ends the merge window: the next change starts a new step.
        self.last_change_ms = merge_allowed.then_some(now_ms);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Step back, writing the restored state into `stack`. `false` when there
    /// is nothing to undo.
    pub fn undo(&mut self, stack: &mut LayerStack) -> bool {
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        let current = self
            .current
            .replace(previous)
            .expect("history with undo steps has a current state");
        self.redo.push(current);
        self.restore_current(stack);
        true
    }

    pub fn redo(&mut self, stack: &mut LayerStack) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        let current = self
            .current
            .replace(next)
            .expect("history with redo steps has a current state");
        self.undo.push(current);
        self.restore_current(stack);
        true
    }

    /// Write `current` into `stack` under a fresh generation, so renderer
    /// caches and change detection see the restore as a new state. Layer ids
    /// handed out since stay used: a restored stack never reissues them.
    pub fn restore_current(&mut self, stack: &mut LayerStack) {
        let current = self.current.as_mut().expect("history has a current state");
        current.generation = stack.generation + 1;
        current.next_layer_id = current.next_layer_id.max(stack.next_layer_id);
        *stack = current.clone();
        self.last_change_ms = None;
    }
}
