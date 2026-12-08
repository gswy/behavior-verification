# AGENTS.md

本文档指导后续开发者和代码代理把 `tianai-captcha` Java 后端参考实现迁移为 Rust。仓库根目录的 Rust crate 是目标实现，参考源码来自官方 1.5.6 版本。

## 0.2.0 当前安全语义

用户要求修复安全与稳定性问题，以下行为有意覆盖早期 Java 兼容规则：默认滑动校验要求完整轨迹，移除基于尾段事件采样间隔的误拒规则；拒绝生成参数覆盖容差，旧百分比 API 默认关闭且需显式开启。本地缓存有总容量上限，每次操作清理全部过期项，TTL 为 0 无效，无后台线程。HTTP feature 和 URL provider 均显式启用；classpath 限制根目录，资源和图片解码有大小限制。CONCAT 的 randomY 就是上半图的实际高度。详情以 README、实体代码及 hardening 回归为准。

## 参考基线

- 参考项目为 `tianai-captcha` 1.5.6。
- 官方仓库为 <https://gitee.com/dromara/tianai-captcha>。
- Java 核心源码和 Spring Boot 适配来自官方仓库。
- 默认模板和背景图已迁移到 `assets/cut-image`。
- 根目录 `LICENSE` 保留参考实现的 Apache License 2.0 文本和归属信息。

迁移以后端 Java 源码、测试代码和协议模型的实际行为为准。

当前 Rust 核心实现位于 `src/`，已经覆盖协议模型、应用编排、五类验证码生成器、图片转换、本地 TTL 缓存、资源存储、classpath、文件和 URL provider、校验器及拦截器。当前工作重点是生成和验证语义，外部服务集成由调用者负责。

## Java 模块地图

| Java 包或模块 | 责任 | Rust 设计方向 |
| --- | --- | --- |
| `application` | 生成、校验、ID、TTL、统一响应和 Builder | `application`，应用服务和配置 |
| `generator` | 生成器 trait、生成交换对象、图片转换和类型分发 | `generator`，trait 加注册表 |
| `generator.impl` | `SLIDER`、`ROTATE`、`CONCAT`、`WORD_IMAGE_CLICK`、`POW` | 每种验证码独立模块 |
| `validator` | 校验数据生成、轨迹校验、百分比校验和 POW 校验 | `validator`，按验证码类别分派 |
| `resource` | 资源存储、随机选择、资源提供者和字体缓存 | `resource`，存储与 IO provider 分层 |
| `cache` | 带过期时间的校验数据、一次性读取和计数器 | `cache`，本地实现和外部存储 trait |
| `interceptor` | 生成和校验生命周期钩子、上下文和拦截器组 | `interceptor`，显式上下文与顺序执行 |
| `common` | 动态参数、响应码、类型分类、工具和异常 | `model`、`error`、`protocol`、`util` |
| Spring Boot Starter | 自动配置、Redis 实现、二次验证 | 外部集成参考，不属于核心库 |
| 前端集成 | 不属于本 crate 的实现范围 | Rust 服务端只保证协议和后端校验语义 |

## 核心调用链

### 生成

Java `DefaultImageCaptchaApplication.generateCaptcha` 的行为顺序如下。

1. 生成参数默认类型为 `SLIDER`，默认背景格式为 `jpeg`，默认模板格式为 `png`，默认不混淆。
2. 运行应用级 `beforeGenerateCaptcha` 拦截器。
3. 如果参数没有 `_id`，生成形如 `{TYPE}_{无连字符 UUID}` 的 ID，并把 ID 临时放入参数。
4. 通过 `MultiImageCaptchaGenerator` 按类型取得生成器。未知类型需要返回明确的参数或生成错误。
5. 生成器选择背景资源和模板，创建图片及内部 `CustomData`。
6. 运行图片级拦截器，再执行 `ImageTransform` 生成背景图和模板图的外部表示。
7. 运行验证数据生成前拦截器。
8. `SimpleImageCaptchaValidator` 根据验证码类型生成内部校验数据。
9. 按类型 TTL 将校验数据写入缓存，缓存键默认是 `captcha:{id}`。
10. 只把 `ImageCaptchaInfo` 的公开字段映射为 `ImageCaptchaVO`。内部验证数据和 `_id` 不应出现在公开响应中。
11. 运行验证数据生成后和生成完成后的拦截器。

