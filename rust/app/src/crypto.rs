//! Existing WebCrypto chat format: NFC / PBKDF2-SHA256 / AES-256-GCM.
use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, OsRng, rand_core::RngCore},
};
use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

pub const ITERATIONS: u32 = 600_000;
#[derive(Clone)]
pub struct SecretKey(Zeroizing<[u8; 32]>);
impl std::fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretKey([redacted])")
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Sealed {
    pub iv: String,
    pub data: String,
}
impl SecretKey {
    pub fn random() -> Self {
        let mut bytes = Zeroizing::new([0; 32]);
        OsRng.fill_bytes(bytes.as_mut());
        Self(bytes)
    }
    pub fn salt() -> String {
        let mut bytes = [0; 16];
        OsRng.fill_bytes(&mut bytes);
        STANDARD.encode(bytes)
    }
    pub fn from_base64(raw: &str) -> Result<Self> {
        let bytes = Zeroizing::new(
            STANDARD
                .decode(raw)
                .context("Invalid picture key encoding")?,
        );
        let key: [u8; 32] = bytes
            .as_slice()
            .try_into()
            .context("A key for pictures is 32 bytes")?;
        Ok(Self(Zeroizing::new(key)))
    }
    pub fn to_base64(&self) -> Zeroizing<String> {
        Zeroizing::new(STANDARD.encode(self.0.as_ref()))
    }

