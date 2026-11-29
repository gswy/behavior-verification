use crate::error::Result;
use crate::generator::ImageCaptchaInfo;
use crate::protocol::{
    ApiResponse, CaptchaResponse, GenerateParam, ImageCaptchaTrack, MatchParam, ValidationData,
};
use crate::validator::validate_basic_track;
use serde_json::Value;

pub trait CaptchaInterceptor: Send + Sync {
    fn name(&self) -> &str {
        "interceptor"
    }

    fn before_generate(
        &self,
        _param: &GenerateParam,
    ) -> Result<Option<ApiResponse<CaptchaResponse>>> {
        Ok(None)
    }

    fn before_generate_image(&self, _param: &GenerateParam) -> Result<Option<ImageCaptchaInfo>> {
        Ok(None)
    }

    fn before_wrap_image_captcha_info(
        &self,
        _param: &GenerateParam,
        _info: &mut ImageCaptchaInfo,
    ) -> Result<()> {
        Ok(())
    }

    fn after_generate_image(&self, _param: &GenerateParam, _info: &ImageCaptchaInfo) -> Result<()> {
        Ok(())
    }

    fn before_generate_valid_data(
        &self,
        _info: &ImageCaptchaInfo,
    ) -> Result<Option<ApiResponse<CaptchaResponse>>> {
        Ok(None)
    }

    fn after_generate_valid_data(
        &self,
        _info: &ImageCaptchaInfo,
        _valid_data: &mut ValidationData,
    ) -> Result<()> {
        Ok(())
    }

    fn after_generate(&self, _info: &ImageCaptchaInfo, _response: &CaptchaResponse) -> Result<()> {
        Ok(())
    }

    fn before_valid(
        &self,
        _captcha_type: &str,
        _match_param: &MatchParam,
        _valid_data: &Value,
    ) -> Result<Option<ApiResponse<()>>> {
        Ok(None)
    }

    fn after_valid(
        &self,
        _captcha_type: &str,
        _match_param: &MatchParam,
        _valid_data: &Value,
        _basic_valid: &ApiResponse<()>,
    ) -> Result<Option<ApiResponse<()>>> {
        Ok(None)
    }
}

#[derive(Default)]
pub struct EmptyCaptchaInterceptor;

impl CaptchaInterceptor for EmptyCaptchaInterceptor {
    fn name(&self) -> &str {
        "empty"
    }
}

pub struct CaptchaInterceptorGroup {
    name: String,
    interceptors: Vec<Box<dyn CaptchaInterceptor>>,
}

impl CaptchaInterceptorGroup {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            interceptors: Vec::new(),
        }
    }

    pub fn add<I>(&mut self, interceptor: I)
    where
        I: CaptchaInterceptor + 'static,
    {
        self.interceptors.push(Box::new(interceptor));
    }

    pub fn print_tree(&self) -> String {
        self.interceptors
            .iter()
            .map(|interceptor| format!("|-----[{}]\n", interceptor.name()))
            .collect()
    }
}

impl Default for CaptchaInterceptorGroup {
    fn default() -> Self {
        Self::new("group_interceptor")
    }
}

impl CaptchaInterceptor for CaptchaInterceptorGroup {
    fn name(&self) -> &str {
        &self.name
    }

    fn before_generate(
        &self,
        param: &GenerateParam,
    ) -> Result<Option<ApiResponse<CaptchaResponse>>> {
        let mut result = None;
        for interceptor in &self.interceptors {
            if let Some(response) = interceptor.before_generate(param)? {
                result = Some(response);
            }
        }
        Ok(result)
    }

    fn after_generate(&self, info: &ImageCaptchaInfo, response: &CaptchaResponse) -> Result<()> {
        for interceptor in &self.interceptors {
            interceptor.after_generate(info, response)?;
        }
        Ok(())
    }

    fn before_generate_image(&self, param: &GenerateParam) -> Result<Option<ImageCaptchaInfo>> {
        let mut result = None;
        for interceptor in &self.interceptors {
            if let Some(info) = interceptor.before_generate_image(param)? {
                result = Some(info);
            }
        }
        Ok(result)
    }

    fn before_wrap_image_captcha_info(
        &self,
        param: &GenerateParam,
        info: &mut ImageCaptchaInfo,
    ) -> Result<()> {
        for interceptor in &self.interceptors {
            interceptor.before_wrap_image_captcha_info(param, info)?;
        }
        Ok(())
    }

    fn after_generate_image(&self, param: &GenerateParam, info: &ImageCaptchaInfo) -> Result<()> {
        for interceptor in &self.interceptors {
            interceptor.after_generate_image(param, info)?;
        }
        Ok(())
    }

