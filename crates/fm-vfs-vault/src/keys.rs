//! Masterkeys, `masterkey.cryptomator`, `vault.cryptomator` and the recovery key.

use aes_kw::KwAes256;
use data_encoding::{BASE32_NOPAD, BASE64, BASE64URL_NOPAD};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Sha256, Sha384, Sha512};
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

use crate::VaultError;

const KEY_ID: &str = "masterkeyfile:masterkey.cryptomator";
/// Above this a `masterkey.cryptomator` could make unlocking exhaust memory. scrypt needs
/// `128 * N * r` bytes; Cryptomator writes N = 2^15 and r = 8 (32 MiB).
const MAX_SCRYPT_MEMORY: u64 = 1 << 30;

pub(crate) fn random<const N: usize>() -> Result<[u8; N], VaultError> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| VaultError::NoRandomness)?;
    Ok(bytes)
}

/// The two 256-bit keys of a vault: `encKey || macKey`, wiped on drop. Never `Debug`.
pub struct MasterKeys(Zeroizing<[u8; 64]>);

impl MasterKeys {
    /// Keys for a new vault.
    pub fn generate() -> Result<Self, VaultError> {
        Ok(Self(Zeroizing::new(random()?)))
    }

    /// Keys from `encKey || macKey`.
    #[must_use]
    pub fn from_raw(raw: &[u8; 64]) -> Self {
        Self(Zeroizing::new(*raw))
    }

    /// `encKey || macKey`.
    #[must_use]
    pub fn raw(&self) -> &[u8; 64] {
        &self.0
    }

    pub(crate) fn enc(&self) -> &[u8] {
        &self.0[..32]
    }

    pub(crate) fn mac(&self) -> &[u8] {
        &self.0[32..]
    }

    /// The keys and a checksum, in groups a person can write down.
    #[must_use]
    pub fn recovery_key(&self) -> Zeroizing<String> {
        let mut bytes = Zeroizing::new(self.0.to_vec());
        bytes.extend_from_slice(&checksum(self.raw()));
        let encoded = Zeroizing::new(BASE32_NOPAD.encode(&bytes));
        let mut grouped = Zeroizing::new(String::with_capacity(encoded.len() * 2));
        for (index, symbol) in encoded.chars().enumerate() {
            if index > 0 && index % 5 == 0 {
                grouped.push('-');
            }
            grouped.push(symbol);
        }
        grouped
    }

    /// Reads a recovery key back; spacing, dashes and case do not matter.
    pub fn from_recovery_key(typed: &str) -> Result<Self, VaultError> {
        let compact: Zeroizing<String> = Zeroizing::new(
            typed
                .chars()
                .filter(|symbol| !symbol.is_whitespace() && *symbol != '-')
                .map(|symbol| symbol.to_ascii_uppercase())
                .collect(),
        );
        let bytes = Zeroizing::new(
            BASE32_NOPAD
                .decode(compact.as_bytes())
                .map_err(|_| VaultError::WrongRecoveryKey)?,
        );
        let (raw, check) = bytes
            .split_first_chunk::<64>()
            .ok_or(VaultError::WrongRecoveryKey)?;
        if check != checksum(raw) {
            return Err(VaultError::WrongRecoveryKey);
        }
        Ok(Self::from_raw(raw))
    }
}

fn checksum(raw: &[u8; 64]) -> [u8; 2] {
    use sha2::Digest;
    let digest = Sha256::digest(raw);
    [digest[0], digest[1]]
}

/// The scrypt parameters of a masterkey file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScryptCost {
    /// CPU and memory cost, a power of two.
    pub n: u32,
    /// Block size.
    pub r: u32,
}

impl ScryptCost {
    /// What Cryptomator writes.
    pub const DEFAULT: Self = Self { n: 1 << 15, r: 8 };
}

