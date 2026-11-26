//! Library screen (after iOS Photos): on black, an edge-to-edge grid of
//! square tiles (each showing its whole photo) grouped by month, newest first
//! like the desktop grid. It runs under the status bar, with the library name
//! as a large title over a fading scrim. Tapping the title switches libraries;
//! tapping a photo opens it in the editor. The grid scrolls with touch pans
//! (GPUI turns them into scroll events). The open photo stays open when going
//! back from the editor: it sits minimized in a bar at the bottom, and
//! tapping the bar brings the editor back.

use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::press::{press_highlight, round_press_highlight};
use gpui::{
    canvas, div, ease_out_quint, img, linear_color_stop, linear_gradient, point,
    prelude::*, px, quadratic, size, Animation, AnimationExt, AnyElement, App, Bounds,
    ClickEvent, Context, DispatchPhase, Edges, Entity, HitboxBehavior, Hsla,
    LongPressEvent, MouseUpEvent, ObjectFit, PinchEvent, Pixels, ScrollEvent,
    ScrollDelta, ScrollSource, SharedString, Size, Subscription, Task, TouchDragEvent, TouchPhase,
    Window,
};
use gpui_component::input::{Input, InputState};
use gpui_component::progress::Progress as ProgressBar;
use gpui_component::rating::Rating;
use gpui_component::spinner::Spinner;
use gpui_component::Sizable;
use gpui_component::{v_virtual_list, Icon, IconName, VirtualListScrollHandle};
use shade_app::media::MediaGridRow;
use shade_gpui::media::{
    library_icon, library_indicator, LibraryAction, Thumbnail, GRID_GAP,
};
use shade_gpui::s3_inputs::S3Inputs;
use shade_gpui::store::{Document, Store};

use shade_gpui::theme::{self, palette, Style};
use shade_gpui::transition::{ease_in_out_cubic, ease_out_cubic};

/// Shown for an empty library.
#[cfg(not(target_os = "android"))]
pub const EMPTY_LIBRARY: &str = "No photos yet. Add some in the Files app.";
#[cfg(target_os = "android")]
pub const EMPTY_LIBRARY: &str = "No photos yet.";
/// Smallest photo side at each zoom step, from the most photos per row to one
/// per row on a phone; more columns are added as the screen gets wider.
/// Pinching steps through them.
pub const GRID_TILES: [f32; 6] = [44., 64., 90., 120., 190., 400.];
/// The step the library opens at (three columns on a phone).
pub const DEFAULT_GRID_TILE: usize = 0;
/// How far fingers must pinch (as a scale) to step the zoom once.
pub const PINCH_STEP: f32 = 1.25;
/// Height of a month header row.
pub const MONTH_HEIGHT: f32 = 64.;
/// Space below a month heading's text.
pub const MONTH_PADDING_BOTTOM: f32 = 12.;
/// Distance from a month row's top to its text, over which a heading fades
/// out as it scrolls under the title, so it is gone before it overlaps it.
pub const MONTH_FADE: f32 = 28.;
/// Height of the title block below the status bar.
pub const TITLE_HEIGHT: f32 = 88.;
/// Where the header's content starts and ends, from the screen edges: on
/// Android in line with the status bar's content (Pixel), elsewhere close to
/// the edge like iOS Photos.
#[cfg(target_os = "android")]
pub const HEADER_START: f32 = 36.;
#[cfg(target_os = "android")]
pub const HEADER_END: f32 = 31.;
#[cfg(not(target_os = "android"))]
pub const HEADER_START: f32 = 20.;
#[cfg(not(target_os = "android"))]
pub const HEADER_END: f32 = 16.;
/// Padding inside the title button, which keeps its text clear of the edge of
/// its pressed state; the button sits that far before `HEADER_START`.
pub const TITLE_PADDING: f32 = 12.;
/// Side of the round buttons in the header.
pub const ROUND_BUTTON_SIZE: f32 = 40.;
/// Menu rows are sized for a finger.
pub const MENU_ROW_HEIGHT: f32 = 52.;
pub const MENU_WIDTH: f32 = 290.;
/// Offset of the menu panel below the status bar (just under the count).
pub const MENU_TOP: f32 = 84.;
/// Stars in a photo's menu: their tap targets and the stars drawn in them.
pub const STAR_TARGET: f32 = 44.;
pub const STAR_SIZE: f32 = 22.;
/// Space between a lifted photo and its menu.
pub const MENU_GAP: f32 = 12.;
/// GPUI's long press delay (`GestureTuning::long_press_duration`): a pressed
/// photo grows until then.
pub const LONG_PRESS: Duration = Duration::from_millis(500);
/// How long a touch rests on a photo before it shows as pressed.
pub const PRESS_DELAY: Duration = Duration::from_millis(150);
/// How much a pressed photo grows until the long press is recognized.
pub const PRESS_GROWTH: f32 = 0.04;
/// Darkening of a pressed photo.
pub const PRESSED_DIM: f32 = 0.2;
/// Scale of a photo lifted with its menu, how long lifting takes and the
/// rounding of its corners once lifted.
pub const LIFT_SCALE: f32 = 1.08;
pub const LIFT_DURATION: Duration = Duration::from_millis(220);
pub const LIFT_RADIUS: f32 = 10.;
/// How far a menu slides down while it appears.
pub const MENU_SLIDE: f32 = 12.;
pub const MENU_OPEN_DURATION: Duration = Duration::from_millis(240);
/// The minimized editor: a bar floating above the bottom edge.
pub const MINIMIZED_HEIGHT: f32 = 64.;
pub const MINIMIZED_MARGIN: f32 = 12.;
pub const MINIMIZED_RADIUS: f32 = 16.;
/// Side of the photo in the bar (centered vertically).
pub const MINIMIZED_THUMB: f32 = 48.;
pub const MENU_CLOSE_DURATION: Duration = Duration::from_millis(160);
/// Finger travel down from the top of the grid that triggers a refresh.
pub const PULL_THRESHOLD: f32 = 96.;
/// Farthest the finger is followed.
pub const PULL_LIMIT: f32 = 200.;
/// The grid moves this much of the finger's travel: it resists the pull.
pub const PULL_RESISTANCE: f32 = 0.55;
/// How far the grid stays down while the refresh runs, its indicator in the gap.
pub const PULL_HOLD: f32 = 60.;
pub const PULL_INDICATOR_HEIGHT: f32 = 36.;
/// How long the grid takes to settle after the finger lifts.
pub const PULL_SETTLE_DURATION: Duration = Duration::from_millis(280);

/// The grid easing from one pull offset to another after the finger lifted.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settle {
    pub from: f32,
    pub to: f32,
    pub since: Instant,
}

impl Settle {
    pub fn new(from: f32, to: f32) -> Self {
        Self {
            from,
            to,
            since: Instant::now(),
        }
    }

    /// The offset now, and whether it has arrived.
    pub fn frame(&self) -> (f32, bool) {
        let t = (self.since.elapsed().as_secs_f32() / PULL_SETTLE_DURATION.as_secs_f32())
            .min(1.);
        (self.from + (self.to - self.from) * ease_out_cubic(t), t >= 1.)
    }
}

pub struct LibraryScreen {
    pub store: Entity<Store>,
    pub scroll: VirtualListScrollHandle,
    /// Thumbnails of the rows the grid rendered last; committed to the store
    /// after the frame (see `grid`).
    pub rendered_thumbnails: Vec<String>,
    /// The header menu that is open (or closing).
    pub menu: Option<HeaderMenu>,
    /// Removes the menu once its close animation has played.
    pub menu_closing: Option<Task<()>>,
    /// The editor is being brought back from the minimized bar (it grows out
    /// of the bar rather than zooming in); cleared once that switch ends.
    pub restoring: bool,
    /// Index into [`GRID_TILES`].
    pub tile: usize,
    /// Scale pinched since the last zoom step.
    pub pinch_scale: f32,
    /// Photo (displayed position) to keep in place across a zoom step, with
    /// the screen y its row's top had; applied once the grid has re-flowed.
    pub anchor: Option<(usize, f32)>,
    /// The photo under a finger, or lifted with its menu.
    pub press: Option<Press>,
    /// Left edge of the grid on screen (the left inset), as last rendered.
    pub grid_left: f32,
    /// Inputs of the S3 library sheet while the store has a draft open.
    pub s3: Option<S3Inputs>,
    /// Downward pull past the top of the grid while a finger pans it; `None`
    /// between pans (fling momentum after the release does not pull).
    pub pull: Option<f32>,
    /// A pull was released and its library refresh is still running.
    pub refreshing: bool,
    /// The grid easing back (or to [`PULL_HOLD`]) after a pull.
    pub settle: Option<Settle>,
    pub _subscriptions: Vec<Subscription>,
}

