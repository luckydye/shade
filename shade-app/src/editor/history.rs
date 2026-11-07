//! Undo / redo over whole layer-stack snapshots (port of
//! `shade-web/src/ui/utils/history.ts`). Changes recorded within
//! [`HISTORY_MERGE_MS`] of the previous change merge into one step, so a
//! slider drag undoes as a unit. Pure: the caller supplies the clock.

use shade_lib::LayerStack;

pub const HISTORY_MERGE_MS: f64 = 500.0;
pub const HISTORY_LIMIT: usize = 100;

#[derive(Default)]
pub struct History {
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
    pub fn record(&mut self, stack: &LayerStack, now_ms: f64) {
        let Some(current) = &self.current else {
            self.reset(stack);
            return;
        };
        if current.generation == stack.generation {
            return;
        }
        let merge = self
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
        self.last_change_ms = Some(now_ms);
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
    /// caches and change detection see the restore as a new state.
    pub fn restore_current(&mut self, stack: &mut LayerStack) {
        let current = self.current.as_mut().expect("history has a current state");
        current.generation = stack.generation + 1;
        *stack = current.clone();
        self.last_change_ms = None;
    }
}
