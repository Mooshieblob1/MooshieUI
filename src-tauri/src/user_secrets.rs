//! Per-account third-party credentials, encrypted at rest.
//!
//! Sibling to [`crate::user_prefs`]: both live under `{app_data}/users/`, but
//! this module suffixes each directory with a hash of the raw username (see
//! `sanitize_username` below) to keep lookalike accounts such as `bob` and
//! `b.o.b` from colliding, and the payload here is a credential that belongs
//! to the account holder rather than to the instance owner.
//!
//! This exists because a hosted MooshieUI serves several people from one
//! process. NovelAI's terms of service do not allow several humans to share
//! one key, so each account brings its own and the server never mixes them.
//!
//! Data stored at `{app_data_dir}/users/{sanitized}-{32hex}/secrets.json`,
//! where `{sanitized}-{32hex}` is `sanitize_username`'s output: the username
//! filtered to alphanumerics/`_`/`-`, suffixed with the first 32 hex
//! characters (128 bits) of the SHA-256 of the lowercased raw username.
//! Directories written before that used an 8-hex suffix; see
//! `migrate_legacy_in` for how they are carried over.
//!
//! **Threat model.** The master key lives on the same host as the ciphertext,
//! so this is obfuscation-grade against a full host compromise, not a vault.
//! What it does buy: a leaked backup, a PVC snapshot, or a stray `cat` of the
//! data directory does not hand over anybody's NovelAI token. Point
//! `MOOSHIEUI_SECRET_KEY` at a Kubernetes Secret to separate the two.

use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config;

/// One encrypted value: a per-write nonce and the ciphertext, both base64.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SealedValue {
    pub nonce: String,
    pub ct: String,
}

/// On-disk shape of `secrets.json`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SecretsFile {
    /// Schema version, so a later credential type can migrate this file
    /// rather than replace it.
    #[serde(default)]
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub novelai_api_key: Option<SealedValue>,
    /// Added in version 2, with the cloud voice and video providers. A
    /// version 1 file simply has none of these.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elevenlabs_api_key: Option<SealedValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fal_api_key: Option<SealedValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segmind_api_key: Option<SealedValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comfy_api_key: Option<SealedValue>,
}

/// Current `SecretsFile::version`, written on every save.
const SECRETS_VERSION: u32 = 2;

/// Which credential in `secrets.json`. Every one is the account holder's own,
/// billed to them by that provider, and never shared with another account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKey {
    NovelAi,
    ElevenLabs,
    Fal,
    Segmind,
    Comfy,
}

impl ProviderKey {
    pub const ALL: [ProviderKey; 5] = [
        ProviderKey::NovelAi,
        ProviderKey::ElevenLabs,
        ProviderKey::Fal,
        ProviderKey::Segmind,
        ProviderKey::Comfy,
    ];
}

impl SecretsFile {
    fn slot(&self, which: ProviderKey) -> &Option<SealedValue> {
        match which {
            ProviderKey::NovelAi => &self.novelai_api_key,
            ProviderKey::ElevenLabs => &self.elevenlabs_api_key,
            ProviderKey::Fal => &self.fal_api_key,
            ProviderKey::Segmind => &self.segmind_api_key,
            ProviderKey::Comfy => &self.comfy_api_key,
        }
    }

    fn slot_mut(&mut self, which: ProviderKey) -> &mut Option<SealedValue> {
        match which {
            ProviderKey::NovelAi => &mut self.novelai_api_key,
            ProviderKey::ElevenLabs => &mut self.elevenlabs_api_key,
            ProviderKey::Fal => &mut self.fal_api_key,
            ProviderKey::Segmind => &mut self.segmind_api_key,
            ProviderKey::Comfy => &mut self.comfy_api_key,
        }
    }
}

const NONCE_LEN: usize = 24;
const KEY_LEN: usize = 32;

// --- crypto -------------------------------------------------------------

/// Encrypt `plaintext` under `key`, binding it to `username` as additional
/// authenticated data.
///
/// The AAD is what stops a `secrets.json` copied into another account's
/// directory from decrypting: the tag covers the username, so the move is
/// detected as tampering rather than silently honoured.
fn seal_with_nonce(
    key: &[u8; KEY_LEN],
    username: &str,
    plaintext: &str,
    nonce: &[u8; NONCE_LEN],
) -> Result<Vec<u8>, String> {
    let cipher = XChaCha20Poly1305::new(Key::from_slice(key));
    cipher
        .encrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: plaintext.as_bytes(),
                aad: username.as_bytes(),
            },
        )
        .map_err(|_| "Failed to encrypt secret".to_string())
}

