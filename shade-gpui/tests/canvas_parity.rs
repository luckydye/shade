//! Parity with the TypeScript originals. `parity_expected.json` was produced by
//! running the TS modules (shade-web/src/viewport, curve-utils.ts, crop-aspect.ts and
//! the use-open-image.ts viewport math) under bun on the same inputs as below.

use serde_json::Value;
use shade_gpui::canvas_math::controls::*;
use shade_gpui::canvas_math::freehand::*;
use shade_gpui::canvas_math::grid::*;
use shade_gpui::canvas_math::snap::*;
use shade_gpui::canvas_math::transform::*;
use shade_gpui::canvas_math::types::*;
use shade_gpui::canvas_math::view::*;
use shade_lib::crop::*;
use shade_lib::curve::*;
use shade_lib::PreviewQuality;

const EPS: f64 = 1e-9;

fn expected() -> Value {
    serde_json::from_str(include_str!("parity_expected.json")).unwrap()
}

/// Structural comparison; numbers compare with a relative tolerance and
/// objects by key, ignoring key order (gpui enables serde_json's
/// `preserve_order`, so serialized structs keep their field order).
fn assert_json(path: &str, expected: &Value, actual: &Value) {
    match (expected, actual) {
        (Value::Number(e), Value::Number(a)) => {
            let (e, a) = (e.as_f64().unwrap(), a.as_f64().unwrap());
            assert!(
                (e - a).abs() <= EPS * e.abs().max(1.0),
                "{path}: expected {e}, got {a}"
            );
        }
        (Value::Array(e), Value::Array(a)) => {
            assert_eq!(e.len(), a.len(), "{path}: length mismatch");
            for (i, (e, a)) in e.iter().zip(a).enumerate() {
                assert_json(&format!("{path}[{i}]"), e, a);
            }
        }
        (Value::Object(e), Value::Object(a)) => {
            assert_eq!(
                e.keys().collect::<std::collections::BTreeSet<_>>(),
                a.keys().collect::<std::collections::BTreeSet<_>>(),
                "{path}: keys differ"
            );
            for (key, e) in e {
                assert_json(&format!("{path}.{key}"), e, &a[key]);
            }
        }
        _ => assert_eq!(expected, actual, "{path}"),
    }
}

fn check<T: serde::Serialize>(name: &str, expected: &Value, actual: T) {
    assert_json(name, expected, &serde_json::to_value(actual).unwrap());
}

/// Compare the numbers of a nested JSON array (strings skipped) to a flat list.
fn check_flat(name: &str, expected: &Value, actual: &[f64]) {
    fn flatten(v: &Value, out: &mut Vec<Value>) {
        match v {
            Value::Array(a) => a.iter().for_each(|v| flatten(v, out)),
            Value::Number(_) => out.push(v.clone()),
            Value::String(_) => {}
            other => panic!("{other} cannot be flattened"),
        }
    }
    let mut flat = Vec::new();
    flatten(expected, &mut flat);
    check(name, &Value::Array(flat), actual);
}

const SCREEN: Size = Size {
    width: 800.0,
    height: 600.0,
};
const FIT: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 1000.0,
    height: 750.0,
};
const CAMERA: ViewportCamera = ViewportCamera {
    center_x: 500.0,
    center_y: 300.0,
    zoom: 2.0,
};