/// A photo being pressed: pressed (growing slowly), lifted while its menu is
/// open, dropping back as the menu closes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Press {
    pub position: usize,
    /// The photo's tile on screen.
    pub tile: Bounds<Pixels>,
    pub stage: PressStage,
    /// When `stage` began.
    pub since: Instant,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PressStage {
    Pressing,
    Lifted,
    Dropping,
}

impl Press {
    pub fn new(position: usize, tile: Bounds<Pixels>) -> Self {
        Self {
            position,
            tile,
            stage: PressStage::Pressing,
            since: Instant::now(),
        }
    }

    pub fn advance(&mut self, stage: PressStage) {
        self.stage = stage;
        self.since = Instant::now();
    }

    /// Whether the photo shows as pressed yet: only once a touch has rested
    /// on it for [`PRESS_DELAY`], so taps, pans and pinches pass without it.
    pub fn visible(&self) -> bool {
        self.stage != PressStage::Pressing || self.since.elapsed() >= PRESS_DELAY
    }

    /// The photo's scale, how far it is lifted (0..=1: corners, shadow) and
    /// whether the current stage has played out.
    pub fn frame(&self) -> (f32, f32, bool) {
        let elapsed = self.since.elapsed().as_secs_f32();
        let pressed = 1. + PRESS_GROWTH;
        match self.stage {
            PressStage::Pressing => {
                let delay = PRESS_DELAY.as_secs_f32();
                let t = ((elapsed - delay) / (LONG_PRESS.as_secs_f32() - delay))
                    .clamp(0., 1.);
                (1. + PRESS_GROWTH * t, 0., t >= 1.)
            }
            PressStage::Lifted => {
                let t = (elapsed / LIFT_DURATION.as_secs_f32()).min(1.);
                let e = ease_out_cubic(t);
                (pressed + (LIFT_SCALE - pressed) * e, e, t >= 1.)
            }
            PressStage::Dropping => {
                let t = (elapsed / MENU_CLOSE_DURATION.as_secs_f32()).min(1.);
                let e = ease_in_out_cubic(t);
                (LIFT_SCALE + (1. - LIFT_SCALE) * e, 1. - e, t >= 1.)
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum HeaderMenu {
    Libraries,
    Actions,
    /// A photo's menu (displayed position), next to the lifted photo that
    /// spans `top` to `bottom` on screen.
    Photo {
        position: usize,
        top: f32,
        bottom: f32,
    },
}

impl LibraryScreen {
    pub fn new(
        store: Entity<Store>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![cx.observe_in(&store, window, |this, store, window, cx| {
            this.sync_s3(window, cx);
            if this.refreshing && !store.read(cx).media.busy {
                this.refreshing = false;
                this.settle = Some(Settle::new(this.pull_shift(), 0.));
                cx.notify();
            }
        })];
        Self {
            store,
            scroll: VirtualListScrollHandle::new(),
            rendered_thumbnails: Vec::new(),
            menu: None,
            menu_closing: None,
            restoring: false,
            tile: DEFAULT_GRID_TILE,
            pinch_scale: 1.,
            anchor: None,
            press: None,
            grid_left: 0.,
            s3: None,
            pull: None,
            refreshing: false,
            settle: None,
            _subscriptions: subscriptions,
        }
    }

    /// Follow the store: create the S3 sheet's inputs when a draft opens
    /// (focusing the name, which brings up the keyboard), drop them when it closes.
    pub fn sync_s3(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let draft = self.store.read(cx).media.s3_draft.as_ref();
        match (draft.map(|draft| draft.params.clone()), self.s3.is_some()) {
            (Some(params), false) => {
                let inputs = S3Inputs::new(&params, window, cx);
                inputs.name.update(cx, |input, cx| input.focus(window, cx));
                self.s3 = Some(inputs);
                cx.notify();
            }
            (None, true) => {
                self.s3 = None;
                cx.notify();
            }
            _ => {}
        }
    }

    pub fn submit_s3(&mut self, cx: &mut Context<Self>) {
        let params = self.s3.as_ref().expect("S3 sheet is open").params(cx);
        self.store.update(cx, |s, cx| s.submit_s3_form(params, cx));
    }

    /// A pinch over the grid: spreading fingers enlarge the photos one step
    /// per [`PINCH_STEP`], pinching them together fits more per row.
    pub fn pinch(
        &mut self,
        event: &PinchEvent,
        header_bottom: f32,
        cx: &mut Context<Self>,
    ) {
        if event.phase == TouchPhase::Started {
            self.pinch_scale = 1.;
            // The first finger's touch ended in the pinch: it presses nothing.
            self.touch_released(cx);
        }
        self.pinch_scale *= 1. + event.delta;
        let step = match self.pinch_scale {
            scale if scale > PINCH_STEP && self.tile + 1 < GRID_TILES.len() => 1,
            scale if scale < 1. / PINCH_STEP && self.tile > 0 => -1,
            _ => return,
        };
        self.pinch_scale = 1.;
        let state = self.store.read(cx);
        let offset = self.content_offset();
        self.anchor =
            grid_item_at(state, event.position, self.grid_left, header_bottom, offset)
                .map(|(position, tile)| (position, f32::from(tile.top())));
        self.tile = self.tile.saturating_add_signed(step);
        cx.notify();
    }

    /// A finger came down at `at`: the photo there shows as pressed and
    /// slowly grows until the press becomes a long press, a tap or a pan.
    pub fn touch_down(
        &mut self,
        at: gpui::Point<Pixels>,
        header_bottom: f32,
        cx: &mut Context<Self>,
    ) {
        if self.menu.is_some() {
            return;
        }
        let state = self.store.read(cx);
        let offset = self.content_offset();
        self.press = grid_item_at(state, at, self.grid_left, header_bottom, offset)
            .map(|(position, tile)| Press::new(position, tile));
        cx.notify();
    }

    /// The touch became a tap or a pan: the pressed photo lets go.
    pub fn touch_released(&mut self, cx: &mut Context<Self>) {
        if self
            .press
            .is_some_and(|press| press.stage == PressStage::Pressing)
        {
            self.press = None;
            cx.notify();
        }
    }

    /// A touch pan of the grid (after the grid has scrolled by it): pulling
    /// down at the top builds up a pull; releasing it past
    /// [`PULL_THRESHOLD`] refreshes the library.
    pub fn pan(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if event.source != ScrollSource::Touch {
            return;
        }
        let ScrollDelta::Pixels(delta) = event.delta else {
            return;
        };
        let handle = self.scroll.base_handle();
        let at_top = handle.offset().y >= px(0.);
        match (event.touch_phase, self.pull) {
            (TouchPhase::Started, _) => {
                // Catch the grid where it is, also while it settles or holds.
                self.pull = Some(self.pull_shift() / PULL_RESISTANCE);
                self.settle = None;
                self.add_pull(f32::from(delta.y), at_top);
            }
            (TouchPhase::Moved, Some(_)) => self.add_pull(f32::from(delta.y), at_top),
            (TouchPhase::Ended | TouchPhase::Cancelled, Some(pull)) => {
                let shift = self.pull_shift();
                self.pull = None;
                let state = self.store.read(cx);
                let can_refresh = !state.media.busy
                    && state
                        .active_library_entry()
                        .is_some_and(|library| library.can_refresh());
                if !self.refreshing
                    && event.touch_phase == TouchPhase::Ended
                    && pull >= PULL_THRESHOLD
                    && can_refresh
                {
                    self.refreshing = true;
                    self.store.update(cx, |s, cx| s.refresh_active_library(cx));
                }
                let rest = match self.refreshing {
                    true => PULL_HOLD,
                    false => 0.,
                };
                self.settle = Some(Settle::new(shift, rest));
            }
            _ => return,
        }
        cx.notify();
    }

    /// Follow the finger by `dy` while the grid is at its top; once pulling,
    /// moving back up shrinks the pull instead of scrolling the grid.
    pub fn add_pull(&mut self, dy: f32, at_top: bool) {
        let pull = self.pull.expect("pulling during a pan");
        if pull == 0. && !at_top {
            return;
        }
        if pull > 0. {
            self.scroll
                .base_handle()
                .set_offset(gpui::point(px(0.), px(0.)));
        }
        self.pull = Some((pull + dy).clamp(0., PULL_LIMIT));
    }

    /// How far the grid is pushed down by a pull: following the finger, then
    /// settling after it lifts.
    pub fn pull_shift(&self) -> f32 {
        match (self.pull, self.settle) {
            (Some(pull), _) => pull * PULL_RESISTANCE,
            (None, Some(settle)) => settle.frame().0,
            (None, None) => 0.,
        }
    }

    /// Scroll offset of the grid content as on screen: scrolled, then pulled.
    pub fn content_offset(&self) -> f32 {
        f32::from(self.scroll.base_handle().offset().y) + self.pull_shift()
    }

    /// A long press at `at`: the photo there lifts and its menu opens next to
    /// it. Returns whether a photo was hit (and so the press is the screen's
    /// to claim).
    pub fn long_press(
        &mut self,
        at: gpui::Point<Pixels>,
        header_bottom: f32,
        cx: &mut Context<Self>,
    ) -> bool {
        let state = self.store.read(cx);
        let offset = self.content_offset();
        let Some((position, tile)) =
            grid_item_at(state, at, self.grid_left, header_bottom, offset)
        else {
            return false;
        };
        let mut press = Press::new(position, tile);
        press.advance(PressStage::Lifted);
        self.press = Some(press);
        let lifted = f32::from(tile.size.height) * LIFT_SCALE / 2.;
        let center = f32::from(tile.center().y);
        self.set_menu(
            Some(HeaderMenu::Photo {
                position,
                top: center - lifted,
                bottom: center + lifted,
            }),
            cx,
        );
        true
    }

    /// Scroll so the [`Self::anchor`] photo's row is back where it was, once
    /// the grid has re-flowed for the current tile size.
    pub fn apply_anchor(&mut self, state: &Store, header_bottom: f32) {
        if state.media.min_tile != GRID_TILES[self.tile] {
            return;
        }
        let Some((position, screen_top)) = self.anchor.take() else {
            return;
        };
        let mut content_top = 0.;
        for (row, kind) in state.media.rows.iter().enumerate() {
            if matches!(kind, MediaGridRow::Items(items) if items.contains(&position)) {
                break;
            }
            content_top += row_height(state, row);
        }
        let offset = (screen_top - header_bottom - content_top).min(0.);
        self.scroll
            .base_handle()
            .set_offset(gpui::point(px(0.), px(offset)));
    }

    /// Opens `menu`, or with `None` plays the close animation and then
    /// removes the menu. Opening again while closing cancels the removal.
    pub fn set_menu(&mut self, menu: Option<HeaderMenu>, cx: &mut Context<Self>) {
        match menu {
            Some(_) => {
                self.menu = menu;
                self.menu_closing = None;
            }
            None => {
                assert!(self.menu.is_some(), "closing a menu that is not open");
                if let Some(press) = &mut self.press {
                    press.advance(PressStage::Dropping);
                }
                self.menu_closing = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(MENU_CLOSE_DURATION).await;
                    // The screen may be gone; nothing to remove then.
                    let _ = this.update(cx, |this, cx| {
                        this.menu = None;
                        this.menu_closing = None;
                        cx.notify();
                    });
                }));
            }
        }
        cx.notify();
    }
}

/// Pull-to-refresh indicator in the gap a pull opens between the header and
/// the rows (`shift` high): it grows in with the gap, its arrow turning, and
/// brightens once letting go would refresh (`armed`); a spinner while the
/// refresh runs. Nothing without a gap.
pub fn pull_indicator(
    shift: f32,
    armed: bool,
    refreshing: bool,
    header_bottom: f32,
    style: &Style,
) -> Option<AnyElement> {
    if shift <= 0. {
        return None;
    }
    let progress = (shift / (PULL_THRESHOLD * PULL_RESISTANCE)).min(1.);
    // Centered in the gap; while the gap is smaller than the badge it peeks
    // out from under the header.
    let top = header_bottom + (shift - PULL_INDICATOR_HEIGHT) / 2.;
    let armed = armed || refreshing;
    let icon_color = match armed {
        true => style.text,
        false => style.text_muted,
    };
    let content = match refreshing {
        true => Spinner::new().color(icon_color).into_any_element(),
        false => Icon::new(IconName::RefreshCw)
            .text_color(icon_color)
            .transform(gpui::Transformation::rotate(gpui::percentage(
                progress * 0.75,
            )))
            .into_any_element(),
    };
    Some(
        div()
            .absolute()
            .top(px(top))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .size(px(PULL_INDICATOR_HEIGHT))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(style.panel)
                    .border_1()
                    .border_color(gpui::white().opacity(0.08))
                    .shadow_lg()
                    .opacity(progress)
                    .child(content),
            )
            .into_any_element(),
    )
}

