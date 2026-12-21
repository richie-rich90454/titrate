//! Deterministic fuzz harness for the LSP front end's JSON and framing code.
//!
//! Two targets from `trc::dx::lsp` are exercised:
//!
//! * the dependency-free JSON parser/writer (`Json::parse` / `Json::to_json`),
//!   fed valid documents, byte-mutated documents and random JSON-ish text;
//! * the `Content-Length` framing (`read_message` / `write_message`), fed full,
//!   truncated, header-less and byte-mutated messages over an in-memory reader.
//!
//! Malformed input must return a structured `Err`/`None`; only a panic or a
//! hang is a failure. Inputs are bounded and the generator is a fixed-seed LCG,
//! so any failure is reproducible from the iteration number alone.

use std::io::Cursor;
use std::panic::{catch_unwind, AssertUnwindSafe};

use trc::dx::lsp::{self, Json};

/// 64-bit linear congruential generator (Numerical Recipes constants).
struct Lcg {
    state: u64,
}

impl Lcg {
    fn new(seed: u64) -> Self {
        Lcg {
            state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed },
        }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.state >> 32
    }

    /// Inclusive range.
    fn range(&mut self, lo: usize, hi: usize) -> usize {
        if hi <= lo {
            return lo;
        }
        lo + (self.next_u64() as usize % (hi - lo + 1))
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        assert!(!items.is_empty(), "fuzz generator has an empty choice set");
        &items[self.range(0, items.len() - 1)]
    }

    fn boolean(&mut self) -> bool {
        self.next_u64() & 1 == 1
    }

    fn byte(&mut self) -> u8 {
        (self.next_u64() >> 32) as u8
    }
}

const NUMBERS: &[&str] = &["0", "1", "-1", "3.14", "1e3", "0.5", "-2.5e-2"];
const STRINGS: &[&str] = &["", "a", "hello", "line\nbreak", "quote\"slash\\", "é", "😀", "\u{1}"];

/// Characters that steer the parser toward its escape, surrogate and number
/// branches when assembled into random JSON-ish text.
const JSON_FRAGMENTS: &[&str] = &[
    "{", "}", "[", "]", ",", ":", "\"", "\\", "u", "d800", "dc00", "0", "1", "9", "-", "+", ".",
    "e", "E", "t", "r", "u", "e", "f", "a", "l", "s", "n", "x", " ", "\n", "\t", "\r", "\\n",
    "\\u12", "\\ud83d", "\\ude00", "null", "true", "false", "\"k\"", "\"v\"",
];

const CAP_CONTENT_LENGTH: usize = 64 * 1024;
const JSON_ITERATIONS: usize = 2_000;
const FRAMING_ITERATIONS: usize = 1_000;
const MAX_INPUT: usize = 512;

fn random_string(rng: &mut Lcg) -> String {
    if rng.boolean() {
        return rng.pick(STRINGS).to_string();
    }
    let chars = ['a', 'Z', '0', ' ', '\n', '\t', '"', '\\', 'é', '😀', '\u{1}'];
    (0..rng.range(0, 8))
        .map(|_| *rng.pick(&chars))
        .collect()
}

fn random_scalar(rng: &mut Lcg) -> Json {
    match rng.range(0, 3) {
        0 => Json::Null,
        1 => Json::Bool(rng.boolean()),
        2 => Json::Number(rng.pick(NUMBERS).to_string()),
        _ => Json::String(random_string(rng)),
    }
}

fn random_json(rng: &mut Lcg, depth: usize) -> Json {
    if depth >= 3 {
        return random_scalar(rng);
    }
    match rng.range(0, 4) {
        0 => Json::Array((0..rng.range(0, 3)).map(|_| random_json(rng, depth + 1)).collect()),
        1 => Json::Object(
            (0..rng.range(0, 3))
                .map(|_| (random_string(rng), random_json(rng, depth + 1)))
                .collect(),
        ),
        _ => random_scalar(rng),
    }
}