#[test]
fn viewport_camera_math() {
    let e = expected();
    let t = build_transform(CAMERA, SCREEN, FIT);
    check("transform", &e["transform"], t);
    let w = t.screen_to_world(Point { x: 123.0, y: 456.0 });
    check("screenToWorld", &e["screenToWorld"], w);
    check(
        "clamp",
        &e["clamp"],
        clamp_camera(2.5, 900.0, -50.0, SCREEN, FIT),
    );
    check(
        "clampSmall",
        &e["clampSmall"],
        clamp_camera(0.5, 900.0, -50.0, SCREEN, FIT),
    );
    let limits = ZoomLimits::default();
    check(
        "zoomAt",
        &e["zoomAt"],
        zoom_camera_at_point(
            CAMERA,
            SCREEN,
            FIT,
            Point { x: 100.0, y: 200.0 },
            50.0,
            limits,
        ),
    );
    check(
        "pan",
        &e["pan"],
        pan_camera_by_screen_delta(CAMERA, SCREEN, FIT, 30.0, -12.0),
    );
    let wheel = wheel_camera(
        CAMERA,
        SCREEN,
        FIT,
        Point { x: 400.0, y: 100.0 },
        0.0,
        -40.0,
        true,
        DEFAULT_WHEEL_ZOOM_SPEED,
        limits,
    );
    check("wheelZoom", &e["wheelZoom"], wheel);

    let p = |x, y| Point { x, y };
    let mut gesture =
        TouchGesture::from_pointers(p(300.0, 300.0), p(500.0, 300.0), CAMERA.zoom);
    let pinched = gesture.update(
        CAMERA,
        SCREEN,
        FIT,
        p(280.0, 320.0),
        p(560.0, 340.0),
        limits,
    );
    check("pinch", &e["pinch"], pinched);
    assert_eq!(gesture.zoom, pinched.zoom);

    let z = zoom_viewport(
        ViewportCamera {
            center_x: 400.0,
            center_y: 300.0,
            zoom: 1.5,
        },
        SCREEN,
        FIT,
        -2500.0,
        false,
        p(100.0, 500.0),
    );
    check("zoomViewport", &e["zoomViewport"], z.unwrap());
    let z = zoom_viewport(
        ViewportCamera {
            center_x: 500.0,
            center_y: 375.0,
            zoom: 1.0,
        },
        SCREEN,
        FIT,
        300.0,
        true,
        p(600.0, 50.0),
    );
    check("zoomViewportPinch", &e["zoomViewportPinch"], z.unwrap());

    let spec = preview_spec(
        ViewportCamera {
            center_x: 300.0,
            center_y: 500.0,
            zoom: 1.7,
        },
        SCREEN,
        FIT,
        2.0,
        PreviewQuality::Interactive,
    )
    .unwrap();
    check("preview", &e["preview"], spec);
}

#[test]
fn grid_lines() {
    let e = expected();
    let t = WorldTransform {
        scale: 0.37,
        dx: 13.3,
        dy: -7.9,
    };
    let levels = [
        GridLevel {
            size: 40.0,
            ..Default::default()
        },
        GridLevel {
            size: 100.0,
            line_width: 2.0,
            min_screen_spacing: Some(30.0),
            ..Default::default()
        },
        GridLevel {
            size: 10.0,
            min_screen_spacing: Some(8.0),
            ..Default::default()
        },
    ];
    let actual: Vec<f64> = world_grid_lines(
        t,
        Size {
            width: 300.0,
            height: 200.0,
        },
        &levels,
    )
    .iter()
    .flat_map(|l| {
        l.xs.iter()
            .flat_map(|x| [*x, 0.0])
            .chain(l.ys.iter().flat_map(|y| [0.0, *y]))
            .collect::<Vec<_>>()
    })
    .collect();
    check_flat("grid", &e["grid"], &actual);
}