/// Decrypt a sealed value. Returns `None` for every failure mode -- wrong key,
/// wrong username, truncated nonce, flipped bit, non-UTF-8 plaintext -- because
/// the caller's only recovery is to ask the user for the key again, and none of
/// these cases should ever panic or surface as a hard error.
fn open(key: &[u8; KEY_LEN], username: &str, nonce: &[u8], ct: &[u8]) -> Option<String> {
    if nonce.len() != NONCE_LEN {
        return None;
    }
    let cipher = XChaCha20Poly1305::new(Key::from_slice(key));
    let plain = cipher
        .decrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: ct,
                aad: username.as_bytes(),
            },
        )
        .ok()?;
    String::from_utf8(plain).ok()
}

/// Fresh nonce bytes. Matches the `rand` 0.10 idiom already used by
/// `auth::generate_token`.
fn random_bytes<const N: usize>() -> [u8; N] {
    use rand::RngExt;
    let mut rng = rand::rng();
    let mut out = [0u8; N];
    for byte in out.iter_mut() {
        *byte = rng.random::<u8>();
    }
    out
}

// --- master key ---------------------------------------------------------

static MASTER_KEY: OnceLock<Option<[u8; KEY_LEN]>> = OnceLock::new();

/// Resolve the master key: `MOOSHIEUI_SECRET_KEY` first, then a file on disk.
///
/// The env var wins so a hosted deployment can keep the key in a Kubernetes
/// Secret instead of on the same volume as the ciphertext, where one snapshot
/// would otherwise carry both halves.
fn master_key() -> Option<[u8; KEY_LEN]> {
    *MASTER_KEY.get_or_init(|| {
        if let Ok(encoded) = std::env::var("MOOSHIEUI_SECRET_KEY") {
            let trimmed = encoded.trim();
            if !trimmed.is_empty() {
                match base64::engine::general_purpose::STANDARD.decode(trimmed) {
                    Ok(bytes) if bytes.len() == KEY_LEN => {
                        let mut key = [0u8; KEY_LEN];
                        key.copy_from_slice(&bytes);
                        log::info!("user_secrets: master key loaded from MOOSHIEUI_SECRET_KEY");
                        return Some(key);
                    }
                    _ => {
                        // Loud, because the fallback silently changes which key
                        // decrypts existing data. Better to say so once at
                        // startup than to report every stored key as missing.
                        log::error!(
                            "MOOSHIEUI_SECRET_KEY is set but is not base64 of {KEY_LEN} bytes; \
                             falling back to the on-disk key file"
                        );
                    }
                }
            }
        }
        load_or_create_key_file()
    })
}

fn key_file_path() -> Option<PathBuf> {
    config::app_data_dir().map(|d| d.join("secrets.key"))
}

fn load_or_create_key_file() -> Option<[u8; KEY_LEN]> {
    let path = key_file_path()?;
    if let Ok(bytes) = std::fs::read(&path) {
        if bytes.len() == KEY_LEN {
            let mut key = [0u8; KEY_LEN];
            key.copy_from_slice(&bytes);
            return Some(key);
        }
        log::error!(
            "user_secrets: {:?} is {} bytes, expected {KEY_LEN}; refusing to overwrite it",
            path,
            bytes.len()
        );
        return None;
    }

    let key: [u8; KEY_LEN] = random_bytes();
    if let Some(parent) = path.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            log::error!("user_secrets: cannot create {parent:?}: {e}");
            return None;
        }
    }
    // create_new so two processes racing on first start cannot each write a
    // key and leave the loser's stored secrets undecryptable.
    match secure_create_options()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(mut f) => {
            if let Err(e) = f.write_all(&key) {
                log::error!("user_secrets: cannot write {path:?}: {e}");
                return None;
            }
            restrict_permissions(&path);
            log::info!("user_secrets: generated a new master key at {path:?}");
            Some(key)
        }
        Err(_) => {
            // Lost the race, or it appeared between the read and the create.
            let bytes = std::fs::read(&path).ok()?;
            if bytes.len() != KEY_LEN {
                return None;
            }
            let mut key = [0u8; KEY_LEN];
            key.copy_from_slice(&bytes);
            Some(key)
        }
    }
}

#[cfg(unix)]
fn restrict_permissions(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
        log::warn!("user_secrets: cannot chmod {path:?}: {e}");
    }
}

/// Windows has no mode bits to set; the file inherits the data directory's ACL.
#[cfg(not(unix))]
fn restrict_permissions(_path: &std::path::Path) {}

/// `OpenOptions` that create a new file at mode 0600 on Unix, so there is no
/// window between file creation and a later `chmod` in which the file is
/// world-readable. Windows has no mode bits; the file inherits the data
/// directory's ACL, same as `restrict_permissions` above.
#[cfg(unix)]
fn secure_create_options() -> std::fs::OpenOptions {
    use std::os::unix::fs::OpenOptionsExt;
    let mut opts = std::fs::OpenOptions::new();
    opts.mode(0o600);
    opts
}

#[cfg(not(unix))]
fn secure_create_options() -> std::fs::OpenOptions {
    std::fs::OpenOptions::new()
}

