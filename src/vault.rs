// Encrypted history. Visits are sealed to a public key, so Noir can record while locked;
// the private key is wrapped with a password-derived key and is needed to read anything.
use argon2::Argon2;
use chacha20poly1305::{aead::{Aead, AeadCore, KeyInit, OsRng}, XChaCha20Poly1305, XNonce};
use crypto_box::{aead::rand_core::RngCore, PublicKey, SecretKey};
use std::{fs, io::Write, path::PathBuf};

pub struct Vault { dir: PathBuf }

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() { return None; }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}
fn derive(password: &str, salt: &[u8]) -> Option<[u8; 32]> {
    let mut key = [0u8; 32];
    Argon2::default().hash_password_into(password.as_bytes(), salt, &mut key).ok()?;
    Some(key)
}

impl Vault {
    pub fn new(dir: PathBuf) -> Self { Vault { dir } }
    fn keys(&self) -> PathBuf { self.dir.join("vault.key") }
    fn log(&self) -> PathBuf { self.dir.join("history.enc") }
    pub fn exists(&self) -> bool { self.keys().exists() }

    fn save_key(&self, password: &str, secret: &SecretKey) -> bool {
        let mut salt = [0u8; 16];
        OsRng.fill_bytes(&mut salt);
        let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
        let Some(key) = derive(password, &salt) else { return false };
        let Ok(wrapped) = XChaCha20Poly1305::new(&key.into()).encrypt(&nonce, &secret.to_bytes()[..]) else { return false };
        let public = secret.public_key();
        let text = [hex(&salt), hex(&nonce), hex(&wrapped), hex(public.as_bytes())].join("\n");
        fs::create_dir_all(&self.dir).is_ok() && fs::write(self.keys(), text).is_ok()
    }

    pub fn create(&self, password: &str) -> bool {
        !self.exists() && password.len() >= 4 && self.save_key(password, &SecretKey::generate(&mut OsRng))
    }

    pub fn unlock(&self, password: &str) -> Option<SecretKey> {
        let text = fs::read_to_string(self.keys()).ok()?;
        let v: Vec<Vec<u8>> = text.lines().map(unhex).collect::<Option<_>>()?;
        if v.len() != 4 || v[1].len() != 24 { return None; }
        let key = derive(password, &v[0])?;
        let plain = XChaCha20Poly1305::new(&key.into()).decrypt(XNonce::from_slice(&v[1]), &v[2][..]).ok()?;
        Some(SecretKey::from_bytes(plain.try_into().ok()?))
    }

    pub fn change(&self, old: &str, new: &str) -> bool {
        if new.len() < 4 { return false; }
        self.unlock(old).map_or(false, |s| self.save_key(new, &s))
    }

    /// Does nothing until a password exists: no key, no history.
    pub fn record(&self, entry: &str) {
        let Ok(text) = fs::read_to_string(self.keys()) else { return };
        let Some(bytes) = text.lines().nth(3).and_then(unhex) else { return };
        let Ok(bytes) = <[u8; 32]>::try_from(bytes) else { return };
        let Ok(sealed) = PublicKey::from_bytes(bytes).seal(&mut OsRng, entry.as_bytes()) else { return };
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(self.log()) {
            let _ = writeln!(f, "{}", hex(&sealed));
        }
    }

    /// Newest first.
    pub fn read(&self, secret: &SecretKey) -> Vec<String> {
        fs::read_to_string(self.log()).unwrap_or_default().lines().rev()
            .filter_map(|l| secret.unseal(&unhex(l)?).ok())
            .filter_map(|b| String::from_utf8(b).ok()).take(500).collect()
    }

    pub fn clear(&self) { let _ = fs::remove_file(self.log()); }
}
