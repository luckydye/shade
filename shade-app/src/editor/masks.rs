use super::state::EditorState;
use serde::{Deserialize, Serialize};
use shade_lib::{MaskData, MaskParams};

#[derive(Serialize, Deserialize, Debug)]
pub struct GradientMaskParams {
    pub layer_idx: usize,
    pub kind: String,
    // linear: x1, y1, x2, y2
    pub x1: Option<f32>,
    pub y1: Option<f32>,
    pub x2: Option<f32>,
    pub y2: Option<f32>,
    // radial: cx, cy, radius
    pub cx: Option<f32>,
    pub cy: Option<f32>,
    pub radius: Option<f32>,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct RemoveMaskParams {
    pub layer_idx: usize,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct CreateBrushMaskParams {
    pub layer_idx: usize,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct StampBrushMaskParams {
    pub layer_idx: usize,
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    pub softness: f32,
    pub erase: bool,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct GetMaskThumbnailParams {
    pub layer_idx: usize,
    pub max_w: u32,
    pub max_h: u32,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct MaskThumbnail {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl EditorState {
    pub fn apply_gradient_mask(
        &mut self,
        params: GradientMaskParams,
    ) -> Result<(), String> {
        self.layer_mut(params.layer_idx)?;
        let mut mask = MaskData::new_empty(self.canvas_width, self.canvas_height);
        let mp = match params.kind.as_str() {
            "linear" => {
                let x1 = params.x1.ok_or("linear gradient requires x1")?;
                let y1 = params.y1.ok_or("linear gradient requires y1")?;
                let x2 = params.x2.ok_or("linear gradient requires x2")?;
                let y2 = params.y2.ok_or("linear gradient requires y2")?;
                mask.fill_linear_gradient(x1, y1, x2, y2);
                MaskParams::Linear { x1, y1, x2, y2 }
            }
            "radial" => {
                let cx = params.cx.ok_or("radial gradient requires cx")?;
                let cy = params.cy.ok_or("radial gradient requires cy")?;
                let radius = params.radius.ok_or("radial gradient requires radius")?;
                mask.fill_radial_gradient(cx, cy, radius);
                MaskParams::Radial { cx, cy, radius }
            }
            other => return Err(format!("unknown gradient kind: {other}")),
        };
        self.stack.set_mask_with_params(params.layer_idx, mask, mp);
        Ok(())
    }

    pub fn remove_mask(&mut self, params: RemoveMaskParams) -> Result<(), String> {
        self.layer_mut(params.layer_idx)?;
        self.stack.remove_mask(params.layer_idx);
        Ok(())
    }

    pub fn create_brush_mask(
        &mut self,
        params: CreateBrushMaskParams,
    ) -> Result<(), String> {
        self.layer_mut(params.layer_idx)?;
        let (w, h) = (self.canvas_width, self.canvas_height);
        // Pixels live in the mask store; params get them synced on snapshot
        // (`synced_mask_params`), so history clones stay small.
        let mp = MaskParams::Brush {
            width: w,
            height: h,
            pixels: Vec::new(),
        };
        self.stack
            .set_mask_with_params(params.layer_idx, MaskData::new_empty(w, h), mp);
        Ok(())
    }

    /// Brush strokes mutate mask pixel data only; mask params (the shape
    /// visible in the layer-stack snapshot) don't change.
    pub fn stamp_brush_mask(
        &mut self,
        params: StampBrushMaskParams,
    ) -> Result<(), String> {
        let mask_id = self
            .layer_mut(params.layer_idx)?
            .mask
            .ok_or("layer has no mask")?;
        let data = self
            .stack
            .masks
            .get_mut(&mask_id)
            .ok_or("mask data missing")?;
        data.stamp_brush(
            params.cx,
            params.cy,
            params.radius,
            params.softness,
            params.erase,
        );
        self.stack.generation += 1;
        Ok(())
    }

    pub fn mask_thumbnail(
        &self,
        params: GetMaskThumbnailParams,
    ) -> Result<MaskThumbnail, String> {
        let mask_id = self
            .stack
            .layers
            .get(params.layer_idx)
            .ok_or("index out of bounds")?
            .mask
            .ok_or("layer has no mask")?;
        let data = self.stack.masks.get(&mask_id).ok_or("mask data missing")?;
        let (pixels, width, height) = data.get_thumbnail(params.max_w, params.max_h);
        Ok(MaskThumbnail {
            pixels,
            width,
            height,
        })
    }
}