    /// Electron picture envelope: OGPS1, 12-byte IV, 16-byte GCM tag, ciphertext.
    pub fn seal_media(&self, bytes: &[u8]) -> Result<Vec<u8>> {
        let mut iv = [0; 12];
        OsRng.fill_bytes(&mut iv);
        self.seal_media_with_nonce(bytes, &iv)
    }
    fn seal_media_with_nonce(&self, bytes: &[u8], iv: &[u8; 12]) -> Result<Vec<u8>> {
        let cipher = Aes256Gcm::new_from_slice(self.0.as_ref())
            .map_err(|_| anyhow::anyhow!("Invalid encryption key"))?;
        let encrypted = cipher
            .encrypt(Nonce::from_slice(iv), bytes)
            .map_err(|_| anyhow::anyhow!("Could not encrypt picture"))?;
        let split = encrypted
            .len()
            .checked_sub(16)
            .context("Invalid encrypted picture")?;
        let mut output = Vec::with_capacity(33 + bytes.len());
        output.extend_from_slice(b"OGPS1");
        output.extend_from_slice(iv);
        output.extend_from_slice(&encrypted[split..]);
        output.extend_from_slice(&encrypted[..split]);
        Ok(output)
    }
    pub fn open_media(&self, bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        if bytes.len() < 33 || !bytes.starts_with(b"OGPS1") {
            bail!("Invalid sealed picture envelope");
        }
        let mut encrypted = Vec::with_capacity(bytes.len() - 17);
        encrypted.extend_from_slice(&bytes[33..]);
        encrypted.extend_from_slice(&bytes[17..33]);
        let cipher = Aes256Gcm::new_from_slice(self.0.as_ref())
            .map_err(|_| anyhow::anyhow!("Invalid encryption key"))?;
        Ok(Zeroizing::new(
            cipher
                .decrypt(Nonce::from_slice(&bytes[5..17]), encrypted.as_slice())
                .map_err(|_| anyhow::anyhow!("Incorrect picture key or damaged picture"))?,
        ))
    }
    pub fn derive(password: &str, salt: &str, iterations: u32) -> Result<Self> {
        if !(1..=10_000_000).contains(&iterations) {
            bail!("Invalid password derivation iteration count");
        }
        let salt = STANDARD
            .decode(salt)
            .context("Invalid chat password salt")?;
        if salt.len() != 16 {
            bail!("Invalid chat password salt length");
        }
        let normalized = Zeroizing::new(password.nfc().collect::<String>());
        let mut key = Zeroizing::new([0; 32]);
        pbkdf2::pbkdf2_hmac::<sha2::Sha256>(normalized.as_bytes(), &salt, iterations, key.as_mut());
        Ok(Self(key))
    }
    pub fn seal(&self, value: &Value) -> Result<Sealed> {
        let mut iv = [0; 12];
        OsRng.fill_bytes(&mut iv);
        self.seal_with_nonce(value, &iv)
    }
    fn seal_with_nonce(&self, value: &Value, iv: &[u8; 12]) -> Result<Sealed> {
        let cipher = Aes256Gcm::new_from_slice(self.0.as_ref())
            .map_err(|_| anyhow::anyhow!("Invalid encryption key"))?;
        let plain = Zeroizing::new(serde_json::to_vec(value)?);
        let data = cipher
            .encrypt(Nonce::from_slice(iv), plain.as_slice())
            .map_err(|_| anyhow::anyhow!("Could not encrypt chat"))?;
        Ok(Sealed {
            iv: STANDARD.encode(iv),
            data: STANDARD.encode(data),
        })
    }
    pub fn open(&self, value: &Sealed) -> Result<Value> {
        let iv = STANDARD
            .decode(&value.iv)
            .context("Invalid encrypted chat nonce")?;
        if iv.len() != 12 {
            bail!("Invalid encrypted chat nonce length");
        }
        let data = STANDARD
            .decode(&value.data)
            .context("Invalid encrypted chat data")?;
        let cipher = Aes256Gcm::new_from_slice(self.0.as_ref())
            .map_err(|_| anyhow::anyhow!("Invalid encryption key"))?;
        let plain = Zeroizing::new(
            cipher
                .decrypt(Nonce::from_slice(&iv), data.as_slice())
                .map_err(|_| anyhow::anyhow!("Incorrect password or damaged encrypted chat"))?,
        );
        serde_json::from_slice(&plain).context("Invalid decrypted chat JSON")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_node_picture_envelope_matches_both_directions_and_checks_authentication()
    -> Result<()> {
        use std::{fs, process::Command};
        let temp =
            std::env::temp_dir().join(format!("scoria-media-crypto-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&temp)?;
        let raw = STANDARD.encode([42; 32]);
        let key = SecretKey::from_base64(&raw)?;
        let plain: Vec<u8> = (0..=255).collect();
        let nonce = [7; 12];
        let sealed = key.seal_media_with_nonce(&plain, &nonce)?;
        let data = temp.join("fixture.json");
        fs::write(
            &data,
            serde_json::to_vec(
                &serde_json::json!({"key":raw,"plain":STANDARD.encode(&plain),"nonce":STANDARD.encode(nonce),"sealed":STANDARD.encode(&sealed)}),
            )?,
        )?;
        let script = temp.join("reference.cjs");
        fs::write(
            &script,
            r#"const fs=require('node:fs'),vm=require('node:vm'),crypto=require('node:crypto');
const source=fs.readFileSync(process.argv[2]+'/desktop/pictures.js','utf8');
const fixture=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
const scope={Buffer,fixture,crypto:{...crypto,randomBytes:()=>Buffer.from(fixture.nonce,'base64')}};vm.createContext(scope);
vm.runInContext(source.slice(source.indexOf('const SEALED ='),source.indexOf('const keys ='))+source.slice(source.indexOf('function seal('),source.indexOf('// Before the app is ready'))+`out={sealed:seal(keyOf(fixture.key),Buffer.from(fixture.plain,'base64')).toString('base64'),opened:open(keyOf(fixture.key),Buffer.from(fixture.sealed,'base64')).toString('base64')};`,scope);
console.log(JSON.stringify(scope.out));"#,
        )?;
        let output = Command::new("node")
            .arg(&script)
            .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .arg(&data)
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let original: Value = serde_json::from_slice(&output.stdout)?;
        assert_eq!(original["sealed"], STANDARD.encode(&sealed));
        assert_eq!(original["opened"], STANDARD.encode(&plain));
        assert_eq!(key.open_media(&sealed)?.as_slice(), plain);
        let mut changed = sealed.clone();
        changed[18] ^= 1;
        assert!(key.open_media(&changed).is_err());
        assert!(SecretKey::random().open_media(&sealed).is_err());
        for length in 0..33 {
            assert!(key.open_media(&sealed[..length]).is_err());
        }
        assert!(SecretKey::from_base64(&STANDARD.encode([0; 31])).is_err());
        assert_eq!(STANDARD.decode(SecretKey::salt())?.len(), 16);
        let generated = SecretKey::random();
        assert_eq!(
            SecretKey::from_base64(&generated.to_base64())?
                .open_media(&generated.seal_media(&[])?)?
                .len(),
            0
        );
        fs::remove_dir_all(temp)?;
        Ok(())
    }
    #[test]
    fn original_webcrypto_ciphertext_and_nfc_password_are_compatible() -> Result<()> {
        let fixture: Value =
            serde_json::from_str(include_str!("../tests/fixtures/webcrypto.json"))?;
        let key = SecretKey::derive(
            fixture["password"].as_str().unwrap_or_default(),
            fixture["salt"].as_str().unwrap_or_default(),
            ITERATIONS,
        )?;
        let sealed: Sealed = serde_json::from_value(fixture["sealed"].clone())?;
        assert_eq!(key.open(&sealed)?, fixture["value"]);
        let iv: [u8; 12] = STANDARD
            .decode(&sealed.iv)?
            .try_into()
            .map_err(|_| anyhow::anyhow!("bad fixture IV"))?;
        assert_eq!(
            key.seal_with_nonce(&fixture["value"], &iv)?.data,
            sealed.data
        );
        let mut damaged = sealed;
        let mut data = STANDARD.decode(&damaged.data)?;
        data[0] ^= 1;
        damaged.data = STANDARD.encode(data);
        assert!(key.open(&damaged).is_err());
        Ok(())
    }
    #[test]
    fn malformed_lock_metadata_returns_errors_without_panics() {
        assert!(SecretKey::derive("p", "bad salt", ITERATIONS).is_err());
        assert!(SecretKey::derive("p", &STANDARD.encode([0; 16]), 0).is_err());
    }
}
