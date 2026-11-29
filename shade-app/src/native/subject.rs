//! Interactive subject picking: render the visible frame once, encode it with
//! SAM2.1, then decode each click against the cached embedding. Clicks are
//! accumulated (Option-click removes), so every pick refines the last mask.
//!
//! The mask is installed on the selected layer after each pick, replacing the
//! previous one, so the document never holds a half-applied selection.

use crate::editor::ApplySubjectMaskParams;
use crate::native::app::App;
use crate::native::paths::models_dir;
use crate::native::render::{export_render_request, PreviewRenderRequest};
use shade_lib::{Frame, LayerStack};
use shade_segmentation::{PickPoint, SubjectPicker};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// Longest edge of the frame handed to the encoder. It resizes to its own
/// square input anyway; rendering larger only costs GPU time.
pub const SUBJECT_MAX_EDGE: u32 = 1024;
pub const SUBJECT_MODEL_DIR: &str = "sam2.1-hiera-tiny";
pub const SUBJECT_ENCODER_FILE: &str = "vision_encoder_int8.onnx";
pub const SUBJECT_DECODER_FILE: &str = "prompt_encoder_mask_decoder_int8.onnx";

pub fn subject_model_files() -> Result<(PathBuf, PathBuf), String> {
    let dir = models_dir()?.join(SUBJECT_MODEL_DIR);
    let encoder = dir.join(SUBJECT_ENCODER_FILE);
    let decoder = dir.join(SUBJECT_DECODER_FILE);
    for file in [&encoder, &decoder] {
        if !file.is_file() {
            return Err(format!(
                "subject model is missing: {} (run scripts/fetch-subject-model.sh)",
                file.display()
            ));
        }
    }
    Ok((encoder, decoder))
}

/// Identity of the image the cached embedding was built from.
#[derive(Clone, Copy, PartialEq)]
struct SessionKey {
    open_request_id: u64,
    frame: Option<(f32, f32, f32, f32)>,
    canvas_width: u32,
    canvas_height: u32,
}

struct Session {
    key: SessionKey,
    /// Size of the rendered frame the mask is decoded at.
    render_width: u32,
    render_height: u32,
    embedding: shade_segmentation::Embedding,
    points: Vec<PickPoint>,
}

#[derive(Default)]
struct State {
    picker: Option<SubjectPicker>,
    session: Option<Session>,
}

/// Lazily loaded model plus the embedding of the frame being picked.
pub struct SubjectService {
    state: Mutex<State>,
    /// The next pick starts a new selection instead of refining the last one.
    reset: AtomicBool,
}

impl SubjectService {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State::default()),
            reset: AtomicBool::new(false),
        }
    }

    /// Whether the next pick needs a render + encoder pass.
    fn needs_encoding(&self, key: SessionKey) -> bool {
        self.state
            .lock()
            .map(|state| state.session.as_ref().is_none_or(|s| s.key != key))
            .unwrap_or(true)
    }

    fn encode(
        &self,
        key: SessionKey,
        render_width: u32,
        render_height: u32,
        rgba: &[u8],
    ) -> Result<(), String> {
        let mut state = self.lock()?;
        if state.picker.is_none() {
            let (encoder, decoder) = subject_model_files()?;
            state.picker = Some(
                SubjectPicker::load(&encoder, &decoder)
                    .map_err(|error| format!("failed to load subject model: {error}"))?,
            );
        }
        let picker = state.picker.as_mut().expect("picker was just loaded");
        let embedding = picker
            .encode(rgba, render_width, render_height)
            .map_err(|error| error.to_string())?;
        state.session = Some(Session {
            key,
            render_width,
            render_height,
            embedding,
            points: Vec::new(),
        });
        Ok(())
    }

    /// Record a click in canvas coordinates and return the new mask at
    /// `out_width`×`out_height` (the frame's size in canvas pixels).
    fn add_point(
        &self,
        x: f32,
        y: f32,
        positive: bool,
        out_width: u32,
        out_height: u32,
    ) -> Result<Vec<u8>, String> {
        let mut state = self.lock()?;
        let State { picker, session } = &mut *state;
        let session = session
            .as_mut()
            .ok_or("subject picking has not been prepared for this image")?;
        if self.reset.swap(false, Ordering::Relaxed) {
            session.points.clear();
        }
        let frame = session.key.frame;
        let (frame_x, frame_y, frame_width, frame_height) = match frame {
            Some(frame) => frame,
            None => (
                0.0,
                0.0,
                session.key.canvas_width as f32,
                session.key.canvas_height as f32,
            ),
        };
        if frame_width <= 0.0 || frame_height <= 0.0 {
            return Err("document frame has no area".into());
        }
        let point = PickPoint {
            x: (x - frame_x) / frame_width,
            y: (y - frame_y) / frame_height,
            positive,
        };
        if !(0.0..=1.0).contains(&point.x) || !(0.0..=1.0).contains(&point.y) {
            return Err("click inside the image frame to pick a subject".into());
        }
        session.points.push(point);
        let picker = picker.as_mut().ok_or("subject model is not loaded")?;
        picker
            .pick(&session.embedding, &session.points, out_width, out_height)
            .map_err(|error| error.to_string())
    }

    /// Start a new pick on the same image: keep the embedding, drop the
    /// previous clicks. Non-blocking: an in-flight pick drops them itself.
    pub fn reset_points(&self) {
        self.reset.store(true, Ordering::Relaxed);
    }

    /// Drop the embedding (image closed or changed).
    pub fn clear(&self) {
        if let Ok(mut state) = self.state.try_lock() {
            state.session = None;
        }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>, String> {
        self.state
            .lock()
            .map_err(|_| "subject picker lock poisoned".to_string())
    }
}

