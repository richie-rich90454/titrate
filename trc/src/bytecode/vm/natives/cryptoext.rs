// Titrate Alpha 0.4 – bytecode virtual machine: cryptoext native functions
// Precision in every step – richie-rich90454, 2026
//
// Real extended cryptography, all pure-Rust:
// - Ed25519 sign/verify via `ed25519-dalek` (RFC 8032)
// - X25519 key exchange via `x25519-dalek` (RFC 7748)
// - ChaCha20-Poly1305 AEAD via `chacha20poly1305` (RFC 8439)
// - HKDF-SHA256 extract/expand via `hkdf` (RFC 5869)
//
// Keys, messages, salts, nonces, and signatures are exchanged as Latin-1
// strings (each byte → one char), preserving all 256 byte values without
// UTF-8 corruption (same convention as zlib.rs).

use super::super::super::value::Value;
use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit as AesKeyInit};
use aes::{Aes128, Aes192, Aes256};
use chacha20poly1305::aead::Aead;
use chacha20poly1305::ChaCha20Poly1305;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use hkdf::Hkdf;
use sha2::Sha256;
use std::rc::Rc;
use x25519_dalek::{PublicKey, StaticSecret};

#[path = "descrypt.rs"]
mod descrypt;

/// Convert a byte slice to a Latin-1 string (each byte becomes one char).
fn bytes_to_string(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

/// Convert a Latin-1 string back to a byte vec (each char's lower 8 bits).
fn string_to_bytes(s: &str) -> Vec<u8> {
    s.chars().map(|c| c as u8).collect()
}

fn arg_bytes(args: &[Value], idx: usize, what: &str, name: &str) -> Result<Vec<u8>, String> {
    match args.get(idx) {
        Some(Value::String(s)) => Ok(string_to_bytes(s)),
        Some(other) => Err(format!("{}: {} must be a string, got {}", what, name, other.type_name())),
        None => Err(format!("{}: expected {} argument {}", what, name, idx)),
    }
}

fn fixed_bytes(bytes: Vec<u8>, what: &str, name: &str, len: usize) -> Result<Vec<u8>, String> {
    if bytes.len() == len {
        Ok(bytes)
    } else {
        Err(format!("{}: {} must be {} bytes (got {})", what, name, len, bytes.len()))
    }
}

/// Accept a 32-byte seed, or a 64-byte libsodium-style secret key (seed || pubkey).
fn signing_seed(bytes: Vec<u8>, what: &str) -> Result<[u8; 32], String> {
    match bytes.len() {
        32 => {
            let arr: [u8; 32] = bytes.try_into().expect("len checked");
            Ok(arr)
        }
        64 => {
            let arr: [u8; 32] = bytes[..32].to_vec().try_into().expect("len checked");
            Ok(arr)
        }
        n => Err(format!("{}: privateKey must be 32 bytes (got {})", what, n)),
    }
}

pub(crate) fn native_cryptoext_ed25519_sign(args: &[Value]) -> Result<Value, String> {
    let key = signing_seed(arg_bytes(args, 0, "CryptoExt_ed25519Sign", "privateKey")?, "CryptoExt_ed25519Sign")?;
    let message = arg_bytes(args, 1, "CryptoExt_ed25519Sign", "message")?;
    let signature = SigningKey::from_bytes(&key).sign(&message);
    Ok(Value::String(Rc::new(bytes_to_string(&signature.to_bytes()))))
}

pub(crate) fn native_cryptoext_ed25519_verify(args: &[Value]) -> Result<Value, String> {
    let key = fixed_bytes(
        arg_bytes(args, 0, "CryptoExt_ed25519Verify", "publicKey")?,
        "CryptoExt_ed25519Verify",
        "publicKey",
        32,
    )?;
    let message = arg_bytes(args, 1, "CryptoExt_ed25519Verify", "message")?;
    let sig = fixed_bytes(
        arg_bytes(args, 2, "CryptoExt_ed25519Verify", "signature")?,
        "CryptoExt_ed25519Verify",
        "signature",
        64,
    )?;
    let key: [u8; 32] = key.try_into().expect("len checked");
    let verifying = VerifyingKey::from_bytes(&key)        .map_err(|e| format!("CryptoExt_ed25519Verify: invalid public key: {}", e))?;
    let signature = Signature::from_slice(&sig)
        .map_err(|e| format!("CryptoExt_ed25519Verify: invalid signature: {}", e))?;
    Ok(Value::Bool(verifying.verify(&message, &signature).is_ok()))
}

pub(crate) fn native_cryptoext_curve25519_key_exchange(args: &[Value]) -> Result<Value, String> {
    let private = fixed_bytes(
        arg_bytes(args, 0, "CryptoExt_curve25519KeyExchange", "privateKey")?,
        "CryptoExt_curve25519KeyExchange",
        "privateKey",
        32,
    )?;
    let public = fixed_bytes(
        arg_bytes(args, 1, "CryptoExt_curve25519KeyExchange", "publicKey")?,
        "CryptoExt_curve25519KeyExchange",
        "publicKey",
        32,
    )?;
    let secret_bytes: [u8; 32] = private.try_into().expect("len checked");
    let peer_bytes: [u8; 32] = public.try_into().expect("len checked");
    let secret = StaticSecret::from(secret_bytes);
    let peer = PublicKey::from(peer_bytes);
    let shared = secret.diffie_hellman(&peer);
    Ok(Value::String(Rc::new(bytes_to_string(shared.as_bytes()))))
}

pub(crate) fn native_cryptoext_chacha20_poly1305_encrypt(args: &[Value]) -> Result<Value, String> {
    let key = fixed_bytes(
        arg_bytes(args, 0, "CryptoExt_chacha20Poly1305Encrypt", "key")?,
        "CryptoExt_chacha20Poly1305Encrypt",
        "key",
        32,
    )?;
    let nonce = fixed_bytes(
        arg_bytes(args, 1, "CryptoExt_chacha20Poly1305Encrypt", "nonce")?,
        "CryptoExt_chacha20Poly1305Encrypt",
        "nonce",
        12,
    )?;
    let plaintext = arg_bytes(args, 2, "CryptoExt_chacha20Poly1305Encrypt", "plaintext")?;
    let key: [u8; 32] = key.try_into().expect("len checked");
    let nonce: [u8; 12] = nonce.try_into().expect("len checked");
    let cipher = ChaCha20Poly1305::new(&key.into());
    let ciphertext = cipher
        .encrypt(&nonce.into(), plaintext.as_slice())
        .map_err(|e| format!("CryptoExt_chacha20Poly1305Encrypt: {}", e))?;
    Ok(Value::String(Rc::new(bytes_to_string(&ciphertext))))
}

pub(crate) fn native_cryptoext_chacha20_poly1305_decrypt(args: &[Value]) -> Result<Value, String> {
    let key = fixed_bytes(
        arg_bytes(args, 0, "CryptoExt_chacha20Poly1305Decrypt", "key")?,
        "CryptoExt_chacha20Poly1305Decrypt",
        "key",
        32,
    )?;
    let nonce = fixed_bytes(
        arg_bytes(args, 1, "CryptoExt_chacha20Poly1305Decrypt", "nonce")?,
        "CryptoExt_chacha20Poly1305Decrypt",
        "nonce",
        12,
    )?;
    let ciphertext = arg_bytes(args, 2, "CryptoExt_chacha20Poly1305Decrypt", "ciphertext")?;
    let key: [u8; 32] = key.try_into().expect("len checked");
    let nonce: [u8; 12] = nonce.try_into().expect("len checked");
    let cipher = ChaCha20Poly1305::new(&key.into());
    let plaintext = cipher
        .decrypt(&nonce.into(), ciphertext.as_slice())
        .map_err(|_| {
            "CryptoExt_chacha20Poly1305Decrypt: decryption failed (authentication error)".to_string()
        })?;
    match String::from_utf8(plaintext) {
        Ok(s) => Ok(Value::String(Rc::new(s))),
        Err(e) => Ok(Value::String(Rc::new(bytes_to_string(e.as_bytes())))),
    }
}

pub(crate) fn native_cryptoext_hkdf_extract(args: &[Value]) -> Result<Value, String> {
    let salt = arg_bytes(args, 0, "CryptoExt_hkdfExtract", "salt")?;
    let ikm = arg_bytes(args, 1, "CryptoExt_hkdfExtract", "inputKey")?;
    let (prk, _) = Hkdf::<Sha256>::extract(Some(&salt), &ikm);
    Ok(Value::String(Rc::new(bytes_to_string(&prk[..]))))
}

pub(crate) fn native_cryptoext_hkdf_expand(args: &[Value]) -> Result<Value, String> {
    let prk = arg_bytes(args, 0, "CryptoExt_hkdfExpand", "prk")?;
    let info = arg_bytes(args, 1, "CryptoExt_hkdfExpand", "info")?;
    let length = match args.get(2) {
        Some(v) => v.to_i64().ok_or_else(|| {
            format!("CryptoExt_hkdfExpand: length must be an integer, got {}", v.type_name())
        })?,
        None => return Err("CryptoExt_hkdfExpand: expected a length argument 2".to_string()),
    };
    if !(1..=255 * 32).contains(&length) {
        return Err(format!(
            "CryptoExt_hkdfExpand: length must be 1..=8160 for HKDF-SHA256 (got {})",
            length
        ));
    }
    let hk = Hkdf::<Sha256>::from_prk(&prk)
        .map_err(|_| "CryptoExt_hkdfExpand: prk must be at least 32 bytes for HKDF-SHA256".to_string())?;
    let mut okm = vec![0u8; length as usize];
    hk.expand(&info, &mut okm)
        .map_err(|e| format!("CryptoExt_hkdfExpand: {}", e))?;
    Ok(Value::String(Rc::new(bytes_to_string(&okm))))
}

pub(crate) fn native_cryptoext_des_crypt(args: &[Value]) -> Result<Value, String> {
    const NAME: &str = "CryptoExt_desCrypt";
    let password = arg_bytes(args, 0, NAME, "word")?;
    let salt = match args.get(1) {
        Some(Value::String(s)) => s.as_str(),
        Some(other) => return Err(format!("{}: salt must be a string, got {}", NAME, other.type_name())),
        None => return Err(format!("{}: expected salt argument 1", NAME)),
    };
    let hash = descrypt::des_crypt(&password, salt).map_err(|e| format!("{}: {}", NAME, e))?;
    Ok(Value::String(Rc::new(hash)))
}

const BCRYPT64: &[u8; 64] = b"./ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

fn bcrypt64_decode(s: &[u8]) -> Result<[u8; 16], String> {
    let mut out = [0u8; 16];
    let mut acc = 0u32;
    let mut bits = 0u32;
    let mut oi = 0usize;
    for &c in s {
        let pos = BCRYPT64.iter().position(|&x| x == c)
            .ok_or_else(|| format!("invalid bcrypt base64 character '{}'", c as char))?;
        acc = (acc << 6) | pos as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out[oi] = ((acc >> bits) & 0xff) as u8;
            oi += 1;
        }
    }
    Ok(out)
}

