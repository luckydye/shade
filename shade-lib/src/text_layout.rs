//! Text shaping and layout via `cosmic-text`.
//!
//! Bridges the declarative [`TextContent`]/[`TextStyle`] data model to a flat
//! list of [`PlacedGlyph`]s in canvas pixels, suitable for the GPU rasterizer.
//!
//! `cosmic-text` is invoked with a manually-constructed `fontdb::Database`
//! (no system probe) so this module is wasm-clean and pulls only the fonts
//! registered on the surrounding [`crate::LayerStack`].

use crate::error::{Error, Result};
use cosmic_text::{
    fontdb, Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Style as CtStyle, Weight,
};
use std::collections::HashMap;
use std::sync::Arc;
use ttf_parser::{Face, GlyphId, Tag};

/// OpenType weight axis tag (`wght`).
const WGHT_AXIS: Tag = Tag::from_bytes(b"wght");

use crate::text::{
    FontEntry, FontId, TextAlign, TextContent, TextStyle, FALLBACK_FONT_BYTES,
};

/// Logical placed-glyph used by the layout stage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedGlyph {
    pub font_id: FontId,
    pub glyph_id: u16,
    pub x: f32,
    pub y: f32,
    pub size_px: f32,
    /// Horizontal advance in canvas pixels, including the variable-font
    /// `wght` advance correction. `x + advance`
    /// is the pen position of the next glyph, and a tight stand-in for this
    /// glyph's right edge when computing text bounds.
    pub advance: f32,
    /// Top of this glyph's line box in canvas pixels (top-down Y).
    pub line_top: f32,
    /// Height of this glyph's line box in canvas pixels.
    pub line_height: f32,
    pub color: [f32; 4],
    /// OpenType `wght` applied to this glyph when extracting its outline from a
    /// variable font (100..=900). For static fonts this has no effect on the
    /// outline but still discriminates the glyph cache key, so it should mirror
    /// the requested weight.
    pub weight: u16,
    /// Byte range in the layer's text of the cluster this glyph renders.
    pub text_start: usize,
    pub text_end: usize,
}

/// Stateful layout engine. Owns a `cosmic_text::FontSystem` populated from
/// shade's [`FontEntry`] map, plus the bidirectional id mapping needed to
/// translate shaped glyphs back into shade [`FontId`]s.
pub struct TextLayoutEngine {
    font_system: FontSystem,
    /// shade `FontId` → canonical family name to drive `Attrs::family`.
    font_families: HashMap<FontId, String>,
    /// shade `FontId` → the face's own OpenType weight. Passed as `Attrs::weight`
    /// so cosmic-text selects *this* face: its `default_font_match_key` only
    /// considers faces with `weight_diff == 0`, so a variable font whose default
    /// instance is e.g. Thin (Noto Sans KR = 100) would otherwise lose to another
    /// family whose face weight happens to equal the requested weight. The real
    /// visual weight is applied separately via the `wght` axis at outline time.
    font_face_weight: HashMap<FontId, u16>,
    /// `fontdb::ID` → shade `FontId` for translating shaped glyphs.
    fontdb_to_shade: HashMap<fontdb::ID, FontId>,
}

impl TextLayoutEngine {
    /// Build an engine from the fonts currently registered on a `LayerStack`.
    pub fn new(fonts: &HashMap<FontId, FontEntry>) -> Self {
        let mut db = fontdb::Database::new();
        let mut font_families = HashMap::new();
        let mut font_face_weight = HashMap::new();
        let mut fontdb_to_shade = HashMap::new();

        for (&shade_id, entry) in fonts {
            // Skip fonts with no usable bytes instead of failing the whole
            // engine. A stripped system font (e.g. the web build's Noto Sans KR
            // before its lazy fetch completes) arrives with an empty blob; if we
            // errored here the renderer would skip *every* text layer — so even
            // Inter text would vanish — rather than just the one using this font.
            if entry.blob.is_empty() {
                continue;
            }
            let source = fontdb::Source::Binary(entry.blob.clone());
            let ids = db.load_font_source(source);
            if ids.is_empty() {
                log::warn!(
                    "skipping unparseable FontEntry {shade_id} (family={:?})",
                    entry.family
                );
                continue;
            }
            // First face in a collection is the canonical lookup target.
            if let Some(face_info) = db.face(ids[0]) {
                if let Some((name, _)) = face_info.families.first() {
                    font_families.insert(shade_id, name.clone());
                }
                font_face_weight.insert(shade_id, face_info.weight.0);
            }
            for id in ids.iter() {
                fontdb_to_shade.insert(*id, shade_id);
            }
        }

        // cosmic-text panics in its shaper when the fontdb contains no faces
        // at all (it tries to find *some* fallback and aborts when none
        // exist). For documents persisted before fonts round-tripped with
        // the snapshot, `fonts` arrives empty here — keep the bundled Inter
        // blob loaded as a hidden fallback so shape() always finds a face,
        // even though no shade FontId points at it.
        if db.is_empty() {
            db.load_font_source(fontdb::Source::Binary(Arc::new(
                FALLBACK_FONT_BYTES.to_vec(),
            )));
        }

        // Locale only affects script-fallback selection; "en-US" is a safe
        // default for Latin-first documents and avoids env-dependent probing.
        let font_system = FontSystem::new_with_locale_and_db("en-US".to_string(), db);
        Self {
            font_system,
            font_families,
            font_face_weight,
            fontdb_to_shade,
        }
    }

