//! PNG install icons rendered from a custom PNG or WebP logo.
//!
//! Some platforms install only with a PNG icon of a known size (Android's
//! installed app icon among them), so the SVG wrappers are not enough there.

use std::io::Cursor;
use std::path::Path;

use image::imageops::{self, FilterType};
use image::{ImageReader, Rgba, RgbaImage};

/// Square size of the rendered icon.
pub(super) const SIZE: u32 = 512;
/// Uploaded branding assets are small; refuse to decode anything that would
/// need more than this.
const MAX_DECODE_ALLOCATION: u64 = 64 * 1024 * 1024;
/// The maskable icon keeps the logo inside the platform's safe zone (the same
/// 75% the SVG maskable icon uses) on the manifest's background color.
const MASKABLE_BACKGROUND: Rgba<u8> = Rgba([0x0f, 0x17, 0x2a, 0xff]);

pub(super) fn render(source: &Path, maskable: bool) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(source).map_err(|error| error.to_string())?;
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|error| error.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODE_ALLOCATION);
    reader.limits(limits);
    let logo = reader
        .decode()
        .map_err(|error| error.to_string())?
        .to_rgba8();
    if logo.width() == 0 || logo.height() == 0 {
        return Err("empty icon".into());
    }

    let (mut canvas, area) = if maskable {
        (
            RgbaImage::from_pixel(SIZE, SIZE, MASKABLE_BACKGROUND),
            SIZE * 3 / 4,
        )
    } else {
        (RgbaImage::new(SIZE, SIZE), SIZE)
    };
    // Fit inside the area, keeping the aspect ratio.
    let scale = f64::from(area) / f64::from(logo.width().max(logo.height()));
    let width = ((f64::from(logo.width()) * scale).round() as u32).clamp(1, area);
    let height = ((f64::from(logo.height()) * scale).round() as u32).clamp(1, area);
    let fitted = imageops::resize(&logo, width, height, FilterType::Lanczos3);
    imageops::overlay(
        &mut canvas,
        &fitted,
        i64::from((SIZE - width) / 2),
        i64::from((SIZE - height) / 2),
    );

    let mut output = Vec::new();
    let mut encoder = png::Encoder::new(&mut output, SIZE, SIZE);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
    writer
        .write_image_data(canvas.as_raw())
        .map_err(|error| error.to_string())?;
    writer.finish().map_err(|error| error.to_string())?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::{SIZE, render};
    use image::{ImageFormat, Rgba, RgbaImage};

    fn write_logo(dir: &std::path::Path, name: &str, format: ImageFormat) -> std::path::PathBuf {
        // A wide red logo: fitting it must keep the aspect ratio.
        let logo = RgbaImage::from_pixel(200, 100, Rgba([255, 0, 0, 255]));
        let path = dir.join(name);
        logo.save_with_format(&path, format).expect("logo");
        path
    }

    #[test]
    fn renders_a_centered_square_png_from_png_and_webp() {
        let temp = tempfile::tempdir().expect("tempdir");
        for (name, format) in [
            ("logo.png", ImageFormat::Png),
            ("logo.webp", ImageFormat::WebP),
        ] {
            let source = write_logo(temp.path(), name, format);
            let icon = image::load_from_memory_with_format(
                &render(&source, false).expect("icon"),
                ImageFormat::Png,
            )
            .expect("png")
            .to_rgba8();
            assert_eq!(icon.dimensions(), (SIZE, SIZE));
            // Red across the middle, transparent above and below the 2:1 logo.
            assert_eq!(icon.get_pixel(SIZE / 2, SIZE / 2)[0], 255);
            assert_eq!(icon.get_pixel(SIZE / 2, 10)[3], 0);
        }
    }

    #[test]
    fn maskable_icon_keeps_the_logo_inside_the_safe_zone() {
        let temp = tempfile::tempdir().expect("tempdir");
        let source = write_logo(temp.path(), "logo.png", ImageFormat::Png);
        let icon = image::load_from_memory_with_format(
            &render(&source, true).expect("icon"),
            ImageFormat::Png,
        )
        .expect("png")
        .to_rgba8();
        assert_eq!(icon.get_pixel(5, SIZE / 2).0, [0x0f, 0x17, 0x2a, 0xff]);
        assert_eq!(icon.get_pixel(SIZE / 2, SIZE / 2).0, [255, 0, 0, 255]);
    }

    #[test]
    fn refuses_what_is_not_an_image() {
        let temp = tempfile::tempdir().expect("tempdir");
        let source = temp.path().join("logo.png");
        std::fs::write(&source, b"not an image").expect("write");
        assert!(render(&source, false).is_err());
    }
}