/// A sibling temp path derived from `path`'s own file name, plus this
/// process's id and a random UUID, so a concurrent save (this account
/// saving twice at once, or another account entirely) cannot collide with it.
fn tmp_path_for(path: &std::path::Path) -> PathBuf {
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "secrets.json".to_string());
    path.with_file_name(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        uuid::Uuid::new_v4()
    ))
}

// --- storage ------------------------------------------------------------

/// Strip everything that could escape the users directory, then disambiguate.
///
/// The character filter (alphanumerics, `_` and `-` only) is the same
/// traversal guard [`crate::user_prefs`] uses: `.` and `/` are dropped
/// outright, so `../../etc/passwd` collapses to the harmless `etcpasswd`.
///
/// Unlike `user_prefs`, that filtered string is not used as the path segment
/// on its own. Account creation (`crate::auth::create_account_ex`) only
/// lowercases a username; it does not restrict its character set. That means
/// two distinct accounts, e.g. `bob` and `b.o.b`, both filter down to `bob`
/// and would otherwise collide on the same `secrets.json`, silently
/// clobbering each other's stored key. To keep lookalikes apart, the filtered
/// string is suffixed with `-` and the first 32 hex characters (128 bits) of
/// the SHA-256 of the *lowercased raw* username (matching how `auth` stores
/// it, not the filtered form), giving each raw username its own directory.
///
/// The suffix has to be long enough that nobody can *search* for a lookalike:
/// with the old 32-bit suffix, a moderator could brute-force a username that
/// filters to the victim's and shares its suffix in minutes, then overwrite or
/// delete the victim's `secrets.json` through their own account.
pub(crate) fn sanitize_username(username: &str) -> Option<String> {
    user_dir_name(username, SUFFIX_HEX)
}

/// Hex characters of the username digest in a directory name: 128 bits.
const SUFFIX_HEX: usize = 32;

/// The suffix length directories were created with before, kept only so they
/// can be found and migrated.
const LEGACY_SUFFIX_HEX: usize = 8;

fn user_dir_name(username: &str, suffix_hex: usize) -> Option<String> {
    // Auth treats ASCII case variants as one account, including deletions.
    // Normalize the directory too so this holds on case-sensitive filesystems.
    let username = username.to_ascii_lowercase();
    let safe: String = username
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if safe.is_empty() {
        return None;
    }
    let digest = Sha256::digest(username.as_bytes());
    let suffix = hex::encode(digest);
    Some(format!("{safe}-{}", &suffix[..suffix_hex]))
}

/// The storage layer takes its root directory and master key as parameters
/// rather than reaching for `app_data_dir()` and `master_key()` itself. That
/// keeps it testable against a scratch directory: no environment variables, no
/// `OnceLock` to poison, and no chance of a test writing into the developer's
/// real data directory. The public wrappers below supply the real values.
fn secrets_path_in(root: &std::path::Path, username: &str) -> Option<PathBuf> {
    let safe = sanitize_username(username)?;
    Some(root.join("users").join(safe).join("secrets.json"))
}

/// Where this username's secrets lived under the old 32-bit suffix. Another
/// account can share this path, so nothing here is trusted until
/// [`sealed_for`] says it was written for this exact username.
fn legacy_secrets_path_in(root: &std::path::Path, username: &str) -> Option<PathBuf> {
    let safe = user_dir_name(username, LEGACY_SUFFIX_HEX)?;
    Some(root.join("users").join(safe).join("secrets.json"))
}

fn read_file(path: &std::path::Path) -> Option<SecretsFile> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn load_file_in(root: &std::path::Path, username: &str) -> Option<SecretsFile> {
    read_file(&secrets_path_in(root, username)?)
}

/// Decrypt one stored key with `username` as the AAD.
fn open_key(
    file: &SecretsFile,
    master: &[u8; KEY_LEN],
    username: &str,
    which: ProviderKey,
) -> Option<String> {
    let sealed = file.slot(which).as_ref()?;
    let nonce = base64::engine::general_purpose::STANDARD
        .decode(&sealed.nonce)
        .ok()?;
    let ct = base64::engine::general_purpose::STANDARD
        .decode(&sealed.ct)
        .ok()?;
    open(master, &username.to_ascii_lowercase(), &nonce, &ct)
}

/// Whether `file` was written for exactly `username`. The AAD binds every
/// sealed value to the lowercased username, so a file that opens was saved by
/// this account and not by a lookalike that happens to share its directory.
/// A file with nothing sealed in it proves nothing and counts as foreign.
fn sealed_for(file: &SecretsFile, master: &[u8; KEY_LEN], username: &str) -> bool {
    ProviderKey::ALL
        .iter()
        .any(|&which| open_key(file, master, username, which).is_some())
}

