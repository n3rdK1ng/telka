//! QR codes for the window.

use qrcodegen::{QrCode, QrCodeEcc};
use slint::{Image, Rgb8Pixel, SharedPixelBuffer};

/// Around the code, in modules. The standard asks for four; two are enough for phones.
const MARGIN: i32 = 2;
/// `Theme.text` and `Theme.background`: dark on light, because not every camera app reads the
/// inverse.
const LIGHT: [u8; 3] = [0xed; 3];
const DARK: [u8; 3] = [0x0a; 3];

/// One pixel per module, for the window to enlarge. Empty if `text` is empty or too long.
pub fn image(text: &str) -> Image {
    if text.is_empty() {
        return Image::default();
    }
    // Raises the level by itself where that needs no larger code.
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Low) else {
        return Image::default();
    };
    let range = -MARGIN..code.size() + MARGIN;
    let side = range.len() as u32;
    let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(side, side);
    let modules = range
        .clone()
        .flat_map(|y| range.clone().map(move |x| (x, y)));
    for (pixel, (x, y)) in pixels.make_mut_slice().iter_mut().zip(modules) {
        *pixel = if code.get_module(x, y) { DARK } else { LIGHT }.into();
    }
    Image::from_rgb8(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_one_pixel_per_module() {
        let picture = image("http://192.168.100.100:8080").to_rgb8().unwrap();
        // Version 2 has 25 modules.
        assert_eq!((picture.width(), picture.height()), (29, 29));
        let at = |x: usize, y: usize| <[u8; 3]>::from(picture.as_slice()[y * 29 + x]);
        // The corner of the finder pattern, inside the margin.
        assert_eq!([at(1, 1), at(2, 2), at(3, 3)], [LIGHT, DARK, LIGHT]);
        assert_eq!([at(26, 2), at(2, 26), at(27, 27)], [DARK, DARK, LIGHT]);
    }

    #[test]
    fn shows_nothing_for_unusable_text() {
        assert_eq!(image("").size().width, 0);
        assert_eq!(image(&"x".repeat(5000)).size().width, 0);
    }
}
