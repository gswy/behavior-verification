# captcha

`captcha` 是基于 [tianai-captcha](https://gitee.com/dromara/tianai-captcha) 1.5.6 的 Rust 行为验证码库。当前核心库支持验证码生成、图片处理、资源读取、TTL 缓存、一次性校验、轨迹校验和 POW 校验。

本包负责验证码核心算法和验证状态管理。调用者只需要把客户端采集到的轨迹或 POW nonce 转换为 `ImageCaptchaTrack`，再调用验证 API。

Rust 公共入口位于 [`src/lib.rs`](./src/lib.rs)。算法依据 tianai-captcha 1.5.6 的后端实现迁移。

## 已实现能力

| 能力 | 说明 |
| --- | --- |
| `SLIDER` | 滑块拼图、缺口抠图、滑动百分比校验 |
| `ROTATE` | 旋转图片、角度映射、滑动百分比校验 |
| `CONCAT` | 图片切分、重排和还原位置校验 |
| `WORD_IMAGE_CLICK` | 字体文字图、提示图、点选顺序和坐标容错 |
| `POW` | SHA-256、盐值、难度、nonce 校验 |
| 本地资源 | `classpath`、`file` 和 `URL` provider |
| 本地缓存 | TTL、计数器和一次性 `get_and_remove` |
| 扩展点 | 自定义生成器、图片转换、校验器、缓存、资源存储和拦截器 |

调用者可以在自己的服务中包装这些核心 API。当前实现重点是验证码生成、校验和一次性验证数据消费。

## 安装

当前项目尚未发布到 crates.io，可以通过路径依赖使用。

```toml
[dependencies]
captcha = { path = "../captcha" }
serde_json = "1"
```

项目本身使用 Rust 2024 edition。开发检查命令如下。

```bash
cargo fmt --check
cargo test
cargo clippy --all-targets --all-features -- -D warnings
```

## 最小示例

验证码生成需要背景资源。下面的示例使用仓库内置图片和模板资源。

```rust
use captcha::{CaptchaApplication, Resource};
use captcha::protocol::captcha_type;

fn main() -> captcha::Result<()> {
    let builder = CaptchaApplication::builder()
        .default_expire_ms(20_000)
        .expire_ms(captcha_type::WORD_IMAGE_CLICK, 60_000)
        .expire_ms(captcha_type::POW, 60_000);

    // 添加内置滑块、旋转模板和点选字体。
    builder.add_default_templates()?;

    // 背景资源可以按验证码类型分别配置。
    let background = "assets/cut-image/resource/1.jpg";
    builder.add_resource(captcha_type::SLIDER, Resource::new("embedded", background))?;
    builder.add_resource(captcha_type::ROTATE, Resource::new("embedded", background))?;
    builder.add_resource(captcha_type::CONCAT, Resource::new("embedded", background))?;
    builder.add_resource(
        captcha_type::WORD_IMAGE_CLICK,
        Resource::new("embedded", background),
    )?;

    let application = builder.build();
    let response = application.generate_captcha_type(captcha_type::SLIDER);

    assert!(response.is_success());
    let captcha = response
        .data
        .ok_or_else(|| captcha::CaptchaError::InvalidParameter("missing response data".to_owned()))?;
    println!("captcha id = {}", captcha.id);
    println!("captcha type = {}", captcha.captcha_type);
    println!("background = {:?}", captcha.background_image);

    Ok(())
}
```

`generate_captcha_type` 返回 `ApiResponse<CaptchaResponse>`。成功时 `code` 为 `200`，图片默认是 Base64 Data URL。

```rust
let response = application.generate_captcha();
let response = application.generate_captcha_type("ROTATE");
```

## 资源配置

### 内置模板

```rust
builder.add_default_templates()?;
```

这会添加以下资源。

- `SLIDER` 的 `slider_1` 和 `slider_2` 模板
- `ROTATE` 的 `rotate_1` 模板
- `font` 类型的 `SIMSUN.TTC`

内置模板只包含模板文件和字体。背景图仍然需要按验证码类型添加。

标准滑块和旋转模板使用以下文件名。

- `active.png`，活动滑块图
- `fixed.png`，背景固定凹槽
- `mask.png`，可选的抠图蒙版

### 文件、classpath 和 URL

```rust
use captcha::Resource;

let local = Resource::new("file", "/srv/captcha/background.jpg");
let embedded = Resource::new("embedded", "assets/cut-image/resource/1.jpg");
let classpath = Resource::new("classpath", "assets/background.jpg");
let remote = Resource::new("URL", "https://example.com/background.jpg");
```

部署二进制时可以继续使用内置 `embedded` provider，也可以注入自己的 provider 集合。

```rust
use std::sync::Arc;
use captcha::{EmbeddedResourceProvider, ResourceProviders};

let mut providers = ResourceProviders::new();
providers.register(Arc::new(
    EmbeddedResourceProvider::new().with_resource("custom/background.jpg", image_bytes),
));
let builder = CaptchaApplication::builder().resource_providers(providers);
```

资源标签用于二次筛选。

```rust
let resource = Resource::new("file", "/srv/captcha/blue.jpg").with_tag("blue");
builder.add_resource("SLIDER", resource)?;
```

生成时可以指定标签。

```rust
use captcha::GenerateParam;

let param = GenerateParam::builder()
    .captcha_type("SLIDER")
    .background_image_tag("blue")
    .build();
let response = application.generate_captcha_with_param(param);
```

### 自定义模板

```rust
use captcha::{Resource, ResourceMap};

let template = ResourceMap::new(Some("default".to_owned()))
    .with("active.png", Resource::new("file", "/srv/captcha/active.png"))
    .with("fixed.png", Resource::new("file", "/srv/captcha/fixed.png"));

builder.add_template("SLIDER", template)?;
```

## 生成验证码

### 滑块验证码

```rust
let response = application.generate_captcha_type("SLIDER");
```

生成响应中的重要字段如下。

- `id`，验证码 ID，格式类似 `SLIDER_6e...`
- `backgroundImage`，带缺口的背景图
- `templateImage`，透明滑块图
- `backgroundImageWidth` 和 `backgroundImageHeight`
- `templateImageWidth` 和 `templateImageHeight`

滑块验证值由服务端保存，调用 `matching` 时从客户端轨迹计算。

### 旋转验证码

```rust
let response = application.generate_captcha_type("ROTATE");
```

旋转验证码使用滑动轨迹表示用户调整的角度。服务端仍然按背景图宽度计算归一化位置。

### 滑动还原验证码

```rust
let response = application.generate_captcha_type("CONCAT");
```

`CONCAT` 的响应会在 `data.randomY` 中返回前端布局需要的纵向位置。客户端提交的轨迹仍然使用统一的 `ImageCaptchaTrack`。

### 文字点选验证码

```rust
let response = application.generate_captcha_type("WORD_IMAGE_CLICK");
```

生成点选验证码前需要同时配置以下资源。

- `WORD_IMAGE_CLICK` 背景图
- `font` 字体资源

可以通过生成参数调整点选数量和干扰数量。

```rust
use serde_json::json;
use captcha::GenerateParam;

let param = GenerateParam::builder()
    .captcha_type("WORD_IMAGE_CLICK")
    .extra("checkClickCount", json!(4))
    .extra("interferenceCount", json!(2))
    .build();
let response = application.generate_captcha_with_param(param);
```

### 工作量证明

`POW` 不需要背景图和模板。

```rust
use serde_json::json;
use captcha::GenerateParam;

let param = GenerateParam::builder()
    .captcha_type("POW")
    .extra("powParam", json!([4, 16, 4]))
    .build();

let response = application.generate_captcha_with_param(param);
```

`powParam` 的三个值依次表示 `difficulty`、`salt_len` 和 `count`。默认值为 `[4, 16, 4]`。响应数据如下。

```json
{
  "POW": [4, 16, 4]
}
```

客户端需要为每个 challenge index 求出 nonce，然后以 `nonce0-nonce1-...` 格式提交。

## 校验验证码

客户端完成交互后，构造 `ImageCaptchaTrack` 并把它和生成响应中的 `id` 一起提交。

```rust
use captcha::{ImageCaptchaTrack, Track};

let track = ImageCaptchaTrack {
    bg_image_width: Some(600.0),
    bg_image_height: Some(360.0),
    template_image_width: Some(110.0),
    template_image_height: Some(360.0),
    start_time: Some(1_730_000_000_000),
    stop_time: Some(1_730_000_000_820),
    left: None,
    top: None,
    track_list: vec![
        Track {
            x: Some(0.0),
            y: Some(0.0),
            t: Some(0.0),
            track_type: "down".to_owned(),
        },
        Track {
            x: Some(220.0),
            y: Some(1.0),
            t: Some(780.0),
            track_type: "move".to_owned(),
        },
        Track {
            x: Some(220.0),
            y: Some(0.0),
            t: Some(820.0),
            track_type: "up".to_owned(),
        },
    ],
    data: None,
};

let result = application.matching(&captcha_id, track);
if result.is_success() {
    println!("captcha passed");
}
```

前端应把图片实际显示尺寸写入 `bgImageWidth` 和 `bgImageHeight`。浏览器缩放图片后，轨迹坐标和尺寸需要使用同一坐标系。

轨迹点的 `type` 可以是以下值，服务端按大小写不敏感方式识别。

- `down`
- `move`
- `up`
- `click`

校验数据是一次性消费的。相同 `id` 的第二次校验会返回 `4000`。

### 兼容旧版百分比校验

Java 参考库保留了只提交百分比的旧接口，Rust 版本提供对应方法。

```rust
let passed = application.matching_percentage(&captcha_id, 0.42);
```

该方法也会消费缓存中的验证码数据。新业务应使用完整轨迹校验。

### POW 校验数据

POW 的 `data` 字段需要传递 nonce 字符串。

```rust
let track = ImageCaptchaTrack {
    bg_image_width: Some(300.0),
    bg_image_height: Some(180.0),
    template_image_width: Some(0.0),
    template_image_height: Some(0.0),
    start_time: Some(0),
    stop_time: Some(1),
    left: None,
    top: None,
    track_list: vec![Track {
        x: Some(0.0),
        y: Some(0.0),
        t: Some(0.0),
        track_type: "move".to_owned(),
    }],
    data: Some("12345-67890-...".into()),
};
let result = application.matching(&captcha_id, track);
```

服务端会根据验证码 ID、challenge index、盐长度和难度重新计算 SHA-256 目标。

## 数据结构序列化

所有协议结构体都使用 `serde`，并通过字段重命名保持 Java Web SDK 使用的驼峰字段。

### 生成响应

```json
{
  "code": 200,
  "msg": "OK",
  "data": {
    "id": "SLIDER_7c4e6f...",
    "type": "SLIDER",
    "backgroundImage": "data:image/jpeg;base64,...",
    "templateImage": "data:image/png;base64,...",
    "backgroundImageWidth": 600,
    "backgroundImageHeight": 360,
    "templateImageWidth": 110,
    "templateImageHeight": 360,
    "data": null
  }
}
```

### 校验请求

调用者可以把客户端数据解析为以下 Rust 结构，再传给 `matching`。

```json
{
  "id": "SLIDER_7c4e6f...",
  "data": {
    "bgImageWidth": 600,
    "bgImageHeight": 360,
    "templateImageWidth": 110,
    "templateImageHeight": 360,
    "startTime": 1730000000000,
    "stopTime": 1730000000820,
    "trackList": [
      {"x": 0, "y": 0, "t": 0, "type": "down"},
      {"x": 220, "y": 1, "t": 780, "type": "move"},
      {"x": 220, "y": 0, "t": 820, "type": "up"}
    ],
    "data": null
  }
}
```

## 过期时间和缓存

默认验证码过期时间为 20 秒，可以按类型设置覆盖值。

```rust
let builder = CaptchaApplication::builder()
    .default_expire_ms(20_000)
    .expire_ms("WORD_IMAGE_CLICK", 60_000)
    .expire_ms("POW", 60_000);
```

缓存键默认格式为 `captcha:{id}`。可以替换本地缓存实现。

```rust
use std::sync::Arc;
use captcha::{CaptchaApplication, LocalCacheStore};

let application = CaptchaApplication::builder()
    .cache(Arc::new(LocalCacheStore::default()))
    .build();
```

自定义分布式缓存需要实现 `CacheStore`，并保证 `get_and_remove` 是原子操作。校验失败、校验成功和过期数据都会保持一次性消费语义。应用关闭时调用 `CaptchaApplication::close()` 释放生成器和缓存资源。

图片转换可以通过 `ImageTransform` 替换 Base64 Data URL 输出。转换器可以读取生成参数、解码后的图片、资源信息和自定义数据，返回文件地址或对象存储地址。

## 拦截器

可以通过拦截器组加入参数检查和行为轨迹检查。

```rust
use std::sync::Arc;
use captcha::interceptor::{BasicTrackCaptchaInterceptor, CaptchaInterceptorGroup, ParamCheckInterceptor};

let mut group = CaptchaInterceptorGroup::new("captcha_checks");
group.add(ParamCheckInterceptor);
group.add(BasicTrackCaptchaInterceptor);

let application = CaptchaApplication::builder()
    .interceptor(Arc::new(group))
    .build();
```

拦截器在生成和校验阶段执行。`BasicTrackCaptchaInterceptor` 只对滑动类验证码执行基础轨迹检查。`CaptchaInterceptorGroup` 支持嵌套组、共享上下文和 `InterceptorDecision::Terminate`。

## 响应码

| code | 含义 |
| --- | --- |
| `200` | 操作成功 |
| `403` | 请求参数无效 |
| `500` | 内部错误 |
| `4000` | 验证码已过期、已消费或不存在 |
| `4001` | 基础校验失败 |
| `50001` | 基础行为轨迹检查失败 |

## 测试

当前集成测试覆盖以下流程。

- 滑块、旋转、拼接和点选生成
- 滑块混淆模式
- 缓存 TTL 和一次性消费
- 滑块百分比校验
- POW 参数生成和 nonce 校验

```bash
cargo test
```

迁移规则、Java 类到 Rust 模块的对应关系和算法不变量见 [`AGENTS.md`](./AGENTS.md)。

参考实现为 [tianai-captcha 1.5.6](https://gitee.com/dromara/tianai-captcha)。

## 许可证与致谢

本项目包含基于 tianai-captcha 1.5.6 迁移的代码和资源。分发时需要保留原项目的许可证和归属信息，许可证文本见 [`LICENSE`](./LICENSE)。
