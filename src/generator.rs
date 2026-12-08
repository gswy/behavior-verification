use crate::error::{CaptchaError, Result};
use crate::image::{self, encode_data_url};
use crate::protocol::{CaptchaResponse, GenerateParam, captcha_type};
use crate::resource::{
    ACTIVE_IMAGE, FIXED_IMAGE, ImageCaptchaResourceManager, MASK_IMAGE, ResourceMap,
};
use ::image::{DynamicImage, Rgba, RgbaImage, imageops};
use ab_glyph::PxScale;
use imageproc::drawing::{draw_filled_circle_mut, draw_line_segment_mut, draw_text_mut};
use rand::Rng;
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, Debug, Serialize)]
pub struct ImageCaptchaInfo {
    pub captcha_type: String,
    pub background_image: Option<String>,
    pub template_image: Option<String>,
    pub background_image_tag: Option<String>,
    pub template_image_tag: Option<String>,
    pub background_image_width: Option<u32>,
    pub background_image_height: Option<u32>,
    pub template_image_width: Option<u32>,
    pub template_image_height: Option<u32>,
    pub random_x: Option<u32>,
    pub tolerant: Option<f32>,
    pub view_data: Option<Value>,
    pub internal_data: Value,
}

impl ImageCaptchaInfo {
    pub fn response(&self, id: impl Into<String>) -> CaptchaResponse {
        CaptchaResponse {
            id: id.into(),
            captcha_type: self.captcha_type.clone(),
            background_image: self.background_image.clone(),
            template_image: self.template_image.clone(),
            background_image_tag: self.background_image_tag.clone(),
            template_image_tag: self.template_image_tag.clone(),
            background_image_width: self.background_image_width,
            background_image_height: self.background_image_height,
            template_image_width: self.template_image_width,
            template_image_height: self.template_image_height,
            data: self.view_data.clone(),
        }
    }
}

pub trait ImageCaptchaGenerator: Send + Sync {
    fn generate(&self, param: &GenerateParam) -> Result<ImageCaptchaInfo>;

