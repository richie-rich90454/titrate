//! Integration test: WAV playback is a documented success or error, bounded in
//! time, and never loses the rendered file.
//!
//! The host may or may not have an audio device, so the test accepts either
//! `Ok` or the exact `audio output unavailable` error, and fails if playback
//! hangs.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use trc::analyzer;
use trc::bytecode;
use trc::lexer;
use trc::parser;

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
    let imported = bytecode::Compiler::load_imported_programs(&ast, &root)
        .map_err(|e| format!("imports: {}", e))?;
    let typed = analyzer::analyze_with_imports(&ast, &imported)
        .map(|(typed, _)| typed)
        .map_err(|errs| format!("analyzer: {:?}", errs))?;
    bytecode::execute_with_root(&typed, &root)
}

fn tr_string(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"")
}

#[test]
fn audio_device_play_returns_a_documented_result_without_hanging() {
    let dir = std::env::temp_dir().join(format!("titrate_audio_play_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create scratch dir");
    let wav = dir.join("play.wav");

    let source = format!(
        r#"import tt::util::ArrayList;
import tt::audio::Synth;
import tt::audio::AudioDevice;
import tt::audio::WavWriter;
import tt::lang::Result;

public fn main(): void {{
    let synth: Synth = new Synth(8000, 0.05);
    let tone: ArrayList<double> = synth.sine(440.0, 8);
    WavWriter.writeSamples("{path}", tone, 8000, 16);
    let device: AudioDevice = new AudioDevice(8000.0, 1);
    let r: Result<bool, string> = device.play(tone);
    if (r.isOk()) {{
        io::println("played");
    }} else {{
        io::println(r.unwrapErr());
    }}
    let empty: ArrayList<double> = new ArrayList<double>();
    let e: Result<bool, string> = device.play(empty);
    if (e.isOk()) {{
        io::println("played-empty");
    }} else {{
        io::println(e.unwrapErr());
    }}
}}
"#,
        path = tr_string(&wav),
    );

    let start = Instant::now();
    let output = run_source(&source).expect("program should run");
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "playback must not hang"
    );

    assert_eq!(output.len(), 2, "unexpected output: {:?}", output);
    assert!(
        output[0] == "played" || output[0] == "audio output unavailable",
        "play() must succeed or return the documented error, got {:?}",
        output[0]
    );
    // An empty buffer never starts playback.
    assert_eq!(output[1], "audio output unavailable");
    // The headless fallback still wrote a valid WAV file.
    let bytes = fs::read(&wav).expect("wav written");
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WAVE");
}