/// Where the minimized editor bar sits in a window of `size`.
pub fn minimized_bounds(size: Size<Pixels>, insets: Edges<Pixels>) -> Bounds<Pixels> {
    let margin = px(MINIMIZED_MARGIN);
    let bottom = insets.bottom.max(margin);
    Bounds::new(
        point(
            insets.left + margin,
            size.height - bottom - px(MINIMIZED_HEIGHT),
        ),
        gpui::size(
            size.width - insets.left - insets.right - margin * 2.,
            px(MINIMIZED_HEIGHT),
        ),
    )
}

/// Height of the header (status bar plus title); the grid starts below it and
/// scrolls under it.
pub fn header_height(top_inset: Pixels) -> Pixels {
    top_inset + px(TITLE_HEIGHT)
}

/// Opacity of a month heading whose row top is at screen y `top`: it fades
/// out over [`MONTH_FADE`] as it scrolls under the header ending at
/// `header_bottom`.
pub fn heading_opacity(top: f32, header_bottom: f32) -> f32 {
    ((top - (header_bottom - MONTH_FADE)) / MONTH_FADE).clamp(0., 1.)
}

/// The photo (displayed position) under window point `at`, with its tile's
/// bounds on screen; for a month heading, the first photo below it. The grid
/// starts at `left` and below `header_bottom`, scrolled by `offset`.
pub fn grid_item_at(
    state: &Store,
    at: gpui::Point<Pixels>,
    left: f32,
    header_bottom: f32,
    offset: f32,
) -> Option<(usize, Bounds<Pixels>)> {
    let side = state.tile_width();
    let tile = |items: &std::ops::Range<usize>, position: usize, top: f32| {
        let column = (position - items.start) as f32;
        let origin = point(px(left + column * (side + GRID_GAP)), px(top));
        (position, Bounds::new(origin, size(px(side), px(side))))
    };
    let y = f32::from(at.y);
    let mut top = header_bottom + offset;
    let mut rows = state.media.rows.iter().enumerate().peekable();
    while let Some((row, kind)) = rows.next() {
        let bottom = top + row_height(state, row);
        let hit = y < bottom || rows.peek().is_none();
        match kind {
            MediaGridRow::Items(items) if hit => {
                let column =
                    ((f32::from(at.x) - left) / (side + GRID_GAP)).max(0.) as usize;
                return Some(tile(items, (items.start + column).min(items.end - 1), top));
            }
            MediaGridRow::Month(_) if hit => {
                if let Some((_, MediaGridRow::Items(items))) = rows.peek() {
                    return Some(tile(items, items.start, bottom));
                }
            }
            _ => {}
        }
        top = bottom;
    }
    None
}

