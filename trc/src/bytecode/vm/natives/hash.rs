// Titrate Alpha 0.2 – bytecode virtual machine: hash natives
// Precision in every step – richie-rich90454, 2026

use super::super::super::value::Value;
use super::NativeContext;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{LazyLock, Mutex as StdMutex};
use md5::{Digest, Md5};
use sha1::Sha1;
use sha2::{Sha224, Sha256, Sha384, Sha512};
use sha3::Sha3_224;
use sha3::Sha3_256;
use sha3::Sha3_384;
use sha3::Sha3_512;
use blake2::{Blake2b512, Blake2s256};
use crc32fast::Hasher as Crc32Hasher;
use keccak::Keccak;

// Lowercase hex of a digest. digest 0.11 returns hybrid_array::Array, which has
// no LowerHex impl (generic-array's was zero-padded, so keep that exact format).
fn hex<T: AsRef<[u8]>>(bytes: T) -> String {
    bytes.as_ref().iter().map(|b| format!("{:02x}", b)).collect()
}

// ---------------------------------------------------------------------------
// One-shot hash functions
// ---------------------------------------------------------------------------

pub(crate) fn native_hash_md5(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::String(s)) => {
            let mut hasher = Md5::new();
            hasher.update(s.as_bytes());
            let result = hasher.finalize();
            Ok(Value::String(Rc::new(hex(result))))
        }
        _ => Err("Hash_md5: expected a String argument".to_string()),
    }
}

pub(crate) fn native_hash_sha1(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::String(s)) => {
            let mut hasher = Sha1::new();
            hasher.update(s.as_bytes());
            let result = hasher.finalize();
            Ok(Value::String(Rc::new(hex(result))))
        }
        _ => Err("Hash_sha1: expected a String argument".to_string()),
    }
}

pub(crate) fn native_hash_sha256(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::String(s)) => {
            let mut hasher = Sha256::new();
            hasher.update(s.as_bytes());
            let result = hasher.finalize();
            Ok(Value::String(Rc::new(hex(result))))
        }
        _ => Err("Hash_sha256: expected a String argument".to_string()),
    }
}

pub(crate) fn native_hash_sha384(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::String(s)) => {
            let mut hasher = Sha384::new();
            hasher.update(s.as_bytes());
            let result = hasher.finalize();
            Ok(Value::String(Rc::new(hex(result))))
        }
        _ => Err("Hash_sha384: expected a String argument".to_string()),
    }
}

pub(crate) fn native_hash_sha512(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::String(s)) => {
            let mut hasher = Sha512::new();
            hasher.update(s.as_bytes());
            let result = hasher.finalize();
            Ok(Value::String(Rc::new(hex(result))))
        }
        _ => Err("Hash_sha512: expected a String argument".to_string()),
    }
}

pub(crate) fn native_hash_sha3_256(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::String(s)) => {
            let mut hasher = Sha3_256::new();
            hasher.update(s.as_bytes());
            let result = hasher.finalize();
            Ok(Value::String(Rc::new(hex(result))))
        }
        _ => Err("Hash_sha3_256: expected a String argument".to_string()),
    }
}

pub(crate) fn native_hash_sha3_384(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::String(s)) => {
            let mut hasher = Sha3_384::new();
            hasher.update(s.as_bytes());
            let result = hasher.finalize();
            Ok(Value::String(Rc::new(hex(result))))
        }
        _ => Err("Hash_sha3_384: expected a String argument".to_string()),
    }
}

pub(crate) fn native_hash_sha3_512(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::String(s)) => {
            let mut hasher = Sha3_512::new();
            hasher.update(s.as_bytes());
            let result = hasher.finalize();
            Ok(Value::String(Rc::new(hex(result))))
        }
        _ => Err("Hash_sha3_512: expected a String argument".to_string()),
    }
}

pub(crate) fn native_hash_blake2b(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::String(s)) => {
            let mut hasher = Blake2b512::new();
            hasher.update(s.as_bytes());
            let result = hasher.finalize();
            Ok(Value::String(Rc::new(hex(result))))
        }
        _ => Err("Hash_blake2b: expected a String argument".to_string()),
    }
}

pub(crate) fn native_hash_blake2s(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::String(s)) => {
            let mut hasher = Blake2s256::new();
            hasher.update(s.as_bytes());
            let result = hasher.finalize();
            Ok(Value::String(Rc::new(hex(result))))
        }
        _ => Err("Hash_blake2s: expected a String argument".to_string()),
    }
}