Rust 实现应把这些阶段拆成可测试的函数或 trait 调用，保证任一阶段失败时不会返回半成品验证码。应用服务可以持有 `Arc` 共享的生成器、资源管理器、校验器和缓存。

### 校验

Java `DefaultImageCaptchaApplication.matching` 的行为顺序如下。

1. 使用验证码 ID 从缓存取出并删除校验数据。读取和删除是一个语义整体，用于防止重放。
2. 缓存不存在、已过期或已被消费时返回 `4000`。
3. 把验证码 ID 放入内部校验数据，使 `POW` 可以使用完整 token。
4. 运行 `beforeValid` 拦截器。
5. 运行校验器，得到基础校验响应。
6. 运行 `afterValid` 拦截器，并返回拦截器最终响应。

校验失败后也应保持一次性消费语义。分布式实现必须使用 Redis Lua、事务或等价的原子 get-and-delete 操作。

## 验证码类型的行为不变量

### `SLIDER`

- 模板资源至少包含 `fixed.png` 和 `active.png`，可以提供 `mask.png`。
- 背景图和模板图从资源管理器随机选择，可按 `tag` 二次筛选。
- `random_x` 的 Java 取值范围为 `fixed_width + 5` 到 `background_width - fixed_width - 10`，上界为开区间。`random_y` 的范围为 `0` 到 `background_height - fixed_height`，上界为开区间。
- 用模板不透明像素从背景图抠出滑块。Java 只复制 alpha 大于 100 的像素。
- 背景图覆盖固定凹槽，滑块图放在透明模板图的 `random_y` 位置。
- 启用 `obfuscate` 时，在缺口另一侧额外绘制随机缩放、半透明的固定图。该能力先保持与 Java 一致，再考虑更强的随机化。
- 内部正确值为 `random_x / background_width`。
- 前端轨迹校验值为 `(last_track.x - first_track.x) / bg_image_width`。
- 默认容错为 `0.02`，校验区间包含两端点。

### `ROTATE`

- 固定图和活动图先在背景中心位置抠图。
- `obfuscate` 会随机旋转固定图和活动图后再覆盖。
- `random_x` 在模板宽度加 10 到背景宽度减 10 的区间内生成。
- 角度计算保持 `degree = 360 - random_x / (background_width / 360)`。
- 模板图在透明画布中心旋转后输出。
- 默认容错为 `0.03`。
- 该类型沿用滑动类百分比校验，因此轨迹终点位移仍需按背景宽度归一化。

### `CONCAT`

- 该类型只需要背景图，不需要模板图。
- 先以 `random_y` 水平切分背景，再以 `random_x` 垂直切分上半部分。
- 上半部分左右交换后放回下半部分上方，形成前端需要还原的图片。
- `random_y` 位于 `height / 4` 到 `height - height / 4` 的开区间。
- `random_x` 位于 `width / 8` 到 `width - width / 5` 的开区间。
- `data.randomY` 必须放入公开数据。内部正确横向位置为 `random_x`。
- 默认容错为 `0.05`。

### `WORD_IMAGE_CLICK`

- Java 默认生成 4 个需要点击的文字和 2 个干扰文字，可通过 `checkClickCount` 和 `interferenceCount` 覆盖。
- 文字来源于随机字符，字体从 `font` 资源按 tag 选择并缓存。
- 背景被划分成网格 block，每个文字图占用一个随机 block。
- 生成阶段随机打乱全部定义，再取前 `checkClickCount` 个作为真正的答案。
- 提示图把答案文字拼接在一起，并绘制干扰点和干扰线。
- 校验数据保存每个答案中心点的 `x / bg_width,y / bg_height`，以分号分隔。
- 第一个答案会根据文字图宽度重新计算坐标容错。默认按答案顺序校验，也允许通过 `click_image_check_order` 关闭顺序要求。
- 前端只提交 `type = CLICK` 的轨迹，点击数量必须与答案数量相等。
- Rust 版本要把字体读取、文字栅格化和 PNG 输出的失败转换成可识别的错误，不要使用 `unwrap` 逃逸。

### `POW`

