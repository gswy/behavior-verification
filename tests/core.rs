use behavior_verification::application::CaptchaApplication;
use behavior_verification::cache::{CacheStore, cache_key};
use behavior_verification::generator::ImageCaptchaInfo;
use behavior_verification::interceptor::{
    CaptchaInterceptor, CaptchaInterceptorGroup, InterceptorContext, InterceptorDecision,
};
use behavior_verification::protocol::{GenerateParam, ImageCaptchaTrack, TrackPoint, captcha_type};
use behavior_verification::resource::{
    EmbeddedResourceProvider, LocalMemoryResourceStore, Resource, ResourceProviders, ResourceStore,
};
use behavior_verification::validator::pow_prng_hex;
use behavior_verification::{ImageTransform, ImageTransformData};
use image::DynamicImage;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

struct OrderInterceptor {
    order: Arc<Mutex<Vec<&'static str>>>,
}

struct FixedTransform;

impl ImageTransform for FixedTransform {
    fn transform(
        &self,
        _param: &GenerateParam,
        _background: Option<&DynamicImage>,
        _template: Option<&DynamicImage>,
        _background_resource: Option<&serde_json::Value>,
        _template_resource: Option<&serde_json::Value>,
        _custom_data: &serde_json::Value,
    ) -> behavior_verification::Result<ImageTransformData> {
        Ok(ImageTransformData {
            background_image: Some("https://cdn.example/background.jpg".to_owned()),
            template_image: Some("https://cdn.example/template.png".to_owned()),
        })
    }
}

struct TerminatingInterceptor {
    calls: Arc<AtomicUsize>,
    saw_parent: Arc<AtomicUsize>,
}

struct FixedIdGenerator;

impl behavior_verification::CaptchaIdGenerator for FixedIdGenerator {
    fn generate(&self, captcha_type: &str) -> String {
        format!("{captcha_type}_fixed")
    }
}

impl CaptchaInterceptor for TerminatingInterceptor {
    fn before_generate_with_context(
        &self,
        context: &mut InterceptorContext,
        _param: &GenerateParam,
    ) -> behavior_verification::Result<
        InterceptorDecision<
            behavior_verification::ApiResponse<behavior_verification::protocol::CaptchaResponse>,
        >,
    > {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if context.parent().is_some() {
            self.saw_parent.fetch_add(1, Ordering::SeqCst);
        }
        context.set_shared("seen", true)?;
        Ok(InterceptorDecision::Terminate)
    }
}

impl CaptchaInterceptor for OrderInterceptor {
    fn before_generate(
        &self,
        _param: &GenerateParam,
    ) -> behavior_verification::Result<
        Option<
            behavior_verification::ApiResponse<behavior_verification::protocol::CaptchaResponse>,
        >,
    > {
        self.order.lock().unwrap().push("before_generate");
        Ok(None)
    }

    fn before_generate_image(
        &self,
        _param: &GenerateParam,
    ) -> behavior_verification::Result<Option<ImageCaptchaInfo>> {
        self.order.lock().unwrap().push("before_generate_image");
        Ok(None)
    }

    fn before_wrap_image_captcha_info(
        &self,
        _param: &GenerateParam,
        _info: &mut ImageCaptchaInfo,
    ) -> behavior_verification::Result<()> {
        self.order.lock().unwrap().push("before_wrap");
        Ok(())
    }

    fn after_generate_image(
        &self,
        _param: &GenerateParam,
        _info: &ImageCaptchaInfo,
    ) -> behavior_verification::Result<()> {
        self.order.lock().unwrap().push("after_generate_image");
        Ok(())
    }

    fn before_generate_valid_data(
        &self,
        _info: &ImageCaptchaInfo,
    ) -> behavior_verification::Result<
        Option<
            behavior_verification::ApiResponse<behavior_verification::protocol::CaptchaResponse>,
        >,
    > {
        self.order.lock().unwrap().push("before_valid_data");
        Ok(None)
    }

    fn after_generate_valid_data(
        &self,
        _info: &ImageCaptchaInfo,
        _valid_data: &mut behavior_verification::protocol::ValidationData,
    ) -> behavior_verification::Result<()> {
        self.order.lock().unwrap().push("after_valid_data");
        Ok(())
    }

    fn after_generate(
        &self,
        _info: &ImageCaptchaInfo,
        _response: &behavior_verification::protocol::CaptchaResponse,
    ) -> behavior_verification::Result<()> {
        self.order.lock().unwrap().push("after_generate");
        Ok(())
    }
}

const BACKGROUND: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/cut-image/resource/1.jpg"
);
const EMBEDDED_BACKGROUND: &str = "assets/cut-image/resource/1.jpg";