impl App {
    /// Add a positive or negative click at canvas coordinates `(x, y)`,
    /// refine the mask with the cached embedding, and install it on
    /// `layer_idx`. Records its own undo step.
    pub async fn add_subject_point(
        &self,
        layer_idx: usize,
        x: f32,
        y: f32,
        positive: bool,
    ) -> Result<(), String> {
        let (stack, sources, canvas_width, canvas_height, open_request_id) = {
            let editor = self.editor();
            let (stack, sources, width, height) = editor.render_state()?;
            if editor.doc.stack().layers().get(layer_idx).is_none() {
                return Err(format!("layer {layer_idx} does not exist"));
            }
            (stack, sources, width, height, editor.active_open_request_id)
        };
        let key = SessionKey {
            open_request_id,
            frame: stack
                .frame()
                .map(|frame| (frame.x, frame.y, frame.width, frame.height)),
            canvas_width,
            canvas_height,
        };
        let service = self.subject.clone();
        if service.needs_encoding(key) {
            let request = subject_render_request(&stack, canvas_width, canvas_height)?;
            let (render_width, render_height) =
                (request.target_width, request.target_height);
            let rgba = self
                .render_request(
                    stack.clone(),
                    sources,
                    canvas_width,
                    canvas_height,
                    request,
                )
                .await?;
            let encoder = service.clone();
            tokio::task::spawn_blocking(move || {
                encoder.encode(key, render_width, render_height, &rgba)
            })
            .await
            .map_err(|error| error.to_string())??;
        }
        let rect = match stack.frame() {
            Some(frame) => frame_rect(frame, canvas_width, canvas_height)?,
            None => (0, 0, canvas_width, canvas_height),
        };
        let decoder = service.clone();
        let mask = tokio::task::spawn_blocking(move || {
            decoder.add_point(x, y, positive, rect.2, rect.3)
        })
        .await
        .map_err(|error| error.to_string())??;
        let pixels = place_mask(&mask, rect, canvas_width, canvas_height);
        {
            let mut editor = self.editor();
            if !editor.is_current_open_request(open_request_id) {
                return Err("subject picking was superseded by another image".into());
            }
            editor.apply_subject_mask(ApplySubjectMaskParams {
                layer_idx,
                width: canvas_width,
                height: canvas_height,
                pixels,
            })?;
        }
        self.commit_editor_change_step().await?;
        Ok(())
    }
}

/// Render the frame at most [`SUBJECT_MAX_EDGE`] on its longest side. The
/// export request carries the frame crop, so the encoded pixels line up with
/// the canvas once the mask is placed back at `stack.frame`.
fn subject_render_request(
    stack: &LayerStack,
    canvas_width: u32,
    canvas_height: u32,
) -> Result<PreviewRenderRequest, String> {
    let request = export_render_request(stack, canvas_width, canvas_height)?;
    let longest = request.target_width.max(request.target_height);
    if longest <= SUBJECT_MAX_EDGE {
        return Ok(request);
    }
    let scale = f64::from(SUBJECT_MAX_EDGE) / f64::from(longest);
    Ok(PreviewRenderRequest {
        target_width: ((f64::from(request.target_width) * scale).round() as u32).max(1),
        target_height: ((f64::from(request.target_height) * scale).round() as u32).max(1),
        crop: request.crop,
        ignore_frame: request.ignore_frame,
    })
}

/// Copy the frame-sized mask into its `(x, y, width, height)` canvas rect and
/// zero the rest.
fn place_mask(
    mask: &[u8],
    (x, y, width, height): (u32, u32, u32, u32),
    canvas_width: u32,
    canvas_height: u32,
) -> Vec<u8> {
    assert_eq!(
        mask.len(),
        (width as usize) * (height as usize),
        "subject mask is decoded at the frame size"
    );
    let mut canvas = vec![0u8; (canvas_width as usize) * (canvas_height as usize)];
    for (row, source_row) in mask.chunks_exact(width as usize).enumerate() {
        let start = (y as usize + row) * canvas_width as usize + x as usize;
        canvas[start..start + width as usize].copy_from_slice(source_row);
    }
    canvas
}

fn frame_rect(
    frame: Frame,
    canvas_width: u32,
    canvas_height: u32,
) -> Result<(u32, u32, u32, u32), String> {
    if frame.width <= 0.0 || frame.height <= 0.0 {
        return Err("document frame has no area".into());
    }
    let (x, y) = (frame.x.round(), frame.y.round());
    let (width, height) = (frame.width.round(), frame.height.round());
    if width < 1.0 || height < 1.0 {
        return Err("document frame rounds to an empty rect".into());
    }
    if x < 0.0
        || y < 0.0
        || x + width > canvas_width as f32
        || y + height > canvas_height as f32
    {
        return Err(format!(
            "document frame {width}x{height} at ({x},{y}) exceeds the {canvas_width}x{canvas_height} canvas"
        ));
    }
    Ok((x as u32, y as u32, width as u32, height as u32))
}
