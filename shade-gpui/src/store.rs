//! GPUI-side mirror of the application core. Holds what `AppEvent`s and
//! preview frames deliver (document, layer stack, libraries, the current
//! preview image) plus UI-only state (view, viewport camera), and turns user
//! intents into core calls. Nothing in here renders.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    Bounds, ClipboardItem, Context, ImageFormat, PathPromptOptions, Pixels, RenderImage,
    SharedString,
};
use image::{Frame, RgbaImage};
use shade_app::editor::{DeleteLayerParams, LayerInfoResponse, LayerStackInfo};
use shade_app::media_libraries::{LibraryImage, MediaLibrary};
use shade_app::preview::{ArtboardViewport, PreviewCropMessage};
use shade_app::{AppEvent, PreviewFrame, PreviewFrameKind, PreviewQuality, SUPERSEDED_IMAGE_LOAD_ERROR};
use shade_canvas::controls::{wheel_camera, zoom_camera_at_point, DEFAULT_WHEEL_ZOOM_SPEED};
use shade_canvas::transform::build_transform;
use shade_canvas::types::{Point, Rect, Size, ViewportCamera};
use shade_canvas::view::{
    preview_spec, reset_viewport_camera, viewport_zoom_limits, PreviewQuality as ViewQuality,
};
use smallvec::SmallVec;

use gpui_component::notification::NotificationType;

use crate::adjustments::AdjustmentField;
use crate::core::{Core, HostMessage};

/// The single artboard the editor shows for now.
pub const MAIN_ARTBOARD: &str = "main";
pub const TILE_SIZES: [f32; 4] = [140.0, 180.0, 220.0, 300.0];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Library,
    Editor,
}

pub enum Thumbnail {
    Loading,
    Ready(Arc<gpui::Image>),
    Failed,
}

/// The open document, as announced by `AppEvent::ImageOpened`.
pub struct Document {
    pub info: LayerInfoResponse,
    pub source_name: Option<String>,
}

/// A rendered frame covering `region` (source-image coordinates).
pub struct Preview {
    pub image: Arc<RenderImage>,
    pub region: Rect,
    pub generation: u64,
}

/// Editor viewport: element bounds in window pixels, device scale and camera.
#[derive(Clone, Copy, PartialEq)]
pub struct Viewport {
    pub origin: Point,
    pub screen: Size,
    pub scale_factor: f64,
    pub camera: ViewportCamera,
}

pub struct Store {
    pub core: Arc<Core>,
    pub view: View,
    pub libraries: Vec<MediaLibrary>,
    pub active_library: Option<String>,
    pub images: Vec<LibraryImage>,
    pub thumbnails: HashMap<String, Thumbnail>,
    pub tile_size_index: usize,
    pub document: Option<Document>,
    /// Layer stack shown and edited by the UI: the latest core snapshot with
    /// this UI's not-yet-applied edits on top.
    pub stack: Option<LayerStackInfo>,
    /// Newest core snapshot received while queued jobs were still running;
    /// adopted once the queue drains, so in-flight edits never flicker back.
    pub pending_stack: Option<LayerStackInfo>,
    pub jobs_in_flight: usize,
    /// Layer targeted by layer actions (delete); set by the layers panel.
    pub selected_layer: Option<usize>,
    pub viewport: Viewport,
    pub preview: Option<Preview>,
    /// Generation of the last preview request.
    pub preview_generation: u64,
    /// Frames older than this belong to a previous document.
    pub min_preview_generation: u64,
    /// Images replaced in the UI that still have to leave the sprite atlas;
    /// drained by the root view, which owns `&mut Window`.
    pub pending_drops: Vec<Arc<RenderImage>>,
    pub opening: bool,
    pub status: Option<SharedString>,
    /// Toasts waiting for the root view to show them (`toasts::flush`).
    pub pending_toasts: Vec<crate::toasts::Toast>,
    pub progress: crate::status::StatusProgress,
    pub presets: Vec<shade_app::presets::PresetInfo>,
    pub presets_request: u64,
    pub snapshots: Vec<shade_app::snapshots::SnapshotInfo>,
    pub snapshots_request: u64,
}

