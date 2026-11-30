//! GPUI-side mirror of the application core. Holds what `AppEvent`s and
//! preview frames deliver (document, layer stack, libraries, the current
//! preview image) plus UI-only state (view, viewport camera), and turns user
//! intents into core calls. Nothing in here renders.

use std::sync::Arc;

use futures::channel::oneshot;
use gpui::{
    App, Bounds, ClipboardItem, Context, Entity, PathPromptOptions, Pixels, RenderImage,
    SharedString,
};
use image::{Frame, RgbaImage};
use shade_app::editor::{LayerInfoResponse, LayerStackInfo};
use shade_app::media::MediaItem;
use shade_app::media_libraries::MediaLibrary;
use shade_app::{AppEvent, PreviewFrame};
use crate::canvas_math::types::{Point, Rect, Size, ViewportCamera};

use gpui_component::notification::NotificationType;

use crate::adjustments::AdjustmentField;
use crate::canvas::CanvasState;
use crate::core::{Core, HostMessage};
use crate::layer_tools::LayerTools;
use crate::media::{MediaState, Thumbnails};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Library,
    Editor,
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

/// Pointer-rate viewport change (hover, pan, zoom, artboard drag) that only
/// the canvas and its chrome draw. Emitted instead of `cx.notify()` so panels
/// that observe the store do not sync and re-render on every pointer move;
/// the app roots subscribe to it and redraw.
pub struct ViewportChanged;

impl gpui::EventEmitter<ViewportChanged> for Store {}

pub struct Store {
    pub core: Arc<Core>,
    pub view: View,
    pub libraries: Vec<MediaLibrary>,
    pub active_library: Option<String>,
    pub images: Vec<MediaItem>,
    pub thumbnails: Thumbnails,
    /// Index into `media::ZOOM_LEVELS`.
    pub tile_size_index: usize,
    /// UI state saved between launches (see `session.rs`).
    pub session: crate::session::Session,
    pub session_path: std::path::PathBuf,
    /// Canvas images still being reopened from the saved session; while
    /// any are, opens do not switch to the editor and nothing is saved.
    pub restoring: usize,
    /// Media view state (selection, collections, progress…), see `media.rs`.
    pub media: MediaState,
    pub document: Option<Document>,
    /// Layer stack shown and edited by the UI: the latest core snapshot with
    /// this UI's not-yet-applied edits on top.
    pub stack: Option<LayerStackInfo>,
    /// Newest core snapshot received while queued jobs were still running;
    /// adopted once the queue drains, so in-flight edits never flicker back.
    pub pending_stack: Option<LayerStackInfo>,
    pub jobs_in_flight: usize,
    /// `Some` while a drag gesture runs: its edits apply and render live but
    /// are persisted (as one undo step) by `end_live_edits`. `Some(true)`
    /// once the drag has applied an edit.
    pub live_edits: Option<bool>,
    /// Layer targeted by layer actions (delete); set by the layers panel.
    /// The selected layer; it stays selected while layers move around it.
    pub selected_layer: Option<shade_lib::LayerId>,
    /// Adjustment layer whose white balance the next viewport click picks
    /// (inspector eyedropper); see `Store::pick_white_balance`.
    pub white_balance_picker: Option<usize>,
    /// Luminance (0..=1) of the preview pixel under the pointer, set by the
    /// viewport; drawn as a guide on the tone curve.
    pub tone_sample: Option<f64>,
    pub viewport: Viewport,
    /// A view transition resizes the viewport every frame: keep showing the
    /// current preview (scaled) and render again once it ends.
    pub viewport_frozen: bool,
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
    /// Viewport world: artboards, tool, gestures (see `canvas.rs`).
    pub canvas: CanvasState,
    /// Layers panel, mask and text tool state (`layer_tools.rs`).
    pub layer_tools: LayerTools,
}

