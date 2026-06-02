//! Regression: selecting a font whose variable default instance weight differs
//! from the layer's requested weight (Noto Sans KR defaults to Thin=100) must
//! still shape with THAT font. cosmic-text's default_font_match_key only
//! considers weight_diff==0 faces, so without passing each face's own weight as
//! Attrs::weight, picking Noto silently rendered Inter (same pixels).
use shade_lib::{FloatImage, LayerStack, PreviewCrop, Renderer, TextContent, TextStyle,
    DEFAULT_FONT_BYTES, DEFAULT_FONT_FAMILY, FALLBACK_FONT_BYTES, FALLBACK_FONT_FAMILY};
use std::collections::HashMap;

fn solid(w:u32,h:u32)->FloatImage{FloatImage{pixels:vec![1.0f32;(w*h*4)as usize].into(),width:w,height:h}}

async fn dark_for(select_noto: bool) -> Option<usize> {
    let r = match Renderer::new().await { Ok(r)=>r, Err(e) if e.to_string().contains("No suitable wgpu adapter")=>{eprintln!("SKIP");return None;} Err(e)=>panic!("{e}") };
    let (w,h)=(800u32,400u32);
    let mut s=LayerStack::new();
    s.add_image_layer(1,w,h);
    let inter=s.add_font(FALLBACK_FONT_FAMILY, FALLBACK_FONT_BYTES.to_vec());
    let noto=s.add_font(DEFAULT_FONT_FAMILY, DEFAULT_FONT_BYTES.to_vec());
    let fid = if select_noto { noto } else { inter };
    let mut st=TextStyle::new(fid,120.0); st.color=[0.0,0.0,0.0,1.0];
    s.add_text_layer(TextContent::new("Ag"), st);
    if let shade_lib::Layer::Text{transform,..}=&mut s.layers[1].layer { transform.tx=50.0; transform.ty=250.0; }
    let mut src=HashMap::new(); src.insert(1u64, solid(w,h));
    let px=r.render_stack_preview(&s,&src,w,h,w,h,None as Option<PreviewCrop>).await.unwrap();
    Some(px.chunks_exact(4).filter(|c| c[0]<128).count())
}

#[tokio::test]
async fn selecting_noto_shapes_with_noto_not_inter() {
    if let Some(inter)=dark_for(false).await {
        let noto=dark_for(true).await.unwrap();
        eprintln!("inter_sel={inter} noto_sel={noto}");
        assert!(noto != inter, "selecting Noto rendered identical pixels to Inter — wrong font used");
    }
}