pub(crate) fn native_cryptoext_bcrypt_crypt(args: &[Value]) -> Result<Value, String> {
    const NAME: &str = "CryptoExt_bcryptCrypt";
    let password = arg_bytes(args, 0, NAME, "word")?;
    let salt = match args.get(1) {
        Some(Value::String(s)) => s.as_str(),
        Some(other) => return Err(format!("{}: salt must be a string, got {}", NAME, other.type_name())),
        None => return Err(format!("{}: expected salt argument 1", NAME)),
    };
    let rest = salt.strip_prefix("$2b$")
        .ok_or_else(|| format!("{}: salt must start with $2b$", NAME))?;
    let rb = rest.as_bytes();
    if rb.len() < 25 || rb[2] != b'$' {
        return Err(format!("{}: salt must be $2b$NN$ followed by 22 base64 characters", NAME));
    }
    if !rb[0].is_ascii_digit() || !rb[1].is_ascii_digit() {
        return Err(format!("{}: invalid bcrypt cost", NAME));
    }
    let cost = ((rb[0] - b'0') as u32) * 10 + (rb[1] - b'0') as u32;
    if !(4..=20).contains(&cost) {
        return Err(format!("{}: bcrypt cost must be between 4 and 20", NAME));
    }
    let salt_bytes = bcrypt64_decode(&rb[3..25]).map_err(|e| format!("{}: {}", NAME, e))?;
    let hashed = bcrypt::hash_with_salt(&password, cost, salt_bytes)
        .map_err(|e| format!("{}: {}", NAME, e))?;
    Ok(Value::String(Rc::new(hashed.to_string())))
}