    fn close(&self) -> Result<()> {
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub struct ImageTransformData {
    pub background_image: Option<String>,
    pub template_image: Option<String>,
}

pub trait ImageTransform: Send + Sync {
    fn transform(
        &self,
        param: &GenerateParam,
        background: Option<&DynamicImage>,
        template: Option<&DynamicImage>,
        background_resource: Option<&Value>,
        template_resource: Option<&Value>,
        custom_data: &Value,
    ) -> Result<ImageTransformData>;
}

#[derive(Default)]
pub struct Base64ImageTransform;

impl ImageTransform for Base64ImageTransform {
    fn transform(
        &self,
        param: &GenerateParam,
        background: Option<&DynamicImage>,
        template: Option<&DynamicImage>,
        _background_resource: Option<&Value>,
        _template_resource: Option<&Value>,
        _custom_data: &Value,
    ) -> Result<ImageTransformData> {
        Ok(ImageTransformData {
            background_image: background
                .map(|image| encode_data_url(image, &param.background_format_name))
                .transpose()?,
            template_image: template
                .map(|image| encode_data_url(image, &param.template_format_name))
                .transpose()?,
        })
    }
}

#[derive(Clone)]
pub struct MultiImageCaptchaGenerator {
    resource_manager: Arc<ImageCaptchaResourceManager>,
    image_transform: Arc<dyn ImageTransform>,
}

impl MultiImageCaptchaGenerator {
    pub fn new(resource_manager: Arc<ImageCaptchaResourceManager>) -> Self {
        Self::with_transform(resource_manager, Arc::new(Base64ImageTransform))
    }

    pub fn with_transform(
        resource_manager: Arc<ImageCaptchaResourceManager>,
        image_transform: Arc<dyn ImageTransform>,
    ) -> Self {
        Self {
            resource_manager,
            image_transform,
        }
    }

    pub fn resource_manager(&self) -> &Arc<ImageCaptchaResourceManager> {
        &self.resource_manager
    }
}

impl ImageCaptchaGenerator for MultiImageCaptchaGenerator {
    fn generate(&self, param: &GenerateParam) -> Result<ImageCaptchaInfo> {
        match param.captcha_type.to_ascii_uppercase().as_str() {
            captcha_type::SLIDER => SliderGenerator::with_transform(
                self.resource_manager.clone(),
                self.image_transform.clone(),
            )
            .generate(param),
            captcha_type::ROTATE => RotateGenerator::with_transform(
                self.resource_manager.clone(),
                self.image_transform.clone(),
            )
            .generate(param),
            captcha_type::CONCAT => ConcatGenerator::with_transform(
                self.resource_manager.clone(),
                self.image_transform.clone(),
            )
            .generate(param),
            captcha_type::WORD_IMAGE_CLICK => WordImageClickGenerator::with_transform(
                self.resource_manager.clone(),
                self.image_transform.clone(),
            )
            .generate(param),
            captcha_type::POW => PowGenerator.generate(param),
            other => Err(CaptchaError::UnsupportedCaptchaType(other.to_owned())),
        }
    }
}

fn read_image(
    manager: &ImageCaptchaResourceManager,
    resource: &crate::resource::Resource,
) -> Result<DynamicImage> {
    image::decode(&manager.read(resource)?)
        .map_err(|error| CaptchaError::Image(format!("failed to decode captcha resource: {error}")))
}

fn template_image(
    manager: &ImageCaptchaResourceManager,
    template: &ResourceMap,
    name: &str,
) -> Result<DynamicImage> {
    let resource = template
        .get(name)
        .ok_or_else(|| CaptchaError::Resource(format!("template is missing {name}")))?;
    read_image(manager, resource)
}

fn optional_template_image(
    manager: &ImageCaptchaResourceManager,
    template: &ResourceMap,
    name: &str,
) -> Result<Option<DynamicImage>> {
    template
        .get(name)
        .map(|resource| read_image(manager, resource))
        .transpose()
}

fn checked_range(start: u32, end: u32, label: &str) -> Result<u32> {
    if end <= start {
        return Err(CaptchaError::Image(format!(
            "invalid {label} range {start}..{end}"
        )));
    }
    Ok(rand::thread_rng().gen_range(start..end))
}

fn create_obfuscate(fixed: &DynamicImage) -> DynamicImage {
    let mut rng = rand::thread_rng();
    let mut width = fixed.width() as i32;
    let mut height = fixed.height() as i32;
    let window = rng.gen_range(-3..4) * 5;
    if rng.gen_bool(0.5) {
        height = (height + window).max(1);
    } else {
        width = (width + window).max(1);
    }
    let mut image = imageops::resize(
        &fixed.to_rgba8(),
        width as u32,
        height as u32,
        imageops::FilterType::Triangle,
    );
    let alpha = rng.gen_range(0.5_f32..0.8_f32);
    for pixel in image.pixels_mut() {
        pixel.0[3] = (f32::from(pixel.0[3]) * alpha) as u8;
    }
    DynamicImage::ImageRgba8(image)
}

pub struct SliderGenerator {
    manager: Arc<ImageCaptchaResourceManager>,
    image_transform: Arc<dyn ImageTransform>,
}

impl SliderGenerator {
    pub fn new(manager: Arc<ImageCaptchaResourceManager>) -> Self {
        Self::with_transform(manager, Arc::new(Base64ImageTransform))
    }

    pub fn with_transform(
        manager: Arc<ImageCaptchaResourceManager>,
        image_transform: Arc<dyn ImageTransform>,
    ) -> Self {
        Self {
            manager,
            image_transform,
        }
    }
}

impl ImageCaptchaGenerator for SliderGenerator {
    fn generate(&self, param: &GenerateParam) -> Result<ImageCaptchaInfo> {
        let template = self
            .manager
            .random_template(&param.captcha_type, param.template_image_tag.as_deref())?;
        let resource = self
            .manager
            .random_resource(&param.captcha_type, param.background_image_tag.as_deref())?;
        let mut background = read_image(&self.manager, &resource)?;
        let fixed = template_image(&self.manager, &template, FIXED_IMAGE)?;
        let active = template_image(&self.manager, &template, ACTIVE_IMAGE)?;
        let mask = optional_template_image(&self.manager, &template, MASK_IMAGE)?
            .unwrap_or_else(|| fixed.clone());
        let x = checked_range(
            fixed.width() + 5,
            background.width().saturating_sub(fixed.width() + 10),
            "slider x",
        )?;
        let y = checked_range(
            0,
            background.height().saturating_sub(fixed.height()),
            "slider y",
        )?;
        let cut = image::cut_image(&background, &mask, x, y)?;
        image::overlay(&mut background, &fixed, x as i64, y as i64);
        if param.obfuscate {
            let obfuscate = create_obfuscate(&fixed);
            let obfuscate_width = obfuscate.width();
            let other_x = if background.width() / 2 > x + fixed.width() / 2 {
                checked_range(
                    x + fixed.width(),
                    background.width().saturating_sub(fixed.width()),
                    "obfuscation x",
                )?
            } else {
                checked_range(
                    fixed.width(),
                    x.saturating_sub(fixed.width()),
                    "obfuscation x",
                )?
            };
            let other_x = other_x.min(background.width().saturating_sub(obfuscate_width));
            image::overlay(&mut background, &obfuscate, other_x as i64, y as i64);
        }
        let mut cut = cut;
        image::overlay(&mut cut, &active, 0, 0);
        let mut matrix = image::transparent(active.width(), background.height());
        image::overlay(&mut matrix, &cut, 0, y as i64);
        let transformed = self.image_transform.transform(
            param,
            Some(&background),
            Some(&matrix),
            Some(&serde_json::to_value(&resource)?),
            Some(&serde_json::to_value(&template)?),
            &Value::Null,
        )?;
        Ok(ImageCaptchaInfo {
            captcha_type: captcha_type::SLIDER.to_owned(),
            background_image: transformed.background_image,
            template_image: transformed.template_image,
            background_image_tag: resource.tag.clone(),
            template_image_tag: template.tag.clone(),
            background_image_width: Some(background.width()),
            background_image_height: Some(background.height()),
            template_image_width: Some(matrix.width()),
            template_image_height: Some(matrix.height()),
            random_x: Some(x),
            tolerant: None,
            view_data: None,
            internal_data: Value::Null,
        })
    }
}

pub struct RotateGenerator {
    manager: Arc<ImageCaptchaResourceManager>,
    image_transform: Arc<dyn ImageTransform>,
}

impl RotateGenerator {
    pub fn new(manager: Arc<ImageCaptchaResourceManager>) -> Self {
        Self::with_transform(manager, Arc::new(Base64ImageTransform))
    }

    pub fn with_transform(
        manager: Arc<ImageCaptchaResourceManager>,
        image_transform: Arc<dyn ImageTransform>,
    ) -> Self {
        Self {
            manager,
            image_transform,
        }
    }
}

impl ImageCaptchaGenerator for RotateGenerator {
    fn generate(&self, param: &GenerateParam) -> Result<ImageCaptchaInfo> {
        let template = self
            .manager
            .random_template(&param.captcha_type, param.template_image_tag.as_deref())?;
        let resource = self
            .manager
            .random_resource(&param.captcha_type, param.background_image_tag.as_deref())?;
        let mut background = read_image(&self.manager, &resource)?;
        let fixed = template_image(&self.manager, &template, FIXED_IMAGE)?;
        let active = template_image(&self.manager, &template, ACTIVE_IMAGE)?;
        let mask = optional_template_image(&self.manager, &template, MASK_IMAGE)?
            .unwrap_or_else(|| fixed.clone());
        if fixed.width() > background.width() || fixed.height() > background.height() {
            return Err(CaptchaError::Image(
                "rotation template exceeds background".to_owned(),
            ));
        }
        let x = background.width() / 2 - fixed.width() / 2;
        let y = background.height() / 2 - fixed.height() / 2;
        let cut = image::cut_image(&background, &mask, x, y)?;
        let fixed_width = fixed.width();
        let (rotate_fixed, rotate_active) = if param.obfuscate {
            let mut rng = rand::thread_rng();
            (
                image::rotate(&fixed, rng.gen_range(10.0..350.0)),
                image::rotate(&active, rng.gen_range(10.0..350.0)),
            )
        } else {
            (fixed.clone(), active)
        };
        image::overlay(&mut background, &rotate_fixed, x as i64, y as i64);
        let mut cut = cut;
        image::overlay(&mut cut, &rotate_active, 0, 0);
        let random_x = checked_range(
            fixed_width + 10,
            background.width().saturating_sub(10),
            "rotate x",
        )?;
        let degree = 360.0 - random_x as f32 / (background.width() as f32 / 360.0);
        let rotated = image::rotate(&cut, degree);
        let mut matrix = image::transparent(rotated.width(), background.height());
        let dx = matrix.width() as i64 / 2 - rotated.width() as i64 / 2;
        let dy = matrix.height() as i64 / 2 - rotated.height() as i64 / 2;
        image::overlay(&mut matrix, &rotated, dx, dy);
        let transformed = self.image_transform.transform(
            param,
            Some(&background),
            Some(&matrix),
            Some(&serde_json::to_value(&resource)?),
            Some(&serde_json::to_value(&template)?),
            &Value::Null,
        )?;
        Ok(ImageCaptchaInfo {
            captcha_type: captcha_type::ROTATE.to_owned(),
            background_image: transformed.background_image,
            template_image: transformed.template_image,
            background_image_tag: resource.tag.clone(),
            template_image_tag: template.tag.clone(),
            background_image_width: Some(background.width()),
            background_image_height: Some(background.height()),
            template_image_width: Some(matrix.width()),
            template_image_height: Some(matrix.height()),
            random_x: Some(random_x),
            tolerant: Some(0.03),
            view_data: None,
            internal_data: Value::Null,
        })
    }
}

pub struct ConcatGenerator {
    manager: Arc<ImageCaptchaResourceManager>,
    image_transform: Arc<dyn ImageTransform>,
}

impl ConcatGenerator {
    pub fn new(manager: Arc<ImageCaptchaResourceManager>) -> Self {
        Self::with_transform(manager, Arc::new(Base64ImageTransform))
    }

    pub fn with_transform(
        manager: Arc<ImageCaptchaResourceManager>,
        image_transform: Arc<dyn ImageTransform>,
    ) -> Self {
        Self {
            manager,
            image_transform,
        }
    }
}

impl ImageCaptchaGenerator for ConcatGenerator {
    fn generate(&self, param: &GenerateParam) -> Result<ImageCaptchaInfo> {
        let resource = self
            .manager
            .random_resource(&param.captcha_type, param.background_image_tag.as_deref())?;
        let source = read_image(&self.manager, &resource)?;
        let spacing_y = source.height() / 4;
        let random_y = checked_range(
            spacing_y,
            source.height().saturating_sub(spacing_y),
            "concat y",
        )?;
        let (top, bottom) = image::split_horizontal(&source, random_y)?;
        let spacing_x = source.width() / 8;
        let random_x = checked_range(
            spacing_x,
            source.width().saturating_sub(source.width() / 5),
            "concat x",
        )?;
        let (left, right) = image::split_vertical(&top, random_x)?;
        let shuffled_top = image::concat_horizontal(&right, &left);
        let output = image::concat_vertical(&shuffled_top, &bottom);
        let transformed = self.image_transform.transform(
            param,
            Some(&output),
            None,
            Some(&serde_json::to_value(&resource)?),
            None,
            &json!({ "randomY": random_y }),
        )?;
        let view_data = json!({ "randomY": random_y });
        Ok(ImageCaptchaInfo {
            captcha_type: captcha_type::CONCAT.to_owned(),
            background_image: transformed.background_image,
            template_image: transformed.template_image,
            background_image_tag: resource.tag.clone(),
            template_image_tag: None,
            background_image_width: Some(output.width()),
            background_image_height: Some(output.height()),
            template_image_width: None,
            template_image_height: None,
            random_x: Some(random_x),
            tolerant: Some(0.05),
            view_data: Some(view_data),
            internal_data: Value::Null,
        })
    }
}

pub struct PowGenerator;

impl ImageCaptchaGenerator for PowGenerator {
    fn generate(&self, param: &GenerateParam) -> Result<ImageCaptchaInfo> {
        let values = param
            .extra("powParam")
            .cloned()
            .unwrap_or_else(|| json!([4, 16, 4]));
        let values = values
            .as_array()
            .filter(|values| values.len() == 3)
            .ok_or_else(|| {
                CaptchaError::InvalidParameter("powParam must contain three values".to_owned())
            })?;
        if values.iter().any(|value| value.as_u64().is_none()) {
            return Err(CaptchaError::InvalidParameter(
                "powParam values must be unsigned integers".to_owned(),
            ));
        }
        if !(4..=64).contains(&values[0].as_u64().unwrap_or(0))
            || !(8..=64).contains(&values[1].as_u64().unwrap_or(0))
            || !(1..=16).contains(&values[2].as_u64().unwrap_or(0))
        {
            return Err(CaptchaError::InvalidParameter(
                "powParam requires difficulty 4..64, salt length 8..64 and count 1..16".to_owned(),
            ));
        }
        let view_data = json!({ "POW": values });
        Ok(ImageCaptchaInfo {
            captcha_type: captcha_type::POW.to_owned(),
            background_image: None,
            template_image: None,
            background_image_tag: None,
            template_image_tag: None,
            background_image_width: None,
            background_image_height: None,
            template_image_width: None,
            template_image_height: None,
            random_x: None,
            tolerant: None,
            view_data: Some(view_data),
            internal_data: json!({ "POW": values }),
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ClickDefinition {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    tip: String,
}

pub struct WordImageClickGenerator {
    manager: Arc<ImageCaptchaResourceManager>,
    image_transform: Arc<dyn ImageTransform>,
}

impl WordImageClickGenerator {
    pub fn new(manager: Arc<ImageCaptchaResourceManager>) -> Self {
        Self::with_transform(manager, Arc::new(Base64ImageTransform))
    }

    pub fn with_transform(
        manager: Arc<ImageCaptchaResourceManager>,
        image_transform: Arc<dyn ImageTransform>,
    ) -> Self {
        Self {
            manager,
            image_transform,
        }
    }
}

impl ImageCaptchaGenerator for WordImageClickGenerator {
    fn generate(&self, param: &GenerateParam) -> Result<ImageCaptchaInfo> {
        let resource = self
            .manager
            .random_resource(&param.captcha_type, param.background_image_tag.as_deref())?;
        let mut background = read_image(&self.manager, &resource)?.to_rgba8();
        let font_resource = self
            .manager
            .random_resource("font", param.extra_string("fontTag").as_deref())?;
        let font = self.manager.font(&font_resource)?;
        let bounded_count = |name: &str, default: u64, min: u64| -> Result<usize> {
            let value = match param.extra(name) {
                Some(value) => value
                    .as_u64()
                    .filter(|value| (min..=16).contains(value))
                    .ok_or_else(|| {
                        CaptchaError::InvalidParameter(format!(
                            "{name} must be an integer in {min}..16"
                        ))
                    })?,
                None => default,
            };
            Ok(value as usize)
        };
        let check_count = bounded_count("checkClickCount", 4, 1)?;
        let interference_count = bounded_count("interferenceCount", 2, 0)?;
        let total = check_count + interference_count;
        if total == 0 {
            return Err(CaptchaError::InvalidParameter(
                "click count must be positive".to_owned(),
            ));
        }
        let scale = PxScale::from((background.width() as f32 / 600.0 * 70.0).max(12.0));
        let icon_size = scale.x.ceil() as u32 + 20;
        let cell_width = icon_size + icon_size / 2;
        let cell_height = icon_size + icon_size / 2;
        let x_count = background.width() / cell_width;
        let y_count = background.height() / cell_height;
        if x_count.saturating_mul(y_count) < total as u32 {
            return Err(CaptchaError::Image(
                "background has too few click cells".to_owned(),
            ));
        }
        let mut cells: Vec<(u32, u32)> = (0..x_count)
            .flat_map(|x| (0..y_count).map(move |y| (x * cell_width, y * cell_height)))
            .collect();
        cells.shuffle(&mut rand::thread_rng());
        let alphabet: Vec<char> = "春夏秋冬天地玄黄日月山河风云龙凤".chars().collect();
        let mut all = Vec::with_capacity(total);
        for &(cell_x, cell_y) in cells.iter().take(total) {
            let text = alphabet[rand::thread_rng().gen_range(0..alphabet.len())].to_string();
            let x = cell_x + icon_size / 4;
            let y = cell_y + icon_size / 4;
            let mut icon = RgbaImage::from_pixel(icon_size, icon_size, Rgba([0, 0, 0, 0]));
            let color = Rgba([
                rand::thread_rng().gen_range(0..=254),
                rand::thread_rng().gen_range(0..=254),
                rand::thread_rng().gen_range(0..=254),
                255,
            ]);
            draw_text_mut(&mut icon, color, 5, 5, scale, font.as_ref(), &text);
            let rotated = image::rotate(
                &DynamicImage::ImageRgba8(icon),
                rand::thread_rng().gen_range(0.0..85.0),
            );
            imageops::overlay(&mut background, &rotated.to_rgba8(), x as i64, y as i64);
            all.push(ClickDefinition {
                x: x + icon_size / 2,
                y: y + icon_size / 2,
                width: icon_size,
                height: icon_size,
                tip: text,
            });
        }
        all.shuffle(&mut rand::thread_rng());
        let checked = all[..check_count].to_vec();
        let tip_text: String = checked
            .iter()
            .map(|definition| definition.tip.as_str())
            .collect();
        let tip_width = (check_count as u32 * icon_size).max(icon_size);
        let tip_height = icon_size + 12;
        let mut tip = RgbaImage::from_pixel(tip_width, tip_height, Rgba([0, 0, 0, 0]));
        draw_text_mut(
            &mut tip,
            Rgba([128, 128, 128, 255]),
            6,
            6,
            scale,
            font.as_ref(),
            &tip_text,
        );
        for _ in 0..2 {
            let mut rng = rand::thread_rng();
            let x1 = rng.gen_range(0..tip_width) as f32;
            let y1 = rng.gen_range(0..tip_height) as f32;
            let x2 = rng.gen_range(0..tip_width) as f32;
            let y2 = rng.gen_range(0..tip_height) as f32;
            draw_line_segment_mut(&mut tip, (x1, y1), (x2, y2), Rgba([180, 80, 80, 255]));
        }
        for _ in 0..5 {
            let mut rng = rand::thread_rng();
            let x = rng.gen_range(0..tip_width) as i32;
            let y = rng.gen_range(0..tip_height) as i32;
            draw_filled_circle_mut(&mut tip, (x, y), 2, Rgba([180, 80, 80, 255]));
        }
        let percentages: Vec<String> = checked
            .iter()
            .map(|definition| {
                format!(
                    "{},{}",
                    definition.x as f32 / background.width() as f32,
                    definition.y as f32 / background.height() as f32
                )
            })
            .collect();
        let internal_data = json!({
            "clickDefinitions": checked,
            "clickImageCheckOrder": param
                .extra("click_image_check_order")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            "percentage": format!("{};", percentages.join(";")),
        });
        let transformed = self.image_transform.transform(
            param,
            Some(&DynamicImage::ImageRgba8(background.clone())),
            Some(&DynamicImage::ImageRgba8(tip.clone())),
            Some(&serde_json::to_value(&resource)?),
            internal_data.get("clickDefinitions"),
            &internal_data,
        )?;
        let background_width = background.width();
        let background_height = background.height();
        Ok(ImageCaptchaInfo {
            captcha_type: captcha_type::WORD_IMAGE_CLICK.to_owned(),
            background_image: transformed.background_image,
            template_image: transformed.template_image,
            background_image_tag: resource.tag.clone(),
            template_image_tag: None,
            background_image_width: Some(background_width),
            background_image_height: Some(background_height),
            template_image_width: Some(tip_width),
            template_image_height: Some(tip_height),
            random_x: None,
            tolerant: None,
            view_data: None,
            internal_data,
        })
    }
}
