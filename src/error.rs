use thiserror::Error;

pub type Result<T> = std::result::Result<T, CaptchaError>;

#[derive(Debug, Error)]
pub enum CaptchaError {
    #[error("invalid parameter: {0}")]
    InvalidParameter(String),
    #[error("unsupported captcha type: {0}")]
    UnsupportedCaptchaType(String),
    #[error("resource error: {0}")]
    Resource(String),
    #[error("image error: {0}")]
    Image(String),
    #[error("cache error: {0}")]
    Cache(String),
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("image codec error: {0}")]
    ImageCodec(#[from] image::ImageError),
}
