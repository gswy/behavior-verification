use crate::error::{CaptchaError, Result};
use ab_glyph::FontArc;
use rand::seq::IteratorRandom;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(feature = "http")]
use std::time::Duration;

const MAX_RESOURCE_BYTES: u64 = 16 * 1024 * 1024;

fn read_limited(reader: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_RESOURCE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_RESOURCE_BYTES {
        return Err(CaptchaError::Resource("resource exceeds 16 MiB".to_owned()));
    }
    Ok(bytes)
}

pub const DEFAULT_TAG: &str = "default";
pub const ACTIVE_IMAGE: &str = "active.png";
pub const FIXED_IMAGE: &str = "fixed.png";
pub const MASK_IMAGE: &str = "mask.png";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Resource {
    pub id: String,
    #[serde(rename = "type")]
    pub resource_type: Option<String>,
    pub data: String,
    pub tag: Option<String>,
    pub tip: Option<String>,
    pub extra: Option<Value>,
}

impl Resource {
    pub fn new(resource_type: impl Into<String>, data: impl Into<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().simple().to_string(),
            resource_type: Some(resource_type.into()),
            data: data.into(),
            tag: None,
            tip: None,
            extra: None,
        }
    }

    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    pub fn normalized_tag(&self) -> &str {
        self.tag
            .as_deref()
            .filter(|tag| !tag.is_empty())
            .unwrap_or(DEFAULT_TAG)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ResourceMap {
    pub id: String,
    pub tag: Option<String>,
    #[serde(rename = "resourceMap")]
    pub resources: HashMap<String, Resource>,
}

impl ResourceMap {
    pub fn new(tag: Option<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().simple().to_string(),
            tag,
            resources: HashMap::new(),
        }
    }

    pub fn with(mut self, name: impl Into<String>, resource: Resource) -> Self {
        self.resources.insert(name.into(), resource);
        self
    }

    pub fn normalized_tag(&self) -> &str {
        self.tag
            .as_deref()
            .filter(|tag| !tag.is_empty())
            .unwrap_or(DEFAULT_TAG)
    }

    pub fn get(&self, name: &str) -> Option<&Resource> {
        self.resources.get(name)
    }
}

pub trait ResourceStore: Send + Sync {
    fn add_resource(&self, captcha_type: &str, resource: Resource) -> Result<()>;
    fn add_template(&self, captcha_type: &str, template: ResourceMap) -> Result<()>;
    fn list_resources(&self, captcha_type: &str, tag: Option<&str>) -> Vec<Resource>;
    fn list_templates(&self, captcha_type: &str, tag: Option<&str>) -> Vec<ResourceMap>;
    fn random_resource(&self, captcha_type: &str, tag: Option<&str>) -> Result<Resource>;
    fn random_template(&self, captcha_type: &str, tag: Option<&str>) -> Result<ResourceMap>;
    fn random_resources(
        &self,
        captcha_type: &str,
        tag: Option<&str>,
        quantity: usize,
    ) -> Result<Vec<Resource>> {
        let resources = self.list_resources(captcha_type, tag);
        if quantity > resources.len() {
            return Err(CaptchaError::Resource(format!(
                "requested {quantity} resources but only {} are available",
                resources.len()
            )));
        }
        if quantity == 0 {
            return Ok(Vec::new());
        }
        Ok(resources
            .into_iter()
            .choose_multiple(&mut rand::thread_rng(), quantity))
    }
    fn random_templates(
        &self,
        captcha_type: &str,
        tag: Option<&str>,
        quantity: usize,
    ) -> Result<Vec<ResourceMap>> {
        let templates = self.list_templates(captcha_type, tag);
        if quantity > templates.len() {
            return Err(CaptchaError::Resource(format!(
                "requested {quantity} templates but only {} are available",
                templates.len()
            )));
        }
        if quantity == 0 {
            return Ok(Vec::new());
        }
        Ok(templates
            .into_iter()
            .choose_multiple(&mut rand::thread_rng(), quantity))
    }
    fn delete_resource(&self, captcha_type: &str, id: &str) -> Option<Resource>;
    fn delete_template(&self, captcha_type: &str, id: &str) -> Option<ResourceMap>;
    fn clear_resources(&self);
    fn clear_templates(&self);
}

#[derive(Default)]
pub struct LocalMemoryResourceStore {
    resources: parking_lot::RwLock<HashMap<(String, String), Vec<Resource>>>,
    templates: parking_lot::RwLock<HashMap<(String, String), Vec<ResourceMap>>>,
}

