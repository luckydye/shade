use super::state::EditorState;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug)]
pub struct AddTextLayerParams {
    pub content: String,
    pub font_id: u64,
    pub size_px: f32,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct UpdateTextContentParams {
    pub layer_idx: usize,
    pub content: String,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct SetTextTransformParams {
    pub layer_idx: usize,
    pub tx: f32,
    pub ty: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation: f32,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct AddFontParams {
    pub family: String,
    /// Raw OTF/TTF/TTC bytes.
    pub bytes: Vec<u8>,
}
#[derive(Serialize, Deserialize, Debug, Default)]
pub struct UpdateTextStyleParams {
    pub layer_idx: usize,
    #[serde(default)]
    pub font_id: Option<u64>,
    #[serde(default)]
    pub size_px: Option<f32>,
    #[serde(default)]
    pub line_height: Option<f32>,
    #[serde(default)]
    pub letter_spacing: Option<f32>,
    /// `None` = leave; serde default omits the field. To clear `max_width`,
    /// the JS client passes `max_width: null` which becomes `Some(None)`.
    #[serde(default, deserialize_with = "deser_double_option_f32")]
    pub max_width: Option<Option<f32>>,
    #[serde(default)]
    pub align: Option<String>,
    #[serde(default)]
    pub anchor: Option<String>,
    #[serde(default)]
    pub weight: Option<u16>,
    #[serde(default)]
    pub italic: Option<bool>,
    #[serde(default)]
    pub color: Option<[f32; 4]>,
}
pub fn deser_double_option_f32<'de, D>(d: D) -> Result<Option<Option<f32>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<f32>::deserialize(d).map(Some)
}
pub fn parse_text_align(s: &str) -> Result<shade_lib::TextAlign, String> {
    Ok(match s {
        "left" => shade_lib::TextAlign::Left,
        "center" => shade_lib::TextAlign::Center,
        "right" => shade_lib::TextAlign::Right,
        "justify" => shade_lib::TextAlign::Justify,
        other => return Err(format!("unknown text align: {other}")),
    })
}
pub fn parse_text_anchor(s: &str) -> Result<shade_lib::TextAnchor, String> {
    Ok(match s {
        "top-left" => shade_lib::TextAnchor::TopLeft,
        "top-center" => shade_lib::TextAnchor::TopCenter,
        "top-right" => shade_lib::TextAnchor::TopRight,
        "center-left" => shade_lib::TextAnchor::CenterLeft,
        "center" => shade_lib::TextAnchor::Center,
        "center-right" => shade_lib::TextAnchor::CenterRight,
        "bottom-left" => shade_lib::TextAnchor::BottomLeft,
        "bottom-center" => shade_lib::TextAnchor::BottomCenter,
        "bottom-right" => shade_lib::TextAnchor::BottomRight,
        "baseline-left" => shade_lib::TextAnchor::BaselineLeft,
        "baseline-center" => shade_lib::TextAnchor::BaselineCenter,
        "baseline-right" => shade_lib::TextAnchor::BaselineRight,
        other => return Err(format!("unknown text anchor: {other}")),
    })
}
#[derive(Serialize, Deserialize, Debug)]
pub struct FontInfo {
    pub font_id: u64,
    pub family: String,
    pub blob_hash: String,
    /// True for the single preferred default font (Noto Sans KR), seeded into
    /// new text layers.
    pub is_default: bool,
    /// True for bundled system fonts (Inter + Noto). Lets the UI group them
    /// under "System", distinct from same-named user uploads.
    pub is_system: bool,
}
impl EditorState {
    pub fn add_text_layer(&mut self, params: AddTextLayerParams) -> usize {
        // If the caller passed a font id that isn't registered (e.g. the UI
        // placeholder `0` when the user hasn't uploaded a font yet), seed the
        // preferred default (Noto Sans KR on native) so the layer renders.
        let font_id = if self.stack.fonts.contains_key(&params.font_id) {
            params.font_id
        } else {
            self.stack.default_font_id()
        };
        let mut style = shade_lib::TextStyle::new(font_id, params.size_px);
        style.color = [1.0, 1.0, 1.0, 1.0];
        self.stack
            .add_text_layer(shade_lib::TextContent::new(params.content), style)
    }

    pub fn text_layer_mut(
        &mut self,
        layer_idx: usize,
    ) -> Result<
        (
            &mut shade_lib::TextContent,
            &mut shade_lib::TextStyle,
            &mut shade_lib::AffineTransform,
        ),
        String,
    > {
        let entry = self
            .stack
            .layers
            .get_mut(layer_idx)
            .ok_or_else(|| "layer index out of bounds".to_string())?;
        let shade_lib::Layer::Text {
            content,
            style,
            transform,
        } = &mut entry.layer
        else {
            return Err("target layer is not a text layer".into());
        };
        Ok((content, style, transform))
    }

    pub fn update_text_content(
        &mut self,
        params: UpdateTextContentParams,
    ) -> Result<(), String> {
        *self.text_layer_mut(params.layer_idx)?.0 =
            shade_lib::TextContent::new(params.content);
        self.stack.generation += 1;
        Ok(())
    }

    pub fn update_text_style(
        &mut self,
        params: UpdateTextStyleParams,
    ) -> Result<(), String> {
        let style = self.text_layer_mut(params.layer_idx)?.1;
        if let Some(v) = params.font_id {
            style.font_id = v;
        }
        // Ignore non-positive size / line height: cosmic-text panics on a zero
        // line height, and a transient 0 (e.g. a cleared input field) must not
        // be persisted into the layer or it would break every later render.
        if let Some(v) = params.size_px {
            if v > 0.0 {
                style.size_px = v;
            }
        }
        if let Some(v) = params.line_height {
            if v > 0.0 {
                style.line_height = v;
            }
        }
        if let Some(v) = params.letter_spacing {
            style.letter_spacing = v;
        }
        if let Some(v) = params.max_width {
            style.max_width = v;
        }
        if let Some(v) = params.align.as_deref() {
            style.align = parse_text_align(v)?;
        }
        if let Some(v) = params.anchor.as_deref() {
            style.anchor = parse_text_anchor(v)?;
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
        self.stack.generation += 1;
        Ok(())
    }

    pub fn set_text_transform(
        &mut self,
        params: SetTextTransformParams,
    ) -> Result<(), String> {
        let transform = self.text_layer_mut(params.layer_idx)?.2;
        transform.tx = params.tx;
        transform.ty = params.ty;
        transform.scale_x = params.scale_x;
        transform.scale_y = params.scale_y;
        transform.rotation = params.rotation;
        self.stack.generation += 1;
        Ok(())
    }

    pub fn add_font(&mut self, params: AddFontParams) -> u64 {
        self.stack.add_font(params.family, params.bytes)
    }

    pub fn list_fonts(&mut self) -> Vec<FontInfo> {
        // Guarantee the bundled system fonts (Inter + Noto) are always registered
        // (and thus always selectable), even on projects that only have uploaded
        // fonts. Idempotent. Also re-hydrates any system blobs stripped on save.
        let default_id = self.stack.ensure_system_fonts();
        let mut out: Vec<FontInfo> = self
            .stack
            .fonts
            .iter()
            .map(|(id, e)| FontInfo {
                font_id: *id,
                family: e.family.clone(),
                blob_hash: e.blob_hash.to_string(),
                is_default: *id == default_id,
                is_system: e.system,
            })
            .collect();
        out.sort_by_key(|f| f.font_id);
        out
    }
}
#[derive(Serialize, Deserialize, Debug)]
pub struct TextLayerValues {
    pub content: String,
    pub style: TextStyleValues,
    pub transform: TextTransformValues,
    /// Layout-derived unrotated AABB in canvas pixels, with the layer's
    /// translation already applied. `None` when the layer is empty or no font
    /// is registered. Rotation is carried separately in `transform`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<TextBoundsValues>,
    /// The laid-out glyphs, for drawing caret and selection over the rendered
    /// text. `None` exactly when `bounds` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<TextLayoutValues>,
}
/// A text layer as laid out by the renderer, in canvas pixels with the
/// layer's translation applied (unrotated, like `bounds`). Edits update
/// `TextLayerValues::content` before the new layout arrives, so offsets into
/// the edited text are clamped onto `text`, the text these glyphs show.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct TextLayoutValues {
    pub text: String,
    /// At least one glyph.
    pub glyphs: Vec<TextGlyphBox>,
    /// Caret x on an empty line, from the layer's alignment.
    pub empty_line_x: f32,
}
/// One glyph's pen box on its line and the byte range of its cluster.
#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct TextGlyphBox {
    pub start: usize,
    pub end: usize,
    pub x: f32,
    pub width: f32,
    pub line_top: f32,
    pub line_height: f32,
}
impl TextLayoutValues {
    /// `offset` into the edited text as an offset into `text`.
    pub fn clamp(&self, offset: usize) -> usize {
        self.text.floor_char_boundary(offset)
    }