/// Height of grid row `row`, including the gap below photo rows.
pub fn row_height(state: &Store, row: usize) -> f32 {
    match state.media.rows[row] {
        MediaGridRow::Month(_) => MONTH_HEIGHT,
        MediaGridRow::Items(_) => state.tile_width() + GRID_GAP,
    }
}

/// The library `id`'s display name, or the id itself when it is not listed.
pub fn library_name(state: &Store, id: &str) -> String {
    state
        .libraries
        .iter()
        .find(|library| library.id == id)
        .map_or_else(|| id.to_string(), |library| library.name.clone())
}

/// "just now", "12s ago", "3m ago" or "2h ago".
pub fn synced_ago(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    match seconds {
        0..=9 => "just now".to_string(),
        10..=59 => format!("{seconds}s ago"),
        60..=3599 => format!("{}m ago", seconds / 60),
        _ => format!("{}h ago", seconds / 3600),
    }
}

/// What to show next to the photo count: the running sync, a failure, or when
/// the last sync succeeded. The second value marks a failure.
pub fn sync_status(state: &Store) -> Option<(SharedString, bool)> {
    // Keep a failure visible while the scheduler retries, rather than
    // flickering to "Syncing…" every 30 s.
    if !state.media.sync_errors.is_empty() {
        return Some((SharedString::from("Sync failed"), true));
    }
    if state.media.sync.is_some() || state.media.sync_library.is_some() {
        return Some((SharedString::from("Syncing…"), false));
    }
    let last = state.media.last_sync_success?;
    Some((
        SharedString::from(format!("Synced {}", synced_ago(last.elapsed()))),
        false,
    ))
}

/// The failure to show: the active library's, else any library's.
fn sync_failure(state: &Store) -> Option<(&String, &String)> {
    state
        .active_library
        .as_deref()
        .and_then(|id| state.media.sync_errors.get_key_value(id))
        .or_else(|| state.media.sync_errors.iter().next())
}

/// A floating card at `bottom` while a library syncs or fails: what is
/// syncing, the file being transferred and a progress bar. A paired device
/// pulling this phone's pictures has no file progress, so its bar slides.
pub fn sync_card(state: &Store, bottom: Pixels, style: &Style) -> Option<AnyElement> {
    let (title, detail, counts, failed, note) = match &state.media.sync {
        Some(progress) => (
            progress.label.clone(),
            progress.current_name.clone(),
            Some((progress.completed, progress.total)),
            false,
            None,
        ),
        None if !state.media.sync_errors.is_empty() => {
            let (id, error) = sync_failure(state).expect("errors are not empty");
            (
                SharedString::from("Sync failed"),
                Some(SharedString::from(format!(
                    "{}: {error}",
                    library_name(state, id)
                ))),
                None,
                true,
                Some("Retrying automatically"),
            )
        }
        None if state.media.sync_library.is_some() => {
            let id = state
                .media
                .sync_library
                .as_deref()
                .expect("checked just above");
            (
                SharedString::from(format!("Syncing {}", library_name(state, id))),
                Some(SharedString::from("Looking for changes")),
                None,
                false,
                None,
            )
        }
        None if state.media.serving_peer => (
            SharedString::from("Sending pictures"),
            Some(SharedString::from(
                "A paired device is syncing your library",
            )),
            None,
            false,
            None,
        ),
        None => return None,
    };
    let known = counts.is_some_and(|(_, total)| total > 0);
    let percent = counts.map_or(0., |(completed, total)| {
        completed as f32 / total as f32 * 100.
    });
    let count = counts.map(|(completed, total)| format!("{completed} of {total}"));
    Some(
        div()
            .absolute()
            .left(px(MINIMIZED_MARGIN))
            .right(px(MINIMIZED_MARGIN))
            .bottom(bottom)
            .occlude()
            .rounded(px(MINIMIZED_RADIUS))
            .border_1()
            .border_color(gpui::white().opacity(0.08))
            .bg(style.panel)
            .shadow_lg()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(match failed {
                        true => Icon::new(IconName::TriangleAlert)
                            .text_color(style.text_danger)
                            .into_any_element(),
                        false => Spinner::new()
                            .color(theme::c(theme::ACCENT))
                            .into_any_element(),
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(style.text)
                            .child(title),
                    )
                    .children(count.map(|count| {
                        div().text_sm().text_color(style.text_faint).child(count)
                    })),
            )
            .children(detail.map(|detail| {
                div()
                    .truncate()
                    .text_sm()
                    .text_color(style.text_muted)
                    .child(detail)
            }))
            .children(note.map(|note| {
                div().text_sm().text_color(style.text_faint).child(note)
            }))
            .when(!failed, |card| {
                card.child(
                    ProgressBar::new("library-sync")
                        .color(theme::c(theme::ACCENT))
                        .loading(!known)
                        .value(percent)
                        .xsmall(),
                )
            })
            .into_any_element(),
    )
}