fn application() -> CaptchaApplication {
    let builder = CaptchaApplication::builder()
        .default_expire_ms(10_000)
        .expire_ms(captcha_type::WORD_IMAGE_CLICK, 60_000)
        .expire_ms(captcha_type::POW, 60_000);
    builder.add_default_templates().unwrap();
    builder
        .add_resource(captcha_type::SLIDER, Resource::new("classpath", BACKGROUND))
        .unwrap();
    builder
        .add_resource(captcha_type::ROTATE, Resource::new("classpath", BACKGROUND))
        .unwrap();
    builder
        .add_resource(captcha_type::CONCAT, Resource::new("classpath", BACKGROUND))
        .unwrap();
    builder
        .add_resource(
            captcha_type::WORD_IMAGE_CLICK,
            Resource::new("classpath", BACKGROUND),
        )
        .unwrap();
    builder.build()
}

fn valid_track(width: f32, percentage: f32) -> ImageCaptchaTrack {
    ImageCaptchaTrack {
        bg_image_width: Some(width),
        bg_image_height: Some(360.0),
        template_image_width: None,
        template_image_height: None,
        start_time: Some(0),
        stop_time: Some(800),
        left: None,
        top: None,
        track_list: (0..40)
            .map(|i| {
                let fraction = i as f32 / 39.0;
                TrackPoint {
                    x: Some(width * percentage * fraction),
                    y: Some(0.0),
                    t: Some(800.0 * fraction),
                    track_type: if i == 0 {
                        "down"
                    } else if i == 39 {
                        "up"
                    } else {
                        "move"
                    }
                    .to_owned(),
                }
            })
            .collect(),
        data: None,
    }
}

#[test]
fn slider_generation_and_one_shot_matching_work() {
    let app = application();
    let response = app.generate_captcha_type(captcha_type::SLIDER);
    assert!(response.is_success(), "{}", response.msg);
    let response_data = response.data.unwrap();
    assert!(
        response_data
            .background_image
            .as_deref()
            .unwrap()
            .starts_with("data:image/jpeg;base64,")
    );
    assert!(
        response_data
            .template_image
            .as_deref()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );

    let key = cache_key("captcha", &response_data.id).unwrap();
    let validation = app.cache().get(&key).unwrap().unwrap();
    let percentage = validation.number("percentage").unwrap();
    let valid = app.matching(&response_data.id, valid_track(600.0, percentage));
    assert!(valid.is_success(), "{}", valid.msg);
    let replay = app.matching(&response_data.id, valid_track(600.0, percentage));
    assert_eq!(replay.code, 4000);
}

#[test]
fn rotate_and_concat_generate_protocol_data() {
    let app = application();
    let rotate = app.generate_captcha_type(captcha_type::ROTATE);
    assert!(rotate.is_success(), "{}", rotate.msg);
    assert_eq!(rotate.data.unwrap().captcha_type, captcha_type::ROTATE);

    let concat = app.generate_captcha_type(captcha_type::CONCAT);
    assert!(concat.is_success(), "{}", concat.msg);
    let concat_data = concat.data.unwrap();
    assert_eq!(concat_data.captcha_type, captcha_type::CONCAT);
    assert!(concat_data.data.unwrap().get("randomY").is_some());
}

#[test]
fn pow_hex_matches_sha256_reference() {
    assert_eq!(pow_prng_hex("abc", 8), "ba7816bf");
}

#[test]
fn local_cache_supports_ttl_and_counter() {
    let store = behavior_verification::cache::LocalCacheStore::default();
    store.incr("counter", 2, Duration::from_secs(1)).unwrap();
    store.incr("counter", 3, Duration::from_secs(1)).unwrap();
    assert_eq!(store.get_long("counter").unwrap(), Some(5));
    let mut data = behavior_verification::protocol::ValidationData::default();
    data.insert("value", json!(true));
    store.set("value", data, Duration::from_millis(1)).unwrap();
    std::thread::sleep(Duration::from_millis(3));
    assert!(store.get("value").unwrap().is_none());
}

#[test]
fn local_cache_get_and_remove_is_atomic_under_competition() {
    let store = Arc::new(behavior_verification::cache::LocalCacheStore::default());
    let mut value = behavior_verification::protocol::ValidationData::default();
    value.insert("value", json!(true));
    store
        .set("captcha:race", value, Duration::from_secs(1))
        .unwrap();
    let handles: Vec<_> = (0..16)
        .map(|_| {
            let store = store.clone();
            thread::spawn(move || store.get_and_remove("captcha:race").unwrap().is_some())
        })
        .collect();
    let consumed = handles
        .into_iter()
        .filter_map(|handle| handle.join().ok())
        .filter(|consumed| *consumed)
        .count();
    assert_eq!(consumed, 1);
}