    /// Zero-width caret rect before byte `offset`. A caret at a wrap point
    /// sits at the start of the next line.
    pub fn caret(&self, offset: usize) -> TextBoundsValues {
        let offset = self.clamp(offset);
        let at = |x: f32, g: &TextGlyphBox, lines: usize| TextBoundsValues {
            x,
            y: g.line_top + lines as f32 * g.line_height,
            width: 0.0,
            height: g.line_height,
        };
        let newlines = |range: std::ops::Range<usize>| self.text[range].matches('\n').count();
        if let Some(g) = self.glyphs.iter().find(|g| g.start <= offset && offset < g.end) {
            let t = (offset - g.start) as f32 / (g.end - g.start) as f32;
            return at(g.x + g.width * t, g, 0);
        }
        if let Some(g) = self.glyphs.iter().filter(|g| g.end <= offset).max_by_key(|g| g.end) {
            return match newlines(g.end..offset) {
                0 => at(g.x + g.width, g, 0),
                n => at(self.empty_line_x, g, n),
            };
        }
        let first = self.glyphs.iter().min_by_key(|g| g.start).expect("a layout has glyphs");
        let mut caret = at(self.empty_line_x, first, 0);
        caret.y -= newlines(offset..first.start) as f32 * first.line_height;
        caret
    }

