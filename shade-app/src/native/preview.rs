//! Preview render scheduler — multi-artboard render queue + priority.
//!
//! The host sends viewport state via [`App::update_preview_viewports`]. The
//! scheduler snapshots the editor state, builds a `PreviewRenderRequest` per
//! artboard and dispatches a `ViewportPreview` job for each, priority-sorted.
//! Frames are delivered through [`crate::AppHost::preview_frame`].
//!
//! Cancellation is best-effort: the render worker coalesces consecutive
//! preview jobs (newer supersedes older), so a fresh viewport update discards
//! work that hasn't started yet. Hosts discard stale frames by `generation`.

use crate::native::app::App;
use crate::native::events::{PreviewFrameKind, PreviewQuality};
use crate::native::render::{PreviewCrop, PreviewRenderRequest, RenderJob};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PreviewCropMessage {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ArtboardViewport {
    pub artboard_id: String,
    pub crop: PreviewCropMessage,
    pub target_width: u32,
    pub target_height: u32,
    #[serde(default)]
    pub priority: u32,
    #[serde(default)]
    pub ignore_frame: bool,
    /// Output pixels that changed since the host's last frame of this exact
    /// viewport (e.g. a brush stroke). Only that region (grown to the preview
    /// tile grid) is read back and delivered; `None` delivers the whole frame.
    #[serde(default)]
    pub dirty: Option<PreviewDirtyRect>,
}

/// Rectangle in preview output pixels.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewDirtyRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PreviewDirtyRect {
    pub fn union(self, other: PreviewDirtyRect) -> PreviewDirtyRect {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        PreviewDirtyRect {
            x,
            y,
            width: (self.x + self.width).max(other.x + other.width) - x,
            height: (self.y + self.height).max(other.y + other.height) - y,
        }
    }
}

impl App {
    pub fn update_preview_viewports(
        &self,
        generation: u64,
        quality: PreviewQuality,
        mut viewports: Vec<ArtboardViewport>,
        kind: PreviewFrameKind,
    ) -> Result<(), String> {
        viewports.sort_by_key(|v| v.priority);
        let Ok((stack, sources, canvas_width, canvas_height)) =
            self.editor().render_state()
        else {
            return Ok(()); // no image loaded — nothing to render
        };
        for viewport in viewports {
            let request = PreviewRenderRequest {
                target_width: viewport.target_width.max(1),
                target_height: viewport.target_height.max(1),
                crop: Some(PreviewCrop {
                    x: viewport.crop.x as f32,
                    y: viewport.crop.y as f32,
                    width: viewport.crop.width as f32,
                    height: viewport.crop.height as f32,
                }),
                ignore_frame: Some(viewport.ignore_frame),
                dirty: viewport.dirty,
            };
            // Apply ignore_frame by clearing the document frame on the cloned
            // stack so `frame_or_full` resolves to the full source image.
            let mut job_stack = stack.clone();
            if viewport.ignore_frame {
                job_stack.frame = None;
            }
            self.render_sender
                .send(RenderJob::ViewportPreview {
                    artboard_id: viewport.artboard_id,
                    generation,
                    quality,
                    stack: job_stack,
                    sources: sources.clone(),
                    canvas_width,
                    canvas_height,
                    request,
                    kind,
                })
                .map_err(|e| format!("render queue closed: {e}"))?;
        }
        Ok(())
    }
}