#[test]
fn word_click_generates_with_bundled_font() {
    let app = application();
    let response = app.generate_captcha_type(captcha_type::WORD_IMAGE_CLICK);
    assert!(response.is_success(), "{}", response.msg);
    let data = response.data.unwrap();
    assert_eq!(data.captcha_type, captcha_type::WORD_IMAGE_CLICK);
    assert!(data.template_image.is_some());
}

#[test]
fn slider_obfuscation_generates() {
    let app = application();
    let param = GenerateParam::builder()
        .captcha_type(captcha_type::SLIDER)
        .obfuscate(true)
        .build();
    let response = app.generate_captcha_with_param(param);
    assert!(response.is_success(), "{}", response.msg);
}

#[test]
fn custom_image_transform_controls_public_image_urls() {
    let builder = CaptchaApplication::builder().image_transform(Arc::new(FixedTransform));
    builder.add_default_templates().unwrap();
    builder
        .add_resource(captcha_type::SLIDER, Resource::new("classpath", BACKGROUND))
        .unwrap();
    let response = builder.build().generate_captcha_type(captcha_type::SLIDER);
    let data = response.data.unwrap();
    assert_eq!(
        data.background_image.as_deref(),
        Some("https://cdn.example/background.jpg")
    );
    assert_eq!(
        data.template_image.as_deref(),
        Some("https://cdn.example/template.png")
    );
}

#[test]
fn built_in_resources_work_without_source_tree_paths() {
    let builder = CaptchaApplication::builder();
    builder.add_default_templates().unwrap();
    builder
        .add_resource(
            captcha_type::SLIDER,
            Resource::new("embedded", EMBEDDED_BACKGROUND),
        )
        .unwrap();
    let response = builder.build().generate_captcha_type(captcha_type::SLIDER);
    assert!(response.is_success(), "{}", response.msg);
}

#[test]
fn custom_embedded_provider_can_replace_a_resource_namespace() {
    let mut providers = ResourceProviders::new();
    providers.register(Arc::new(
        EmbeddedResourceProvider::new().with_resource("custom/value", vec![1, 2, 3]),
    ));
    let resource = Resource::new("embedded", "custom/value");
    let bytes = providers.read(&resource).unwrap();
    assert_eq!(bytes, vec![1, 2, 3]);
}

#[test]
fn caller_supplied_id_is_used_and_consumed_once() {
    let app = CaptchaApplication::builder().allow_custom_ids(true).build();
    let param = GenerateParam::builder()
        .captcha_type(captcha_type::POW)
        .id("custom-token")
        .build();
    let response = app.generate_captcha_with_param(param);
    assert!(response.is_success(), "{}", response.msg);
    assert_eq!(response.data.unwrap().id, "custom-token");
}

#[test]
fn id_generation_can_be_injected_for_reproducible_runs() {
    let app = CaptchaApplication::builder()
        .id_generator(Arc::new(FixedIdGenerator))
        .build();
    let response = app.generate_captcha_type(captcha_type::POW);
    assert_eq!(response.data.unwrap().id, "POW_fixed");
}

#[test]
fn empty_type_uses_slider_and_type_parser_requires_separator() {
    assert_eq!(CaptchaApplication::captcha_type_by_id("SLIDER"), None);
    assert_eq!(
        CaptchaApplication::captcha_type_by_id("SLIDER_token"),
        Some("SLIDER")
    );
    let app = application();
    let response = app.generate_captcha_type("");
    assert!(response.is_success(), "{}", response.msg);
    assert_eq!(response.data.unwrap().captcha_type, captcha_type::SLIDER);
}

#[test]
fn protocol_defaults_and_invalid_types_match_backend_contract() {
    let encoded = serde_json::to_value(GenerateParam::default()).unwrap();
    assert_eq!(encoded["type"], json!(captcha_type::SLIDER));
    assert_eq!(encoded["backgroundFormatName"], json!("jpeg"));
    assert_eq!(encoded["templateFormatName"], json!("png"));

    let app = application();
    let response = app.generate_captcha_type("unknown");
    assert_eq!(response.code, 403);
}

#[test]
fn resource_sampling_is_unique_and_reports_shortage() {
    let store = LocalMemoryResourceStore::default();
    store
        .add_resource("SLIDER", Resource::new("file", "one"))
        .unwrap();
    store
        .add_resource("SLIDER", Resource::new("file", "two"))
        .unwrap();
    let resources = store.random_resources("SLIDER", None, 2).unwrap();
    assert_eq!(resources.len(), 2);
    assert_ne!(resources[0].id, resources[1].id);
    assert!(store.random_resources("SLIDER", None, 3).is_err());
}