pub(crate) fn native_hash_crc32(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::String(s)) => {
            let mut hasher = Crc32Hasher::new();
            hasher.update(s.as_bytes());
            let checksum = hasher.finalize();
            Ok(Value::String(Rc::new(format!("{:08x}", checksum))))
        }
        _ => Err("Hash_crc32: expected a String argument".to_string()),
    }
}

pub(crate) fn native_hash_sha224(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::String(s)) => {
            let mut hasher = Sha224::new();
            hasher.update(s.as_bytes());
            let result = hasher.finalize();
            Ok(Value::String(Rc::new(hex(result))))
        }
        _ => Err("Hash_sha224: expected a String argument".to_string()),
    }
}

pub(crate) fn native_hash_sha3_224(args: &[Value]) -> Result<Value, String> {
    match args.first() {
        Some(Value::String(s)) => {
            let mut hasher = Sha3_224::new();
            hasher.update(s.as_bytes());
            let result = hasher.finalize();
            Ok(Value::String(Rc::new(hex(result))))
        }
        _ => Err("Hash_sha3_224: expected a String argument".to_string()),
    }
}

// SHAKE is a Keccak sponge with 0x1F domain padding. sha3 0.12 moved the Shake
// types to the `shake` crate, so drive the sponge directly through the keccak
// permutation already in our dependency tree instead of pulling a new crate.
fn shake_xof(rate: usize, input: &[u8], out_len: usize) -> Vec<u8> {
    let keccak = Keccak::new();
    let mut state = [0u64; 25];
    let mut pos = 0;
    for &b in input {
        state[pos / 8] ^= u64::from(b) << (8 * (pos % 8));
        pos += 1;
        if pos == rate {
            keccak.with_f1600(|f| f(&mut state));
            pos = 0;
        }
    }
    state[pos / 8] ^= 0x1f_u64 << (8 * (pos % 8));
    state[rate / 8 - 1] ^= 1 << 63;
    keccak.with_f1600(|f| f(&mut state));

    let mut out = Vec::with_capacity(out_len);
    while out.len() < out_len {
        let take = (out_len - out.len()).min(rate);
        for i in 0..take {
            out.push((state[i / 8] >> (8 * (i % 8))) as u8);
        }
        if out.len() < out_len {
            keccak.with_f1600(|f| f(&mut state));
        }
    }
    out
}

pub(crate) fn native_hash_shake128_ctx(ctx: &NativeContext, args: &[Value]) -> Result<Value, String> {
    let input = match args.first() {
        Some(Value::String(s)) => s.as_bytes(),
        _ => return Err("Hash_shake128: expected String input and Int length".to_string()),
    };
    let length_value = match args.get(1) {
        Some(Value::Int(n)) => *n as i64,
        Some(Value::Long(n)) => *n,
        _ => return Err("Hash_shake128: expected Int length as second argument".to_string()),
    };
    let length = super::checked_len_ctx(ctx,length_value, "Hash_shake128")?;
    let buf = shake_xof(168, input, length);
    Ok(Value::String(Rc::new(buf.iter().map(|b| format!("{:02x}", b)).collect())))
}

pub(crate) fn native_hash_shake256_ctx(ctx: &NativeContext, args: &[Value]) -> Result<Value, String> {
    let input = match args.first() {
        Some(Value::String(s)) => s.as_bytes(),
        _ => return Err("Hash_shake256: expected String input and Int length".to_string()),
    };
    let length_value = match args.get(1) {
        Some(Value::Int(n)) => *n as i64,
        Some(Value::Long(n)) => *n,
        _ => return Err("Hash_shake256: expected Int length as second argument".to_string()),
    };
    let length = super::checked_len_ctx(ctx,length_value, "Hash_shake256")?;
    let buf = shake_xof(136, input, length);
    Ok(Value::String(Rc::new(buf.iter().map(|b| format!("{:02x}", b)).collect())))
}

/// Constant-time comparison of two hex digest strings to prevent timing attacks.
pub(crate) fn native_hmac_compare_digest(args: &[Value]) -> Result<Value, String> {
    let a = match args.first() {
        Some(Value::String(s)) => s.as_bytes(),
        _ => return Err("Hmac_compareDigest: expected two String arguments".to_string()),
    };
    let b = match args.get(1) {
        Some(Value::String(s)) => s.as_bytes(),
        _ => return Err("Hmac_compareDigest: expected two String arguments".to_string()),
    };
    // Constant-time comparison: no branching on secret data.
    // Accumulate both length difference and byte differences into one result.
    let len = a.len().max(b.len());
    let mut result: u8 = (a.len() != b.len()) as u8;
    for i in 0..len {
        let va = if i < a.len() { a[i] } else { 0 };
        let vb = if i < b.len() { b[i] } else { 0 };
        result |= va ^ vb;
    }
    Ok(Value::Bool(result == 0))
}