/// Read an ArrayList<int> argument as raw bytes. Returns None when the value
/// is not an int array so the AES entry points can fail closed with an empty
/// result (AES.tr throws when the native returns an empty array).
fn int_array_bytes(args: &[Value], idx: usize) -> Option<Vec<u8>> {
    let elements: Vec<Value> = match args.get(idx)? {
        Value::Array { elements } => elements.clone(),
        Value::ClassInstance { fields, .. } => match fields.borrow().get("_elements") {
            Some(Value::Array { elements }) => elements.clone(),
            _ => return None,
        },
        _ => return None,
    };
    let mut out = Vec::with_capacity(elements.len());
    for e in &elements {
        out.push((e.to_i64()? & 0xFF) as u8);
    }
    Some(out)
}

fn aes_apply<C>(key: &[u8], block: &[u8], encrypt: bool) -> [u8; 16]
where
    C: BlockCipherEncrypt + BlockCipherDecrypt + AesKeyInit,
{
    let cipher = C::new_from_slice(key).expect("AES key length validated by caller");
    let mut b = aes::cipher::Block::<C>::default();
    b.copy_from_slice(block);
    if encrypt {
        cipher.encrypt_block(&mut b);
    } else {
        cipher.decrypt_block(&mut b);
    }
    let mut out = [0u8; 16];
    out.copy_from_slice(&b);
    out
}

fn aes_block(args: &[Value], encrypt: bool) -> Result<Value, String> {
    let empty = || Ok(Value::Array { elements: Vec::new() });
    let (Some(block), Some(key)) = (int_array_bytes(args, 0), int_array_bytes(args, 1)) else {
        return empty();
    };
    if block.len() != 16 || !matches!(key.len(), 16 | 24 | 32) {
        return empty();
    }
    let out = match key.len() {
        16 => aes_apply::<Aes128>(&key, &block, encrypt),
        24 => aes_apply::<Aes192>(&key, &block, encrypt),
        _ => aes_apply::<Aes256>(&key, &block, encrypt),
    };
    Ok(Value::Array {
        elements: out.iter().map(|&b| Value::Int(b as i32)).collect(),
    })
}

