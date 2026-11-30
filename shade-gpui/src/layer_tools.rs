//! Layers panel, mask (gradient, brush, subject) and text tool state, and the
//! store operations behind them. Views in `views/layers_panel.rs`,
//! `views/text_style.rs`, `views/layer_controls.rs` and the gradient mask,
//! brush and text overlays in `overlays/` only read this and call these
//! methods. The active tool is `canvas.tool`, the pointer `canvas.hover`.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{Context, PathPromptOptions, RenderImage};
use gpui_component::notification::NotificationType;
use image::{Frame, RgbaImage};
use shade_app::editor::{
    AddFontParams, AddTextLayerParams, CreateBrushMaskParams, DeleteLayerParams,
    FontInfo, GetMaskThumbnailParams, GradientMaskParams, GroupCollapsedParams,
    GradientKind, GroupLayerParams, LayerKind, LayerOpacityParams, LayerVisibility, MaskKind,
    MaskParamsInfo, NewLayerKind,
    MoveLayerParams, RemoveMaskParams, RenameLayerParams, SetMaskInvertedParams,
    SetTextTransformParams, StampBrushMaskParams, StepLayerParams, TextLayerValues,
    TransferMaskParams, UngroupParams, UpdateTextContentParams, UpdateTextStyleParams,
};
use shade_app::App;
use shade_lib::LayerId;
use crate::canvas_math::freehand::{
    FreehandPoint, FreehandStroke, FreehandStrokeBuilder, FreehandStrokeOptions,
    FreehandStrokeStyle,
};
use crate::canvas_math::types::{Point, Rect};
use crate::canvas_math::view::rect_union;

use crate::canvas::Tool;
use crate::overlays::OverlayView;
use crate::store::Store;

pub const BRUSH_RADIUS_RANGE: (f32, f32) = (5.0, 500.0);
/// Brush mask painting overlay colour (shade-web `use-brush-overlay.ts`).
pub const MASK_OVERLAY_BGRA: [u8; 3] = [30, 30, 220];
pub const MASK_OVERLAY_ALPHA: f32 = 0.4;
/// Screen distance (px) at which a gradient handle is grabbed.
pub const GRADIENT_GRAB_RADIUS: f64 = 14.0;
/// Image-pixel padding around text bounds for hit testing.
pub const TEXT_HIT_PADDING: f64 = 4.0;
pub const MASK_THUMBNAIL_SIZE: u32 = 32;
pub const NEW_TEXT_SIZE_PX: f32 = 120.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum GradientShape {
    Linear { x1: f32, y1: f32, x2: f32, y2: f32 },
    Radial { cx: f32, cy: f32, radius: f32 },
}

impl GradientShape {
    pub fn from_info(info: &MaskParamsInfo) -> Option<Self> {
        let field = |v: Option<f32>| v.expect("gradient mask params are complete");
        match info.kind {
            MaskKind::Linear => Some(Self::Linear {
                x1: field(info.x1),
                y1: field(info.y1),
                x2: field(info.x2),
                y2: field(info.y2),
            }),
            MaskKind::Radial => Some(Self::Radial {
                cx: field(info.cx),
                cy: field(info.cy),
                radius: field(info.radius),
            }),
            MaskKind::Brush | MaskKind::Subject => None,
        }
    }

    pub fn params(self, layer: LayerId) -> GradientMaskParams {
        let mut params = GradientMaskParams {
            layer,
            kind: match self {
                Self::Linear { .. } => GradientKind::Linear,
                Self::Radial { .. } => GradientKind::Radial,
            },
            x1: None,
            y1: None,
            x2: None,
            y2: None,
            cx: None,
            cy: None,
            radius: None,
        };
        match self {
            Self::Linear { x1, y1, x2, y2 } => {
                (params.x1, params.y1, params.x2, params.y2) =
                    (Some(x1), Some(y1), Some(x2), Some(y2));
            }
            Self::Radial { cx, cy, radius } => {
                (params.cx, params.cy, params.radius) =
                    (Some(cx), Some(cy), Some(radius));
            }
        }
        params
    }

    pub fn info(self) -> MaskParamsInfo {
        let p = self.params(LayerId(0));
        MaskParamsInfo {
            kind: match p.kind {
                GradientKind::Linear => MaskKind::Linear,
                GradientKind::Radial => MaskKind::Radial,
            },
            x1: p.x1,
            y1: p.y1,
            x2: p.x2,
            y2: p.y2,
            cx: p.cx,
            cy: p.cy,
            radius: p.radius,
        }
    }

    /// Handle positions in image coordinates.
    pub fn handles(self) -> [(GradientHandle, Point); 2] {
        let p = |x: f32, y: f32| Point {
            x: f64::from(x),
            y: f64::from(y),
        };
        match self {
            Self::Linear { x1, y1, x2, y2 } => [
                (GradientHandle::Start, p(x1, y1)),
                (GradientHandle::End, p(x2, y2)),
            ],
            Self::Radial { cx, cy, radius } => [
                (GradientHandle::Edge, p(cx + radius, cy)),
                (GradientHandle::Center, p(cx, cy)),
            ],
        }
    }

    /// The shape with `handle` moved by `delta` image pixels.
    pub fn dragged(self, handle: GradientHandle, dx: f32, dy: f32) -> Self {
        match (self, handle) {
            (Self::Linear { x1, y1, x2, y2 }, GradientHandle::Start) => Self::Linear {
                x1: x1 + dx,
                y1: y1 + dy,
                x2,
                y2,
            },
            (Self::Linear { x1, y1, x2, y2 }, GradientHandle::End) => Self::Linear {
                x1,
                y1,
                x2: x2 + dx,
                y2: y2 + dy,
            },
            (Self::Radial { cx, cy, radius }, GradientHandle::Center) => Self::Radial {
                cx: cx + dx,
                cy: cy + dy,
                radius,
            },
            (Self::Radial { cx, cy, radius }, GradientHandle::Edge) => Self::Radial {
                cx,
                cy,
                radius: (radius + dx).hypot(dy).max(1.0),
            },
            _ => unreachable!("handle does not belong to this gradient kind"),
        }
    }

