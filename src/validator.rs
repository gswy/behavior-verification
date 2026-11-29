use crate::error::{CaptchaError, Result};
use crate::generator::ImageCaptchaInfo;
use crate::protocol::{
    ApiResponse, ImageCaptchaTrack, TrackPoint, ValidationData, captcha_type, response_code,
    track_type,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const PERCENTAGE_KEY: &str = "percentage";
pub const TOLERANT_KEY: &str = "tolerant";
pub const TYPE_KEY: &str = "type";
pub const CLICK_IMAGE_CHECK_ORDER_KEY: &str = "click_image_check_order";
pub const USER_CURRENT_PERCENTAGE: &str = "user_current_percentage";
pub const USER_CURRENT_PERCENTAGE_STD: &str = "user_current_percentage_std";
pub const POW_PARAM: &str = "POW";

pub trait ImageCaptchaValidator: Send + Sync {
    fn generate_image_captcha_valid_data(&self, info: &ImageCaptchaInfo) -> Result<ValidationData>;
    fn valid(&self, track: &ImageCaptchaTrack, valid_data: &mut ValidationData) -> ApiResponse<()>;
}

#[derive(Clone, Debug)]
pub struct SimpleImageCaptchaValidator {
    pub default_tolerant: f32,
}

impl Default for SimpleImageCaptchaValidator {
    fn default() -> Self {
        Self {
            default_tolerant: 0.02,
        }
    }
}

impl SimpleImageCaptchaValidator {
    pub fn new(default_tolerant: f32) -> Self {
        Self { default_tolerant }
    }

    pub fn calc_percentage(pos: f32, max_pos: f32) -> f32 {
        pos / max_pos
    }

    pub fn check_percentage(
        new_percentage: Option<f32>,
        original: Option<f32>,
        tolerant: f32,
    ) -> bool {
        let (Some(new_percentage), Some(original)) = (new_percentage, original) else {
            return false;
        };
        if !new_percentage.is_finite() || !original.is_finite() || !tolerant.is_finite() {
            return false;
        }
        new_percentage >= original - tolerant && new_percentage <= original + tolerant
    }

    fn type_of(valid_data: &ValidationData) -> String {
        valid_data
            .string(TYPE_KEY)
            .unwrap_or(captcha_type::SLIDER)
            .to_ascii_uppercase()
    }

    fn tolerant(valid_data: &ValidationData, default: f32) -> f32 {
        valid_data.number(TOLERANT_KEY).unwrap_or(default)
    }

    fn validate_track_shape(track: &ImageCaptchaTrack) -> Option<ApiResponse<()>> {
        if track.bg_image_width.is_none_or(|width| width < 1.0) {
            return Some(ApiResponse::message(
                response_code::INVALID_PARAMETER,
                "验证码背景图片宽度参数错误",
            ));
        }
        if track.track_list.is_empty() {
            return Some(ApiResponse::message(
                response_code::INVALID_PARAMETER,
                "没有解析到滑动轨迹",
            ));
        }
        None
    }

    fn validate_slider(
        &self,
        track: &ImageCaptchaTrack,
        valid_data: &mut ValidationData,
        tolerant: f32,
    ) -> bool {
        let Some(original) = valid_data.number(PERCENTAGE_KEY) else {
            return false;
        };
        let Some(width) = track.bg_image_width else {
            return false;
        };
        let Some(first) = track.track_list.first() else {
            return false;
        };
        let Some(last) = track.track_list.last() else {
            return false;
        };
        let current = match (first.x, last.x) {
            (Some(first_x), Some(last_x)) => Self::calc_percentage(last_x - first_x, width),
            _ => return false,
        };
        if Self::check_percentage(Some(current), Some(original), tolerant) {
            valid_data.insert(USER_CURRENT_PERCENTAGE, current.to_string());
            valid_data.insert(
                USER_CURRENT_PERCENTAGE_STD,
                (current - original).to_string(),
            );
            true
        } else {
            false
        }
    }

    fn validate_click(
        &self,
        track: &ImageCaptchaTrack,
        valid_data: &ValidationData,
        tolerant: f32,
    ) -> bool {
        let Some(valid_string) = valid_data.string(PERCENTAGE_KEY) else {
            return false;
        };
        let expected: Vec<(f32, f32)> = valid_string
            .split(';')
            .filter(|value| !value.is_empty())
            .filter_map(|value| {
                let mut parts = value.split(',');
                Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
            })
            .collect();
        let Some(width) = track.bg_image_width else {
            return false;
        };
        let Some(height) = track.bg_image_height else {
            return false;
        };
        let mut clicks: Vec<&TrackPoint> = track
            .track_list
            .iter()
            .filter(|point| point.track_type.eq_ignore_ascii_case(track_type::CLICK))
            .collect();
        if clicks.len() != expected.len() {
            return false;
        }
        let check_order = valid_data
            .get(CLICK_IMAGE_CHECK_ORDER_KEY)
            .and_then(Value::as_bool)
            .unwrap_or(true);
        for (expected_x, expected_y) in expected {
            let found = if check_order {
                let Some(point) = clicks.first() else {
                    return false;
                };
                let valid = Self::check_percentage(
                    point.x.map(|x| Self::calc_percentage(x, width)),
                    Some(expected_x),
                    tolerant,
                ) && Self::check_percentage(
                    point.y.map(|y| Self::calc_percentage(y, height)),
                    Some(expected_y),
                    tolerant,
                );
                if valid {
                    clicks.remove(0);
                }
                valid
            } else {
                let index = clicks.iter().position(|point| {
                    Self::check_percentage(
                        point.x.map(|x| Self::calc_percentage(x, width)),
                        Some(expected_x),
                        tolerant,
                    ) && Self::check_percentage(
                        point.y.map(|y| Self::calc_percentage(y, height)),
                        Some(expected_y),
                        tolerant,
                    )
                });
                if let Some(index) = index {
                    clicks.remove(index);
                    true
                } else {
                    false
                }
            };
            if !found {
                return false;
            }
        }
        true
    }

    fn validate_pow(track: &ImageCaptchaTrack, valid_data: &ValidationData) -> bool {
        let Some(data) = track.data.as_ref().and_then(Value::as_str) else {
            return false;
        };
        let Some(values) = valid_data.get(POW_PARAM).and_then(Value::as_array) else {
            return false;
        };
        if values.len() != 3 {
            return false;
        }
        let Some(difficulty) = values[0].as_u64().map(|value| value as usize) else {
            return false;
        };
        let Some(salt_len) = values[1].as_u64().map(|value| value as usize) else {
            return false;
        };
        let Some(count) = values[2].as_u64().map(|value| value as usize) else {
            return false;
        };
        if difficulty > 64 || salt_len > 64 || count == 0 {
            return false;
        }
        let Some(token) = valid_data.string("_id") else {
            return false;
        };
        let normalized = data.replace(['"', '\''], "");
        let nonces: Vec<&str> = normalized.split('-').collect();
        if nonces.len() != count {
            return false;
        }
        nonces.iter().enumerate().all(|(index, nonce)| {
            !nonce.is_empty()
                && nonce
                    .parse::<u64>()
                    .is_ok_and(|nonce| pow_verify(token, index, nonce, salt_len, difficulty))
        })
    }
}

impl ImageCaptchaValidator for SimpleImageCaptchaValidator {
    fn generate_image_captcha_valid_data(&self, info: &ImageCaptchaInfo) -> Result<ValidationData> {
        let mut data = ValidationData::default();
        data.insert(TYPE_KEY, info.captcha_type.clone());
        if let Some(tolerant) = info.tolerant.filter(|value| *value > 0.0) {
            data.insert(TOLERANT_KEY, tolerant);
        }
        match info.captcha_type.to_ascii_uppercase().as_str() {
            captcha_type::SLIDER | captcha_type::ROTATE | captcha_type::CONCAT => {
                let x = info.random_x.ok_or_else(|| {
                    CaptchaError::InvalidParameter("captcha has no random x".to_owned())
                })?;
                let width = info.background_image_width.ok_or_else(|| {
                    CaptchaError::InvalidParameter("captcha has no background width".to_owned())
                })?;
                data.insert(
                    PERCENTAGE_KEY,
                    Self::calc_percentage(x as f32, width as f32),
                );
            }
            captcha_type::WORD_IMAGE_CLICK => {
                let object = info.internal_data.as_object().ok_or_else(|| {
                    CaptchaError::InvalidParameter("click definitions are missing".to_owned())
                })?;
                for key in [PERCENTAGE_KEY, CLICK_IMAGE_CHECK_ORDER_KEY] {
                    if let Some(value) = object.get(key) {
                        data.insert(key, value.clone());
                    }
                }
                if data.number(TOLERANT_KEY).is_none()
                    && let Some(definition) = object
                        .get("clickDefinitions")
                        .and_then(Value::as_array)
                        .and_then(|definitions| definitions.first())
                {
                    let width = definition
                        .get("width")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0);
                    let bg_width = info.background_image_width.unwrap_or(1) as f64;
                    let x = definition.get("x").and_then(Value::as_f64).unwrap_or(0.0);
                    data.insert(
                        TOLERANT_KEY,
                        (x / bg_width - (x - width / 2.0) / bg_width) as f32,
                    );
                }
            }
            captcha_type::POW => {
                let values = info
                    .internal_data
                    .as_object()
                    .and_then(|object| object.get(POW_PARAM))
                    .cloned()
                    .unwrap_or_else(|| json!([4, 16, 4]));
                data.insert(POW_PARAM, values);
            }
            other => return Err(CaptchaError::UnsupportedCaptchaType(other.to_owned())),
        }
        Ok(data)
    }

    fn valid(&self, track: &ImageCaptchaTrack, valid_data: &mut ValidationData) -> ApiResponse<()> {
        if let Some(response) = Self::validate_track_shape(track) {
            return response;
        }
        let tolerant = Self::tolerant(valid_data, self.default_tolerant);
        let valid = match Self::type_of(valid_data).as_str() {
            captcha_type::SLIDER | captcha_type::ROTATE | captcha_type::CONCAT => {
                self.validate_slider(track, valid_data, tolerant)
            }
            captcha_type::WORD_IMAGE_CLICK => self.validate_click(track, valid_data, tolerant),
            captcha_type::POW => Self::validate_pow(track, valid_data),
            _ => false,
        };
        if valid {
            ApiResponse::success_empty()
        } else {
            ApiResponse::message(response_code::BASIC_CHECK_FAIL, "基础校验失败")
        }
    }
}