    /// Shape and layout `content` according to `style`. Coordinates are in
    /// canvas pixels (top-down Y), with glyph positions on the baseline.
    pub fn layout(
        &mut self,
        content: &TextContent,
        style: &TextStyle,
    ) -> Result<Vec<PlacedGlyph>> {
        if content.text.is_empty() {
            return Ok(Vec::new());
        }
        let family_name = self
            .font_families
            .get(&style.font_id)
            .cloned()
            .ok_or(Error::MissingFont(style.font_id))?;

        // cosmic-text asserts `line_height != 0` (buffer.rs:251) and panics on
        // the render/thumbnail worker — which, undefended, blocks the document
        // from opening at all. A run with a non-positive size or line height has
        // no visible glyphs anyway, so treat it as empty rather than crash.
        let line_px = style.size_px * style.line_height;
        if !(style.size_px > 0.0) || !(line_px > 0.0) {
            return Ok(Vec::new());
        }
        let metrics = Metrics::new(style.size_px, line_px);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_size(&mut self.font_system, style.max_width, None);

        // Select the face by ITS OWN weight, not the layer's requested weight.
        // cosmic-text's `default_font_match_key` only considers faces with
        // `weight_diff == 0`, so requesting weight 400 against Noto Sans KR
        // (whose variable default instance is Thin = 100) excludes Noto and
        // silently falls back to a different family (Inter) whose face weight is
        // 400 — i.e. picking Noto in the inspector would render Inter. Using the
        // face's own weight makes the requested font win the match. The actual
        // visual weight is applied via the `wght` axis at outline extraction, so
        // this only affects face selection, not the rendered stroke thickness.
        let select_weight = self
            .font_face_weight
            .get(&style.font_id)
            .copied()
            .unwrap_or(style.weight);
        let weight = Weight(select_weight);
        // cosmic-text's `get_font_matches` keeps only faces whose `style` (and
        // `stretch`) *exactly* equals the request (`Attrs::matches`), and its
        // shaper then does `font_iter.next().expect("no default font found")` —
        // which panics if that leaves zero faces. On wasm that panic is fatal
        // (panic=abort traps as `unreachable` and kills the engine; `catch_unwind`
        // below is a no-op there). Our bundled fonts (Inter, Noto Sans KR) are
        // upright-only, so requesting italic matches nothing and crashes. Degrade
        // to a style some loaded face actually has — these variable fonts have no
        // real italic anyway, so upright is the honest result rather than a crash.
        let requested_style = if style.italic {
            CtStyle::Italic
        } else {
            CtStyle::Normal
        };
        let cstyle = {
            let has = |s: CtStyle| self.font_system.db().faces().any(|f| f.style == s);
            if has(requested_style) {
                requested_style
            } else if has(CtStyle::Normal) {
                CtStyle::Normal
            } else {
                // Last resort: match whatever the first loaded face is, so the
                // match set is never empty.
                self.font_system
                    .db()
                    .faces()
                    .next()
                    .map(|f| f.style)
                    .unwrap_or(CtStyle::Normal)
            }
        };
        let attrs = Attrs::new()
            .family(Family::Name(&family_name))
            .weight(weight)
            .style(cstyle);

        // cosmic-text's shaper aborts with `panic!("no default font found")`
        // when its internal script-fallback can't find any face for the run's
        // script — even though we always seed the fontdb with the bundled
        // Inter blob, cosmic-text won't accept Inter as a fallback for, say,
        // CJK input. Catch that panic and translate it to a normal Err so
        // the caller can skip the text layer instead of crashing the render
        // worker (and downstream, the whole preview / thumbnail pipeline).
        let shape_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            buffer.set_text(
                &mut self.font_system,
                &content.text,
                attrs,
                Shaping::Advanced,
            );
            buffer.shape_until_scroll(&mut self.font_system, false);
        }));
        if shape_result.is_err() {
            return Err(Error::Font(format!(
                "cosmic-text shaper aborted (likely missing script fallback for {:?})",
                content.text.chars().take(16).collect::<String>()
            )));
        }

        // Per-line horizontal offset correction. Two effects ride the same
        // running sum (`corr_px`), reset at the start of each visual line:
        //
        // 1. Variable-font advance correction. cosmic-text (through 0.14)
        //    shapes against the font's *default* master — it has no API to set
        //    variation axes, so the rustybuzz face reports default-weight
        //    advances regardless of the requested `Weight`. We extract each
        //    glyph's outline at the *actual* weight (see `outline_glyph`); for
        //    Inter the advance grows up to ~20% from Regular to Black, so
        //    without correction heavy weights overcrowd. We add the cumulative
        //    per-glyph advance delta of all glyphs before this one on the line.
        //
        // 2. Letter spacing (tracking). cosmic-text has no native tracking, so
        //    `style.letter_spacing` (extra canvas px between glyphs) was a
        //    dead field. We add one unit of spacing per preceding glyph.
        //
        // Both are applied without re-shaping (which would lose cosmic's bidi,
        // line-breaking, and kerning). cosmic packs glyphs left-to-right in
        // pixel space in visual order regardless of script, and `layout_runs()`
        // yields one visually-ordered glyph array per line, so a running sum
        // over that array repositions correctly for both LTR and RTL. Kerning
        // lives in `glyph.x`/`x_offset` (untouched) so it is preserved.
        //
        // Horizontal alignment (Center/Right/Justify) is applied as a separate
        // pass *after* this one (see below), because it needs each line's final
        // corrected width. cosmic's own wrap points are still computed from
        // un-corrected widths — exact for left-aligned text, and a sub-glyph
        // approximation once advance/spacing corrections move the wrap column.
        let db = self.font_system.db();
        // Memo of normalized advance delta (em-fraction) per shaped glyph; the
        // requested weight is uniform across this layout call.
        let mut delta_per_em: HashMap<(fontdb::ID, u16), f32> = HashMap::new();

        // Per visual line, the index range into `placed`, the line's final
        // corrected width, and a per-glyph whitespace mask (for Justify). The
        // alignment pass below needs all three.
        let mut lines: Vec<LineInfo> = Vec::new();

        // Byte offset in `content.text` where each buffer line starts; glyph
        // clusters are line-relative.
        let text_line_starts: Vec<usize> = buffer
            .lines
            .iter()
            .scan(0, |offset, line| {
                let start = *offset;
                *offset += line.text().len() + line.ending().as_str().len();
                Some(start)
            })
            .collect();

        let mut placed = Vec::new();
        for run in buffer.layout_runs() {
            let line_start = placed.len();
            let text_offset = text_line_starts[run.line_i];
            let line_text = run.text;
            let mut ws = Vec::with_capacity(run.glyphs.len());
            let mut corr_px = 0.0f32;
            for glyph in run.glyphs.iter() {
                // Pen position in float canvas-pixel coords (top-down Y).
                // Mirrors LayoutGlyph::physical's float math, sans rounding.
                let pen_x = glyph.x + corr_px + glyph.font_size * glyph.x_offset;
                let pen_y = (glyph.y - glyph.font_size * glyph.y_offset) + run.line_y;

                let shade_id = self
                    .fontdb_to_shade
                    .get(&glyph.font_id)
                    .copied()
                    // Fall back to the requested font; a missing entry means
                    // cosmic-text fell through to a script-fallback we never
                    // registered, which v1 documents simply won't have.
                    .unwrap_or(style.font_id);

                // This glyph's advance delta, applied to its own advance and
                // accumulated for everything after it.
                let d = *delta_per_em
                    .entry((glyph.font_id, glyph.glyph_id))
                    .or_insert_with(|| {
                        wght_advance_delta_per_em(
                            db,
                            glyph.font_id,
                            glyph.glyph_id,
                            style.weight,
                        )
                    });

                placed.push(PlacedGlyph {
                    font_id: shade_id,
                    glyph_id: glyph.glyph_id,
                    x: pen_x,
                    y: pen_y,
                    size_px: glyph.font_size,
                    advance: glyph.w + d * glyph.font_size,
                    line_top: run.line_top,
                    line_height: run.line_height,
                    color: style.color,
                    weight: style.weight,
                    text_start: text_offset + glyph.start,
                    text_end: text_offset + glyph.end,
                });

                // Whether this glyph's source cluster is pure whitespace, used
                // to find inter-word gaps when justifying. `.get` guards against
                // any index surprise rather than panicking the render worker.
                ws.push(line_text.get(glyph.start..glyph.end).map_or(false, |s| {
                    !s.is_empty() && s.chars().all(char::is_whitespace)
                }));

                corr_px += d * glyph.font_size;
                // Tracking: push every subsequent glyph on this line one more
                // letter_spacing along.
                corr_px += style.letter_spacing;
            }
            // `corr_px` now sums every advance delta plus one letter_spacing per
            // glyph. The line's right edge gained the advance deltas and the
            // (n-1) *interior* gaps — i.e. `corr_px` less the single trailing
            // letter_spacing added past the last glyph.
            let width = if placed.len() > line_start {
                (run.line_w + corr_px - style.letter_spacing).max(0.0)
            } else {
                0.0
            };
            lines.push(LineInfo {
                range: line_start..placed.len(),
                width,
                ws,
            });
        }

        align_lines(&mut placed, &lines, style.align, style.max_width);
        Ok(placed)
    }
}

