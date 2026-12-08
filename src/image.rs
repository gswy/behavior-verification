use crate::error::{CaptchaError, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage, imageops};
use imageproc::geometric_transformations::{Interpolation, rotate_about_center};
use std::io::Cursor;

pub fn decode(bytes: &[u8]) -> Result<DynamicImage> {
    if bytes.len() > 16 * 1024 * 1024 {
        return Err(CaptchaError::Image(
            "encoded image exceeds 16 MiB".to_owned(),
        ));
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(CaptchaError::from)
}

pub fn encode_data_url(image: &DynamicImage, format: &str) -> Result<String> {
    let normalized = format.to_ascii_lowercase();
    let (format, mime, image) = match normalized.as_str() {
        "jpg" | "jpeg" => (
            ImageFormat::Jpeg,
            "image/jpeg",
            DynamicImage::ImageRgb8(image.to_rgb8()),
        ),
        "png" => (
            ImageFormat::Png,
            "image/png",
            DynamicImage::ImageRgba8(image.to_rgba8()),
        ),
        "webp" => (ImageFormat::WebP, "image/webp", image.clone()),
        other => {
            return Err(CaptchaError::Image(format!(
                "unsupported image format: {other}"
            )));
        }
    };
    let mut output = Cursor::new(Vec::new());
    image.write_to(&mut output, format)?;
    Ok(format!(
        "data:{mime};base64,{}",
        STANDARD.encode(output.into_inner())
    ))
}

pub fn transparent(width: u32, height: u32) -> DynamicImage {
    DynamicImage::ImageRgba8(RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 0])))
}

pub fn overlay(base: &mut DynamicImage, cover: &DynamicImage, x: i64, y: i64) {
    let mut target = base.to_rgba8();
    imageops::overlay(&mut target, &cover.to_rgba8(), x, y);
    *base = DynamicImage::ImageRgba8(target);
}

pub fn cut_image(
    source: &DynamicImage,
    mask: &DynamicImage,
    x: u32,
    y: u32,
) -> Result<DynamicImage> {
    let source = source.to_rgba8();
    let mask = mask.to_rgba8();
    let (width, height) = mask.dimensions();
    if x.saturating_add(width) > source.width() || y.saturating_add(height) > source.height() {
        return Err(CaptchaError::Image("mask exceeds source image".to_owned()));
    }
    let mut output = RgbaImage::from_pixel(width, height, Rgba([0, 0, 0, 0]));
    for yy in 0..height {
        for xx in 0..width {
            if mask.get_pixel(xx, yy).0[3] > 100 {
                output.put_pixel(xx, yy, *source.get_pixel(x + xx, y + yy));
            }
        }
    }
    Ok(DynamicImage::ImageRgba8(output))
}

pub fn rotate(image: &DynamicImage, degrees: f32) -> DynamicImage {
    let source = image.to_rgba8();
    let rotated = rotate_about_center(
        &source,
        degrees.to_radians(),
        Interpolation::Bilinear,
        Rgba([0, 0, 0, 0]),
    );
    DynamicImage::ImageRgba8(rotated)
}

pub fn split_horizontal(image: &DynamicImage, y: u32) -> Result<(DynamicImage, DynamicImage)> {
    if y == 0 || y >= image.height() {
        return Err(CaptchaError::Image(
            "horizontal split is outside image".to_owned(),
        ));
    }
    Ok((
        image.crop_imm(0, 0, image.width(), y),
        image.crop_imm(0, y, image.width(), image.height() - y),
    ))
}

pub fn split_vertical(image: &DynamicImage, x: u32) -> Result<(DynamicImage, DynamicImage)> {
    if x == 0 || x >= image.width() {
        return Err(CaptchaError::Image(
            "vertical split is outside image".to_owned(),
        ));
    }
    Ok((
        image.crop_imm(0, 0, x, image.height()),
        image.crop_imm(x, 0, image.width() - x, image.height()),
    ))
}

pub fn concat_horizontal(left: &DynamicImage, right: &DynamicImage) -> DynamicImage {
    let width = left.width() + right.width();
    let height = left.height().max(right.height());
    let mut output = transparent(width, height);
    overlay(&mut output, left, 0, 0);
    overlay(&mut output, right, left.width() as i64, 0);
    output
}

pub fn concat_vertical(top: &DynamicImage, bottom: &DynamicImage) -> DynamicImage {
    let width = top.width().max(bottom.width());
    let height = top.height() + bottom.height();
    let mut output = transparent(width, height);
    overlay(&mut output, top, 0, 0);
    overlay(&mut output, bottom, 0, top.height() as i64);
    output
}
