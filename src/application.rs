use crate::cache::{CacheStore, LocalCacheStore, cache_key};
use crate::error::{CaptchaError, Result};
use crate::generator::{
    Base64ImageTransform, ImageCaptchaGenerator, ImageTransform, MultiImageCaptchaGenerator,
};
use crate::interceptor::{
    BasicTrackCaptchaInterceptor, CaptchaInterceptor, CaptchaInterceptorGroup, InterceptorDecision,
    ParamCheckInterceptor,
};
use crate::protocol::{
    ApiResponse, CaptchaResponse, GenerateParam, ImageCaptchaTrack, MatchParam, captcha_type,
    response_code,
};
use crate::resource::{
    ACTIVE_IMAGE, FIXED_IMAGE, ImageCaptchaResourceManager, LocalMemoryResourceStore, Resource,
    ResourceMap, ResourceProviders, ResourceStore,
};
use crate::validator::{ImageCaptchaValidator, SimpleImageCaptchaValidator};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

pub trait CaptchaIdGenerator: Send + Sync {
    fn generate(&self, captcha_type: &str) -> String;
}

#[derive(Default)]
pub struct UuidCaptchaIdGenerator;

impl CaptchaIdGenerator for UuidCaptchaIdGenerator {
    fn generate(&self, captcha_type: &str) -> String {
        format!("{}_{}", captcha_type, uuid::Uuid::new_v4().simple())
    }
}

#[derive(Clone, Debug)]
pub struct CaptchaConfig {
    pub prefix: String,
    pub default_expire: Duration,
    pub expire_by_type: HashMap<String, Duration>,
    pub allow_legacy_percentage: bool,
    pub allow_custom_ids: bool,
}

impl Default for CaptchaConfig {
    fn default() -> Self {
        Self {
            prefix: "captcha".to_owned(),
            default_expire: Duration::from_millis(20_000),
            expire_by_type: HashMap::new(),
            allow_legacy_percentage: false,
            allow_custom_ids: false,
        }
    }
}

impl CaptchaConfig {
    pub fn expire_for(&self, captcha_type: &str) -> Duration {
        self.expire_by_type
            .get(&captcha_type.to_ascii_uppercase())
            .copied()
            .unwrap_or(self.default_expire)
    }
}

#[derive(Clone)]
pub struct CaptchaApplication {
    generator: Arc<dyn ImageCaptchaGenerator>,
    validator: Arc<dyn ImageCaptchaValidator>,
    cache: Arc<dyn CacheStore>,
    interceptor: Arc<dyn CaptchaInterceptor>,
    id_generator: Arc<dyn CaptchaIdGenerator>,
    config: CaptchaConfig,
}

impl CaptchaApplication {
    pub fn builder() -> CaptchaApplicationBuilder {
        CaptchaApplicationBuilder::default()
    }

    pub fn generate_captcha(&self) -> ApiResponse<CaptchaResponse> {
        self.generate_captcha_with_param(GenerateParam::default())
    }

    pub fn generate_captcha_type(
        &self,
        captcha_type: impl Into<String>,
    ) -> ApiResponse<CaptchaResponse> {
        self.generate_captcha_with_param(GenerateParam::with_type(captcha_type))
    }

    pub fn generate_captcha_with_param(
        &self,
        mut param: GenerateParam,
    ) -> ApiResponse<CaptchaResponse> {
        if param.captcha_type.trim().is_empty() {
            param.captcha_type = captcha_type::SLIDER.to_owned();
        }
        param.captcha_type = param.captcha_type.to_ascii_uppercase();
        match self.generate_inner(&mut param) {
            Ok(response) => response,
            Err(error) => ApiResponse::message(Self::error_code(&error), error.to_string()),
        }
    }