impl LocalMemoryResourceStore {
    fn key(captcha_type: &str, tag: Option<&str>) -> (String, String) {
        (
            captcha_type.to_ascii_uppercase(),
            tag.filter(|value| !value.is_empty())
                .unwrap_or(DEFAULT_TAG)
                .to_owned(),
        )
    }
}

impl ResourceStore for LocalMemoryResourceStore {
    fn add_resource(&self, captcha_type: &str, mut resource: Resource) -> Result<()> {
        if resource.tag.as_deref().unwrap_or_default().is_empty() {
            resource.tag = Some(DEFAULT_TAG.to_owned());
        }
        self.resources
            .write()
            .entry(Self::key(captcha_type, resource.tag.as_deref()))
            .or_default()
            .push(resource);
        Ok(())
    }

    fn add_template(&self, captcha_type: &str, mut template: ResourceMap) -> Result<()> {
        if template.tag.as_deref().unwrap_or_default().is_empty() {
            template.tag = Some(DEFAULT_TAG.to_owned());
        }
        self.templates
            .write()
            .entry(Self::key(captcha_type, template.tag.as_deref()))
            .or_default()
            .push(template);
        Ok(())
    }

    fn list_resources(&self, captcha_type: &str, tag: Option<&str>) -> Vec<Resource> {
        let store = self.resources.read();
        if let Some(tag) = tag.filter(|value| !value.is_empty()) {
            return store
                .get(&Self::key(captcha_type, Some(tag)))
                .cloned()
                .unwrap_or_default();
        }
        store
            .iter()
            .filter(|((kind, _), _)| kind == &captcha_type.to_ascii_uppercase())
            .flat_map(|(_, resources)| resources.clone())
            .collect()
    }

    fn list_templates(&self, captcha_type: &str, tag: Option<&str>) -> Vec<ResourceMap> {
        let store = self.templates.read();
        if let Some(tag) = tag.filter(|value| !value.is_empty()) {
            return store
                .get(&Self::key(captcha_type, Some(tag)))
                .cloned()
                .unwrap_or_default();
        }
        store
            .iter()
            .filter(|((kind, _), _)| kind == &captcha_type.to_ascii_uppercase())
            .flat_map(|(_, templates)| templates.clone())
            .collect()
    }

    fn random_resource(&self, captcha_type: &str, tag: Option<&str>) -> Result<Resource> {
        let resources = self.list_resources(captcha_type, tag);
        resources
            .into_iter()
            .choose(&mut rand::thread_rng())
            .ok_or_else(|| {
                CaptchaError::Resource(format!("no resource for type={captcha_type}, tag={tag:?}"))
            })
    }

    fn random_template(&self, captcha_type: &str, tag: Option<&str>) -> Result<ResourceMap> {
        let templates = self.list_templates(captcha_type, tag);
        templates
            .into_iter()
            .choose(&mut rand::thread_rng())
            .ok_or_else(|| {
                CaptchaError::Resource(format!("no template for type={captcha_type}, tag={tag:?}"))
            })
    }

    fn delete_resource(&self, captcha_type: &str, id: &str) -> Option<Resource> {
        let mut store = self.resources.write();
        for ((kind, _), resources) in store.iter_mut() {
            if kind != &captcha_type.to_ascii_uppercase() {
                continue;
            }
            if let Some(index) = resources.iter().position(|resource| resource.id == id) {
                return Some(resources.remove(index));
            }
        }
        None
    }

    fn delete_template(&self, captcha_type: &str, id: &str) -> Option<ResourceMap> {
        let mut store = self.templates.write();
        for ((kind, _), templates) in store.iter_mut() {
            if kind != &captcha_type.to_ascii_uppercase() {
                continue;
            }
            if let Some(index) = templates.iter().position(|template| template.id == id) {
                return Some(templates.remove(index));
            }
        }
        None
    }

    fn clear_resources(&self) {
        self.resources.write().clear();
    }

    fn clear_templates(&self) {
        self.templates.write().clear();
    }
}

pub trait ResourceProvider: Send + Sync {
    fn name(&self) -> &str;
    fn supports(&self, resource: &Resource) -> bool;
    fn read(&self, resource: &Resource) -> Result<Vec<u8>>;
}

pub struct FileResourceProvider;

impl ResourceProvider for FileResourceProvider {
    fn name(&self) -> &str {
        "file"
    }

    fn supports(&self, resource: &Resource) -> bool {
        resource
            .resource_type
            .as_deref()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("file"))
    }

    fn read(&self, resource: &Resource) -> Result<Vec<u8>> {
        read_limited(fs::File::open(&resource.data)?)
    }
}