- 默认参数为 `[4, 16, 4]`，依次表示 `difficulty`、`salt_len` 和 `count`。
- `id` 是 token。第 `index` 个挑战使用 `token + (index + 1)` 生成盐值，使用 `token + (index + 1) + "d"` 生成目标值。
- `prngHex` 是 `SHA-256(seed)` 的小写十六进制字符串，再截取前 `length` 个字符。
- 盐值使用十六进制字符的 UTF-8 字节，随后拼接十进制 nonce 的 ASCII 字节，再计算 SHA-256。
- 目标按高位 bit 前缀匹配。完整字节逐个比较，剩余 bit 使用 `0xFF << (8 - remaining_bits)` 掩码。
- 前端提交的 nonce 数量必须等于 `count`，格式为 `nonce0-nonce1-...`。服务端应拒绝缺失、额外、非法或无法解析的 nonce。
- Rust 端需要用固定测试向量验证 `prng_hex`、目标解析、bit 匹配和完整 `verify` 流程，确保与 Java 结果一致。

## 校验器规则

`SimpleImageCaptchaValidator` 先保存类型和容错，再按类型生成校验数据。

- 滑动类保存 `percentage`。
- 点选类保存答案点坐标串、点选数量和顺序配置。
- 拼图扩展类型保存字符串形式的正确位置，并在校验时做完全相等比较。
- `POW` 保存 `POW` 参数列表。
- 缺少背景宽度、轨迹为空或轨迹字段缺失时返回参数错误或抛出明确的输入错误，具体适配层可把错误统一序列化。
- 未知验证码类型返回基础校验失败，并记录可诊断信息。

基础行为轨迹校验可作为独立拦截器或可选 validator。Java 规则包括最短滑动时间 300 毫秒、轨迹点数量至少 10、数量上限为背景宽度的 5 倍、起点接近原点、相邻点跳跃不超过 50、超出背景宽度的点不能过多，以及后段平均时间间隔需要大于前段平均时间间隔。Java 源码还包含同 y 检查，但当前比较条件在常规轨迹上无法命中。Rust 迁移若追求兼容，应先用回归测试固定实际行为，再单独决定是否修正。该规则只适用于滑动类验证码。

## 资源和图片处理

### 资源模型

- `Resource` 包含 `id`、`type`、`data`、`tag`、`tip` 和扩展字段。
- `ResourceMap` 是带 `id` 和 `tag` 的资源字典。滑块和旋转模板按 `active.png`、`fixed.png` 查找，可以选读 `mask.png`。
- 空 tag 在本地资源存储中归一化为 `default`。
- 本地资源存储按验证码类型和 tag 分组，随机抽样时不重复抽取，数量超过可用资源数应返回错误。

### 资源提供者

参考实现内置三个 provider。

- `classpath` 从程序资源目录读取。
- `embedded` 从编译期嵌入的资源读取，内置模板、字体和示例背景使用该 provider。
- `file` 从文件系统读取。
- `URL` 从 URL 打开输入流。

Rust 版本应把资源定位和资源解码分开。资源提供者负责字节流，图片模块负责解码为图像，字体模块负责解析为字体对象。网络 URL provider 应使用可注入的客户端和超时配置。应用 Builder 应支持注入自定义 `ResourceProviders`。

### 图片转换

默认转换器将图片编码为 Base64 数据 URL。背景图默认 `jpeg`，模板图默认 `png`，也支持 `webp` 等编码器实际支持的格式。自定义转换器应接收生成参数、背景图、模板图、资源信息和 `CustomData`，以支持文件 URL、对象存储 URL 或其他外部表示。

Rust 图像后端应集中封装以下操作。

- alpha 蒙版抠图
- 透明画布和 alpha 合成
- 图像旋转和居中覆盖
- 水平与垂直切分、拼接
- 文字栅格化和干扰线、干扰点绘制
- JPEG、PNG、WebP 编码和 Base64 数据 URL

## 缓存和并发

- 默认验证码 TTL 为 20 秒，按类型配置可以覆盖，例如 `WORD_IMAGE_CLICK` 和 `POW` 常用更长 TTL。
- 缓存键默认是 `captcha:{id}`，前缀属于配置，不要在业务代码中硬编码。
- `get_and_remove` 是校验流程的必要操作，不能拆成普通 get 加普通 delete。
- 本地缓存需要处理并发读取、过期清理和关闭后台任务。
- 预生成缓存按 `GenerateParam` 建立键，支持忽略字段。Java 版本使用队列、定时补充和闲置过期清理。
- 分布式缓存应实现同样的 trait，并明确序列化格式、TTL 单位和原子消费语义。
- 应用关闭时释放缓存后台线程和外部资源客户端。

## 拦截器生命周期

`CaptchaInterceptor` 有以下钩子，顺序属于兼容协议的一部分。