impl Render for LibraryScreen {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let insets = window.insets().effective();
        let header_bottom = f32::from(header_height(insets.top));
        self.grid_left = f32::from(insets.left);
        let press = self.press.map(|press| (press, press.frame()));
        match press {
            Some((press, (_, _, true))) if press.stage == PressStage::Dropping => {
                self.press = None
            }
            Some((_, (_, _, false))) => window.request_animation_frame(),
            _ => {}
        }
        match self.settle.map(|settle| (settle, settle.frame().1)) {
            Some((settle, true)) if settle.to == 0. => self.settle = None,
            Some((_, false)) => window.request_animation_frame(),
            _ => {}
        }
        let store = self.store.clone();
        self.apply_anchor(store.read(cx), header_bottom);
        let state = store.read(cx);
        let style = *cx.global::<Style>();
        let width_sink = self.store.clone();
        let screen = cx.entity();
        let tile = GRID_TILES[self.tile];
        // Room for the last row above the minimized editor.
        let grid_bottom = match state.document {
            Some(_) => {
                window.viewport_size().height
                    - minimized_bounds(window.viewport_size(), insets).top()
                    + px(MINIMIZED_MARGIN)
            }
            None => insets.bottom,
        };
        // The sync card floats above the minimized editor, or just above the
        // bottom edge.
        let sync_bottom = match state.document {
            Some(_) => grid_bottom,
            None => insets.bottom.max(px(MINIMIZED_MARGIN)) + px(MINIMIZED_MARGIN),
        };
        div()
            .relative()
            .size_full()
            .bg(gpui::black())
            .pl(insets.left)
            .pr(insets.right)
            .on_pinch(cx.listener(move |this, event: &PinchEvent, _, cx| {
                this.pinch(event, header_bottom, cx)
            }))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        // Deferred: re-flowing the rows mid-frame would desync them
                        // from the list's row sizes computed in this frame's render.
                        let width = f32::from(bounds.size.width);
                        let sink = width_sink.clone();
                        cx.defer(move |cx| {
                            sink.update(cx, |s, cx| s.set_grid_size(width, tile, cx))
                        });
                        // Behind everything: the header and menus block it.
                        window.insert_hitbox(bounds, HitboxBehavior::Normal)
                    },
                    move |_, hitbox, window, _| {
                        // Every touch is offered as a drag when it starts; left
                        // unclaimed, it still becomes a tap, pan or long press.
                        let (down, area) = (screen.clone(), hitbox.clone());
                        window.on_mouse_event(
                            move |event: &TouchDragEvent, phase, window, cx| {
                                if phase == DispatchPhase::Bubble
                                    && event.phase == TouchPhase::Started
                                    && area.is_hovered(window)
                                {
                                    down.update(cx, |this, cx| {
                                        this.touch_down(
                                            event.start_position,
                                            header_bottom,
                                            cx,
                                        )
                                    });
                                }
                            },
                        );
                        let release = screen.clone();
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                release.update(cx, |this, cx| this.touch_released(cx));
                            }
                        });
                        let release = screen.clone();
                        // Painted before the grid, so the grid has scrolled by
                        // the time this bubbles here.
                        window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                release.update(cx, |this, cx| {
                                    this.touch_released(cx);
                                    this.pan(event, cx);
                                });
                            }
                        });
                        let screen = screen.clone();
                        window.on_mouse_event(
                            move |event: &LongPressEvent, phase, window, cx| {
                                if phase != DispatchPhase::Bubble
                                    || event.phase != TouchPhase::Started
                                    || !hitbox.is_hovered(window)
                                {
                                    return;
                                }
                                let hit = screen.update(cx, |this, cx| {
                                    this.long_press(
                                        event.start_position,
                                        header_bottom,
                                        cx,
                                    )
                                });
                                if hit {
                                    // Claimed: the press does not also tap the photo.
                                    window.prevent_default();
                                }
                            },
                        );
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(grid(self, state, &style, insets.top, grid_bottom, cx))
            // Pressed, the photo grows in place under the header; lifted, it
            // sits over the menu's backdrop.
            .children(
                press
                    .filter(|(press, _)| press.visible())
                    .filter(|_| !matches!(self.menu, Some(HeaderMenu::Photo { .. })))
                    .map(|(press, frame)| lifted_photo(state, &press, frame, &style)),
            )
            .children(pull_indicator(
                self.pull_shift(),
                self.pull.is_some_and(|pull| pull >= PULL_THRESHOLD),
                self.refreshing,
                header_bottom,
                &style,
            ))
            .child(header(&cx.entity(), state, insets.top))
            .children(state.document.as_ref().map(|document| {
                let bounds = minimized_bounds(window.viewport_size(), insets);
                minimized_bar(&cx.entity(), document, state, bounds, &style)
            }))
            .children(sync_card(state, sync_bottom, &style))
            .children(self.menu.map(|menu| {
                let rows = match menu {
                    HeaderMenu::Libraries => library_rows(state),
                    HeaderMenu::Actions => action_rows(state),
                    HeaderMenu::Photo { position, .. } => photo_rows(state, position),
                };
                let open = self.menu_closing.is_none();
                let size = window.viewport_size();
                let lifted = press
                    .filter(|_| matches!(menu, HeaderMenu::Photo { .. }))
                    .map(|(press, frame)| lifted_photo(state, &press, frame, &style));
                menu_overlay(
                    &cx.entity(),
                    menu,
                    open,
                    rows,
                    lifted,
                    insets.top,
                    size,
                    &style,
                )
            }))
            .when(state.media.device_dialog, |screen| {
                screen.child(device_sheet(&self.store, state, insets.bottom, &style))
            })
            .children(self.s3.as_ref().map(|inputs| {
                let editing = state
                    .media
                    .s3_draft
                    .as_ref()
                    .is_some_and(|draft| draft.library_id.is_some());
                let max_height = window.viewport_size().height - insets.top;
                s3_sheet(
                    &cx.entity(),
                    &self.store,
                    inputs,
                    editing,
                    state.media.busy,
                    insets.bottom,
                    max_height,
                    &style,
                )
            }))
    }
}

pub fn grid(
    screen: &LibraryScreen,
    state: &Store,
    style: &Style,
    top_inset: Pixels,
    bottom_inset: Pixels,
    cx: &Context<LibraryScreen>,
) -> AnyElement {
    if state.media.displayed.is_empty() {
        return div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(style.text_muted)
            .child(EMPTY_LIBRARY)
            .into_any_element();
    }
    let sizes: Rc<Vec<_>> = Rc::new(
        (0..state.media.rows.len())
            .map(|row| size(px(0.), px(row_height(state, row))))
            .collect(),
    );
    v_virtual_list(
        cx.entity(),
        "media-grid",
        sizes,
        move |this, range, _, cx| {
            let store = this.store.clone();
            let state = store.read(cx);
            let style = *cx.global::<Style>();
            let tile = state.tile_width();
            let mut visible = Vec::new();
            // Screen y of each row's top: the list starts below the header and
            // is scrolled by `offset` (negative).
            let header_bottom = f32::from(header_height(top_inset));
            let offset = this.content_offset();
            let mut top = header_bottom
                + offset
                + (0..range.start)
                    .map(|row| row_height(state, row))
                    .sum::<f32>();
            let rows: Vec<_> = range
                .map(|row| {
                    let row_top = top;
                    top += row_height(state, row);
                    (row, row_top)
                })
                .map(|(row, row_top)| match &state.media.rows[row] {
                    MediaGridRow::Month(_) => div()
                        .h(px(MONTH_HEIGHT))
                        .px_3()
                        .flex()
                        .items_end()
                        .pb(px(MONTH_PADDING_BOTTOM))
                        .opacity(heading_opacity(row_top, header_bottom))
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(gpui::white())
                        .child(state.media.row_labels[&row].clone())
                        .into_any_element(),
                    MediaGridRow::Items(positions) => div()
                        .flex()
                        .gap(px(GRID_GAP))
                        .pb(px(GRID_GAP))
                        .children(positions.clone().map(|position| {
                            let item = &state.images[state.media.displayed[position]];
                            visible.push(item.thumbnail_id());
                            photo(&store, state, position, tile, &style)
                        }))
                        .into_any_element(),
                })
                .collect();
            // The list also renders a single row to measure it; only the last
            // render of a frame (the visible range) may reach the store, else
            // loads of the other rows would be aborted and restarted every frame.
            this.rendered_thumbnails = visible;
            let screen = cx.entity();
            cx.defer(move |cx| {
                let visible = screen.read(cx).rendered_thumbnails.clone();
                store.update(cx, |s, cx| s.set_visible_thumbnails(visible, cx));
            });
            rows
        },
    )
    .size_full()
    // A pull pushes the rows down below the header, opening a gap for its
    // indicator.
    .pt(header_height(top_inset) + px(screen.pull_shift()))
    .pb(bottom_inset)
    .track_scroll(&screen.scroll)
    .into_any_element()
}

/// A pressed or lifted photo: its tile scaled about its center by `frame`'s
/// scale; pressed it darkens a little, lifted it rounds its corners and casts
/// a shadow.
pub fn lifted_photo(
    state: &Store,
    press: &Press,
    (scale, lift, _): (f32, f32, bool),
    style: &Style,
) -> AnyElement {
    let side = press.tile.size.width * scale;
    let center = press.tile.center();
    div()
        .absolute()
        .left(center.x - side / 2.)
        .top(center.y - side / 2.)
        .size(side)
        .rounded(px(LIFT_RADIUS * lift))
        .overflow_hidden()
        .bg(gpui::black())
        .when(lift > 0., |photo| photo.shadow_lg())
        .child(thumbnail_picture(state, press.position, style))
        .when(press.stage == PressStage::Pressing, |photo| {
            photo.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui::black().opacity(PRESSED_DIM)),
            )
        })
        .into_any_element()
}

/// A photo's thumbnail filling a square, whole (object-contain).
pub fn thumbnail_picture(state: &Store, position: usize, style: &Style) -> AnyElement {
    let item = &state.images[state.media.displayed[position]];
    match state.thumbnails.entries.get(&item.thumbnail_id()) {
        Some(Thumbnail::Ready { image, .. }) => img(image.clone())
            .size_full()
            // Without an aspect ratio `img` lays out at the image's own, which
            // pushes portrait photos past the tile.
            .aspect_square()
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
        Some(Thumbnail::Failed(_)) => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(style.text_faint)
            .child(Icon::new(IconName::TriangleAlert))
            .into_any_element(),
        None => div().into_any_element(),
    }
}

