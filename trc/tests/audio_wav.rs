//! Integration test: a synthesized tone renders to a valid PCM WAV file.
//!
//! Runs a small Titrate program through the VM that generates a sine with
//! `tt::audio::Synth` and writes it with `tt::audio::WavWriter`, then parses
//! the bytes: RIFF/WAVE structure, fmt fields, data size, and every sample
//! against the ideal sine (within 16-bit rounding tolerance).

use std::fs;
use std::path::{Path, PathBuf};

use trc::analyzer;
use trc::bytecode;
use trc::lexer;
use trc::parser;

const RATE: usize = 8000;
const FRAMES: usize = 800;
const FREQ: f64 = 440.0;
const AMP: f64 = 0.5;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("trc should be inside the workspace")
        .to_path_buf()
}

fn run_source(source: &str) -> Result<Vec<String>, String> {
    let tokens = lexer::tokenize(source).map_err(|e| format!("lexer: {}", e))?;
    let ast = parser::parse(tokens).map_err(|e| format!("parser: {}", e))?;
    let root = workspace_root();
    let imported =
        bytecode::Compiler::load_imported_programs(&ast, &root).map_err(|e| format!("imports: {}", e))?;
    let typed = analyzer::analyze_with_imports(&ast, &imported)
        .map(|(typed, _)| typed)
        .map_err(|errs| format!("analyzer: {:?}", errs))?;
    bytecode::execute_with_root(&typed, &root)
}

fn tr_string(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"")
}

fn render_tone(name: &str) -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!("titrate_audio_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create scratch dir");
    let wav = dir.join("tone.wav");

    let source = format!(
        r#"import tt::util::ArrayList;
import tt::audio::Synth;
import tt::audio::WavWriter;

public fn main(): void {{
    let synth: Synth = new Synth({rate}, {amp});
    let tone: ArrayList<double> = synth.sine({freq}, {frames});
    WavWriter.writeSamples("{path}", tone, {rate}, 16);
}}
"#,
        rate = RATE,
        amp = AMP,
        freq = FREQ,
        frames = FRAMES,
        path = tr_string(&wav),
    );

    run_source(&source).expect("program should run");
    fs::read(&wav).expect("wav written")
}

fn u32_at(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

fn u16_at(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes(b[off..off + 2].try_into().unwrap())
}

#[test]
fn synth_tone_renders_valid_wav() {
    let bytes = render_tone("wav");

    assert_eq!(&bytes[0..4], b"RIFF", "RIFF magic");
    assert_eq!(&bytes[8..12], b"WAVE", "WAVE magic");
    assert_eq!(u32_at(&bytes, 4) as usize, bytes.len() - 8, "RIFF size");

    let mut fmt_ok = false;
    let mut data: Option<&[u8]> = None;
    let mut off = 12;
    while off + 8 <= bytes.len() {
        let id = &bytes[off..off + 4];
        let size = u32_at(&bytes, off + 4) as usize;
        let body = &bytes[off + 8..off + 8 + size];
        if id == b"fmt " {
            assert_eq!(u16_at(body, 0), 1, "PCM format");
            assert_eq!(u16_at(body, 2), 1, "mono");
            assert_eq!(u32_at(body, 4) as usize, RATE, "sample rate");
            assert_eq!(u16_at(body, 14), 16, "bits per sample");
            fmt_ok = true;
        } else if id == b"data" {
            data = Some(body);
        }
        off += 8 + size + (size & 1);
    }
    assert!(fmt_ok, "fmt chunk present");

    let data = data.expect("data chunk present");
    assert_eq!(data.len(), FRAMES * 2, "data size in bytes");

    let samples: Vec<i16> = data
        .chunks_exact(2)
        .map(|p| i16::from_le_bytes([p[0], p[1]]))
        .collect();
    assert_eq!(samples.len(), FRAMES);

    // Every sample matches the ideal sine within 16-bit rounding tolerance.
    for (i, &s) in samples.iter().enumerate() {
        let ideal = (AMP * (std::f64::consts::TAU * FREQ * i as f64 / RATE as f64).sin() * 32767.0)
            .round()
            .clamp(-32768.0, 32767.0) as i16;
        let diff = (s as i32 - ideal as i32).abs();
        assert!(diff <= 3, "sample {} = {} vs ideal {} (diff {})", i, s, ideal, diff);
    }

    // A 440 Hz tone over 0.1 s crosses zero about 88 times.
    let crossings = samples.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
    assert!(
        (crossings as i32 - 88).abs() <= 4,
        "zero crossings {} not near 88",
        crossings
    );

    // Deterministic: an independent render is byte-identical.
    assert_eq!(bytes, render_tone("wav_repeat"), "render is deterministic");
}