#[test]
fn snapping() {
    let e = expected();
    // A 4:3 artboard is shown at the artboard area's size, so its world rect
    // is `sqrt(ARTBOARD_AREA * 4/3) x sqrt(ARTBOARD_AREA * 3/4)` whatever its
    // media size; only its center is placed here (at the origin).
    let artboards = [Artboard {
        world_x: 0.0,
        world_y: 0.0,
        width: 1200.0,
        height: 900.0,
    }];
    assert!((artboards[0].world_width() - (ARTBOARD_AREA * 4.0 / 3.0).sqrt()).abs() < 1e-9);
    assert!((artboards[0].world_height() - (ARTBOARD_AREA * 3.0 / 4.0).sqrt()).abs() < 1e-9);
    let targets = [
        SnapTarget {
            id: "layer:1".into(),
            bounds: Rect {
                x: 420.0,
                y: 250.0,
                width: 100.0,
                height: 80.0,
            },
            edges: true,
            center: true,
        },
        SnapTarget {
            id: "layer:2".into(),
            bounds: Rect {
                x: 560.0,
                y: 310.0,
                width: 30.0,
                height: 30.0,
            },
            edges: false,
            center: true,
        },
    ];
    let query = SnapGuideQuery {
        camera: CAMERA,
        screen: SCREEN,
        fit: FIT,
        artboards: &artboards,
        targets: &targets,
        radius_px: DEFAULT_SNAP_RADIUS_PX,
    };
    // The recorded guides include both artboard center lines; the artboard
    // now only fits its horizontal one in view, so only the layer guides
    // (world space, unchanged) are compared.
    let guides = compute_snap_guides(&query);
    let ids: Vec<Value> = guides
        .iter()
        .filter(|g| g.source_id.starts_with("layer:"))
        .map(|g| {
            serde_json::json!([
                serde_json::to_value(g.axis).unwrap(),
                g.value,
                g.source_id,
                g.label
            ])
        })
        .collect();
    let expected: Vec<Value> = e["guides"]
        .as_array()
        .expect("guides are an array")
        .iter()
        .filter(|guide| guide[2].as_str().is_some_and(|id| id.starts_with("layer:")))
        .cloned()
        .collect();
    check("guides", &Value::Array(expected), ids);

    let scale = build_transform(CAMERA, SCREEN, FIT).scale;
    let snapped = snap_rect_to_guides(
        &guides,
        Rect {
            x: 418.0,
            y: 323.0,
            width: 50.0,
            height: 40.0,
        },
        8.0 / scale,
    );
    check(
        "snap",
        &e["snap"],
        serde_json::json!({ "dx": snapped.dx, "dy": snapped.dy, "guides": snapped.guides }),
    );
}