/// HMAC-SHA256 over (key, message), returned as an ArrayList<int> of bytes.
pub(crate) fn native_hmac_compute(args: &[Value]) -> Result<Value, String> {
    if args.len() < 2 {
        return Err("Hmac_compute: expected 2 arguments (key, message)".to_string());
    }
    let to_bytes = |v: &Value| -> Vec<u8> {
        match v {
            Value::String(s) => s.as_bytes().to_vec(),
            other => other.display_string().into_bytes(),
        }
    };
    let key = to_bytes(&args[0]);
    let message = to_bytes(&args[1]);
    const BLOCK: usize = 64;
    let mut key_block = if key.len() > BLOCK {
        Sha256::digest(&key).to_vec()
    } else {
        key
    };
    key_block.resize(BLOCK, 0);
    let mut inner = Sha256::new();
    let ipad: Vec<u8> = key_block.iter().map(|b| b ^ 0x36).collect();
    inner.update(&ipad);
    inner.update(&message);
    let inner_digest = inner.finalize();
    let mut outer = Sha256::new();
    let opad: Vec<u8> = key_block.iter().map(|b| b ^ 0x5c).collect();
    outer.update(&opad);
    outer.update(inner_digest);
    let digest = outer.finalize();
    Ok(Value::Array {
        elements: digest.iter().map(|b| Value::Int(*b as i32)).collect(),
    })
}

// ---------------------------------------------------------------------------
// Incremental Hasher – handle-based registry with enum dispatch
// ---------------------------------------------------------------------------

/// Enum wrapping the different hasher state machines.
/// Since `Digest` is not object-safe, we dispatch manually.
enum HasherState {
    Md5(Md5),
    Sha1(Sha1),
    Sha224(Sha224),
    Sha256(Sha256),
    Sha384(Sha384),
    Sha512(Sha512),
    Sha3_224(Sha3_224),
    Sha3_256(Sha3_256),
    Sha3_384(Sha3_384),
    Sha3_512(Sha3_512),
    Blake2b(Blake2b512),
    Blake2s(Blake2s256),
}

impl HasherState {
    #[allow(dead_code)]
    fn algorithm_name(&self) -> &'static str {
        match self {
            HasherState::Md5(_) => "md5",
            HasherState::Sha1(_) => "sha1",
            HasherState::Sha224(_) => "sha224",
            HasherState::Sha256(_) => "sha256",
            HasherState::Sha384(_) => "sha384",
            HasherState::Sha512(_) => "sha512",
            HasherState::Sha3_224(_) => "sha3-224",
            HasherState::Sha3_256(_) => "sha3-256",
            HasherState::Sha3_384(_) => "sha3-384",
            HasherState::Sha3_512(_) => "sha3-512",
            HasherState::Blake2b(_) => "blake2b",
            HasherState::Blake2s(_) => "blake2s",
        }
    }

    fn update(&mut self, data: &[u8]) {
        match self {
            HasherState::Md5(h) => h.update(data),
            HasherState::Sha1(h) => h.update(data),
            HasherState::Sha224(h) => h.update(data),
            HasherState::Sha256(h) => h.update(data),
            HasherState::Sha384(h) => h.update(data),
            HasherState::Sha512(h) => h.update(data),
            HasherState::Sha3_224(h) => h.update(data),
            HasherState::Sha3_256(h) => h.update(data),
            HasherState::Sha3_384(h) => h.update(data),
            HasherState::Sha3_512(h) => h.update(data),
            HasherState::Blake2b(h) => h.update(data),
            HasherState::Blake2s(h) => h.update(data),
        }
    }

    /// Finalize and return hex digest, then reset the hasher to initial state.
    fn hex_digest_and_reset(&mut self) -> String {
        match self {
            HasherState::Md5(h) => {
                let result = h.finalize_reset();
                hex(result)
            }
            HasherState::Sha1(h) => {
                let result = h.finalize_reset();
                hex(result)
            }
            HasherState::Sha224(h) => {
                let result = h.finalize_reset();
                hex(result)
            }
            HasherState::Sha256(h) => {
                let result = h.finalize_reset();
                hex(result)
            }
            HasherState::Sha384(h) => {
                let result = h.finalize_reset();
                hex(result)
            }
            HasherState::Sha512(h) => {
                let result = h.finalize_reset();
                hex(result)
            }
            HasherState::Sha3_224(h) => {
                let result = h.finalize_reset();
                hex(result)
            }
            HasherState::Sha3_256(h) => {
                let result = h.finalize_reset();
                hex(result)
            }
            HasherState::Sha3_384(h) => {
                let result = h.finalize_reset();
                hex(result)
            }
            HasherState::Sha3_512(h) => {
                let result = h.finalize_reset();
                hex(result)
            }
            HasherState::Blake2b(h) => {
                let result = h.finalize_reset();
                hex(result)
            }
            HasherState::Blake2s(h) => {
                let result = h.finalize_reset();
                hex(result)
            }
        }
    }

    /// Finalize and return raw bytes as a string, then reset the hasher.
    fn digest_and_reset(&mut self) -> Vec<u8> {
        match self {
            HasherState::Md5(h) => h.finalize_reset().to_vec(),
            HasherState::Sha1(h) => h.finalize_reset().to_vec(),
            HasherState::Sha224(h) => h.finalize_reset().to_vec(),
            HasherState::Sha256(h) => h.finalize_reset().to_vec(),
            HasherState::Sha384(h) => h.finalize_reset().to_vec(),
            HasherState::Sha512(h) => h.finalize_reset().to_vec(),
            HasherState::Sha3_224(h) => h.finalize_reset().to_vec(),
            HasherState::Sha3_256(h) => h.finalize_reset().to_vec(),
            HasherState::Sha3_384(h) => h.finalize_reset().to_vec(),
            HasherState::Sha3_512(h) => h.finalize_reset().to_vec(),
            HasherState::Blake2b(h) => h.finalize_reset().to_vec(),
            HasherState::Blake2s(h) => h.finalize_reset().to_vec(),
        }
    }

    /// Reset the hasher to initial state without finalizing.
    fn reset(&mut self) {
        match self {
            HasherState::Md5(h) => h.reset(),
            HasherState::Sha1(h) => h.reset(),
            HasherState::Sha224(h) => h.reset(),
            HasherState::Sha256(h) => h.reset(),
            HasherState::Sha384(h) => h.reset(),
            HasherState::Sha512(h) => h.reset(),
            HasherState::Sha3_224(h) => h.reset(),
            HasherState::Sha3_256(h) => h.reset(),
            HasherState::Sha3_384(h) => h.reset(),
            HasherState::Sha3_512(h) => h.reset(),
            HasherState::Blake2b(h) => h.reset(),
            HasherState::Blake2s(h) => h.reset(),
        }
    }
}