#[derive(Clone)]
pub struct EmbeddedResourceProvider {
    resources: Arc<HashMap<String, Arc<[u8]>>>,
}

impl EmbeddedResourceProvider {
    pub fn new() -> Self {
        Self {
            resources: Arc::new(HashMap::new()),
        }
    }

    pub fn with_resource(mut self, name: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        let resources = Arc::make_mut(&mut self.resources);
        resources.insert(name.into(), Arc::from(bytes.into()));
        self
    }

    fn built_in() -> Self {
        Self::new()
            .with_resource(
                "assets/cut-image/resource/1.jpg",
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/assets/cut-image/resource/1.jpg"
                ))
                .to_vec(),
            )
            .with_resource(
                "assets/cut-image/template/fonts/BehaviorVerificationSerif-Regular.ttf",
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/assets/cut-image/template/fonts/BehaviorVerificationSerif-Regular.ttf"
                ))
                .to_vec(),
            )
            .with_resource(
                "assets/cut-image/template/slider_1/active.png",
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/assets/cut-image/template/slider_1/active.png"
                ))
                .to_vec(),
            )
            .with_resource(
                "assets/cut-image/template/slider_1/fixed.png",
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/assets/cut-image/template/slider_1/fixed.png"
                ))
                .to_vec(),
            )
            .with_resource(
                "assets/cut-image/template/slider_2/active.png",
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/assets/cut-image/template/slider_2/active.png"
                ))
                .to_vec(),
            )
            .with_resource(
                "assets/cut-image/template/slider_2/fixed.png",
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/assets/cut-image/template/slider_2/fixed.png"
                ))
                .to_vec(),
            )
            .with_resource(
                "assets/cut-image/template/rotate_1/active.png",
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/assets/cut-image/template/rotate_1/active.png"
                ))
                .to_vec(),
            )
            .with_resource(
                "assets/cut-image/template/rotate_1/fixed.png",
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/assets/cut-image/template/rotate_1/fixed.png"
                ))
                .to_vec(),
            )
    }
}

impl Default for EmbeddedResourceProvider {
    fn default() -> Self {
        Self::built_in()
    }
}

impl ResourceProvider for EmbeddedResourceProvider {
    fn name(&self) -> &str {
        "embedded"
    }

    fn supports(&self, resource: &Resource) -> bool {
        resource
            .resource_type
            .as_deref()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("embedded"))
    }

    fn read(&self, resource: &Resource) -> Result<Vec<u8>> {
        self.resources
            .get(&resource.data)
            .map(|bytes| {
                if bytes.len() as u64 > MAX_RESOURCE_BYTES {
                    return Err(CaptchaError::Resource("resource exceeds 16 MiB".to_owned()));
                }
                Ok(bytes.to_vec())
            })
            .ok_or_else(|| {
                CaptchaError::Resource(format!("embedded resource not found: {}", resource.data))
            })?
    }
}

pub struct ClassPathResourceProvider {
    root: PathBuf,
}

#[cfg(feature = "http")]
pub struct UrlResourceProvider {
    client: reqwest::blocking::Client,
}

#[cfg(feature = "http")]
impl UrlResourceProvider {
    pub fn new(client: reqwest::blocking::Client) -> Self {
        Self { client }
    }

    pub fn with_timeout(timeout: Duration) -> Result<Self> {
        let client = reqwest::blocking::Client::builder()
            .timeout(timeout)
            .build()
            .map_err(|error| {
                CaptchaError::Resource(format!("failed to build URL client: {error}"))
            })?;
        Ok(Self { client })
    }
}

#[cfg(feature = "http")]
impl Default for UrlResourceProvider {
    fn default() -> Self {
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new());
        Self { client }
    }
}

#[cfg(feature = "http")]
impl ResourceProvider for UrlResourceProvider {
    fn name(&self) -> &str {
        "URL"
    }

    fn supports(&self, resource: &Resource) -> bool {
        resource
            .resource_type
            .as_deref()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("url"))
    }

    fn read(&self, resource: &Resource) -> Result<Vec<u8>> {
        let response = self
            .client
            .get(&resource.data)
            .send()
            .map_err(|error| {
                CaptchaError::Resource(format!("URL request failed: {}", error.without_url()))
            })?
            .error_for_status()
            .map_err(|error| {
                CaptchaError::Resource(format!("URL request failed: {}", error.without_url()))
            })?;
        if response
            .content_length()
            .is_some_and(|length| length > MAX_RESOURCE_BYTES)
        {
            return Err(CaptchaError::Resource("resource exceeds 16 MiB".to_owned()));
        }
        read_limited(response)
    }
}

