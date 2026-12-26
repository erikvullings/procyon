# Cryptomator vault format 8, as Procyon reads and writes it (task 0535)

Summary of docs.cryptomator.org ("Vault format", "Architecture") and cryptolib `develop`, read
2026-12-26. Cipher combination `SIV_GCM` only; `SIV_CTRMAC` vaults are refused.

## Keys
- Two 256-bit masterkeys, `encKey` and `macKey`. "Raw key" = `encKey || macKey`.
- `masterkey.cryptomator` (JSON): `version` (999, legacy), `scryptSalt`, `scryptCostParam`
  (default 32768), `scryptBlockSize` (8), `primaryMasterKey`, `hmacMasterKey`, `versionMac`.
  Byte fields are padded standard base64. The salt is 8 random bytes.
- KEK = scrypt(NFC passphrase, salt, N, r, p=1, 32). The two masterkeys are wrapped with AES key
  wrap (RFC 3394). `versionMac` = HMAC-SHA256(macKey, big-endian u32 version).

## Vault configuration
`vault.cryptomator` is a JWT: header `{"kid":"masterkeyfile:masterkey.cryptomator","typ":"JWT",
"alg":"HS256"}` (HS384/HS512 allowed), payload `{"format":8,"shorteningThreshold":220,
"jti":uuid,"cipherCombo":"SIV_GCM"}`, signed with the raw key. Check the signature before trusting
any claim. `hub+…` key ids are not supported.

## Names and directories
- AES-SIV (RFC 5297) with the 64-byte key `macKey || encKey`.
- File name: `base64url(SIV(name, ad = [parent dir id]))` (padded) `+ ".c9r"`. The root directory id
  is the empty string, still passed as one (empty) associated data item.
- Directory path: `d/XX/Y…(30)` where `XXY… = base32(SHA1(SIV(dirId, ad = [])))`, with no associated
  data item at all.
- A file is the node `<name>.c9r`. A directory is a folder `<name>.c9r` holding `dir.c9r` (its id,
  a UUID). A symlink is a folder holding `symlink.c9r`. `dirid.c9r` inside a directory's content
  folder is an encrypted backup of its id (optional).
- Names whose `<name>.c9r` exceeds the threshold become a folder
  `base64url(SHA1(longName)).c9s` with `name.c9s` (the long name) and `contents.c9r`, `dir.c9r` or
  `symlink.c9r`.

## File content
- Header, 68 bytes: `nonce(12) || GCM(encKey, nonce, FF×8 || contentKey(32)) || tag(16)`, no AAD.
- Chunks: `nonce(12) || ciphertext(≤32768) || tag(16)`, AES-GCM with the content key, AAD =
  big-endian u64 chunk number (from 0) `||` header nonce.
- An empty file is a header alone or a header and one empty chunk (96 bytes). The reference writer
  also appends an empty chunk when the length is a multiple of 32768; readers must accept it.

## Recovery key
Cryptomator encodes the raw key plus 2 CRC32 bytes as 44 words from a word list that is part of the
GPL application. Procyon does not copy that list: its recovery key is the same 66 bytes in base32
groups, and only Procyon accepts it.
