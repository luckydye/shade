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
pub struct SetMaskInvertedParams {
    pub layer_idx: usize,
    pub inverted: bool,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct TransferMaskParams {
    pub from_idx: usize,
    pub to_idx: usize,
    /// Keep the mask on `from_idx` too (the target gets its own copy).
    pub copy: bool,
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
pub struct ApplySubjectMaskParams {
    pub layer_idx: usize,
    pub width: u32,
    pub height: u32,
    /// Tightly packed R8 alpha, canvas-sized.
    pub pixels: Vec<u8>,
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

    /// Move layer `from_idx`'s mask, with its inversion, onto `to_idx`, or with
    /// `copy` give `to_idx` a copy of it. A mask already on `to_idx` is
    /// replaced. Masks are canvas-sized, so any layer can take any mask.
    pub fn transfer_mask(&mut self, params: TransferMaskParams) -> Result<(), String> {
        let TransferMaskParams {
            from_idx,
            to_idx,
            copy,
        } = params;
        self.layer_mut(to_idx)?;
        let source = self.layer_mut(from_idx)?;
        let id = source.mask.ok_or("layer has no mask")?;
        let inverted = source.mask_inverted;
        if from_idx == to_idx {
            return Ok(());
        }
        self.stack.remove_mask(to_idx);
        if copy {
            let mask = self.stack.masks[&id].clone();
            match self.stack.mask_params.get(&id).cloned() {
                Some(mask_params) => self.stack.set_mask_with_params(to_idx, mask, mask_params),
                None => self.stack.set_mask(to_idx, mask),
            };
        } else {
            let source = &mut self.stack.layers[from_idx];
            source.mask = None;
            source.mask_inverted = false;
            self.stack.layers[to_idx].mask = Some(id);
        }
        self.stack.layers[to_idx].mask_inverted = inverted;
        self.stack.generation += 1;
        Ok(())
    }

    /// Flip how the layer's mask is interpreted when compositing.
    pub fn set_mask_inverted(
        &mut self,
        params: SetMaskInvertedParams,
    ) -> Result<(), String> {
        let layer = self.layer_mut(params.layer_idx)?;
        if layer.mask.is_none() {
            return Err("layer has no mask".into());
        }
        if layer.mask_inverted != params.inverted {
            layer.mask_inverted = params.inverted;
            self.stack.generation += 1;
        }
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

    /// Install a subject mask produced by the segmenter. `pixels` is a
    /// canvas-sized R8 alpha buffer; the params embed its PNG so the mask
    /// survives reload and sync.
    pub fn apply_subject_mask(
        &mut self,
        params: ApplySubjectMaskParams,
    ) -> Result<(), String> {
        if (params.width, params.height) != (self.canvas_width, self.canvas_height) {
            return Err(format!(
                "subject mask is {}x{}, canvas is {}x{}",
                params.width, params.height, self.canvas_width, self.canvas_height
            ));
        }
        self.layer_mut(params.layer_idx)?;
        let mask = MaskData::from_r8(params.width, params.height, params.pixels)
            .map_err(|e| e.to_string())?;
        let mp = MaskParams::Subject {
            width: params.width,
            height: params.height,
            pixels: mask.encode_png(),
        };
        self.stack.set_mask_with_params(params.layer_idx, mask, mp);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Base image and two adjustments; layer 1 has an inverted radial mask.
    fn state_with_mask() -> EditorState {
        let mut st = EditorState::default();
        st.stack.add_image_layer(1, st.canvas_width, st.canvas_height);
        st.add_layer("adjustment").unwrap();
        st.add_layer("adjustment").unwrap();
        st.apply_gradient_mask(GradientMaskParams {
            layer_idx: 1,
            kind: "radial".into(),
            x1: None,
            y1: None,
            x2: None,
            y2: None,
            cx: Some(10.0),
            cy: Some(10.0),
            radius: Some(5.0),
        })
        .unwrap();
        st.stack.layers[1].mask_inverted = true;
        st
    }

    #[test]
    fn moving_a_mask_takes_it_and_its_inversion_off_the_source() {
        let mut st = state_with_mask();
        let id = st.stack.layers[1].mask.unwrap();
        st.transfer_mask(TransferMaskParams {
            from_idx: 1,
            to_idx: 2,
            copy: false,
        })
        .unwrap();
        assert_eq!(st.stack.layers[1].mask, None);
        assert!(!st.stack.layers[1].mask_inverted);
        assert_eq!(st.stack.layers[2].mask, Some(id));
        assert!(st.stack.layers[2].mask_inverted);
        assert_eq!(st.stack.masks.len(), 1);
    }

    #[test]
    fn copying_a_mask_gives_the_target_its_own_and_replaces_its_old_one() {
        let mut st = state_with_mask();
        st.create_brush_mask(CreateBrushMaskParams { layer_idx: 2 }).unwrap();
        let (source, replaced) = (st.stack.layers[1].mask.unwrap(), st.stack.layers[2].mask.unwrap());
        st.transfer_mask(TransferMaskParams {
            from_idx: 1,
            to_idx: 2,
            copy: true,
        })
        .unwrap();
        let copy = st.stack.layers[2].mask.unwrap();
        assert_eq!(st.stack.layers[1].mask, Some(source));
        assert_ne!(copy, source);
        assert!(!st.stack.masks.contains_key(&replaced), "the old target mask is dropped");
        assert!(matches!(
            st.stack.mask_params.get(&copy),
            Some(MaskParams::Radial { .. })
        ));
        assert!(st.stack.layers[2].mask_inverted);
    }
}
