use base64::{Engine, engine::general_purpose::STANDARD};
use behavior_verification::resource::{ClassPathResourceProvider, ResourceProvider};
use behavior_verification::validator::validate_basic_track;
use behavior_verification::{
    CaptchaApplication, CaptchaApplicationBuilder, EmptyCaptchaInterceptor, GenerateParam,
    ImageCaptchaTrack, Resource, ResourceProviders, SimpleImageCaptchaValidator, Track,
};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use std::{io::Cursor, path::PathBuf, sync::Arc};

fn builder() -> CaptchaApplicationBuilder {
    let builder = CaptchaApplication::builder();
    builder.add_default_templates().unwrap();
    for kind in ["SLIDER", "ROTATE", "CONCAT"] {
        builder
            .add_resource(
                kind,
                Resource::new("embedded", "assets/cut-image/resource/1.jpg"),
            )
            .unwrap();
    }
    builder
}

fn track(end: f32) -> ImageCaptchaTrack {
    ImageCaptchaTrack {
        bg_image_width: Some(600.0),
        bg_image_height: Some(360.0),
        template_image_width: None,
        template_image_height: None,
        start_time: Some(0),
        stop_time: Some(1000),
        left: None,
        top: None,
        data: None,
        track_list: (0..40)
            .map(|i| {
                let fraction = i as f32 / 39.0;
                Track {
                    x: Some(end * (2.0 * fraction - fraction * fraction)),
                    y: Some(0.0),
                    t: Some(1000.0 * fraction),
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
    }
}

fn challenge(app: &CaptchaApplication, kind: &str) -> (String, ImageCaptchaTrack) {
    let image = app.generate_captcha_type(kind).data.unwrap();
    let data = app
        .cache()
        .get(&format!("captcha:{}", image.id))
        .unwrap()
        .unwrap();
    let expected = data.number("percentage").unwrap();
    (image.id, track(expected * 600.0))
}

#[test]
fn all_sliding_types_accept_uniform_sampling_and_consume_once() {
    let app = builder().build();
    for kind in ["SLIDER", "ROTATE", "CONCAT"] {
        let (id, track) = challenge(&app, kind);
        let result = app.matching(&id, track.clone());
        assert!(result.is_success(), "{kind}: {}", result.msg);
        assert_eq!(app.matching(&id, track).code, 4000);
    }
}

#[test]
fn security_tolerance_is_not_a_deserializable_generation_override() {
    let app = builder().build();
    for kind in ["SLIDER", "ROTATE", "CONCAT"] {
        for value in [-1.0, 0.02, 1.0, 10.0] {
            let param: GenerateParam =
                serde_json::from_value(serde_json::json!({"type":kind,"tolerant":value})).unwrap();
            let result = app.generate_captcha_with_param(param);
            assert_eq!(result.code, 403);
            assert!(result.data.is_none());
        }
    }
    for value in [-1.0, 1.0, f32::INFINITY, f32::NAN] {
        assert!(!SimpleImageCaptchaValidator::check_percentage(
            Some(0.0),
            Some(0.5),
            value
        ));
    }
}

#[test]
fn missing_behavior_is_rejected_even_with_custom_empty_hooks() {
    for app in [
        builder().build(),
        builder()
            .interceptor(Arc::new(EmptyCaptchaInterceptor))
            .build(),
    ] {
        let (id, mut track) = challenge(&app, "SLIDER");
        track.track_list = vec![
            track.track_list[0].clone(),
            track.track_list.last().unwrap().clone(),
        ];
        track.start_time = None;
        track.stop_time = None;
        assert!(!app.matching(&id, track).is_success());
        assert!(app.cache().get(&format!("captcha:{id}")).unwrap().is_none());
    }
}

#[test]
#[allow(deprecated)]
fn answer_only_verification_requires_explicit_server_opt_in() {
    let app = builder().build();
    let (id, track) = challenge(&app, "SLIDER");
    let percentage = track.track_list.last().unwrap().x.unwrap() / 600.0;
    assert!(!app.matching_percentage(&id, percentage));
    assert!(app.cache().get(&format!("captcha:{id}")).unwrap().is_none());
    let app = builder().allow_legacy_percentage(true).build();
    let (id, track) = challenge(&app, "SLIDER");
    let percentage = track.track_list.last().unwrap().x.unwrap() / 600.0;
    assert!(app.matching_percentage(&id, percentage));
    assert!(!app.matching_percentage(&id, percentage));
}

#[test]
fn malformed_tracks_fail_without_panics() {
    let baseline = track(200.0);
    assert!(validate_basic_track(&baseline));
    let mut cases = Vec::new();
    let mut value = baseline.clone();
    value.start_time = Some(i64::MIN);
    value.stop_time = Some(i64::MAX);
    cases.push(value);
    let mut value = baseline.clone();
    value.bg_image_width = Some(f32::NAN);
    cases.push(value);
    let mut value = baseline.clone();
    value.bg_image_height = Some(f32::INFINITY);
    cases.push(value);
    let mut value = baseline.clone();
    value.track_list[4].x = Some(f32::NAN);
    cases.push(value);
    let mut value = baseline.clone();
    value.track_list[4].y = Some(f32::INFINITY);
    cases.push(value);
    let mut value = baseline.clone();
    value.track_list[4].t = Some(-1.0);
    cases.push(value);
    let mut value = baseline.clone();
    value.track_list[4].t = Some(0.0);
    cases.push(value);
    let mut value = baseline.clone();
    value.track_list.last_mut().unwrap().t = Some(500.0);
    cases.push(value);
    let mut value = baseline.clone();
    value.track_list[0].track_type = "move".into();
    cases.push(value);
    let mut value = baseline.clone();
    value.track_list[4].track_type = "up".into();
    cases.push(value);
    let mut value = baseline.clone();
    for point in &mut value.track_list {
        point.x = Some(0.0);
    }
    cases.push(value);
    let mut value = baseline.clone();
    value.track_list[10].x = Some(0.0);
    cases.push(value);
    let mut value = baseline;
    value.track_list = vec![value.track_list[0].clone(); 4097];
    cases.push(value);
    for value in cases {
        assert!(!std::panic::catch_unwind(|| validate_basic_track(&value)).unwrap());
    }
}

#[test]
fn default_resources_can_be_built_generated_and_dropped_inside_tokio() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(async {
        let providers = ResourceProviders::new();
        // Enabling the optional http feature still must not register network IO.
        assert!(
            providers
                .read(&Resource::new("URL", "http://127.0.0.1:1/not-requested"))
                .is_err()
        );
        let app = builder().build();
        assert!(app.generate_captcha_type("SLIDER").is_success());
        app.close().unwrap();
    });
}

#[test]
fn horizontal_split_uses_the_public_top_height_and_round_trips() {
    let original = DynamicImage::ImageRgba8(RgbaImage::from_fn(6, 10, |x, y| {
        Rgba([x as u8, y as u8, 0, 255])
    }));
    let (top, bottom) = behavior_verification::image::split_horizontal(&original, 3).unwrap();
    assert_eq!((top.height(), bottom.height()), (3, 7));
    assert_eq!(
        bottom.to_rgba8().get_pixel(0, 0),
        original.to_rgba8().get_pixel(0, 3)
    );
    assert_eq!(
        behavior_verification::image::concat_vertical(&top, &bottom).to_rgba8(),
        original.to_rgba8()
    );
}

#[test]
fn concat_public_split_and_answer_restore_the_entire_image() {
    let app = builder().build();
    let param = GenerateParam::builder()
        .captcha_type("CONCAT")
        .background_format_name("png")
        .build();
    let image = app.generate_captcha_with_param(param).data.unwrap();
    let validation = app
        .cache()
        .get(&format!("captcha:{}", image.id))
        .unwrap()
        .unwrap();
    let data = STANDARD
        .decode(image.background_image.unwrap().split_once(',').unwrap().1)
        .unwrap();
    let scrambled = image::load_from_memory(&data).unwrap();
    let original =
        behavior_verification::image::decode(include_bytes!("../assets/cut-image/resource/1.jpg"))
            .unwrap();
    let (width, height) = (scrambled.width(), scrambled.height());
    let y = image.data.unwrap()["randomY"].as_u64().unwrap() as u32;
    let x = (validation.number("percentage").unwrap() * width as f32).round() as u32;
    // Use the public browser contract directly, independent of split_horizontal.
    let top = scrambled.crop_imm(0, 0, width, y);
    let left = top.crop_imm(0, 0, width - x, y);
    let right = top.crop_imm(width - x, 0, x, y);
    let top = behavior_verification::image::concat_horizontal(&right, &left);
    let bottom = scrambled.crop_imm(0, y, width, height - y);
    assert_eq!(
        behavior_verification::image::concat_vertical(&top, &bottom).to_rgba8(),
        original.to_rgba8()
    );
}

#[test]
fn decoder_rejects_oversized_dimensions_before_pixel_allocation() {
    let image = DynamicImage::ImageRgba8(RgbaImage::new(4097, 1));
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png).unwrap();
    assert!(behavior_verification::image::decode(bytes.get_ref()).is_err());
}

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("captcha-resource-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn classpath_cannot_escape_the_configured_root() {
    let temp = TempDir::new();
    let root = temp.0.join("root");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("inside"), b"allowed").unwrap();
    std::fs::write(temp.0.join("outside"), b"outside").unwrap();
    let provider = ClassPathResourceProvider::new(&root);
    assert_eq!(
        provider
            .read(&Resource::new("classpath", "inside"))
            .unwrap(),
        b"allowed"
    );
    assert!(
        provider
            .read(&Resource::new("classpath", "../outside"))
            .is_err()
    );
    assert!(
        provider
            .read(&Resource::new(
                "classpath",
                temp.0.join("outside").to_str().unwrap()
            ))
            .is_err()
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(temp.0.join("outside"), root.join("symlink")).unwrap();
        assert!(
            provider
                .read(&Resource::new("classpath", "symlink"))
                .is_err()
        );
    }
}