    fn before_generate_valid_data(
        &self,
        info: &ImageCaptchaInfo,
    ) -> Result<Option<ApiResponse<CaptchaResponse>>> {
        let mut result = None;
        for interceptor in &self.interceptors {
            if let Some(response) = interceptor.before_generate_valid_data(info)? {
                result = Some(response);
            }
        }
        Ok(result)
    }

    fn after_generate_valid_data(
        &self,
        info: &ImageCaptchaInfo,
        valid_data: &mut ValidationData,
    ) -> Result<()> {
        for interceptor in &self.interceptors {
            interceptor.after_generate_valid_data(info, valid_data)?;
        }
        Ok(())
    }

    fn before_valid(
        &self,
        captcha_type: &str,
        match_param: &MatchParam,
        valid_data: &Value,
    ) -> Result<Option<ApiResponse<()>>> {
        let mut result = None;
        for interceptor in &self.interceptors {
            if let Some(response) =
                interceptor.before_valid(captcha_type, match_param, valid_data)?
            {
                result = Some(response);
            }
        }
        Ok(result)
    }

    fn after_valid(
        &self,
        captcha_type: &str,
        match_param: &MatchParam,
        valid_data: &Value,
        basic_valid: &ApiResponse<()>,
    ) -> Result<Option<ApiResponse<()>>> {
        let mut result = None;
        for interceptor in &self.interceptors {
            if let Some(response) =
                interceptor.after_valid(captcha_type, match_param, valid_data, basic_valid)?
            {
                result = Some(response);
            }
        }
        Ok(result)
    }
}

#[derive(Default)]
pub struct ParamCheckInterceptor;

impl CaptchaInterceptor for ParamCheckInterceptor {
    fn name(&self) -> &str {
        "param_check"
    }

    fn before_valid(
        &self,
        _captcha_type: &str,
        match_param: &MatchParam,
        _valid_data: &Value,
    ) -> Result<Option<ApiResponse<()>>> {
        let track = match_param.track.as_ref().ok_or_else(|| {
            crate::error::CaptchaError::InvalidParameter("track must not be null".to_owned())
        })?;
        validate_track_fields(track)?;
        Ok(None)
    }
}

fn validate_track_fields(track: &ImageCaptchaTrack) -> Result<()> {
    if track.bg_image_width.is_none() {
        return Err(crate::error::CaptchaError::InvalidParameter(
            "bgImageWidth must not be null".to_owned(),
        ));
    }
    if track.bg_image_height.is_none() {
        return Err(crate::error::CaptchaError::InvalidParameter(
            "bgImageHeight must not be null".to_owned(),
        ));
    }
    if track.start_time.is_none() {
        return Err(crate::error::CaptchaError::InvalidParameter(
            "startTime must not be null".to_owned(),
        ));
    }
    if track.stop_time.is_none() {
        return Err(crate::error::CaptchaError::InvalidParameter(
            "stopTime must not be null".to_owned(),
        ));
    }
    if track.track_list.iter().any(|point| {
        point.x.is_none() || point.y.is_none() || point.t.is_none() || point.track_type.is_empty()
    }) {
        return Err(crate::error::CaptchaError::InvalidParameter(
            "track[x,y,t,type] must not be null".to_owned(),
        ));
    }
    if track.track_list.is_empty() {
        return Err(crate::error::CaptchaError::InvalidParameter(
            "trackList must not be null".to_owned(),
        ));
    }
    Ok(())
}

#[derive(Default)]
pub struct BasicTrackCaptchaInterceptor;

impl CaptchaInterceptor for BasicTrackCaptchaInterceptor {
    fn name(&self) -> &str {
        "basic_track_check"
    }

    fn after_valid(
        &self,
        captcha_type: &str,
        match_param: &MatchParam,
        _valid_data: &Value,
        basic_valid: &ApiResponse<()>,
    ) -> Result<Option<ApiResponse<()>>> {
        if !basic_valid.is_success()
            || !captcha_type.eq_ignore_ascii_case("SLIDER")
                && !captcha_type.eq_ignore_ascii_case("ROTATE")
                && !captcha_type.eq_ignore_ascii_case("CONCAT")
        {
            return Ok(None);
        }
        let Some(track) = match_param.track.as_ref() else {
            return Ok(None);
        };
        if validate_basic_track(track) {
            Ok(None)
        } else {
            Ok(Some(ApiResponse::message(50001, "basic track check fail")))
        }
    }
}