impl Store {
    pub fn new(core: Arc<Core>, cx: &mut Context<Self>) -> Self {
        let mut store = Self {
            core,
            view: View::Library,
            libraries: Vec::new(),
            active_library: None,
            images: Vec::new(),
            thumbnails: HashMap::new(),
            tile_size_index: 2,
            document: None,
            stack: None,
            pending_stack: None,
            jobs_in_flight: 0,
            selected_layer: None,
            viewport: Viewport {
                origin: Point { x: 0.0, y: 0.0 },
                screen: Size {
                    width: 0.0,
                    height: 0.0,
                },
                scale_factor: 1.0,
                camera: ViewportCamera {
                    center_x: 0.0,
                    center_y: 0.0,
                    zoom: 1.0,
                },
            },
            preview: None,
            preview_generation: 0,
            min_preview_generation: 0,
            pending_drops: Vec::new(),
            opening: false,
            status: None,
            pending_toasts: Vec::new(),
            progress: Default::default(),
            presets: Vec::new(),
            presets_request: 0,
            snapshots: Vec::new(),
            snapshots_request: 0,
        };
        store.load_libraries(cx);
        store.load_presets(cx);
        store
    }

    // ── Core → UI ────────────────────────────────────────────────────────

    /// Apply one message from the core (everything but pairing prompts,
    /// which need a window and are handled by the root view).
    pub fn handle(&mut self, message: HostMessage, cx: &mut Context<Self>) {
        match message {
            HostMessage::Event(event) => self.handle_event(event, cx),
            HostMessage::FramesReady => self.adopt_frames(),
            HostMessage::JobDone(result) => {
                self.jobs_in_flight = self
                    .jobs_in_flight
                    .checked_sub(1)
                    .expect("job finished that was never queued");
                if let Err(error) = result {
                    self.notify(gpui_component::notification::NotificationType::Error, error, cx);
                }
                if self.jobs_in_flight == 0 {
                    if let Some(stack) = self.pending_stack.take() {
                        self.stack = Some(stack);
                    }
                }
            }
            HostMessage::RemoteUi { request, reply } => {
                // The caller may have disconnected; then nobody waits.
                let _ = reply.send(self.handle_remote_ui(request, cx));
            }
            HostMessage::ConfirmPairing { .. } => {
                unreachable!("pairing prompts are handled by the root view")
            }
        }
        cx.notify();
    }

    pub fn handle_event(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        self.handle_panel_event(&event, cx);
        match event {
            AppEvent::ImageOpened { info, source_name } => {
                let fit = canvas_rect(&info);
                self.document = Some(Document { info, source_name });
                self.stack = None;
                self.pending_stack = None;
                self.selected_layer = None;
                self.set_preview(None);
                self.min_preview_generation = self.preview_generation + 1;
                self.viewport.camera = reset_viewport_camera(fit);
                self.opening = false;
                self.view = View::Editor;
            }
            AppEvent::LayerStackSnapshot { stack } => {
                if self.jobs_in_flight == 0 {
                    self.stack = Some(stack);
                } else {
                    self.pending_stack = Some(stack);
                }
                self.request_preview();
            }
            AppEvent::MediaLibrariesChanged | AppEvent::MediaLibraryUpserted { .. } => {
                self.load_libraries(cx)
            }
            AppEvent::LibraryScanComplete { library_id }
                if self.active_library.as_ref() == Some(&library_id) =>
            {
                self.load_images(cx)
            }
            _ => {}
        }
    }

    /// Take the newest frames from the bridge, dropping stale generations.
    pub fn adopt_frames(&mut self) {
        for frame in self.core.bridge.take_frames() {
            assert_eq!(frame.artboard_id, MAIN_ARTBOARD, "unknown artboard");
            let stale = frame.generation < self.min_preview_generation
                || self
                    .preview
                    .as_ref()
                    .is_some_and(|shown| shown.generation >= frame.generation);
            if !stale {
                self.set_preview(Some(preview_from_frame(frame)));
            }
        }
    }