    fn generate_inner(&self, param: &mut GenerateParam) -> Result<ApiResponse<CaptchaResponse>> {
        if self.config.expire_for(&param.captcha_type).is_zero() {
            return Err(CaptchaError::InvalidParameter(
                "captcha TTL must be positive".to_owned(),
            ));
        }
        // Security policy must not be overridden by a deserialized request map.
        if param.extra.contains_key("tolerant") {
            return Err(CaptchaError::InvalidParameter(
                "tolerant is a server-side validation policy, not a generation parameter"
                    .to_owned(),
            ));
        }
        if !self.config.allow_custom_ids && (param.id.is_some() || param.extra.contains_key("_id"))
        {
            return Err(CaptchaError::InvalidParameter(
                "caller-supplied IDs require explicit server opt-in".to_owned(),
            ));
        }
        let mut context = self.interceptor.create_context();
        if let InterceptorDecision::Return(response) = self
            .interceptor
            .before_generate_with_context(&mut context, param)?
        {
            return Ok(response);
        }
        let id = param
            .id
            .clone()
            .or_else(|| param.extra_string("_id"))
            .filter(|id| !id.trim().is_empty())
            .unwrap_or_else(|| self.id_generator.generate(&param.captcha_type));
        param.id = Some(id.clone());
        let mut context = self.interceptor.create_context();
        let (mut info, generated_by_interceptor) = match self
            .interceptor
            .before_generate_image_with_context(&mut context, param)?
        {
            InterceptorDecision::Return(info) => (info, true),
            InterceptorDecision::Continue | InterceptorDecision::Terminate => {
                (self.generator.generate(param)?, false)
            }
        };
        if !generated_by_interceptor {
            let mut context = self.interceptor.create_context();
            self.interceptor
                .before_wrap_image_captcha_info_with_context(&mut context, param, &mut info)?;
            let mut context = self.interceptor.create_context();
            self.interceptor
                .after_generate_image_with_context(&mut context, param, &info)?;
        }
        let mut context = self.interceptor.create_context();
        let response = match self
            .interceptor
            .before_generate_valid_data_with_context(&mut context, &info)?
        {
            InterceptorDecision::Return(response) => response,
            InterceptorDecision::Continue | InterceptorDecision::Terminate => {
                let mut valid_data = self.validator.generate_image_captcha_valid_data(&info)?;
                valid_data.insert("_id", id.clone());
                let mut context = self.interceptor.create_context();
                self.interceptor.after_generate_valid_data_with_context(
                    &mut context,
                    &info,
                    &mut valid_data,
                )?;
                let key = cache_key(&self.config.prefix, &id)?;
                self.cache.set(
                    &key,
                    valid_data,
                    self.config.expire_for(&param.captcha_type),
                )?;
                ApiResponse::success(info.response(id.clone()))
            }
        };
        let response_data = response.data.clone().unwrap_or_else(|| info.response(id));
        let mut context = self.interceptor.create_context();
        self.interceptor
            .after_generate_with_context(&mut context, &info, &response_data)?;
        Ok(response)
    }

    pub fn matching(&self, id: &str, track: ImageCaptchaTrack) -> ApiResponse<()> {
        self.matching_param(
            id,
            MatchParam {
                track: Some(track),
                drives: None,
            },
        )
    }

