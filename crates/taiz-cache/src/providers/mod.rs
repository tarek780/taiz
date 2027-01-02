//! Pluggable cache storage providers (`WP-014`, `WP-015`).
//!
//! Each backend lives in its own module so future providers (e.g. Redis L2, S3 L3)
//! can be added independently without modifying core cache policy or Pingora adapters.

pub mod disk;
pub mod http_external;
pub mod memory;
#[cfg(feature = "redis")]
pub mod redis;

pub use disk::{DiskCacheConfig, DiskCacheStore};
pub use http_external::{HttpExternalCacheConfig, HttpExternalCacheStore};
pub use memory::{MemoryCacheConfig, MemoryCacheStore};
#[cfg(feature = "redis")]
pub use redis::{RedisCacheConfig, RedisCacheStore};