#[test]
fn generation_interceptors_run_in_reference_order() {
    let order = Arc::new(Mutex::new(Vec::new()));
    let app = CaptchaApplication::builder()
        .interceptor(Arc::new(OrderInterceptor {
            order: order.clone(),
        }))
        .build();
    assert!(app.generate_captcha_type(captcha_type::POW).is_success());
    assert_eq!(
        *order.lock().unwrap(),
        vec![
            "before_generate",
            "before_generate_image",
            "before_wrap",
            "after_generate_image",
            "before_valid_data",
            "after_valid_data",
            "after_generate",
        ]
    );
}

#[test]
fn nested_interceptor_groups_support_context_and_termination() {
    let calls = Arc::new(AtomicUsize::new(0));
    let saw_parent = Arc::new(AtomicUsize::new(0));
    let mut inner = CaptchaInterceptorGroup::new("inner");
    inner.add(TerminatingInterceptor {
        calls: calls.clone(),
        saw_parent: saw_parent.clone(),
    });
    let mut outer = CaptchaInterceptorGroup::new("outer");
    outer.add(inner);
    let app = CaptchaApplication::builder()
        .interceptor(Arc::new(outer))
        .build();
    assert!(app.generate_captcha_type(captcha_type::POW).is_success());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(saw_parent.load(Ordering::SeqCst), 1);
}

#[test]
fn pow_generation_returns_challenge_parameters() {
    let app = application();
    let response = app.generate_captcha_type(captcha_type::POW);
    assert!(response.is_success(), "{}", response.msg);
    let data = response.data.unwrap().data.unwrap();
    assert_eq!(data["POW"], json!([4, 16, 4]));
}

#[test]
fn pow_rejects_malformed_parameters() {
    let app = application();
    let param = GenerateParam::builder()
        .captcha_type(captcha_type::POW)
        .extra("powParam", json!([4, "16", 4]))
        .build();
    let response = app.generate_captcha_with_param(param);
    assert_eq!(response.code, 403);
}

#[test]
fn pow_matching_accepts_solver_nonces() {
    let app = application();
    let response = app.generate_captcha_type(captcha_type::POW);
    let data = response.data.unwrap();
    let key = cache_key("captcha", &data.id).unwrap();
    let validation = app.cache().get(&key).unwrap().unwrap();
    let values = validation.get("POW").unwrap().as_array().unwrap();
    let difficulty = values[0].as_u64().unwrap() as usize;
    let salt_len = values[1].as_u64().unwrap() as usize;
    let count = values[2].as_u64().unwrap() as usize;
    let nonces: Vec<u64> = (0..count)
        .map(|index| {
            (0..2_000_000)
                .find(|nonce| {
                    behavior_verification::validator::pow_verify(
                        &data.id, index, *nonce, salt_len, difficulty,
                    )
                })
                .expect("test solver should find a nonce")
        })
        .collect();
    let track = ImageCaptchaTrack {
        bg_image_width: Some(300.0),
        bg_image_height: Some(180.0),
        template_image_width: Some(0.0),
        template_image_height: Some(0.0),
        start_time: Some(0),
        stop_time: Some(1),
        left: None,
        top: None,
        track_list: vec![TrackPoint {
            x: Some(0.0),
            y: Some(0.0),
            t: Some(0.0),
            track_type: "move".to_owned(),
        }],
        data: Some(json!(
            nonces
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join("-")
        )),
    };
    assert!(app.matching(&data.id, track).is_success());
}

#[test]
fn word_click_validation_accepts_expected_clicks_once() {
    let app = application();
    let response = app.generate_captcha_type(captcha_type::WORD_IMAGE_CLICK);
    let data = response.data.unwrap();
    let key = cache_key("captcha", &data.id).unwrap();
    let validation = app.cache().get(&key).unwrap().unwrap();
    let percentages = validation.string("percentage").unwrap();
    let mut track_list = Vec::new();
    for point in percentages.split(';').filter(|point| !point.is_empty()) {
        let (x, y) = point.split_once(',').unwrap();
        track_list.push(TrackPoint {
            x: Some(x.parse::<f32>().unwrap() * 600.0),
            y: Some(y.parse::<f32>().unwrap() * 360.0),
            t: Some(10.0),
            track_type: "click".to_owned(),
        });
    }
    let track = ImageCaptchaTrack {
        bg_image_width: Some(600.0),
        bg_image_height: Some(360.0),
        template_image_width: None,
        template_image_height: None,
        start_time: Some(0),
        stop_time: Some(1000),
        left: None,
        top: None,
        track_list,
        data: None,
    };
    assert!(app.matching(&data.id, track.clone()).is_success());
    assert_eq!(app.matching(&data.id, track).code, 4000);
}
