//! Editor viewport state and logic (port of `Viewport.tsx` /
//! `use-open-image.ts`): artboards laid out in world space, the camera,
//! preview scheduling (interactive while moving, final when idle), pointer
//! routing to the overlays in `crate::overlays`, and the crop frame / image
//! transform document edits. Nothing in here renders.
//!
//! Coordinates: the camera lives in world space; every artboard sits at
//! `Artboard::world` and is shown at the same area (`Artboard::scale`, world
//! units per image pixel); frames, layer transforms and preview regions are
//! artboard-local (source-image pixels); pointers are viewport-local pixels.

use std::collections::HashMap;
use std::time::Duration;

use gpui::{Context, Modifiers, MouseButton, SharedString, Task};
use shade_app::editor::{
    FrameValues, ImageTransformValues, SetFrameParams, SetImageTransformParams,
};
use shade_app::media::media_source_name;
use shade_app::preview::{ArtboardViewport, PreviewCropMessage};
use shade_app::{PreviewFrame, PreviewPixelRect, PreviewQuality};
use shade_canvas::controls::{
    pan_camera_by_screen_delta, zoom_camera_at_point, ZoomLimits,
};
use shade_canvas::crop::{
    fit_frame_to_aspect_ratio, full_canvas_frame, normalize_frame_rect,
    resolve_crop_aspect_ratio, rotate_frame_quarter, CropAspectRatioPreset,
};
use shade_canvas::layer_transform::{
    mirror_about, rotate_about, straighten_angle, ImageTransform,
};
use shade_canvas::snap::SnapGuide;
use shade_canvas::transform::{build_transform, compute_fit_scale};
use shade_canvas::types::{Point, Rect, WorldTransform};
use shade_canvas::view::{
    artboard_zoom_limits, backdrop_spec, fit_in_local_units, next_artboard_world_x,
    preview_spec_in, rect_union, reset_viewport_camera, viewport_zoom_percent,
    zoom_viewport, PreviewQuality as ViewQuality, ViewportSpec,
};

use crate::overlays::{OverlayView, Pointer, OVERLAYS};
use crate::store::{preview_from_frame, Preview, Store, View, ViewportChanged};

/// Core artboard id of the high-resolution render of the visible region.
pub const PREVIEW_SLOT: &str = "preview";
/// Core artboard id of the low-resolution render of the whole output frame.
pub const BACKDROP_SLOT: &str = "backdrop";
/// Idle time after the last camera move before the final-quality render.
pub const FINAL_PREVIEW_DELAY: Duration = Duration::from_millis(120);
/// Screen pixels a press must travel before it counts as a drag.
pub const DRAG_THRESHOLD: f64 = 6.0;
/// Zoom factor of one zoom-in / zoom-out step.
pub const ZOOM_STEP: f64 = 1.25;

/// Active viewport tool; overlays check it to decide whether they react.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Select,
    Crop,
    Text,
    Brush,
    Gradient,
    Subject,
}

/// How an `ImageOpened` for a path places its artboard.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum OpenMode {
    /// Replace the selected artboard (or create the first one); fit the view.
    Replace,
    /// Add a new artboard right of the others; the view stays as it is.
    Append,
    /// Switch to an existing artboard, keeping the on-screen scale.
    Select,
    /// Dropped onto the viewport: a new artboard centered on this world
    /// point; the view stays as it is.
    Drop(Point),
    /// Replaces the selected artboard: centered where it was (`center`); the
    /// view stays as it is.
    Swap { center: Point },
}

pub struct Artboard {
    pub id: u64,
    pub title: SharedString,
    /// Media locator, reopened when the artboard is selected.
    pub path: String,
    pub world: Point,
    pub width: f64,
    pub height: f64,
    /// Committed output frame (artboard-local).
    pub frame: Rect,
    /// Low-resolution render of the frame; kept while another artboard is selected.
    pub backdrop: Option<Preview>,
}

impl Artboard {
    /// World units per artboard-local (image) unit; every artboard is shown
    /// at the same area, whatever its pixel size.
    pub fn scale(&self) -> f64 {
        self.shape().world_scale()
    }

    pub fn world_size(&self) -> (f64, f64) {
        (self.width * self.scale(), self.height * self.scale())
    }

    /// Artboard-local rect -> world rect.
    pub fn to_world(&self, rect: Rect) -> Rect {
        let scale = self.scale();
        Rect {
            x: self.world.x + rect.x * scale,
            y: self.world.y + rect.y * scale,
            width: rect.width * scale,
            height: rect.height * scale,
        }
    }

    pub fn world_rect(&self) -> Rect {
        self.to_world(full_canvas_frame(self.width, self.height))
    }

    pub fn shape(&self) -> shade_canvas::types::Artboard {
        shade_canvas::types::Artboard {
            world_x: self.world.x,
            world_y: self.world.y,
            width: self.width,
            height: self.height,
        }
    }
}

/// Largest straighten angle of the crop tool; just short of 45° so the angle
/// never wraps to the neighbouring quarter turn.
pub const STRAIGHTEN_MAX: f64 = 44.9 * std::f64::consts::PI / 180.0;

/// Pointer gesture owned by the viewport itself (overlay gestures are
/// tracked by the overlay's own state).
pub enum Gesture {
    Pan {
        last: Point,
        start: Point,
        moved: bool,
        /// Artboard under a left press; selected on release without a drag.
        tap: Option<u64>,
    },
    /// Dragging an artboard by its title chip.
    MoveArtboard {
        id: u64,
        last: Point,
        start: Point,
        moved: bool,
    },
    /// `OVERLAYS[index]` captured the press.
    Overlay(usize),
}

/// In-progress crop frame drag (see `overlays::frame`).
pub struct FrameDrag {
    /// The handle resizing the frame; `None` moves the whole frame.
    pub handle: Option<shade_canvas::crop::FrameResizeHandle>,
    pub start: Point,
    pub start_frame: Rect,
    pub frame: Rect,
}

#[derive(Clone, Copy)]
pub enum ImageDragKind {
    Move { start: Point },
    Resize(shade_canvas::layer_transform::CornerHandle),
    Rotate { center: Point, start_angle: f64 },
}

/// In-progress image layer transform drag (see `overlays::transform`).
pub struct ImageDrag {
    pub layer_idx: usize,
    pub kind: ImageDragKind,
    pub origin: ImageTransform,
    pub transform: ImageTransform,
}