pub(crate) fn native_aes_encrypt(args: &[Value]) -> Result<Value, String> {
    aes_block(args, true)
}

pub(crate) fn native_aes_decrypt(args: &[Value]) -> Result<Value, String> {
    aes_block(args, false)
}

fn aes_encrypt_block(key: &[u8], block: &[u8; 16]) -> Result<[u8; 16], String> {
    match key.len() {
        16 => Ok(aes_apply::<Aes128>(key, block, true)),
        24 => Ok(aes_apply::<Aes192>(key, block, true)),
        32 => Ok(aes_apply::<Aes256>(key, block, true)),
        n => Err(format!("AES-GCM: key must be 16, 24 or 32 bytes (got {})", n)),
    }
}

/// Multiplication in GF(2^128) as used by GCM: bit 0 of the first operand is
/// the most significant bit of the polynomial, and the reduction constant is
/// R = 11100001 || 0^120.
fn gf128_mul(x: u128, y: u128) -> u128 {
    let mut z = 0u128;
    let mut v = y;
    for i in 0..128 {
        if (x >> (127 - i)) & 1 == 1 {
            z ^= v;
        }
        if v & 1 == 1 {
            v = (v >> 1) ^ (0xE1u128 << 120);
        } else {
            v >>= 1;
        }
    }
    z
}

/// GHASH over concatenated sections, each padded to a 16-byte boundary.
fn ghash(h: u128, sections: &[&[u8]]) -> u128 {
    let mut y = 0u128;
    for section in sections {
        for chunk in section.chunks(16) {
            let mut block = [0u8; 16];
            block[..chunk.len()].copy_from_slice(chunk);
            y ^= u128::from_be_bytes(block);
            y = gf128_mul(y, h);
        }
    }
    y
}

fn ghash_lengths(h: u128, mut y: u128, aad_len: usize, data_len: usize) -> u128 {
    let mut block = [0u8; 16];
    block[..8].copy_from_slice(&((aad_len as u64) * 8).to_be_bytes());
    block[8..].copy_from_slice(&((data_len as u64) * 8).to_be_bytes());
    y ^= u128::from_be_bytes(block);
    gf128_mul(y, h)
}

fn gcm_j0(h: u128, iv: &[u8]) -> u128 {
    if iv.len() == 12 {
        let mut block = [0u8; 16];
        block[..12].copy_from_slice(iv);
        block[15] = 1;
        u128::from_be_bytes(block)
    } else {
        let y = ghash(h, &[iv]);
        ghash_lengths(h, y, 0, iv.len())
    }
}

fn gcm_tag(h: u128, j0: u128, aad: &[u8], data: &[u8], key: &[u8]) -> Result<[u8; 16], String> {
    let y = ghash(h, &[aad, data]);
    let y = ghash_lengths(h, y, aad.len(), data.len());
    let mask = u128::from_be_bytes(aes_encrypt_block(key, &j0.to_be_bytes())?);
    Ok((y ^ mask).to_be_bytes())
}

fn gcm_ctr(key: &[u8], j0: u128, input: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len());
    let mut counter = j0;
    for chunk in input.chunks(16) {
        counter = (counter & !0xffff_ffffu128) | ((counter as u32).wrapping_add(1) as u128);
        let keystream = aes_encrypt_block(key, &counter.to_be_bytes())?;
        for (i, b) in chunk.iter().enumerate() {
            out.push(b ^ keystream[i]);
        }
    }
    Ok(out)
}

fn gcm_setup(args: &[Value], name: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
    let key = int_array_bytes(args, 1)
        .ok_or_else(|| format!("{}: key must be an ArrayList<int>", name))?;
    let iv = int_array_bytes(args, 2)
        .ok_or_else(|| format!("{}: iv must be an ArrayList<int>", name))?;
    Ok((key, iv))
}

fn bytes_value(bytes: &[u8]) -> Value {
    Value::Array {
        elements: bytes.iter().map(|&b| Value::Int(b as i32)).collect(),
    }
}