    /// Legacy answer-only verification. Disabled unless explicitly enabled on
    /// the builder; it cannot establish that any pointer interaction occurred.
    #[deprecated(
        note = "use matching with a full track; answer-only verification requires explicit opt-in"
    )]
    pub fn matching_percentage(&self, id: &str, percentage: f32) -> bool {
        let Ok(key) = cache_key(&self.config.prefix, id) else {
            return false;
        };
        let Ok(Some(valid_data)) = self.cache.get_and_remove(&key) else {
            return false;
        };
        if !self.config.allow_legacy_percentage {
            return false;
        }
        let Some(original) = valid_data.number(crate::validator::PERCENTAGE_KEY) else {
            return false;
        };
        let tolerant = valid_data
            .number(crate::validator::TOLERANT_KEY)
            .unwrap_or(SimpleImageCaptchaValidator::default().default_tolerant);
        SimpleImageCaptchaValidator::check_percentage(Some(percentage), Some(original), tolerant)
    }

    pub fn matching_param(&self, id: &str, match_param: MatchParam) -> ApiResponse<()> {
        match self.matching_inner(id, match_param) {
            Ok(response) => response,
            Err(error) => ApiResponse::message(Self::error_code(&error), error.to_string()),
        }
    }

    fn error_code(error: &CaptchaError) -> i32 {
        match error {
            CaptchaError::InvalidParameter(_) | CaptchaError::UnsupportedCaptchaType(_) => {
                response_code::INVALID_PARAMETER
            }
            _ => response_code::INTERNAL_ERROR,
        }
    }

    pub fn close(&self) -> Result<()> {
        self.generator.close()?;
        self.cache.close()
    }

    fn matching_inner(&self, id: &str, match_param: MatchParam) -> Result<ApiResponse<()>> {
        let key = cache_key(&self.config.prefix, id)?;
        let Some(mut valid_data) = self.cache.get_and_remove(&key)? else {
            return Ok(ApiResponse::message(response_code::EXPIRED, "已失效"));
        };
        let captcha_type = valid_data
            .string("type")
            .unwrap_or(captcha_type::SLIDER)
            .to_owned();
        valid_data.insert("_id", id.to_owned());
        let valid_json = serde_json::to_value(&valid_data)?;
        let mut context = self.interceptor.create_context();
        if let InterceptorDecision::Return(response) = self.interceptor.before_valid_with_context(
            &mut context,
            &captcha_type,
            &match_param,
            &valid_json,
        )? {
            return Ok(response);
        }
        let Some(track) = match_param.track.as_ref() else {
            return Ok(ApiResponse::message(
                response_code::INVALID_PARAMETER,
                "track must not be null",
            ));
        };
        let basic = self.validator.valid(track, &mut valid_data);
        let valid_json = serde_json::to_value(&valid_data)?;
        let mut context = self.interceptor.create_context();
        if let InterceptorDecision::Return(response) = self.interceptor.after_valid_with_context(
            &mut context,
            &captcha_type,
            &match_param,
            &valid_json,
            &basic,
        )? {
            return Ok(response);
        }
        Ok(basic)
    }

    pub fn captcha_type_by_id(id: &str) -> Option<&str> {
        let mut parts = id.split('_');
        let captcha_type = parts.next()?;
        parts.next().map(|_| captcha_type)
    }

    pub fn config(&self) -> &CaptchaConfig {
        &self.config
    }

    pub fn cache(&self) -> &Arc<dyn CacheStore> {
        &self.cache
    }
}

pub struct CaptchaApplicationBuilder {
    config: CaptchaConfig,
    resource_store: Arc<dyn ResourceStore>,
    generator: Option<Arc<dyn ImageCaptchaGenerator>>,
    image_transform: Option<Arc<dyn ImageTransform>>,
    resource_providers: Option<ResourceProviders>,
    validator: Option<Arc<dyn ImageCaptchaValidator>>,
    cache: Option<Arc<dyn CacheStore>>,
    interceptor: Option<Arc<dyn CaptchaInterceptor>>,
    id_generator: Option<Arc<dyn CaptchaIdGenerator>>,
}

impl Default for CaptchaApplicationBuilder {
    fn default() -> Self {
        Self {
            config: CaptchaConfig::default(),
            resource_store: Arc::new(LocalMemoryResourceStore::default()),
            generator: None,
            image_transform: None,
            resource_providers: None,
            validator: None,
            cache: None,
            interceptor: None,
            id_generator: None,
        }
    }
}