pub struct CanvasState {
    pub tool: Tool,
    pub artboards: Vec<Artboard>,
    pub selected_artboard: Option<u64>,
    pub next_artboard_id: u64,
    /// Placement of pending opens, by media locator.
    pub open_modes: HashMap<String, OpenMode>,
    pub gesture: Option<Gesture>,
    /// Pointer position over the viewport (viewport-local), for hover chrome.
    pub hover: Option<Point>,
    pub crop_aspect: CropAspectRatioPreset,
    pub frame_drag: Option<FrameDrag>,
    pub image_drag: Option<ImageDrag>,
    pub snap_guides: Vec<SnapGuide>,
    /// Fit reference the camera zoom currently refers to.
    pub fit: Option<Rect>,
    /// The fit reference before the pending open(s): appends and drops keep
    /// its on-screen scale, so opening an image does not move the view.
    pub open_fit_before: Option<Rect>,
    /// Pending final-quality render; replacing it cancels the previous one.
    pub final_preview: Option<Task<()>>,
    /// Stack generation and spec of the last final backdrop request.
    pub backdrop_key: Option<(u64, ViewportSpec)>,
    /// A picture dragged over the viewport, shown where it would land.
    pub drop_preview: Option<DropPreview>,
    /// Pixel size of media locators read from their file headers; `None`
    /// while reading or when the header cannot be read here.
    pub media_sizes: HashMap<String, Option<(f64, f64)>>,
    /// Show the image without its adjustment layers (before / after). A view
    /// setting only: the document is unchanged.
    pub bypass: bool,
}

#[derive(Clone, PartialEq)]
pub struct DropPreview {
    pub path: String,
    /// World point the picture is centered on.
    pub at: Point,
}

impl CanvasState {
    pub fn new() -> Self {
        Self {
            tool: Tool::Select,
            artboards: Vec::new(),
            selected_artboard: None,
            next_artboard_id: 1,
            open_modes: HashMap::new(),
            gesture: None,
            hover: None,
            crop_aspect: CropAspectRatioPreset::Free,
            frame_drag: None,
            image_drag: None,
            snap_guides: Vec::new(),
            fit: None,
            open_fit_before: None,
            final_preview: None,
            backdrop_key: None,
            drop_preview: None,
            media_sizes: HashMap::new(),
            bypass: false,
        }
    }
}

impl Store {
    // ── Artboards ────────────────────────────────────────────────────────

    pub fn selected_artboard(&self) -> Option<&Artboard> {
        let id = self.canvas.selected_artboard?;
        Some(
            self.canvas
                .artboards
                .iter()
                .find(|artboard| artboard.id == id)
                .expect("selected artboard exists"),
        )
    }

    pub fn selected_artboard_mut(&mut self) -> Option<&mut Artboard> {
        let id = self.canvas.selected_artboard?;
        Some(
            self.canvas
                .artboards
                .iter_mut()
                .find(|artboard| artboard.id == id)
                .expect("selected artboard exists"),
        )
    }

    /// Open media locators `paths` (filesystem, `s3://`, `ccapi://` or
    /// `peer://`): the first replaces the selected artboard, the rest are
    /// appended (`toolbar-open.ts` / multi-select open).
    pub fn open_paths(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        let opens = paths
            .into_iter()
            .enumerate()
            .map(|(index, path)| {
                let mode = if index == 0 {
                    OpenMode::Replace
                } else {
                    OpenMode::Append
                };
                (path, mode)
            })
            .collect();
        self.open_media(opens, cx);
    }

