use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub mod captcha_type {
    pub const SLIDER: &str = "SLIDER";
    pub const ROTATE: &str = "ROTATE";
    pub const CONCAT: &str = "CONCAT";
    pub const WORD_IMAGE_CLICK: &str = "WORD_IMAGE_CLICK";
    pub const POW: &str = "POW";
}

pub mod track_type {
    pub const UP: &str = "UP";
    pub const DOWN: &str = "DOWN";
    pub const MOVE: &str = "MOVE";
    pub const CLICK: &str = "CLICK";
}

pub mod response_code {
    pub const SUCCESS: i32 = 200;
    pub const INVALID_PARAMETER: i32 = 403;
    pub const INTERNAL_ERROR: i32 = 500;
    pub const EXPIRED: i32 = 4000;
    pub const BASIC_CHECK_FAIL: i32 = 4001;
    pub const TRACK_CHECK_FAIL: i32 = 50001;
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ApiResponse<T> {
    pub code: i32,
    pub msg: String,
    pub data: Option<T>,
}

impl<T> ApiResponse<T> {
    pub fn success(data: T) -> Self {
        Self {
            code: response_code::SUCCESS,
            msg: "OK".to_owned(),
            data: Some(data),
        }
    }

    pub fn success_empty() -> Self {
        Self {
            code: response_code::SUCCESS,
            msg: "OK".to_owned(),
            data: None,
        }
    }

    pub fn message(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            msg: message.into(),
            data: None,
        }
    }

    pub fn is_success(&self) -> bool {
        self.code == response_code::SUCCESS
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GenerateParam {
    #[serde(rename = "backgroundFormatName")]
    pub background_format_name: String,
    #[serde(rename = "templateFormatName")]
    pub template_format_name: String,
    pub obfuscate: bool,
    #[serde(rename = "type")]
    pub captcha_type: String,
    #[serde(rename = "_id", skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "backgroundImageTag", skip_serializing_if = "Option::is_none")]
    pub background_image_tag: Option<String>,
    #[serde(rename = "templateImageTag", skip_serializing_if = "Option::is_none")]
    pub template_image_tag: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for GenerateParam {
    fn default() -> Self {
        Self {
            background_format_name: "jpeg".to_owned(),
            template_format_name: "png".to_owned(),
            obfuscate: false,
            captcha_type: captcha_type::SLIDER.to_owned(),
            id: None,
            background_image_tag: None,
            template_image_tag: None,
            extra: BTreeMap::new(),
        }
    }
}

impl GenerateParam {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn builder() -> GenerateParamBuilder {
        GenerateParamBuilder::default()
    }

    pub fn with_type(captcha_type: impl Into<String>) -> Self {
        Self {
            captcha_type: captcha_type.into(),
            ..Self::default()
        }
    }

    pub fn set_type(&mut self, captcha_type: impl Into<String>) {
        self.captcha_type = captcha_type.into();
    }

    pub fn set_id(&mut self, id: impl Into<String>) {
        self.id = Some(id.into());
    }

    pub fn set_background_image_tag(&mut self, tag: impl Into<String>) {
        self.background_image_tag = Some(tag.into());
    }

    pub fn set_template_image_tag(&mut self, tag: impl Into<String>) {
        self.template_image_tag = Some(tag.into());
    }

    pub fn set_extra(&mut self, key: impl Into<String>, value: impl Into<Value>) {
        self.extra.insert(key.into(), value.into());
    }

    pub fn extra(&self, key: &str) -> Option<&Value> {
        self.extra.get(key)
    }

    pub fn extra_string(&self, key: &str) -> Option<String> {
        self.extra
            .get(key)
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
    }

    pub fn extra_u64(&self, key: &str) -> Option<u64> {
        self.extra.get(key).and_then(Value::as_u64)
    }
}

#[derive(Clone, Debug, Default)]
pub struct GenerateParamBuilder {
    value: GenerateParam,
}

impl GenerateParamBuilder {
    pub fn captcha_type(mut self, captcha_type: impl Into<String>) -> Self {
        self.value.captcha_type = captcha_type.into();
        self
    }

    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.value.id = Some(id.into());
        self
    }

    pub fn background_format_name(mut self, name: impl Into<String>) -> Self {
        self.value.background_format_name = name.into();
        self
    }

    pub fn template_format_name(mut self, name: impl Into<String>) -> Self {
        self.value.template_format_name = name.into();
        self
    }

    pub fn obfuscate(mut self, obfuscate: bool) -> Self {
        self.value.obfuscate = obfuscate;
        self
    }

    pub fn background_image_tag(mut self, tag: impl Into<String>) -> Self {
        self.value.background_image_tag = Some(tag.into());
        self
    }

    pub fn template_image_tag(mut self, tag: impl Into<String>) -> Self {
        self.value.template_image_tag = Some(tag.into());
        self
    }

    pub fn extra(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.value.set_extra(key, value);
        self
    }

    pub fn build(self) -> GenerateParam {
        self.value
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ImageCaptchaTrack {
    #[serde(rename = "bgImageWidth")]
    pub bg_image_width: Option<f32>,
    #[serde(rename = "bgImageHeight")]
    pub bg_image_height: Option<f32>,
    #[serde(rename = "templateImageWidth")]
    pub template_image_width: Option<f32>,
    #[serde(rename = "templateImageHeight")]
    pub template_image_height: Option<f32>,
    #[serde(rename = "startTime")]
    pub start_time: Option<i64>,
    #[serde(rename = "stopTime")]
    pub stop_time: Option<i64>,
    pub left: Option<f32>,
    pub top: Option<f32>,
    #[serde(rename = "trackList", default)]
    pub track_list: Vec<TrackPoint>,
    pub data: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct TrackPoint {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub t: Option<f32>,
    #[serde(rename = "type", default = "default_track_type")]
    pub track_type: String,
}

pub type Track = TrackPoint;

fn default_track_type() -> String {
    track_type::MOVE.to_owned()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct MatchParam {
    pub track: Option<ImageCaptchaTrack>,
    pub drives: Option<Map<String, Value>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CaptchaResponse {
    pub id: String,
    #[serde(rename = "type")]
    pub captcha_type: String,
    #[serde(skip_serializing_if = "Option::is_none", rename = "backgroundImage")]
    pub background_image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "templateImage")]
    pub template_image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "backgroundImageTag")]
    pub background_image_tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "templateImageTag")]
    pub template_image_tag: Option<String>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        rename = "backgroundImageWidth"
    )]
    pub background_image_width: Option<u32>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        rename = "backgroundImageHeight"
    )]
    pub background_image_height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "templateImageWidth")]
    pub template_image_width: Option<u32>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        rename = "templateImageHeight"
    )]
    pub template_image_height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ValidationData {
    #[serde(flatten)]
    pub values: Map<String, Value>,
}

impl ValidationData {
    pub fn insert(&mut self, key: impl Into<String>, value: impl Into<Value>) {
        self.values.insert(key.into(), value.into());
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    pub fn string(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }

    pub fn number(&self, key: &str) -> Option<f32> {
        self.get(key).and_then(Value::as_f64).map(|v| v as f32)
    }
}