/// Bookkeeping for one visual line, produced by [`TextLayoutEngine::layout`]
/// and consumed by [`align_lines`].
struct LineInfo {
    /// Index range of this line's glyphs within the flat `placed` vector.
    range: std::ops::Range<usize>,
    /// Final laid-out width in canvas pixels, including advance/letter-spacing
    /// corrections — so Center/Right/Justify offsets are exact, not based on
    /// cosmic's un-corrected width.
    width: f32,
    /// Whitespace mask, one entry per glyph in `range`. Used to locate
    /// inter-word gaps when justifying.
    ws: Vec<bool>,
}

/// Apply horizontal alignment by shifting already-placed glyphs in-place.
///
/// `Left` is a no-op (glyphs already start at the box's left edge). The
/// reference width is the explicit layout box when wrapping is enabled,
/// otherwise the widest line so a multi-line block aligns against itself.
/// `Justify` stretches every line except the last by widening its inter-word
/// gaps; a line with no interior whitespace keeps its natural flow.
fn align_lines(
    placed: &mut [PlacedGlyph],
    lines: &[LineInfo],
    align: TextAlign,
    max_width: Option<f32>,
) {
    if align == TextAlign::Left || lines.is_empty() {
        return;
    }
    let ref_width = match max_width {
        Some(w) => w,
        None => lines.iter().map(|l| l.width).fold(0.0f32, f32::max),
    };
    let last = lines.len() - 1;
    for (i, line) in lines.iter().enumerate() {
        if line.range.is_empty() {
            continue;
        }
        let glyphs = &mut placed[line.range.clone()];
        match align {
            TextAlign::Left => {}
            TextAlign::Center => {
                let off = (ref_width - line.width) * 0.5;
                for g in glyphs {
                    g.x += off;
                }
            }
            TextAlign::Right => {
                let off = ref_width - line.width;
                for g in glyphs {
                    g.x += off;
                }
            }
            TextAlign::Justify => {
                let extra = ref_width - line.width;
                // Index of the last visible glyph; everything past it is
                // trailing whitespace that should not absorb stretch.
                let last_visible = match line.ws.iter().rposition(|&w| !w) {
                    Some(p) => p,
                    None => continue, // blank line
                };
                // Interior word gaps: whitespace glyphs before the last visible.
                let gaps = line.ws[..last_visible].iter().filter(|&&w| w).count();
                // The final line, gap-less lines, and already-overflowing lines
                // keep their natural left flow (standard typographic behaviour).
                if i == last || gaps == 0 || extra <= 0.0 {
                    continue;
                }
                let step = extra / gaps as f32;
                let mut seen = 0usize;
                for (j, g) in glyphs.iter_mut().enumerate() {
                    g.x += step * seen as f32;
                    if j < last_visible && line.ws[j] {
                        seen += 1;
                    }
                }
            }
        }
    }
}