/// Carry a pre-128-bit secrets file over to this username's new directory.
///
/// Only a file that [`sealed_for`] proves belongs to `username` moves; one
/// sealed for a colliding lookalike stays where it is, untouched. Nothing
/// happens once the new file exists. The old directory is removed if that
/// leaves it empty. Every failure is ignored: the worst case is that the user
/// is asked for the key again, exactly as for any unreadable file.
fn migrate_legacy_in(root: &std::path::Path, master: &[u8; KEY_LEN], username: &str) {
    let (Some(new_path), Some(old_path)) = (
        secrets_path_in(root, username),
        legacy_secrets_path_in(root, username),
    ) else {
        return;
    };
    if new_path.exists() || !old_path.exists() {
        return;
    }
    let Some(file) = read_file(&old_path) else {
        return;
    };
    if !sealed_for(&file, master, username) {
        return;
    }
    if let Some(parent) = new_path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    if std::fs::rename(&old_path, &new_path).is_ok() {
        if let Some(old_dir) = old_path.parent() {
            // Non-recursive: only succeeds when nothing else is in there.
            let _ = std::fs::remove_dir(old_dir);
        }
    }
}

fn load_key_in(
    root: &std::path::Path,
    master: &[u8; KEY_LEN],
    username: &str,
    which: ProviderKey,
) -> Option<String> {
    migrate_legacy_in(root, master, username);
    open_key(&load_file_in(root, username)?, master, username, which)
}

#[cfg(test)]
fn load_nai_key_in(
    root: &std::path::Path,
    master: &[u8; KEY_LEN],
    username: &str,
) -> Option<String> {
    load_key_in(root, master, username, ProviderKey::NovelAi)
}

#[cfg(test)]
fn save_nai_key_in(
    root: &std::path::Path,
    master: &[u8; KEY_LEN],
    username: &str,
    api_key: Option<&str>,
) -> Result<(), String> {
    save_key_in(root, master, username, ProviderKey::NovelAi, api_key)
}

/// Store or clear one key, leaving every other key in the file as it was.
fn save_key_in(
    root: &std::path::Path,
    master: &[u8; KEY_LEN],
    username: &str,
    which: ProviderKey,
    api_key: Option<&str>,
) -> Result<(), String> {
    // Reading a key from an environment variable is for the instance owner,
    // whose keys live in config. On a hosted server the environment is the
    // host's, so an account naming a variable would spend, or leak to a
    // provider, a secret that is not theirs.
    if api_key.is_some_and(crate::key_source::is_env_ref) {
        return Err(
            "Only the instance owner can read keys from environment variables. \
                    Paste your own key instead."
                .to_string(),
        );
    }
    // First, so a clear really clears: a legacy file left in place would still
    // hold the key the user just asked to remove.
    migrate_legacy_in(root, master, username);
    let path = secrets_path_in(root, username).ok_or_else(|| "Invalid username".to_string())?;
    let mut file = load_file_in(root, username).unwrap_or_default();
    file.version = SECRETS_VERSION;

    // An all-whitespace key clears rather than stores: the UI's "clear" action
    // is an empty text field, and a key of spaces would otherwise be saved and
    // then rejected by NovelAiClient on every generation.
    match api_key.map(str::trim).filter(|s| !s.is_empty()) {
        Some(plaintext) => {
            let nonce: [u8; NONCE_LEN] = random_bytes();
            let ct = seal_with_nonce(master, &username.to_ascii_lowercase(), plaintext, &nonce)?;
            *file.slot_mut(which) = Some(SealedValue {
                nonce: base64::engine::general_purpose::STANDARD.encode(nonce),
                ct: base64::engine::general_purpose::STANDARD.encode(&ct),
            });
        }
        None => *file.slot_mut(which) = None,
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(&file).map_err(|e| e.to_string())?;

    // Write to a sibling temp file, fsync it, then rename it over `path`,
    // rather than std::fs::write()'s truncate-in-place. A crash or a full
    // disk mid-write would otherwise leave a truncated secrets.json, which
    // load_file_in(...).unwrap_or_default() above would silently treat as an
    // empty file, so the next save would replace the user's stored key
    // instead of preserving it. Same-directory rename is atomic on both Unix
    // and Windows (Rust's fs::rename uses MoveFileEx with
    // MOVEFILE_REPLACE_EXISTING there). The temp file is created at mode 0600
    // so there is no unprotected window at all: the rename carries that mode
    // across.
    let tmp_path = tmp_path_for(&path);
    let mut f = secure_create_options()
        .write(true)
        .create_new(true)
        .open(&tmp_path)
        .map_err(|e| e.to_string())?;
    let write_result: Result<(), String> = (|| {
        f.write_all(&bytes).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        drop(f);
        std::fs::rename(&tmp_path, &path).map_err(|e| e.to_string())?;
        Ok(())
    })();
    if write_result.is_err() {
        // Best-effort: a crash before this point already left nothing behind
        // to clean up, and a failure here is not worth surfacing over the
        // original error.
        let _ = std::fs::remove_file(&tmp_path);
    }
    write_result?;
    restrict_permissions(&path);
    Ok(())
}

/// Remove this account's secrets. A legacy (32-bit suffix) file is removed
/// too, but only when `master` is available to prove it was sealed for this
/// username: that path may belong to a lookalike account instead.
fn delete_all_in(
    root: &std::path::Path,
    master: Option<&[u8; KEY_LEN]>,
    username: &str,
) -> Result<(), String> {
    let path = match secrets_path_in(root, username) {
        Some(p) => p,
        None => return Ok(()),
    };
    let remove = |path: &std::path::Path| match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    };
    remove(&path)?;
    if let (Some(master), Some(legacy)) = (master, legacy_secrets_path_in(root, username)) {
        if read_file(&legacy).is_some_and(|file| sealed_for(&file, master, username)) {
            remove(&legacy)?;
            if let Some(dir) = legacy.parent() {
                let _ = std::fs::remove_dir(dir);
            }
        }
    }
    Ok(())
}