impl Store {
    pub fn new(core: Arc<Core>, cx: &mut Context<Self>) -> Self {
        let session_path = crate::session::session_path(&core.app.paths.config_dir);
        let session = crate::session::load(&session_path)
            .expect("failed to load the saved UI state");
        let mut store = Self {
            core,
            view: View::Library,
            libraries: Vec::new(),
            active_library: None,
            images: Vec::new(),
            thumbnails: Thumbnails::default(),
            tile_size_index: crate::media::DEFAULT_ZOOM_INDEX,
            session,
            session_path,
            restoring: 0,
            media: MediaState::default(),
            document: None,
            stack: None,
            pending_stack: None,
            jobs_in_flight: 0,
            live_edits: None,
            selected_layer: None,
            white_balance_picker: None,
            tone_sample: None,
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
            viewport_frozen: false,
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
            canvas: CanvasState::new(),
            layer_tools: LayerTools::default(),
        };
        store.start_media(cx);
        store.load_presets(cx);
        store.restore_canvas(cx);
        store
    }

    /// Write the current UI state if it changed. Skipped while the canvas is
    /// being restored, so a partly reopened canvas does not overwrite it.
    pub fn save_session(&mut self, cx: &mut Context<Self>) {
        if self.restoring > 0 {
            return;
        }
        let selected = self
            .selected_artboard()
            .map(|artboard| artboard.path.clone());
        let session = crate::session::Session {
            active_library: self.active_library.clone(),
            library_zoom: self.session.library_zoom.clone(),
            artboards: self
                .canvas
                .artboards
                .iter()
                .map(|artboard| {
                    let (width, height) = artboard.world_size();
                    crate::session::SessionArtboard {
                        path: artboard.path.clone(),
                        center: (
                            artboard.world.x + width / 2.,
                            artboard.world.y + height / 2.,
                        ),
                    }
                })
                .collect(),
            selected,
        };
        if session == self.session {
            return;
        }
        if let Err(error) = crate::session::save(&self.session_path, &session) {
            self.set_status(error.to_string(), cx);
        }
        self.session = session;
    }

    /// Reopen the saved canvas images where they were, the selected one last
    /// so it ends up selected; the view stays as it is.
    pub fn restore_canvas(&mut self, cx: &mut Context<Self>) {
        let mut artboards = self.session.artboards.clone();
        let selected = self.session.selected.clone();
        artboards.sort_by_key(|artboard| Some(&artboard.path) == selected.as_ref());
        if artboards.is_empty() {
            return;
        }
        self.restoring = artboards.len();
        let opens = artboards
            .into_iter()
            .map(|a| {
                (
                    a.path,
                    crate::canvas::OpenMode::Drop(Point {
                        x: a.center.0,
                        y: a.center.1,
                    }),
                )
            })
            .collect();
        self.open_media(opens, cx);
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
                    self.notify(
                        gpui_component::notification::NotificationType::Error,
                        error.to_string(),
                        cx,
                    );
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
        self.select_default_layer();
        self.sync_canvas();
        cx.notify();
    }

    pub fn handle_event(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        self.handle_panel_event(&event, cx);
        match event {
            AppEvent::ImageOpened { info, source_name } => {
                self.document = Some(Document { info, source_name });
                self.stack = None;
                self.pending_stack = None;
                self.selected_layer = None;
                self.white_balance_picker = None;
                self.reset_layer_tools_for_document();
                // The text style pickers need the document's fonts before any edit starts.
                self.refresh_fonts(cx);
                self.set_preview(None);
                self.min_preview_generation = self.preview_generation + 1;
                self.artboard_opened();
                self.pump_thumbnails(cx);
                self.opening = false;
                match self.restoring {
                    0 => self.view = View::Editor,
                    _ => self.restoring -= 1,
                }
                self.save_session(cx);
            }
            AppEvent::LayerStackSnapshot { stack } => {
                if self.jobs_in_flight == 0 {
                    self.stack = Some(stack);
                } else {
                    self.pending_stack = Some(stack);
                }
                // Mid-interaction (see `defer_final_preview`) stay interactive.
                let quality = match self.canvas.final_preview {
                    Some(_) => shade_lib::PreviewQuality::Interactive,
                    None => shade_lib::PreviewQuality::Final,
                };
                self.request_preview_with(quality, None);
            }
            event => self.handle_media_event(event, cx),
        }
    }

    pub fn set_preview(&mut self, preview: Option<Preview>) {
        if let Some(old) = std::mem::replace(&mut self.preview, preview) {
            self.pending_drops.push(old.image);
        }
    }

