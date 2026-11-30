//! Saves in older formats load through their migrations: the fixtures are
//! saves from before versions (`edit_data_v0_*`) and the presets bundled with
//! the web build (`preset_v1_*`). Loading needs no GPU.

use shade_lib::document::{
    Document, DocumentError, EditData, Preset, EDIT_DATA_VERSION, PRESET_VERSION,
};
use shade_lib::{AdjustmentOp, BlendMode, ColorWheel, Layer, LayerId, TextAlign};
use std::collections::HashSet;
use std::path::Path;

const WIDTH: u32 = 64;
const HEIGHT: u32 = 48;

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/saves").join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Load the saved edits `name` into a fresh document, as the apps do.
fn open(name: &str) -> Document {
    let data = EditData::parse(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(data.version, EDIT_DATA_VERSION, "{name} migrates to the current version");
    let mut doc = Document::with_base_image(1, WIDTH, HEIGHT);
    let lost = doc.replace_edits(data).unwrap();
    assert!(lost.is_empty(), "{name}: every mask is rebuilt");
    doc
}

/// Saving and loading again changes nothing: the migrated document is in the
/// current format.
fn assert_round_trips(doc: &Document) {
    let saved = serde_json::to_string(&doc.edit_data()).unwrap();
    let mut reopened = Document::with_base_image(1, WIDTH, HEIGHT);
    reopened.replace_edits(EditData::parse(&saved).unwrap()).unwrap();
    assert_eq!(
        serde_json::to_value(reopened.edit_data()).unwrap(),
        serde_json::to_value(doc.edit_data()).unwrap()
    );
}

fn assert_unique_ids(doc: &Document) {
    let ids: HashSet<LayerId> = doc.stack().layers().iter().map(|entry| entry.id).collect();
    assert_eq!(ids.len(), doc.stack().layers().len(), "layer ids are unique");
    assert!(!ids.contains(&LayerId(0)), "old layers get real ids");
}

fn ops(doc: &Document, index: usize) -> &[AdjustmentOp] {
    match &doc.stack().layers()[index].layer {
        Layer::Adjustment { ops } => ops,
        other => panic!("layer {index} is not an adjustment layer: {other:?}"),
    }
}

#[test]
fn bare_layer_rows_from_before_edit_data() {
    let doc = open("edit_data_v0_bare_layers.json");
    assert_eq!(doc.stack().layers().len(), 2, "base image and one adjustment layer");
    assert_unique_ids(&doc);
    let entry = &doc.stack().layers()[1];
    assert_eq!(entry.name, None);
    assert!(!entry.mask_inverted && !entry.grouped);
    let [_, AdjustmentOp::Color(color), AdjustmentOp::Curves(curves)] = ops(&doc, 1) else {
        panic!("tone, colour and curves ops");
    };
    assert_eq!(color.saturation, 1.1);
    assert_eq!(
        (color.lift, color.gamma, color.gain),
        (ColorWheel::default(), ColorWheel::default(), ColorWheel::default()),
        "edits from before the colour wheels get neutral wheels"
    );
    assert!(curves.is_identity(), "a curve saved without control points is the identity");
    assert_round_trips(&doc);
}

#[test]
fn masks_from_before_text_layers() {
    let doc = open("edit_data_v0_masks.json");
    let entry = &doc.stack().layers()[1];
    assert_eq!(entry.name.as_deref(), Some("Sky"));
    assert_eq!(entry.blend_mode, BlendMode::Multiply);
    let mask = entry.mask.expect("the mask survives");
    assert_eq!(doc.stack().masks()[&mask].width, WIDTH);
    let [_, AdjustmentOp::LsCurve(curve)] = ops(&doc, 1) else {
        panic!("tone and luminance-saturation curve ops");
    };
    assert!(curve.is_identity());
    assert!(doc.stack().frame().is_none());
    assert_round_trips(&doc);
}

#[test]
fn text_from_before_alignment_and_system_fonts() {
    let doc = open("edit_data_v0_text.json");
    let Layer::Text { style, content, transform } = &doc.stack().layers()[1].layer else {
        panic!("a text layer");
    };
    assert_eq!(content.text, "Hello");
    assert_eq!(style.align, TextAlign::default());
    assert_eq!((transform.tx, transform.ty), (10.0, 20.0));
    let font = &doc.stack().fonts()[&style.font_id];
    assert_eq!(font.family, "Uploaded");
    assert!(!font.system, "fonts saved before system fonts are uploads");
    assert_eq!(font.blob.as_slice(), b"font-bytes");
    let frame = doc.stack().frame().expect("the frame survives");
    assert_eq!((frame.x, frame.width), (4.0, 56.0));
    assert_round_trips(&doc);
}

#[test]
fn groups_and_inverted_masks_from_before_layer_ids() {
    let doc = open("edit_data_v0_groups.json");
    assert_unique_ids(&doc);
    let layers = doc.stack().layers();
    assert!(layers[1].grouped && layers[1].mask_inverted);
    assert!(matches!(layers[2].layer, Layer::Group { collapsed: false }));
    assert_eq!(layers[2].opacity, 0.5);
    assert_eq!(doc.stack().background_color(), Some([0.1, 0.1, 0.1, 1.0]));
    let [AdjustmentOp::Color(color)] = ops(&doc, 1) else {
        panic!("one colour op");
    };
    assert_eq!(color.lift.x, 0.1, "saved wheels are kept");
    assert_round_trips(&doc);
}

#[test]
fn bundled_presets_from_the_web_build() {
    for (name, layer_count) in [("preset_v1_film.json", 6), ("preset_v1_clean_warm.json", 1)] {
        let preset = Preset::parse(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(preset.version, PRESET_VERSION, "{name} migrates");
        assert_eq!(preset.layers.len(), layer_count, "{name}");
        let saved = serde_json::to_string(&preset).unwrap();
        let mut doc = Document::with_base_image(1, WIDTH, HEIGHT);
        let lost = doc.apply_preset(preset).unwrap();
        assert!(lost.is_empty(), "{name}: masks rebuilt");
        assert_eq!(doc.stack().layers().len(), layer_count + 1, "{name}");
        assert_unique_ids(&doc);
        let reparsed = Preset::parse(&saved).unwrap();
        assert_eq!(serde_json::to_string(&reparsed).unwrap(), saved, "{name} round-trips");
    }
}

#[test]
fn unknown_versions_are_errors() {
    let newer = format!(r#"{{"version": {}, "layers": []}}"#, EDIT_DATA_VERSION + 1);
    assert!(matches!(
        EditData::parse(&newer),
        Err(DocumentError::EditDataVersion(v)) if v == EDIT_DATA_VERSION + 1
    ));
    let newer = format!(r#"{{"version": {}, "layers": []}}"#, PRESET_VERSION + 1);
    assert!(matches!(
        Preset::parse(&newer),
        Err(DocumentError::PresetVersion(v)) if v == PRESET_VERSION + 1
    ));
}

#[test]
fn current_saves_are_parsed_strictly() {
    // Version 1 edits must carry their fields; only version 0 is filled in.
    let missing = format!(
        r#"{{"version": {EDIT_DATA_VERSION}, "layers": [{{"layer": {{"Adjustment": {{"ops": []}}}}}}]}}"#
    );
    assert!(matches!(EditData::parse(&missing), Err(DocumentError::Json(_))));
}