pub fn pow_prng_hex(seed: &str, length: usize) -> String {
    let digest = Sha256::digest(seed.as_bytes());
    let hex = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    hex[..length.min(hex.len())].to_owned()
}

pub fn pow_verify(
    token: &str,
    index: usize,
    nonce: u64,
    salt_len: usize,
    difficulty: usize,
) -> bool {
    let challenge_index = index + 1;
    let salt_hex = pow_prng_hex(&format!("{token}{challenge_index}"), salt_len);
    let target_hex = pow_prng_hex(&format!("{token}{challenge_index}d"), difficulty);
    let target = parse_hex_target(&target_hex);
    let mut input = salt_hex.into_bytes();
    input.extend_from_slice(nonce.to_string().as_bytes());
    let hash = Sha256::digest(input);
    hash_matches_target(&hash, &target, target_hex.len() * 4)
}

fn parse_hex_target(hex: &str) -> Vec<u8> {
    let mut value = hex.to_owned();
    if value.len() % 2 == 1 {
        value.push('0');
    }
    value
        .as_bytes()
        .chunks(2)
        .map(|chunk| {
            u8::from_str_radix(std::str::from_utf8(chunk).unwrap_or("00"), 16).unwrap_or(0)
        })
        .collect()
}

fn hash_matches_target(hash: &[u8], target: &[u8], target_bits: usize) -> bool {
    let full_bytes = target_bits / 8;
    let remaining_bits = target_bits % 8;
    if hash.len() < full_bytes || target.len() < full_bytes {
        return false;
    }
    if hash[..full_bytes] != target[..full_bytes] {
        return false;
    }
    if remaining_bits > 0 && full_bytes < target.len() && full_bytes < hash.len() {
        let mask = 0xff << (8 - remaining_bits);
        if hash[full_bytes] & mask != target[full_bytes] & mask {
            return false;
        }
    }
    true
}