    // ── Preview / viewport ───────────────────────────────────────────────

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
        if !self.viewport_frozen {
            self.request_preview();
        }
        cx.notify();
    }

    pub fn set_viewport_frozen(&mut self, frozen: bool) {
        if self.viewport_frozen && !frozen {
            self.request_preview();
        }
        self.viewport_frozen = frozen;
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
        Fut: std::future::Future<Output = shade_app::Result<()>> + Send + 'static,
    {
        self.jobs_in_flight += 1;
        self.core.queue(job);
    }

    /// Queue a document mutation: persisted right away, or applied live
    /// while a drag gesture runs (see `live_edits`).
    pub fn queue_edit<T: Send + 'static>(
        &mut self,
        mutate: impl FnOnce(&mut shade_app::editor::EditorState) -> shade_app::Result<T>
            + Send
            + 'static,
    ) {
        match &mut self.live_edits {
            Some(applied) => {
                *applied = true;
                self.queue(move |app| async move { app.edit_live(mutate).map(|_| ()) });
            }
            None => {
                self.queue(move |app| async move { app.edit(mutate).await.map(|_| ()) })
            }
        }
    }

    /// A drag gesture starts: its edits apply live until `end_live_edits`.
    pub fn begin_live_edits(&mut self) {
        self.live_edits.get_or_insert(false);
    }

    /// The drag gesture ended: persist what it applied, after its last tick.
    pub fn end_live_edits(&mut self) {
        if self.live_edits.take().expect("no drag gesture to end") {
            self.queue(|app| async move { app.commit_editor_change().await.map(|_| ()) });
        }
    }

    /// The adjustment layer the inspector edits: the inspected layer when it
    /// is an adjustment layer (see `inspected_layer`).
    pub fn adjustment_layer(
        &self,
    ) -> Option<(usize, &shade_app::editor::AdjustmentValues)> {
        let idx = self.inspected_layer()?;
        Some((idx, self.stack.as_ref()?.layers[idx].adjustments.as_ref()?))
    }

    /// Current value of `field` on the inspected adjustment layer.
    pub fn field_value(&self, field: AdjustmentField) -> f32 {
        self.adjustment_layer()
            .map_or(field.default_value(), |(_, values)| field.value(values))
    }

    pub fn set_adjustment(
        &mut self,
        field: AdjustmentField,
        value: f32,
        cx: &mut Context<Self>,
    ) {
        let Some((layer_idx, _)) = self.adjustment_layer() else {
            return;
        };
        let layer = self.layer_id_at(layer_idx);
        let values = self
            .stack
            .as_mut()
            .expect("adjustment layer implies a stack")
            .layers[layer_idx]
            .adjustments
            .as_mut()
            .expect("adjustment layer has values");
        if field.value(values) == value {
            return;
        }
        let params = field.apply(values, value, layer);
        self.queue_edit(move |st| st.apply_edit(params));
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
            Err(error) => {
                self.notify(NotificationType::Error, format!("Copy failed: {error}"), cx)
            }
        }
    }

    /// Paste in the editor: clipboard media is uploaded to the active library
    /// and added to the canvas, anything else is applied as copied edits.
    pub fn paste_edits(&mut self, cx: &mut Context<Self>) {
        if self.paste_media(Some(crate::canvas::OpenMode::Append), cx) || self.document.is_none() {
            return;
        }
        let Some(json) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            self.notify(NotificationType::Info, "Nothing to paste", cx);
            return;
        };
        self.queue(move |app| async move { app.apply_preset_json(&json).await });
    }

    /// Delete the selected layer; the base image layer cannot be deleted.
    pub fn delete_layer(&mut self, cx: &mut Context<Self>) {
        let Some(layer_idx) = self.selected_index() else {
            return;
        };
        let stack = self
            .stack
            .as_ref()
            .expect("a selected layer implies a stack");
        if !stack.layers[layer_idx].base {
            self.delete_layer_at(layer_idx, cx);
        }
    }

    // ── Opening / export ─────────────────────────────────────────────────

    /// Prompt for an image to open, or a folder to add as a media library.
    pub fn open(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some("Open".into()),
        });
        cx.spawn(async move |this, cx| {
            let paths: Vec<String> = match paths.await.expect("path prompt was dropped") {
                Ok(Some(paths)) => paths
                    .into_iter()
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect(),
                Ok(None) => return,
                Err(error) => {
                    this.update(cx, |s, cx| {
                        s.set_status(format!("Open failed: {error}"), cx)
                    })
                    .ok();
                    return;
                }
            };
            let path = paths[0].clone();
            if !std::path::Path::new(&path).is_dir() {
                // Several images open as side-by-side artboards.
                this.update(cx, |s, cx| s.open_paths(paths, cx)).ok();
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
        let target =
            cx.prompt_for_new_path(&directory, Some(&format!("{stem}-edited.jpg")));
        cx.spawn(async move |this, cx| {
            let path = match target.await.expect("save prompt was dropped") {
                Ok(Some(path)) => path.to_string_lossy().into_owned(),
                Ok(None) => return,
                Err(error) => {
                    this.update(cx, |s, cx| {
                        s.set_status(format!("Export failed: {error}"), cx)
                    })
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
                Ok(()) => {
                    s.notify(NotificationType::Success, format!("Saved {path}"), cx)
                }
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
        if self.layer_tools.subject_pending {
            return "Picking subject…".into();
        }
        if self.canvas.tool == crate::canvas::Tool::Subject {
            return "Click the subject · Alt-click to remove".into();
        }
        if let Some(status) = &self.status {
            return status.clone();
        }
        if self.opening {
            return "Opening…".into();
        }
        // The name is in the toolbar's breadcrumbs.
        match &self.document {
            Some(doc) => format!(
                "{} × {} · {}",
                doc.info.canvas_width, doc.info.canvas_height, doc.info.source_bit_depth,
            )
            .into(),
            None => "No image loaded".into(),
        }
    }

    // ── Library ──────────────────────────────────────────────────────────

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
        self.images
            .iter()
            .position(|image| image.source_name() == source)
    }

    /// Rating of media locator `path`, with the id it is stored under. `None`
    /// when it is not part of the active library.
    pub fn image_rating(&self, path: &str) -> Option<(Option<u8>, &str)> {
        let source = shade_app::media::media_source_name(path);
        let item = self
            .images
            .iter()
            .find(|item| item.source_name() == source)?;
        Some((item.rating, item.metadata_fingerprint()?))
    }

    /// Store the rating of media locator `path`; `None` clears it.
    pub fn set_image_rating(
        &mut self,
        path: &str,
        rating: Option<u8>,
        cx: &mut Context<Self>,
    ) {
        let Some((_, id)) = self.image_rating(path) else {
            return;
        };
        let id = id.to_owned();
        self.media_job(
            false,
            move |app| async move { app.set_media_rating(id, rating).await },
            |_, (), _| {},
            cx,
        );
    }

    /// Open the previous (`-1`) or next (`1`) image of the active library.
    pub fn step_image(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(current) = self.open_image_index() else {
            return;
        };
        let next = current.saturating_add_signed(delta);
        if next != current && next < self.images.len() {
            self.open_item(next, cx);
        }
    }
}

/// Asks the user `message` with button labels `answers`; resolves to the
/// index of the chosen one. Each app shows it its own way.
pub type Ask<'a> = &'a mut dyn FnMut(&str, &[&str], &mut App) -> oneshot::Receiver<usize>;

/// Apply one core message: pairing requests are put to the user through `ask`
/// (the core waits for the answer), everything else goes to the store.
pub fn deliver(store: &Entity<Store>, message: HostMessage, ask: Ask, cx: &mut App) {
    let HostMessage::ConfirmPairing { message, reply } = message else {
        store.update(cx, |store, cx| store.handle(message, cx));
        return;
    };
    let answer = ask(&message, &["Pair", "Deny"], cx);
    cx.spawn(async move |_| {
        let pair = answer.await == Ok(0);
        // The core waits on this; it only goes away while quitting.
        let _ = reply.send(pair);
    })
    .detach();
}

pub fn display_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .next()
        .expect("rsplit yields at least one item")
}

/// Wrap a BGRA8 frame as a gpui image without copying or swizzling.
pub fn preview_from_frame(frame: PreviewFrame) -> Preview {
    let buffer = RgbaImage::from_raw(frame.width, frame.height, frame.pixels)
        .expect("preview frame size does not match its pixels");
    Preview {
        image: Arc::new(RenderImage::new(smallvec::smallvec![Frame::new(buffer)])),
        region: Rect {
            x: frame.crop_x,
            y: frame.crop_y,
            width: frame.crop_width,
            height: frame.crop_height,
        },
        generation: frame.generation,
    }
}
