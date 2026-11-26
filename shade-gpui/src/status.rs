//! Background-progress state behind the status panel (port of the signals in
//! `utils/use-library-items.ts` and `utils/use-batch-operations.ts`).

use shade_app::AppEvent;

#[derive(Clone, PartialEq, Debug)]
pub struct Progress {
    pub completed: u64,
    /// `0` means unknown (indeterminate bar).
    pub total: u64,
    pub current_name: Option<String>,
}

#[derive(Default)]
pub struct StatusProgress {
    /// Library being indexed, with its progress.
    pub scan: Option<(String, Progress)>,
    pub sync: Option<Progress>,
    pub thumbnails: Option<Progress>,
    pub thumbnail_seq: u64,
    pub export: Option<Progress>,
}

impl StatusProgress {
    /// Track a progress event; returns whether anything changed.
    pub fn apply(&mut self, event: &AppEvent) -> bool {
        match event {
            AppEvent::LibraryScanProgress {
                library_id,
                scanned,
                total,
            } => {
                self.scan = Some((
                    library_id.clone(),
                    Progress {
                        completed: *scanned,
                        total: *total,
                        current_name: None,
                    },
                ));
            }
            AppEvent::LibraryScanComplete { library_id } => {
                if self.scan.as_ref().is_some_and(|(id, _)| id == library_id) {
                    self.scan = None;
                }
            }
            AppEvent::LibrarySyncStarted { .. } => {
                // Listing the remote side can take a while before the first
                // file reports progress; show the sync from the start.
                self.sync = Some(Progress {
                    completed: 0,
                    total: 0,
                    current_name: None,
                });
            }
            AppEvent::LibrarySyncProgress {
                total,
                completed,
                current_name,
                ..
            } => {
                self.sync = (completed < total).then(|| Progress {
                    completed: *completed,
                    total: *total,
                    current_name: current_name.clone(),
                });
            }
            AppEvent::LibrarySyncFinished { .. } => self.sync = None,
            AppEvent::ThumbnailProgress {
                completed,
                total,
                seq,
            } => {
                // Emits may arrive out of order; `seq` is monotonic.
                if *seq <= self.thumbnail_seq {
                    return false;
                }
                self.thumbnail_seq = *seq;
                self.thumbnails = (*total > 0).then(|| Progress {
                    completed: *completed,
                    total: *total,
                    current_name: None,
                });
            }
            AppEvent::BatchExportProgress {
                current,
                total,
                name,
                ..
            } => {
                self.export = (current < total).then(|| Progress {
                    completed: u64::from(*current),
                    total: u64::from(*total),
                    current_name: (!name.is_empty()).then(|| name.clone()),
                });
            }
            _ => return false,
        }
        true
    }

    /// Panels to show, top to bottom, with their titles.
    pub fn panels(&self) -> Vec<(&'static str, &Progress)> {
        let mut panels = Vec::new();
        if let Some(progress) = &self.sync {
            panels.push(("Syncing Library", progress));
        }
        if let Some((_, progress)) = &self.scan {
            panels.push(("Indexing Library", progress));
        }
        if let Some(progress) = &self.thumbnails {
            panels.push(("Generating Thumbnails", progress));
        }
        if let Some(progress) = &self.export {
            panels.push(("Exporting Images", progress));
        }
        panels
    }
}
