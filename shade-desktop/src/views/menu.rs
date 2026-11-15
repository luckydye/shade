//! Dropdown menus that ease in: gpui-component's `DropdownMenu` with the
//! subtle enter motion its `Select` uses (a short fade while sliding down a
//! few pixels). There is no exit motion: the popover stops rendering the
//! menu the moment it closes.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, Anchor, Animation, AnimationExt, App, Context, DismissEvent,
    ElementId, Entity, Focusable, SharedString, Window,
};
use gpui_component::animation::ease_out_cubic;
use gpui_component::button::Button;
use gpui_component::menu::PopupMenu;
use gpui_component::popover::Popover;
use gpui_component::Selectable;

pub const MENU_ENTER_DURATION: Duration = Duration::from_millis(150);
/// The menu slides down this far into place.
pub const MENU_ENTER_TRAVEL: f32 = 6.;

pub type MenuBuilder =
    Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

/// `dropdown_menu` for triggers, with the menu easing in.
pub trait AnimatedDropdownMenu: Selectable + IntoElement + Sized + 'static {
    fn dropdown_menu(
        self,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> AnimatedMenu<Self> {
        self.dropdown_menu_with_anchor(Anchor::TopLeft, f)
    }

    fn dropdown_menu_with_anchor(
        self,
        anchor: Anchor,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> AnimatedMenu<Self>;
}

impl AnimatedDropdownMenu for Button {
    fn dropdown_menu_with_anchor(
        mut self,
        anchor: Anchor,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> AnimatedMenu<Self> {
        let id = self
            .interactivity()
            .element_id
            .clone()
            .expect("menu triggers have an id");
        AnimatedMenu {
            id: SharedString::from(format!("animated-menu:{id:?}")).into(),
            anchor,
            trigger: self,
            builder: Rc::new(f),
        }
    }
}

#[derive(IntoElement)]
pub struct AnimatedMenu<T: Selectable + IntoElement + 'static> {
    pub id: ElementId,
    pub anchor: Anchor,
    pub trigger: T,
    pub builder: MenuBuilder,
}

/// The open menu; rebuilt on every open so its items reflect the current state.
#[derive(Default)]
pub struct AnimatedMenuState {
    pub menu: Option<Entity<PopupMenu>>,
}

impl<T: Selectable + IntoElement + 'static> RenderOnce for AnimatedMenu<T> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let builder = self.builder;
        let state = window
            .use_keyed_state(self.id.clone(), cx, |_, _| AnimatedMenuState::default());
        Popover::new(SharedString::from(format!("popover:{}", self.id)))
            .appearance(false)
            .overlay_closable(false)
            .trigger(self.trigger)
            .anchor(self.anchor)
            .content(move |_, window, cx| {
                let menu = match state.read(cx).menu.clone() {
                    Some(menu) => menu,
                    None => {
                        let builder = builder.clone();
                        let menu =
                            PopupMenu::build(window, cx, move |menu, window, cx| {
                                builder(menu, window, cx)
                            });
                        state.update(cx, |state, _| state.menu = Some(menu.clone()));
                        menu.focus_handle(cx).focus(window, cx);
                        // Weak handles: `state` owns the menu, which owns this listener.
                        let popover = cx.entity().downgrade();
                        let weak_state = state.downgrade();
                        window
                            .subscribe(
                                &menu,
                                cx,
                                move |_, _: &DismissEvent, window, cx| {
                                    if let Some(popover) = popover.upgrade() {
                                        popover.update(cx, |popover, cx| {
                                            popover.dismiss(window, cx)
                                        });
                                    }
                                    let _ = weak_state
                                        .update(cx, |state, _| state.menu = None);
                                },
                            )
                            .detach();
                        menu
                    }
                };
                div().relative().child(menu).with_animation(
                    "menu-enter",
                    Animation::new(MENU_ENTER_DURATION).with_easing(ease_out_cubic),
                    |menu, delta| {
                        menu.top(px(-MENU_ENTER_TRAVEL * (1. - delta)))
                            .opacity(delta)
                    },
                )
            })
    }
}
