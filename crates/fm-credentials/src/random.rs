//! Operating-system randomness for keys, salts, nonces and tokens (task 0522 review).

/// Fills `N` bytes from the operating system's CSPRNG.
///
/// # Panics
/// Panics when the OS random source fails: continuing would mean using predictable secrets.
#[must_use]
pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("the operating system random source failed");
    bytes
}