impl ClassPathResourceProvider {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn path(&self, resource: &Resource) -> Result<PathBuf> {
        let root = self.root.canonicalize()?;
        let direct = Path::new(&resource.data);
        let path = if direct.is_absolute() {
            direct.to_path_buf()
        } else {
            root.join(direct)
        }
        .canonicalize()?;
        if !path.starts_with(root) {
            return Err(CaptchaError::Resource(
                "classpath resource escapes configured root".to_owned(),
            ));
        }
        Ok(path)
    }
}

impl Default for ClassPathResourceProvider {
    fn default() -> Self {
        Self::new(".")
    }
}

impl ResourceProvider for ClassPathResourceProvider {
    fn name(&self) -> &str {
        "classpath"
    }

    fn supports(&self, resource: &Resource) -> bool {
        resource
            .resource_type
            .as_deref()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("classpath"))
    }

    fn read(&self, resource: &Resource) -> Result<Vec<u8>> {
        read_limited(fs::File::open(self.path(resource)?)?)
    }
}

#[derive(Default)]
pub struct ResourceProviders {
    providers: Vec<Arc<dyn ResourceProvider>>,
}

impl ResourceProviders {
    pub fn new() -> Self {
        Self {
            providers: vec![
                Arc::new(FileResourceProvider),
                Arc::new(EmbeddedResourceProvider::default()),
                Arc::new(ClassPathResourceProvider::default()),
            ],
        }
    }

    pub fn register(&mut self, provider: Arc<dyn ResourceProvider>) {
        self.providers
            .retain(|current| current.name() != provider.name());
        self.providers.push(provider);
    }

    pub fn read(&self, resource: &Resource) -> Result<Vec<u8>> {
        self.providers
            .iter()
            .find(|provider| provider.supports(resource))
            .ok_or_else(|| {
                CaptchaError::Resource(format!("no provider for {:?}", resource.resource_type))
            })?
            .read(resource)
    }
}

#[derive(Clone)]
pub struct ImageCaptchaResourceManager {
    pub store: Arc<dyn ResourceStore>,
    pub providers: Arc<ResourceProviders>,
    font_cache: Arc<parking_lot::RwLock<HashMap<String, Arc<FontArc>>>>,
}

impl ImageCaptchaResourceManager {
    pub fn new(store: Arc<dyn ResourceStore>) -> Self {
        Self {
            store,
            providers: Arc::new(ResourceProviders::new()),
            font_cache: Arc::new(parking_lot::RwLock::new(HashMap::new())),
        }
    }

    pub fn with_providers(store: Arc<dyn ResourceStore>, providers: ResourceProviders) -> Self {
        Self {
            store,
            providers: Arc::new(providers),
            font_cache: Arc::new(parking_lot::RwLock::new(HashMap::new())),
        }
    }

    pub fn random_resource(&self, captcha_type: &str, tag: Option<&str>) -> Result<Resource> {
        self.store.random_resource(captcha_type, tag)
    }

    pub fn random_template(&self, captcha_type: &str, tag: Option<&str>) -> Result<ResourceMap> {
        self.store.random_template(captcha_type, tag)
    }

    pub fn random_resources(
        &self,
        captcha_type: &str,
        tag: Option<&str>,
        quantity: usize,
    ) -> Result<Vec<Resource>> {
        self.store.random_resources(captcha_type, tag, quantity)
    }

    pub fn random_templates(
        &self,
        captcha_type: &str,
        tag: Option<&str>,
        quantity: usize,
    ) -> Result<Vec<ResourceMap>> {
        self.store.random_templates(captcha_type, tag, quantity)
    }

    pub fn read(&self, resource: &Resource) -> Result<Vec<u8>> {
        self.providers.read(resource)
    }

    pub fn font(&self, resource: &Resource) -> Result<Arc<FontArc>> {
        if let Some(font) = self.font_cache.read().get(&resource.id).cloned() {
            return Ok(font);
        }
        let font = Arc::new(FontArc::try_from_vec(self.read(resource)?).map_err(|_| {
            CaptchaError::Resource(format!(
                "font is not a supported TrueType font: {}",
                resource.data
            ))
        })?);
        let mut cache = self.font_cache.write();
        Ok(cache
            .entry(resource.id.clone())
            .or_insert_with(|| font)
            .clone())
    }
}
