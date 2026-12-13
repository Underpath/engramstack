//! Encrypting the passwords the app has to be able to read back.
//!
//! The key is a file beside the cover cache, not in the database, so a database dump on its
//! own gives nothing away. Losing the key only means entering the passwords again.

use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::Path};

use chacha20poly1305::{
    ChaCha20Poly1305, Key, Nonce,
    aead::{Aead, KeyInit},
};

pub struct Secret(ChaCha20Poly1305);

impl Secret {
    pub fn load_or_create(path: &Path) -> anyhow::Result<Self> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
        {
            Ok(mut file) => file.write_all(&rand::random::<[u8; 32]>())?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
        let key: [u8; 32] = fs::read(path)?
            .try_into()
            .map_err(|_| anyhow::anyhow!("{} is not a key file; delete it", path.display()))?;
        Ok(Self(ChaCha20Poly1305::new(&Key::from(key))))
    }

    pub fn seal(&self, text: &str) -> anyhow::Result<Vec<u8>> {
        let nonce: [u8; 12] = rand::random();
        let mut out = nonce.to_vec();
        out.extend(
            self.0
                .encrypt(&Nonce::from(nonce), text.as_bytes())
                .map_err(|_| anyhow::anyhow!("encryption failed"))?,
        );
        Ok(out)
    }

    /// `None` when the data was not sealed with this key.
    pub fn open(&self, sealed: &[u8]) -> Option<String> {
        let (nonce, data) = sealed.split_at_checked(12)?;
        let nonce: [u8; 12] = nonce.try_into().ok()?;
        String::from_utf8(self.0.decrypt(&Nonce::from(nonce), data).ok()?).ok()
    }
}
