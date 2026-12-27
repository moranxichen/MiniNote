use std::io::{Read, Write};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{aead::Aead, KeyInit, XChaCha20Poly1305, XNonce};
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use rand::RngCore;
use zeroize::{Zeroize, ZeroizeOnDrop};

const VAULT_MAGIC: &[u8; 4] = b"MNDB";
const BLOB_MAGIC: &[u8; 4] = b"MNIM";
const FORMAT_VERSION: u8 = 1;

const BLOB_FLAG_STORAGE_KEY: u8 = 0x01;
const BLOB_FLAG_PASSWORD_KEY: u8 = 0x02;

/// Zeroizing 32-byte symmetric key wrapper.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct SecretKey(pub [u8; 32]);

/// Split obfuscated application key material mixed with per-file salt via BLAKE3.
/// Prevents casual disk inspection of notes & images while keeping custom data folders portable.
fn storage_master_secret() -> SecretKey {
    const PART_A: [u8; 16] = [
        0x7A, 0x31, 0xC9, 0x54, 0x18, 0xE2, 0x4B, 0x9F,
        0x63, 0x0D, 0xA8, 0xF1, 0x25, 0x8E, 0xD4, 0x3C,
    ];
    const PART_B: [u8; 16] = [
        0xE4, 0x92, 0x17, 0x6B, 0xC0, 0x35, 0x5A, 0x88,
        0x4F, 0xD1, 0x29, 0xB3, 0x7E, 0x06, 0xAC, 0x51,
    ];
    const MASK: [u8; 16] = [
        0x33, 0x5A, 0xA5, 0xCC, 0x19, 0x71, 0x9E, 0x42,
        0xB7, 0x28, 0x6F, 0xE0, 0x55, 0x83, 0x1D, 0xF4,
    ];
    let mut material = [0u8; 32];
    for i in 0..16 {
        material[i] = PART_A[i] ^ MASK[i];
        material[16 + i] = PART_B[i].wrapping_add(MASK[15 - i]);
    }
    let derived = blake3::derive_key("MiniNote.v1.StorageMasterKey", &material);
    material.zeroize();
    SecretKey(derived)
}

fn derive_file_key(master: &SecretKey, salt: &[u8; 16], domain: &str) -> SecretKey {
    let mut hasher = blake3::Hasher::new_keyed(&master.0);
    hasher.update(domain.as_bytes());
    hasher.update(salt);
    SecretKey(*hasher.finalize().as_bytes())
}

/// Derive a 32-byte key from a user's note password and 16-byte salt using Argon2id.
pub fn derive_password_key(password: &str, salt: &[u8; 16]) -> Result<SecretKey, String> {
    let params = Params::new(19_456, 2, 1, Some(32))
        .map_err(|e| format!("Argon2 params error: {e}"))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = [0u8; 32];
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|e| format!("Argon2 derivation failed: {e}"))?;
    Ok(SecretKey(key))
}

pub fn random_salt() -> [u8; 16] {
    let mut salt = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut salt);
    salt
}

pub fn random_nonce() -> [u8; 24] {
    let mut nonce = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut nonce);
    nonce
}

/// Encrypt & compress vault bytes into an obfuscated MNDB container.
/// Format: [4B magic "MNDB"][1B version][16B salt][24B nonce][ciphertext + 16B Poly1305 tag]
pub fn encrypt_vault(plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder
        .write_all(plaintext)
        .map_err(|e| format!("compress vault failed: {e}"))?;
    let mut compressed = encoder
        .finish()
        .map_err(|e| format!("finish vault compress failed: {e}"))?;

    let salt = random_salt();
    let nonce_bytes = random_nonce();
    let master = storage_master_secret();
    let file_key = derive_file_key(&master, &salt, "vault-file");

    let cipher = XChaCha20Poly1305::new((&file_key.0).into());
    let nonce = XNonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, compressed.as_ref())
        .map_err(|_| "vault encryption failed".to_string())?;
    compressed.zeroize();

    let mut out = Vec::with_capacity(4 + 1 + 16 + 24 + ciphertext.len());
    out.extend_from_slice(VAULT_MAGIC);
    out.push(FORMAT_VERSION);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Decrypt & decompress an MNDB vault container.
pub fn decrypt_vault(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 4 + 1 + 16 + 24 + 16 {
        return Err("数据文件格式损坏或过短".to_string());
    }
    if &data[0..4] != VAULT_MAGIC {
        return Err("不是有效的 MiniNote 数据文件".to_string());
    }
    if data[4] != FORMAT_VERSION {
        return Err(format!("不支持的数据文件版本: {}", data[4]));
    }
    let mut salt = [0u8; 16];
    salt.copy_from_slice(&data[5..21]);
    let nonce = XNonce::from_slice(&data[21..45]);
    let ciphertext = &data[45..];

    let master = storage_master_secret();
    let file_key = derive_file_key(&master, &salt, "vault-file");
    let cipher = XChaCha20Poly1305::new((&file_key.0).into());
    let compressed = cipher
        .decrypt(nonce, ciphertext)
        .map_err(|_| "数据文件校验失败（可能已损坏或被篡改）".to_string())?;

    let mut decoder = ZlibDecoder::new(compressed.as_slice());
    let mut plaintext = Vec::new();
    decoder
        .read_to_end(&mut plaintext)
        .map_err(|e| format!("数据文件解压失败: {e}"))?;
    Ok(plaintext)
}

