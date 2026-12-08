use crate::error::Result;
use crate::generator::ImageCaptchaInfo;
use crate::protocol::{
    ApiResponse, CaptchaResponse, GenerateParam, ImageCaptchaTrack, MatchParam, ValidationData,
};
use crate::validator::validate_basic_track;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InterceptorDecision<T> {
    Continue,
    Return(T),
    Terminate,
}

#[derive(Clone, Debug)]
pub struct InterceptorContext {
    name: String,
    current: Option<usize>,
    count: usize,
    parent: Option<Arc<InterceptorContext>>,
    previous_return: Option<Value>,
    shared_data: Arc<parking_lot::Mutex<Map<String, Value>>>,
}

impl InterceptorContext {
    pub fn new(
        name: impl Into<String>,
        count: usize,
        parent: Option<Arc<InterceptorContext>>,
    ) -> Self {
        Self {
            name: name.into(),
            current: None,
            count,
            parent,
            previous_return: None,
            shared_data: Arc::new(parking_lot::Mutex::new(Map::new())),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn current(&self) -> Option<usize> {
        self.current
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn parent(&self) -> Option<&Arc<InterceptorContext>> {
        self.parent.as_ref()
    }

    pub fn previous_return<T>(&self) -> Option<T>
    where
        T: DeserializeOwned,
    {
        self.previous_return
            .as_ref()
            .and_then(|value| serde_json::from_value(value.clone()).ok())
    }

    pub fn shared<T>(&self, key: &str) -> Option<T>
    where
        T: DeserializeOwned,
    {
        self.shared_data
            .lock()
            .get(key)
            .and_then(|value| serde_json::from_value(value.clone()).ok())
    }

    pub fn set_shared<T>(&self, key: impl Into<String>, value: T) -> Result<()>
    where
        T: Serialize,
    {
        let value = serde_json::to_value(value)?;
        self.shared_data.lock().insert(key.into(), value);
        Ok(())
    }

    fn set_current(&mut self, current: usize) {
        self.current = Some(current);
    }

    fn set_previous_return<T>(&mut self, value: &T) -> Result<()>
    where
        T: Serialize,
    {
        self.previous_return = Some(serde_json::to_value(value)?);
        Ok(())
    }

    fn child(&self, name: impl Into<String>, count: usize) -> Self {
        Self {
            name: name.into(),
            current: None,
            count,
            parent: Some(Arc::new(self.clone())),
            previous_return: self.previous_return.clone(),
            shared_data: self.shared_data.clone(),
        }
    }
}

pub trait CaptchaInterceptor: Send + Sync {
    fn name(&self) -> &str {
        "interceptor"
    }

    fn create_context(&self) -> InterceptorContext {
        InterceptorContext::new(self.name(), 1, None)
    }

    fn before_generate(
        &self,
        _param: &GenerateParam,
    ) -> Result<Option<ApiResponse<CaptchaResponse>>> {
        Ok(None)
    }

    fn before_generate_with_context(
        &self,
        _context: &mut InterceptorContext,
        param: &GenerateParam,
    ) -> Result<InterceptorDecision<ApiResponse<CaptchaResponse>>> {
        Ok(match self.before_generate(param)? {
            Some(response) => InterceptorDecision::Return(response),
            None => InterceptorDecision::Continue,
        })
    }

    fn before_generate_image(&self, _param: &GenerateParam) -> Result<Option<ImageCaptchaInfo>> {
        Ok(None)
    }

    fn before_generate_image_with_context(
        &self,
        _context: &mut InterceptorContext,
        param: &GenerateParam,
    ) -> Result<InterceptorDecision<ImageCaptchaInfo>> {
        Ok(match self.before_generate_image(param)? {
            Some(info) => InterceptorDecision::Return(info),
            None => InterceptorDecision::Continue,
        })
    }

    fn before_wrap_image_captcha_info(
        &self,
        _param: &GenerateParam,
        _info: &mut ImageCaptchaInfo,
    ) -> Result<()> {
        Ok(())
    }

    fn before_wrap_image_captcha_info_with_context(
        &self,
        _context: &mut InterceptorContext,
        param: &GenerateParam,
        info: &mut ImageCaptchaInfo,
    ) -> Result<InterceptorDecision<()>> {
        self.before_wrap_image_captcha_info(param, info)?;
        Ok(InterceptorDecision::Continue)
    }

    fn after_generate_image(&self, _param: &GenerateParam, _info: &ImageCaptchaInfo) -> Result<()> {
        Ok(())
    }

    fn after_generate_image_with_context(
        &self,
        _context: &mut InterceptorContext,
        param: &GenerateParam,
        info: &ImageCaptchaInfo,
    ) -> Result<InterceptorDecision<()>> {
        self.after_generate_image(param, info)?;
        Ok(InterceptorDecision::Continue)
    }

    fn before_generate_valid_data(
        &self,
        _info: &ImageCaptchaInfo,
    ) -> Result<Option<ApiResponse<CaptchaResponse>>> {
        Ok(None)
    }

    fn before_generate_valid_data_with_context(
        &self,
        _context: &mut InterceptorContext,
        info: &ImageCaptchaInfo,
    ) -> Result<InterceptorDecision<ApiResponse<CaptchaResponse>>> {
        Ok(match self.before_generate_valid_data(info)? {
            Some(response) => InterceptorDecision::Return(response),
            None => InterceptorDecision::Continue,
        })
    }

    fn after_generate_valid_data(
        &self,
        _info: &ImageCaptchaInfo,
        _valid_data: &mut ValidationData,
    ) -> Result<()> {
        Ok(())
    }

    fn after_generate_valid_data_with_context(
        &self,
        _context: &mut InterceptorContext,
        info: &ImageCaptchaInfo,
        valid_data: &mut ValidationData,
    ) -> Result<InterceptorDecision<()>> {
        self.after_generate_valid_data(info, valid_data)?;
        Ok(InterceptorDecision::Continue)
    }

    fn after_generate(&self, _info: &ImageCaptchaInfo, _response: &CaptchaResponse) -> Result<()> {
        Ok(())
    }

    fn after_generate_with_context(
        &self,
        _context: &mut InterceptorContext,
        info: &ImageCaptchaInfo,
        response: &CaptchaResponse,
    ) -> Result<InterceptorDecision<()>> {
        self.after_generate(info, response)?;
        Ok(InterceptorDecision::Continue)
    }

    fn before_valid(
        &self,
        _captcha_type: &str,
        _match_param: &MatchParam,
        _valid_data: &Value,
    ) -> Result<Option<ApiResponse<()>>> {
        Ok(None)
    }

    fn before_valid_with_context(
        &self,
        _context: &mut InterceptorContext,
        captcha_type: &str,
        match_param: &MatchParam,
        valid_data: &Value,
    ) -> Result<InterceptorDecision<ApiResponse<()>>> {
        Ok(
            match self.before_valid(captcha_type, match_param, valid_data)? {
                Some(response) => InterceptorDecision::Return(response),
                None => InterceptorDecision::Continue,
            },
        )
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

    fn after_valid_with_context(
        &self,
        _context: &mut InterceptorContext,
        captcha_type: &str,
        match_param: &MatchParam,
        valid_data: &Value,
        basic_valid: &ApiResponse<()>,
    ) -> Result<InterceptorDecision<ApiResponse<()>>> {
        Ok(
            match self.after_valid(captcha_type, match_param, valid_data, basic_valid)? {
                Some(response) => InterceptorDecision::Return(response),
                None => InterceptorDecision::Continue,
            },
        )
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

    fn create_context(&self) -> InterceptorContext {
        InterceptorContext::new(self.name.clone(), self.interceptors.len(), None)
    }

    fn before_generate_with_context(
        &self,
        context: &mut InterceptorContext,
        param: &GenerateParam,
    ) -> Result<InterceptorDecision<ApiResponse<CaptchaResponse>>> {
        let mut child = context.child(self.name.clone(), self.interceptors.len());
        let mut result = None;
        for (index, interceptor) in self.interceptors.iter().enumerate() {
            child.set_current(index);
            match interceptor.before_generate_with_context(&mut child, param)? {
                InterceptorDecision::Continue => {}
                InterceptorDecision::Return(response) => {
                    child.set_previous_return(&response)?;
                    result = Some(response);
                }
                InterceptorDecision::Terminate => break,
            }
        }
        Ok(result.map_or(InterceptorDecision::Continue, InterceptorDecision::Return))
    }

    fn before_generate_image_with_context(
        &self,
        context: &mut InterceptorContext,
        param: &GenerateParam,
    ) -> Result<InterceptorDecision<ImageCaptchaInfo>> {
        let mut child = context.child(self.name.clone(), self.interceptors.len());
        let mut result = None;
        for (index, interceptor) in self.interceptors.iter().enumerate() {
            child.set_current(index);
            match interceptor.before_generate_image_with_context(&mut child, param)? {
                InterceptorDecision::Continue => {}
                InterceptorDecision::Return(info) => {
                    child.set_previous_return(&info)?;
                    result = Some(info);
                }
                InterceptorDecision::Terminate => break,
            }
        }
        Ok(result.map_or(InterceptorDecision::Continue, InterceptorDecision::Return))
    }

    fn before_wrap_image_captcha_info_with_context(
        &self,
        context: &mut InterceptorContext,
        param: &GenerateParam,
        info: &mut ImageCaptchaInfo,
    ) -> Result<InterceptorDecision<()>> {
        let mut child = context.child(self.name.clone(), self.interceptors.len());
        for (index, interceptor) in self.interceptors.iter().enumerate() {
            child.set_current(index);
            match interceptor
                .before_wrap_image_captcha_info_with_context(&mut child, param, info)?
            {
                InterceptorDecision::Continue => {}
                InterceptorDecision::Return(()) => {}
                InterceptorDecision::Terminate => break,
            }
        }
        Ok(InterceptorDecision::Continue)
    }

    fn after_generate_image_with_context(
        &self,
        context: &mut InterceptorContext,
        param: &GenerateParam,
        info: &ImageCaptchaInfo,
    ) -> Result<InterceptorDecision<()>> {
        let mut child = context.child(self.name.clone(), self.interceptors.len());
        for (index, interceptor) in self.interceptors.iter().enumerate() {
            child.set_current(index);
            match interceptor.after_generate_image_with_context(&mut child, param, info)? {
                InterceptorDecision::Continue | InterceptorDecision::Return(()) => {}
                InterceptorDecision::Terminate => break,
            }
        }
        Ok(InterceptorDecision::Continue)
    }

    fn before_generate_valid_data_with_context(
        &self,
        context: &mut InterceptorContext,
        info: &ImageCaptchaInfo,
    ) -> Result<InterceptorDecision<ApiResponse<CaptchaResponse>>> {
        let mut child = context.child(self.name.clone(), self.interceptors.len());
        let mut result = None;
        for (index, interceptor) in self.interceptors.iter().enumerate() {
            child.set_current(index);
            match interceptor.before_generate_valid_data_with_context(&mut child, info)? {
                InterceptorDecision::Continue => {}
                InterceptorDecision::Return(response) => {
                    child.set_previous_return(&response)?;
                    result = Some(response);
                }
                InterceptorDecision::Terminate => break,
            }
        }
        Ok(result.map_or(InterceptorDecision::Continue, InterceptorDecision::Return))
    }

    fn after_generate_valid_data_with_context(
        &self,
        context: &mut InterceptorContext,
        info: &ImageCaptchaInfo,
        valid_data: &mut ValidationData,
    ) -> Result<InterceptorDecision<()>> {
        let mut child = context.child(self.name.clone(), self.interceptors.len());
        for (index, interceptor) in self.interceptors.iter().enumerate() {
            child.set_current(index);
            match interceptor
                .after_generate_valid_data_with_context(&mut child, info, valid_data)?
            {
                InterceptorDecision::Continue | InterceptorDecision::Return(()) => {}
                InterceptorDecision::Terminate => break,
            }
        }
        Ok(InterceptorDecision::Continue)
    }

    fn after_generate_with_context(
        &self,
        context: &mut InterceptorContext,
        info: &ImageCaptchaInfo,
        response: &CaptchaResponse,
    ) -> Result<InterceptorDecision<()>> {
        let mut child = context.child(self.name.clone(), self.interceptors.len());
        for (index, interceptor) in self.interceptors.iter().enumerate() {
            child.set_current(index);
            match interceptor.after_generate_with_context(&mut child, info, response)? {
                InterceptorDecision::Continue | InterceptorDecision::Return(()) => {}
                InterceptorDecision::Terminate => break,
            }
        }
        Ok(InterceptorDecision::Continue)
    }

    fn before_valid_with_context(
        &self,
        context: &mut InterceptorContext,
        captcha_type: &str,
        match_param: &MatchParam,
        valid_data: &Value,
    ) -> Result<InterceptorDecision<ApiResponse<()>>> {
        let mut child = context.child(self.name.clone(), self.interceptors.len());
        let mut result = None;
        for (index, interceptor) in self.interceptors.iter().enumerate() {
            child.set_current(index);
            match interceptor.before_valid_with_context(
                &mut child,
                captcha_type,
                match_param,
                valid_data,
            )? {
                InterceptorDecision::Continue => {}
                InterceptorDecision::Return(response) => {
                    child.set_previous_return(&response)?;
                    result = Some(response);
                }
                InterceptorDecision::Terminate => break,
            }
        }
        Ok(result.map_or(InterceptorDecision::Continue, InterceptorDecision::Return))
    }

    fn after_valid_with_context(
        &self,
        context: &mut InterceptorContext,
        captcha_type: &str,
        match_param: &MatchParam,
        valid_data: &Value,
        basic_valid: &ApiResponse<()>,
    ) -> Result<InterceptorDecision<ApiResponse<()>>> {
        let mut child = context.child(self.name.clone(), self.interceptors.len());
        let mut result = None;
        for (index, interceptor) in self.interceptors.iter().enumerate() {
            child.set_current(index);
            match interceptor.after_valid_with_context(
                &mut child,
                captcha_type,
                match_param,
                valid_data,
                basic_valid,
            )? {
                InterceptorDecision::Continue => {}
                InterceptorDecision::Return(response) => {
                    child.set_previous_return(&response)?;
                    result = Some(response);
                }
                InterceptorDecision::Terminate => break,
            }
        }
        Ok(result.map_or(InterceptorDecision::Continue, InterceptorDecision::Return))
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
    if let Some(error) = crate::validator::SimpleImageCaptchaValidator::validate_track_shape(track)
    {
        return Err(crate::error::CaptchaError::InvalidParameter(error.msg));
    }
    if let (Some(start), Some(stop)) = (track.start_time, track.stop_time)
        && (start < 0
            || stop
                .checked_sub(start)
                .is_none_or(|duration| !(0..=60_000).contains(&duration)))
    {
        return Err(crate::error::CaptchaError::InvalidParameter(
            "invalid track time range".to_owned(),
        ));
    }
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
