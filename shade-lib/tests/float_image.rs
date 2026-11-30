//! Building a `FloatImage` from 8-bit sRGB input matches converting the same
//! pixels as floats.

use shade_lib::{to_acescct_f32, ColorSpace, Error, FloatImage};

const WIDTH: u32 = 16;
const HEIGHT: u32 = 16;

/// Every byte value in every channel, with varying alpha.
fn rgba8() -> Vec<u8> {
    (0..WIDTH * HEIGHT)
        .flat_map(|i| {
            let v = i as u8;
            [v, v.wrapping_mul(7), 255 - v, v.wrapping_add(128)]
        })
        .collect()
}

#[test]
fn rgba8_matches_the_float_conversion() {
    let rgba = rgba8();
    let image = FloatImage::from_srgb8_rgba(WIDTH, HEIGHT, &rgba).unwrap();
    let mut expected: Vec<f32> = rgba.iter().map(|&v| f32::from(v) / 255.0).collect();
    to_acescct_f32(&mut expected, &ColorSpace::Srgb);
    assert_eq!((image.width, image.height), (WIDTH, HEIGHT));
    for (got, want) in image.pixels.iter().zip(&expected) {
        assert!((got - want).abs() < 1e-5, "{got} vs {want}");
    }
}

#[test]
fn bgra8_is_rgba8_with_red_and_blue_swapped() {
    let rgba = rgba8();
    let bgra: Vec<u8> = rgba
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0], p[3]])
        .collect();
    let from_rgba = FloatImage::from_srgb8_rgba(WIDTH, HEIGHT, &rgba).unwrap();
    let from_bgra = FloatImage::from_srgb8_bgra(WIDTH, HEIGHT, &bgra).unwrap();
    assert_eq!(from_rgba.pixels, from_bgra.pixels);
}

#[test]
fn wrong_size_is_an_error() {
    let short = vec![0u8; (WIDTH * HEIGHT * 4 - 1) as usize];
    assert!(matches!(
        FloatImage::from_srgb8_bgra(WIDTH, HEIGHT, &short),
        Err(Error::InvalidImage(_))
    ));
}
