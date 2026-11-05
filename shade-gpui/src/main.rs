mod actions;
mod adjustments;
mod app;
mod core;
mod store;
mod theme;
mod views;

fn main() {
    env_logger::init();
    let (core, messages) = core::Core::start();
    gpui_platform::application().run(move |cx| {
        gpui_component::init(cx);
        actions::init(cx);
        app::ShadeApp::open_window(core, messages, cx);
        cx.activate(true);
    });
}
