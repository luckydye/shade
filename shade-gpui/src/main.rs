mod actions;
mod app;
mod photo;
mod render_worker;
mod state;
mod theme;
mod views;

fn main() {
    env_logger::init();
    let worker = render_worker::RenderWorker::spawn();
    gpui_platform::application().run(move |cx| {
        gpui_component::init(cx);
        actions::init(cx);
        app::ShadeApp::open_window(worker, cx);
        cx.activate(true);
    });
}
