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
use crate::native::events::{PreviewPixelRect, PreviewQuality};
use crate::native::render::{PreviewCrop, PreviewRenderRequest, RenderJob};

#[derive(Clone, Debug)]
pub struct PreviewCropMessage {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
#[derive(Clone, Debug)]
pub struct ArtboardViewport {
    pub artboard_id: String,
    pub crop: PreviewCropMessage,
    pub target_width: u32,
    pub target_height: u32,
    pub priority: u32,
    pub ignore_frame: bool,
    /// Render without the adjustment layers (before / after): a view of the
    /// document only, its edits stay as they are.
    pub bypass: bool,
    /// Output pixels that changed since the previous frame of this artboard
    /// at the same crop and size (e.g. brush stroke bounds); only those
    /// (tile-snapped) are rendered back. `None` renders the whole frame.
    pub dirty: Option<PreviewPixelRect>,
}

impl App {
    pub fn update_preview_viewports(
        &self,
        generation: u64,
        quality: PreviewQuality,
        mut viewports: Vec<ArtboardViewport>,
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
            };
            // Apply ignore_frame by clearing the document frame on the cloned
            // stack so `frame_or_full` resolves to the full source image.
            let mut job_stack = stack.clone();
            if viewport.ignore_frame {
                job_stack.frame = None;
            }
            if viewport.bypass {
                // Hidden rather than removed: indices and groups stay intact.
                for entry in &mut job_stack.layers {
                    if matches!(entry.layer, shade_lib::Layer::Adjustment { .. }) {
                        entry.visible = false;
                    }
                }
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
                    dirty: viewport.dirty,
                })
                .map_err(|e| format!("render queue closed: {e}"))?;
        }
        Ok(())
    }
}
