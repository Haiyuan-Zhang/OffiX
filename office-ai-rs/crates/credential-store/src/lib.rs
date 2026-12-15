//! API-key / secret storage.
//!
//! Preferred backend is the OS keychain (macOS Keychain, Windows Credential
//! Manager, Secret Service on Linux). When no keychain is reachable (headless
//! CI, container, locked keychain) we fall back to an AES-GCM encrypted file
//! with a 0600 key file in the agent data directory. Plain-text keys are never
//! written to config files or logs.

use aes_gcm::aead::{Aead, KeyInit, OsRng};
use aes_gcm::{AeadCore, Aes256Gcm, Key, Nonce};
use anyhow::{anyhow, Context, Result};
use base64::Engine;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const SERVICE: &str = "officeai-local-agent";

/// Where a secret was stored, for diagnostics only (never the value).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Backend {
    Keychain,
    EncryptedFile,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecretInfo {
    pub name: String,
    pub backend: Backend,
}

pub struct CredentialStore {
    dir: PathBuf,
    /// Fallback cache so we do not hit the keychain for every request.
    cache: Mutex<BTreeMap<String, String>>,
    prefer_keychain: bool,
}

impl CredentialStore {
    pub fn new(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
        Ok(Self {
            dir,
            cache: Mutex::new(BTreeMap::new()),
            prefer_keychain: true,
        })
    }

    /// Used by tests to exercise the encrypted-file path deterministically.
    pub fn with_backend(dir: impl AsRef<Path>, backend: Backend) -> Result<Self> {
        let mut store = Self::new(dir)?;
        store.prefer_keychain = backend == Backend::Keychain;
        Ok(store)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn set(&self, name: &str, value: &str) -> Result<Backend> {
        if self.prefer_keychain && self.keychain_set(name, value).is_ok() {
            self.cache.lock().unwrap().insert(name.to_string(), value.to_string());
            return Ok(Backend::Keychain);
        }
        self.file_set(name, value)?;
        self.cache.lock().unwrap().insert(name.to_string(), value.to_string());
        Ok(Backend::EncryptedFile)
    }

    pub fn get(&self, name: &str) -> Result<Option<String>> {
        if let Some(v) = self.cache.lock().unwrap().get(name) {
            return Ok(Some(v.clone()));
        }
        if self.prefer_keychain {
            if let Ok(Some(v)) = self.keychain_get(name) {
                self.cache.lock().unwrap().insert(name.to_string(), v.clone());
                return Ok(Some(v));
            }
        }
        let v = self.file_get(name)?;
        if let Some(v) = &v {
            self.cache.lock().unwrap().insert(name.to_string(), v.clone());
        }
        Ok(v)
    }

    pub fn delete(&self, name: &str) -> Result<()> {
        self.cache.lock().unwrap().remove(name);
        let _ = self.keychain_delete(name);
        self.file_delete(name)
    }

    pub fn list(&self) -> Result<Vec<SecretInfo>> {
        let mut out = BTreeMap::<String, SecretInfo>::new();
        for (name, _) in self.file_entries()? {
            out.insert(
                name.clone(),
                SecretInfo {
                    name,
                    backend: Backend::EncryptedFile,
                },
            );
        }
        if let Ok(names) = self.keychain_list() {
            for name in names {
                out.insert(
                    name.clone(),
                    SecretInfo {
                        name,
                        backend: Backend::Keychain,
                    },
                );
            }
        }
        Ok(out.into_values().collect())
    }

    // ---- keychain backend -------------------------------------------------

    fn keychain_entry(name: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(SERVICE, name).map_err(|e| anyhow!("keyring unavailable: {e}"))
    }

    fn keychain_set(&self, name: &str, value: &str) -> Result<()> {
        Self::keychain_entry(name)?
            .set_password(value)
            .map_err(|e| anyhow!("keyring set failed: {e}"))
    }

    fn keychain_get(&self, name: &str) -> Result<Option<String>> {
        match Self::keychain_entry(name)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(anyhow!("keyring get failed: {e}")),
        }
    }

