//! End-to-end subject picking: open a document, encode the real GPU render,
//! click the subject, refine with an Option-click, and restore the mask after
//! reopening the file.
//!
//! Skipped when the optional SAM2.1 model is not downloaded.

use shade_app::{App, AppEvent, AppHost, AppPaths, PairingRequest, PreviewFrame};
use std::sync::Arc;

struct Host;

impl AppHost for Host {
    fn emit(&self, _event: AppEvent) {}
    fn preview_frame(&self, _frame: PreviewFrame) {}
    fn confirm_peer_pairing(&self, _request: PairingRequest) -> bool {
        true
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn clicking_the_subject_installs_and_refines_its_mask() {
    if shade_app::subject::subject_model_files().is_err() {
        eprintln!("subject model not downloaded; skipping");
        return;
    }

    let root =
        std::env::temp_dir().join(format!("shade-subject-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).expect("create temp dir");
    let paths = AppPaths {
        config_dir: root.join("config"),
        pictures_dir: root.join("Pictures"),
    };
    std::fs::create_dir_all(&paths.pictures_dir).expect("create pictures dir");
    let app = App::start(Arc::new(Host), paths, "test".into())
        .await
        .expect("start app");

    // A bright disc on a dark field: the click target.
    let (width, height) = (640u32, 480u32);
    let (cx, cy, radius) = (320.0_f32, 240.0_f32, 120.0_f32);
    let picture = root.join("subject.png");
    let image = image::RgbaImage::from_fn(width, height, |x, y| {
        let dx = x as f32 - cx;
        let dy = y as f32 - cy;
        let value = if dx * dx + dy * dy < radius * radius {
            235
        } else {
            25
        };
        image::Rgba([value, value, value, 255])
    });
    image.save(&picture).expect("write picture");

    app.open_image(picture.to_str().expect("utf-8 path"))
        .await
        .expect("open image");
    let adjustment = app
        .edit(|state| state.add_layer(shade_app::editor::NewLayerKind::Adjustment))
        .await
        .expect("add adjustment layer");

    let mask = |app: &App| {
        let editor = app.editor();
        let layer = &editor.doc.stack().layers()[adjustment];
        let mask_id = layer.mask.expect("subject mask is attached");
        let data = &editor.doc.stack().masks()[&mask_id];
        assert_eq!((data.width, data.height), (width, height));
        assert!(matches!(
            editor.doc.stack().mask_params()[&mask_id],
            shade_lib::MaskParams::Subject { .. }
        ));
        data.pixels.to_vec()
    };

    // Click the disc: its centre is inside the mask, the corner is not.
    app.add_subject_point(adjustment, cx, cy, true)
        .await
        .expect("pick the disc");
    let picked = mask(&app);
    let at = |x: u32, y: u32| picked[(y * width + x) as usize];
    assert!(at(cx as u32, cy as u32) > 128, "clicked disc is masked");
    assert!(at(4, 4) < 64, "empty background stays out");

    // A second, negative click is accepted against the cached embedding; the
    // click is a hint, so only the plumbing is asserted here.
    let remove = (cx + 70.0, cy);
    app.add_subject_point(adjustment, remove.0, remove.1, false)
        .await
        .expect("refine the disc");
    let refined = mask(&app);
    let at = |x: u32, y: u32| refined[(y * width + x) as usize];
    assert!(
        at(cx as u32, cy as u32) > 128,
        "the picked subject is still masked after a negative click"
    );

    // Inversion is a layer property and survives mask replacement + reload.
    {
        let mut editor = app.editor();
        editor
            .set_mask_inverted(shade_app::editor::SetMaskInvertedParams {
                layer_idx: adjustment,
                inverted: true,
            })
            .expect("invert the mask");
    }
    app.commit_editor_change().await.expect("persist inversion");

    // Reopen: the mask is persisted with the snapshot and restored from its
    // embedded PNG.
    app.open_image(picture.to_str().expect("utf-8 path"))
        .await
        .expect("reopen image");
    let editor = app.editor();
    let layer = &editor.doc.stack().layers()[adjustment];
    let mask_id = layer.mask.expect("subject mask survives reload");
    assert!(layer.mask_inverted, "inversion survives reload");
    assert!(matches!(
        editor.doc.stack().mask_params()[&mask_id],
        shade_lib::MaskParams::Subject { .. }
    ));
}