/// Encrypt a password-protected note's JSON payload using a pre-derived Argon2id key.
pub fn encrypt_note_payload(key: &SecretKey, plaintext: &[u8]) -> Result<([u8; 24], Vec<u8>), String> {
    let nonce_bytes = random_nonce();
    let cipher = XChaCha20Poly1305::new((&key.0).into());
    let nonce = XNonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext)
        .map_err(|_| "便签加密失败".to_string())?;
    Ok((nonce_bytes, ciphertext))
}

/// Decrypt a password-protected note's JSON payload.
pub fn decrypt_note_payload(
    key: &SecretKey,
    nonce_bytes: &[u8; 24],
    ciphertext: &[u8],
) -> Result<Vec<u8>, String> {
    let cipher = XChaCha20Poly1305::new((&key.0).into());
    let nonce = XNonce::from_slice(nonce_bytes);
    cipher
        .decrypt(nonce, ciphertext)
        .map_err(|_| "密码错误或便签数据已损坏".to_string())
}

/// Encrypt an image blob on disk.
/// If `password_key` is Some, uses that password-derived key (double-protected note image);
/// otherwise uses the obfuscated storage key.
/// Format: [4B magic "MNIM"][1B version][1B flags][16B salt][24B nonce][ciphertext]
pub fn encrypt_blob(raw_bytes: &[u8], password_key: Option<&SecretKey>) -> Result<Vec<u8>, String> {
    let salt = random_salt();
    let nonce_bytes = random_nonce();

    let (flags, file_key) = match password_key {
        Some(pk) => (BLOB_FLAG_PASSWORD_KEY, derive_file_key(pk, &salt, "note-image")),
        None => {
            let master = storage_master_secret();
            (BLOB_FLAG_STORAGE_KEY, derive_file_key(&master, &salt, "note-image"))
        }
    };

    let cipher = XChaCha20Poly1305::new((&file_key.0).into());
    let nonce = XNonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, raw_bytes)
        .map_err(|_| "图片加密失败".to_string())?;

    let mut out = Vec::with_capacity(4 + 1 + 1 + 16 + 24 + ciphertext.len());
    out.extend_from_slice(BLOB_MAGIC);
    out.push(FORMAT_VERSION);
    out.push(flags);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Decrypt an MNIM encrypted image blob from disk.
pub fn decrypt_blob(data: &[u8], password_key: Option<&SecretKey>) -> Result<Vec<u8>, String> {
    if data.len() < 4 + 1 + 1 + 16 + 24 + 16 {
        return Err("图片数据已损坏".to_string());
    }
    if &data[0..4] != BLOB_MAGIC || data[4] != FORMAT_VERSION {
        return Err("不是有效的加密图片文件".to_string());
    }
    let flags = data[5];
    let mut salt = [0u8; 16];
    salt.copy_from_slice(&data[6..22]);
    let nonce = XNonce::from_slice(&data[22..46]);
    let ciphertext = &data[46..];

    let file_key = match flags {
        BLOB_FLAG_PASSWORD_KEY => {
            let pk = password_key.ok_or_else(|| "需要解锁密码才能查看此图片".to_string())?;
            derive_file_key(pk, &salt, "note-image")
        }
        BLOB_FLAG_STORAGE_KEY => {
            let master = storage_master_secret();
            derive_file_key(&master, &salt, "note-image")
        }
        _ => return Err("未知的加密标记".to_string()),
    };

    let cipher = XChaCha20Poly1305::new((&file_key.0).into());
    cipher
        .decrypt(nonce, ciphertext)
        .map_err(|_| "图片解密失败（密码错误或文件损坏）".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_roundtrip_and_obfuscation() {
        let plain = b"{\"secret\":\"hello MiniNote \xe4\xb8\xad\xe6\x96\x87\"}";
        let enc = encrypt_vault(plain).unwrap();
        // Plaintext substring must never appear in encrypted bytes
        assert!(!enc.windows(8).any(|w| w == b"MiniNote"));
        let dec = decrypt_vault(&enc).unwrap();
        assert_eq!(dec, plain);

        // Tampering must fail AEAD check
        let mut tampered = enc.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0xFF;
        assert!(decrypt_vault(&tampered).is_err());
    }

    #[test]
    fn password_note_and_blob_roundtrip() {
        let salt = random_salt();
        let key = derive_password_key("MyS3cret!", &salt).unwrap();
        let wrong_key = derive_password_key("WrongPass", &salt).unwrap();

        let payload = b"Top secret note body";
        let (nonce, ct) = encrypt_note_payload(&key, payload).unwrap();
        assert_eq!(decrypt_note_payload(&key, &nonce, &ct).unwrap(), payload);
        assert!(decrypt_note_payload(&wrong_key, &nonce, &ct).is_err());

        let fake_png = b"\x89PNG\r\n\x1a\nFAKEIMAGEDATA";
        let enc_blob = encrypt_blob(fake_png, Some(&key)).unwrap();
        assert!(!enc_blob.windows(4).any(|w| w == b"\x89PNG"));
        assert!(decrypt_blob(&enc_blob, None).is_err());
        assert!(decrypt_blob(&enc_blob, Some(&wrong_key)).is_err());
        assert_eq!(decrypt_blob(&enc_blob, Some(&key)).unwrap(), fake_png);

        let enc_normal = encrypt_blob(fake_png, None).unwrap();
        assert!(!enc_normal.windows(4).any(|w| w == b"\x89PNG"));
        assert_eq!(decrypt_blob(&enc_normal, None).unwrap(), fake_png);
    }
}