#[test]
fn degenerate_click_and_pow_policies_are_rejected() {
    let app = builder().build();
    for parameters in [
        serde_json::json!([0, 16, 4]),
        serde_json::json!([4, 0, 4]),
        serde_json::json!([4, 16, 0]),
        serde_json::json!([4, 16, 17]),
        serde_json::json!([u64::MAX, 16, 4]),
    ] {
        let param = GenerateParam::builder()
            .captcha_type("POW")
            .extra("powParam", parameters)
            .build();
        assert_eq!(app.generate_captcha_with_param(param).code, 403);
    }
    assert!(!behavior_verification::validator::pow_verify(
        "token",
        usize::MAX,
        0,
        16,
        4
    ));
    assert!(!behavior_verification::validator::pow_verify(
        "token", 0, 0, 16, 0
    ));
    let builder = builder();
    builder
        .add_resource(
            "WORD_IMAGE_CLICK",
            Resource::new("embedded", "assets/cut-image/resource/1.jpg"),
        )
        .unwrap();
    let app = builder.build();
    for value in [
        serde_json::json!(0),
        serde_json::json!(u64::MAX),
        serde_json::json!("4"),
    ] {
        let param = GenerateParam::builder()
            .captcha_type("WORD_IMAGE_CLICK")
            .extra("checkClickCount", value)
            .build();
        assert_eq!(app.generate_captcha_with_param(param).code, 403);
    }
}