fn random_json_text(rng: &mut Lcg) -> String {
    let mut out = String::new();
    for _ in 0..rng.range(0, 24) {
        out.push_str(rng.pick(JSON_FRAGMENTS));
        if out.len() >= MAX_INPUT {
            break;
        }
    }
    out
}

/// Splice random bytes into `input`: flip, insert, delete and duplicate.
fn mutate_bytes(rng: &mut Lcg, input: &[u8]) -> Vec<u8> {
    let mut out = input.to_vec();
    for _ in 0..rng.range(1, 4) {
        if out.is_empty() {
            out.push(rng.byte());
            continue;
        }
        match rng.range(0, 3) {
            0 => {
                let at = rng.range(0, out.len() - 1);
                out[at] = rng.byte();
            }
            1 => {
                let at = rng.range(0, out.len());
                out.insert(at, rng.byte());
            }
            2 => {
                let at = rng.range(0, out.len() - 1);
                out.remove(at);
            }
            _ => {
                let at = rng.range(0, out.len() - 1);
                let len = rng.range(1, 4).min(out.len() - at);
                let chunk: Vec<u8> = out[at..at + len].to_vec();
                let insert_at = rng.range(0, out.len());
                out.splice(insert_at..insert_at, chunk);
            }
        }
        if out.len() > MAX_INPUT {
            out.truncate(MAX_INPUT);
        }
    }
    out
}

fn json_fuzz() {
    let mut rng = Lcg::new(0x4C53_504A_534F_4E31);
    let mut failures: Vec<String> = Vec::new();
    let mut parsed = 0usize;

    for _ in 0..JSON_ITERATIONS {
        let input = match rng.range(0, 2) {
            0 => {
                let valid = random_json(&mut rng, 0);
                let text = valid.to_json();
                match Json::parse(&text) {
                    Ok(reparsed) if reparsed == valid => parsed += 1,
                    Ok(reparsed) => failures.push(format!(
                        "round trip changed value: {:?} -> {:?}",
                        valid, reparsed
                    )),
                    Err(error) => {
                        failures.push(format!("writer output did not parse: {} :: {:?}", error, text))
                    }
                }
                text
            }
            1 => {
                let base = random_json(&mut rng, 0).to_json();
                let bytes = mutate_bytes(&mut rng, base.as_bytes());
                String::from_utf8_lossy(&bytes).into_owned()
            }
            _ => random_json_text(&mut rng),
        };

        let outcome = catch_unwind(AssertUnwindSafe(|| Json::parse(&input)));
        match outcome {
            Err(_) => failures.push(format!("Json::parse panicked on {:?}", input)),
            Ok(Ok(value)) => {
                parsed += 1;
                // Re-serializing a parsed value must parse back to the same value.
                let rendered = value.to_json();
                match Json::parse(&rendered) {
                    Ok(again) if again == value => {}
                    Ok(again) => failures.push(format!(
                        "to_json round trip changed value: {:?} -> {:?}",
                        value, again
                    )),
                    Err(error) => failures.push(format!(
                        "to_json output did not parse: {} :: {:?}",
                        error, rendered
                    )),
                }
            }
            Ok(Err(_)) => {}
        }
    }

    assert!(parsed > 0, "JSON fuzz never produced a parsable document");
    assert!(
        failures.is_empty(),
        "JSON fuzz reported {} failure(s), first ones:\n{}",
        failures.len(),
        failures.iter().take(5).cloned().collect::<Vec<_>>().join("\n")
    );
}

