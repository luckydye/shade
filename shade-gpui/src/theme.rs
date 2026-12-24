//! Shade design tokens (ported from `shade-web/src/ui/theme.css`) applied onto
//! gpui-component's theme. Dark is the primary appearance; light mirrors the
//! `prefers-color-scheme: light` overrides.

use gpui::{px, rgb, rgba, App, Global, Hsla, Pixels, Window, WindowAppearance};
use gpui_component::scroll::ScrollbarMode;
use gpui_component::{Theme, ThemeMode};

#[allow(dead_code)]
pub mod spacing {
    use gpui::{px, Pixels};
    pub const XS5: Pixels = px(4.);
    pub const XS4: Pixels = px(8.);
    pub const XS3: Pixels = px(12.);
    pub const XS2: Pixels = px(16.);
    pub const XS: Pixels = px(20.);
    pub const S: Pixels = px(24.);
    pub const M: Pixels = px(32.);
    pub const L: Pixels = px(40.);
    pub const XL: Pixels = px(48.);
}

#[allow(dead_code)]
pub mod radius {
    use gpui::{px, Pixels};
    pub const XS5: Pixels = px(2.);
    pub const XS4: Pixels = px(4.);
    pub const XS: Pixels = px(3.);
    pub const SM: Pixels = px(6.);
    pub const MD: Pixels = px(8.);
    pub const LG: Pixels = px(12.);
    pub const XL: Pixels = px(16.);
    pub const XL2: Pixels = px(22.);
    pub const FULL: Pixels = px(100.);
}

#[allow(dead_code)]
pub mod palette {
    pub const WHITE: u32 = 0xffffff;
    pub const BLACK: u32 = 0x000000;
    /// Ratings.
    pub const AMBER: u32 = 0xfbbf24;
    /// Library status: remote, refreshing.
    pub const EMERALD: u32 = 0x34d399;
    pub const SKY: u32 = 0x38bdf8;
    /// Edited pictures.
    pub const BLUE: u32 = 0x60a5fa;
    pub const GRAY_50: u32 = 0xf5f5f4;
    pub const GRAY_100: u32 = 0xcccccc;
    pub const GRAY_200: u32 = 0xa3a3a3;
    pub const GRAY_300: u32 = 0x808080;
    pub const GRAY_400: u32 = 0x525252;
    pub const GRAY_500: u32 = 0x2f2f32;
    pub const GRAY_600: u32 = 0x262626;
    pub const GRAY_700: u32 = 0x252527;
    pub const GRAY_800: u32 = 0x1b1b1b;
    pub const GRAY_900: u32 = 0x111111;
    pub const GRAY_950: u32 = 0x000000;
    pub const PRIMARY_50: u32 = 0xd6bfde;
    pub const PRIMARY_100: u32 = 0x9949b6;
    pub const PRIMARY_500: u32 = 0xa25ebb;
    pub const PRIMARY_700: u32 = 0x78378f;
    pub const SECONDARY_50: u32 = 0xe0d1e6;
    pub const SECONDARY_500: u32 = 0xf0f2f5;
    pub const DANGER_300: u32 = 0xfca5a5;
    pub const DANGER_400: u32 = 0xf87171;
    pub const DANGER_500: u32 = 0xdc2626;
    pub const DANGER_600: u32 = 0xb91c1c;
}

