//! Disk-backed thumbnail cache, content-addressed so a change to the source
//! bytes is automatically a cache miss (task 0134).

use std::io;
use std::path::PathBuf;
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use crate::thumbnail::ThumbnailSize;

/// Errors reading or writing the on-disk thumbnail cache.
#[derive(Debug, thiserror::Error)]
pub enum ThumbnailCacheError {
    /// The cache directory could not be created, written to, or read.
    #[error("io error: {0}")]
    Io(#[from] io::Error),
}

/// A disk-backed store of generated thumbnails, keyed by content hash and
/// requested size, bounded to `max_total_bytes` via oldest-first eviction.
pub struct ThumbnailCache {
    root: PathBuf,
    max_total_bytes: std::sync::atomic::AtomicU64,
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Version of how thumbnails are made; bump it when their pixels change.
const THUMBNAIL_GENERATION: &[u8] = b"thumbnail-oriented-v3";
/// The same for viewer renditions.
const RENDITION_GENERATION: &[u8] = b"rendition-v1";

impl ThumbnailCache {
    /// Creates a cache rooted at `root` (created lazily on first [`Self::put`]),
    /// bounded to `max_total_bytes` on disk.
    pub fn new(root: impl Into<PathBuf>, max_total_bytes: u64) -> Self {
        Self {
            root: root.into(),
            max_total_bytes: std::sync::atomic::AtomicU64::new(max_total_bytes),
        }
    }

    /// Changes the size bound; the next write evicts down to it.
    pub fn set_max_total_bytes(&self, max_total_bytes: u64) {
        self.max_total_bytes
            .store(max_total_bytes, std::sync::atomic::Ordering::Relaxed);
    }

    /// Deletes every cached thumbnail; returns how many bytes that freed.
    pub fn clear(&self) -> u64 {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return 0;
        };
        let mut freed = 0;
        for entry in entries.filter_map(|entry| entry.ok()) {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.is_file() && std::fs::remove_file(entry.path()).is_ok() {
                freed += metadata.len();
            }
        }
        freed
    }

    /// A change to `source_bytes` (even by one byte) or a different
    /// requested `size` produces a different key, so a cache "hit" is only
    /// ever a hit for bytes identical to what's cached now - no separate
    /// invalidation step is needed (task 0134: "cached on disk keyed by
    /// content hash + size, invalidated when the source file changes").
    pub fn cache_key(source_bytes: &[u8], size: ThumbnailSize) -> String {
        let mut hasher = Sha256::new();
        // Thumbnails made by an older generation (before EXIF orientation was applied) must not
        // be reused: the generation is part of the key.
        hasher.update(THUMBNAIL_GENERATION);
        hasher.update(source_bytes);
        format!("{}-{}", to_hex(&hasher.finalize()), size.as_str())
    }

    /// A key from what identifies a file, not its bytes (task 0500): where it is, how big, when it
    /// last changed, and its provider revision when there is one. A hit then needs no source read.
    /// The `id-` prefix keeps these apart from content keys.
    pub fn identity_key(
        provider_id: &str,
        location_uri: &str,
        length: u64,
        modified_unix_ms: i64,
        revision: Option<&str>,
        size: ThumbnailSize,
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(THUMBNAIL_GENERATION);
        for part in [
            provider_id.as_bytes(),
            location_uri.as_bytes(),
            &length.to_le_bytes(),
            &modified_unix_ms.to_le_bytes(),
            revision.unwrap_or_default().as_bytes(),
        ] {
            // Length-prefixed, so two fields can never run together into the same bytes.
            hasher.update((part.len() as u64).to_le_bytes());
            hasher.update(part);
        }
        format!("id-{}-{}", to_hex(&hasher.finalize()), size.as_str())
    }

    /// The key of a viewer rendition (task 0502), from the same identity as a thumbnail's.
    /// `variant` names what was made of the file (its size and format).
    pub fn rendition_key(
        provider_id: &str,
        location_uri: &str,
        length: u64,
        modified_unix_ms: i64,
        revision: Option<&str>,
        variant: &str,
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(RENDITION_GENERATION);
        for part in [
            provider_id.as_bytes(),
            location_uri.as_bytes(),
            &length.to_le_bytes(),
            &modified_unix_ms.to_le_bytes(),
            revision.unwrap_or_default().as_bytes(),
            variant.as_bytes(),
        ] {
            hasher.update((part.len() as u64).to_le_bytes());
            hasher.update(part);
        }
        format!("view-{}", to_hex(&hasher.finalize()))
    }