#[test]
fn freehand_stroke() {
    let e = expected();
    let points: Vec<FreehandPoint> = (0..25)
        .map(|i| {
            let f = i as f64;
            FreehandPoint {
                x: f * 3.0 + f.sin() * 2.0,
                y: (f * 0.4).cos() * 10.0 + f,
                time: Some(f * 16.0 + (i % 3) as f64 * 4.0),
                ..Default::default()
            }
        })
        .collect();
    let options = FreehandStrokeOptions {
        min_distance: 2.0,
        simplify_tolerance: 0.5,
        smoothing: 0.8,
        velocity_width: Some(FreehandVelocityWidthOptions {
            scale: 8.0,
            ..Default::default()
        }),
        style: FreehandStrokeStyle {
            width: 6.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let stroke = build_freehand_stroke(&points, &options);
    let actual: Vec<f64> = stroke
        .points
        .iter()
        .flat_map(|p| [p.x, p.y, p.width.unwrap(), p.velocity.unwrap()])
        .collect();
    check_flat("strokePoints", &e["strokePoints"], &actual);
    let actual: Vec<f64> = stroke
        .path
        .segments
        .iter()
        .flat_map(|s| [s.cp1x, s.cp1y, s.cp2x, s.cp2y, s.x, s.y, s.width.unwrap()])
        .collect();
    check_flat("strokeSegments", &e["strokeSegments"], &actual);

    let mut builder = FreehandStrokeBuilder::new(FreehandStrokeOptions {
        min_distance: 4.0,
        ..Default::default()
    });
    let p = |x, y| FreehandPoint {
        x,
        y,
        ..Default::default()
    };
    builder.start_at(p(0.0, 0.0));
    for point in [p(1.0, 1.0), p(5.0, 0.0), p(6.0, 1.0), p(10.0, 3.0)] {
        builder.add_point(point);
    }
    let actual: Vec<f64> = builder
        .finish()
        .points
        .iter()
        .flat_map(|p| [p.x, p.y, p.width.unwrap()])
        .collect();
    check_flat("builder", &e["builder"], &actual);

    // Replay the outline as the canvas calls drawVariableWidthSamples makes
    // (M, edge L/Q.., arc, reversed edge, arc) and compare.
    let outline = freehand_outline(
        &stroke.path,
        WorldTransform {
            scale: 2.0,
            dx: 10.0,
            dy: 20.0,
        },
        &stroke.style,
    )
    .unwrap();
    let FreehandOutline::Ribbon {
        left,
        right,
        start,
        end,
    } = outline
    else {
        panic!("expected ribbon")
    };
    let mut calls: Vec<f64> = vec![left[0].x, left[0].y];
    let edge = |calls: &mut Vec<f64>, edge: &[Point]| {
        calls.extend([edge[0].x, edge[0].y]);
        for i in 1..edge.len() - 1 {
            calls.extend([
                edge[i].x,
                edge[i].y,
                (edge[i].x + edge[i + 1].x) * 0.5,
                (edge[i].y + edge[i + 1].y) * 0.5,
            ]);
        }
        let last = edge[edge.len() - 1];
        calls.extend([last.x, last.y]);
    };
    edge(&mut calls, &left);
    calls.extend([end.x, end.y, end.width / 2.0]);
    edge(&mut calls, &right.iter().rev().copied().collect::<Vec<_>>());
    calls.extend([start.x, start.y, start.width / 2.0]);
    check_flat("outline", &e["outline"], &calls);
}

#[test]
fn curves_and_histogram() {
    let e = expected();
    let cp = |x, y| ControlPoint { x, y };
    let lut = build_lut(
        &[
            cp(0.0, 0.1),
            cp(64.4, 0.3),
            cp(64.6, 0.9),
            cp(64.4, 0.5),
            cp(190.0, 0.6),
        ],
        CurveRange::Tone,
    );
    let idx = [0, 1, 30, 64, 65, 100, 128, 190, 220, 255];
    check("lut", &e["lut"], idx.map(|i| lut[i]));
    check_flat("sample", &e["sample"], &[sample_curve_value(&lut, 100.3)]);
    let ls = build_lut(&[cp(128.0, 1.8)], CurveRange::Ls);
    check("ls", &e["ls"], [0, 50, 128, 200, 255].map(|i| ls[i]));
    check(
        "normalized",
        &e["normalized"],
        normalize_points(
            &[cp(-3.0, 2.0), cp(10.5, 0.2), cp(10.4, 0.7)],
            CurveRange::Tone,
        ),
    );

    let (w, h) = (97, 61);
    let data: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            [
                (i * 7 % 256) as u8,
                (i * 13 % 256) as u8,
                (i * 3 % 256) as u8,
                if i % 11 == 0 { 0 } else { 255 },
            ]
        })
        .collect();
    let hist = build_luminance_histogram(w, h, &data, 255.0, 16, 1000);
    check("hist", &e["hist"], hist);
    let labels: Vec<String> = [-0.004, 0.125, f64::NAN]
        .iter()
        .map(|v| value_label(*v, 100.0))
        .collect();
    check("valueLabel", &e["valueLabel"], labels);
}

#[test]
fn crop_frames() {
    let e = expected();
    let start = Rect {
        x: 10.0,
        y: 20.0,
        width: 300.0,
        height: 200.0,
    };
    check(
        "resize",
        &e["resize"],
        resize_frame_from_handle(start, FrameResizeHandle::TopLeft, -12.5, 400.0),
    );
    check(
        "constrainCorner",
        &e["constrainCorner"],
        constrain_frame_to_aspect_ratio(
            start,
            FrameResizeHandle::BottomRight,
            37.3,
            5.0,
            16.0 / 9.0,
        ),
    );
    let ratio =
        resolve_crop_aspect_ratio(CropAspectRatioPreset::FourToFive, 0.0, 0.0).unwrap();
    check(
        "constrainEdge",
        &e["constrainEdge"],
        constrain_frame_to_aspect_ratio(start, FrameResizeHandle::Top, 0.0, -31.5, ratio),
    );
    let ratio = resolve_crop_aspect_ratio(CropAspectRatioPreset::Original, 1000.0, 750.0)
        .unwrap();
    check(
        "fit",
        &e["fit"],
        fit_frame_to_aspect_ratio(
            Rect {
                x: -5.0,
                y: 3.0,
                width: 301.0,
                height: 199.0,
            },
            ratio,
        ),
    );
}