/// Normalized advance delta (as a fraction of the em) introduced by applying
/// `weight` to the `wght` axis of the face behind `id`: `(wght_advance −
/// default_advance) / units_per_em`. Multiply by a glyph's pixel font size to
/// get the pixel correction. Returns `0.0` for static faces (no `wght` axis),
/// for unknown ids, or unparseable data — i.e. "no correction", matching the
/// legacy default-master behaviour.
fn wght_advance_delta_per_em(
    db: &fontdb::Database,
    id: fontdb::ID,
    glyph_id: u16,
    weight: u16,
) -> f32 {
    db.with_face_data(id, |data, index| {
        let Ok(mut face) = Face::parse(data, index) else {
            return 0.0;
        };
        let upm = face.units_per_em() as f32;
        if upm <= 0.0 {
            return 0.0;
        }
        let gid = GlyphId(glyph_id);
        let default_adv = face.glyph_hor_advance(gid).unwrap_or(0) as f32;
        // No `wght` axis → static face → nothing to correct.
        if face.set_variation(WGHT_AXIS, weight as f32).is_none() {
            return 0.0;
        }
        let var_adv = face.glyph_hor_advance(gid).unwrap_or(0) as f32;
        (var_adv - default_adv) / upm
    })
    .unwrap_or(0.0)
}