    pub fn set_preview(&mut self, preview: Option<Preview>) {
        if let Some(old) = std::mem::replace(&mut self.preview, preview) {
            self.pending_drops.push(old.image);
        }
    }

    // ── Preview / viewport ───────────────────────────────────────────────

    /// Fit reference of the open document (source-image bounds).
    pub fn fit(&self) -> Option<Rect> {
        self.document.as_ref().map(|doc| canvas_rect(&doc.info))
    }

    /// Ask the core to render the visible region at device resolution.
    pub fn request_preview(&mut self) {
        let Some(fit) = self.fit() else {
            return;
        };
        let viewport = self.viewport;
        let Some(spec) = preview_spec(
            viewport.camera,
            viewport.screen,
            fit,
            viewport.scale_factor,
            ViewQuality::Final,
        ) else {
            return;
        };
        self.preview_generation += 1;
        let result = self.core.app.update_preview_viewports(
            self.preview_generation,
            PreviewQuality::Final,
            vec![ArtboardViewport {
                artboard_id: MAIN_ARTBOARD.into(),
                crop: PreviewCropMessage {
                    x: spec.crop.x,
                    y: spec.crop.y,
                    width: spec.crop.width,
                    height: spec.crop.height,
                },
                target_width: spec.target_width,
                target_height: spec.target_height,
                priority: 0,
                ignore_frame: false,
            }],
            PreviewFrameKind::Bgra8,
        );
        if let Err(error) = result {
            self.status = Some(format!("Preview failed: {error}").into());
        }
    }

    /// Record the editor canvas bounds (called during prepaint).
    pub fn set_viewport_bounds(
        &mut self,
        bounds: Bounds<Pixels>,
        scale_factor: f32,
        cx: &mut Context<Self>,
    ) {
        let origin = Point {
            x: f64::from(f32::from(bounds.origin.x)),
            y: f64::from(f32::from(bounds.origin.y)),
        };
        let screen = Size {
            width: f64::from(f32::from(bounds.size.width)),
            height: f64::from(f32::from(bounds.size.height)),
        };
        let scale_factor = f64::from(scale_factor);
        if self.viewport.origin == origin
            && self.viewport.screen == screen
            && self.viewport.scale_factor == scale_factor
        {
            return;
        }
        self.viewport.origin = origin;
        self.viewport.screen = screen;
        self.viewport.scale_factor = scale_factor;
        self.request_preview();
        cx.notify();
    }

    /// Where the current preview sits inside the viewport element.
    pub fn preview_rect(&self) -> Option<(&Preview, Rect)> {
        let preview = self.preview.as_ref()?;
        let transform = build_transform(self.viewport.camera, self.viewport.screen, self.fit()?);
        let top_left = transform.world_to_screen(Point {
            x: preview.region.x,
            y: preview.region.y,
        });
        Some((
            preview,
            Rect {
                x: top_left.x - self.viewport.origin.x,
                y: top_left.y - self.viewport.origin.y,
                width: preview.region.width * transform.scale,
                height: preview.region.height * transform.scale,
            },
        ))
    }

    /// Wheel: pan, or zoom about the pointer with cmd/ctrl held. `position`
    /// is in window pixels; `delta` follows the platform's natural direction.
    pub fn scroll(&mut self, position: Point, delta: Point, zoom_modifier: bool, cx: &mut Context<Self>) {
        let Some(fit) = self.fit() else {
            return;
        };
        let screen = self.viewport.screen;
        self.viewport.camera = wheel_camera(
            self.viewport.camera,
            screen,
            fit,
            self.local(position),
            -delta.x,
            -delta.y,
            zoom_modifier,
            DEFAULT_WHEEL_ZOOM_SPEED,
            viewport_zoom_limits(screen, fit),
        );
        self.request_preview();
        cx.notify();
    }