impl CaptchaApplicationBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn prefix(mut self, prefix: impl Into<String>) -> Self {
        self.config.prefix = prefix.into();
        self
    }

    pub fn default_expire_ms(mut self, milliseconds: u64) -> Self {
        self.config.default_expire = Duration::from_millis(milliseconds);
        self
    }

    pub fn expire_ms(mut self, captcha_type: impl Into<String>, milliseconds: u64) -> Self {
        self.config.expire_by_type.insert(
            captcha_type.into().to_ascii_uppercase(),
            Duration::from_millis(milliseconds),
        );
        self
    }

    /// Enables the deprecated, answer-only API for an explicitly trusted legacy
    /// integration. Full track verification remains the default.
    pub fn allow_legacy_percentage(mut self, allow: bool) -> Self {
        self.config.allow_legacy_percentage = allow;
        self
    }

    /// Caller-provided IDs can make POW challenges reusable. Keep disabled for
    /// untrusted requests; an injected server-side ID generator is independent.
    pub fn allow_custom_ids(mut self, allow: bool) -> Self {
        self.config.allow_custom_ids = allow;
        self
    }

    pub fn add_resource(&self, captcha_type: &str, resource: Resource) -> Result<()> {
        self.resource_store.add_resource(captcha_type, resource)
    }

    pub fn add_template(&self, captcha_type: &str, template: ResourceMap) -> Result<()> {
        self.resource_store.add_template(captcha_type, template)
    }

    pub fn resource_store(mut self, store: Arc<dyn ResourceStore>) -> Self {
        self.resource_store = store;
        self
    }

    pub fn resource_providers(mut self, providers: ResourceProviders) -> Self {
        self.resource_providers = Some(providers);
        self
    }

    pub fn add_default_templates(&self) -> Result<()> {
        let base = "assets/cut-image/template";
        let slider_one = ResourceMap::new(Some("default".to_owned()))
            .with(
                ACTIVE_IMAGE,
                Resource::new("embedded", format!("{base}/slider_1/active.png")),
            )
            .with(
                FIXED_IMAGE,
                Resource::new("embedded", format!("{base}/slider_1/fixed.png")),
            );
        let slider_two = ResourceMap::new(Some("default".to_owned()))
            .with(
                ACTIVE_IMAGE,
                Resource::new("embedded", format!("{base}/slider_2/active.png")),
            )
            .with(
                FIXED_IMAGE,
                Resource::new("embedded", format!("{base}/slider_2/fixed.png")),
            );
        let rotate = ResourceMap::new(Some("default".to_owned()))
            .with(
                ACTIVE_IMAGE,
                Resource::new("embedded", format!("{base}/rotate_1/active.png")),
            )
            .with(
                FIXED_IMAGE,
                Resource::new("embedded", format!("{base}/rotate_1/fixed.png")),
            );
        self.add_template(captcha_type::SLIDER, slider_one)?;
        self.add_template(captcha_type::SLIDER, slider_two)?;
        self.add_template(captcha_type::ROTATE, rotate)?;
        self.add_resource(
            "font",
            Resource::new(
                "embedded",
                format!("{base}/fonts/BehaviorVerificationSerif-Regular.ttf"),
            ),
        )?;
        Ok(())
    }

    pub fn generator(mut self, generator: Arc<dyn ImageCaptchaGenerator>) -> Self {
        self.generator = Some(generator);
        self
    }

    pub fn image_transform(mut self, image_transform: Arc<dyn ImageTransform>) -> Self {
        self.image_transform = Some(image_transform);
        self
    }

    pub fn validator(mut self, validator: Arc<dyn ImageCaptchaValidator>) -> Self {
        self.validator = Some(validator);
        self
    }

    pub fn cache(mut self, cache: Arc<dyn CacheStore>) -> Self {
        self.cache = Some(cache);
        self
    }

    pub fn interceptor(mut self, interceptor: Arc<dyn CaptchaInterceptor>) -> Self {
        self.interceptor = Some(interceptor);
        self
    }

    pub fn id_generator(mut self, id_generator: Arc<dyn CaptchaIdGenerator>) -> Self {
        self.id_generator = Some(id_generator);
        self
    }

    pub fn build(self) -> CaptchaApplication {
        let manager = Arc::new(match self.resource_providers {
            Some(providers) => {
                ImageCaptchaResourceManager::with_providers(self.resource_store, providers)
            }
            None => ImageCaptchaResourceManager::new(self.resource_store),
        });
        let generator = self.generator.unwrap_or_else(|| {
            let image_transform = self
                .image_transform
                .unwrap_or_else(|| Arc::new(Base64ImageTransform));
            Arc::new(MultiImageCaptchaGenerator::with_transform(
                manager,
                image_transform,
            ))
        });
        CaptchaApplication {
            generator,
            validator: self
                .validator
                .unwrap_or_else(|| Arc::new(SimpleImageCaptchaValidator::default())),
            cache: self
                .cache
                .unwrap_or_else(|| Arc::new(LocalCacheStore::default())),
            interceptor: self.interceptor.unwrap_or_else(|| {
                let mut checks = CaptchaInterceptorGroup::new("default");
                checks.add(ParamCheckInterceptor);
                checks.add(BasicTrackCaptchaInterceptor);
                Arc::new(checks)
            }),
            id_generator: self
                .id_generator
                .unwrap_or_else(|| Arc::new(UuidCaptchaIdGenerator)),
            config: self.config,
        }
    }
}