fn new_hasher_state(algorithm: &str) -> Result<HasherState, String> {
    match algorithm {
        "md5" => Ok(HasherState::Md5(Md5::new())),
        "sha1" => Ok(HasherState::Sha1(Sha1::new())),
        "sha224" => Ok(HasherState::Sha224(Sha224::new())),
        "sha256" => Ok(HasherState::Sha256(Sha256::new())),
        "sha384" => Ok(HasherState::Sha384(Sha384::new())),
        "sha512" => Ok(HasherState::Sha512(Sha512::new())),
        "sha3-224" => Ok(HasherState::Sha3_224(Sha3_224::new())),
        "sha3-256" => Ok(HasherState::Sha3_256(Sha3_256::new())),
        "sha3-384" => Ok(HasherState::Sha3_384(Sha3_384::new())),
        "sha3-512" => Ok(HasherState::Sha3_512(Sha3_512::new())),
        "blake2b" => Ok(HasherState::Blake2b(Blake2b512::new())),
        "blake2s" => Ok(HasherState::Blake2s(Blake2s256::new())),
        _ => Err(format!(
            "Hasher_new: unsupported algorithm '{}'. Supported: md5, sha1, sha224, sha256, sha384, sha512, sha3-224, sha3-256, sha3-384, sha3-512, blake2b, blake2s",
            algorithm
        )),
    }
}

static HASHER_REGISTRY: LazyLock<StdMutex<HashMap<i64, HasherState>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));
static HASHER_NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

pub(crate) fn native_hasher_new(args: &[Value]) -> Result<Value, String> {
    let algorithm = match args.first() {
        Some(Value::String(s)) => s.as_str(),
        _ => return Err("Hasher_new: expected a String algorithm argument".to_string()),
    };
    let state = new_hasher_state(algorithm)?;
    let handle = HASHER_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    let mut registry = super::lock_registry(&HASHER_REGISTRY)?;
    registry.insert(handle, state);
    Ok(Value::Long(handle))
}

pub(crate) fn native_hasher_update(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Hasher_update: expected an Int/Long handle as first argument".to_string()),
    };
    let data = match args.get(1) {
        Some(Value::String(s)) => s.as_bytes().to_vec(),
        _ => return Err("Hasher_update: expected a String data argument".to_string()),
    };
    let mut registry = super::lock_registry(&HASHER_REGISTRY)?;
    let hasher = registry
        .get_mut(&handle)
        .ok_or_else(|| "Hasher_update: invalid handle".to_string())?;
    hasher.update(&data);
    Ok(Value::Null)
}