/// `masterkey.cryptomator`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MasterkeyFile {
    version: u32,
    scrypt_salt: String,
    scrypt_cost_param: u32,
    scrypt_block_size: u32,
    primary_master_key: String,
    hmac_master_key: String,
    version_mac: String,
}

impl MasterkeyFile {
    /// Wraps `keys` under `passphrase` with a fresh salt.
    pub fn seal(keys: &MasterKeys, passphrase: &str) -> Result<Self, VaultError> {
        Self::seal_with(keys, passphrase, &random::<8>()?, ScryptCost::DEFAULT, 999)
    }

    /// [`Self::seal`] with every input chosen by the caller.
    pub fn seal_with(
        keys: &MasterKeys,
        passphrase: &str,
        salt: &[u8],
        cost: ScryptCost,
        version: u32,
    ) -> Result<Self, VaultError> {
        let kek = derive(passphrase, salt, cost)?;
        let wrap = |key: &[u8]| -> Result<String, VaultError> {
            let mut wrapped = [0; 40];
            kek.wrap_key(key, &mut wrapped)
                .map_err(|_| VaultError::Damaged("masterkey"))?;
            Ok(BASE64.encode(&wrapped))
        };
        Ok(Self {
            version,
            scrypt_salt: BASE64.encode(salt),
            scrypt_cost_param: cost.n,
            scrypt_block_size: cost.r,
            primary_master_key: wrap(keys.enc())?,
            hmac_master_key: wrap(keys.mac())?,
            version_mac: BASE64.encode(&version_mac(keys, version).finalize().into_bytes()),
        })
    }

    /// Reads the file.
    pub fn parse(json: &[u8]) -> Result<Self, VaultError> {
        serde_json::from_slice(json).map_err(|_| VaultError::Damaged("masterkey.cryptomator"))
    }

    /// The file's content.
    #[must_use]
    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }

    /// Unwraps the masterkeys. Takes as long as scrypt does: run off the async runtime.
    pub fn unlock(&self, passphrase: &str) -> Result<MasterKeys, VaultError> {
        let damaged = || VaultError::Damaged("masterkey.cryptomator");
        let salt = BASE64
            .decode(self.scrypt_salt.as_bytes())
            .map_err(|_| damaged())?;
        let cost = ScryptCost {
            n: self.scrypt_cost_param,
            r: self.scrypt_block_size,
        };
        let kek = derive(passphrase, &salt, cost)?;
        let mut raw = Zeroizing::new([0; 64]);
        for (encoded, half) in [&self.primary_master_key, &self.hmac_master_key]
            .into_iter()
            .zip(raw.chunks_mut(32))
        {
            let wrapped = BASE64.decode(encoded.as_bytes()).map_err(|_| damaged())?;
            kek.unwrap_key(&wrapped, half)
                .map_err(|_| VaultError::WrongPassphrase)?;
        }
        let keys = MasterKeys(raw);
        let expected = BASE64
            .decode(self.version_mac.as_bytes())
            .map_err(|_| damaged())?;
        version_mac(&keys, self.version)
            .verify_slice(&expected)
            .map_err(|_| damaged())?;
        Ok(keys)
    }
}

fn version_mac(keys: &MasterKeys, version: u32) -> Hmac<Sha256> {
    let mut mac = hmac_of::<Hmac<Sha256>>(keys.mac());
    mac.update(&version.to_be_bytes());
    mac
}

fn hmac_of<M: KeyInit>(key: &[u8]) -> M {
    // HMAC accepts a key of any length.
    match M::new_from_slice(key) {
        Ok(mac) => mac,
        Err(_) => unreachable!("HMAC takes any key length"),
    }
}