/// AES-GCM encryption: (plaintext, key, iv) -> ciphertext followed by the
/// 16-byte authentication tag.
pub(crate) fn native_aes_gcm_encrypt(args: &[Value]) -> Result<Value, String> {
    const NAME: &str = "AES_gcm_encrypt";
    let plaintext = int_array_bytes(args, 0)
        .ok_or_else(|| format!("{}: plaintext must be an ArrayList<int>", NAME))?;
    let (key, iv) = gcm_setup(args, NAME)?;
    if iv.is_empty() {
        return Err(format!("{}: iv must not be empty", NAME));
    }
    let h = u128::from_be_bytes(aes_encrypt_block(&key, &[0u8; 16])?);
    let j0 = gcm_j0(h, &iv);
    let ciphertext = gcm_ctr(&key, j0, &plaintext)?;
    let tag = gcm_tag(h, j0, &[], &ciphertext, &key)?;
    let mut out = ciphertext;
    out.extend_from_slice(&tag);
    Ok(bytes_value(&out))
}

/// AES-GCM decryption: (ciphertext, key, iv, tag) -> plaintext. Returns an
/// empty array when the tag does not authenticate the ciphertext.
pub(crate) fn native_aes_gcm_decrypt(args: &[Value]) -> Result<Value, String> {
    const NAME: &str = "AES_gcm_decrypt";
    let ciphertext = int_array_bytes(args, 0)
        .ok_or_else(|| format!("{}: ciphertext must be an ArrayList<int>", NAME))?;
    let tag = int_array_bytes(args, 3)
        .ok_or_else(|| format!("{}: tag must be an ArrayList<int>", NAME))?;
    let (key, iv) = gcm_setup(args, NAME)?;
    if iv.is_empty() {
        return Err(format!("{}: iv must not be empty", NAME));
    }
    let h = u128::from_be_bytes(aes_encrypt_block(&key, &[0u8; 16])?);
    let j0 = gcm_j0(h, &iv);
    let expected = gcm_tag(h, j0, &[], &ciphertext, &key)?;
    // Constant-time tag comparison.
    let mut diff = (tag.len() != 16) as u8;
    for (i, want) in expected.iter().enumerate() {
        let got = tag.get(i).copied().unwrap_or(0);
        diff |= got ^ want;
    }
    if diff != 0 {
        return Ok(bytes_value(&[]));
    }
    Ok(bytes_value(&gcm_ctr(&key, j0, &ciphertext)?))
}

#[cfg(test)]
mod cryptoext_native_tests {
    use super::*;

    fn latin(bytes: &[u8]) -> Value {
        Value::String(Rc::new(bytes.iter().map(|&b| b as char).collect()))
    }

    fn as_bytes(v: &Value) -> Vec<u8> {
        match v {
            Value::String(s) => string_to_bytes(s),
            other => panic!("expected string, got {}", other.type_name()),
        }
    }

    fn hex(s: &str) -> Vec<u8> {
        assert!(s.len().is_multiple_of(2));
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
            .collect()
    }

    const SEED_A: [u8; 32] = [
        0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E,
        0x0F, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C,
        0x1D, 0x1E, 0x1F, 0x20,
    ];
    const SEED_B: [u8; 32] = [
        0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9, 0xAA, 0xAB, 0xAC, 0xAD, 0xAE,
        0xAF, 0xB0, 0xB1, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0xBB, 0xBC,
        0xBD, 0xBE, 0xBF, 0xC0,
    ];

    #[test]
    fn ed25519_sign_verify_roundtrip() {
        let msg = b"titrate signs this";
        let sig = native_cryptoext_ed25519_sign(&[latin(&SEED_A), latin(msg)]).expect("sign");
        assert_eq!(as_bytes(&sig).len(), 64);
        let pubkey = ed25519_dalek::SigningKey::from_bytes(&SEED_A).verifying_key();
        let ok = native_cryptoext_ed25519_verify(&[
            latin(pubkey.as_bytes()),
            latin(msg),
            sig.clone(),
        ])
        .expect("verify");
        assert_eq!(ok, Value::Bool(true));
    }

    #[test]
    fn ed25519_deterministic() {
        let a = native_cryptoext_ed25519_sign(&[latin(&SEED_A), latin(b"m")]).expect("s");
        let b = native_cryptoext_ed25519_sign(&[latin(&SEED_A), latin(b"m")]).expect("s");
        assert_eq!(a, b);
    }

    #[test]
    fn ed25519_tamper_fails() {
        let sig = native_cryptoext_ed25519_sign(&[latin(&SEED_A), latin(b"original")]).expect("s");
        let pubkey = ed25519_dalek::SigningKey::from_bytes(&SEED_A).verifying_key();
        let bad_msg = native_cryptoext_ed25519_verify(&[
            latin(pubkey.as_bytes()),
            latin(b"tampered"),
            sig,
        ])
        .expect("verify");
        assert_eq!(bad_msg, Value::Bool(false));
    }

    #[test]
    fn ed25519_wrong_key_fails() {
        let sig = native_cryptoext_ed25519_sign(&[latin(&SEED_A), latin(b"m")]).expect("s");
        let other = ed25519_dalek::SigningKey::from_bytes(&SEED_B).verifying_key();
        let ok = native_cryptoext_ed25519_verify(&[latin(other.as_bytes()), latin(b"m"), sig])
            .expect("verify");
        assert_eq!(ok, Value::Bool(false));
    }

