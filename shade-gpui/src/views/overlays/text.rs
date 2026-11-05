//! On-canvas text editing (shade-ui Viewport.tsx text `<textarea>`) and the
//! floating quick controls anchored under the selected text layer.

use gpui::{div, hsla, prelude::*, px, Entity, MouseButton};
use gpui_component::input::{Textarea, TextareaState};

use crate::store::Store;
use crate::theme::radius;
use crate::views::text_style::TextStyleEditor;

/// Gap between the text bounds and the quick controls.
pub const QUICK_CONTROLS_GAP: f64 = 12.0;

/// Text field over the layer being edited. The rendered layer shows the
/// result live; the field draws caret and selection only.
pub fn editor(state: &Store, text: &Entity<TextareaState>) -> Option<impl IntoElement> {
    let idx = state.layer_tools.editing_text?;
    let rect = state.text_screen_rect(idx)?;
    let layer = state.text_layer(idx)?;
    let scale = state.world_transform()?.scale;
    let font_size = (f64::from(layer.style.size_px) * scale).max(1.0);
    let line_height = font_size * f64::from(layer.style.line_height);
    Some(
        div()
            .absolute()
            .left(px(rect.x as f32))
            .top(px(rect.y as f32))
            .w(px(rect.width.max(24.0) as f32))
            .h(px(rect.height.max(font_size) as f32))
            .occlude()
            .rounded(radius::XS5)
            .border_1()
            .border_color(hsla(0.55, 0.9, 0.6, 0.8))
            .text_size(px(font_size as f32))
            .line_height(px(line_height as f32))
            .text_color(gpui::transparent_black())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                Textarea::new(text)
                    .appearance(false)
                    .h_full()
                    .text_size(px(font_size as f32))
                    .text_color(gpui::transparent_black()),
            ),
    )
}

/// Quick controls under the selected text layer's bounds.
pub fn quick_controls(state: &Store, quick: &Entity<TextStyleEditor>) -> Option<impl IntoElement> {
    let (idx, _) = state.selected_text_layer()?;
    let rect = state.text_screen_rect(idx)?;
    let screen = state.viewport.screen;
    let x = rect.x.clamp(16.0, (screen.width - 480.0).max(16.0));
    let y = (rect.y + rect.height + QUICK_CONTROLS_GAP).clamp(16.0, (screen.height - 120.0).max(16.0));
    Some(
        div()
            .absolute()
            .left(px(x as f32))
            .top(px(y as f32))
            .occlude()
            .p(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(hsla(0., 0., 1., 0.12))
            .bg(gpui::rgba(0x18181cf0))
            .text_color(gpui::white())
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(quick.clone()),
    )
}
