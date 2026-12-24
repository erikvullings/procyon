//! Time-based one-time passwords (RFC 6238).

use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::VaultError;

/// HMAC hash of a TOTP secret.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum TotpAlgorithm {
    /// The default almost every site uses.
    #[default]
    Sha1,
    /// SHA-256.
    Sha256,
    /// SHA-512.
    Sha512,
}

impl TotpAlgorithm {
    fn from_name(name: &str) -> Result<Self, VaultError> {
        match name.to_ascii_uppercase().as_str() {
            "SHA1" => Ok(Self::Sha1),
            "SHA256" => Ok(Self::Sha256),
            "SHA512" => Ok(Self::Sha512),
            _ => Err(VaultError::InvalidTotp),
        }
    }
}

/// An authenticator entry.
#[derive(Clone, Serialize, Deserialize)]
pub struct Totp {
    /// Base32 secret, upper case without padding.
    pub secret: String,
    /// Who issued it.
    #[serde(default)]
    pub issuer: String,
    /// The account it belongs to.
    #[serde(default)]
    pub account: String,
    /// Hash algorithm.
    #[serde(default)]
    pub algorithm: TotpAlgorithm,
    /// Length of a code.
    #[serde(default = "default_digits")]
    pub digits: u32,
    /// Seconds a code is valid.
    #[serde(default = "default_period")]
    pub period: u32,
    /// Keys this version does not know.
    #[serde(flatten)]
    pub extra: toml::Table,
}

/// The code for one moment.
pub struct TotpCode {
    /// The digits to type.
    pub code: String,
    /// Seconds until the next code.
    pub remaining_seconds: u32,
}

fn default_digits() -> u32 {
    6
}

fn default_period() -> u32 {
    30
}

impl Totp {
    /// Reads an `otpauth://totp/...` URI or a typed Base32 secret.
    pub fn parse(input: &str) -> Result<Self, VaultError> {
        let input = input.trim();
        let mut totp = Self {
            secret: String::new(),
            issuer: String::new(),
            account: String::new(),
            algorithm: TotpAlgorithm::Sha1,
            digits: default_digits(),
            period: default_period(),
            extra: toml::Table::new(),
        };
        if input
            .get(..10)
            .is_some_and(|p| p.eq_ignore_ascii_case("otpauth://"))
        {
            totp.read_uri(input)?;
        } else {
            totp.secret = input.to_owned();
        }
        totp.secret = totp
            .secret
            .chars()
            .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '='))
            .map(|c| c.to_ascii_uppercase())
            .collect();
        totp.validate()?;
        Ok(totp)
    }

    /// An entry from another program's export.
    pub(crate) fn imported(
        secret: &str,
        issuer: &str,
        account: &str,
        algorithm: Option<&str>,
        digits: Option<u32>,
        period: Option<u32>,
    ) -> Result<Self, VaultError> {
        let mut totp = Self::parse(secret)?;
        totp.issuer = issuer.trim().to_owned();
        totp.account = account.trim().to_owned();
        if let Some(name) = algorithm {
            totp.algorithm = TotpAlgorithm::from_name(name)?;
        }
        totp.digits = digits.unwrap_or(totp.digits);
        totp.period = period.unwrap_or(totp.period);
        totp.validate()?;
        Ok(totp)
    }

    fn read_uri(&mut self, input: &str) -> Result<(), VaultError> {
        let url = url::Url::parse(input).map_err(|_| VaultError::InvalidTotp)?;
        if !url
            .host_str()
            .is_some_and(|host| host.eq_ignore_ascii_case("totp"))
        {
            return Err(VaultError::InvalidTotp);
        }
        let label = percent_decode(url.path().trim_start_matches('/'));
        match label.split_once(':') {
            Some((issuer, account)) => {
                self.issuer = issuer.trim().to_owned();
                self.account = account.trim().to_owned();
            }
            None => self.account = label,
        }
        for (name, value) in url.query_pairs() {
            match name.as_ref() {
                "secret" => self.secret = value.into_owned(),
                "issuer" => self.issuer = value.into_owned(),
                "digits" => self.digits = value.parse().map_err(|_| VaultError::InvalidTotp)?,
                "period" => self.period = value.parse().map_err(|_| VaultError::InvalidTotp)?,
                "algorithm" => self.algorithm = TotpAlgorithm::from_name(&value)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), VaultError> {
        let usable = decode_base32(&self.secret).is_some_and(|key| !key.is_empty())
            && (6..=10).contains(&self.digits)
            && (1..=3600).contains(&self.period);
        if usable {
            Ok(())
        } else {
            Err(VaultError::InvalidTotp)
        }
    }

    /// The code at `unix_seconds`.
    pub fn code_at(&self, unix_seconds: u64) -> Result<TotpCode, VaultError> {
        self.validate()?;
        let key = decode_base32(&self.secret).ok_or(VaultError::InvalidTotp)?;
        let period = u64::from(self.period);
        let counter = (unix_seconds / period).to_be_bytes();
        macro_rules! sign {
            ($hash:ty) => {{
                let mut mac =
                    Hmac::<$hash>::new_from_slice(&key).map_err(|_| VaultError::InvalidTotp)?;
                mac.update(&counter);
                mac.finalize().into_bytes().to_vec()
            }};
        }
        let digest = match self.algorithm {
            TotpAlgorithm::Sha1 => sign!(sha1::Sha1),
            TotpAlgorithm::Sha256 => sign!(sha2::Sha256),
            TotpAlgorithm::Sha512 => sign!(sha2::Sha512),
        };
        let offset = usize::from(digest[digest.len() - 1] & 0x0f);
        let mut word = [0u8; 4];
        word.copy_from_slice(&digest[offset..offset + 4]);
        let value = u64::from(u32::from_be_bytes(word) & 0x7fff_ffff);
        let code = format!(
            "{:0width$}",
            value % 10u64.pow(self.digits),
            width = self.digits as usize
        );
        Ok(TotpCode {
            code,
            remaining_seconds: self.period - (unix_seconds % period) as u32,
        })
    }
}

fn percent_decode(text: &str) -> String {
    // `form_urlencoded` decodes percent escapes; `+` is literal in a path, so protect it.
    let protected = text
        .replace('+', "%2B")
        .replace('&', "%26")
        .replace('=', "%3D");
    url::form_urlencoded::parse(protected.as_bytes())
        .next()
        .map(|(decoded, _)| decoded.into_owned())
        .unwrap_or_default()
}

fn decode_base32(text: &str) -> Option<Zeroizing<Vec<u8>>> {
    let mut bytes = Zeroizing::new(Vec::with_capacity(text.len() * 5 / 8));
    let (mut buffer, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'2'..=b'7' => c - b'2' + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | u32::from(value);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
        }
    }
    Some(bytes)
}
