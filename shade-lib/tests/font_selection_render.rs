//! Regression: selecting a font whose variable default instance weight differs
//! from the layer's requested weight (Noto Sans KR defaults to Thin=100) must
//! still shape with THAT font. cosmic-text's default_font_match_key only
//! considers weight_diff==0 faces, so without passing each face's own weight as
//! Attrs::weight, picking Noto silently rendered Inter (same pixels).
use shade_lib::document::{Document, Edit};
use shade_lib::{
    AffineTransform, FloatImage, RenderRequest, Renderer, TextStyle, DEFAULT_FONT_BYTES,
    DEFAULT_FONT_FAMILY, FALLBACK_FONT_BYTES, FALLBACK_FONT_FAMILY,
};
use std::collections::HashMap;

fn solid(w: u32, h: u32) -> FloatImage {
    FloatImage {
        pixels: vec![1.0f32; (w * h * 4) as usize].into(),
        width: w,
        height: h,
    }
}

async fn dark_for(select_noto: bool) -> Option<usize> {
    let r = match Renderer::new().await {
        Ok(r) => r,
        Err(e) if e.to_string().contains("No suitable wgpu adapter") => {
            eprintln!("SKIP");
            return None;
        }
        Err(e) => panic!("{e}"),
    };
    let (w, h) = (800u32, 400u32);
    let mut doc = Document::with_base_image(1, w, h);
    let inter = doc.add_font(FALLBACK_FONT_FAMILY, FALLBACK_FONT_BYTES.to_vec());
    let noto = doc.add_font(DEFAULT_FONT_FAMILY, DEFAULT_FONT_BYTES.to_vec());
    let font_id = if select_noto { noto } else { inter };
    let text = doc
        .apply(Edit::AddTextLayer {
            content: "Ag".into(),
            font_id,
            size_px: 120.0,
        })
        .unwrap()
        .expect("adding a layer returns its id");
    let mut style = TextStyle::new(font_id, 120.0);
    style.color = [0.0, 0.0, 0.0, 1.0];
    doc.apply(Edit::SetTextStyle { layer: text, style }).unwrap();
    doc.apply(Edit::SetTextTransform {
        layer: text,
        transform: AffineTransform {
            tx: 50.0,
            ty: 250.0,
            ..AffineTransform::default()
        },
    })
    .unwrap();
    let src = HashMap::from([(1u64, solid(w, h))]);
    let px = r
        .render(doc.stack(), &src, &RenderRequest::full(w, h))
        .await
        .unwrap()
        .pixels;
    Some(px.chunks_exact(4).filter(|c| c[0] < 128).count())
}

#[tokio::test]
async fn selecting_noto_shapes_with_noto_not_inter() {
    if let Some(inter) = dark_for(false).await {
        let noto = dark_for(true).await.unwrap();
        eprintln!("inter_sel={inter} noto_sel={noto}");
        assert!(
            noto != inter,
            "selecting Noto rendered identical pixels to Inter — wrong font used"
        );
    }
}