    /// Switch kind, keeping the geometry roughly in place (shade-web
    /// `setGradientMaskKind`).
    pub fn converted(self, radial: bool) -> Self {
        match (self, radial) {
            (Self::Linear { x1, y1, x2, y2 }, true) => Self::Radial {
                cx: (x1 + x2) / 2.0,
                cy: (y1 + y2) / 2.0,
                radius: ((x2 - x1).hypot(y2 - y1) / 2.0).max(1.0),
            },
            (Self::Radial { cx, cy, radius }, false) => Self::Linear {
                x1: cx,
                y1: cy - radius,
                x2: cx,
                y2: cy + radius,
            },
            _ => self,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GradientHandle {
    Start,
    End,
    Center,
    Edge,
}

pub struct GradientDrag {
    pub layer_idx: usize,
    pub handle: GradientHandle,
    /// Pointer at drag start, viewport-local screen pixels.
    pub start: Point,
    pub origin: GradientShape,
}

pub struct BrushSettings {
    /// Brush radius in image pixels.
    pub radius: f32,
    pub softness: f32,
    pub erase: bool,
}

impl Default for BrushSettings {
    fn default() -> Self {
        Self {
            radius: 100.0,
            softness: 0.5,
            erase: false,
        }
    }
}

pub struct BrushStroke {
    pub layer_idx: usize,
    pub erase: bool,
    /// Image position of the last stamp.
    pub last_stamp: Point,
    pub builder: FreehandStrokeBuilder,
}

/// Red coverage image of the brush mask being painted.
pub struct MaskOverlay {
    pub key: (usize, u64),
    pub image: Arc<RenderImage>,
}

/// Move of text layer `idx`: the press (viewport-local), the layer's
/// translation and bounds (artboard-local) then.
pub struct TextDrag {
    pub idx: usize,
    pub start: Point,
    pub origin: (f32, f32),
    pub bounds: Rect,
    pub moved: bool,
}

#[derive(Default)]
pub struct LayerTools {
    /// The selected layer's mask (not the layer itself) is selected.
    pub mask_selected: bool,
    pub brush: BrushSettings,
    pub stroke: Option<BrushStroke>,
    /// Finished strokes still drawn until the mask overlay catches up.
    pub finished_strokes: Vec<(FreehandStroke, bool)>,
    pub mask_overlay: Option<MaskOverlay>,
    pub mask_overlay_request: Option<(usize, u64)>,
    /// Layers panel thumbnails: layer index -> (stack generation, image).
    pub mask_thumbnails: HashMap<usize, (u64, Arc<RenderImage>)>,
    pub gradient_drag: Option<GradientDrag>,
    pub gradient_draft: Option<GradientShape>,
    /// A subject pick is running; the tile shows a spinner.
    pub subject_pending: bool,
    /// The text layer being edited.
    pub editing_text: Option<LayerId>,
    /// A text layer being moved with the select tool.
    pub text_drag: Option<TextDrag>,
    /// Bumped whenever text editing starts; the text overlay reloads its
    /// field contents when this changes.
    pub text_edit_session: u64,
    pub fonts: Vec<FontInfo>,
    /// Blob hashes of document fonts already loaded into GPUI's text system.
    pub gpui_fonts: HashSet<String>,
}

impl Store {
    // ── Shared helpers ──────────────────────────────────────────────────

    pub fn layer_info(&self, idx: usize) -> Option<&shade_app::editor::LayerEntryInfo> {
        self.stack.as_ref()?.layers.get(idx)
    }

    /// Index of layer `id` in the current stack.
    pub fn layer_index(&self, id: LayerId) -> Option<usize> {
        self.stack.as_ref()?.layers.iter().position(|layer| layer.id == id)
    }

    /// Id of the layer at `idx` in the current stack.
    pub fn layer_id_at(&self, idx: usize) -> LayerId {
        self.layer_info(idx).expect("a layer at the index").id
    }

    /// Index of the selected layer, while it is in the stack.
    pub fn selected_index(&self) -> Option<usize> {
        self.layer_index(self.selected_layer?)
    }

    /// Index of the text layer being edited, while it is in the stack.
    pub fn editing_text_index(&self) -> Option<usize> {
        self.layer_index(self.layer_tools.editing_text?)
    }

    pub fn layer_info_mut(
        &mut self,
        idx: usize,
    ) -> &mut shade_app::editor::LayerEntryInfo {
        &mut self
            .stack
            .as_mut()
            .expect("layer edits need a stack")
            .layers[idx]
    }

    pub fn canvas_size(&self) -> (f32, f32) {
        let doc = &self.document.as_ref().expect("no open document").info;
        (doc.canvas_width as f32, doc.canvas_height as f32)
    }

    /// Queue a document job and continue on the UI with its result once it
    /// ran (after every job queued before it).
    pub fn queue_then<T, F, Fut>(
        &mut self,
        job: F,
        then: impl FnOnce(&mut Store, T, &mut Context<Store>) + 'static,
        cx: &mut Context<Store>,
    ) where
        T: Send + 'static,
        F: FnOnce(Arc<App>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = shade_app::Result<T>> + Send + 'static,
    {
        let (sender, receiver) = futures::channel::oneshot::channel();
        self.queue(move |app| async move {
            let value = job(app).await?;
            // The receiver only goes away with the store (quitting).
            let _ = sender.send(value);
            Ok(())
        });
        cx.spawn(async move |this, cx| {
            // A failed job drops the sender; its error is reported by `JobDone`.
            if let Ok(value) = receiver.await {
                this.update(cx, |s, cx| {
                    then(s, value, cx);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    // ── Layers panel ────────────────────────────────────────────────────

    pub fn select_layer(&mut self, id: LayerId, cx: &mut Context<Self>) {
        self.selected_layer = Some(id);
        self.layer_tools.mask_selected = false;
        // The image layer carries the transform handles; leaving another tool
        // active would hide them.
        let image = self
            .layer_index(id)
            .and_then(|idx| self.layer_info(idx))
            .is_some_and(|layer| layer.kind == LayerKind::Image);
        if self.canvas.tool == Tool::Subject {
            // Keep picking, but start from clicks on the newly selected layer.
            self.core.app.subject.reset_points();
        } else if image || self.canvas.tool == Tool::Gradient {
            self.put_tool(Tool::Select);
        }
        cx.notify();
    }

    pub fn select_mask(&mut self, id: LayerId, cx: &mut Context<Self>) {
        self.selected_layer = Some(id);
        self.layer_tools.mask_selected = true;
        let kind = self
            .layer_index(id)
            .and_then(|idx| self.layer_info(idx))
            .and_then(|l| l.mask_params.as_ref())
            .map(|p| p.kind);
        if kind == Some(MaskKind::Subject) {
            // Continue refining this subject mask with clicks.
            self.set_tool(Tool::Subject, cx);
            return;
        }
        self.put_tool(match kind {
            Some(MaskKind::Brush) => Tool::Brush,
            Some(_) => Tool::Gradient,
            None => Tool::Select,
        });
        cx.notify();
    }

    pub fn add_adjustment_layer(&mut self, cx: &mut Context<Self>) {
        self.queue_then(
            |app| async move {
                app.edit(|st| {
                    st.add_layer(NewLayerKind::Adjustment)
                })
                .await
            },
            |s, id, cx| s.select_layer(id, cx),
            cx,
        );
    }

    /// Pick image files and add each as an image layer on top of the open
    /// document.
    pub fn add_image_layer_file(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add Image Layer".into()),
        });
        cx.spawn(async move |this, cx| {
            let paths = match paths.await.expect("path prompt was dropped") {
                Ok(Some(paths)) => paths,
                Ok(None) => return,
                Err(error) => {
                    this.update(cx, |s, cx| {
                        s.set_status(format!("Add image layer failed: {error}"), cx)
                    })
                    .ok();
                    return;
                }
            };
            this.update(cx, |s, cx| s.add_image_layer_paths(paths, cx))
                .ok();
        })
        .detach();
    }

    /// Add the image files `paths` as image layers on top, in order; the
    /// files are stored with the edit. Selects the last one added.
    pub fn add_image_layer_paths(&mut self, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        for path in paths {
            self.queue_then(
                move |app| async move {
                    let name = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned());
                    let bytes = tokio::task::spawn_blocking(move || std::fs::read(&path))
                        .await
                        .map_err(shade_app::Error::from)?
                        .map_err(shade_app::Error::from)?;
                    app.add_image_layer(bytes, name).await
                },
                |s, id, cx| s.select_layer(id, cx),
                cx,
            );
        }
    }

    pub fn delete_layer_at(&mut self, layer_idx: usize, cx: &mut Context<Self>) {
        let layer = self.layer_id_at(layer_idx);
        assert!(
            !self.layer_info(layer_idx).is_some_and(|l| l.base),
            "the base image layer cannot be deleted"
        );
        if self
            .layer_info(layer_idx)
            .is_some_and(|l| l.kind == LayerKind::Group)
        {
            // A group takes its members along; the next snapshot shows the result.
            self.selected_layer = None;
        } else {
            self.stack
                .as_mut()
                .expect("a layer implies a stack")
                .layers
                .remove(layer_idx);
            if self.selected_layer == Some(layer) {
                self.selected_layer = None;
            }
            if self.layer_tools.editing_text == Some(layer) {
                self.layer_tools.editing_text = None;
            }
        }
        self.clear_mask_thumbnails();
        self.queue(move |app| async move {
            app.edit(|st| st.delete_layer(DeleteLayerParams { layer }))
                .await
        });
        cx.notify();
    }

    /// Move layer `from` (a group with its members) so it lands before the
    /// layer currently at `to` (`to == len` moves it to the top). Group
    /// membership follows the drop position, so the core decides the result.
    pub fn move_layer(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        let layer = self.layer_id_at(from);
        self.queue_then(
            move |app| async move {
                let moved = app.editor().move_layer(MoveLayerParams { layer, to })?;
                if moved {
                    app.commit_editor_change().await?;
                }
                Ok(moved)
            },
            // The selection follows the layer by id; mask thumbnails are by index.
            |s, _moved, _| s.clear_mask_thumbnails(),
            cx,
        );
    }

    /// Layers panel arrow: step `layer_idx` up / down, into or out of groups.
    pub fn step_layer(&mut self, layer_idx: usize, up: bool, cx: &mut Context<Self>) {
        let layer = self.layer_id_at(layer_idx);
        self.queue_then(
            move |app| async move {
                let moved = app.editor().step_layer(StepLayerParams { layer, up })?;
                if moved {
                    app.commit_editor_change().await?;
                }
                Ok(moved)
            },
            |s, _moved, _| s.clear_mask_thumbnails(),
            cx,
        );
    }

    /// Wrap the selected layer in a new group and select the group.
    pub fn group_selected_layer(&mut self, cx: &mut Context<Self>) {
        let layer = self
            .selected_layer
            .filter(|_| self.selected_index().is_some())
            .expect("grouping needs a selected layer");
        self.queue_then(
            move |app| async move {
                app.edit(|st| st.group_layer(GroupLayerParams { layer })).await
            },
            |s, id, cx| s.select_layer(id, cx),
            cx,
        );
    }

    pub fn ungroup(&mut self, group_idx: usize, cx: &mut Context<Self>) {
        self.selected_layer = None;
        let group = self.layer_id_at(group_idx);
        self.queue_edit(move |st| st.ungroup(UngroupParams { group }));
        cx.notify();
    }

    pub fn set_group_collapsed(
        &mut self,
        group_idx: usize,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) {
        self.layer_info_mut(group_idx).collapsed = collapsed;
        let group = self.layer_id_at(group_idx);
        self.queue_edit(move |st| st.set_group_collapsed(GroupCollapsedParams { group, collapsed }));
        cx.notify();
    }

    pub fn set_layer_visible(
        &mut self,
        layer_idx: usize,
        visible: bool,
        cx: &mut Context<Self>,
    ) {
        self.layer_info_mut(layer_idx).visible = visible;
        let layer = self.layer_id_at(layer_idx);
        self.queue(move |app| async move {
            app.edit(|st| st.set_layer_visible(LayerVisibility { layer, visible }))
                .await
        });
        cx.notify();
    }

    pub fn set_layer_opacity(
        &mut self,
        layer_idx: usize,
        opacity: f32,
        cx: &mut Context<Self>,
    ) {
        if self
            .layer_info(layer_idx)
            .is_some_and(|l| l.opacity == opacity)
        {
            return;
        }
        self.layer_info_mut(layer_idx).opacity = opacity;
        let layer = self.layer_id_at(layer_idx);
        self.queue_edit(move |st| {
            st.set_layer_opacity(LayerOpacityParams { layer, opacity })
        });
        cx.notify();
    }

    pub fn rename_layer(
        &mut self,
        layer_idx: usize,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let name = Some(name.trim().to_string()).filter(|n| !n.is_empty());
        if self.layer_info(layer_idx).is_some_and(|l| l.name == name) {
            return;
        }
        self.layer_info_mut(layer_idx).name = name.clone();
        let layer = self.layer_id_at(layer_idx);
        self.queue(move |app| async move {
            app.edit(|st| st.rename_layer(RenameLayerParams { layer, name }))
                .await
        });
        cx.notify();
    }

    pub fn remove_mask(&mut self, layer_idx: usize, cx: &mut Context<Self>) {
        let info = self.layer_info_mut(layer_idx);
        info.has_mask = false;
        info.mask_params = None;
        info.mask_inverted = false;
        let layer = self.layer_id_at(layer_idx);
        if self.selected_index() == Some(layer_idx) {
            self.layer_tools.mask_selected = false;
            self.put_tool(Tool::Select);
        }
        self.queue(move |app| async move {
            app.edit(|st| st.remove_mask(RemoveMaskParams { layer }))
                .await
        });
        cx.notify();
    }

    /// Move layer `from`'s mask onto layer `to` (with `copy`, give `to` a copy),
    /// replacing any mask there; selects the moved mask. One undo step.
    pub fn transfer_mask(&mut self, from: usize, to: usize, copy: bool, cx: &mut Context<Self>) {
        if from == to {
            return;
        }
        if self.selected_index() == Some(from) && !copy {
            self.layer_tools.mask_selected = false;
            self.put_tool(Tool::Select);
        }
        self.clear_mask_thumbnails();
        let (from, to) = (self.layer_id_at(from), self.layer_id_at(to));
        self.queue_then(
            move |app| async move {
                app.editor().transfer_mask(TransferMaskParams { from, to, copy })?;
                app.commit_editor_change_step().await.map(|_| ())
            },
            move |s, (), cx| s.select_mask(to, cx),
            cx,
        );
        cx.notify();
    }

    /// Flip how layer `layer_idx`'s mask is interpreted, as its own undo step.
    pub fn toggle_mask_inverted(&mut self, layer_idx: usize, cx: &mut Context<Self>) {
        let inverted = {
            let layer = self.layer_info_mut(layer_idx);
            if !layer.has_mask {
                return;
            }
            layer.mask_inverted = !layer.mask_inverted;
            layer.mask_inverted
        };
        let layer = self.layer_id_at(layer_idx);
        self.queue(move |app| async move {
            app.editor()
                .set_mask_inverted(SetMaskInvertedParams { layer, inverted })?;
            app.commit_editor_change_step().await.map(|_| ())
        });
        cx.notify();
    }

    /// Drop per-document tool state when another image opens.
    pub fn reset_layer_tools_for_document(&mut self) {
        self.clear_mask_thumbnails();
        self.core.app.subject.clear();
        if let Some(overlay) = self.layer_tools.mask_overlay.take() {
            self.pending_drops.push(overlay.image);
        }
        let tools = &mut self.layer_tools;
        tools.mask_selected = false;
        tools.stroke = None;
        tools.finished_strokes.clear();
        tools.mask_overlay_request = None;
        tools.gradient_drag = None;
        tools.gradient_draft = None;
        tools.subject_pending = false;
        tools.editing_text = None;
        tools.text_drag = None;
        tools.fonts.clear();
    }

    /// Forget every mask thumbnail (layer indices shifted).
    pub fn clear_mask_thumbnails(&mut self) {
        let dropped = self
            .layer_tools
            .mask_thumbnails
            .drain()
            .map(|(_, (_, image))| image);
        self.pending_drops.extend(dropped);
    }

    /// Refresh the layers panel's mask thumbnails whose stack generation is
    /// out of date. Thumbnails are tiny, so this runs synchronously.
    pub fn refresh_mask_thumbnails(&mut self) {
        let Some(stack) = &self.stack else {
            return;
        };
        let generation = stack.generation;
        let masked: Vec<usize> = stack
            .layers
            .iter()
            .enumerate()
            .filter(|(_, l)| l.has_mask)
            .map(|(idx, _)| idx)
            .collect();
        let stale: Vec<usize> = masked
            .iter()
            .copied()
            .filter(|idx| {
                self.layer_tools
                    .mask_thumbnails
                    .get(idx)
                    .is_none_or(|(g, _)| *g != generation)
            })
            .collect();
        let mut dropped = Vec::new();
        self.layer_tools.mask_thumbnails.retain(|idx, (_, image)| {
            let keep = masked.contains(idx);
            if !keep {
                dropped.push(image.clone());
            }
            keep
        });
        for layer_idx in stale {
            let layer = self.layer_id_at(layer_idx);
            // The core may not have the mask yet (optimistic UI state).
            let Ok(thumb) =
                self.core
                    .app
                    .editor()
                    .mask_thumbnail(GetMaskThumbnailParams {
                        layer,
                        max_w: MASK_THUMBNAIL_SIZE,
                        max_h: MASK_THUMBNAIL_SIZE,
                    })
            else {
                continue;
            };
            let image = gray_image(&thumb.pixels, thumb.width, thumb.height);
            if let Some((_, old)) = self
                .layer_tools
                .mask_thumbnails
                .insert(layer_idx, (generation, image))
            {
                dropped.push(old);
            }
        }
        self.pending_drops.extend(dropped);
    }

    // ── Gradient masks ──────────────────────────────────────────────────

    /// Give layer `idx` a top-to-bottom linear gradient mask unless it has
    /// a gradient already (shade-web `activateGradientMaskTool`).
    pub fn ensure_gradient_mask(&mut self, idx: usize, cx: &mut Context<Self>) {
        let existing = self
            .layer_info(idx)
            .and_then(|l| l.mask_params.as_ref())
            .and_then(GradientShape::from_info);
        if existing.is_none() {
            let (_, h) = self.canvas_size();
            self.apply_gradient(
                idx,
                GradientShape::Linear {
                    x1: 0.0,
                    y1: 0.0,
                    x2: 0.0,
                    y2: h,
                },
                cx,
            );
        }
    }

    pub fn apply_gradient(
        &mut self,
        layer_idx: usize,
        shape: GradientShape,
        cx: &mut Context<Self>,
    ) {
        let layer = self.layer_info_mut(layer_idx);
        layer.has_mask = true;
        layer.mask_params = Some(shape.info());
        let params = shape.params(self.layer_id_at(layer_idx));
        self.queue(move |app| async move {
            app.edit(|st| st.apply_gradient_mask(params)).await
        });
        cx.notify();
    }

    /// Gradient whose handles are shown: the drag draft, else the selected
    /// layer's gradient mask while its mask is selected.
    pub fn active_gradient(&self) -> Option<(usize, GradientShape)> {
        let idx = self.selected_index()?;
        if let Some(draft) = self.layer_tools.gradient_draft {
            return Some((idx, draft));
        }
        if !self.layer_tools.mask_selected {
            return None;
        }
        let shape =
            GradientShape::from_info(self.layer_info(idx)?.mask_params.as_ref()?)?;
        Some((idx, shape))
    }

    pub fn set_gradient_kind(&mut self, radial: bool, cx: &mut Context<Self>) {
        let Some((idx, shape)) = self.active_gradient() else {
            return;
        };
        let next = shape.converted(radial);
        if next != shape {
            self.apply_gradient(idx, next, cx);
        }
    }

    pub fn gradient_handle_at(
        &self,
        view: &OverlayView,
        local: Point,
    ) -> Option<GradientHandle> {
        let (_, shape) = self.active_gradient()?;
        shape.handles().into_iter().find_map(|(handle, at)| {
            let s = view.to_screen(at);
            ((s.x - local.x).hypot(s.y - local.y) <= GRADIENT_GRAB_RADIUS)
                .then_some(handle)
        })
    }

    pub fn drag_gradient(
        &mut self,
        view: &OverlayView,
        local: Point,
        cx: &mut Context<Self>,
    ) {
        let drag = self
            .layer_tools
            .gradient_drag
            .as_ref()
            .expect("no gradient drag in progress");
        let scale = view.scale();
        let dx = ((local.x - drag.start.x) / scale) as f32;
        let dy = ((local.y - drag.start.y) / scale) as f32;
        self.layer_tools.gradient_draft = Some(drag.origin.dragged(drag.handle, dx, dy));
        cx.notify();
    }

    pub fn end_gradient_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.layer_tools.gradient_drag.take() else {
            return;
        };
        if let Some(draft) = self.layer_tools.gradient_draft.take() {
            if draft != drag.origin {
                self.apply_gradient(drag.layer_idx, draft, cx);
            }
        }
        cx.notify();
    }

    // ── Subject masks ───────────────────────────────────────────────────

    /// The subject picker reacts to clicks on the viewport.
    pub fn subject_active(&self) -> bool {
        self.canvas.tool == Tool::Subject
    }

    /// Pick the object under a viewport click and install the refined mask on
    /// the selected layer. `positive = false` (Alt) removes the clicked area.
    pub fn add_subject_point(
        &mut self,
        view: &OverlayView,
        local: Point,
        positive: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(layer) = self.selected_layer.filter(|_| self.selected_index().is_some()) else {
            return;
        };
        let at = view.to_artboard(local);
        self.layer_tools.subject_pending = true;
        let (sender, receiver) = futures::channel::oneshot::channel();
        self.queue(move |app| async move {
            let _ = sender.send(
                app.add_subject_point(layer, at.x as f32, at.y as f32, positive)
                    .await,
            );
            Ok(())
        });
        cx.spawn(async move |this, cx| {
            let result = receiver.await;
            this.update(cx, |s, cx| {
                s.layer_tools.subject_pending = false;
                match result {
                    Ok(Ok(())) => s.refresh_mask_thumbnails(),
                    Ok(Err(error)) => s.set_status(error.to_string(), cx),
                    Err(_) => {
                        s.set_status("Subject picking was interrupted.".into(), cx)
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    // ── Brush masks ─────────────────────────────────────────────────────

    /// Brush painting is live when the brush tool is armed on a selected
    /// layer, or the layer's brush mask is selected.
    pub fn brush_active(&self) -> bool {
        let Some(idx) = self.selected_index() else {
            return false;
        };
        let brush_mask = self
            .layer_info(idx)
            .and_then(|l| l.mask_params.as_ref())
            .is_some_and(|p| p.kind == MaskKind::Brush);
        self.canvas.tool == Tool::Brush || (self.layer_tools.mask_selected && brush_mask)
    }

    pub fn begin_stroke(
        &mut self,
        view: &OverlayView,
        local: Point,
        erase: bool,
        cx: &mut Context<Self>,
    ) {
        let layer_idx = self
            .selected_index()
            .expect("brush painting needs a selected layer");
        let has_brush_mask = self
            .layer_info(layer_idx)
            .and_then(|l| l.mask_params.as_ref())
            .is_some_and(|p| p.kind == MaskKind::Brush);
        if !has_brush_mask {
            // Queued ahead of the stroke's stamps; committed with the stroke
            // in `end_stroke`.
            let layer = self.layer_id_at(layer_idx);
            self.queue(move |app| async move {
                app.editor().create_brush_mask(CreateBrushMaskParams { layer })
            });
            let layer = self.layer_info_mut(layer_idx);
            layer.has_mask = true;
            layer.mask_params = Some(MaskParamsInfo {
                kind: MaskKind::Brush,
                x1: None,
                y1: None,
                x2: None,
                y2: None,
                cx: None,
                cy: None,
                radius: None,
            });
        }
        let at = view.to_artboard(local);
        let mut builder = FreehandStrokeBuilder::new(FreehandStrokeOptions {
            min_distance: 1.0 / view.scale(),
            style: FreehandStrokeStyle {
                color: [1.0, 1.0, 1.0, 1.0],
                width: f64::from(self.layer_tools.brush.radius) * 2.0,
                opacity: 1.0,
            },
            ..FreehandStrokeOptions::default()
        });
        builder.reset(Some(freehand_point(at)));
        self.layer_tools.stroke = Some(BrushStroke {
            layer_idx,
            erase,
            last_stamp: at,
            builder,
        });
        self.stamp(&[at], cx);
    }

    /// Extend the stroke to `local`, stamping at fixed spacing along the way
    /// (shade-web `brush_paint` gesture).
    pub fn extend_stroke(
        &mut self,
        view: &OverlayView,
        local: Point,
        cx: &mut Context<Self>,
    ) {
        let spacing = f64::from(self.layer_tools.brush.radius * 0.3).max(1.0);
        let stroke = self
            .layer_tools
            .stroke
            .as_mut()
            .expect("no stroke in progress");
        let at = view.to_artboard(local);
        stroke.builder.add_point(freehand_point(at));
        let (dx, dy) = (at.x - stroke.last_stamp.x, at.y - stroke.last_stamp.y);
        let dist = dx.hypot(dy);
        let mut stamps = Vec::new();
        let mut d = spacing;
        while d <= dist {
            stamps.push(Point {
                x: stroke.last_stamp.x + dx / dist * d,
                y: stroke.last_stamp.y + dy / dist * d,
            });
            d += spacing;
        }
        if let Some(last) = stamps.last() {
            stroke.last_stamp = *last;
            self.stamp(&stamps, cx);
        }
        cx.notify();
    }

    /// Stamp the brush at `points` (image coordinates) into the mask, in
    /// order with every other document job, then re-render just the touched
    /// region.
    pub fn stamp(&mut self, points: &[Point], cx: &mut Context<Self>) {
        let stroke = self
            .layer_tools
            .stroke
            .as_ref()
            .expect("no stroke in progress");
        let (layer_idx, erase) = (stroke.layer_idx, stroke.erase);
        let brush = &self.layer_tools.brush;
        let (radius, softness) = (brush.radius, brush.softness);
        let r = f64::from(radius);
        let dirty = points
            .iter()
            .map(|p| Rect {
                x: p.x - r,
                y: p.y - r,
                width: 2.0 * r,
                height: 2.0 * r,
            })
            .reduce(rect_union)
            .expect("stamp needs points");
        let layer = self.layer_id_at(layer_idx);
        let stamps: Vec<_> = points
            .iter()
            .map(|p| StampBrushMaskParams {
                layer,
                cx: p.x as f32,
                cy: p.y as f32,
                radius,
                softness,
                erase,
            })
            .collect();
        self.queue_then(
            move |app| async move {
                let mut editor = app.editor();
                stamps
                    .into_iter()
                    .try_for_each(|stamp| editor.stamp_brush_mask(stamp))
            },
            move |s, (), _| s.request_dirty_preview(dirty),
            cx,
        );
        cx.notify();
    }

    pub fn end_stroke(&mut self, cx: &mut Context<Self>) {
        let Some(mut stroke) = self.layer_tools.stroke.take() else {
            return;
        };
        self.layer_tools
            .finished_strokes
            .push((stroke.builder.finish(), stroke.erase));
        // One undo step per stroke: `record`'s merge window would otherwise
        // fold back-to-back strokes into the previous step.
        self.queue(
            |app| async move { app.commit_editor_change_step().await.map(|_| ()) },
        );
        cx.notify();
    }

    /// The selected layer's mask coverage is shown on the canvas.
    pub fn mask_overlay_active(&self) -> bool {
        self.layer_tools.mask_selected || self.brush_active() || self.subject_active()
    }

    /// Fetch the red coverage overlay of the selected layer's mask: while a
    /// mask row is selected, or while painting/picking one.
    pub fn sync_mask_overlay(&mut self, cx: &mut Context<Self>) {
        let idx = self
            .selected_index()
            .filter(|_| self.mask_overlay_active());
        let has_mask = idx
            .and_then(|idx| self.layer_info(idx))
            .is_some_and(|layer| layer.has_mask);
        // Leaving the mask or losing it (undo) drops the overlay and the
        // strokes painted onto it.
        if !has_mask {
            if let Some(old) = self.layer_tools.mask_overlay.take() {
                self.pending_drops.push(old.image);
            }
            self.layer_tools.finished_strokes.clear();
            self.layer_tools.mask_overlay_request = None;
            return;
        }
        let idx = idx.expect("an active mask implies a selected layer");
        let inverted = self
            .layer_info(idx)
            .is_some_and(|layer| layer.mask_inverted);
        let key = (idx, self.stack.as_ref().map_or(0, |s| s.generation));
        let current = self.layer_tools.mask_overlay.as_ref().map(|o| o.key);
        if self.layer_tools.stroke.is_some()
            || current == Some(key)
            || self.layer_tools.mask_overlay_request == Some(key)
        {
            return;
        }
        self.layer_tools.mask_overlay_request = Some(key);
        let (w, h) = self.canvas_size();
        let long = (self.viewport.screen.width.max(self.viewport.screen.height)
            * self.viewport.scale_factor)
            .max(1024.0) as f32;
        let scale = (long / w.max(h)).min(1.0);
        let (max_w, max_h) = ((w * scale).round() as u32, (h * scale).round() as u32);
        let layer = self.layer_id_at(idx);
        let thumb = self.core.spawn(move |app| async move {
            app.editor().mask_thumbnail(GetMaskThumbnailParams {
                layer,
                max_w,
                max_h,
            })
        });
        cx.spawn(async move |this, cx| {
            let thumb = thumb.await;
            this.update(cx, |s, cx| {
                if s.layer_tools.mask_overlay_request != Some(key) {
                    return;
                }
                s.layer_tools.mask_overlay_request = None;
                // The mask can vanish meanwhile (undo); the next sync retries.
                let Ok(thumb) = thumb else {
                    return;
                };
                let image = mask_overlay_image(
                    &thumb.pixels,
                    thumb.width,
                    thumb.height,
                    inverted,
                );
                if let Some(old) = s
                    .layer_tools
                    .mask_overlay
                    .replace(MaskOverlay { key, image })
                {
                    s.pending_drops.push(old.image);
                }
                s.layer_tools.finished_strokes.clear();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    // ── Text layers ─────────────────────────────────────────────────────

    pub fn text_layer(&self, idx: usize) -> Option<&TextLayerValues> {
        self.layer_info(idx)?.text.as_ref()
    }

    /// The selected layer, when it is a text layer.
    pub fn selected_text_layer(&self) -> Option<(usize, &TextLayerValues)> {
        let idx = self.selected_index()?;
        Some((idx, self.text_layer(idx)?))
    }

    /// The selected layer, when it is an image layer.
    pub fn selected_image_layer(&self) -> Option<usize> {
        let idx = self.selected_index()?;
        self.layer_info(idx)
            .is_some_and(|layer| layer.kind == LayerKind::Image)
            .then_some(idx)
    }

    /// Topmost visible text layer under `local` (shade-web
    /// `textLayerAtImagePoint`).
    pub fn text_layer_at(&self, view: &OverlayView, local: Point) -> Option<usize> {
        let at = view.to_artboard(local);
        let layers = &self.stack.as_ref()?.layers;
        layers.iter().enumerate().rev().find_map(|(idx, layer)| {
            let text = layer.text.as_ref().filter(|_| layer.visible)?;
            let b = text.bounds?;
            let (bx, by, bw, bh) = (
                f64::from(b.x),
                f64::from(b.y),
                f64::from(b.width),
                f64::from(b.height),
            );
            let t = &text.transform;
            let (cx, cy) = (bx + bw * 0.5, by + bh * 0.5);
            let (sin, cos) = (-f64::from(t.rotation)).sin_cos();
            let (dx, dy) = (at.x - cx, at.y - cy);
            let sx = if t.scale_x == 0.0 {
                1.0
            } else {
                f64::from(t.scale_x)
            };
            let sy = if t.scale_y == 0.0 {
                1.0
            } else {
                f64::from(t.scale_y)
            };
            let lx = cx + (dx * cos - dy * sin) / sx;
            let ly = cy + (dx * sin + dy * cos) / sy;
            let pad = TEXT_HIT_PADDING;
            (lx >= bx - pad
                && lx <= bx + bw + pad
                && ly >= by - pad
                && ly <= by + bh + pad)
                .then_some(idx)
        })
    }

    /// Text layer bounds (artboard-local).
    pub fn text_bounds(&self, idx: usize) -> Option<Rect> {
        let b = self.text_layer(idx)?.bounds?;
        Some(Rect {
            x: f64::from(b.x),
            y: f64::from(b.y),
            width: f64::from(b.width),
            height: f64::from(b.height),
        })
    }

    pub fn start_text_editing(&mut self, id: LayerId, cx: &mut Context<Self>) {
        self.selected_layer = Some(id);
        self.layer_tools.mask_selected = false;
        self.layer_tools.editing_text = Some(id);
        self.layer_tools.text_edit_session += 1;
        self.refresh_fonts(cx);
        cx.notify();
    }

    pub fn finish_text_editing(&mut self, cx: &mut Context<Self>) {
        if self.layer_tools.editing_text.take().is_some() {
            cx.notify();
        }
    }

    pub fn set_text_content(
        &mut self,
        layer_idx: usize,
        content: String,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = self
            .stack
            .as_mut()
            .and_then(|s| s.layers.get_mut(layer_idx))
            .and_then(|l| l.text.as_mut())
        else {
            return;
        };
        if text.content == content {
            return;
        }
        text.content = content.clone();
        let layer = self.layer_id_at(layer_idx);
        self.queue(move |app| async move {
            app.edit(|st| {
                st.update_text_content(UpdateTextContentParams { layer, content })
            })
            .await
        });
        cx.notify();
    }

    /// Apply a style patch optimistically and queue it.
    pub fn update_text_style(
        &mut self,
        params: UpdateTextStyleParams,
        cx: &mut Context<Self>,
    ) {
        let idx = self
            .layer_index(params.layer)
            .expect("style edits target a layer in the stack");
        let style = &mut self
            .layer_info_mut(idx)
            .text
            .as_mut()
            .expect("style edits target a text layer")
            .style;
        if let Some(v) = params.font_id {
            style.font_id = v;
        }
        if let Some(v) = params.size_px.filter(|v| *v > 0.0) {
            style.size_px = v;
        }
        if let Some(v) = params.line_height.filter(|v| *v > 0.0) {
            style.line_height = v;
        }
        if let Some(v) = params.letter_spacing {
            style.letter_spacing = v;
        }
        if let Some(v) = params.max_width {
            style.max_width = v;
        }
        if let Some(v) = &params.align {
            style.align = v.clone();
        }
        if let Some(v) = params.weight {
            style.weight = v;
        }
        if let Some(v) = params.italic {
            style.italic = v;
        }
        if let Some(v) = params.color {
            style.color = v;
        }
        self.queue(move |app| async move {
            app.edit(|st| st.update_text_style(params)).await
        });
        cx.notify();
    }

    pub fn set_text_position(
        &mut self,
        layer_idx: usize,
        tx: f32,
        ty: f32,
        cx: &mut Context<Self>,
    ) {
        let layer = self.layer_id_at(layer_idx);
        let transform = &mut self
            .layer_info_mut(layer_idx)
            .text
            .as_mut()
            .expect("position edits target a text layer")
            .transform;
        (transform.tx, transform.ty) = (tx, ty);
        let params = SetTextTransformParams {
            layer,
            tx,
            ty,
            scale_x: transform.scale_x,
            scale_y: transform.scale_y,
            rotation: transform.rotation,
        };
        // Live while a text drag runs, persisted right away otherwise.
        self.queue_edit(move |st| st.set_text_transform(params));
        cx.notify();
    }

    /// Text tool click: edit the text layer under the pointer, or add a new
    /// one there and edit it (shade-web `createTextLayerAtScreenPoint`).
    pub fn text_tool_click(
        &mut self,
        view: &OverlayView,
        local: Point,
        cx: &mut Context<Self>,
    ) {
        self.put_tool(Tool::Select);
        if let Some(idx) = self.text_layer_at(view, local) {
            self.start_text_editing(self.layer_id_at(idx), cx);
            return;
        }
        let at = view.to_artboard(local);
        self.refresh_fonts(cx);
        let font_id = self
            .layer_tools
            .fonts
            .iter()
            .find(|f| f.is_default)
            .map_or(0, |f| f.font_id);
        self.queue_then(
            move |app| async move {
                app.edit(|st| {
                    let layer = st.add_text_layer(AddTextLayerParams {
                        content: "Text".into(),
                        font_id,
                        size_px: NEW_TEXT_SIZE_PX,
                    });
                    st.set_text_transform(SetTextTransformParams {
                        layer,
                        tx: at.x as f32,
                        ty: at.y as f32,
                        scale_x: 1.0,
                        scale_y: 1.0,
                        rotation: 0.0,
                    })?;
                    Ok(layer)
                })
                .await
            },
            |s, id, cx| s.start_text_editing(id, cx),
            cx,
        );
        cx.notify();
    }

    /// Re-list the document's fonts and load new ones into GPUI, so the text
    /// field's caret is laid out with the same font as the rendered layer.
    pub fn refresh_fonts(&mut self, cx: &mut Context<Self>) {
        let mut editor = self.core.app.editor();
        self.layer_tools.fonts = editor.list_fonts();
        let loaded = &mut self.layer_tools.gpui_fonts;
        let new: Vec<Cow<'static, [u8]>> = editor
            .doc
            .stack()
            .fonts()
            .values()
            .filter(|font| {
                !font.blob.is_empty() && loaded.insert(font.blob_hash.to_string())
            })
            .map(|font| Cow::Owned(font.blob.to_vec()))
            .collect();
        drop(editor);
        if new.is_empty() {
            return;
        }
        if let Err(error) = cx.text_system().add_fonts(new) {
            self.notify(
                NotificationType::Error,
                format!("Could not load font for editing: {error}"),
                cx,
            );
        }
    }

    /// Pick a font file, register it and use it on text layer `layer_idx`.
    pub fn add_font_file(&mut self, layer_idx: usize, cx: &mut Context<Self>) {
        let layer = self.layer_id_at(layer_idx);
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Add Font".into()),
        });
        cx.spawn(async move |this, cx| {
            let path = match paths.await.expect("path prompt was dropped") {
                Ok(Some(mut paths)) => paths.remove(0),
                Ok(None) => return,
                Err(error) => {
                    this.update(cx, |s, cx| {
                        s.set_status(format!("Add font failed: {error}"), cx)
                    })
                    .ok();
                    return;
                }
            };
            let bytes = match std::fs::read(&path) {
                Ok(bytes) => bytes,
                Err(error) => {
                    this.update(cx, |s, cx| {
                        s.set_status(format!("Add font failed: {error}"), cx)
                    })
                    .ok();
                    return;
                }
            };
            let family = font_family_from_file_name(
                &path
                    .file_name()
                    .expect("picked file has a name")
                    .to_string_lossy(),
            );
            this.update(cx, |s, cx| {
                s.queue_then(
                    move |app| async move {
                        app.edit(|st| {
                            let font_id = st.add_font(AddFontParams { family, bytes });
                            st.update_text_style(UpdateTextStyleParams {
                                layer,
                                font_id: Some(font_id),
                                ..UpdateTextStyleParams::default()
                            })
                        })
                        .await
                    },
                    |s, (), cx| s.refresh_fonts(cx),
                    cx,
                )
            })
            .ok();
        })
        .detach();
    }

    pub fn prune_fonts(&mut self, cx: &mut Context<Self>) {
        self.queue_then(
            |app| async move {
                let removed = app.editor().doc.remove_unused_fonts();
                if removed > 0 {
                    app.commit_editor_change().await?;
                }
                Ok(())
            },
            |s, (), cx| s.refresh_fonts(cx),
            cx,
        );
    }
}

pub fn freehand_point(at: Point) -> FreehandPoint {
    FreehandPoint {
        x: at.x,
        y: at.y,
        ..FreehandPoint::default()
    }
}

/// Best-effort family name from a font file name (shade-web
/// `deriveFamilyFromFilename`).
pub fn font_family_from_file_name(file_name: &str) -> String {
    let stem = file_name
        .rsplit_once('.')
        .filter(|(_, ext)| {
            ["ttf", "otf", "ttc", "woff", "woff2", "eot"]
                .contains(&ext.to_ascii_lowercase().as_str())
        })
        .map_or(file_name, |(stem, _)| stem);
    for style in [
        "Regular", "Bold", "Italic", "Light", "Medium", "Thin", "Black",
    ] {
        for sep in ['-', '_'] {
            if let Some(family) = stem.strip_suffix(&format!("{sep}{style}")) {
                return family.to_string();
            }
        }
    }
    stem.to_string()
}

/// BGRA image of an R8 mask as the red painting overlay.
pub fn mask_overlay_image(
    mask: &[u8],
    width: u32,
    height: u32,
    inverted: bool,
) -> Arc<RenderImage> {
    let [b, g, r] = MASK_OVERLAY_BGRA;
    let pixels = mask
        .iter()
        .flat_map(|&v| {
            let v = if inverted { 255 - v } else { v };
            [b, g, r, (f32::from(v) * MASK_OVERLAY_ALPHA).round() as u8]
        })
        .collect();
    bgra_image(pixels, width, height)
}

/// Opaque grayscale BGRA image of an R8 mask (layers panel thumbnail).
pub fn gray_image(mask: &[u8], width: u32, height: u32) -> Arc<RenderImage> {
    let pixels = mask.iter().flat_map(|&v| [v, v, v, 255]).collect();
    bgra_image(pixels, width, height)
}

pub fn bgra_image(pixels: Vec<u8>, width: u32, height: u32) -> Arc<RenderImage> {
    let buffer = RgbaImage::from_raw(width, height, pixels).expect("image size mismatch");
    Arc::new(RenderImage::new(smallvec::smallvec![Frame::new(buffer)]))
}