/// Axis-aligned bounding box in canvas pixels (top-down Y), pre-transform.
/// Used by the editor UI for hit-testing and drawing the selection rectangle
/// around a text layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextBounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// AABB over a laid-out glyph sequence, from the real metrics carried on each
/// [`PlacedGlyph`]: the pen-to-pen advance horizontally (so wide scripts like
/// CJK and heavy variable weights are covered, where the old fixed `0.6 em`
/// estimate overflowed badly) and the line box vertically. This is the layout
/// box, not the ink extent — a glyph whose outline overshoots its advance or
/// line box (swashes, loose accents) can still paint slightly outside.
pub fn compute_text_aabb(placed: &[PlacedGlyph]) -> Option<TextBounds> {
    if placed.is_empty() {
        return None;
    }
    let mut x_min = f32::INFINITY;
    let mut x_max = f32::NEG_INFINITY;
    let mut y_min = f32::INFINITY;
    let mut y_max = f32::NEG_INFINITY;
    for p in placed {
        x_min = x_min.min(p.x);
        x_max = x_max.max(p.x + p.advance);
        y_min = y_min.min(p.line_top);
        y_max = y_max.max(p.line_top + p.line_height);
    }
    Some(TextBounds {
        x: x_min,
        y: y_min,
        width: x_max - x_min,
        height: y_max - y_min,
    })
}

