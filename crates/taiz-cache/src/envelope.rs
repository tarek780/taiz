//! Shared versioned binary envelope (`TZCH` v1) with SHA-256 integrity checksum.
//!
//! Reused across L3 disk, L2 Redis, and external HTTP cache providers so every external
//! storage backend enforces identical tamper/corruption detection.

use bytes::Bytes;
use sha2::{Digest, Sha256};

use crate::entry::CacheEntry;
use crate::errors::{CacheError, CacheErrorCode};
use crate::key::CacheKey;
use crate::metadata::{CacheMetadata, CacheValidators};

/// Magic prefix identifying Taiz cache envelopes.
pub const ENVELOPE_MAGIC: &[u8; 4] = b"TZCH";
/// Current envelope schema version.
pub const ENVELOPE_VERSION: u32 = 1;

/// Encodes `(key, entry)` into a checksum-protected binary envelope.
#[must_use]
pub fn encode_envelope(key: &CacheKey, entry: &CacheEntry) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(key.digest());
    write_u32(&mut payload, key.key_version());
    write_str(&mut payload, key.namespace());

    let m = &entry.metadata;
    write_u16(&mut payload, m.status);
    write_u64(&mut payload, m.stored_at_unix_secs);
    write_u64(&mut payload, m.initial_age_secs);
    write_u64(&mut payload, m.freshness_lifetime_secs);
    write_u64(&mut payload, m.stale_while_revalidate_secs);
    write_u64(&mut payload, m.stale_if_error_secs);
    payload.push(u8::from(m.must_revalidate));
    payload.push(u8::from(m.requires_revalidation));
    write_opt_str(&mut payload, m.validators.etag.as_deref());
    write_opt_str(&mut payload, m.validators.last_modified.as_deref());
    write_opt_u64(&mut payload, m.validators.last_modified_unix_secs);
    write_u32(&mut payload, m.version);

    write_u32(&mut payload, m.headers.len() as u32);
    for (k, v) in &m.headers {
        write_str(&mut payload, k);
        write_str(&mut payload, v);
    }
    write_u32(&mut payload, m.vary_headers.len() as u32);
    for v in &m.vary_headers {
        write_str(&mut payload, v);
    }
    write_u32(&mut payload, m.tags.len() as u32);
    for t in &m.tags {
        write_str(&mut payload, t);
    }

    write_u32(&mut payload, entry.body.len() as u32);
    payload.extend_from_slice(&entry.body);

    let checksum: [u8; 32] = Sha256::digest(&payload).into();
    let mut out = Vec::with_capacity(4 + 4 + 32 + payload.len());
    out.extend_from_slice(ENVELOPE_MAGIC);
    out.extend_from_slice(&ENVELOPE_VERSION.to_be_bytes());
    out.extend_from_slice(&checksum);
    out.extend_from_slice(&payload);
    out
}