pub fn photo(
    store: &Entity<Store>,
    state: &Store,
    position: usize,
    side: f32,
    style: &Style,
) -> impl IntoElement {
    let item = &state.images[state.media.displayed[position]];
    let picture = thumbnail_picture(state, position, style);
    let key = item.key.clone();
    let store = store.clone();
    div()
        .id(SharedString::from(item.key.clone()))
        .relative()
        .size(px(side))
        .flex_none()
        .overflow_hidden()
        .bg(gpui::black())
        .child(picture)
        .children(item.rating.map(|rating| {
            div()
                .absolute()
                .bottom(px(6.))
                .w_full()
                .flex()
                .justify_center()
                .child(
                    Rating::new(SharedString::from(format!("rating-{}", item.key)))
                        .value(usize::from(rating))
                        .xsmall()
                        .color(theme::c(palette::AMBER))
                        .disabled(true),
                )
        }))
        .when(item.has_snapshots, |tile| {
            tile.child(
                div()
                    .absolute()
                    .top(px(6.))
                    .right(px(6.))
                    .size(px(8.))
                    .rounded_full()
                    .bg(theme::c(palette::BLUE).opacity(0.9)),
            )
        })
        .child(press_highlight(
            SharedString::from(item.key.clone()),
            px(0.),
        ))
        .on_click(move |_, _, cx| {
            store.update(cx, |s, cx| s.click_item(&key, Default::default(), cx))
        })
}

/// Large title over a scrim: the library name (tap to switch libraries) and
/// its count, with the library's actions ("•••") on the right.
pub fn header(
    screen: &Entity<LibraryScreen>,
    state: &Store,
    top_inset: Pixels,
) -> impl IntoElement {
    let title: SharedString = state
        .active_library_entry()
        .map_or("Library".into(), |library| library.name.clone().into());
    let count = state.media.displayed.len();
    let sync = sync_status(state);
    let opens = |menu| {
        let screen = screen.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            screen.update(cx, |this, cx| this.set_menu(Some(menu), cx))
        }
    };
    let switcher = div()
        .id("library-switch")
        .px(px(TITLE_PADDING))
        .py_1()
        .flex()
        .items_center()
        .gap_2()
        .text_3xl()
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(gpui::white())
        .active(|title| title.opacity(0.6))
        .child(title)
        .child(Icon::new(IconName::ChevronDown).text_color(gpui::white()))
        .child(press_highlight("library-switch", px(8.)))
        .on_click(opens(HeaderMenu::Libraries));
    let has_actions = !state.library_actions().is_empty();
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(header_height(top_inset))
        .pt(top_inset)
        .pl(px(HEADER_START - TITLE_PADDING))
        .pr(px(HEADER_END))
        .flex()
        .items_start()
        .justify_between()
        // Taps stay with the header; pans still scroll the grid under it.
        .block_mouse_except_scroll()
        .bg(linear_gradient(
            180.,
            linear_color_stop(gpui::black().opacity(0.55), 0.),
            linear_color_stop(gpui::black().opacity(0.), 1.),
        ))
        .child(
            div().flex().flex_col().items_start().child(switcher).child(
                div()
                    .px(px(TITLE_PADDING))
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(gpui::white().opacity(0.85))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(format!("{count} photos"))
                    .children(sync.map(|(status, failed)| {
                        div()
                            .text_color(match failed {
                                true => theme::c(palette::AMBER),
                                false => gpui::white().opacity(0.6),
                            })
                            .child(format!("· {status}"))
                    })),
            ),
        )
        .when(has_actions, |header| {
            header.child(
                div()
                    .id("library-actions")
                    .mt_2()
                    .size(px(ROUND_BUTTON_SIZE))
                    .flex_none()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::white().opacity(0.18))
                    .active(|button| button.bg(gpui::white().opacity(0.3)))
                    .child(Icon::new(IconName::Ellipsis).text_color(gpui::white()))
                    .child(round_press_highlight("library-actions"))
                    .on_click(opens(HeaderMenu::Actions)),
            )
        })
}

/// The open photo minimized: its current preview, name and a chevron;
/// tapping brings the editor back.
pub fn minimized_bar(
    screen: &Entity<LibraryScreen>,
    document: &Document,
    state: &Store,
    bounds: Bounds<Pixels>,
    style: &Style,
) -> impl IntoElement {
    let screen = screen.clone();
    let name = document
        .source_name
        .as_deref()
        .and_then(|path| Path::new(path).file_name())
        .map_or("Untitled".into(), |name| {
            name.to_string_lossy().into_owned()
        });
    div()
        .id("minimized")
        .absolute()
        .left(bounds.left())
        .top(bounds.top())
        .w(bounds.size.width)
        .h(bounds.size.height)
        .rounded(px(MINIMIZED_RADIUS))
        .bg(style.panel)
        .border_1()
        .border_color(gpui::white().opacity(0.08))
        .shadow_lg()
        .occlude()
        .flex()
        .items_center()
        .gap_3()
        .pl(px((MINIMIZED_HEIGHT - MINIMIZED_THUMB) / 2.))
        .pr_4()
        .active(|bar| bar.opacity(0.8))
        .child(minimized_photo(state).size(px(MINIMIZED_THUMB)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().truncate().text_color(style.text).child(name))
                .child(
                    div()
                        .text_sm()
                        .text_color(style.text_muted)
                        .child("Editing"),
                ),
        )
        .child(Icon::new(IconName::ChevronUp).text_color(style.text_muted))
        .child(press_highlight("minimized", px(MINIMIZED_RADIUS)))
        .on_click(move |_, _, cx| {
            screen.update(cx, |this, cx| {
                this.restoring = true;
                this.store.update(cx, |s, cx| s.show_editor(cx));
            })
        })
}

/// The open photo as last rendered in the editor (edits included), whole.
pub fn minimized_photo(state: &Store) -> gpui::Div {
    // Absolute: in flow `img` lays out at the image's own size.
    div()
        .relative()
        .children(state.preview.as_ref().map(|preview| {
            img(preview.image.clone())
                .absolute()
                .size_full()
                .object_fit(ObjectFit::Contain)
        }))
}

/// Add Device: peers found on the local network that are not libraries yet,
/// in a sheet from the bottom; tapping one pairs it (desktop's dialog).
pub fn device_sheet(
    store: &Entity<Store>,
    state: &Store,
    bottom_inset: Pixels,
    style: &Style,
) -> impl IntoElement {
    let peers = state.suggested_peers();
    let busy = state.media.busy;
    let close = store.clone();
    let done = store.clone();
    let sheet = div()
        .id("device-sheet")
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .pb(bottom_inset.max(px(MINIMIZED_MARGIN)))
        .pt_2()
        .rounded_t(px(MINIMIZED_RADIUS))
        .bg(style.panel)
        .border_t_1()
        .border_color(gpui::white().opacity(0.08))
        .occlude()
        .child(
            div()
                .px_4()
                .h(px(MENU_ROW_HEIGHT))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("Add Device"),
                )
                .child(
                    div()
                        .id("device-sheet-done")
                        .px_3()
                        .py_1()
                        .rounded_full()
                        .text_color(theme::c(theme::ACCENT))
                        .active(|button| button.bg(gpui::white().opacity(0.1)))
                        .child("Done")
                        .child(round_press_highlight("device-sheet-done"))
                        .on_click(move |_, _, cx| {
                            done.update(cx, |s, cx| s.close_device_dialog(cx))
                        }),
                ),
        )
        .children(peers.is_empty().then(|| {
            div()
                .px_4()
                .h(px(MENU_ROW_HEIGHT))
                .flex()
                .items_center()
                .text_color(style.text_muted)
                .child("Searching for devices on your network…")
        }))
        .children(peers.into_iter().map(|peer| {
            let id = peer.endpoint_id.clone();
            let pair = store.clone();
            div()
                .id(SharedString::from(format!("pair-{id}")))
                .mx_2()
                .px_3()
                .h(px(MENU_ROW_HEIGHT + 12.))
                .rounded(px(12.))
                .flex()
                .items_center()
                .gap_3()
                .when(busy, |row| row.opacity(0.4))
                .when(!busy, |row| {
                    row.active(|row| row.bg(gpui::white().opacity(0.1)))
                        .child(press_highlight(format!("pair-{id}"), px(12.)))
                        .on_click(move |_, _, cx| {
                            pair.update(cx, |s, cx| s.pair_peer(id.clone(), cx))
                        })
                })
                .child(Icon::new(IconName::HardDrive).text_color(style.text_muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().truncate().text_lg().child(peer.name.clone()))
                        .child(
                            div()
                                .truncate()
                                .text_xs()
                                .text_color(style.text_muted)
                                .child(peer.endpoint_id.clone()),
                        ),
                )
                .child(div().text_color(theme::c(theme::ACCENT)).child("Pair"))
        }))
        .with_animation(
            "device-sheet-enter",
            Animation::new(MENU_OPEN_DURATION).with_easing(ease_out_quint()),
            |sheet, delta| sheet.mb(px(-MENU_SLIDE * 2. * (1. - delta))).opacity(delta),
        );
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            div()
                .id("device-sheet-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(gpui::black().opacity(0.35))
                .occlude()
                .on_click(move |_, _, cx| {
                    close.update(cx, |s, cx| s.close_device_dialog(cx))
                }),
        )
        .child(sheet)
}