/// Semantic `--style-*` tokens. Read via `cx.global::<Style>()` for the
/// tokens gpui-component's `ThemeColor` has no slot for.
#[allow(dead_code)]
#[derive(Clone, Copy)]
pub struct Style {
    pub surface_backdrop: Hsla,
    pub surface_background: Hsla,
    pub surface_header: Hsla,
    pub surface_solid_active: Hsla,
    pub surface_inactive: Hsla,
    pub surface_input: Hsla,
    pub surface_handle: Hsla,
    pub surface_item: Hsla,
    pub surface_subtle: Hsla,
    pub surface: Hsla,
    pub surface_hover: Hsla,
    pub surface_active: Hsla,
    pub text: Hsla,
    pub text_strong: Hsla,
    pub text_muted: Hsla,
    pub text_faint: Hsla,
    pub border_subtle: Hsla,
    pub border: Hsla,
    pub border_active: Hsla,
    pub surface_primary: Hsla,
    pub surface_primary_subtle: Hsla,
    pub text_primary: Hsla,
    pub text_primary_muted: Hsla,
    pub border_primary: Hsla,
    pub text_danger: Hsla,
    pub text_danger_hover: Hsla,
    pub border_danger: Hsla,
    pub button_fill_base: Hsla,
    pub button_text_base: Hsla,
    pub button_hover_base: Hsla,
    pub slider_track: Hsla,
    pub scrollbar_thumb: Hsla,
    pub scrollbar_track: Hsla,
    pub scrollbar_thumb_hover: Hsla,
    pub canvas_bg: Hsla,
    pub slider_track_hover: Hsla,
    /// Recessed surfaces: slider tracks, switch troughs, charts.
    pub well: Hsla,
    pub well_hover: Hsla,
    /// Raised surfaces (`widgets::raised`): slider caps, the selected segment
    /// or row. Opaque, as their shadow is painted beneath them.
    pub cap: Hsla,
    pub cap_hover: Hsla,
    pub cap_active: Hsla,
    pub cap_shadow: Hsla,
    /// Grip line of a slider cap.
    pub cap_grip: Hsla,
    /// Floating panels over the viewport.
    pub panel: Hsla,
    pub panel_border: Hsla,
    pub curve_mid_line: Hsla,
    pub curve_guide: Hsla,
    pub curve_guide_mid: Hsla,
    pub curve_stroke: Hsla,
    pub curve_point_stroke: Hsla,
    /// Disk of the vectorscope: dark in both modes, as its light trace needs.
    pub vectorscope_bg: Hsla,
    pub vectorscope_guide: Hsla,
    pub vectorscope_guide_soft: Hsla,
    pub vectorscope_graph: Hsla,
    pub vectorscope_center: Hsla,
    pub vectorscope_point_stroke: Hsla,
    pub vectorscope_srgb_fill: Hsla,
    pub vectorscope_srgb_stroke: Hsla,
}

impl Global for Style {}

/// Selected viewport tool, drop targets.
pub const ACCENT: u32 = 0x3b82f6;

pub fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// `hex` with an alpha in 0..=1.
pub fn a(hex: u32, alpha: f32) -> Hsla {
    rgba((hex << 8) | (alpha * 255.0).round() as u32).into()
}

impl Style {
    pub fn dark() -> Self {
        use palette::*;
        Self {
            surface_backdrop: c(GRAY_700),
            surface_background: c(GRAY_950),
            surface_header: c(GRAY_800),
            surface_solid_active: c(GRAY_500),
            surface_inactive: c(GRAY_300),
            surface_input: c(GRAY_800),
            surface_handle: c(WHITE),
            surface_item: c(GRAY_600),
            surface_subtle: a(WHITE, 0.02),
            surface: a(WHITE, 0.04),
            surface_hover: a(WHITE, 0.06),
            surface_active: a(WHITE, 0.12),
            text: c(GRAY_50),
            text_strong: a(WHITE, 0.82),
            text_muted: a(WHITE, 0.62),
            text_faint: a(WHITE, 0.40),
            border_subtle: a(WHITE, 0.05),
            border: a(WHITE, 0.06),
            border_active: a(WHITE, 0.18),
            surface_primary: c(PRIMARY_500),
            surface_primary_subtle: c(PRIMARY_50),
            text_primary: c(WHITE),
            text_primary_muted: c(PRIMARY_50),
            border_primary: c(PRIMARY_100),
            text_danger: c(DANGER_400),
            text_danger_hover: c(DANGER_300),
            border_danger: a(0xef4444, 0.30),
            button_fill_base: c(GRAY_50),
            button_text_base: c(BLACK),
            button_hover_base: c(WHITE),
            slider_track: a(WHITE, 0.05),
            scrollbar_thumb: a(WHITE, 0.28),
            scrollbar_track: a(WHITE, 0.05),
            scrollbar_thumb_hover: a(WHITE, 0.40),
            canvas_bg: c(0x0b0b0b),
            slider_track_hover: a(WHITE, 0.09),
            well: c(0x151517),
            well_hover: c(0x19191c),
            cap: c(0x47474c),
            cap_hover: c(0x505056),
            cap_active: c(0x5a5a61),
            cap_shadow: a(BLACK, 0.25),
            cap_grip: c(WHITE),
            panel: c(0x1e1e21),
            panel_border: a(WHITE, 0.09),
            curve_mid_line: c(0x404040),
            curve_guide: c(0x2e2e2e),
            curve_guide_mid: c(0xf5f5f4),
            curve_stroke: c(0xf5f5f4),
            curve_point_stroke: c(0x111111),
            vectorscope_bg: c(0x151517),
            vectorscope_guide: a(WHITE, 0.18),
            vectorscope_guide_soft: a(WHITE, 0.12),
            vectorscope_graph: a(WHITE, 0.82),
            vectorscope_center: a(WHITE, 0.7),
            vectorscope_point_stroke: a(WHITE, 0.96),
            vectorscope_srgb_fill: a(WHITE, 0.045),
            vectorscope_srgb_stroke: a(WHITE, 0.36),
        }
    }