pub(crate) fn native_hasher_digest(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Hasher_digest: expected an Int/Long handle".to_string()),
    };
    let mut registry = super::lock_registry(&HASHER_REGISTRY)?;
    let hasher = registry
        .get_mut(&handle)
        .ok_or_else(|| "Hasher_digest: invalid handle".to_string())?;
    let bytes = hasher.digest_and_reset();
    // Return hex-encoded string to avoid byte corruption for values > 127
    let s: String = bytes.iter().map(|b| format!("{:02x}", b)).collect();
    Ok(Value::String(Rc::new(s)))
}

pub(crate) fn native_hasher_hex_digest(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Hasher_hexDigest: expected an Int/Long handle".to_string()),
    };
    let mut registry = super::lock_registry(&HASHER_REGISTRY)?;
    let hasher = registry
        .get_mut(&handle)
        .ok_or_else(|| "Hasher_hexDigest: invalid handle".to_string())?;
    let hex = hasher.hex_digest_and_reset();
    Ok(Value::String(Rc::new(hex)))
}

pub(crate) fn native_hasher_reset(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Hasher_reset: expected an Int/Long handle".to_string()),
    };
    let mut registry = super::lock_registry(&HASHER_REGISTRY)?;
    let hasher = registry
        .get_mut(&handle)
        .ok_or_else(|| "Hasher_reset: invalid handle".to_string())?;
    hasher.reset();
    Ok(Value::Null)
}

pub(crate) fn native_hasher_close(args: &[Value]) -> Result<Value, String> {
    let handle = match args.first() {
        Some(Value::Long(h)) => *h,
        Some(Value::Int(h)) => *h as i64,
        _ => return Err("Hasher_close: expected an Int/Long handle".to_string()),
    };
    let mut registry = super::lock_registry(&HASHER_REGISTRY)?;
    registry
        .remove(&handle)
        .ok_or_else(|| "Hasher_close: invalid handle".to_string())?;
    Ok(Value::Null)
}

trusted_natives! {
    native_hash_shake128 => native_hash_shake128_ctx,
    native_hash_shake256 => native_hash_shake256_ctx,
}

#[cfg(test)]
mod hash_native_tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{:02x}", b)).collect()
    }

    fn hmac_bytes(key: &str, message: &str) -> Vec<u8> {
        match native_hmac_compute(&[
            Value::String(Rc::new(key.to_string())),
            Value::String(Rc::new(message.to_string())),
        ])
        .expect("hmac")
        {
            Value::Array { elements } => elements
                .iter()
                .map(|e| e.to_i64().expect("byte") as u8)
                .collect(),
            other => panic!("expected array, got {}", other.type_name()),
        }
    }

    #[test]
    fn hmac_sha256_rfc4231_vectors() {
        // RFC 4231 test cases 1 and 2.
        assert_eq!(
            hex(&hmac_bytes(
                &"\x0b".repeat(20),
                "Hi There"
            )),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        assert_eq!(
            hex(&hmac_bytes("Jefe", "what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn hmac_sha256_known_answer() {
        assert_eq!(
            hex(&hmac_bytes("key", "The quick brown fox jumps over the lazy dog")),
            "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
        );
    }

    #[test]
    fn hmac_compare_digest_is_constant_time_equal() {
        let a = Value::String(Rc::new("abcdef".to_string()));
        let b = Value::String(Rc::new("abcdef".to_string()));
        let c = Value::String(Rc::new("abcdeg".to_string()));
        assert_eq!(native_hmac_compare_digest(&[a.clone(), b]).expect("eq"), Value::Bool(true));
        assert_eq!(native_hmac_compare_digest(&[a, c]).expect("ne"), Value::Bool(false));
    }

    #[test]
    fn shake_matches_nist_vectors() {
        // FIPS 202 / NIST example vectors for empty input.
        assert_eq!(
            hex(&shake_xof(168, b"", 32)),
            "7f9c2ba4e88f827d616045507605853ed73b8093f6efbc88eb1a6eacfa66ef26"
        );
        assert_eq!(
            hex(&shake_xof(136, b"", 64)),
            "46b9dd2b0ba88d13233b3feb743eeb243fcd52ea62b81b82b50c27646ed5762fd75dc4ddd8c0f200cb05019d67b592f6fc821c49479ab48640292eacb3b7c4be"
        );
    }
}