    /// Open each `(locator, placement)` in turn; each finishes before the
    /// next starts, and a failure drops the rest.
    pub fn open_media(
        &mut self,
        mut opens: Vec<(String, OpenMode)>,
        cx: &mut Context<Self>,
    ) {
        // Appends and drops keep the current view; the release below forgets
        // the fit, so remember it for `artboard_opened`.
        self.canvas.open_fit_before = self.canvas.fit;
        // Switching artboards keeps the canvas, as does appending or dropping.
        let mode = opens[0].1;
        if mode != OpenMode::Select {
            // A lone artboard is just replaced and fitted; among others the
            // new one takes its place and the view stays.
            let shared = self.canvas.artboards.len() > 1;
            let swap = match (mode, self.selected_artboard()) {
                (OpenMode::Replace, Some(artboard)) if shared => {
                    let (width, height) = artboard.world_size();
                    Some(OpenMode::Swap {
                        center: Point {
                            x: artboard.world.x + width / 2.,
                            y: artboard.world.y + height / 2.,
                        },
                    })
                }
                _ => None,
            };
            self.release_selected_artboard(mode);
            if let Some(swap) = swap {
                opens[0].1 = swap;
            }
        }
        self.canvas.open_modes.extend(opens.iter().cloned());
        let mut paths: Vec<String> = opens.into_iter().map(|(path, _)| path).collect();
        self.opening = true;
        if self.restoring == 0 {
            self.view = View::Editor;
        }
        self.status = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            while !paths.is_empty() {
                let Ok(opened) = this.read_with(cx, |s, _| {
                    let path = paths[0].clone();
                    s.core
                        .spawn(move |app| async move { app.open_image(&path).await })
                }) else {
                    return;
                };
                let result = opened.await;
                let failed = this
                    .update(cx, |s, cx| {
                        let Err(error) = result else { return false };
                        for path in &paths {
                            s.canvas.open_modes.remove(path);
                        }
                        s.opening = false;
                        // A failed restore drops the rest; the canvas as it is now is saved.
                        s.restoring = 0;
                        if s.document.is_none() {
                            s.view = View::Library;
                        }
                        if error != shade_app::SUPERSEDED_IMAGE_LOAD_ERROR {
                            s.set_status(format!("Open failed: {error}"), cx);
                        }
                        true
                    })
                    .unwrap_or(true);
                if failed {
                    return;
                }
                paths.remove(0);
            }
        })
        .detach();
    }

    /// A picture (`key`) is dragged at window position `at`, or off the viewport.
    pub fn drag_media_over(
        &mut self,
        key: &str,
        at: Option<gpui::Point<gpui::Pixels>>,
        cx: &mut Context<Self>,
    ) {
        let preview = match (at, self.overlay_view()) {
            (Some(at), Some(view)) => {
                let path = self
                    .item_by_key(key)
                    .expect("dragged item is listed")
                    .path
                    .clone();
                self.read_media_size(&path, cx);
                let at = view.transform.screen_to_world(self.local(point(at)));
                Some(DropPreview { path, at })
            }
            _ => None,
        };
        if preview != self.canvas.drop_preview {
            self.canvas.drop_preview = preview;
            cx.notify();
        }
    }

    /// Read the pixel size of a local file from its header, once.
    pub fn read_media_size(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.canvas.media_sizes.contains_key(path) {
            return;
        }
        self.canvas.media_sizes.insert(path.to_owned(), None);
        if path.contains("://") {
            return;
        }
        let file = path.to_owned();
        let read = self.core.spawn(move |_| async move {
            tokio::task::spawn_blocking(move || image::image_dimensions(&file))
                .await
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())
        });
        let path = path.to_owned();
        cx.spawn(async move |this, cx| {
            // Formats the `image` crate cannot read (RAW, EXR) keep the estimate.
            let Ok((width, height)) = read.await else {
                return;
            };
            this.update(cx, |s, cx| {
                s.canvas
                    .media_sizes
                    .insert(path, Some((f64::from(width), f64::from(height))));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// World size the dragged `path` will have once opened. Every artboard is
    /// shown at the same world area (`ARTBOARD_AREA`), so only its aspect
    /// matters: from its header size, oriented like its thumbnail (EXIF
    /// rotation), else from the thumbnail itself (remote and RAW files).
    pub fn drop_preview_size(&self, path: &str) -> Option<(f64, f64)> {
        let thumbnail = self.thumbnail_of(path)?.size(0);
        let thumbnail_aspect = f64::from(thumbnail.width.0) / f64::from(thumbnail.height.0);
        let aspect = match self.canvas.media_sizes.get(path) {
            Some(Some((width, height))) if (width > height) == (thumbnail_aspect > 1.) => {
                width / height
            }
            Some(Some((width, height))) => height / width,
            _ => thumbnail_aspect,
        };
        let shape = shade_canvas::types::Artboard {
            world_x: 0.0,
            world_y: 0.0,
            width: aspect,
            height: 1.0,
        };
        Some((shape.world_width(), shape.world_height()))
    }

    /// Switch the editor to artboard `id` by reopening its source.
    pub fn select_artboard(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.canvas.selected_artboard == Some(id) {
            return;
        }
        let path = self
            .canvas
            .artboards
            .iter()
            .find(|artboard| artboard.id == id)
            .expect("selected an unknown artboard")
            .path
            .clone();
        self.open_media(vec![(path, OpenMode::Select)], cx);
    }

    pub fn close_artboard(&mut self, id: u64, cx: &mut Context<Self>) {
        let index = self
            .canvas
            .artboards
            .iter()
            .position(|artboard| artboard.id == id)
            .expect("closed an unknown artboard");
        let closed = self.canvas.artboards.remove(index);
        if let Some(backdrop) = closed.backdrop {
            self.pending_drops.push(backdrop.image);
        }
        if self.canvas.selected_artboard != Some(id) {
            self.save_session(cx);
            cx.notify();
            return;
        }
        // Deselect before anything looks the selection up: the artboard it
        // names is gone, and `selected_artboard()` expects it to exist.
        self.canvas.selected_artboard = None;
        self.canvas.frame_drag = None;
        self.canvas.image_drag = None;
        self.live_edits = None;
        self.canvas.gesture = None;
        self.save_session(cx);
        self.set_preview(None);
        // Frames still in flight belong to the closed artboard.
        self.min_preview_generation = self.preview_generation + 1;
        match self
            .canvas
            .artboards
            .get(index.min(self.canvas.artboards.len().saturating_sub(1)))
        {
            Some(next) => {
                let next = next.id;
                self.select_artboard(next, cx);
            }
            None => {
                self.clear_document();
                self.canvas.fit = None;
                self.view = View::Library;
            }
        }
        cx.notify();
    }

    /// Forget the open document; the inspector empties until the next one
    /// opens. The canvas view stays, so the artboards keep painting while the
    /// next document loads.
    pub fn clear_document(&mut self) {
        self.document = None;
        self.stack = None;
        self.pending_stack = None;
        self.selected_layer = None;
        self.reset_layer_tools_for_document();
    }

    /// A fresh open starts: a replacement drops the artboard it replaces, an
    /// append or drop leaves the canvas as it is (the selected artboard keeps
    /// its selection and view). Either way the previous document is cleared,
    /// so nothing edits it while the new one loads.
    pub fn release_selected_artboard(&mut self, mode: OpenMode) {
        if mode == OpenMode::Replace {
            let Some(id) = self.canvas.selected_artboard.take() else {
                return;
            };
            let index = self
                .canvas
                .artboards
                .iter()
                .position(|a| a.id == id)
                .expect("selected artboard exists");
            if let Some(backdrop) = self.canvas.artboards.remove(index).backdrop {
                self.pending_drops.push(backdrop.image);
            }
        }
        self.canvas.frame_drag = None;
        self.canvas.image_drag = None;
        self.live_edits = None;
        self.canvas.gesture = None;
        self.set_preview(None);
        // Frames still in flight belong to the previous document.
        self.min_preview_generation = self.preview_generation + 1;
        self.clear_document();
    }

    /// Place the document announced by `ImageOpened` on an artboard and frame it.
    pub fn artboard_opened(&mut self) {
        let doc = self
            .document
            .as_ref()
            .expect("artboard_opened without a document");
        let source_name = doc.source_name.clone().unwrap_or_default();
        let (width, height) = (
            f64::from(doc.info.canvas_width),
            f64::from(doc.info.canvas_height),
        );
        // Opens are placed by media locator; a peer picture reports its id.
        let path = self
            .canvas
            .open_modes
            .keys()
            .find(|locator| media_source_name(locator) == source_name)
            .cloned()
            .unwrap_or(source_name);
        let mode = self
            .canvas
            .open_modes
            .remove(&path)
            .unwrap_or(OpenMode::Replace);
        let title: SharedString = crate::store::display_name(&path).to_string().into();
        let previous_fit = self.canvas.open_fit_before;
        let existing = self.canvas.artboards.iter().position(|a| a.path == path);
        let index = match (existing, mode) {
            (Some(index), _) => index,
            (None, OpenMode::Replace) if self.canvas.selected_artboard.is_some() => self
                .canvas
                .artboards
                .iter()
                .position(|a| Some(a.id) == self.canvas.selected_artboard)
                .expect("selected artboard exists"),
            (None, _) => {
                let shapes: Vec<_> =
                    self.canvas.artboards.iter().map(Artboard::shape).collect();
                let id = self.canvas.next_artboard_id;
                self.canvas.next_artboard_id += 1;
                let artboard = Artboard {
                    id,
                    title: title.clone(),
                    path: path.clone(),
                    world: Point { x: 0.0, y: 0.0 },
                    width,
                    height,
                    frame: full_canvas_frame(width, height),
                    backdrop: None,
                };
                let (world_width, world_height) = artboard.world_size();
                let world = match mode {
                    OpenMode::Drop(at) | OpenMode::Swap { center: at, .. } => Point {
                        x: at.x - world_width / 2.,
                        y: at.y - world_height / 2.,
                    },
                    _ => Point {
                        x: next_artboard_world_x(&shapes),
                        y: 0.0,
                    },
                };
                self.canvas.artboards.push(Artboard { world, ..artboard });
                self.canvas.artboards.len() - 1
            }
        };
        let (old_world_width, old_world_height) =
            self.canvas.artboards[index].world_size();
        let artboard = &mut self.canvas.artboards[index];
        artboard.title = title;
        artboard.path = path;
        artboard.width = width;
        artboard.height = height;
        artboard.frame = full_canvas_frame(width, height);
        // A reopened file may report another media size; keep its center.
        let (world_width, world_height) = artboard.world_size();
        artboard.world.x -= (world_width - old_world_width) / 2.;
        artboard.world.y -= (world_height - old_world_height) / 2.;
        let fit = artboard.to_world(artboard.frame);
        let id = artboard.id;
        self.canvas.selected_artboard = Some(id);
        self.canvas.frame_drag = None;
        if self.canvas.image_drag.take().is_some() {
            // The cancelled drag never sees its pointer up.
            self.live_edits = None;
        }
        self.canvas.gesture = None;
        self.canvas.backdrop_key = None;
        self.canvas.fit = Some(fit);
        match (mode, previous_fit) {
            // Show new artboards without moving the view. Only a replacement
            // of the whole canvas fits the new image.
            (
                OpenMode::Append
                | OpenMode::Select
                | OpenMode::Drop(_)
                | OpenMode::Swap { .. },
                Some(previous),
            ) => self.refit(previous, fit),
            _ => self.viewport.camera = reset_viewport_camera(fit),
        }
        // Later opens of the same batch keep this artboard's view.
        self.canvas.open_fit_before = Some(fit);
    }

    /// Bring artboard and camera in line with the current document state
    /// (called after every core message): adopt the committed frame and keep
    /// the on-screen scale when the fit reference changed.
    pub fn sync_canvas(&mut self) {
        let Some(frame) = self.committed_frame() else {
            return;
        };
        let artboard = self
            .selected_artboard_mut()
            .expect("committed frame implies an artboard");
        artboard.frame = frame;
        let fit = artboard.to_world(frame);
        let previous = self
            .canvas
            .fit
            .replace(fit)
            .expect("an artboard always has a fit");
        if previous != fit {
            self.refit(previous, fit);
            self.request_preview();
        }
    }

    /// Keep the on-screen scale when the fit reference moves from `previous`
    /// to `fit` (both world rects): the view stays exactly where it was, so
    /// switching, appending or dropping an artboard never moves it. The zoom
    /// is not clamped here for that reason; user zoom gestures still are.
    pub fn refit(&mut self, previous: Rect, fit: Rect) {
        let screen = self.viewport.screen;
        if screen.width <= 0.0 || screen.height <= 0.0 {
            return;
        }
        let scale = compute_fit_scale(screen, previous) * self.viewport.camera.zoom;
        self.viewport.camera.zoom = scale / compute_fit_scale(screen, fit);
    }

    /// Committed output frame of the open document (artboard-local).
    pub fn committed_frame(&self) -> Option<Rect> {
        self.selected_artboard()?;
        let doc = self.document.as_ref()?;
        let frame = self.stack.as_ref().and_then(|stack| stack.frame.as_ref());
        Some(match frame {
            Some(frame) => Rect {
                x: f64::from(frame.x),
                y: f64::from(frame.y),
                width: f64::from(frame.width),
                height: f64::from(frame.height),
            },
            None => full_canvas_frame(
                f64::from(doc.info.canvas_width),
                f64::from(doc.info.canvas_height),
            ),
        })
    }

    /// Frame shown for the selected artboard: the drag draft, the committed
    /// one, or - while its document loads - the one it last had.
    pub fn draft_frame(&self) -> Option<Rect> {
        match &self.canvas.frame_drag {
            Some(drag) => Some(drag.frame),
            None => self
                .committed_frame()
                .or_else(|| self.selected_artboard().map(|artboard| artboard.frame)),
        }
    }

    /// Fit reference of the camera (world): the selected artboard's committed frame.
    pub fn fit(&self) -> Option<Rect> {
        self.canvas.fit
    }

    pub fn world_transform(&self) -> Option<WorldTransform> {
        Some(build_transform(
            self.viewport.camera,
            self.viewport.screen,
            self.fit()?,
        ))
    }

    /// View for the editing overlays: needs a selected artboard *and* the
    /// document open on it. The canvas itself (stage, chrome) does not.
    pub fn overlay_view(&self) -> Option<OverlayView> {
        self.document.as_ref()?;
        let artboard = self.selected_artboard()?;
        Some(OverlayView {
            transform: self.world_transform()?,
            screen: self.viewport.screen,
            origin: self.viewport.origin,
            artboard: artboard.world,
            artboard_scale: artboard.scale(),
        })
    }

    /// `fit` in artboard-local units: its scale is screen pixels per image pixel.
    pub fn local_fit(&self) -> Option<Rect> {
        let artboard = self.selected_artboard()?;
        Some(fit_in_local_units(self.fit()?, artboard.shape()))
    }

    /// Zoom limits of the selected artboard.
    pub fn zoom_limits(&self) -> Option<ZoomLimits> {
        let artboard = self.selected_artboard()?;
        Some(artboard_zoom_limits(
            self.viewport.screen,
            self.fit()?,
            artboard.shape(),
        ))
    }

    pub fn zoom_percent(&self) -> Option<f64> {
        viewport_zoom_percent(
            self.viewport.screen,
            self.local_fit()?,
            self.viewport.camera.zoom,
        )
    }

    // ── Preview scheduling ───────────────────────────────────────────────

    /// Show the image with or without its adjustment layers (before / after).
    pub fn toggle_bypass(&mut self, cx: &mut Context<Self>) {
        self.canvas.bypass = !self.canvas.bypass;
        // The backdrop is cached per stack generation, which a view toggle
        // leaves alone: render it again too.
        self.canvas.backdrop_key = None;
        self.request_preview();
        cx.notify();
    }

    /// Render the visible region at final quality.
    pub fn request_preview(&mut self) {
        self.request_preview_with(PreviewQuality::Final, None);
    }

    /// Render at interactive quality now and at final quality once the
    /// camera has been idle for [`FINAL_PREVIEW_DELAY`].
    pub fn request_interactive_preview(&mut self, cx: &mut Context<Self>) {
        self.request_preview_with(PreviewQuality::Interactive, None);
        self.defer_final_preview(cx);
    }

    /// An interaction (camera move, inspector drag) is running: renders until
    /// it has been idle for [`FINAL_PREVIEW_DELAY`] use interactive quality
    /// (see the `LayerStackSnapshot` handler), then one final render follows.
    pub fn defer_final_preview(&mut self, cx: &mut Context<Self>) {
        let timer = cx.background_executor().timer(FINAL_PREVIEW_DELAY);
        self.canvas.final_preview = Some(cx.spawn(async move |this, cx| {
            timer.await;
            this.update(cx, |s, _| {
                s.canvas.final_preview = None;
                s.request_preview();
            })
            .ok();
        }));
    }

    /// Re-render only `dirty` (artboard-local) at final quality, e.g. after a
    /// brush stamp. Renders everything when the shown preview is not of the
    /// current viewport.
    pub fn request_dirty_preview(&mut self, dirty: Rect) {
        self.request_preview_with(PreviewQuality::Final, Some(dirty));
    }

    pub fn request_preview_with(&mut self, quality: PreviewQuality, dirty: Option<Rect>) {
        let (Some(artboard), Some(fit), Some(frame), Some(generation)) = (
            self.selected_artboard().map(Artboard::shape),
            self.fit(),
            self.committed_frame(),
            self.stack.as_ref().map(|stack| stack.generation),
        ) else {
            return;
        };
        let scale = artboard.world_scale();
        let to_world = |rect: Rect| Rect {
            x: artboard.world_x + rect.x * scale,
            y: artboard.world_y + rect.y * scale,
            width: rect.width * scale,
            height: rect.height * scale,
        };
        let view_quality = match quality {
            PreviewQuality::Interactive => ViewQuality::Interactive,
            PreviewQuality::Final => ViewQuality::Final,
        };
        // The crop tool shows what lies outside the frame (dimmed), so render
        // everything; otherwise only the frame is ever visible.
        let bounds = if self.canvas.tool == Tool::Crop {
            self.crop_view_bounds(frame)
        } else {
            frame
        };
        let viewport = self.viewport;
        let shown = self.preview.as_ref();
        let bypass = self.canvas.bypass;
        let local = |spec: ViewportSpec, id: &str, priority: u32, dirty: Option<Rect>| {
            let crop = Rect {
                x: (spec.crop.x - artboard.world_x) / scale,
                y: (spec.crop.y - artboard.world_y) / scale,
                width: spec.crop.width / scale,
                height: spec.crop.height / scale,
            };
            let target = (spec.target_width, spec.target_height);
            ArtboardViewport {
                artboard_id: id.into(),
                crop: PreviewCropMessage {
                    x: crop.x,
                    y: crop.y,
                    width: crop.width,
                    height: crop.height,
                },
                target_width: spec.target_width,
                target_height: spec.target_height,
                priority,
                ignore_frame: false,
                bypass,
                dirty: dirty.and_then(|dirty| dirty_pixels(crop, target, dirty, shown?)),
            }
        };
        let mut viewports = Vec::new();
        if let Some(spec) = preview_spec_in(
            viewport.camera,
            viewport.screen,
            fit,
            to_world(bounds),
            viewport.scale_factor,
            view_quality,
        ) {
            viewports.push(local(spec, PREVIEW_SLOT, 0, dirty));
        }
        let backdrop = backdrop_spec(
            to_world(bounds),
            viewport.screen,
            shade_canvas::types::Size {
                width: artboard.width * scale,
                height: artboard.height * scale,
            },
            viewport.scale_factor,
            view_quality,
        );
        if let Some(spec) = backdrop {
            let key = (generation, spec);
            if dirty.is_none() && self.canvas.backdrop_key != Some(key) {
                viewports.push(local(spec, BACKDROP_SLOT, 1, None));
                if matches!(quality, PreviewQuality::Final) {
                    self.canvas.backdrop_key = Some(key);
                }
            }
        }
        if viewports.is_empty() {
            return;
        }
        self.preview_generation += 1;
        let result = self.core.app.update_preview_viewports(
            self.preview_generation,
            quality,
            viewports,
        );
        if let Err(error) = result {
            self.status = Some(format!("Preview failed: {error}").into());
        }
    }

    /// Take the newest frames from the bridge, dropping stale generations.
    pub fn adopt_frames(&mut self) {
        for frame in self.core.bridge.take_frames() {
            if frame.generation < self.min_preview_generation {
                continue;
            }
            match frame.artboard_id.as_str() {
                PREVIEW_SLOT => self.adopt_preview(frame),
                BACKDROP_SLOT => {
                    let artboard = self
                        .selected_artboard_mut()
                        .expect("backdrop frame without a selected artboard");
                    let stale = artboard
                        .backdrop
                        .as_ref()
                        .is_some_and(|shown| shown.generation >= frame.generation);
                    if !stale {
                        let old = artboard.backdrop.replace(preview_from_frame(frame));
                        self.pending_drops.extend(old.map(|old| old.image));
                    }
                }
                other => panic!("frame for unknown preview slot {other}"),
            }
        }
    }

    pub fn adopt_preview(&mut self, frame: PreviewFrame) {
        if self
            .preview
            .as_ref()
            .is_some_and(|shown| shown.generation >= frame.generation)
        {
            return;
        }
        let Some(dirty) = frame.dirty else {
            self.set_preview(Some(preview_from_frame(frame)));
            return;
        };
        let shown = self.preview.as_ref().filter(|shown| {
            shown.region.x == frame.crop_x
                && shown.region.y == frame.crop_y
                && shown.region.width == frame.crop_width
                && shown.region.height == frame.crop_height
                && shown.image.size(0).width.0 as u32 == frame.width
                && shown.image.size(0).height.0 as u32 == frame.height
        });
        // The shown frame is not the base this patch was rendered against
        // (the camera moved meanwhile): render the whole region again.
        let Some(shown) = shown else {
            self.request_preview();
            return;
        };
        let mut pixels = shown
            .image
            .as_bytes(0)
            .expect("preview images have one frame")
            .to_vec();
        let row = frame.width as usize * 4;
        let patch_row = dirty.width as usize * 4;
        for y in 0..dirty.height as usize {
            let dst = (dirty.y as usize + y) * row + dirty.x as usize * 4;
            pixels[dst..dst + patch_row]
                .copy_from_slice(&frame.pixels[y * patch_row..(y + 1) * patch_row]);
        }
        self.set_preview(Some(preview_from_frame(PreviewFrame {
            dirty: None,
            pixels,
            ..frame
        })));
    }

    // ── Camera ───────────────────────────────────────────────────────────

    /// Wheel / trackpad scroll: a precise (trackpad) scroll pans, a wheel
    /// notch or a cmd/ctrl scroll zooms about the pointer. `position` is in
    /// window pixels; `delta` follows the platform's natural direction.
    pub fn scroll(
        &mut self,
        position: Point,
        delta: Point,
        precise: bool,
        zoom_modifier: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(fit) = self.fit() else {
            return;
        };
        let screen = self.viewport.screen;
        let camera = self.viewport.camera;
        let next = if precise && !zoom_modifier {
            Some(pan_camera_by_screen_delta(
                camera, screen, fit, -delta.x, -delta.y,
            ))
        } else {
            // `zoomViewport` takes DOM deltas (positive = zoom out).
            let Some(local) = self.local_fit() else {
                return;
            };
            zoom_viewport(camera, screen, local, -delta.y, false, self.local(position))
        };
        if let Some(next) = next {
            self.set_camera(next, cx);
        }
    }

    /// Trackpad pinch: `delta` 0.1 zooms in by 10%.
    pub fn pinch(&mut self, position: Point, delta: f64, cx: &mut Context<Self>) {
        let Some(fit) = self.fit() else {
            return;
        };
        let Some(limits) = self.zoom_limits() else {
            return;
        };
        let camera = self.viewport.camera;
        let screen = self.viewport.screen;
        let next = zoom_camera_at_point(
            camera,
            screen,
            fit,
            self.local(position),
            camera.zoom * (1.0 + delta),
            limits,
        );
        self.set_camera(next, cx);
    }

    /// Zoom about the viewport center by `steps` [`ZOOM_STEP`]s.
    pub fn zoom_view(&mut self, steps: i32, cx: &mut Context<Self>) {
        let Some(fit) = self.fit() else {
            return;
        };
        let Some(limits) = self.zoom_limits() else {
            return;
        };
        let camera = self.viewport.camera;
        let screen = self.viewport.screen;
        let center = Point {
            x: screen.width * 0.5,
            y: screen.height * 0.5,
        };
        let next = zoom_camera_at_point(
            camera,
            screen,
            fit,
            center,
            camera.zoom * ZOOM_STEP.powi(steps),
            limits,
        );
        self.set_camera(next, cx);
    }

    /// Double tap: zoom in by `steps` from the fitted view, else back to fit.
    pub fn toggle_zoom(&mut self, steps: i32, cx: &mut Context<Self>) {
        let Some(fit) = self.fit() else {
            return;
        };
        if self.viewport.camera == reset_viewport_camera(fit) {
            self.zoom_view(steps, cx);
        } else {
            self.fit_view(cx);
        }
    }

    /// Fit the selected artboard's frame to the viewport.
    pub fn fit_view(&mut self, cx: &mut Context<Self>) {
        let Some(fit) = self.fit() else {
            return;
        };
        self.viewport.camera = reset_viewport_camera(fit);
        self.request_preview();
        cx.notify();
    }

    pub fn set_camera(
        &mut self,
        camera: shade_canvas::types::ViewportCamera,
        cx: &mut Context<Self>,
    ) {
        if camera == self.viewport.camera {
            return;
        }
        self.viewport.camera = camera;
        self.request_interactive_preview(cx);
        cx.emit(ViewportChanged);
    }

    /// Tool bar / layers panel tool switch. The gradient tool selects the
    /// selected layer's gradient mask, creating one if needed; any other
    /// switch deselects the mask.
    pub fn set_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.finish_text_editing(cx);
        if tool == Tool::Subject {
            if self.selected_layer.is_none() {
                self.notify(
                    gpui_component::notification::NotificationType::Warning,
                    "Select a layer to mask the subject onto.",
                    cx,
                );
                return;
            }
            if self.canvas.tool != Tool::Subject {
                // A new picking session starts from a fresh set of clicks.
                self.core.app.subject.reset_points();
                if let Some(old) = self.layer_tools.mask_overlay.take() {
                    self.pending_drops.push(old.image);
                }
            }
            self.layer_tools.mask_selected = false;
            self.put_tool(tool);
            cx.notify();
            return;
        }
        if tool == Tool::Gradient {
            let Some(idx) = self.selected_layer else {
                return;
            };
            self.ensure_gradient_mask(idx, cx);
            self.layer_tools.mask_selected = true;
        } else if self.canvas.tool != tool || tool == Tool::Brush {
            self.layer_tools.mask_selected = false;
        }
        self.put_tool(tool);
        cx.notify();
    }

    /// Switch the tool; the crop tool renders a larger region.
    pub fn put_tool(&mut self, tool: Tool) {
        let crop = Tool::Crop;
        let rerender =
            self.canvas.tool != tool && (tool == crop || self.canvas.tool == crop);
        self.canvas.tool = tool;
        if rerender {
            self.request_preview();
        }
    }

    // ── Pointer routing ──────────────────────────────────────────────────

    pub fn pointer_down(&mut self, pointer: Pointer, cx: &mut Context<Self>) {
        self.canvas.snap_guides.clear();
        // The canvas is shown but not edited while an image opens.
        if self.opening {
            return;
        }
        let Some(view) = self.overlay_view() else {
            return;
        };
        if pointer.button == MouseButton::Left {
            if self.overlay_pointer_down(pointer, cx) {
                return;
            }
            if pointer.click_count == 2 {
                self.fit_view(cx);
                return;
            }
        }
        let tap = (pointer.button == MouseButton::Left)
            .then(|| self.artboard_at(pointer.position, view.transform))
            .flatten();
        self.canvas.gesture = Some(Gesture::Pan {
            last: pointer.position,
            start: pointer.position,
            moved: false,
            tap,
        });
    }

    /// Offer a press to the overlays; returns whether one owns the gesture
    /// now (its moves and release then go to `pointer_move` / `pointer_up`).
    pub fn overlay_pointer_down(
        &mut self,
        pointer: Pointer,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(view) = self.overlay_view() else {
            return false;
        };
        let Some(index) = OVERLAYS
            .iter()
            .position(|overlay| overlay.pointer_down(self, &view, &pointer, cx))
        else {
            return false;
        };
        self.canvas.gesture = Some(Gesture::Overlay(index));
        cx.notify();
        true
    }

    pub fn begin_artboard_drag(&mut self, id: u64, position: Point) {
        let position = self.local(position);
        self.canvas.gesture = Some(Gesture::MoveArtboard {
            id,
            last: position,
            start: position,
            moved: false,
        });
    }

    pub fn pointer_move(&mut self, pointer: Pointer, cx: &mut Context<Self>) {
        self.canvas.hover = Some(pointer.position);
        // The tone curve guide follows a hovering pointer, not a dragging one.
        if self.canvas.gesture.is_none() {
            self.tone_sample = self
                .sample_preview(pointer.position)
                .map(|rgb| rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722);
        }
        let Some(view) = self.overlay_view() else {
            // Artboard chrome still follows the pointer while no document is
            // open (or while the next one loads).
            cx.emit(ViewportChanged);
            return;
        };
        match self.canvas.gesture.as_mut() {
            None => {}
            Some(Gesture::Overlay(index)) => {
                // Overlays edit the document (drafts the panels show).
                let index = *index;
                OVERLAYS[index].pointer_move(self, &view, &pointer, cx);
                cx.notify();
                return;
            }
            Some(Gesture::Pan {
                last,
                start,
                moved,
                tap,
            }) => {
                let travelled = distance(pointer.position, *start) >= DRAG_THRESHOLD;
                if tap.is_some() && !*moved && !travelled {
                    return;
                }
                *moved = true;
                let delta = Point {
                    x: last.x - pointer.position.x,
                    y: last.y - pointer.position.y,
                };
                *last = pointer.position;
                let next = pan_camera_by_screen_delta(
                    self.viewport.camera,
                    self.viewport.screen,
                    self.fit().expect("overlay view implies a fit"),
                    delta.x,
                    delta.y,
                );
                self.set_camera(next, cx);
            }
            Some(Gesture::MoveArtboard {
                id,
                last,
                start,
                moved,
            }) => {
                if !*moved && distance(pointer.position, *start) < DRAG_THRESHOLD {
                    return;
                }
                *moved = true;
                let delta = Point {
                    x: (pointer.position.x - last.x) / view.transform.scale,
                    y: (pointer.position.y - last.y) / view.transform.scale,
                };
                *last = pointer.position;
                let id = *id;
                let artboard = self
                    .canvas
                    .artboards
                    .iter_mut()
                    .find(|artboard| artboard.id == id)
                    .expect("dragged artboard exists");
                artboard.world.x += delta.x;
                artboard.world.y += delta.y;
                // The camera stays put: the artboard moves under the pointer. Its fit
                // reference moves with it (only its size affects the view scale).
                if self.canvas.selected_artboard == Some(id) {
                    let fit = self
                        .canvas
                        .fit
                        .as_mut()
                        .expect("selected artboard has a fit");
                    fit.x += delta.x;
                    fit.y += delta.y;
                }
            }
        }
        cx.emit(ViewportChanged);
    }

    pub fn pointer_up(&mut self, pointer: Pointer, cx: &mut Context<Self>) {
        let Some(gesture) = self.canvas.gesture.take() else {
            return;
        };
        self.canvas.snap_guides.clear();
        match gesture {
            Gesture::Overlay(index) => {
                let view = self.overlay_view().expect("overlay gesture implies a view");
                OVERLAYS[index].pointer_up(self, &view, &pointer, cx);
            }
            Gesture::Pan { moved, tap, .. } => {
                if let (false, Some(id)) = (moved, tap) {
                    self.select_artboard(id, cx);
                }
            }
            Gesture::MoveArtboard { id, moved, .. } => {
                if !moved {
                    self.select_artboard(id, cx);
                } else {
                    if self.canvas.selected_artboard == Some(id) {
                        // Another part of it is on screen now.
                        self.request_preview();
                    }
                    self.save_session(cx);
                }
            }
        }
        cx.notify();
    }

    pub fn pointer_left(&mut self, cx: &mut Context<Self>) {
        self.tone_sample = None;
        if self.canvas.hover.take().is_some() {
            cx.emit(ViewportChanged);
        }
    }

    /// Topmost artboard under a viewport-local point.
    pub fn artboard_at(&self, position: Point, transform: WorldTransform) -> Option<u64> {
        let world = transform.screen_to_world(position);
        self.canvas
            .artboards
            .iter()
            .rev()
            .find(|artboard| contains(artboard.world_rect(), world))
            .map(|artboard| artboard.id)
    }

    // ── Crop frame ───────────────────────────────────────────────────────

    /// Commit a new output frame (artboard-local); optimistic like
    /// `set_adjustment`.
    pub fn set_frame(&mut self, frame: Rect, cx: &mut Context<Self>) {
        let frame = normalize_frame_rect(frame);
        if self.committed_frame() == Some(frame) {
            return;
        }
        let stack = self
            .stack
            .as_mut()
            .expect("a frame edit needs a layer stack");
        stack.frame = Some(FrameValues {
            x: frame.x as f32,
            y: frame.y as f32,
            width: frame.width as f32,
            height: frame.height as f32,
        });
        let params = SetFrameParams {
            x: frame.x as f32,
            y: frame.y as f32,
            width: frame.width as f32,
            height: frame.height as f32,
        };
        self.queue_edit(move |st| st.set_frame(params));
        self.sync_canvas();
        cx.notify();
    }

    /// Pick an aspect preset and fit the current frame to it (`crop-aspect.ts`).
    pub fn set_crop_aspect(
        &mut self,
        preset: CropAspectRatioPreset,
        cx: &mut Context<Self>,
    ) {
        self.canvas.crop_aspect = preset;
        if let (Some(ratio), Some(frame)) =
            (self.crop_aspect_ratio(), self.committed_frame())
        {
            self.set_frame(fit_frame_to_aspect_ratio(frame, ratio), cx);
        }
        cx.notify();
    }

    pub fn crop_aspect_ratio(&self) -> Option<f64> {
        let artboard = self.selected_artboard()?;
        resolve_crop_aspect_ratio(
            self.canvas.crop_aspect,
            artboard.width,
            artboard.height,
        )
    }

    /// Artboard region the crop tool shows (dimmed outside `frame`): the
    /// frame, the source and the whole (possibly turned) edited image layer.
    pub fn crop_view_bounds(&self, frame: Rect) -> Rect {
        let artboard = self
            .selected_artboard()
            .expect("crop view without an artboard");
        let (width, height) = (artboard.width, artboard.height);
        let bounds = rect_union(frame, full_canvas_frame(width, height));
        match self.transform_target() {
            Some((_, t)) => rect_union(bounds, t.bounds(width, height)),
            None => bounds,
        }
    }

    /// `t` turned by `angle` radians about the committed frame's center.
    pub fn turn_about_frame(&self, t: ImageTransform, angle: f64) -> ImageTransform {
        let artboard = self
            .selected_artboard()
            .expect("turning without an artboard");
        let frame = self.committed_frame().expect("turning without a frame");
        rotate_about(
            t,
            artboard.width,
            artboard.height,
            rect_center(frame),
            angle,
        )
    }

    /// Turn the image and the frame a quarter turn (crop tool orientation).
    pub fn rotate_crop_quarter(&mut self, clockwise: bool, cx: &mut Context<Self>) {
        let Some((idx, t)) = self.transform_target() else {
            return;
        };
        let frame = self
            .committed_frame()
            .expect("a transform target implies a frame");
        let angle = if clockwise {
            std::f64::consts::FRAC_PI_2
        } else {
            -std::f64::consts::FRAC_PI_2
        };
        let turned = self.turn_about_frame(t, angle);
        self.canvas.crop_aspect = self.canvas.crop_aspect.rotated();
        // One undo step for both edits.
        self.begin_live_edits();
        self.set_image_transform(idx, turned, cx);
        self.set_frame(rotate_frame_quarter(frame), cx);
        self.end_live_edits();
    }

    /// Mirror the image across the frame's vertical (`horizontal`) or
    /// horizontal center line.
    pub fn flip_crop(&mut self, horizontal: bool, cx: &mut Context<Self>) {
        let Some((idx, t)) = self.transform_target() else {
            return;
        };
        let artboard = self
            .selected_artboard()
            .expect("a transform target implies an artboard");
        let frame = self
            .committed_frame()
            .expect("a transform target implies a frame");
        let flipped = mirror_about(
            t,
            artboard.width,
            artboard.height,
            rect_center(frame),
            horizontal,
        );
        self.set_image_transform(idx, flipped, cx);
    }

    /// Straighten angle (radians) of the image the crop tool edits.
    pub fn crop_straighten(&self) -> Option<f64> {
        Some(straighten_angle(self.transform_target()?.1.rotation))
    }

    /// Set the straighten angle (radians), turning about the frame center.
    pub fn set_crop_straighten(&mut self, angle: f64, cx: &mut Context<Self>) {
        let (idx, t) = self
            .transform_target()
            .expect("straightening without an image layer");
        let angle = angle.clamp(-STRAIGHTEN_MAX, STRAIGHTEN_MAX);
        let turned = self.turn_about_frame(t, angle - straighten_angle(t.rotation));
        self.defer_final_preview(cx);
        self.set_image_transform(idx, turned, cx);
    }

    pub fn reset_frame(&mut self, cx: &mut Context<Self>) {
        if let Some(artboard) = self.selected_artboard() {
            let frame = full_canvas_frame(artboard.width, artboard.height);
            self.set_frame(frame, cx);
        }
    }

    // ── Image transform ──────────────────────────────────────────────────

    /// Pixel size of image layer `idx`'s source: what its transform places on
    /// the artboard. Added image layers differ from the artboard; the base
    /// image (and a layer whose size is not known yet) is the artboard's size.
    pub fn image_layer_size(&self, idx: usize) -> Option<(f64, f64)> {
        let artboard = self.selected_artboard()?;
        let size = self
            .stack
            .as_ref()
            .and_then(|stack| stack.layers.get(idx)?.transform.as_ref())
            .filter(|t| t.source_width > 0 && t.source_height > 0)
            .map(|t| (f64::from(t.source_width), f64::from(t.source_height)));
        Some(size.unwrap_or((artboard.width, artboard.height)))
    }

    /// Image layer the transform tool edits: the selected layer when it is an
    /// image layer, else the base image layer.
    pub fn transform_target(&self) -> Option<(usize, ImageTransform)> {
        let layers = &self.stack.as_ref()?.layers;
        let idx = self
            .selected_layer
            .filter(|&idx| layers.get(idx).is_some_and(|layer| layer.kind == "image"))
            .or_else(|| layers.iter().position(|layer| layer.base))?;
        let transform = match &layers[idx].transform {
            Some(t) => ImageTransform {
                tx: f64::from(t.tx),
                ty: f64::from(t.ty),
                scale_x: f64::from(t.scale_x),
                scale_y: f64::from(t.scale_y),
                rotation: f64::from(t.rotation),
            },
            None => ImageTransform::IDENTITY,
        };
        Some((idx, transform))
    }

    /// Set an image layer transform; optimistic like `set_adjustment`.
    pub fn set_image_transform(
        &mut self,
        layer_idx: usize,
        transform: ImageTransform,
        cx: &mut Context<Self>,
    ) {
        let stack = self
            .stack
            .as_mut()
            .expect("a transform edit needs a layer stack");
        let entry = &mut stack.layers[layer_idx].transform;
        let (source_width, source_height) = entry
            .as_ref()
            .map_or((0, 0), |t| (t.source_width, t.source_height));
        *entry = Some(ImageTransformValues {
            tx: transform.tx as f32,
            ty: transform.ty as f32,
            scale_x: transform.scale_x as f32,
            scale_y: transform.scale_y as f32,
            rotation: transform.rotation as f32,
            source_width,
            source_height,
        });
        let params = image_transform_params(layer_idx, transform);
        self.queue_edit(move |st| st.set_image_transform(params));
        cx.notify();
    }
}

/// Output pixels of a `crop` (artboard-local) render at `target` size
/// covering `dirty` (artboard-local), when `shown` is a frame of exactly that
/// viewport (else the whole frame must render).
pub fn dirty_pixels(
    crop: Rect,
    target: (u32, u32),
    dirty: Rect,
    shown: &Preview,
) -> Option<PreviewPixelRect> {
    let size = shown.image.size(0);
    if shown.region != crop || (size.width.0 as u32, size.height.0 as u32) != target {
        return None;
    }
    let (tw, th) = (f64::from(target.0), f64::from(target.1));
    let (sx, sy) = (tw / crop.width, th / crop.height);
    let x0 = ((dirty.x - crop.x) * sx).floor().max(0.0);
    let y0 = ((dirty.y - crop.y) * sy).floor().max(0.0);
    let x1 = ((dirty.x + dirty.width - crop.x) * sx).ceil().min(tw);
    let y1 = ((dirty.y + dirty.height - crop.y) * sy).ceil().min(th);
    (x1 > x0 && y1 > y0).then(|| PreviewPixelRect {
        x: x0 as u32,
        y: y0 as u32,
        width: (x1 - x0) as u32,
        height: (y1 - y0) as u32,
    })
}

pub fn image_transform_params(
    layer_idx: usize,
    t: ImageTransform,
) -> SetImageTransformParams {
    SetImageTransformParams {
        layer_idx,
        tx: t.tx as f32,
        ty: t.ty as f32,
        scale_x: t.scale_x as f32,
        scale_y: t.scale_y as f32,
        rotation: t.rotation as f32,
    }
}

pub fn rect_center(rect: Rect) -> Point {
    Point {
        x: rect.x + rect.width * 0.5,
        y: rect.y + rect.height * 0.5,
    }
}

pub fn distance(a: Point, b: Point) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

pub fn contains(rect: Rect, point: Point) -> bool {
    point.x >= rect.x
        && point.x <= rect.x + rect.width
        && point.y >= rect.y
        && point.y <= rect.y + rect.height
}

/// Pointer fields shared by mouse events, in viewport-local pixels.
pub fn pointer(
    store: &Store,
    position: gpui::Point<gpui::Pixels>,
    button: MouseButton,
    modifiers: Modifiers,
    click_count: usize,
) -> Pointer {
    Pointer {
        position: store.local(point(position)),
        button,
        modifiers,
        click_count,
        touch: false,
    }
}

/// A gpui window position as a canvas point.
pub fn point(position: gpui::Point<gpui::Pixels>) -> Point {
    Point {
        x: f64::from(f32::from(position.x)),
        y: f64::from(f32::from(position.y)),
    }
}