    pub fn light() -> Self {
        use palette::*;
        Self {
            surface_backdrop: c(WHITE),
            surface_background: c(0xe6e6e6),
            surface_header: c(0xe6e6e6),
            surface_solid_active: c(WHITE),
            surface_inactive: c(0x505050),
            surface_input: c(0xe6e6e6),
            surface_handle: c(0x333333),
            surface_item: c(0xfbfbfb),
            surface_subtle: a(BLACK, 0.02),
            surface: a(BLACK, 0.04),
            surface_hover: a(BLACK, 0.06),
            surface_active: a(BLACK, 0.11),
            text: c(0x1c1917),
            text_strong: a(BLACK, 0.82),
            text_muted: a(BLACK, 0.60),
            text_faint: a(BLACK, 0.45),
            border_subtle: a(BLACK, 0.06),
            border: a(BLACK, 0.07),
            border_active: a(BLACK, 0.22),
            surface_primary: c(PRIMARY_500),
            surface_primary_subtle: c(PRIMARY_50),
            text_primary: c(WHITE),
            text_primary_muted: c(PRIMARY_700),
            border_primary: c(PRIMARY_100),
            text_danger: c(DANGER_500),
            text_danger_hover: c(DANGER_600),
            border_danger: a(0xdc2626, 0.32),
            button_fill_base: c(0x1c1917),
            button_text_base: c(0xfafaf9),
            button_hover_base: c(0x0c0a09),
            slider_track: a(BLACK, 0.05),
            scrollbar_thumb: a(BLACK, 0.22),
            scrollbar_track: a(BLACK, 0.06),
            scrollbar_thumb_hover: a(BLACK, 0.32),
            canvas_bg: c(0xebebeb),
            slider_track_hover: a(BLACK, 0.09),
            well: c(0xe2e2e0),
            well_hover: c(0xdcdcda),
            cap: c(0xf4f4f4),
            cap_hover: c(0xf9f9f9),
            cap_active: c(WHITE),
            cap_shadow: a(BLACK, 0.2),
            cap_grip: c(BLACK),
            panel: c(WHITE),
            panel_border: a(BLACK, 0.09),
            curve_mid_line: c(0xb4b4b2),
            curve_guide: c(0xcfcfcc),
            curve_guide_mid: c(0x292524),
            curve_stroke: c(0x292524),
            curve_point_stroke: c(0xe8e8e6),
            vectorscope_bg: c(0x151517),
            vectorscope_guide: a(WHITE, 0.18),
            vectorscope_guide_soft: a(WHITE, 0.12),
            vectorscope_graph: a(WHITE, 0.82),
            vectorscope_center: a(WHITE, 0.7),
            vectorscope_point_stroke: a(WHITE, 0.96),
            vectorscope_srgb_fill: a(WHITE, 0.045),
            vectorscope_srgb_stroke: a(WHITE, 0.36),
        }
    }
}

pub const FONT_SIZE: Pixels = px(13.);
/// Secondary text: counts, tile labels, hints.
pub const FONT_SIZE_SM: Pixels = px(12.);
/// Section labels.
pub const FONT_SIZE_XS: Pixels = px(11.);
/// Height of rows and controls in the library chrome.
pub const CONTROL_HEIGHT: Pixels = px(32.);

/// The UI font family: Inter on every platform, registered from the bytes the
/// app already embeds for text layers.
pub struct UiFont(pub gpui::SharedString);

impl Global for UiFont {}