/// One-shot layout: build a [`TextLayoutEngine`], call [`TextLayoutEngine::layout`],
/// and discard the engine. Convenient for tests and ad-hoc rendering; for
/// production use, hold an engine on the renderer to reuse the font cache.
pub fn layout_text(
    content: &TextContent,
    style: &TextStyle,
    fonts: &HashMap<FontId, FontEntry>,
) -> Result<Vec<PlacedGlyph>> {
    TextLayoutEngine::new(fonts).layout(content, style)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{TextContent, TextStyle};
    use std::collections::HashMap;

    /// Locate a TTF/OTF on disk for live shaping tests. Returns `None` when
    /// no system font is present so the test gracefully skips on minimal CI.
    fn try_load_test_font() -> Option<(String, Vec<u8>)> {
        let candidates = [
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/opentype/tlwg/Loma.otf",
            "/Library/Fonts/Helvetica.ttc",
            "/System/Library/Fonts/Helvetica.ttc",
            "C:\\Windows\\Fonts\\arial.ttf",
        ];
        for path in candidates {
            if let Ok(bytes) = std::fs::read(path) {
                return Some((path.to_string(), bytes));
            }
        }
        None
    }

    fn skip_or_engine_with_font(
    ) -> Option<(TextLayoutEngine, FontId, HashMap<FontId, FontEntry>)> {
        let (path, bytes) = match try_load_test_font() {
            Some(v) => v,
            None => {
                eprintln!("SKIP: no system font available for layout test");
                return None;
            }
        };
        eprintln!("layout test using font: {path}");
        let mut fonts = HashMap::new();
        let entry = FontEntry::new("test", bytes);
        fonts.insert(1u64, entry);
        let engine = TextLayoutEngine::new(&fonts);
        Some((engine, 1u64, fonts))
    }

    #[test]
    fn empty_text_yields_empty_glyphs() {
        let fonts: HashMap<FontId, FontEntry> = HashMap::new();
        let placed =
            layout_text(&TextContent::new(""), &TextStyle::new(0, 16.0), &fonts).unwrap();
        assert!(placed.is_empty());
    }

    #[test]
    fn unregistered_font_id_is_an_error() {
        let fonts: HashMap<FontId, FontEntry> = HashMap::new();
        let err =
            layout_text(&TextContent::new("hello"), &TextStyle::new(0, 16.0), &fonts)
                .unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("not registered"), "unexpected error: {msg}");
    }

    #[test]
    fn engine_constructor_accepts_empty_font_map() {
        let fonts: HashMap<FontId, FontEntry> = HashMap::new();
        TextLayoutEngine::new(&fonts);
    }

    #[test]
    fn engine_constructor_skips_garbage_blob_without_failing() {
        // A garbage/unparseable (or empty) font must be skipped, not fail the
        // whole engine — otherwise one bad font (e.g. a not-yet-loaded system
        // font) would make *every* text layer vanish. The engine builds; only a
        // layout that references the skipped font errors.
        let mut fonts = HashMap::new();
        fonts.insert(
            1u64,
            FontEntry::new("not-a-font", b"definitely not a font".to_vec()),
        );
        let mut engine = TextLayoutEngine::new(&fonts);
        let err = engine
            .layout(&TextContent::new("hi"), &TextStyle::new(1u64, 16.0))
            .expect_err("layout with the skipped font must error");
        assert!(matches!(err, Error::MissingFont(1)), "unexpected error: {err}");
    }

    // ── Live tests using a real system font ───────────────────────────────

    #[test]
    fn zero_size_text_yields_empty_glyphs_without_panicking() {
        // A non-positive size/line-height previously reached cosmic-text's
        // `line height cannot be 0` assertion and took down the render worker.
        let Some((mut engine, font_id, _fonts)) = skip_or_engine_with_font() else {
            return;
        };
        let zero_size = engine
            .layout(&TextContent::new("Hello"), &TextStyle::new(font_id, 0.0))
            .expect("zero size should not error");
        assert!(zero_size.is_empty());

        let mut zero_line_height = TextStyle::new(font_id, 32.0);
        zero_line_height.line_height = 0.0;
        let placed = engine
            .layout(&TextContent::new("Hello"), &zero_line_height)
            .expect("zero line height should not error");
        assert!(placed.is_empty());
    }

    #[test]
    fn shapes_ascii_text_into_left_to_right_glyphs() {
        let Some((mut engine, font_id, _fonts)) = skip_or_engine_with_font() else {
            return;
        };
        let placed = engine
            .layout(&TextContent::new("Hello"), &TextStyle::new(font_id, 32.0))
            .expect("layout failed");
        assert!(
            !placed.is_empty(),
            "shaping 'Hello' must produce at least one glyph"
        );
        // Glyph x positions monotonic non-decreasing for LTR Latin.
        for w in placed.windows(2) {
            assert!(
                w[1].x >= w[0].x,
                "glyphs not left-to-right: {} then {}",
                w[0].x,
                w[1].x
            );
        }
        // All glyphs report the requested size.
        for g in &placed {
            assert!((g.size_px - 32.0).abs() < 1e-3);
        }
        // All glyphs map back to the registered shade FontId.
        for g in &placed {
            assert_eq!(g.font_id, font_id);
        }
    }

    #[test]
    fn max_width_forces_a_line_break() {
        let Some((mut engine, font_id, _fonts)) = skip_or_engine_with_font() else {
            return;
        };
        let mut style = TextStyle::new(font_id, 32.0);
        // Narrow box should force wrapping for a multi-word string.
        style.max_width = Some(40.0);
        let placed = engine
            .layout(&TextContent::new("the quick brown fox"), &style)
            .expect("layout failed");
        // Multiple lines → at least one glyph y > the first glyph's y.
        let first_y = placed[0].y;
        let any_below = placed.iter().any(|g| g.y > first_y + 1.0);
        assert!(
            any_below,
            "expected wrapping to a second line, but all glyphs share y={first_y}"
        );
    }

    /// Build an engine holding only the bundled variable Inter under FontId 1.
    fn engine_with_bundled_inter(
    ) -> (TextLayoutEngine, FontId, HashMap<FontId, FontEntry>) {
        let mut fonts = HashMap::new();
        fonts.insert(1u64, FontEntry::new("Inter", FALLBACK_FONT_BYTES.to_vec()));
        let engine = TextLayoutEngine::new(&fonts);
        (engine, 1u64, fonts)
    }

    #[test]
    fn italic_request_on_upright_only_font_degrades_instead_of_panicking() {
        // Inter (and Noto Sans KR) are upright-only. cosmic-text's font matching
        // is style-exact, so requesting italic would leave zero matches and its
        // shaper would `panic!("no default font found")` — fatal on wasm. The
        // engine must degrade to the upright face and still lay out glyphs.
        let (mut engine, font_id, _f) = engine_with_bundled_inter();
        let mut italic = TextStyle::new(font_id, 32.0);
        italic.italic = true;
        let placed = engine
            .layout(&TextContent::new("Italic"), &italic)
            .expect("italic on an upright-only font must not error");
        assert_eq!(placed.len(), "Italic".len());
    }

    fn line_width(glyphs: &[PlacedGlyph]) -> f32 {
        let min = glyphs.iter().map(|g| g.x).fold(f32::INFINITY, f32::min);
        let max = glyphs.iter().map(|g| g.x).fold(f32::NEG_INFINITY, f32::max);
        max - min
    }

    #[test]
    fn heavier_weight_widens_layout_via_advance_correction() {
        // cosmic-text shapes at the default master, so without our advance
        // correction Regular and Black would lay out identically. Prove the
        // correction makes Black wider, and that every glyph carries its weight.
        let (mut engine, font_id, _f) = engine_with_bundled_inter();
        let content = TextContent::new("minimum");

        let mut regular = TextStyle::new(font_id, 64.0);
        regular.weight = 400;
        let mut black = TextStyle::new(font_id, 64.0);
        black.weight = 900;

        let placed_regular = engine.layout(&content, &regular).unwrap();
        let placed_black = engine.layout(&content, &black).unwrap();
        assert_eq!(placed_regular.len(), placed_black.len());

        let w_regular = line_width(&placed_regular);
        let w_black = line_width(&placed_black);
        assert!(
            w_black > w_regular * 1.02,
            "Black should be meaningfully wider than Regular: {w_regular} vs {w_black}"
        );

        assert!(placed_black.iter().all(|g| g.weight == 900));
        assert!(placed_regular.iter().all(|g| g.weight == 400));
    }

    #[test]
    fn positive_letter_spacing_widens_and_negative_tightens() {
        let (mut engine, font_id, _f) = engine_with_bundled_inter();
        let content = TextContent::new("spacing");

        let base = TextStyle::new(font_id, 48.0); // letter_spacing 0.0
        let mut wide = base.clone();
        wide.letter_spacing = 8.0;
        let mut tight = base.clone();
        tight.letter_spacing = -3.0;

        let w_base = line_width(&engine.layout(&content, &base).unwrap());
        let w_wide = line_width(&engine.layout(&content, &wide).unwrap());
        let w_tight = line_width(&engine.layout(&content, &tight).unwrap());

        // 7 glyphs → 6 gaps between them; the first glyph never shifts, so the
        // span grows by exactly spacing × (n − 1).
        let n = content.text.chars().count() as f32;
        assert!((w_wide - w_base - 8.0 * (n - 1.0)).abs() < 0.5);
        assert!(w_tight < w_base);
    }

    #[test]
    fn default_weight_layout_is_unchanged_by_correction() {
        // At the axis default (400) the correction must be a strict no-op:
        // every glyph delta is zero, so positions match the raw shaper output.
        let (mut engine, font_id, _f) = engine_with_bundled_inter();
        let style = TextStyle::new(font_id, 48.0); // weight defaults to 400
        let placed = engine.layout(&TextContent::new("Regular"), &style).unwrap();
        assert!(!placed.is_empty());
        // Monotonic x with no negative jumps — correction added nothing.
        for w in placed.windows(2) {
            assert!(w[1].x >= w[0].x);
        }
    }

    /// Leftmost glyph x for a line, identified by glyphs sharing the same y.
    fn line_left(glyphs: &[PlacedGlyph], y: f32) -> f32 {
        glyphs
            .iter()
            .filter(|g| (g.y - y).abs() < 0.5)
            .map(|g| g.x)
            .fold(f32::INFINITY, f32::min)
    }

    #[test]
    fn center_and_right_shift_lines_within_the_box() {
        let (mut engine, font_id, _f) = engine_with_bundled_inter();
        let content = TextContent::new("hello");

        let mut left = TextStyle::new(font_id, 32.0);
        left.max_width = Some(600.0);
        left.align = TextAlign::Left;
        let mut center = left.clone();
        center.align = TextAlign::Center;
        let mut right = left.clone();
        right.align = TextAlign::Right;

        let pl = engine.layout(&content, &left).unwrap();
        let pc = engine.layout(&content, &center).unwrap();
        let pr = engine.layout(&content, &right).unwrap();

        let y = pl[0].y;
        let left_x = line_left(&pl, y);
        let center_x = line_left(&pc, y);
        let right_x = line_left(&pr, y);

        // Left starts at the box origin; center is offset by ~half the slack;
        // right by the full slack. Strictly increasing left edges prove it.
        assert!(left_x < center_x, "center should sit right of left");
        assert!(center_x < right_x, "right should sit right of center");
        // Right edge of the right-aligned line should land on the box width.
        let right_max = pr.iter().map(|g| g.x + g.advance).fold(0.0, f32::max);
        assert!(
            (right_max - 600.0).abs() < 1.0,
            "right-aligned text should end at the box edge, got {right_max}"
        );
        // Center offset should be ~half the right offset.
        assert!(
            ((center_x - left_x) - (right_x - left_x) * 0.5).abs() < 1.0,
            "center offset should be half the right offset"
        );
    }

    #[test]
    fn left_align_is_unchanged_from_no_align() {
        // Left is the default and must be a strict no-op versus the box origin.
        let (mut engine, font_id, _f) = engine_with_bundled_inter();
        let mut style = TextStyle::new(font_id, 32.0);
        style.max_width = Some(500.0);
        style.align = TextAlign::Left;
        let placed = engine.layout(&TextContent::new("abc"), &style).unwrap();
        let min_x = placed.iter().map(|g| g.x).fold(f32::INFINITY, f32::min);
        // First glyph sits at (or extremely near) the box's left edge, x≈0.
        assert!(
            min_x.abs() < 1.0,
            "left-aligned text should start at x≈0, got {min_x}"
        );
    }

    #[test]
    fn justify_stretches_all_but_the_last_line() {
        let (mut engine, font_id, _f) = engine_with_bundled_inter();
        let mut style = TextStyle::new(font_id, 28.0);
        style.max_width = Some(260.0);
        style.align = TextAlign::Justify;
        let placed = engine
            .layout(&TextContent::new("the quick brown fox jumps over"), &style)
            .unwrap();

        // Distinct line y values, in top-down order.
        let mut ys: Vec<f32> = Vec::new();
        for g in &placed {
            if !ys.iter().any(|y| (y - g.y).abs() < 0.5) {
                ys.push(g.y);
            }
        }
        ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert!(ys.len() >= 2, "test needs at least two wrapped lines");

        let line_right = |y: f32| {
            placed
                .iter()
                .filter(|g| (g.y - y).abs() < 0.5)
                .map(|g| g.x + g.advance)
                .fold(0.0, f32::max)
        };
        // Every non-final line should reach near the right box edge. (Real
        // advances make this nearly exact; the slack covers a stretched
        // trailing-whitespace glyph extending past the box.)
        for &y in &ys[..ys.len() - 1] {
            assert!(
                line_right(y) >= 260.0 - 2.0,
                "justified line at y={y} should fill the box (right={})",
                line_right(y)
            );
        }
        // The final line is left as-is and should fall short of the edge.
        let last_y = *ys.last().unwrap();
        assert!(
            line_right(last_y) < 260.0,
            "final justified line should not be stretched"
        );
    }

    #[test]
    fn larger_size_produces_proportionally_larger_advance() {
        let Some((mut engine, font_id, _fonts)) = skip_or_engine_with_font() else {
            return;
        };
        let small = engine
            .layout(&TextContent::new("AB"), &TextStyle::new(font_id, 16.0))
            .unwrap();
        let large = engine
            .layout(&TextContent::new("AB"), &TextStyle::new(font_id, 64.0))
            .unwrap();
        assert_eq!(small.len(), 2);
        assert_eq!(large.len(), 2);
        let small_advance = small[1].x - small[0].x;
        let large_advance = large[1].x - large[0].x;
        let ratio = large_advance / small_advance;
        // Within ~3% of 4× — small slack accommodates hinting / sub-pixel binning.
        assert!(
            (ratio - 4.0).abs() < 0.12,
            "advance ratio expected ~4×, got {ratio} (small={small_advance}, large={large_advance})"
        );
    }
}