pub fn validate_basic_track(track: &ImageCaptchaTrack) -> bool {
    let (Some(start), Some(stop), Some(width)) =
        (track.start_time, track.stop_time, track.bg_image_width)
    else {
        return false;
    };
    if stop < start
        || stop - start < 300
        || track.track_list.len() < 10
        || track.track_list.len() > (width * 5.0) as usize
    {
        return false;
    }
    let Some(first) = track.track_list.first() else {
        return false;
    };
    let (Some(first_x), Some(first_y)) = (first.x, first.y) else {
        return false;
    };
    if first_x.abs() > 10.0 || first_y.abs() > 10.0 {
        return false;
    }
    let mut beyond_width = 0;
    for window in track.track_list.windows(2) {
        let (Some(previous_x), Some(previous_y), Some(x), Some(y)) =
            (window[0].x, window[0].y, window[1].x, window[1].y)
        else {
            return false;
        };
        if x >= width {
            beyond_width += 1;
        }
        if x - previous_x > 50.0 || y - previous_y > 50.0 {
            return false;
        }
    }
    if beyond_width > 200 {
        return false;
    }
    let split = (track.track_list.len() as f32 * 0.7) as usize;
    if split == 0 || split >= track.track_list.len() {
        return false;
    }
    let first_t = track.track_list[0].t.unwrap_or_default();
    let split_t = track.track_list[split - 1].t.unwrap_or_default();
    let second_start_t = track.track_list[split].t.unwrap_or_default();
    let last_t = track
        .track_list
        .last()
        .and_then(|point| point.t)
        .unwrap_or_default();
    let start_average = (split_t - first_t) / split as f32;
    let end_average = (last_t - second_start_t) / (track.track_list.len() - split) as f32;
    end_average > start_average
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pow_matches_java_style_vector() {
        assert_eq!(pow_prng_hex("abc", 8), "ba7816bf");
    }

    #[test]
    fn percentage_check_includes_boundaries() {
        assert!(SimpleImageCaptchaValidator::check_percentage(
            Some(0.5),
            Some(0.5),
            0.02
        ));
        assert!(SimpleImageCaptchaValidator::check_percentage(
            Some(0.52),
            Some(0.5),
            0.02
        ));
        assert!(!SimpleImageCaptchaValidator::check_percentage(
            Some(0.53),
            Some(0.5),
            0.02
        ));
    }
}