    /// Trackpad pinch: `delta` 0.1 zooms in by 10%.
    pub fn pinch(&mut self, position: Point, delta: f64, cx: &mut Context<Self>) {
        let Some(fit) = self.fit() else {
            return;
        };
        let screen = self.viewport.screen;
        let camera = self.viewport.camera;
        self.viewport.camera = zoom_camera_at_point(
            camera,
            screen,
            fit,
            self.local(position),
            camera.zoom * (1.0 + delta),
            viewport_zoom_limits(screen, fit),
        );
        self.request_preview();
        cx.notify();
    }

    pub fn local(&self, position: Point) -> Point {
        Point {
            x: position.x - self.viewport.origin.x,
            y: position.y - self.viewport.origin.y,
        }
    }

    // ── Document edits (serialized through the core job queue) ───────────

    pub fn queue<F, Fut>(&mut self, job: F)
    where
        F: FnOnce(Arc<shade_app::App>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<(), String>> + Send + 'static,
    {
        self.jobs_in_flight += 1;
        self.core.queue(job);
    }

    /// The first adjustment layer, which the inspector edits.
    pub fn adjustment_layer(&self) -> Option<(usize, &shade_app::editor::AdjustmentValues)> {
        self.stack
            .as_ref()?
            .layers
            .iter()
            .enumerate()
            .find_map(|(idx, layer)| Some((idx, layer.adjustments.as_ref()?)))
    }

    pub fn set_adjustment(&mut self, field: AdjustmentField, value: f32, cx: &mut Context<Self>) {
        let Some((layer_idx, _)) = self.adjustment_layer() else {
            return;
        };
        let values = self.stack.as_mut().expect("adjustment layer implies a stack").layers
            [layer_idx]
            .adjustments
            .as_mut()
            .expect("adjustment layer has values");
        if field.value(values) == value {
            return;
        }
        let params = field.apply(values, value, layer_idx);
        self.queue(move |app| async move { app.edit(|st| st.apply_edit(params)).await });
        cx.notify();
    }

    pub fn undo(&mut self) {
        if self.stack.as_ref().is_some_and(|s| s.can_undo) {
            self.queue(|app| async move { app.undo().await });
        }
    }

    pub fn redo(&mut self) {
        if self.stack.as_ref().is_some_and(|s| s.can_redo) {
            self.queue(|app| async move { app.redo().await });
        }
    }

    pub fn copy_edits(&mut self, cx: &mut Context<Self>) {
        if self.document.is_none() {
            return;
        }
        match self.core.app.current_preset_json() {
            Ok(json) => {
                cx.write_to_clipboard(ClipboardItem::new_string(json));
                self.notify(NotificationType::Success, "Edits copied", cx);
            }
            Err(error) => self.notify(NotificationType::Error, format!("Copy failed: {error}"), cx),
        }
    }

    pub fn paste_edits(&mut self, cx: &mut Context<Self>) {
        if self.document.is_none() {
            return;
        }
        let Some(json) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            self.notify(NotificationType::Info, "Nothing to paste", cx);
            return;
        };
        self.queue(move |app| async move { app.apply_preset_json(&json).await });
    }

    /// Delete the selected layer; the base image layer cannot be deleted.
    pub fn delete_layer(&mut self) {
        let Some(layer_idx) = self.selected_layer else {
            return;
        };
        let stack = self.stack.as_ref().expect("a selected layer implies a stack");
        if stack.layers[layer_idx].kind == "image" {
            return;
        }
        self.selected_layer = None;
        self.queue(move |app| async move {
            app.edit(|st| st.delete_layer(DeleteLayerParams { layer_idx })).await
        });
    }

    // ── Opening / export ─────────────────────────────────────────────────