/// Largest `Content-Length` value spelled anywhere in `bytes`, so a mutated
/// message can never make `read_message` allocate an unbounded buffer.
fn max_content_length(bytes: &[u8]) -> usize {
    const NEEDLE: &[u8] = b"Content-Length:";
    let mut max = 0usize;
    let mut i = 0usize;
    while i + NEEDLE.len() <= bytes.len() {
        if &bytes[i..i + NEEDLE.len()] == NEEDLE {
            let mut j = i + NEEDLE.len();
            while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                j += 1;
            }
            let mut value = 0usize;
            let mut any = false;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                any = true;
                value = value
                    .saturating_mul(10)
                    .saturating_add((bytes[j] - b'0') as usize);
                j += 1;
            }
            if any {
                max = max.max(value);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    max
}

fn read_message(bytes: &[u8]) -> Result<Option<String>, std::io::Error> {
    let mut cursor = Cursor::new(bytes.to_vec());
    lsp::read_message(&mut cursor)
}

fn framing_fuzz() {
    let mut rng = Lcg::new(0x4652_414D_494E_4731);
    let mut failures: Vec<String> = Vec::new();
    let mut framed_ok = 0usize;

    for _ in 0..FRAMING_ITERATIONS {
        let body_bytes: Vec<u8> = (0..rng.range(0, 64)).map(|_| rng.byte()).collect();
        let body = String::from_utf8_lossy(&body_bytes).into_owned();
        let header = format!("Content-Length: {}\r\n\r\n", body.len());

        // A complete message returns exactly the body.
        let complete = format!("{}{}", header, body);
        match catch_unwind(AssertUnwindSafe(|| read_message(complete.as_bytes()))) {
            Err(_) => failures.push(format!("read_message panicked on {:?}", complete)),
            Ok(Ok(Some(got))) if got == body => framed_ok += 1,
            Ok(Ok(other)) => failures.push(format!(
                "read_message({:?}) returned {:?}",
                complete, other
            )),
            Ok(Err(error)) => failures.push(format!(
                "read_message({:?}) errored: {}",
                complete, error
            )),
        }

        // A truncated body is an I/O error, not a panic.
        if !body_bytes.is_empty() {
            let keep = body_bytes.len() - rng.range(1, body_bytes.len());
            let mut truncated = header.into_bytes();
            truncated.extend_from_slice(&body_bytes[..keep]);
            match catch_unwind(AssertUnwindSafe(|| read_message(&truncated))) {
                Err(_) => failures.push(format!("read_message panicked on truncated {:?}", truncated)),
                Ok(Ok(Some(_))) => {
                    failures.push(format!("truncated message returned a body: {:?}", truncated))
                }
                Ok(_) => {}
            }
        }

        // Header-less input is rejected (or seen as EOF) without panicking.
        let headerless = String::from_utf8_lossy(&mutate_bytes(&mut rng, body_bytes.as_slice()))
            .into_owned()
            + "\r\n\r\n";
        if catch_unwind(AssertUnwindSafe(|| read_message(headerless.as_bytes()))).is_err() {
            failures.push(format!("read_message panicked on header-less {:?}", headerless));
        }

        // Byte-mutated framed messages, guarded against huge Content-Length.
        let mutated = mutate_bytes(&mut rng, complete.as_bytes());
        if max_content_length(&mutated) <= CAP_CONTENT_LENGTH
            && catch_unwind(AssertUnwindSafe(|| read_message(&mutated))).is_err()
        {
            failures.push(format!("read_message panicked on mutated {:?}", mutated));
        }

        // Arbitrary bytes, same Content-Length guard.
        let arbitrary: Vec<u8> = (0..rng.range(0, 96)).map(|_| rng.byte()).collect();
        if max_content_length(&arbitrary) <= CAP_CONTENT_LENGTH
            && catch_unwind(AssertUnwindSafe(|| read_message(&arbitrary))).is_err()
        {
            failures.push(format!("read_message panicked on arbitrary {:?}", arbitrary));
        }
    }

    assert!(framed_ok > 0, "framing fuzz never read back a complete message");
    assert!(
        failures.is_empty(),
        "framing fuzz reported {} failure(s), first ones:\n{}",
        failures.len(),
        failures.iter().take(5).cloned().collect::<Vec<_>>().join("\n")
    );
}

#[test]
fn lsp_json_fuzz_never_panics() {
    json_fuzz();
}

#[test]
fn lsp_framing_fuzz_never_panics() {
    framing_fuzz();
}