/// Add or edit an S3 library (desktop's form) in a sheet from the bottom that
/// rises with the keyboard (`bottom_inset` includes it) and scrolls its fields
/// when they do not fit below `max_height`.
pub fn s3_sheet(
    screen: &Entity<LibraryScreen>,
    store: &Entity<Store>,
    inputs: &S3Inputs,
    editing: bool,
    busy: bool,
    bottom_inset: Pixels,
    max_height: Pixels,
    style: &Style,
) -> impl IntoElement {
    let (cancel, backdrop, submit) = (store.clone(), store.clone(), screen.clone());
    let field = |label: &'static str, input: &Entity<InputState>| {
        div()
            .px_4()
            .pt_3()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_sm().text_color(style.text_muted).child(label))
            .child(Input::new(input).large())
    };
    let header_button = |id: &'static str, label: &'static str| {
        div()
            .id(id)
            .px_3()
            .py_1()
            .rounded_full()
            .text_color(theme::c(theme::ACCENT))
            .active(|button| button.bg(gpui::white().opacity(0.1)))
            .child(label)
            .child(round_press_highlight(id))
    };
    let sheet = div()
        .id("s3-sheet")
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .max_h(max_height)
        .flex()
        .flex_col()
        .pb(bottom_inset.max(px(MINIMIZED_MARGIN)))
        .pt_2()
        .rounded_t(px(MINIMIZED_RADIUS))
        .bg(style.panel)
        .border_t_1()
        .border_color(gpui::white().opacity(0.08))
        .occlude()
        .child(
            div()
                .flex_none()
                .px_2()
                .h(px(MENU_ROW_HEIGHT))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    header_button("s3-cancel", "Cancel").on_click(move |_, _, cx| {
                        cancel.update(cx, |s, cx| s.close_s3_form(cx))
                    }),
                )
                .child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(match editing {
                            true => "Edit S3 Library",
                            false => "Add S3 Library",
                        }),
                )
                .child(
                    header_button("s3-submit", if editing { "Save" } else { "Add" })
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .when(busy, |button| button.opacity(0.4))
                        .when(!busy, |button| {
                            button.on_click(move |_, _, cx| {
                                submit.update(cx, |this, cx| this.submit_s3(cx))
                            })
                        }),
                ),
        )
        .child(
            div()
                .id("s3-fields")
                .min_h_0()
                .overflow_y_scroll()
                .pb_2()
                .child(field("Name", &inputs.name))
                .child(field("Endpoint", &inputs.endpoint))
                .child(field("Bucket", &inputs.bucket))
                .child(field("Region", &inputs.region))
                .child(field("Prefix", &inputs.prefix))
                .child(field("Access Key ID", &inputs.access_key_id))
                .child(field("Secret Access Key", &inputs.secret_access_key)),
        )
        .with_animation(
            "s3-sheet-enter",
            Animation::new(MENU_OPEN_DURATION).with_easing(ease_out_quint()),
            |sheet, delta| sheet.mb(px(-MENU_SLIDE * 2. * (1. - delta))).opacity(delta),
        );
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            div()
                .id("s3-sheet-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(gpui::black().opacity(0.35))
                .occlude()
                .on_click(move |_, _, cx| {
                    backdrop.update(cx, |s, cx| s.close_s3_form(cx))
                }),
        )
        .child(sheet)
}

/// A row of a header menu.
pub enum MenuRow {
    Label(SharedString),
    Separator,
    /// Five stars to rate with; tapping the current rating clears it.
    Rating {
        value: Option<u8>,
        set: Rc<dyn Fn(Option<u8>, &mut Store, &mut Context<Store>)>,
    },
    Item {
        label: String,
        icon: Option<IconName>,
        /// Status dot.
        indicator: Option<Hsla>,
        checked: bool,
        destructive: bool,
        enabled: bool,
        run: Rc<dyn Fn(&mut Store, &mut Context<Store>)>,
    },
}

impl MenuRow {
    pub fn item(
        label: impl Into<String>,
        run: impl Fn(&mut Store, &mut Context<Store>) + 'static,
    ) -> Self {
        MenuRow::Item {
            label: label.into(),
            icon: None,
            indicator: None,
            checked: false,
            destructive: false,
            enabled: true,
            run: Rc::new(run),
        }
    }
}

/// The libraries, like desktop's select box: kind icon, name, status dot.
pub fn library_rows(state: &Store) -> Vec<MenuRow> {
    let mut rows = vec![MenuRow::Label("Libraries".into())];
    rows.extend(state.libraries.iter().map(|library| {
        let id = library.id.clone();
        let mut row = MenuRow::item(library.name.clone(), move |s, cx| {
            s.select_library(id.clone(), cx)
        });
        if let MenuRow::Item {
            icon,
            indicator,
            checked,
            ..
        } = &mut row
        {
            *icon = Some(library_icon(library));
            *indicator = library_indicator(library);
            *checked = state.active_library.as_ref() == Some(&library.id);
        }
        row
    }));
    rows.push(MenuRow::Separator);
    let adds: [(&str, fn(&mut Store, &mut Context<Store>)); 2] = [
        ("Add S3 Library", |s, cx| s.open_s3_form(None, cx)),
        ("Add Device", |s, cx| s.open_device_dialog(cx)),
    ];
    for (label, run) in adds {
        let mut add = MenuRow::item(label, run);
        if let MenuRow::Item { icon, enabled, .. } = &mut add {
            *icon = Some(IconName::Plus);
            *enabled = !state.media.busy;
        }
        rows.push(add);
    }
    rows
}

/// A photo's menu: its name, its rating (when it can be rated) and Share,
/// which saves it with its edits to [`crate::export_dir`] and offers it to
/// other apps ([`crate::share`]).
pub fn photo_rows(state: &Store, position: usize) -> Vec<MenuRow> {
    let item = &state.images[state.media.displayed[position]];
    let mut rows = vec![MenuRow::Label(item.name.clone().into())];
    if item.collection_fingerprint().is_some() {
        let key = item.key.clone();
        rows.push(MenuRow::Rating {
            value: item.rating,
            set: Rc::new(move |rating, s, cx| s.set_rating(&[key.clone()], rating, cx)),
        });
    }
    rows.push(MenuRow::Separator);
    let key = item.key.clone();
    let mut export = MenuRow::item("Share", move |s, cx| {
        let dir = crate::export_dir(&s.core.app.paths.pictures_dir);
        s.export_items(
            &[key.clone()],
            dir.to_string_lossy().into_owned(),
            crate::share,
            cx,
        )
    });
    if let MenuRow::Item { icon, enabled, .. } = &mut export {
        *icon = Some(IconName::ArrowDown);
        *enabled = !state.media.busy;
    }
    rows.push(export);
    rows
}