#[test]
fn rotation_with_a_small_background_returns_an_error_without_panicking() {
    let image = DynamicImage::ImageRgba8(RgbaImage::new(8, 8));
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png).unwrap();
    let mut providers = ResourceProviders::new();
    providers.register(Arc::new(
        behavior_verification::EmbeddedResourceProvider::default()
            .with_resource("tiny", bytes.into_inner()),
    ));
    let builder = CaptchaApplication::builder().resource_providers(providers);
    builder.add_default_templates().unwrap();
    builder
        .add_resource("ROTATE", Resource::new("embedded", "tiny"))
        .unwrap();
    assert!(!builder.build().generate_captcha_type("ROTATE").is_success());
}

#[cfg(feature = "http")]
#[test]
fn explicit_http_provider_rejects_an_oversized_body_without_reading_it() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .unwrap();
        let mut request = [0u8; 4096];
        let _ = stream.read(&mut request).unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 16777217\r\nConnection: close\r\n\r\n")
            .unwrap();
    });
    let provider = behavior_verification::resource::UrlResourceProvider::new(
        reqwest::blocking::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(2))
            .build()
            .unwrap(),
    );
    let result = provider.read(&Resource::new("URL", format!("http://{address}/test")));
    assert!(result.unwrap_err().to_string().contains("16 MiB"));
    server.join().unwrap();
}

#[test]
fn public_generation_cannot_choose_a_reusable_pow_id() {
    let app = builder().build();
    let request = GenerateParam::builder()
        .captcha_type("POW")
        .id("reused-id")
        .build();
    assert_eq!(app.generate_captcha_with_param(request).code, 403);
    let request = GenerateParam::builder()
        .captcha_type("POW")
        .extra("_id", serde_json::json!("reused-id"))
        .build();
    assert_eq!(app.generate_captcha_with_param(request).code, 403);
    assert!(app.cache().get("captcha:reused-id").unwrap().is_none());
}
