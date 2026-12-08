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
    expires_at: Instant,
}

#[derive(Default)]
struct CacheState {
    values: HashMap<String, CacheEntry>,
    counters: HashMap<String, (i64, Instant)>,
}

impl CacheState {
    fn purge_expired(&mut self) {
        let now = Instant::now();
        self.values.retain(|_, entry| entry.expires_at > now);
        self.counters.retain(|_, (_, deadline)| *deadline > now);
    }

    fn len(&self) -> usize {
        self.values.len() + self.counters.len()
    }
}

/// Bounded in-process cache. Every operation purges all expired entries, including
/// IDs that were never submitted for verification. No background worker is held.
#[derive(Clone)]
pub struct LocalCacheStore {
    state: Arc<Mutex<CacheState>>,
    capacity: usize,
}

impl Default for LocalCacheStore {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(CacheState::default())),
            capacity: 4096,
        }
    }
}

impl LocalCacheStore {
    /// Capacity covers validation data and counters together. Live challenges are
    /// never evicted to make room: insertion fails when the cache is full.
    pub fn with_capacity(capacity: usize) -> Result<Self> {
        if capacity == 0 {
            return Err(CaptchaError::Cache("capacity must be positive".to_owned()));
        }
        Ok(Self {
            capacity,
            ..Self::default()
        })
    }

    fn deadline(ttl: Duration) -> Result<Instant> {
        if ttl.is_zero() {
            return Err(CaptchaError::Cache("TTL must be positive".to_owned()));
        }
        Instant::now()
            .checked_add(ttl)
            .ok_or_else(|| CaptchaError::Cache("TTL exceeds clock range".to_owned()))
    }

    fn ensure_room(&self, state: &CacheState, replacing: bool) -> Result<()> {
        if !replacing && state.len() >= self.capacity {
            return Err(CaptchaError::Cache(
                "local cache capacity exceeded".to_owned(),
            ));
        }
        Ok(())
    }

    pub fn len(&self) -> usize {
        let mut state = self.state.lock();
        state.purge_expired();
        state.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl CacheStore for LocalCacheStore {
    fn get(&self, key: &str) -> Result<Option<ValidationData>> {
        let mut state = self.state.lock();
        state.purge_expired();
        Ok(state.values.get(key).map(|entry| entry.value.clone()))
    }

    fn get_and_remove(&self, key: &str) -> Result<Option<ValidationData>> {
        let mut state = self.state.lock();
        state.purge_expired();
        Ok(state.values.remove(key).map(|entry| entry.value))
    }

    fn set(&self, key: &str, value: ValidationData, ttl: Duration) -> Result<()> {
        let expires_at = Self::deadline(ttl)?;
        let mut state = self.state.lock();
        state.purge_expired();
        self.ensure_room(&state, state.values.contains_key(key))?;
        state
            .values
            .insert(key.to_owned(), CacheEntry { value, expires_at });
        Ok(())
    }

    fn incr(&self, key: &str, delta: i64, ttl: Duration) -> Result<i64> {
        let expires_at = Self::deadline(ttl)?;
        let mut state = self.state.lock();
        state.purge_expired();
        self.ensure_room(&state, state.counters.contains_key(key))?;
        let old = state.counters.get(key).map_or(0, |(value, _)| *value);
        let value = old
            .checked_add(delta)
            .ok_or_else(|| CaptchaError::Cache("counter overflow".to_owned()))?;
        state.counters.insert(key.to_owned(), (value, expires_at));
        Ok(value)
    }

    fn get_long(&self, key: &str) -> Result<Option<i64>> {
        let mut state = self.state.lock();
        state.purge_expired();
        Ok(state.counters.get(key).map(|(value, _)| *value))
    }

    fn close(&self) -> Result<()> {
        *self.state.lock() = CacheState::default();
        Ok(())
    }
}

pub fn cache_key(prefix: &str, id: &str) -> Result<String> {
    if prefix.trim().is_empty() || id.trim().is_empty() || id.len() > 256 {
        return Err(CaptchaError::InvalidParameter(
            "invalid cache prefix or captcha ID".to_owned(),
        ));
    }
    Ok(format!("{prefix}:{id}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_and_remove_is_one_shot() {
        let store = LocalCacheStore::default();
        store
            .set(
                "captcha:id",
                ValidationData::default(),
                Duration::from_secs(1),
            )
            .unwrap();
        assert!(store.get_and_remove("captcha:id").unwrap().is_some());
        assert!(store.get_and_remove("captcha:id").unwrap().is_none());
    }

    #[test]
    fn new_requests_purge_unvisited_expired_values_and_counters() {
        let store = LocalCacheStore::with_capacity(2).unwrap();
        store
            .set("old", ValidationData::default(), Duration::from_secs(60))
            .unwrap();
        store.incr("counter", 1, Duration::from_secs(60)).unwrap();
        {
            let mut state = store.state.lock();
            state.values.get_mut("old").unwrap().expires_at = Instant::now();
            state.counters.get_mut("counter").unwrap().1 = Instant::now();
        }
        store
            .set("new", ValidationData::default(), Duration::from_secs(60))
            .unwrap();
        let state = store.state.lock();
        assert_eq!(state.values.len(), 1);
        assert!(state.values.contains_key("new"));
        assert!(state.counters.is_empty());
    }

    #[test]
    fn capacity_is_shared_and_live_entries_are_not_evicted() {
        let store = LocalCacheStore::with_capacity(2).unwrap();
        store
            .set("first", ValidationData::default(), Duration::from_secs(60))
            .unwrap();
        store.incr("counter", 1, Duration::from_secs(60)).unwrap();
        assert!(
            store
                .set(
                    "overflow",
                    ValidationData::default(),
                    Duration::from_secs(1)
                )
                .is_err()
        );
        assert!(store.incr("overflow", 1, Duration::from_secs(1)).is_err());
        store
            .set("first", ValidationData::default(), Duration::from_secs(60))
            .unwrap();
        assert_eq!(store.get_long("counter").unwrap(), Some(1));
        assert_eq!(store.len(), 2);
        store.close().unwrap();
        assert!(store.is_empty());
    }

    #[test]
    fn invalid_limits_and_counter_overflow_return_errors() {
        let store = LocalCacheStore::default();
        assert!(LocalCacheStore::with_capacity(0).is_err());
        assert!(
            store
                .set("zero", ValidationData::default(), Duration::ZERO)
                .is_err()
        );
        assert!(
            store
                .set("huge", ValidationData::default(), Duration::MAX)
                .is_err()
        );
        store
            .incr("count", i64::MAX, Duration::from_secs(60))
            .unwrap();
        assert!(store.incr("count", 1, Duration::from_secs(60)).is_err());
        assert_eq!(store.get_long("count").unwrap(), Some(i64::MAX));
    }
}