/// Decodes and verifies a checksum-protected `TZCH` envelope.
pub fn decode_envelope(buf: &[u8]) -> Result<(CacheKey, CacheEntry), CacheError> {
    if buf.len() < 40 {
        return Err(CacheError::new(
            CacheErrorCode::Corruption,
            "truncated cache envelope",
        ));
    }
    if &buf[0..4] != ENVELOPE_MAGIC {
        return Err(CacheError::new(
            CacheErrorCode::Corruption,
            "invalid cache envelope magic",
        ));
    }
    let version = u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]);
    if version != ENVELOPE_VERSION {
        return Err(CacheError::new(
            CacheErrorCode::Corruption,
            "unsupported cache envelope version",
        ));
    }
    let expected_hash = &buf[8..40];
    let payload = &buf[40..];
    let actual_hash = Sha256::digest(payload);
    if actual_hash.as_slice() != expected_hash {
        return Err(CacheError::new(
            CacheErrorCode::Corruption,
            "cache envelope checksum mismatch",
        ));
    }

    let mut cursor = payload;
    let digest_slice = take_bytes(&mut cursor, 32)?;
    let mut digest = [0u8; 32];
    digest.copy_from_slice(digest_slice);
    let key_version = read_u32(&mut cursor)?;
    let namespace = read_str(&mut cursor)?;

    let status = read_u16(&mut cursor)?;
    let stored_at_unix_secs = read_u64(&mut cursor)?;
    let initial_age_secs = read_u64(&mut cursor)?;
    let freshness_lifetime_secs = read_u64(&mut cursor)?;
    let stale_while_revalidate_secs = read_u64(&mut cursor)?;
    let stale_if_error_secs = read_u64(&mut cursor)?;
    let must_revalidate = read_bool(&mut cursor)?;
    let requires_revalidation = read_bool(&mut cursor)?;
    let etag = read_opt_str(&mut cursor)?;
    let last_modified = read_opt_str(&mut cursor)?;
    let last_modified_unix_secs = read_opt_u64(&mut cursor)?;
    let meta_version = read_u32(&mut cursor)?;

    let header_count = read_u32(&mut cursor)? as usize;
    let mut headers = Vec::with_capacity(header_count.min(256));
    for _ in 0..header_count {
        headers.push((read_str(&mut cursor)?, read_str(&mut cursor)?));
    }
    let vary_count = read_u32(&mut cursor)? as usize;
    let mut vary_headers = Vec::with_capacity(vary_count.min(64));
    for _ in 0..vary_count {
        vary_headers.push(read_str(&mut cursor)?);
    }
    let tag_count = read_u32(&mut cursor)? as usize;
    let mut tags = Vec::with_capacity(tag_count.min(64));
    for _ in 0..tag_count {
        tags.push(read_str(&mut cursor)?);
    }
    let body_len = read_u32(&mut cursor)? as usize;
    let body = Bytes::copy_from_slice(take_bytes(&mut cursor, body_len)?);
    if !cursor.is_empty() {
        return Err(CacheError::new(
            CacheErrorCode::Corruption,
            "trailing bytes in cache envelope",
        ));
    }

    let key = CacheKey::from_raw_digest(digest, namespace.clone(), key_version);
    let metadata = CacheMetadata {
        status,
        headers,
        stored_at_unix_secs,
        initial_age_secs,
        freshness_lifetime_secs,
        stale_while_revalidate_secs,
        stale_if_error_secs,
        must_revalidate,
        requires_revalidation,
        validators: CacheValidators {
            etag,
            last_modified,
            last_modified_unix_secs,
        },
        vary_headers,
        tags,
        namespace,
        version: meta_version,
    };
    Ok((key, CacheEntry::new(metadata, body)))
}

fn write_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_be_bytes());
}
fn write_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_be_bytes());
}
fn write_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_be_bytes());
}
fn write_str(out: &mut Vec<u8>, s: &str) {
    write_u32(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}
fn write_opt_str(out: &mut Vec<u8>, s: Option<&str>) {
    match s {
        Some(v) => {
            out.push(1);
            write_str(out, v);
        }
        None => out.push(0),
    }
}
fn write_opt_u64(out: &mut Vec<u8>, v: Option<u64>) {
    match v {
        Some(n) => {
            out.push(1);
            write_u64(out, n);
        }
        None => out.push(0),
    }
}

fn take_bytes<'a>(cursor: &mut &'a [u8], len: usize) -> Result<&'a [u8], CacheError> {
    if cursor.len() < len {
        return Err(CacheError::new(
            CacheErrorCode::Corruption,
            "unexpected EOF while decoding cache envelope",
        ));
    }
    let (head, tail) = cursor.split_at(len);
    *cursor = tail;
    Ok(head)
}
fn read_u16(cursor: &mut &[u8]) -> Result<u16, CacheError> {
    let b = take_bytes(cursor, 2)?;
    Ok(u16::from_be_bytes([b[0], b[1]]))
}
fn read_u32(cursor: &mut &[u8]) -> Result<u32, CacheError> {
    let b = take_bytes(cursor, 4)?;
    Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}
fn read_u64(cursor: &mut &[u8]) -> Result<u64, CacheError> {
    let b = take_bytes(cursor, 8)?;
    Ok(u64::from_be_bytes([
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
    ]))
}
fn read_bool(cursor: &mut &[u8]) -> Result<bool, CacheError> {
    Ok(take_bytes(cursor, 1)?[0] != 0)
}
fn read_str(cursor: &mut &[u8]) -> Result<String, CacheError> {
    let len = read_u32(cursor)? as usize;
    let b = take_bytes(cursor, len)?;
    std::str::from_utf8(b).map(str::to_owned).map_err(|_| {
        CacheError::new(
            CacheErrorCode::Corruption,
            "invalid UTF-8 in cache envelope",
        )
    })
}
fn read_opt_str(cursor: &mut &[u8]) -> Result<Option<String>, CacheError> {
    if read_bool(cursor)? {
        Ok(Some(read_str(cursor)?))
    } else {
        Ok(None)
    }
}
fn read_opt_u64(cursor: &mut &[u8]) -> Result<Option<u64>, CacheError> {
    if read_bool(cursor)? {
        Ok(Some(read_u64(cursor)?))
    } else {
        Ok(None)
    }
}
