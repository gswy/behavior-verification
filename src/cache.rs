use crate::error::{CaptchaError, Result};
use crate::protocol::ValidationData;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub trait CacheStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<ValidationData>>;
    fn get_and_remove(&self, key: &str) -> Result<Option<ValidationData>>;
    fn set(&self, key: &str, value: ValidationData, ttl: Duration) -> Result<()>;
    fn incr(&self, key: &str, delta: i64, ttl: Duration) -> Result<i64>;
    fn get_long(&self, key: &str) -> Result<Option<i64>>;

    fn close(&self) -> Result<()> {
        Ok(())
    }
}

#[derive(Clone)]
struct CacheEntry {
    value: ValidationData,
    expires_at: Option<Instant>,
}

#[derive(Default)]
struct CacheState {
    values: HashMap<String, CacheEntry>,
    counters: HashMap<String, (i64, Option<Instant>)>,
}

#[derive(Clone, Default)]
pub struct LocalCacheStore {
    state: Arc<Mutex<CacheState>>,
}

impl LocalCacheStore {
    fn is_expired(expires_at: Option<Instant>) -> bool {
        expires_at.is_some_and(|deadline| Instant::now() >= deadline)
    }

    fn deadline(ttl: Duration) -> Option<Instant> {
        if ttl.is_zero() {
            None
        } else {
            Some(Instant::now() + ttl)
        }
    }
}

impl CacheStore for LocalCacheStore {
    fn get(&self, key: &str) -> Result<Option<ValidationData>> {
        let mut state = self.state.lock();
        let Some(entry) = state.values.get(key).cloned() else {
            return Ok(None);
        };
        if Self::is_expired(entry.expires_at) {
            state.values.remove(key);
            return Ok(None);
        }
        Ok(Some(entry.value))
    }

    fn get_and_remove(&self, key: &str) -> Result<Option<ValidationData>> {
        let mut state = self.state.lock();
        let Some(entry) = state.values.remove(key) else {
            return Ok(None);
        };
        if Self::is_expired(entry.expires_at) {
            return Ok(None);
        }
        Ok(Some(entry.value))
    }

    fn set(&self, key: &str, value: ValidationData, ttl: Duration) -> Result<()> {
        let mut state = self.state.lock();
        state.values.insert(
            key.to_owned(),
            CacheEntry {
                value,
                expires_at: Self::deadline(ttl),
            },
        );
        Ok(())
    }

    fn incr(&self, key: &str, delta: i64, ttl: Duration) -> Result<i64> {
        let mut state = self.state.lock();
        if let Some((_, deadline)) = state.counters.get(key).copied()
            && Self::is_expired(deadline)
        {
            state.counters.remove(key);
        }
        let entry = state
            .counters
            .entry(key.to_owned())
            .or_insert((0, Self::deadline(ttl)));
        entry.0 += delta;
        entry.1 = Self::deadline(ttl);
        Ok(entry.0)
    }

    fn get_long(&self, key: &str) -> Result<Option<i64>> {
        let mut state = self.state.lock();
        let Some((value, deadline)) = state.counters.get(key).copied() else {
            return Ok(None);
        };
        if Self::is_expired(deadline) {
            state.counters.remove(key);
            return Ok(None);
        }
        Ok(Some(value))
    }
}

pub fn cache_key(prefix: &str, id: &str) -> Result<String> {
    if prefix.trim().is_empty() {
        return Err(CaptchaError::InvalidParameter(
            "cache prefix must not be empty".to_owned(),
        ));
    }
    Ok(format!("{prefix}:{id}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn get_and_remove_is_one_shot() {
        let store = LocalCacheStore::default();
        let mut data = ValidationData::default();
        data.insert("percentage", 0.5);
        store
            .set("captcha:id", data, Duration::from_secs(1))
            .unwrap();
        assert!(store.get_and_remove("captcha:id").unwrap().is_some());
        assert!(store.get_and_remove("captcha:id").unwrap().is_none());
    }

    #[test]
    fn entries_expire() {
        let store = LocalCacheStore::default();
        store
            .set(
                "captcha:id",
                ValidationData::default(),
                Duration::from_millis(1),
            )
            .unwrap();
        thread::sleep(Duration::from_millis(3));
        assert!(store.get("captcha:id").unwrap().is_none());
    }
}