    /// One rect per line covering the glyphs of `range`.
    pub fn selection(&self, range: std::ops::Range<usize>) -> Vec<TextBoundsValues> {
        let (start, end) = (self.clamp(range.start), self.clamp(range.end));
        let mut rects: Vec<TextBoundsValues> = Vec::new();
        for g in self.glyphs.iter().filter(|g| g.start < end && start < g.end) {
            let x_at = |offset: usize| g.x + g.width * (offset - g.start) as f32 / (g.end - g.start) as f32;
            let (x0, x1) = (x_at(start.max(g.start)), x_at(end.min(g.end)));
            match rects.iter_mut().find(|r| r.y == g.line_top) {
                Some(r) => {
                    let right = (r.x + r.width).max(x1);
                    r.x = r.x.min(x0);
                    r.width = right - r.x;
                }
                None => rects.push(TextBoundsValues { x: x0, y: g.line_top, width: x1 - x0, height: g.line_height }),
            }
        }
        rects
    }

    /// Offset into `text` of the caret position nearest to (`x`, `y`).
    pub fn offset_at(&self, x: f32, y: f32) -> usize {
        let gap = |p: f32, lo: f32, len: f32| (lo - p).max(p - lo - len).max(0.0);
        let line = self
            .glyphs
            .iter()
            .min_by(|a, b| gap(y, a.line_top, a.line_height).total_cmp(&gap(y, b.line_top, b.line_height)))
            .expect("a layout has glyphs")
            .line_top;
        let g = self
            .glyphs
            .iter()
            .filter(|g| g.line_top == line)
            .min_by(|a, b| gap(x, a.x, a.width).total_cmp(&gap(x, b.x, b.width)))
            .expect("the nearest line has glyphs");
        if x < g.x + g.width / 2.0 {
            g.start
        } else {
            g.end
        }
    }
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct TextBoundsValues {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct TextStyleValues {
    pub font_id: u64,
    pub size_px: f32,
    pub line_height: f32,
    pub letter_spacing: f32,
    pub max_width: Option<f32>,
    pub align: String,
    pub anchor: String,
    pub weight: u16,
    pub italic: bool,
    pub color: [f32; 4],
}
#[derive(Serialize, Deserialize, Debug)]
pub struct TextTransformValues {
    pub tx: f32,
    pub ty: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation: f32,
}
pub fn text_align_str(a: shade_lib::TextAlign) -> &'static str {
    match a {
        shade_lib::TextAlign::Left => "left",
        shade_lib::TextAlign::Center => "center",
        shade_lib::TextAlign::Right => "right",
        shade_lib::TextAlign::Justify => "justify",
    }
}
pub fn text_anchor_str(a: shade_lib::TextAnchor) -> &'static str {
    match a {
        shade_lib::TextAnchor::TopLeft => "top-left",
        shade_lib::TextAnchor::TopCenter => "top-center",
        shade_lib::TextAnchor::TopRight => "top-right",
        shade_lib::TextAnchor::CenterLeft => "center-left",
        shade_lib::TextAnchor::Center => "center",
        shade_lib::TextAnchor::CenterRight => "center-right",
        shade_lib::TextAnchor::BottomLeft => "bottom-left",
        shade_lib::TextAnchor::BottomCenter => "bottom-center",
        shade_lib::TextAnchor::BottomRight => "bottom-right",
        shade_lib::TextAnchor::BaselineLeft => "baseline-left",
        shade_lib::TextAnchor::BaselineCenter => "baseline-center",
        shade_lib::TextAnchor::BaselineRight => "baseline-right",
    }
}
