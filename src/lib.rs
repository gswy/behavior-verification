//! Rust implementation of the core tianai-captcha behavior CAPTCHA protocol.

pub mod application;
pub mod cache;
pub mod error;
pub mod generator;
pub mod image;
pub mod interceptor;
pub mod protocol;
pub mod resource;
pub mod validator;

pub use application::{
    CaptchaApplication, CaptchaApplicationBuilder, CaptchaConfig, CaptchaIdGenerator,
    UuidCaptchaIdGenerator,
};
pub use cache::{CacheStore, LocalCacheStore};
pub use error::{CaptchaError, Result};
pub use generator::{
    Base64ImageTransform, ImageCaptchaGenerator, ImageCaptchaInfo, ImageTransform,
    ImageTransformData, MultiImageCaptchaGenerator,
};
pub use interceptor::{
    BasicTrackCaptchaInterceptor, CaptchaInterceptor, CaptchaInterceptorGroup,
    EmptyCaptchaInterceptor, InterceptorContext, InterceptorDecision, ParamCheckInterceptor,
};
pub use protocol::{ApiResponse, CaptchaResponse, GenerateParam, ImageCaptchaTrack, Track};
pub use resource::{
    EmbeddedResourceProvider, ImageCaptchaResourceManager, Resource, ResourceMap,
    ResourceProviders, ResourceStore,
};
pub use validator::{ImageCaptchaValidator, SimpleImageCaptchaValidator};