    fn keychain_delete(&self, name: &str) -> Result<()> {
        match Self::keychain_entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(anyhow!("keyring delete failed: {e}")),
        }
    }

    fn keychain_list(&self) -> Result<Vec<String>> {
        // keyring has no portable enumeration API; we keep our own index file.
        Ok(self
            .read_index()?
            .into_iter()
            .filter(|n| self.keychain_get(n).ok().flatten().is_some())
            .collect())
    }

    // ---- encrypted file backend -------------------------------------------

    fn key_path(&self) -> PathBuf {
        self.dir.join("credential.key")
    }

    fn store_path(&self) -> PathBuf {
        self.dir.join("credentials.enc")
    }

    fn index_path(&self) -> PathBuf {
        self.dir.join("credentials.index.json")
    }

    fn load_key(&self) -> Result<[u8; 32]> {
        let path = self.key_path();
        if path.exists() {
            let bytes = fs::read(&path)?;
            if bytes.len() != 32 {
                return Err(anyhow!("credential key has wrong length"));
            }
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            return Ok(key);
        }
        let mut key = [0u8; 32];
        rand::rng().fill_bytes(&mut key);
        fs::write(&path, key)?;
        restrict_permissions(&path)?;
        Ok(key)
    }

    fn cipher(&self) -> Result<Aes256Gcm> {
        let key = self.load_key()?;
        Ok(Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(&key)))
    }

    fn read_file_map(&self) -> Result<BTreeMap<String, String>> {
        let path = self.store_path();
        if !path.exists() {
            return Ok(BTreeMap::new());
        }
        let raw = fs::read_to_string(&path)?;
        let json: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
        let mut map = BTreeMap::new();
        if let Some(obj) = json.as_object() {
            for (k, v) in obj {
                if let Some(s) = v.as_str() {
                    map.insert(k.clone(), s.to_string());
                }
            }
        }
        Ok(map)
    }

    fn write_file_map(&self, map: &BTreeMap<String, String>) -> Result<()> {
        let json = serde_json::to_string_pretty(map)?;
        let path = self.store_path();
        let tmp = path.with_extension("enc.tmp");
        fs::write(&tmp, json)?;
        restrict_permissions(&tmp)?;
        fs::rename(&tmp, &path)?;
        Ok(())
    }

    fn file_entries(&self) -> Result<Vec<(String, ())>> {
        Ok(self
            .read_file_map()?
            .into_iter()
            .map(|(k, _)| (k, ()))
            .collect())
    }

    fn file_set(&self, name: &str, value: &str) -> Result<()> {
        let cipher = self.cipher()?;
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ct = cipher
            .encrypt(&nonce, value.as_bytes())
            .map_err(|_| anyhow!("encrypt failed"))?;
        let payload = format!(
            "{}:{}",
            base64::engine::general_purpose::STANDARD.encode(nonce),
            base64::engine::general_purpose::STANDARD.encode(ct)
        );
        let mut map = self.read_file_map()?;
        map.insert(name.to_string(), payload);
        self.write_file_map(&map)?;
        self.index_add(name)?;
        Ok(())
    }

    fn file_get(&self, name: &str) -> Result<Option<String>> {
        let map = self.read_file_map()?;
        let Some(payload) = map.get(name) else {
            return Ok(None);
        };
        let (nonce_b64, ct_b64) = payload
            .split_once(':')
            .ok_or_else(|| anyhow!("malformed credential payload"))?;
        let nonce_bytes = base64::engine::general_purpose::STANDARD
            .decode(nonce_b64)
            .context("decode nonce")?;
        let ct = base64::engine::general_purpose::STANDARD
            .decode(ct_b64)
            .context("decode ciphertext")?;
        let cipher = self.cipher()?;
        let nonce = Nonce::from_slice(&nonce_bytes);
        let pt = cipher
            .decrypt(nonce, ct.as_ref())
            .map_err(|_| anyhow!("decrypt failed (key changed?)"))?;
        Ok(Some(String::from_utf8(pt)?))
    }

    fn file_delete(&self, name: &str) -> Result<()> {
        let mut map = self.read_file_map()?;
        if map.remove(name).is_some() {
            self.write_file_map(&map)?;
        }
        let mut index = self.read_index()?;
        index.retain(|n| n != name);
        fs::write(self.index_path(), serde_json::to_string(&index)?)?;
        Ok(())
    }

    fn read_index(&self) -> Result<Vec<String>> {
        let path = self.index_path();
        if !path.exists() {
            return Ok(Vec::new());
        }
        Ok(serde_json::from_str(&fs::read_to_string(path)?).unwrap_or_default())
    }

    fn index_add(&self, name: &str) -> Result<()> {
        let mut index = self.read_index()?;
        if !index.iter().any(|n| n == name) {
            index.push(name.to_string());
        }
        fs::write(self.index_path(), serde_json::to_string(&index)?)?;
        Ok(())
    }
}

fn restrict_permissions(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(path)?.permissions();
        perms.set_mode(0o600);
        fs::set_permissions(path, perms)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_file_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let store = CredentialStore::with_backend(dir.path(), Backend::EncryptedFile).unwrap();
        store.set("provider.openai.key", "sk-secret").unwrap();
        assert_eq!(
            store.get("provider.openai.key").unwrap().as_deref(),
            Some("sk-secret")
        );
        let raw = fs::read_to_string(dir.path().join("credentials.enc")).unwrap();
        assert!(!raw.contains("sk-secret"), "secret must be encrypted at rest");
        store.delete("provider.openai.key").unwrap();
        assert!(store.get("provider.openai.key").unwrap().is_none());
    }
}