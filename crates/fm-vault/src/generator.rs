use zeroize::Zeroizing;

use crate::VaultError;

const LOWERCASE: &str = "abcdefghijklmnopqrstuvwxyz";
const UPPERCASE: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";
const SYMBOLS: &str = "!#$%&()*+-./:;<=>?@[]^_{}~";
const LOOK_ALIKES: &[u8] = b"0Oo1lI";
const MAX_LENGTH: usize = 256;

/// What a generated password is made of.
#[derive(Debug, Clone, Copy)]
pub struct PasswordOptions {
    /// Number of characters.
    pub length: usize,
    /// Include `a-z`.
    pub lowercase: bool,
    /// Include `A-Z`.
    pub uppercase: bool,
    /// Include `0-9`.
    pub digits: bool,
    /// Include punctuation.
    pub symbols: bool,
    /// Leave out characters that are easily mistaken for one another.
    pub avoid_look_alikes: bool,
}

/// A uniformly random index below `bound` (rejection sampling, no modulo bias).
fn random_below(bound: usize) -> Result<usize, VaultError> {
    let bound = u32::try_from(bound).map_err(|_| VaultError::InvalidPasswordOptions)?;
    let limit = u32::MAX - u32::MAX % bound;
    loop {
        let mut bytes = [0u8; 4];
        getrandom::fill(&mut bytes).map_err(|error| std::io::Error::other(error.to_string()))?;
        let value = u32::from_le_bytes(bytes);
        if value < limit {
            return Ok((value % bound) as usize);
        }
    }
}

/// A random password holding at least one character of every chosen class.
pub fn generate_password(options: &PasswordOptions) -> Result<String, VaultError> {
    let classes: Vec<Vec<u8>> = [
        (options.lowercase, LOWERCASE),
        (options.uppercase, UPPERCASE),
        (options.digits, DIGITS),
        (options.symbols, SYMBOLS),
    ]
    .into_iter()
    .filter(|(chosen, _)| *chosen)
    .map(|(_, characters)| {
        characters
            .bytes()
            .filter(|byte| !(options.avoid_look_alikes && LOOK_ALIKES.contains(byte)))
            .collect()
    })
    .collect();
    if classes.is_empty() || options.length < classes.len() || options.length > MAX_LENGTH {
        return Err(VaultError::InvalidPasswordOptions);
    }
    let all: Vec<u8> = classes.concat();
    loop {
        let mut password = Zeroizing::new(String::with_capacity(options.length));
        for _ in 0..options.length {
            password.push(char::from(all[random_below(all.len())?]));
        }
        // Drawing again, instead of patching characters in, keeps every accepted password
        // equally likely.
        if classes
            .iter()
            .all(|class| password.bytes().any(|byte| class.contains(&byte)))
        {
            return Ok(password.as_str().to_owned());
        }
    }
}