    #[test]
    fn ed25519_bad_sizes_error() {
        assert!(native_cryptoext_ed25519_sign(&[latin(&[1u8; 31]), latin(b"m")]).is_err());
        assert!(native_cryptoext_ed25519_sign(&[latin(&SEED_A)]).is_err());
        let sig = native_cryptoext_ed25519_sign(&[latin(&SEED_A), latin(b"m")]).expect("s");
        let pubkey = ed25519_dalek::SigningKey::from_bytes(&SEED_A).verifying_key();
        assert!(native_cryptoext_ed25519_verify(&[
            latin(&[9u8; 31]),
            latin(b"m"),
            sig.clone()
        ])
        .is_err());
        assert!(native_cryptoext_ed25519_verify(&[
            latin(pubkey.as_bytes()),
            latin(b"m"),
            latin(&[9u8; 63])
        ])
        .is_err());
    }

    #[test]
    fn ed25519_libsodium_secret_accepted() {
        let signing = ed25519_dalek::SigningKey::from_bytes(&SEED_A);
        let mut sk64 = signing.to_bytes().to_vec();
        sk64.extend_from_slice(signing.verifying_key().as_bytes());
        let sig = native_cryptoext_ed25519_sign(&[latin(&sk64), latin(b"m")]).expect("sign");
        assert_eq!(as_bytes(&sig).len(), 64);
    }

    fn x25519_pub(seed: &[u8; 32]) -> Vec<u8> {
        x25519_dalek::PublicKey::from(&x25519_dalek::StaticSecret::from(*seed))
            .as_bytes()
            .to_vec()
    }

    #[test]
    fn x25519_dh_symmetry() {
        let pub_a = x25519_pub(&SEED_A);
        let pub_b = x25519_pub(&SEED_B);
        let s1 = native_cryptoext_curve25519_key_exchange(&[latin(&SEED_A), latin(&pub_b)])
            .expect("dh");
        let s2 = native_cryptoext_curve25519_key_exchange(&[latin(&SEED_B), latin(&pub_a)])
            .expect("dh");
        assert_eq!(as_bytes(&s1).len(), 32);
        assert_eq!(s1, s2);
    }

    #[test]
    fn x25519_bad_sizes_error() {
        let pub_a = x25519_pub(&SEED_A);
        assert!(native_cryptoext_curve25519_key_exchange(&[latin(&[1u8; 31]), latin(&pub_a)])
            .is_err());
        assert!(native_cryptoext_curve25519_key_exchange(&[latin(&SEED_A), latin(&[1u8; 31])])
            .is_err());
    }

    const CHACHA_KEY: [u8; 32] = [0x42; 32];
    const CHACHA_NONCE: [u8; 12] = [0x24; 12];

    #[test]
    fn chacha_roundtrip() {
        let pt = b"chacha20-poly1305 secret payload";
        let ct = native_cryptoext_chacha20_poly1305_encrypt(&[
            latin(&CHACHA_KEY),
            latin(&CHACHA_NONCE),
            latin(pt),
        ])
        .expect("enc");
        // Ciphertext is plaintext + 16-byte tag.
        assert_eq!(as_bytes(&ct).len(), pt.len() + 16);
        let back = native_cryptoext_chacha20_poly1305_decrypt(&[
            latin(&CHACHA_KEY),
            latin(&CHACHA_NONCE),
            ct,
        ])
        .expect("dec");
        assert_eq!(as_bytes(&back), pt);
    }

    #[test]
    fn chacha_wrong_key_or_nonce_fails() {
        let ct = native_cryptoext_chacha20_poly1305_encrypt(&[
            latin(&CHACHA_KEY),
            latin(&CHACHA_NONCE),
            latin(b"data"),
        ])
        .expect("enc");
        let mut bad_key = CHACHA_KEY;
        bad_key[0] ^= 0xFF;
        assert!(native_cryptoext_chacha20_poly1305_decrypt(&[
            latin(&bad_key),
            latin(&CHACHA_NONCE),
            ct.clone()
        ])
        .is_err());
        let mut bad_nonce = CHACHA_NONCE;
        bad_nonce[0] ^= 0xFF;
        assert!(native_cryptoext_chacha20_poly1305_decrypt(&[
            latin(&CHACHA_KEY),
            latin(&bad_nonce),
            ct.clone()
        ])
        .is_err());
        let mut bad_ct = as_bytes(&ct);
        bad_ct[0] ^= 0xFF;
        assert!(native_cryptoext_chacha20_poly1305_decrypt(&[
            latin(&CHACHA_KEY),
            latin(&CHACHA_NONCE),
            latin(&bad_ct)
        ])
        .is_err());
    }