fn derive(passphrase: &str, salt: &[u8], cost: ScryptCost) -> Result<KwAes256, VaultError> {
    let unsupported = VaultError::Unsupported("scrypt parameters");
    if !cost.n.is_power_of_two()
        || cost.n < 2
        || cost.r == 0
        || cost.r > 64
        || 128 * u64::from(cost.n) * u64::from(cost.r) > MAX_SCRYPT_MEMORY
    {
        return Err(unsupported);
    }
    let params = scrypt::Params::new(cost.n.trailing_zeros() as u8, cost.r, 1)
        .map_err(|_| unsupported.clone())?;
    let normalized: Zeroizing<String> = Zeroizing::new(passphrase.nfc().collect());
    let mut kek = Zeroizing::new([0; 32]);
    scrypt::scrypt(normalized.as_bytes(), salt, &params, kek.as_mut()).map_err(|_| unsupported)?;
    Ok(KwAes256::new(&(*kek).into()))
}

/// The claims of `vault.cryptomator` Procyon uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VaultConfig {
    /// Longest encrypted name stored as it is.
    pub shortening_threshold: usize,
}

#[derive(Serialize, Deserialize)]
struct Header {
    kid: String,
    typ: String,
    alg: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Claims {
    format: u32,
    shortening_threshold: usize,
    jti: String,
    cipher_combo: String,
}

/// The token of a new vault.
#[must_use]
pub fn sign_vault_config(keys: &MasterKeys, id: &str) -> String {
    let header = Header {
        kid: KEY_ID.to_owned(),
        typ: "JWT".to_owned(),
        alg: "HS256".to_owned(),
    };
    let claims = Claims {
        format: 8,
        shortening_threshold: 220,
        jti: id.to_owned(),
        cipher_combo: "SIV_GCM".to_owned(),
    };
    let part = |value: Vec<u8>| BASE64URL_NOPAD.encode(&value);
    let signed = format!(
        "{}.{}",
        part(serde_json::to_vec(&header).unwrap_or_default()),
        part(serde_json::to_vec(&claims).unwrap_or_default())
    );
    let mut mac = hmac_of::<Hmac<Sha256>>(keys.raw());
    mac.update(signed.as_bytes());
    format!(
        "{signed}.{}",
        BASE64URL_NOPAD.encode(&mac.finalize().into_bytes())
    )
}

/// Checks the signature before trusting any claim.
pub fn verify_vault_config(keys: &MasterKeys, token: &str) -> Result<VaultConfig, VaultError> {
    let damaged = || VaultError::Damaged("vault.cryptomator");
    let decode = |part: &str| {
        BASE64URL_NOPAD
            .decode(part.trim_end_matches('=').as_bytes())
            .map_err(|_| damaged())
    };
    let (signed, signature) = token.trim().rsplit_once('.').ok_or_else(damaged)?;
    let (header, claims) = signed.split_once('.').ok_or_else(damaged)?;
    let header: Header = serde_json::from_slice(&decode(header)?).map_err(|_| damaged())?;
    if header.kid != KEY_ID {
        return Err(VaultError::Unsupported("the key is not a masterkey file"));
    }
    let signature = decode(signature)?;
    macro_rules! verify {
        ($hash:ty) => {{
            let mut mac = hmac_of::<Hmac<$hash>>(keys.raw());
            mac.update(signed.as_bytes());
            mac.verify_slice(&signature).map_err(|_| damaged())?;
        }};
    }
    match header.alg.as_str() {
        "HS256" => verify!(Sha256),
        "HS384" => verify!(Sha384),
        "HS512" => verify!(Sha512),
        _ => return Err(VaultError::Unsupported("signature algorithm")),
    }
    let claims: Claims = serde_json::from_slice(&decode(claims)?).map_err(|_| damaged())?;
    if claims.format != 8 {
        return Err(VaultError::Unsupported("vault format (only 8)"));
    }
    if claims.cipher_combo != "SIV_GCM" {
        return Err(VaultError::Unsupported("cipher combination (only SIV_GCM)"));
    }
    if !(36..=220).contains(&claims.shortening_threshold) {
        return Err(VaultError::Unsupported("name shortening threshold"));
    }
    Ok(VaultConfig {
        shortening_threshold: claims.shortening_threshold,
    })
}
