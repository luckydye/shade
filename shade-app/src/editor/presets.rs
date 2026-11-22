use super::state::{
    edit_layer_data, restore_fonts_into_stack, strip_asset_image_layers, PersistedLayerData,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const BUNDLED_PRESETS: &[(&str, &str)] = &[
    (
        "Clean Warm",
        include_str!("../../../shade-web/src/ui/bundled-presets/clean-warm.json"),
    ),
    (
        "Film",
        include_str!("../../../shade-web/src/ui/bundled-presets/film.json"),
    ),
];

#[derive(Serialize, Deserialize, Debug)]
pub struct PresetFile {
    pub version: u32,
    pub layers: Vec<shade_lib::LayerEntry>,
    #[serde(default)]
    pub mask_params: HashMap<shade_lib::MaskId, shade_lib::MaskParams>,
    #[serde(default)]
    pub fonts: HashMap<shade_lib::FontId, shade_lib::FontEntry>,
}

impl PresetFile {
    pub fn parse(json: &str) -> Result<Self, String> {
        let mut file: PresetFile = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if file.version != 1 {
            return Err(format!("unsupported preset version: {}", file.version));
        }
        strip_asset_image_layers(&mut file.layers, &mut file.mask_params);
        Ok(file)
    }

    /// A preset of the edits in `data`, with binary data inline. Added image
    /// layers are left out: a preset carries a look, not pictures.
    pub fn from_layer_data(mut data: PersistedLayerData) -> Self {
        strip_asset_image_layers(&mut data.layers, &mut data.mask_params);
        PresetFile {
            version: 1,
            layers: data.layers,
            mask_params: data.mask_params,
            fonts: data.fonts,
        }
    }

    /// Persistable edit data for applying this preset to an image that is not
    /// open (batch apply): only the non-image layers matter.
    pub fn to_layer_data(&self) -> PersistedLayerData {
        let mut stack = shade_lib::LayerStack::new();
        stack.add_image_layer(0, 1, 1);
        stack.layers.extend(self.layers.clone());
        stack.mask_params = self.mask_params.clone();
        restore_fonts_into_stack(&mut stack, &self.fonts);
        edit_layer_data(&stack)
    }
}

pub fn bundled_preset_json(name: &str) -> Option<&'static str> {
    BUNDLED_PRESETS
        .iter()
        .find(|(preset_name, _)| *preset_name == name)
        .map(|(_, json)| *json)
}
