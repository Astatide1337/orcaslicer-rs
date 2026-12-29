//! AES-256-GCM token envelope from OrcaCloudServiceAgent.cpp.

use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    aead, digest, hmac,
    rand::{SecureRandom, SystemRandom},
};

pub struct TokenFile {
    path: PathBuf,
    encryption: aead::LessSafeKey,
    signature: hmac::Key,
}

impl TokenFile {
    /// The platform adapter supplies the same OS machine ID and user ID as Orca.
    pub fn new(path: PathBuf, machine_id: &str, user_id: &str) -> io::Result<Self> {
        if machine_id.is_empty() || user_id.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Missing token storage identity"));
        }
        let key = digest::digest(&digest::SHA256, format!("{machine_id}:{user_id}").as_bytes());
        let encryption = aead::UnboundKey::new(&aead::AES_256_GCM, key.as_ref()).map_err(|_| invalid())?;
        Ok(Self {
            path,
            encryption: aead::LessSafeKey::new(encryption),
            signature: hmac::Key::new(hmac::HMAC_SHA256, key.as_ref()),
        })
    }

    pub fn save(&self, secret: &[u8]) -> io::Result<()> {
        if secret.is_empty() {
            return self.clear();
        }
        let parent =
            self.path.parent().filter(|path| !path.as_os_str().is_empty()).unwrap_or_else(|| std::path::Path::new("."));
        fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(self.encode(secret)?.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(&self.path).map_err(|failure| failure.error)?;
        Ok(())
    }

    pub fn load(&self) -> io::Result<Vec<u8>> {
        self.decode(&fs::read_to_string(&self.path)?)
    }

    pub fn clear(&self) -> io::Result<()> {
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    pub fn encode(&self, secret: &[u8]) -> io::Result<String> {
        let mut iv = [0u8; 12];
        SystemRandom::new().fill(&mut iv).map_err(|_| invalid())?;
        let mut ciphertext = secret.to_vec();
        let tag = self
            .encryption
            .seal_in_place_separate_tag(aead::Nonce::assume_unique_for_key(iv), aead::Aad::empty(), &mut ciphertext)
            .map_err(|_| invalid())?;
        let mut payload = iv.to_vec();
        payload.extend_from_slice(tag.as_ref());
        payload.extend_from_slice(&ciphertext);
        let payload = URL_SAFE_NO_PAD.encode(payload);
        let tag = hmac::sign(&self.signature, payload.as_bytes());
        let mac: String = tag.as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
        Ok(format!("v2:{mac}:{payload}"))
    }

    pub fn decode(&self, envelope: &str) -> io::Result<Vec<u8>> {
        let payload = if let Some(v2) = envelope.strip_prefix("v2:") {
            let (mac, payload) = v2.split_once(':').ok_or_else(invalid)?;
            if mac.len() != 64 || !mac.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid());
            }
            let mac: Vec<u8> = (0..64)
                .step_by(2)
                .map(|offset| u8::from_str_radix(&mac[offset..offset + 2], 16))
                .collect::<Result<_, _>>()
                .map_err(|_| invalid())?;
            hmac::verify(&self.signature, payload.as_bytes(), &mac).map_err(|_| invalid())?;
            payload
        } else {
            envelope
        };
        let bytes = URL_SAFE_NO_PAD.decode(payload).map_err(|_| invalid())?;
        let iv = bytes.get(..12).and_then(|iv| iv.try_into().ok()).ok_or_else(invalid)?;
        let tag = bytes.get(12..28).ok_or_else(invalid)?;
        let mut ciphertext = bytes[28..].to_vec();
        ciphertext.extend_from_slice(tag);
        let plaintext = self
            .encryption
            .open_in_place(aead::Nonce::assume_unique_for_key(iv), aead::Aad::empty(), &mut ciphertext)
            .map_err(|_| invalid())?;
        let len = plaintext.len();
        ciphertext.truncate(len);
        Ok(ciphertext)
    }
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid encrypted Orca token file")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_only_the_envelope_and_rejects_a_different_user() {
        let work = tempfile::tempdir().unwrap();
        let path = work.path().join("nested/token");
        let owner = TokenFile::new(path.clone(), "mock-machine", "mock-user").unwrap();
        let other = TokenFile::new(path.clone(), "mock-machine", "different-user").unwrap();
        owner.save(b"synthetic-session-one").unwrap();
        let first = fs::read_to_string(&path).unwrap();
        assert!(first.starts_with("v2:"));
        assert!(!first.contains("synthetic-session-one"));
        assert_eq!(owner.load().unwrap(), b"synthetic-session-one");
        assert!(other.load().is_err());

        owner.save(b"synthetic-session-two").unwrap();
        assert_ne!(fs::read_to_string(&path).unwrap(), first);
        assert_eq!(owner.load().unwrap(), b"synthetic-session-two");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        owner.clear().unwrap();
        assert!(!path.exists());
    }
}