    pub fn open_path(&mut self, path: String, cx: &mut Context<Self>) {
        self.opening = true;
        self.status = None;
        cx.notify();
        let opened = self
            .core
            .spawn(move |app| async move { app.open_image(&path).await });
        cx.spawn(async move |this, cx| {
            let result = opened.await;
            this.update(cx, |s, cx| {
                match result {
                    // `ImageOpened` already updated the store.
                    Ok(_) => {}
                    Err(error) if error == SUPERSEDED_IMAGE_LOAD_ERROR => {}
                    Err(error) => {
                        s.opening = false;
                        s.set_status(format!("Open failed: {error}"), cx);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Prompt for an image to open, or a folder to add as a media library.
    pub fn open(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn(async move |this, cx| {
            let path = match paths.await.expect("path prompt was dropped") {
                Ok(Some(mut paths)) => paths.remove(0),
                Ok(None) => return,
                Err(error) => {
                    this.update(cx, |s, cx| s.set_status(format!("Open failed: {error}"), cx))
                        .ok();
                    return;
                }
            };
            let path = path.to_string_lossy().into_owned();
            if !std::path::Path::new(&path).is_dir() {
                this.update(cx, |s, cx| s.open_path(path, cx)).ok();
                return;
            }
            let Ok(added) = this.read_with(cx, |s, _| {
                s.core
                    .spawn(move |app| async move { app.add_media_library(&path).await })
            }) else {
                return;
            };
            let added = added.await;
            this.update(cx, |s, cx| match added {
                Ok(library) => s.select_library(library.id, cx),
                Err(error) => s.set_status(format!("Add library failed: {error}"), cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn export(&mut self, cx: &mut Context<Self>) {
        let Some(document) = &self.document else {
            return;
        };
        let source = document
            .source_name
            .as_deref()
            .map(std::path::Path::new)
            .filter(|path| path.is_file());
        let directory = source
            .and_then(|path| path.parent())
            .map(|dir| dir.to_path_buf())
            .unwrap_or_else(|| self.core.app.paths.pictures_dir.clone());
        let stem = source
            .and_then(|path| path.file_stem())
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| "export".into());
        let target = cx.prompt_for_new_path(&directory, Some(&format!("{stem}-edited.jpg")));
        cx.spawn(async move |this, cx| {
            let path = match target.await.expect("save prompt was dropped") {
                Ok(Some(path)) => path.to_string_lossy().into_owned(),
                Ok(None) => return,
                Err(error) => {
                    this.update(cx, |s, cx| s.set_status(format!("Export failed: {error}"), cx))
                        .ok();
                    return;
                }
            };
            let Ok(exported) = this.read_with(cx, |s, _| {
                let path = path.clone();
                s.core
                    .spawn(move |app| async move { app.export_image(&path).await })
            }) else {
                return;
            };
            let exported = exported.await;
            this.update(cx, |s, cx| match exported {
                Ok(()) => s.notify(NotificationType::Success, format!("Saved {path}"), cx),
                Err(error) => s.set_status(format!("Export failed: {error}"), cx),
            })
            .ok();
        })
        .detach();
    }

    /// Report a failure as an error toast.
    pub fn set_status(&mut self, message: String, cx: &mut Context<Self>) {
        self.notify(NotificationType::Error, message, cx);
    }

    pub fn status_text(&self) -> SharedString {
        if let Some(status) = &self.status {
            return status.clone();
        }
        if self.opening {
            return "Opening…".into();
        }
        match &self.document {
            Some(doc) => format!(
                "{} · {} × {} · {}",
                doc.source_name
                    .as_deref()
                    .map(display_name)
                    .unwrap_or("Untitled"),
                doc.info.canvas_width,
                doc.info.canvas_height,
                doc.info.source_bit_depth,
            )
            .into(),
            None => "No image loaded".into(),
        }
    }

    // ── Library ──────────────────────────────────────────────────────────

    pub fn load_libraries(&mut self, cx: &mut Context<Self>) {
        let listed = self
            .core
            .spawn(|app| async move { app.list_media_libraries().await });
        cx.spawn(async move |this, cx| {
            let listed = listed.await;
            this.update(cx, |s, cx| match listed {
                Ok(libraries) => {
                    s.libraries = libraries;
                    let active_exists = s
                        .active_library
                        .as_ref()
                        .is_some_and(|id| s.libraries.iter().any(|l| &l.id == id));
                    if !active_exists {
                        if let Some(first) = s.libraries.first() {
                            s.select_library(first.id.clone(), cx);
                        }
                    }
                    cx.notify();
                }
                Err(error) => s.set_status(format!("Listing libraries failed: {error}"), cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn select_library(&mut self, library_id: String, cx: &mut Context<Self>) {
        self.active_library = Some(library_id);
        self.images.clear();
        self.load_images(cx);
        cx.notify();
    }

    pub fn load_images(&mut self, cx: &mut Context<Self>) {
        let library_id = self.active_library.clone().expect("no active library");
        let listed = self.core.spawn({
            let library_id = library_id.clone();
            move |app| async move { app.list_library_images(&library_id).await }
        });
        cx.spawn(async move |this, cx| {
            let listed = listed.await;
            this.update(cx, |s, cx| {
                // A newer selection superseded this listing.
                if s.active_library.as_ref() != Some(&library_id) {
                    return;
                }
                match listed {
                    Ok(listing) => s.images = listing.items,
                    Err(error) => s.set_status(format!("Listing images failed: {error}"), cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Start loading thumbnails for `paths` that have none yet.
    pub fn request_thumbnails(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        for path in paths {
            if self.thumbnails.contains_key(&path) {
                continue;
            }
            self.thumbnails.insert(path.clone(), Thumbnail::Loading);
            let loaded = self.core.spawn({
                let path = path.clone();
                move |app| async move { app.load_thumbnail_bytes(&path).await }
            });
            cx.spawn(async move |this, cx| {
                let thumbnail = match loaded.await {
                    Ok(bytes) => Thumbnail::Ready(Arc::new(gpui::Image::from_bytes(
                        ImageFormat::Jpeg,
                        bytes,
                    ))),
                    Err(_) => Thumbnail::Failed,
                };
                this.update(cx, |s, cx| {
                    s.thumbnails.insert(path, thumbnail);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    pub fn tile_size(&self) -> f32 {
        TILE_SIZES[self.tile_size_index]
    }

    pub fn zoom_library(&mut self, delta: isize, cx: &mut Context<Self>) {
        self.tile_size_index = self
            .tile_size_index
            .saturating_add_signed(delta)
            .min(TILE_SIZES.len() - 1);
        cx.notify();
    }

    pub fn show_library(&mut self, cx: &mut Context<Self>) {
        self.view = View::Library;
        cx.notify();
    }

    pub fn show_editor(&mut self, cx: &mut Context<Self>) {
        if self.document.is_some() {
            self.view = View::Editor;
            cx.notify();
        }
    }

    /// Index of the open document in the active library listing.
    pub fn open_image_index(&self) -> Option<usize> {
        let source = self.document.as_ref()?.source_name.as_ref()?;
        self.images.iter().position(|image| &image.path == source)
    }

    /// Open the previous (`-1`) or next (`1`) image of the active library.
    pub fn step_image(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(current) = self.open_image_index() else {
            return;
        };
        let next = current.saturating_add_signed(delta);
        if next != current && next < self.images.len() {
            self.open_path(self.images[next].path.clone(), cx);
        }
    }
}

pub fn canvas_rect(info: &LayerInfoResponse) -> Rect {
    Rect {
        x: 0.0,
        y: 0.0,
        width: f64::from(info.canvas_width),
        height: f64::from(info.canvas_height),
    }
}

pub fn display_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().expect("rsplit yields at least one item")
}

/// Wrap a BGRA8 frame as a gpui image without copying or swizzling.
pub fn preview_from_frame(frame: PreviewFrame) -> Preview {
    assert!(
        matches!(frame.kind, PreviewFrameKind::Bgra8),
        "gpui requests BGRA8 preview frames"
    );
    let buffer = RgbaImage::from_raw(frame.width, frame.height, frame.pixels)
        .expect("preview frame size does not match its pixels");
    Preview {
        image: Arc::new(RenderImage::new(SmallVec::from_elem(Frame::new(buffer), 1))),
        region: Rect {
            x: frame.crop_x,
            y: frame.crop_y,
            width: frame.crop_width,
            height: frame.crop_height,
        },
        generation: frame.generation,
    }
}
