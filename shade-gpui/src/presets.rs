//! Presets and image snapshots (port of `utils/use-presets.ts`,
//! `utils/use-snapshot-list.ts` and the Inspector's preset handlers), plus
//! the panel-data part of event handling. Every call runs through the core's
//! ordered job queue, so it sees all previously queued edits.

use std::future::Future;
use std::sync::Arc;

use gpui::Context;
use gpui_component::notification::NotificationType;
use shade_app::snapshots::LoadSnapshotParams;
use shade_app::AppEvent;

use crate::store::Store;

impl Store {
    /// Keep presets, snapshots and background progress current. Called for
    /// every event before the store's own handling.
    pub fn handle_panel_event(&mut self, event: &AppEvent, cx: &mut Context<Self>) {
        self.progress.apply(event);
        match event {
            AppEvent::PresetListChanged => self.load_presets(cx),
            AppEvent::SnapshotSaved { .. } | AppEvent::ImageOpened { .. } => {
                self.load_snapshots(cx)
            }
            _ => {}
        }
    }

    /// Run `job` after all queued edits; hand its value to `done`, or show
    /// its error as a toast.
    pub fn run_document_op<F, Fut, T>(
        &mut self,
        job: F,
        done: impl FnOnce(&mut Store, T, &mut Context<Store>) + 'static,
        cx: &mut Context<Self>,
    ) where
        F: FnOnce(Arc<shade_app::App>) -> Fut + Send + 'static,
        Fut: Future<Output = shade_app::Result<T>> + Send + 'static,
        T: Send + 'static,
    {
        let result = self.core.run_ordered(job);
        cx.spawn(async move |this, cx| {
            let result = result.await;
            this.update(cx, |s, cx| match result {
                Ok(value) => done(s, value, cx),
                Err(error) => s.notify(NotificationType::Error, error.to_string(), cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn load_presets(&mut self, cx: &mut Context<Self>) {
        self.presets_request += 1;
        let request = self.presets_request;
        self.run_document_op(
            |app| async move { app.list_presets() },
            move |s, presets, cx| {
                // A newer listing supersedes this one.
                if s.presets_request == request {
                    s.presets = presets;
                    cx.notify();
                }
            },
            cx,
        );
    }

    pub fn load_snapshots(&mut self, cx: &mut Context<Self>) {
        self.snapshots_request += 1;
        let request = self.snapshots_request;
        self.run_document_op(
            |app| async move { app.list_snapshots().await },
            move |s, snapshots, cx| {
                if s.snapshots_request == request {
                    s.snapshots = snapshots;
                    cx.notify();
                }
            },
            cx,
        );
    }

    /// First free `Preset N` name.
    pub fn next_preset_name(&self) -> String {
        let taken = |name: &str| self.presets.iter().any(|p| p.name == name);
        (self.presets.len() + 1..)
            .map(|idx| format!("Preset {idx}"))
            .find(|name| !taken(name))
            .expect("an unbounded range always yields a free name")
    }

    pub fn save_preset(&mut self, name: String, cx: &mut Context<Self>) {
        self.run_document_op(
            move |app| async move { app.save_preset(&name) },
            |_, _, _| {},
            cx,
        );
    }

    /// Rename a user preset; blank or unchanged names are ignored.
    pub fn rename_preset(
        &mut self,
        old_name: String,
        new_name: String,
        cx: &mut Context<Self>,
    ) {
        let new_name = new_name.trim().to_string();
        if new_name.is_empty() || new_name == old_name {
            return;
        }
        self.run_document_op(
            move |app| async move { app.rename_preset(&old_name, &new_name) },
            |_, _, _| {},
            cx,
        );
    }

    pub fn delete_preset(&mut self, name: String, cx: &mut Context<Self>) {
        self.run_document_op(
            move |app| async move { app.delete_preset(&name) },
            |_, _, _| {},
            cx,
        );
    }

    pub fn load_preset(&mut self, name: String, cx: &mut Context<Self>) {
        let loaded = name.clone();
        self.run_document_op(
            move |app| async move { app.load_preset(&name).await },
            move |s, _, cx| {
                s.notify(NotificationType::Success, format!("Loaded {loaded}"), cx);
                s.load_snapshots(cx);
            },
            cx,
        );
    }

    /// Replace the open document's edits with the average look, exposure
    /// adapted to the image.
    pub fn auto_edit(&mut self, cx: &mut Context<Self>) {
        self.run_document_op(
            |app| async move { app.auto_edit().await },
            |s, _, cx| {
                s.notify(NotificationType::Success, "Auto edited", cx);
                s.load_snapshots(cx);
            },
            cx,
        );
    }

    pub fn save_snapshot(&mut self, cx: &mut Context<Self>) {
        self.run_document_op(
            |app| async move { app.save_snapshot().await },
            |s, _, cx| s.notify(NotificationType::Success, "Saved snapshot", cx),
            cx,
        );
    }

    pub fn load_snapshot(&mut self, id: String, cx: &mut Context<Self>) {
        self.run_document_op(
            move |app| async move { app.load_snapshot(LoadSnapshotParams { id }).await },
            |s, _, cx| {
                s.notify(NotificationType::Success, "Loaded snapshot", cx);
                s.load_snapshots(cx);
            },
            cx,
        );
    }
}