    #[test]
    fn chacha_bad_sizes_error() {
        assert!(native_cryptoext_chacha20_poly1305_encrypt(&[
            latin(&[1u8; 31]),
            latin(&CHACHA_NONCE),
            latin(b"x")
        ])
        .is_err());
        assert!(native_cryptoext_chacha20_poly1305_encrypt(&[
            latin(&CHACHA_KEY),
            latin(&[1u8; 11]),
            latin(b"x")
        ])
        .is_err());
    }

    #[test]
    fn hkdf_rfc5869_case1() {
        // RFC 5869 Appendix A Test Case 1 (SHA-256).
        let ikm = hex("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b");
        let salt = hex("000102030405060708090a0b0c");
        let info = hex("f0f1f2f3f4f5f6f7f8f9");
        let prk = native_cryptoext_hkdf_extract(&[latin(&salt), latin(&ikm)]).expect("extract");
        assert_eq!(
            as_bytes(&prk),
            hex("077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5")
        );
        let okm =
            native_cryptoext_hkdf_expand(&[prk, latin(&info), Value::Int(42)]).expect("expand");
        assert_eq!(
            as_bytes(&okm),
            hex("3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865")
        );
    }

    #[test]
    fn hkdf_expand_length_rules() {
        let prk = native_cryptoext_hkdf_extract(&[latin(b"salt"), latin(b"ikm")]).expect("e");
        assert_eq!(as_bytes(&native_cryptoext_hkdf_expand(&[prk.clone(), latin(b"i"), Value::Int(1)]).expect("e")).len(), 1);
        assert_eq!(as_bytes(&native_cryptoext_hkdf_expand(&[prk.clone(), latin(b"i"), Value::Int(100)]).expect("e")).len(), 100);
        assert!(native_cryptoext_hkdf_expand(&[prk.clone(), latin(b"i"), Value::Int(0)]).is_err());
        assert!(native_cryptoext_hkdf_expand(&[prk, latin(b"i"), Value::Int(8161)]).is_err());
    }

    #[test]
    fn hkdf_short_prk_rejected() {
        assert!(native_cryptoext_hkdf_expand(&[latin(b"too short"), latin(b"i"), Value::Int(32)])
            .is_err());
    }

    #[test]
    fn hkdf_deterministic() {
        let a = native_cryptoext_hkdf_extract(&[latin(b"s"), latin(b"k")]).expect("e");
        let b = native_cryptoext_hkdf_extract(&[latin(b"s"), latin(b"k")]).expect("e");
        assert_eq!(a, b);
    }

    #[test]
    fn aes_gcm_nist_vectors() {
        // NIST SP 800-38D test cases: (key, iv, plaintext, ciphertext||tag).
        let cases: &[(&str, &str, &str, &str)] = &[
            (
                "00000000000000000000000000000000",
                "000000000000000000000000",
                "",
                "58e2fccefa7e3061367f1d57a4e7455a",
            ),
            (
                "00000000000000000000000000000000",
                "000000000000000000000000",
                "00000000000000000000000000000000",
                "0388dace60b6a392f328c2b971b2fe78ab6e47d42cec13bdf53a67b21257bddf",
            ),
            (
                "feffe9928665731c6d6a8f9467308308",
                "cafebabefacedbaddecaf888",
                "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b391aafd255",
                "42831ec2217774244b7221b784d0d49ce3aa212f2c02a4e035c17e2329aca12e21d514b25466931c7d8f6a5aac84aa051ba30b396a0aac973d58e091473f59854d5c2af327cd64a62cf35abd2ba6fab4",
            ),
            // Non-96-bit IV exercises the GHASH-derived J0 path.
            (
                "feffe9928665731c6d6a8f9467308308",
                "cafebabefacedbad",
                "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a72",
                "61353b4c2806934a777ff51fa22a4755699b2a714fcdc6f83766e5f97b6c7423c6d34d73a747d7d12a200a2776ab9ebd",
            ),
            (
                "000102030405060708090a0b0c0d0e0f1011121314151617",
                "000000000000000000000000",
                "00112233445566778899aabbccddeeff",
                "db1230b8f318425b0bdbe89d3b17cb396c864f0e916e6fe66995849303e16991",
            ),
            (
                "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
                "000000000000000000000000",
                "00112233445566778899aabbccddeeff",
                "0ead97edf179e5ca8031038ed4f17f66c86f7dfba91470fc990a144a2813ca01",
            ),
        ];
        for &(key, iv, pt, expected) in cases {
            let out = native_aes_gcm_encrypt(&[
                int_array(&hex(pt)),
                int_array(&hex(key)),
                int_array(&hex(iv)),
            ])
            .expect("gcm encrypt");
            assert_eq!(value_bytes(&out), hex(expected), "key {}", key);

            let expected = hex(expected);
            let (ct, tag) = expected.split_at(expected.len() - 16);
            let back = native_aes_gcm_decrypt(&[
                int_array(ct),
                int_array(&hex(key)),
                int_array(&hex(iv)),
                int_array(tag),
            ])
            .expect("gcm decrypt");
            assert_eq!(value_bytes(&back), hex(pt));
        }
    }

