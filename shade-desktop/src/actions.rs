//! Actions, key bindings (ported from `shade-web/src/ui/keybinds.json`) and the
//! native app menu. Handlers live on the root view (`app.rs`); actions without
//! a handler yet show up disabled in the menu and do nothing on key press.

use gpui::{
    actions, App, Context, Entity, InteractiveElement, KeyBinding, Menu, MenuItem,
    SystemMenuType, Window,
};
use shade_gpui::store::Store;

/// Key context of the root view while the library is shown (`media.*`).
pub const LIBRARY_CONTEXT: &str = "Library";
/// Library key bindings stay out of text inputs (search, forms).
pub const LIBRARY_KEYS: &str = "Library && !Input";
/// Key context of the root view while the editor is shown (`editor.*`).
pub const EDITOR_CONTEXT: &str = "Editor";
/// Editor key bindings stay out of text inputs (text layer field, inspector
/// fields), where arrows, backspace and undo edit the text.
pub const EDITOR_KEYS: &str = "Editor && !Input";

actions!(
    shade,
    [
        // editor.*
        Undo,
        Redo,
        CopyEdits,
        PasteEdits,
        DeleteLayer,
        PrevImage,
        NextImage,
        ViewZoomIn,
        ViewZoomOut,
        FitView,
        ToggleBypass,
        // media.*
        SelectAll,
        PrevLibrary,
        NextLibrary,
        ToggleSelection,
        CancelSelection,
        ZoomIn,
        ZoomOut,
        FocusLeft,
        FocusRight,
        FocusUp,
        FocusDown,
        OpenFocused,
        PasteMedia,
        // toolbar / app
        Open,
        Export,
        ShowLibrary,
        ShowEditor,
        Quit,
    ]
);

/// Route an action to a method on the store.
pub fn on<A: 'static>(
    store: &Entity<Store>,
    f: impl Fn(&mut Store, &A, &mut Context<Store>) + 'static,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    let store = store.clone();
    move |action, _, cx| store.update(cx, |s, cx| f(s, action, cx))
}

/// The editor's actions and the app-wide ones, routed to the store: on the
/// main window's root, and on the inspector's own window so its shortcuts
/// work there too (with [`EDITOR_CONTEXT`]).
pub fn on_editor_actions<E: InteractiveElement>(element: E, s: &Entity<Store>) -> E {
    element
        .on_action(on(s, |s, _: &Open, cx| s.open(cx)))
        .on_action(on(s, |s, _: &Export, cx| s.export(cx)))
        .on_action(on(s, |s, _: &ShowLibrary, cx| s.show_library(cx)))
        .on_action(on(s, |s, _: &ShowEditor, cx| s.show_editor(cx)))
        .on_action(on(s, |s, _: &PrevImage, cx| s.step_image(-1, cx)))
        .on_action(on(s, |s, _: &NextImage, cx| s.step_image(1, cx)))
        .on_action(on(s, |s, _: &ViewZoomIn, cx| s.zoom_view(1, cx)))
        .on_action(on(s, |s, _: &ViewZoomOut, cx| s.zoom_view(-1, cx)))
        .on_action(on(s, |s, _: &FitView, cx| s.fit_view(cx)))
        .on_action(on(s, |s, _: &ToggleBypass, cx| s.toggle_bypass(cx)))
        .on_action(on(s, |s, _: &Undo, _| s.undo()))
        .on_action(on(s, |s, _: &Redo, _| s.redo()))
        .on_action(on(s, |s, _: &CopyEdits, cx| s.copy_edits(cx)))
        .on_action(on(s, |s, _: &PasteEdits, cx| s.paste_edits(cx)))
        .on_action(on(s, |s, _: &DeleteLayer, cx| s.delete_layer(cx)))
}

/// `mod+key` from keybinds.json: cmd on macOS, ctrl elsewhere.
macro_rules! secondary {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

pub fn init(cx: &mut App) {
    let editor = Some(EDITOR_KEYS);
    let library = Some(LIBRARY_KEYS);
    cx.bind_keys([
        KeyBinding::new(secondary!("z"), Undo, editor),
        KeyBinding::new(secondary!("shift-z"), Redo, editor),
        KeyBinding::new(secondary!("c"), CopyEdits, editor),
        KeyBinding::new(secondary!("v"), PasteEdits, editor),
        KeyBinding::new("delete", DeleteLayer, editor),
        KeyBinding::new("backspace", DeleteLayer, editor),
        KeyBinding::new("left", PrevImage, editor),
        KeyBinding::new("right", NextImage, editor),
        KeyBinding::new(secondary!("="), ViewZoomIn, editor),
        KeyBinding::new(secondary!("+"), ViewZoomIn, editor),
        KeyBinding::new(secondary!("-"), ViewZoomOut, editor),
        KeyBinding::new(secondary!("0"), FitView, editor),
        KeyBinding::new("\\", ToggleBypass, editor),
        KeyBinding::new(secondary!("a"), SelectAll, library),
        KeyBinding::new("[", PrevLibrary, library),
        KeyBinding::new("]", NextLibrary, library),
        KeyBinding::new("space", ToggleSelection, library),
        KeyBinding::new("escape", CancelSelection, library),
        KeyBinding::new("+", ZoomIn, library),
        KeyBinding::new("=", ZoomIn, library),
        KeyBinding::new("-", ZoomOut, library),
        KeyBinding::new("left", FocusLeft, library),
        KeyBinding::new("right", FocusRight, library),
        KeyBinding::new("up", FocusUp, library),
        KeyBinding::new("down", FocusDown, library),
        KeyBinding::new("enter", OpenFocused, library),
        KeyBinding::new(secondary!("v"), PasteMedia, library),
        KeyBinding::new(secondary!("o"), Open, None),
        KeyBinding::new(secondary!("e"), Export, None),
        KeyBinding::new(secondary!("1"), ShowLibrary, None),
        KeyBinding::new(secondary!("2"), ShowEditor, None),
        KeyBinding::new(secondary!("q"), Quit, None),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.set_menus([
        Menu::new("Shade").items([
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Quit Shade", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("Open…", Open),
            MenuItem::action("Export…", Export),
        ]),
        Menu::new("Edit").items([
            MenuItem::action("Undo", Undo),
            MenuItem::action("Redo", Redo),
            MenuItem::separator(),
            MenuItem::action("Copy Edits", CopyEdits),
            MenuItem::action("Paste", PasteEdits),
            MenuItem::action("Delete Layer", DeleteLayer),
            MenuItem::separator(),
            MenuItem::action("Select All", SelectAll),
            MenuItem::action("Toggle Selection", ToggleSelection),
            MenuItem::action("Cancel Selection", CancelSelection),
        ]),
        Menu::new("View").items([
            MenuItem::action("Library", ShowLibrary),
            MenuItem::action("Editor", ShowEditor),
            MenuItem::separator(),
            MenuItem::action("Previous Image", PrevImage),
            MenuItem::action("Next Image", NextImage),
            MenuItem::action("Previous Library", PrevLibrary),
            MenuItem::action("Next Library", NextLibrary),
            MenuItem::separator(),
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
            MenuItem::separator(),
            MenuItem::action("Zoom In Image", ViewZoomIn),
            MenuItem::action("Zoom Out Image", ViewZoomOut),
            MenuItem::action("Fit Image", FitView),
            MenuItem::separator(),
            MenuItem::action("View Without Adjustments", ToggleBypass),
        ]),
    ]);
}