    /// The size bound in bytes.
    pub fn max_total_bytes(&self) -> u64 {
        self.max_total_bytes
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The file extension is historical: transparent thumbnails are PNG bytes stored under it, and
    /// the content type is read from the bytes (`thumbnail_content_type`), never from the name.
    fn path_for(&self, key: &str) -> PathBuf {
        self.root.join(format!("{key}.jpg"))
    }

    /// Reads a previously cached thumbnail, or `None` on a cache miss (also
    /// used for any I/O error - a miss just re-triggers generation).
    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        let path = self.path_for(key);
        let bytes = std::fs::read(&path).ok()?;
        // A hit counts as a use, so eviction (oldest modification time first) is least recently
        // used, not least recently written (task 0500). Failing to touch only costs recency.
        if let Ok(file) = std::fs::File::options().write(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(bytes)
    }

    /// Writes `bytes` under `key`, then evicts the oldest-written entries
    /// until the cache directory is back under `max_total_bytes` - bounds
    /// disk usage when a directory with thousands of images is thumbnailed
    /// (task 0134 acceptance criteria: "...doesn't stall the UI or exhaust
    /// disk cache space").
    pub fn put(&self, key: &str, bytes: &[u8]) -> Result<(), ThumbnailCacheError> {
        std::fs::create_dir_all(&self.root)?;
        let final_path = self.path_for(key);
        let temp_path = self
            .root
            .join(format!("{key}.jpg.tmp-{}", std::process::id()));
        std::fs::write(&temp_path, bytes)?;
        std::fs::rename(&temp_path, &final_path)?;
        self.enforce_budget()
    }

    fn enforce_budget(&self) -> Result<(), ThumbnailCacheError> {
        let mut entries: Vec<(PathBuf, u64, SystemTime)> = std::fs::read_dir(&self.root)?
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| {
                let metadata = entry.metadata().ok()?;
                if !metadata.is_file() {
                    return None;
                }
                let modified = metadata.modified().ok()?;
                Some((entry.path(), metadata.len(), modified))
            })
            .collect();
        let max_total_bytes = self
            .max_total_bytes
            .load(std::sync::atomic::Ordering::Relaxed);
        let mut total: u64 = entries.iter().map(|(_, size, _)| *size).sum();
        if total <= max_total_bytes {
            return Ok(());
        }
        entries.sort_by_key(|(_, _, modified)| *modified);
        for (path, size, _) in entries {
            if total <= max_total_bytes {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total = total.saturating_sub(size);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread::sleep;
    use std::time::Duration;

    #[test]
    fn cache_key_differs_for_different_content() {
        let a = ThumbnailCache::cache_key(b"one", ThumbnailSize::Small);
        let b = ThumbnailCache::cache_key(b"two", ThumbnailSize::Small);
        assert_ne!(a, b);
    }

    #[test]
    fn identity_key_changes_with_length_time_location_or_size_class() {
        let base = ThumbnailCache::identity_key(
            "local",
            "file:///a.png",
            10,
            1000,
            None,
            ThumbnailSize::Small,
        );
        for other in [
            ThumbnailCache::identity_key(
                "local",
                "file:///b.png",
                10,
                1000,
                None,
                ThumbnailSize::Small,
            ),
            ThumbnailCache::identity_key(
                "local",
                "file:///a.png",
                11,
                1000,
                None,
                ThumbnailSize::Small,
            ),
            ThumbnailCache::identity_key(
                "local",
                "file:///a.png",
                10,
                1001,
                None,
                ThumbnailSize::Small,
            ),
            ThumbnailCache::identity_key(
                "local",
                "file:///a.png",
                10,
                1000,
                Some("v2"),
                ThumbnailSize::Small,
            ),
            ThumbnailCache::identity_key(
                "local",
                "file:///a.png",
                10,
                1000,
                None,
                ThumbnailSize::Large,
            ),
        ] {
            assert_ne!(base, other);
        }
        assert_eq!(
            base,
            ThumbnailCache::identity_key(
                "local",
                "file:///a.png",
                10,
                1000,
                None,
                ThumbnailSize::Small
            )
        );
    }

    #[test]
    fn a_rendition_key_changes_with_its_variant_and_is_not_a_thumbnail_key() {
        let key = |variant| {
            ThumbnailCache::rendition_key("local", "file:///a.psd", 10, 1000, None, variant)
        };
        assert_ne!(key("full-jpeg"), key("2048-jpeg"));
        assert_eq!(key("full-jpeg"), key("full-jpeg"));
        assert!(key("full-jpeg").starts_with("view-"));
    }

    #[test]
    fn cache_key_differs_for_different_size() {
        let small = ThumbnailCache::cache_key(b"same bytes", ThumbnailSize::Small);
        let large = ThumbnailCache::cache_key(b"same bytes", ThumbnailSize::Large);
        assert_ne!(small, large);
    }

    #[test]
    fn cache_key_is_stable_for_identical_input() {
        let first = ThumbnailCache::cache_key(b"same bytes", ThumbnailSize::Medium);
        let second = ThumbnailCache::cache_key(b"same bytes", ThumbnailSize::Medium);
        assert_eq!(first, second);
    }

    #[test]
    fn put_then_get_round_trips() {
        let directory = tempfile::tempdir().expect("temp dir");
        let cache = ThumbnailCache::new(directory.path(), 1024 * 1024);
        let key = ThumbnailCache::cache_key(b"source bytes", ThumbnailSize::Small);
        cache.put(&key, b"thumbnail bytes").expect("put");
        assert_eq!(cache.get(&key), Some(b"thumbnail bytes".to_vec()));
    }

    #[test]
    fn get_returns_none_for_missing_key() {
        let directory = tempfile::tempdir().expect("temp dir");
        let cache = ThumbnailCache::new(directory.path(), 1024 * 1024);
        assert_eq!(cache.get("never-written"), None);
    }

    #[test]
    fn a_changed_source_produces_a_different_key_so_the_old_entry_is_simply_unused() {
        let directory = tempfile::tempdir().expect("temp dir");
        let cache = ThumbnailCache::new(directory.path(), 1024 * 1024);
        let original_key = ThumbnailCache::cache_key(b"original file bytes", ThumbnailSize::Small);
        cache
            .put(&original_key, b"original thumbnail")
            .expect("put original");

        let changed_key = ThumbnailCache::cache_key(b"changed file bytes", ThumbnailSize::Small);
        assert_ne!(original_key, changed_key);
        assert_eq!(
            cache.get(&changed_key),
            None,
            "changed content must miss the cache"
        );
        assert_eq!(
            cache.get(&original_key),
            Some(b"original thumbnail".to_vec()),
            "the stale entry is merely unused, not corrupted"
        );
    }

    #[test]
    fn reading_an_entry_protects_it_from_eviction() {
        let directory = tempfile::tempdir().expect("temp dir");
        let cache = ThumbnailCache::new(directory.path(), 25);

        cache.put("first", &[0_u8; 10]).expect("put first");
        sleep(Duration::from_millis(20));
        cache.put("second", &[0_u8; 10]).expect("put second");
        sleep(Duration::from_millis(20));
        // `first` is the oldest written, but it was just used.
        assert_eq!(cache.get("first"), Some(vec![0_u8; 10]));
        sleep(Duration::from_millis(20));
        cache.put("third", &[0_u8; 10]).expect("put third");

        assert_eq!(cache.get("second"), None, "least recently used goes first");
        assert_eq!(cache.get("first"), Some(vec![0_u8; 10]));
        assert_eq!(cache.get("third"), Some(vec![0_u8; 10]));
    }

    #[test]
    fn put_evicts_oldest_entries_once_the_total_size_budget_is_exceeded() {
        let directory = tempfile::tempdir().expect("temp dir");
        // Budget for roughly 2.5 entries of 10 bytes each.
        let cache = ThumbnailCache::new(directory.path(), 25);

        cache.put("oldest", &[0_u8; 10]).expect("put oldest");
        sleep(Duration::from_millis(5));
        cache.put("middle", &[0_u8; 10]).expect("put middle");
        sleep(Duration::from_millis(5));
        cache.put("newest", &[0_u8; 10]).expect("put newest");

        assert_eq!(
            cache.get("oldest"),
            None,
            "oldest entry must be evicted first"
        );
        assert_eq!(cache.get("middle"), Some(vec![0_u8; 10]));
        assert_eq!(cache.get("newest"), Some(vec![0_u8; 10]));

        let total_on_disk: u64 = std::fs::read_dir(directory.path())
            .expect("read cache dir")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.metadata().expect("metadata").len())
            .sum();
        assert!(
            total_on_disk <= 25,
            "cache directory must stay within budget"
        );
    }
}