### 生成阶段

1. `beforeGenerateCaptcha`
2. `beforeGenerateCaptchaImage`
3. `beforeWrapImageCaptchaInfo`
4. `afterGenerateCaptchaImage`
5. `beforeGenerateImageCaptchaValidData`
6. `afterGenerateImageCaptchaValidData`
7. `afterGenerateCaptcha`

### 校验阶段

1. `beforeValid`
2. 基础 validator
3. `afterValid`

`CaptchaInterceptorGroup` 按注册顺序执行拦截器，并允许嵌套组。上下文需要支持当前索引、总数、父上下文、前一个返回值和共享数据。拦截器可以提前返回响应，也可以终止当前组的后续执行。Rust 版本可用枚举表示“继续、返回响应、终止组”，避免用 `Option` 隐藏控制流。

## Rust 编码约定

- 模块和函数使用 `snake_case`，类型和 trait 使用 `UpperCamelCase`，常量使用 `SCREAMING_SNAKE_CASE`。
- 公共结构体优先使用私有字段和构造函数，使用 builder 或显式配置结构体表达默认值。
- 用专用错误枚举承载参数错误、资源错误、图片错误、缓存错误、未支持类型和内部错误。边界层再把错误映射到 `code` 和 `msg`。
- 对外 JSON 结构使用 `serde`。Java 的驼峰字段必须通过 `serde(rename)` 固定下来，Rust 内部字段可以采用 snake case。
- 用 `Option<T>` 表达 Java 中允许为空的字段，用 `Result` 表达操作失败。验证码生成和校验路径禁止通过 `unwrap`、`expect` 忽略输入或 IO 错误。
- 不要把 Java `AnyMap` 直接照搬成无约束的字符串字典。优先使用强类型字段，确实需要扩展时使用 `serde_json::Value` 或专用扩展结构。
- 不要把 Java 的静态全局类型集合和可变单例直接照搬。类型注册表、资源管理器和缓存应由应用实例持有并显式共享。
- 随机选择、UUID、时间和外部资源读取都应可注入，便于复现测试和故障诊断。
- 代码注释说明算法不变量、协议兼容点和资源格式，不重复描述显而易见的语句。

## 推荐模块布局

后续实现可以按以下边界组织，模块名称可以随代码规模调整，但职责应保持分离。

```text
src/
├── lib.rs
├── application.rs
├── protocol.rs
├── error.rs
├── cache/
│   ├── mod.rs
│   └── local.rs
├── generator/
│   ├── mod.rs
│   ├── slider.rs
│   ├── rotate.rs
│   ├── concat.rs
│   ├── word_click.rs
│   └── pow.rs
├── validator/
│   ├── mod.rs
│   ├── simple.rs
│   ├── track.rs
│   └── pow.rs
├── resource/
│   ├── mod.rs
│   ├── store.rs
│   └── provider.rs
├── image/
│   ├── mod.rs
│   └── transform.rs
└── interceptor.rs
```

调用者可以把核心库接入自己的服务层，核心生成和校验逻辑保持与服务框架解耦。

## 测试要求

每次迁移一个模块，都要优先补充能锁定 Java 行为的测试。

- `GenerateParam` 默认值、类型和 tag 序列化
- ID 前缀和 UUID 格式
- 响应码、响应字段和可选字段
- 本地资源按类型和 tag 查找、随机抽样和空资源错误
- 图片尺寸、alpha 抠图、切分拼接和编码格式
- 滑块、旋转、拼接和点选的正确值、边界值、容错值和错误值
- 校验数据的 TTL、过期、一次性消费和并发竞争
- 拦截器顺序、提前返回、嵌套组和上下文传递
- POW 固定向量及 Java、Rust 双方结果一致性
- JSON 请求和响应与 `tianai-captcha-web-sdk` 字段一致

测试不应依赖网络 URL、当前时间或系统随机结果。网络 provider、时间源和随机源应使用测试替身。涉及图片的测试应使用仓库内稳定资源，或比较确定的尺寸、像素和编码结果。

## 开发检查

在提交前运行以下命令。

```bash
cargo fmt --check
cargo test
cargo clippy --all-targets --all-features -- -D warnings
```

如果引入图像、字体、Web 或 Redis 依赖，应同步更新 `Cargo.toml`、锁文件和 README 的状态说明。完成一个验证码类型后，再把对应状态从“待实现”改为“已实现”，并附上实际可运行的示例或测试入口。