// --- public API ---------------------------------------------------------

/// Read this account's NovelAI key, or `None` if it has never set one.
///
/// A missing file, an unreadable file, a corrupt blob and a master key that no
/// longer decrypts all answer the same way, because the recovery is the same:
/// prompt for the key again.
pub fn load_nai_key(username: &str) -> Option<String> {
    load_key(username, ProviderKey::NovelAi)
}

/// Store or clear this account's NovelAI key. `None` (or an all-whitespace
/// string) clears it.
pub fn save_nai_key(username: &str, api_key: Option<&str>) -> Result<(), String> {
    save_key(username, ProviderKey::NovelAi, api_key)
}

/// Read one of this account's provider keys, or `None` if it has none. Same
/// failure semantics as [`load_nai_key`].
pub fn load_key(username: &str, which: ProviderKey) -> Option<String> {
    let root = config::app_data_dir()?;
    let master = master_key()?;
    load_key_in(&root, &master, username, which)
}

/// Store or clear one of this account's provider keys. `None` (or an
/// all-whitespace string) clears it. Other keys in the file are kept.
pub fn save_key(username: &str, which: ProviderKey, api_key: Option<&str>) -> Result<(), String> {
    let root = config::app_data_dir()
        .ok_or_else(|| "Cannot locate the server data directory.".to_string())?;
    let master = master_key().ok_or_else(|| {
        "Cannot access the secret store. Check the server data directory.".to_string()
    })?;
    save_key_in(&root, &master, username, which, api_key)
}

/// Whether this account has a usable key for `which` (decrypts, like
/// [`has_nai_key`]).
pub fn has_key(username: &str, which: ProviderKey) -> bool {
    load_key(username, which).is_some()
}

/// Whether this account has a usable NovelAI key.
///
/// Decrypts rather than checking for the field's presence, so a blob left
/// undecryptable by a rotated master key reports honestly as "no key" instead
/// of enabling a UI that would then fail on every generation.
pub fn has_nai_key(username: &str) -> bool {
    load_nai_key(username).is_some()
}

