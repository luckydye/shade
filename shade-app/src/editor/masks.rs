use super::state::EditorState;
use serde::{Deserialize, Serialize};
use shade_lib::document::{Edit, NewMask};
use shade_lib::LayerId;

/// The shape of a gradient mask.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum GradientKind {
    Linear,
    Radial,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct GradientMaskParams {
    pub layer: LayerId,
    pub kind: GradientKind,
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
    pub layer: LayerId,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct SetMaskInvertedParams {
    pub layer: LayerId,
    pub inverted: bool,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct TransferMaskParams {
    pub from: LayerId,
    pub to: LayerId,
    /// Keep the mask on `from` too (the target gets its own copy).
    pub copy: bool,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct CreateBrushMaskParams {
    pub layer: LayerId,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct StampBrushMaskParams {
    pub layer: LayerId,
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    pub softness: f32,
    pub erase: bool,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct GetMaskThumbnailParams {
    pub layer: LayerId,
    pub max_w: u32,
    pub max_h: u32,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct ApplySubjectMaskParams {
    pub layer: LayerId,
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
        let layer = params.layer;
        let mask = match params.kind {
            GradientKind::Linear => NewMask::Linear {
                x1: params.x1.ok_or("linear gradient requires x1")?,
                y1: params.y1.ok_or("linear gradient requires y1")?,
                x2: params.x2.ok_or("linear gradient requires x2")?,
                y2: params.y2.ok_or("linear gradient requires y2")?,
            },
            GradientKind::Radial => NewMask::Radial {
                cx: params.cx.ok_or("radial gradient requires cx")?,
                cy: params.cy.ok_or("radial gradient requires cy")?,
                radius: params.radius.ok_or("radial gradient requires radius")?,
            },
        };
        self.edit(Edit::SetMask { layer, mask }).map(drop)
    }

    pub fn remove_mask(&mut self, params: RemoveMaskParams) -> Result<(), String> {
        let layer = params.layer;
        self.edit(Edit::RemoveMask { layer }).map(drop)
    }

    /// Move layer `from`'s mask, with its inversion, onto `to`, or with
    /// `copy` give `to` a copy of it ([`Edit::TransferMask`]).
    pub fn transfer_mask(&mut self, params: TransferMaskParams) -> Result<(), String> {
        let (from, to) = (params.from, params.to);
        self.edit(Edit::TransferMask {
            from,
            to,
            copy: params.copy,
        })
        .map(drop)
    }

    /// Flip how the layer's mask is interpreted when compositing.
    pub fn set_mask_inverted(
        &mut self,
        params: SetMaskInvertedParams,
    ) -> Result<(), String> {
        let layer = params.layer;
        self.edit(Edit::SetMaskInverted {
            layer,
            inverted: params.inverted,
        })
        .map(drop)
    }

    pub fn create_brush_mask(
        &mut self,
        params: CreateBrushMaskParams,
    ) -> Result<(), String> {
        let layer = params.layer;
        self.edit(Edit::SetMask {
            layer,
            mask: NewMask::Brush,
        })
        .map(drop)
    }

    pub fn stamp_brush_mask(
        &mut self,
        params: StampBrushMaskParams,
    ) -> Result<(), String> {
        let layer = params.layer;
        self.edit(Edit::StampBrush {
            layer,
            cx: params.cx,
            cy: params.cy,
            radius: params.radius,
            softness: params.softness,
            erase: params.erase,
        })
        .map(drop)
    }

    /// Install a subject mask produced by the segmenter. `pixels` is a
    /// canvas-sized R8 alpha buffer.
    pub fn apply_subject_mask(
        &mut self,
        params: ApplySubjectMaskParams,
    ) -> Result<(), String> {
        let canvas = (self.doc.width(), self.doc.height());
        if (params.width, params.height) != canvas {
            return Err(format!(
                "subject mask is {}x{}, canvas is {}x{}",
                params.width, params.height, canvas.0, canvas.1
            ));
        }
        let layer = params.layer;
        self.edit(Edit::SetMask {
            layer,
            mask: NewMask::Subject {
                pixels: params.pixels,
            },
        })
        .map(drop)
    }

    pub fn mask_thumbnail(
        &self,
        params: GetMaskThumbnailParams,
    ) -> Result<MaskThumbnail, String> {
        let stack = self.doc.stack();
        let mask_id = self
            .entry(params.layer)?
            .mask
            .ok_or("layer has no mask")?;
        let data = stack.masks().get(&mask_id).ok_or("mask data missing")?;
        let (pixels, width, height) = data.get_thumbnail(params.max_w, params.max_h);
        Ok(MaskThumbnail {
            pixels,
            width,
            height,
        })
    }
}