/// The active library's actions, like desktop's "•••" menu. Sync targets are
/// listed inline (submenus are awkward to open by touch).
pub fn action_rows(state: &Store) -> Vec<MenuRow> {
    let mut rows = Vec::new();
    for (action, enabled) in state.library_actions() {
        // Pulling the grid down refreshes instead.
        if action == LibraryAction::Refresh {
            continue;
        }
        let run = |target: Option<String>| {
            let action = action.clone();
            move |s: &mut Store, cx: &mut Context<Store>| {
                s.run_library_action(&action, target.clone(), cx)
            }
        };
        match &action {
            LibraryAction::SyncTo(targets) => {
                for target in targets {
                    rows.push(MenuRow::item(
                        format!("Sync to {}", target.name),
                        run(Some(target.id.clone())),
                    ));
                }
            }
            LibraryAction::Remove => {
                if !rows.is_empty() {
                    rows.push(MenuRow::Separator);
                }
                let mut row = MenuRow::item(action.label(), run(None));
                if let MenuRow::Item {
                    destructive,
                    enabled: row_enabled,
                    ..
                } = &mut row
                {
                    *destructive = true;
                    *row_enabled = enabled;
                }
                rows.push(row);
            }
            _ => {
                let mut row = MenuRow::item(action.label(), run(None));
                if let MenuRow::Item {
                    enabled: row_enabled,
                    ..
                } = &mut row
                {
                    *row_enabled = enabled;
                }
                rows.push(row);
            }
        }
    }
    rows
}

/// An open header menu: a dimmed backdrop (tap to close) and the rows in a
/// panel under the title, or under "•••" for the actions.
pub fn menu_overlay(
    screen: &Entity<LibraryScreen>,
    menu: HeaderMenu,
    open: bool,
    rows: Vec<MenuRow>,
    lifted: Option<AnyElement>,
    top_inset: Pixels,
    screen_size: Size<Pixels>,
    style: &Style,
) -> impl IntoElement {
    let close = screen.clone();
    // Header menus hang below the header; a photo's menu opens below the
    // lifted photo, or above it in the lower half of the screen.
    let (left, edge) = match menu {
        HeaderMenu::Libraries => (px(12.), MenuEdge::Top(top_inset + px(MENU_TOP))),
        HeaderMenu::Actions => (
            screen_size.width - px(12. + MENU_WIDTH),
            MenuEdge::Top(top_inset + px(MENU_TOP)),
        ),
        HeaderMenu::Photo { top, bottom, .. } => (
            (screen_size.width - px(MENU_WIDTH)) / 2.,
            match px(top + bottom) < screen_size.height {
                true => MenuEdge::Top(px(bottom + MENU_GAP)),
                false => MenuEdge::Bottom(screen_size.height - px(top - MENU_GAP)),
            },
        ),
    };
    // Opening eases in quickly and settles; closing accelerates away. Distinct
    // ids restart the animation when the menu starts closing.
    let (id, animation) = match open {
        true => (
            "menu-open",
            Animation::new(MENU_OPEN_DURATION).with_easing(ease_out_quint()),
        ),
        false => (
            "menu-close",
            Animation::new(MENU_CLOSE_DURATION).with_easing(quadratic),
        ),
    };
    let shown = move |delta: f32| match open {
        true => delta,
        false => 1. - delta,
    };
    let panel = div()
        .id("menu-panel")
        .absolute()
        .w(px(MENU_WIDTH))
        .left(left)
        .py_2()
        .rounded(px(18.))
        .bg(style.panel)
        .border_1()
        .border_color(gpui::white().opacity(0.08))
        .shadow_lg()
        .occlude()
        .children(rows.into_iter().enumerate().map(|(index, row)| {
            menu_row(screen, index, row, open, style).into_any_element()
        }))
        .with_animation((id, 0usize), animation.clone(), move |panel, delta| {
            let shown = shown(delta);
            let slide = px(MENU_SLIDE * (1. - shown));
            match edge {
                MenuEdge::Top(top) => panel.top(top - slide),
                MenuEdge::Bottom(bottom) => panel.bottom(bottom - slide),
            }
            .opacity(shown)
        });
    // Pinned to the corner: an absolute element without insets sits where the
    // flow would put it, after the full-height grid, off screen.
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(
            div()
                .id("menu-backdrop")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .when(open, |backdrop| {
                    backdrop.occlude().on_click(move |_, _, cx| {
                        close.update(cx, |this, cx| this.set_menu(None, cx))
                    })
                })
                .with_animation((id, 1usize), animation, move |backdrop, delta| {
                    backdrop.bg(gpui::black().opacity(0.35 * shown(delta)))
                }),
        )
        .children(lifted)
        .child(panel)
}

/// The edge a menu panel is placed by, from the top or the bottom of the screen.
#[derive(Clone, Copy)]
pub enum MenuEdge {
    Top(Pixels),
    Bottom(Pixels),
}

pub fn menu_row(
    screen: &Entity<LibraryScreen>,
    index: usize,
    row: MenuRow,
    open: bool,
    style: &Style,
) -> impl IntoElement {
    match row {
        MenuRow::Label(label) => div()
            .px_4()
            .pt_2()
            .pb_1()
            .text_sm()
            .text_color(style.text_muted)
            .child(label)
            .into_any_element(),
        MenuRow::Rating { value, set } => {
            div()
                .px_2()
                .flex()
                .justify_between()
                .children((1..=5u8).map(|stars| {
                    let (screen, set) = (screen.clone(), set.clone());
                    let filled = value.is_some_and(|value| stars <= value);
                    div()
                        .id(("menu-star", stars as usize))
                        .size(px(STAR_TARGET))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(match filled {
                                true => IconName::StarFill,
                                false => IconName::Star,
                            })
                            .size(px(STAR_SIZE))
                            .text_color(match filled {
                                true => theme::c(palette::AMBER),
                                false => style.text_muted,
                            }),
                        )
                        .when(open, |star| {
                            star.active(|star| star.bg(gpui::white().opacity(0.1)))
                                .child(round_press_highlight((
                                    "menu-star",
                                    stars as usize,
                                )))
                                .on_click(move |_, _, cx| {
                                    // The current rating again clears it.
                                    let rating = (value != Some(stars)).then_some(stars);
                                    let store = screen.read(cx).store.clone();
                                    store.update(cx, |s, cx| set(rating, s, cx));
                                })
                        })
                }))
                .into_any_element()
        }
        MenuRow::Separator => div()
            .my_1()
            .mx_4()
            .h(px(1.))
            .bg(gpui::white().opacity(0.08))
            .into_any_element(),
        MenuRow::Item {
            label,
            icon,
            indicator,
            checked,
            destructive,
            enabled,
            run,
        } => {
            let screen = screen.clone();
            div()
                .id(("menu-row", index))
                .mx_2()
                .px_3()
                .h(px(MENU_ROW_HEIGHT))
                .rounded(px(12.))
                .flex()
                .items_center()
                .gap_3()
                .text_lg()
                .text_color(match destructive {
                    true => theme::c(palette::DANGER_400),
                    false => style.text,
                })
                .when(!enabled, |row| row.opacity(0.4))
                .when(enabled && open, |row| {
                    row.active(|row| row.bg(gpui::white().opacity(0.1)))
                        .child(press_highlight(("menu-row", index), px(12.)))
                        .on_click(move |_, _, cx| {
                            let store = screen.read(cx).store.clone();
                            store.update(cx, |s, cx| run(s, cx));
                            screen.update(cx, |this, cx| this.set_menu(None, cx));
                        })
                })
                .children(icon.map(|icon| Icon::new(icon).text_color(style.text_muted)))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .children(
                    indicator.map(|color| div().size(px(8.)).rounded_full().bg(color)),
                )
                .when(checked, |row| row.child(Icon::new(IconName::Check)))
                .into_any_element()
        }
    }
}