    #[test]
    fn aes_gcm_rejects_tampered_tag() {
        let key = int_array(&[0u8; 16]);
        let iv = int_array(&[0u8; 12]);
        let out = native_aes_gcm_encrypt(&[int_array(b"secret"), key.clone(), iv.clone()])
            .expect("encrypt");
        let mut bytes = value_bytes(&out);
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        let tampered = native_aes_gcm_decrypt(&[
            int_array(&bytes[..bytes.len() - 16]),
            key,
            iv,
            int_array(&bytes[last - 15..]),
        ])
        .expect("decrypt");
        assert_eq!(value_bytes(&tampered), Vec::<u8>::new());
    }

    #[test]
    fn des_crypt_vectors() {
        let cases: &[(&[u8], &str, &str)] = &[
            (b"password", "ab", "abJnggxhB/yWI"),
            (b"password", ".a", ".a/xezhRLXhMk"),
            (b"hello", "XY", "XYxpzbzwmG6cY"),
            (b"a", "aB", "aB8rCPp8cvsVQ"),
        ];
        for &(pw, salt, expected) in cases {
            let got = native_cryptoext_des_crypt(&[latin(pw), latin(salt.as_bytes())]).expect("des");
            assert_eq!(got, Value::String(Rc::new(expected.to_string())));
        }
    }

    #[test]
    fn bcrypt_crypt_vectors() {
        let cases: &[(&[u8], &str, &str)] = &[
            (b"a", "$2b$10$k87L/MF28Q673VKh8/cPi.",
             "$2b$10$k87L/MF28Q673VKh8/cPi.SUl7MU/rWuSiIDDFayrKk/1tBsSQu4u"),
            (b"abc", "$2b$10$WvvTPHKwdBJ3uk0Z37EMR.",
             "$2b$10$WvvTPHKwdBJ3uk0Z37EMR.hLA2W6N9AEBhEgrAOljy2Ae5MtaSIUi"),
        ];
        for &(pw, salt, expected) in cases {
            let got = native_cryptoext_bcrypt_crypt(&[latin(pw), latin(salt.as_bytes())]).expect("bcrypt");
            assert_eq!(got, Value::String(Rc::new(expected.to_string())));
        }
    }

    #[test]
    fn bcrypt_crypt_rejects_bad_salt() {
        assert!(native_cryptoext_bcrypt_crypt(&[latin(b"pw"), latin(b"$2a$10$......................")]).is_err());
        assert!(native_cryptoext_bcrypt_crypt(&[latin(b"pw"), latin(b"$2b$10$short")]).is_err());
    }

    fn int_array(bytes: &[u8]) -> Value {
        Value::Array {
            elements: bytes.iter().map(|&b| Value::Int(b as i32)).collect(),
        }
    }

    fn value_bytes(v: &Value) -> Vec<u8> {
        match v {
            Value::Array { elements } => elements
                .iter()
                .map(|e| e.to_i64().expect("byte") as u8)
                .collect(),
            other => panic!("expected array, got {}", other.type_name()),
        }
    }

    #[test]
    fn aes_encrypt_nist_vectors() {
        let block = hex("00112233445566778899aabbccddeeff");
        let cases: &[(&str, &str)] = &[
            ("000102030405060708090a0b0c0d0e0f", "69c4e0d86a7b0430d8cdb78070b4c55a"),
            ("000102030405060708090a0b0c0d0e0f1011121314151617", "dda97ca4864cdfe06eaf70a0ec0d7191"),
            ("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f", "8ea2b7ca516745bfeafc49904b496089"),
        ];
        for &(key, expected) in cases {
            let ct = native_aes_encrypt(&[int_array(&block), int_array(&hex(key))]).expect("enc");
            assert_eq!(value_bytes(&ct), hex(expected), "key {}", key);
            let pt = native_aes_decrypt(&[ct, int_array(&hex(key))]).expect("dec");
            assert_eq!(value_bytes(&pt), block);
        }
    }

    #[test]
    fn aes_invalid_sizes_return_empty() {
        let block = int_array(&[0u8; 16]);
        let empty = Value::Array { elements: Vec::new() };
        // bad key sizes
        for keylen in [0usize, 15, 17, 31, 33] {
            let key = int_array(&vec![0u8; keylen]);
            assert_eq!(native_aes_encrypt(&[block.clone(), key.clone()]).expect("enc"), empty);
            assert_eq!(native_aes_decrypt(&[block.clone(), key]).expect("dec"), empty);
        }
        // bad block sizes
        for blocklen in [0usize, 15, 17] {
            let b = int_array(&vec![0u8; blocklen]);
            let key = int_array(&[0u8; 16]);
            assert_eq!(native_aes_encrypt(&[b, key]).expect("enc"), empty);
        }
    }
}