/// Remove every stored secret for an account. Called when the account is
/// deleted. A missing file is success.
pub fn delete_all(username: &str) -> Result<(), String> {
    let root = match config::app_data_dir() {
        Some(r) => r,
        None => return Ok(()),
    };
    delete_all_in(&root, master_key().as_ref(), username)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 32] = [7u8; 32];
    const NONCE: [u8; 24] = [3u8; 24];

    #[test]
    fn seal_and_open_round_trip() {
        let ct = seal_with_nonce(&KEY, "alice", "pst-secret-token", &NONCE).unwrap();
        let out = open(&KEY, "alice", &NONCE, &ct);
        assert_eq!(out.as_deref(), Some("pst-secret-token"));
    }

    #[test]
    fn a_blob_sealed_for_one_user_does_not_open_as_another() {
        // The username is the AAD, so a secrets.json copied into another
        // user's directory must fail authentication rather than decrypt.
        let ct = seal_with_nonce(&KEY, "alice", "pst-secret-token", &NONCE).unwrap();
        assert!(open(&KEY, "bob", &NONCE, &ct).is_none());
    }

    #[test]
    fn a_wrong_master_key_does_not_open() {
        let ct = seal_with_nonce(&KEY, "alice", "pst-secret-token", &NONCE).unwrap();
        assert!(open(&[9u8; 32], "alice", &NONCE, &ct).is_none());
    }

    #[test]
    fn a_corrupt_ciphertext_returns_none_instead_of_panicking() {
        let mut ct = seal_with_nonce(&KEY, "alice", "pst-secret-token", &NONCE).unwrap();
        let last = ct.len() - 1;
        ct[last] ^= 0xff;
        assert!(open(&KEY, "alice", &NONCE, &ct).is_none());
    }

    #[test]
    fn a_short_nonce_returns_none_instead_of_panicking() {
        let ct = seal_with_nonce(&KEY, "alice", "pst-secret-token", &NONCE).unwrap();
        assert!(open(&KEY, "alice", &[3u8; 5], &ct).is_none());
    }

    #[test]
    fn sanitize_strips_path_traversal() {
        // Dots and slashes are filtered out entirely, so a crafted username
        // collapses to a harmless directory name with a hash suffix; none of
        // that can reintroduce a separator, a dot, or a drive-letter colon.
        let result = sanitize_username("../../etc/passwd").unwrap();
        assert!(result.starts_with("etcpasswd-"));
        assert!(!result.contains('/'));
        assert!(!result.contains('\\'));
        assert!(!result.contains('.'));
        assert!(!result.contains(':'));

        // A username that filters to nothing is still rejected outright,
        // not stored under a bare hash.
        assert_eq!(sanitize_username("..").as_deref(), None);
        assert_eq!(sanitize_username("../").as_deref(), None);
        assert_eq!(sanitize_username("").as_deref(), None);
    }

    #[test]
    fn sanitize_keeps_ordinary_and_reserved_names() {
        for name in ["alice", "_admin", "bob-2"] {
            let result = sanitize_username(name).unwrap();
            assert!(result.starts_with(&format!("{name}-")));
            // 32 hex characters (128 bits) after the filtered name and its
            // separator: long enough that a lookalike cannot be searched for.
            let suffix = &result[name.len() + 1..];
            assert_eq!(suffix.len(), 32);
            assert!(suffix.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(!result.contains('/'));
            assert!(!result.contains('\\'));
            assert!(!result.contains(':'));
        }
    }

    /// A unique scratch directory. Deliberately does NOT use `app_data_dir()`
    /// or any env var, so these tests stay parallel-safe and never touch the
    /// developer's real data directory.
    fn scratch(tag: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("mooshie-secrets-{tag}-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_key_survives_a_save_and_load() {
        let root = scratch("save-load");
        save_nai_key_in(&root, &KEY, "alice", Some("pst-secret-token")).unwrap();
        assert_eq!(
            load_nai_key_in(&root, &KEY, "alice").as_deref(),
            Some("pst-secret-token")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_account_cannot_name_an_environment_variable() {
        let root = scratch("env-ref");
        save_nai_key_in(&root, &KEY, "alice", Some("pst-own")).unwrap();
        for which in ProviderKey::ALL {
            let err = save_key_in(&root, &KEY, "alice", which, Some("env:FAL_KEY")).unwrap_err();
            assert!(err.contains("instance owner"), "{err}");
        }
        // The refused save left the stored key alone.
        assert_eq!(
            load_nai_key_in(&root, &KEY, "alice").as_deref(),
            Some("pst-own")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn username_case_matches_auth_for_storage_and_deletion() {
        let root = scratch("case-normalization");
        assert_eq!(
            secrets_path_in(&root, "Alice"),
            secrets_path_in(&root, "alice")
        );
        save_nai_key_in(&root, &KEY, "Alice", Some("alice-token")).unwrap();
        assert_eq!(
            load_nai_key_in(&root, &KEY, "ALICE").as_deref(),
            Some("alice-token")
        );
        delete_all_in(&root, Some(&KEY), "aLiCe").unwrap();
        assert!(!secrets_path_in(&root, "alice").unwrap().exists());
        assert!(load_nai_key_in(&root, &KEY, "alice").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn saved_secret_files_are_readable_only_by_the_owner() {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("permissions");
        for token in ["initial-token", "replacement-token"] {
            save_nai_key_in(&root, &KEY, "alice", Some(token)).unwrap();
            let metadata = std::fs::metadata(secrets_path_in(&root, "alice").unwrap()).unwrap();
            assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn saving_none_clears_a_stored_key() {
        let root = scratch("clear");
        save_nai_key_in(&root, &KEY, "alice", Some("pst-secret-token")).unwrap();
        save_nai_key_in(&root, &KEY, "alice", None).unwrap();
        assert!(load_nai_key_in(&root, &KEY, "alice").is_none());
        // The file itself remains, so a later credential type can be added
        // without recreating it; only the NovelAI entry is gone.
        assert!(secrets_path_in(&root, "alice").unwrap().exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_all_whitespace_key_clears_rather_than_stores() {
        let root = scratch("blank");
        save_nai_key_in(&root, &KEY, "alice", Some("pst-secret-token")).unwrap();
        save_nai_key_in(&root, &KEY, "alice", Some("   ")).unwrap();
        assert!(load_nai_key_in(&root, &KEY, "alice").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_user_who_never_saved_anything_has_no_key() {
        let root = scratch("missing");
        assert!(load_nai_key_in(&root, &KEY, "nobody").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn deleting_removes_the_file_and_a_second_delete_succeeds() {
        let root = scratch("delete");
        save_nai_key_in(&root, &KEY, "alice", Some("pst-secret-token")).unwrap();
        let path = secrets_path_in(&root, "alice").unwrap();
        assert!(path.exists());
        delete_all_in(&root, Some(&KEY), "alice").unwrap();
        assert!(!path.exists());
        // Deleting an account that never had a key is not an error.
        delete_all_in(&root, Some(&KEY), "alice").unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_stored_file_round_trips_through_serde() {
        let file = SecretsFile {
            version: 1,
            novelai_api_key: Some(SealedValue {
                nonce: "AAAA".into(),
                ct: "BBBB".into(),
            }),
            ..Default::default()
        };
        let json = serde_json::to_string(&file).unwrap();
        let back: SecretsFile = serde_json::from_str(&json).unwrap();
        assert_eq!(back.version, 1);
        assert_eq!(back.novelai_api_key.unwrap().nonce, "AAAA");
    }

    #[test]
    fn two_usernames_that_filter_alike_get_different_paths() {
        let root = scratch("collide-paths");
        let bob = secrets_path_in(&root, "bob").unwrap();
        let b_o_b = secrets_path_in(&root, "b.o.b").unwrap();
        assert_ne!(bob, b_o_b);
        assert_eq!(secrets_path_in(&root, "bob").unwrap(), bob);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Write a secrets file the way the 32-bit-suffix build did, sealed for
    /// `sealed_for_user`, at `owner`'s legacy path.
    fn write_legacy(root: &std::path::Path, owner: &str, sealed_for_user: &str, token: &str) {
        let nonce: [u8; NONCE_LEN] = random_bytes();
        let ct = seal_with_nonce(&KEY, sealed_for_user, token, &nonce).unwrap();
        let file = SecretsFile {
            version: 1,
            novelai_api_key: Some(SealedValue {
                nonce: base64::engine::general_purpose::STANDARD.encode(nonce),
                ct: base64::engine::general_purpose::STANDARD.encode(&ct),
            }),
            ..Default::default()
        };
        let path = legacy_secrets_path_in(root, owner).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    }

    #[test]
    fn legacy_and_new_directories_differ_only_in_suffix_length() {
        let root = scratch("legacy-shape");
        let new = secrets_path_in(&root, "alice").unwrap();
        let old = legacy_secrets_path_in(&root, "alice").unwrap();
        assert_ne!(new, old);
        let new_dir = new.parent().unwrap().file_name().unwrap().to_string_lossy();
        let old_dir = old.parent().unwrap().file_name().unwrap().to_string_lossy();
        assert!(new_dir.starts_with(old_dir.as_ref()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_legacy_key_of_the_same_user_migrates_on_load() {
        let root = scratch("migrate-own");
        write_legacy(&root, "alice", "alice", "alice-legacy-token");
        let legacy = legacy_secrets_path_in(&root, "alice").unwrap();
        assert_eq!(
            load_nai_key_in(&root, &KEY, "Alice").as_deref(),
            Some("alice-legacy-token")
        );
        assert!(secrets_path_in(&root, "alice").unwrap().exists());
        assert!(!legacy.exists());
        // The emptied legacy directory goes with it.
        assert!(!legacy.parent().unwrap().exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn clearing_a_key_also_clears_its_legacy_copy() {
        let root = scratch("migrate-clear");
        write_legacy(&root, "alice", "alice", "alice-legacy-token");
        save_nai_key_in(&root, &KEY, "alice", None).unwrap();
        assert!(load_nai_key_in(&root, &KEY, "alice").is_none());
        assert!(!legacy_secrets_path_in(&root, "alice").unwrap().exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_colliding_lookalike_neither_migrates_nor_deletes_the_victims_legacy_file() {
        // Simulates a brute-forced 32-bit collision: the file at "mallory"'s
        // legacy path was sealed for someone else (the victim).
        let root = scratch("migrate-foreign");
        write_legacy(&root, "mallory", "victim", "victims-token");
        let legacy = legacy_secrets_path_in(&root, "mallory").unwrap();
        assert!(load_nai_key_in(&root, &KEY, "mallory").is_none());
        save_nai_key_in(&root, &KEY, "mallory", Some("mallorys-token")).unwrap();
        delete_all_in(&root, Some(&KEY), "mallory").unwrap();
        // Untouched, and still sealed for the victim.
        let file = read_file(&legacy).expect("the victim's file was removed");
        assert!(sealed_for(&file, &KEY, "victim"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn deleting_an_account_removes_its_verified_legacy_file() {
        let root = scratch("delete-legacy");
        write_legacy(&root, "alice", "alice", "alice-legacy-token");
        delete_all_in(&root, Some(&KEY), "alice").unwrap();
        assert!(!legacy_secrets_path_in(&root, "alice").unwrap().exists());
        assert!(load_nai_key_in(&root, &KEY, "alice").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_existing_new_file_wins_over_a_legacy_one() {
        let root = scratch("migrate-existing");
        save_nai_key_in(&root, &KEY, "alice", Some("current-token")).unwrap();
        write_legacy(&root, "alice", "alice", "stale-token");
        assert_eq!(
            load_nai_key_in(&root, &KEY, "alice").as_deref(),
            Some("current-token")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_key_stored_for_one_username_is_invisible_to_a_lookalike() {
        let root = scratch("collide-keys");
        save_nai_key_in(&root, &KEY, "bob", Some("bobs-secret-token")).unwrap();
        // A lookalike account cannot decrypt bob's stored key...
        assert!(load_nai_key_in(&root, &KEY, "b.o.b").is_none());
        // ...and, crucially, saving its own key must not clobber bob's: if
        // both usernames sanitized to the same path, this save would
        // overwrite the file bob's key lives in.
        save_nai_key_in(&root, &KEY, "b.o.b", Some("lookalikes-own-token")).unwrap();
        assert_eq!(
            load_nai_key_in(&root, &KEY, "bob").as_deref(),
            Some("bobs-secret-token")
        );
        assert_eq!(
            load_nai_key_in(&root, &KEY, "b.o.b").as_deref(),
            Some("lookalikes-own-token")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn each_provider_key_round_trips_on_its_own() {
        let root = scratch("providers-round-trip");
        for (i, which) in ProviderKey::ALL.iter().enumerate() {
            let token = format!("token-{i}");
            save_key_in(&root, &KEY, "alice", *which, Some(&token)).unwrap();
        }
        for (i, which) in ProviderKey::ALL.iter().enumerate() {
            assert_eq!(
                load_key_in(&root, &KEY, "alice", *which),
                Some(format!("token-{i}"))
            );
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn clearing_one_provider_key_keeps_the_others() {
        let root = scratch("providers-clear-one");
        save_nai_key_in(&root, &KEY, "alice", Some("nai-token")).unwrap();
        save_key_in(&root, &KEY, "alice", ProviderKey::Fal, Some("fal-token")).unwrap();
        save_key_in(
            &root,
            &KEY,
            "alice",
            ProviderKey::ElevenLabs,
            Some("xi-token"),
        )
        .unwrap();
        save_key_in(&root, &KEY, "alice", ProviderKey::Fal, None).unwrap();
        assert!(load_key_in(&root, &KEY, "alice", ProviderKey::Fal).is_none());
        assert_eq!(
            load_nai_key_in(&root, &KEY, "alice").as_deref(),
            Some("nai-token")
        );
        assert_eq!(
            load_key_in(&root, &KEY, "alice", ProviderKey::ElevenLabs).as_deref(),
            Some("xi-token")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_version_1_file_still_loads_and_upgrades_on_save() {
        let root = scratch("providers-v1");
        // A file as the NovelAI-only build wrote it: version 1, one field.
        let nonce: [u8; NONCE_LEN] = random_bytes();
        let ct = seal_with_nonce(&KEY, "alice", "nai-v1-token", &nonce).unwrap();
        let v1 = serde_json::json!({
            "version": 1,
            "novelai_api_key": {
                "nonce": base64::engine::general_purpose::STANDARD.encode(nonce),
                "ct": base64::engine::general_purpose::STANDARD.encode(&ct),
            }
        });
        let path = secrets_path_in(&root, "alice").unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_vec(&v1).unwrap()).unwrap();

        assert_eq!(
            load_nai_key_in(&root, &KEY, "alice").as_deref(),
            Some("nai-v1-token")
        );
        assert!(load_key_in(&root, &KEY, "alice", ProviderKey::Segmind).is_none());

        save_key_in(&root, &KEY, "alice", ProviderKey::Segmind, Some("sg-token")).unwrap();
        let file = load_file_in(&root, "alice").unwrap();
        assert_eq!(file.version, SECRETS_VERSION);
        assert_eq!(
            load_nai_key_in(&root, &KEY, "alice").as_deref(),
            Some("nai-v1-token")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_legacy_file_holding_only_a_cloud_key_still_migrates() {
        let root = scratch("migrate-cloud-only");
        let nonce: [u8; NONCE_LEN] = random_bytes();
        let ct = seal_with_nonce(&KEY, "alice", "fal-legacy", &nonce).unwrap();
        let file = SecretsFile {
            version: 2,
            fal_api_key: Some(SealedValue {
                nonce: base64::engine::general_purpose::STANDARD.encode(nonce),
                ct: base64::engine::general_purpose::STANDARD.encode(&ct),
            }),
            ..Default::default()
        };
        let legacy = legacy_secrets_path_in(&root, "alice").unwrap();
        std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        std::fs::write(&legacy, serde_json::to_vec(&file).unwrap()).unwrap();
        assert_eq!(
            load_key_in(&root, &KEY, "alice", ProviderKey::Fal).as_deref(),
            Some("fal-legacy")
        );
        assert!(!legacy.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
