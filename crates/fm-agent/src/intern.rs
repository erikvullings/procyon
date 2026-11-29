//! `&'static str` copies of dynamic text, for names that tools must hand out as `&'static str`.

use std::collections::BTreeSet;
use std::sync::{Mutex, OnceLock};

/// A `'static` copy of `text`. Equal texts share one copy, so asking again and again (a registry
/// is built for every request) does not grow memory.
pub(crate) fn intern(text: &str) -> &'static str {
    static POOL: OnceLock<Mutex<BTreeSet<&'static str>>> = OnceLock::new();
    let mut pool = POOL
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(found) = pool.get(text) {
        return found;
    }
    let leaked: &'static str = Box::leak(text.to_owned().into_boxed_str());
    pool.insert(leaked);
    leaked
}
