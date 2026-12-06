# AES

AES key handling, PKCS#7 padding, and ECB/CBC/CTR/GCM helpers.

```titrate
import tt::crypto2::AES;
```

## API

| Signature | Description |
|---|---|
| `AESKey.init(k: ArrayList<int>, size: int)` | Wrap a raw key and its size in bits. |
| `aesKeyFromBytes(keyBytes: ArrayList<int>): AESKey` | Build a key, deriving the bit size as `bytes * 8`. |
| `pkcs7Pad(data: ArrayList<int>, blockSize: int): ArrayList<int>` | Pad a byte list to a multiple of the block size. |
| `pkcs7Unpad(data: ArrayList<int>): ArrayList<int>` | Strip the trailing PKCS#7 padding. |
| `aesEncryptBlock(block: ArrayList<int>, key: AESKey): ArrayList<int>` | Encrypt one block. |
| `aesDecryptBlock(block: ArrayList<int>, key: AESKey): ArrayList<int>` | Decrypt one block. |
| `aesEcbEncrypt(plaintext: ArrayList<int>, key: AESKey): ArrayList<int>` | ECB mode with PKCS#7 padding. |
| `aesEcbDecrypt(ciphertext: ArrayList<int>, key: AESKey): ArrayList<int>` | ECB mode, unpadded on return. |
| `aesCbcEncrypt(plaintext: ArrayList<int>, key: AESKey, iv: ArrayList<int>): ArrayList<int>` | CBC mode with padding. |
| `aesCbcDecrypt(ciphertext: ArrayList<int>, key: AESKey, iv: ArrayList<int>): ArrayList<int>` | CBC mode, unpadded on return. |
| `encryptCTR(plaintext: ArrayList<int>, key: AESKey, iv: ArrayList<int>): ArrayList<int>` | CTR mode, no padding. |
| `decryptCTR(ciphertext: ArrayList<int>, key: AESKey, iv: ArrayList<int>): ArrayList<int>` | CTR mode (same operation as encryption). |
| `generateIV(): ArrayList<int>` | Random 16-byte IV. |
| `decryptGCM(ciphertext: string, key: string, iv: string, tag: string): string` | Hex-encoded AES-GCM decryption, returning hex. |

## Example

```titrate
import tt::crypto2::AES;
import tt::util::ArrayList;

let data: ArrayList<int> = new ArrayList<int>();
data.add(104);
data.add(105);

let padded: ArrayList<int> = pkcs7Pad(data, 16);
io::println(Integer.toString(padded.size()));               // 16
io::println(Integer.toString(pkcs7Unpad(padded).size()));  // 2
io::println(Integer.toString(generateIV().size()));         // 16
```

## Notes

- Block cipher calls require native `AES_encrypt`/`AES_decrypt`; they throw when the runtime lacks it (fail closed).
- ECB and CBC pad to 16-byte blocks; CTR does not pad because the last block may be partial.
- `decryptGCM` is the only GCM entry point exposed here; all four inputs and the output are hex strings.
- `pkcs7Unpad` returns the input unchanged when the trailing pad length is outside 1..16.
