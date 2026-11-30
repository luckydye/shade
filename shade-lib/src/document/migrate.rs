//! Saved edits in older formats, brought to the current one before parsing.
//!
//! [`EditData`](super::EditData) and [`Preset`](super::Preset) carry a
//! `version`. Each older version has one migration to the next, applied in
//! order on the JSON, after which parsing is strict: the structs have no
//! defaults for fields that only old saves lack.

use super::DocumentError;
use crate::{ColorWheel, TextAlign, TextAnchor};
use serde_json::{json, Map, Value};

/// The `EditData` version this build writes.
pub const EDIT_DATA_VERSION: u32 = 1;
/// The `Preset` version this build writes.
pub const PRESET_VERSION: u32 = 2;

/// Saved `EditData` JSON in the current format.
pub(crate) fn migrate_edit_data(mut value: Value) -> Result<Value, DocumentError> {
    if value.is_array() {
        // Bare `Vec<LayerEntry>` rows, from before edits had their own type.
        value = json!({ "layers": value });
    }
    let data = object(&mut value, "edit data")?;
    // Saves from before versions have no `version`: version 0.
    let version = match data.get("version") {
        None => 0,
        Some(version) => version_number(version)?,
    };
    match version {
        0 => edit_data_v0(data),
        EDIT_DATA_VERSION => {}
        other => return Err(DocumentError::EditDataVersion(other)),
    }
    data.insert("version".into(), json!(EDIT_DATA_VERSION));
    Ok(value)
}

/// Saved `Preset` JSON in the current format.
pub(crate) fn migrate_preset(mut value: Value) -> Result<Value, DocumentError> {
    let preset = object(&mut value, "preset")?;
    let version = version_number(
        preset
            .get("version")
            .ok_or_else(|| DocumentError::Json("preset has no version".into()))?,
    )?;
    match version {
        1 => preset_v1(preset),
        PRESET_VERSION => {}
        other => return Err(DocumentError::PresetVersion(other)),
    }
    preset.insert("version".into(), json!(PRESET_VERSION));
    Ok(value)
}

/// @deprecated Version 0: every save from before versions. Fields were only
/// ever added, so filling in the missing ones with the values their absence
/// meant gives version 1.
fn edit_data_v0(data: &mut Map<String, Value>) {
    fill(data, "mask_params", json!({}));
    fill(data, "fonts", json!({}));
    fill(data, "frame", Value::Null);
    fill(data, "background_color", Value::Null);
    fill(data, "image_transform", Value::Null);
    layers_v0(data);
    fonts_v0(data);
}

/// @deprecated Version 1 presets: their layers changed shape without a new
/// version, the same way version 0 edits did.
fn preset_v1(preset: &mut Map<String, Value>) {
    fill(preset, "mask_params", json!({}));
    fill(preset, "fonts", json!({}));
    layers_v0(preset);
    fonts_v0(preset);
}

/// Layers from before layer ids (id 0 gets a fresh one on load), names,
/// mask inversion and groups; colour ops from before the wheels; curves saved
/// as lookup tables only (no control points: the identity curve); text from
/// before alignment and anchors.
fn layers_v0(data: &mut Map<String, Value>) {
    let Some(Value::Array(layers)) = data.get_mut("layers") else {
        return;
    };
    for entry in layers.iter_mut().filter_map(Value::as_object_mut) {
        fill(entry, "id", json!(0));
        fill(entry, "name", Value::Null);
        fill(entry, "mask_inverted", json!(false));
        fill(entry, "grouped", json!(false));
        let Some(layer) = entry.get_mut("layer").and_then(Value::as_object_mut) else {
            continue;
        };
        if let Some(ops) = layer
            .get_mut("Adjustment")
            .and_then(|adjustment| adjustment.get_mut("ops"))
            .and_then(Value::as_array_mut)
        {
            for op in ops.iter_mut().filter_map(Value::as_object_mut) {
                op_v0(op);
            }
        }
        if let Some(style) = layer
            .get_mut("Text")
            .and_then(|text| text.get_mut("style"))
            .and_then(Value::as_object_mut)
        {
            fill(style, "align", to_json(TextAlign::default()));
            fill(style, "anchor", to_json(TextAnchor::default()));
        }
    }
}

fn op_v0(op: &mut Map<String, Value>) {
    if let Some(color) = op.get_mut("Color").and_then(Value::as_object_mut) {
        for wheel in ["lift", "gamma", "gain"] {
            fill(color, wheel, to_json(ColorWheel::default()));
        }
    }
    for curve in ["Curves", "LsCurve"] {
        if let Some(curve) = op.get_mut(curve).and_then(Value::as_object_mut) {
            if curve.get("control_points").is_none_or(Value::is_null) {
                curve.insert("control_points".into(), json!([]));
            }
        }
    }
}

/// Fonts from before system fonts (none were) and before stripping their
/// bytes (the blob was always there).
fn fonts_v0(data: &mut Map<String, Value>) {
    let Some(Value::Object(fonts)) = data.get_mut("fonts") else {
        return;
    };
    for font in fonts.values_mut().filter_map(Value::as_object_mut) {
        fill(font, "blob", json!(""));
        fill(font, "system", json!(false));
    }
}

fn fill(object: &mut Map<String, Value>, key: &str, value: Value) {
    object.entry(key).or_insert(value);
}

fn to_json(value: impl serde::Serialize) -> Value {
    serde_json::to_value(value).expect("plain values serialize")
}

fn object<'a>(
    value: &'a mut Value,
    what: &str,
) -> Result<&'a mut Map<String, Value>, DocumentError> {
    value
        .as_object_mut()
        .ok_or_else(|| DocumentError::Json(format!("{what} is not an object")))
}

fn version_number(version: &Value) -> Result<u32, DocumentError> {
    version
        .as_u64()
        .and_then(|version| u32::try_from(version).ok())
        .ok_or_else(|| DocumentError::Json(format!("invalid version {version}")))
}
