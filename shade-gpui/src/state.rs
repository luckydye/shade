//! Application state and business logic. Views read this entity and call its
//! methods; nothing in here renders.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{AppContext as _, Context, PathPromptOptions, RenderImage, SharedString, Task};
use shade_lib::{AdjustmentOp, ColorParams, Renderer};

use crate::photo::{self, Photo};
use crate::render_worker::{RenderInput, RenderWorker};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Library,
    Editor,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditField {
    Exposure,
    Contrast,
    Saturation,
    Vibrancy,
    Temperature,
}

impl EditField {
    pub const ALL: [EditField; 5] = [
        EditField::Exposure,
        EditField::Contrast,
        EditField::Saturation,
        EditField::Vibrancy,
        EditField::Temperature,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EditField::Exposure => "Exposure",
            EditField::Contrast => "Contrast",
            EditField::Saturation => "Saturation",
            EditField::Vibrancy => "Vibrancy",
            EditField::Temperature => "Temperature",
        }
    }

    pub fn range(self) -> (f32, f32) {
        match self {
            EditField::Exposure => (-3.0, 3.0),
            _ => (-1.0, 1.0),
        }
    }

    pub fn format(self, value: f32) -> SharedString {
        match self {
            EditField::Exposure => format!("{value:+.2} ev").into(),
            _ => format!("{value:+.2}").into(),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Edits {
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub vibrancy: f32,
    pub temperature: f32,
}

impl Edits {
    pub fn get(&self, field: EditField) -> f32 {
        match field {
            EditField::Exposure => self.exposure,
            EditField::Contrast => self.contrast,
            EditField::Saturation => self.saturation,
            EditField::Vibrancy => self.vibrancy,
            EditField::Temperature => self.temperature,
        }
    }

    pub fn set(&mut self, field: EditField, value: f32) {
        let (min, max) = field.range();
        let value = value.clamp(min, max);
        match field {
            EditField::Exposure => self.exposure = value,
            EditField::Contrast => self.contrast = value,
            EditField::Saturation => self.saturation = value,
            EditField::Vibrancy => self.vibrancy = value,
            EditField::Temperature => self.temperature = value,
        }
    }

    pub fn to_ops(self) -> Vec<AdjustmentOp> {
        let mut ops = Vec::new();
        if self.exposure != 0.0 || self.contrast != 0.0 {
            ops.push(AdjustmentOp::Tone {
                exposure: self.exposure,
                contrast: self.contrast,
                blacks: 0.0,
                whites: 0.0,
                highlights: 0.0,
                shadows: 0.0,
                gamma: 1.0,
            });
        }
        if self.saturation != 0.0 || self.vibrancy != 0.0 || self.temperature != 0.0 {
            ops.push(AdjustmentOp::Color(ColorParams {
                saturation: self.saturation,
                vibrancy: self.vibrancy,
                temperature: self.temperature,
                tint: 0.0,
            }));
        }
        ops
    }
}

pub const TILE_SIZES: [f32; 4] = [140.0, 180.0, 220.0, 300.0];

pub struct AppState {
    pub worker: RenderWorker,
    pub photos: Vec<Photo>,
    pub selected: Option<usize>,
    pub view: View,
    pub edits: Edits,
    pub tile_size_index: usize,
    pub rendered: Option<Arc<RenderImage>>,
    /// Photo index the render worker currently holds resources for.
    pub render_source: Option<usize>,
    /// Images evicted from `rendered`/`photos` that still have to leave the
    /// sprite atlas. Drained by the root view, which owns `&mut Window`.
    pub pending_drops: Vec<Arc<RenderImage>>,
    pub loading: bool,
    pub status: Option<SharedString>,
    /// Dropping the task stops awaiting a superseded render.
    pub render_task: Option<Task<()>>,
}

impl AppState {
    pub fn new(worker: RenderWorker) -> Self {
        Self {
            worker,
            photos: Vec::new(),
            selected: None,
            view: View::Library,
            edits: Edits::default(),
            tile_size_index: 2,
            rendered: None,
            render_source: None,
            pending_drops: Vec::new(),
            loading: false,
            status: None,
            render_task: None,
        }
    }

    pub fn selected_photo(&self) -> Option<&Photo> {
        self.selected.map(|i| &self.photos[i])
    }

    pub fn tile_size(&self) -> f32 {
        TILE_SIZES[self.tile_size_index]
    }

    pub fn can_export(&self) -> bool {
        self.selected.is_some()
    }

    pub fn status_text(&self) -> SharedString {
        if let Some(status) = &self.status {
            return status.clone();
        }
        if self.loading {
            return "Processing".into();
        }
        match self.selected_photo() {
            Some(p) => format!("{} · Preview {} × {}", p.name, p.preview_w, p.preview_h).into(),
            None => "No image loaded".into(),
        }
    }

    pub fn set_rendered(&mut self, new: Option<Arc<RenderImage>>) {
        if let Some(old) = std::mem::replace(&mut self.rendered, new) {
            self.pending_drops.push(old);
        }
    }

    pub fn open(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some("Open".into()),
        });
        cx.spawn(async move |this, cx| {
            let paths = match paths.await.expect("path prompt was dropped") {
                Ok(Some(paths)) => paths,
                Ok(None) => return,
                Err(e) => {
                    this.update(cx, |s, cx| s.set_status(format!("Open failed: {e}"), cx))
                        .ok();
                    return;
                }
            };
            this.update(cx, |s, cx| {
                s.loading = true;
                s.status = None;
                cx.notify();
            })
            .ok();
            let files = match cx.background_spawn(async move { expand_paths(paths) }).await {
                Ok(files) => files,
                Err(e) => {
                    this.update(cx, |s, cx| {
                        s.loading = false;
                        s.set_status(format!("Open failed: {e}"), cx)
                    })
                    .ok();
                    return;
                }
            };
            for path in files {
                let loaded = cx
                    .background_spawn({
                        let path = path.clone();
                        async move { photo::load_photo(&path) }
                    })
                    .await;
                let alive = this.update(cx, |s, cx| {
                    match loaded {
                        Ok(photo) => s.photos.push(photo),
                        Err(e) => s.status = Some(format!("Failed to open {}: {e}", path.display()).into()),
                    }
                    if s.selected.is_none() && !s.photos.is_empty() {
                        s.selected = Some(0);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
            }
            this.update(cx, |s, cx| {
                s.loading = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn export(&mut self, cx: &mut Context<Self>) {
        let Some(photo) = self.selected_photo() else {
            return;
        };
        let dir = photo
            .path
            .parent()
            .expect("photo path has a parent directory")
            .to_path_buf();
        let suggested = format!(
            "{}-edited.png",
            photo.path.file_stem().expect("photo path has a stem").to_string_lossy()
        );
        let pixels = photo.preview_rgba.clone();
        let (w, h) = (photo.preview_w, photo.preview_h);
        let ops = self.edits.to_ops();
        let target = cx.prompt_for_new_path(&dir, Some(&suggested));
        cx.spawn(async move |this, cx| {
            let path = match target.await.expect("save prompt was dropped") {
                Ok(Some(path)) => path,
                Ok(None) => return,
                Err(e) => {
                    this.update(cx, |s, cx| s.set_status(format!("Export failed: {e}"), cx))
                        .ok();
                    return;
                }
            };
            let result = cx
                .background_spawn({
                    let path = path.clone();
                    async move { export_image(&path, &pixels, w, h, &ops) }
                })
                .await;
            let message = match result {
                Ok(()) => format!("Saved {}", path.display()),
                Err(e) => format!("Export failed: {e}"),
            };
            this.update(cx, |s, cx| s.set_status(message, cx)).ok();
        })
        .detach();
    }

    pub fn set_status(&mut self, message: String, cx: &mut Context<Self>) {
        self.status = Some(message.into());
        cx.notify();
    }

    pub fn open_editor(&mut self, index: usize, cx: &mut Context<Self>) {
        assert!(index < self.photos.len(), "photo index out of range");
        self.selected = Some(index);
        self.view = View::Editor;
        self.edits = Edits::default();
        self.rerender(cx);
    }

    pub fn show_library(&mut self, cx: &mut Context<Self>) {
        self.view = View::Library;
        cx.notify();
    }

    pub fn show_editor(&mut self, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return;
        }
        self.view = View::Editor;
        if self.rendered.is_none() {
            self.rerender(cx);
        }
        cx.notify();
    }

    /// Move the editor to the previous (`-1`) or next (`1`) photo.
    pub fn step_photo(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(current) = self.selected else {
            return;
        };
        let next = current.saturating_add_signed(delta);
        if next < self.photos.len() && next != current {
            self.open_editor(next, cx);
        }
    }

    pub fn zoom_library(&mut self, delta: isize, cx: &mut Context<Self>) {
        self.tile_size_index = self
            .tile_size_index
            .saturating_add_signed(delta)
            .min(TILE_SIZES.len() - 1);
        cx.notify();
    }

    pub fn set_edit(&mut self, field: EditField, value: f32, cx: &mut Context<Self>) {
        self.edits.set(field, value);
        self.rerender(cx);
    }

    pub fn reset_edits(&mut self, cx: &mut Context<Self>) {
        self.edits = Edits::default();
        self.rerender(cx);
    }

    pub fn rerender(&mut self, cx: &mut Context<Self>) {
        let index = self.selected.expect("rerender requires a selected photo");
        let photo = &self.photos[index];
        let (pixels, w, h) = (photo.preview_rgba.clone(), photo.preview_w, photo.preview_h);
        let ops = self.edits.to_ops();
        let trim_before = self.render_source != Some(index);
        self.render_source = Some(index);

        if ops.is_empty() {
            // No edits: show the decoded preview without a GPU round-trip.
            self.set_rendered(Some(photo::render_image_from_rgba(pixels.to_vec(), w, h)));
            self.render_task = None;
            if trim_before {
                self.worker.trim_memory();
            }
            cx.notify();
            return;
        }

        let reply = self.worker.render(RenderInput {
            pixels,
            width: w,
            height: h,
            ops,
            trim_before,
        });
        self.render_task = Some(cx.spawn(async move |this, cx| {
            // A cancelled reply means a newer job replaced this one.
            let Ok(result) = reply.await else {
                return;
            };
            this.update(cx, |s, cx| {
                match result {
                    Ok(bytes) => s.set_rendered(Some(photo::render_image_from_rgba(bytes, w, h))),
                    Err(e) => s.status = Some(format!("Render failed: {e}").into()),
                }
                cx.notify();
            })
            .ok();
        }));
    }
}

/// Expand directories (one level) into the image files they contain.
pub fn expand_paths(paths: Vec<PathBuf>) -> anyhow::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            let mut images = Vec::new();
            for entry in std::fs::read_dir(&path)? {
                let entry = entry?.path();
                if photo::is_image_path(&entry) {
                    images.push(entry);
                }
            }
            images.sort();
            files.extend(images);
        } else {
            files.push(path);
        }
    }
    Ok(files)
}

pub fn export_image(
    path: &Path,
    pixels: &[u8],
    w: u32,
    h: u32,
    ops: &[AdjustmentOp],
) -> anyhow::Result<()> {
    let bytes = if ops.is_empty() {
        pixels.to_vec()
    } else {
        let renderer = pollster::block_on(Renderer::new())?;
        pollster::block_on(renderer.render_with_ops(pixels, w, h, ops))?
    };
    shade_io::save_image(path, &bytes, w, h)
}