/// Register the embedded Inter with gpui (once) and return the family name
/// to ask for. The variable font names its family "Inter Variable"; some
/// platform font APIs list it by its legacy name ("Inter Variable Text"), so
/// the name is taken from what gpui actually lists. Falls back to the system
/// UI font if Inter cannot be registered.
pub fn ui_font(cx: &mut App) -> gpui::SharedString {
    if let Some(font) = cx.try_global::<UiFont>() {
        return font.0.clone();
    }
    let registered = cx
        .text_system()
        .add_fonts(vec![std::borrow::Cow::Borrowed(libshade::FALLBACK_FONT_BYTES)]);
    let names = cx.text_system().all_font_names();
    let family = registered.ok().and_then(|()| {
        names
            .iter()
            .find(|name| *name == "Inter Variable")
            .or_else(|| names.iter().find(|name| name.starts_with("Inter Variable")))
            .or_else(|| names.iter().find(|name| *name == "Inter"))
            .cloned()
    });
    let family: gpui::SharedString = match family {
        Some(family) => family.into(),
        None => {
            eprintln!("shade: could not register Inter as the UI font; using the system font");
            ".SystemUIFont".into()
        }
    };
    cx.set_global(UiFont(family.clone()));
    family
}

/// Switch gpui-component to `appearance` and overwrite its palette with the
/// Shade tokens for that mode.
pub fn apply(appearance: WindowAppearance, window: Option<&mut Window>, cx: &mut App) {
    let font = ui_font(cx);
    let mode = ThemeMode::from(appearance);
    let style = if mode.is_dark() {
        Style::dark()
    } else {
        Style::light()
    };
    // `change` reloads the registered base theme, so overrides come after it.
    Theme::change(mode, window, cx);
    Theme::update(cx, |theme| {
        theme.font_family = font;
        theme.font_size = FONT_SIZE;
        theme.radius = radius::SM;
        theme.radius_lg = radius::MD;
        theme.shadow = false;
        // macOS overlay scrollbars: drawn over the content, shown while scrolling, faded out when idle.
        theme.scrollbar_mode = ScrollbarMode::Scrolling;

        let t = &mut theme.colors;
        t.background = style.surface_background;
        t.foreground = style.text;
        t.border = style.border;
        t.input = style.border;
        t.ring = style.border_active;
        t.caret = style.text;
        t.selection = style.surface_primary.opacity(0.4);
        t.muted = style.surface;
        t.muted_foreground = style.text_muted;
        t.accent = style.surface_hover;
        t.accent_foreground = style.text;
        t.popover = style.surface_backdrop;
        t.popover_foreground = style.text;
        t.overlay = style.surface_background.opacity(0.5);

        t.primary = style.surface_primary;
        t.primary_hover = c(palette::PRIMARY_100);
        t.primary_active = c(palette::PRIMARY_700);
        t.primary_foreground = style.text_primary;
        t.secondary = style.surface;
        t.secondary_hover = style.surface_hover;
        t.secondary_active = style.surface_active;
        t.secondary_foreground = style.text;
        t.danger = c(palette::DANGER_500);
        t.danger_hover = c(palette::DANGER_600);
        t.danger_active = c(palette::DANGER_600);
        t.danger_foreground = c(palette::WHITE);

        // Toolbar buttons: secondary = muted text on subtle surface,
        // primary = the inverted "button-*-base" fill.
        t.button = style.surface;
        t.button_hover = style.surface_hover;
        t.button_active = style.surface_active;
        t.button_foreground = style.text_muted;
        t.button_primary = style.button_fill_base;
        t.button_primary_hover = style.button_hover_base;
        t.button_primary_active = style.button_hover_base;
        t.button_primary_foreground = style.button_text_base;
        t.button_secondary = style.surface;
        t.button_secondary_hover = style.surface_hover;
        t.button_secondary_active = style.surface_active;
        t.button_secondary_foreground = style.text;
        t.button_danger = t.danger;
        t.button_danger_hover = t.danger_hover;
        t.button_danger_active = t.danger_active;
        t.button_danger_foreground = t.danger_foreground;

        t.title_bar = style.surface_header;
        t.title_bar_border = style.border;
        t.status_bar = style.surface_header;
        t.status_bar_border = style.border;
        t.sidebar = style.surface_header;
        t.sidebar_border = style.border;
        t.sidebar_foreground = style.text;

        t.list = style.surface_background;
        t.list_hover = style.surface_hover;
        t.list_active = style.surface_active;
        t.list_active_border = style.border_primary;

        t.slider_bar = style.text.opacity(0.65);
        t.slider_thumb = style.surface_handle;
        t.scrollbar = style.scrollbar_track;
        t.scrollbar_thumb = style.scrollbar_thumb;
        t.scrollbar_thumb_hover = style.scrollbar_thumb_hover;
        t.skeleton = style.surface_item;
        t.window_border = style.border;
    });
    cx.set_global(style);
}
