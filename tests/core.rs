use captcha::application::CaptchaApplication;
use captcha::cache::{CacheStore, cache_key};
use captcha::protocol::{GenerateParam, ImageCaptchaTrack, TrackPoint, captcha_type};
use captcha::resource::Resource;
use captcha::validator::pow_prng_hex;
use serde_json::json;
use std::time::Duration;

const BACKGROUND: &str =
    "tianai-captcha/tianai-captcha/src/main/resources/META-INF/cut-image/resource/1.jpg";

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
        track_list: vec![
            TrackPoint {
                x: Some(0.0),
                y: Some(0.0),
                t: Some(0.0),
                track_type: "down".to_owned(),
            },
            TrackPoint {
                x: Some(width * percentage),
                y: Some(0.0),
                t: Some(800.0),
                track_type: "up".to_owned(),
            },
        ],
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
    let store = captcha::cache::LocalCacheStore::default();
    store.incr("counter", 2, Duration::from_secs(1)).unwrap();
    store.incr("counter", 3, Duration::from_secs(1)).unwrap();
    assert_eq!(store.get_long("counter").unwrap(), Some(5));
    let mut data = captcha::protocol::ValidationData::default();
    data.insert("value", json!(true));
    store.set("value", data, Duration::from_millis(1)).unwrap();
    std::thread::sleep(Duration::from_millis(3));
    assert!(store.get("value").unwrap().is_none());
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
fn pow_generation_returns_challenge_parameters() {
    let app = application();
    let response = app.generate_captcha_type(captcha_type::POW);
    assert!(response.is_success(), "{}", response.msg);
    let data = response.data.unwrap().data.unwrap();
    assert_eq!(data["POW"], json!([4, 16, 4]));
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
                    captcha::validator::pow_verify(&data.id, index, *nonce, salt_len, difficulty)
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
