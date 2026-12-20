//! Integration test: the software canvas renders to real PPM/PNG files.
//!
//! Runs a small Titrate program through the bytecode VM, then inspects the
//! bytes it wrote: PPM header + exact RGB pixels, PNG signature, IHDR
//! dimensions, per-chunk CRC32, and the decoded IDAT scanlines.

use std::fs;
use std::path::{Path, PathBuf};

use trc::analyzer;
use trc::bytecode;
use trc::lexer;
use trc::parser;

const WIDTH: usize = 4;
const HEIGHT: usize = 3;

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

fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("titrate_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

fn expected_rgba(x: usize, y: usize) -> [u8; 4] {
    [(x * 10) as u8, (y * 10) as u8, ((x + y) * 5) as u8, 255]
}

#[test]
fn canvas_renders_ppm_and_png() {
    let dir = scratch_dir("graphics_canvas");
    let ppm = dir.join("canvas.ppm");
    let png = dir.join("canvas.png");

    let source = format!(
        r#"import tt::graphics::Canvas;
import tt::graphics::Color;
import tt::graphics::ImageWriter;

public fn main(): void {{
    let c: Canvas = new Canvas({w}, {h});
    var y: int = 0;
    while (y < {h}) {{
        var x: int = 0;
        while (x < {w}) {{
            c.setPixel(x, y, Color.rgba(x * 10, y * 10, (x + y) * 5, 255));
            x = x + 1;
        }}
        y = y + 1;
    }}
    ImageWriter.savePPM(c, "{ppm}");
    ImageWriter.savePNG(c, "{png}");
    c.destroy();
}}
"#,
        w = WIDTH,
        h = HEIGHT,
        ppm = tr_string(&ppm),
        png = tr_string(&png),
    );

    run_source(&source).expect("program should run");

    // --- PPM: header + exact RGB pixels ---
    let ppm_bytes = fs::read(&ppm).expect("ppm written");
    let header = format!("P6\n{} {}\n255\n", WIDTH, HEIGHT);
    assert!(ppm_bytes.starts_with(header.as_bytes()), "PPM header");
    let pixels = &ppm_bytes[header.len()..];
    assert_eq!(pixels.len(), WIDTH * HEIGHT * 3, "PPM payload size");
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let [r, g, b, _] = expected_rgba(x, y);
            let off = (y * WIDTH + x) * 3;
            assert_eq!(
                (pixels[off], pixels[off + 1], pixels[off + 2]),
                (r, g, b),
                "PPM pixel ({}, {})",
                x,
                y
            );
        }
    }

    // --- PNG: signature, IHDR, chunk CRCs, decoded IDAT ---
    let png_bytes = fs::read(&png).expect("png written");
    assert_eq!(
        png_bytes[..8].to_vec(),
        vec![137u8, 80, 78, 71, 13, 10, 26, 10],
        "PNG signature"
    );

    let mut offset = 8;
    let mut idat: Vec<u8> = Vec::new();
    let mut saw_ihdr = false;
    let mut saw_iend = false;
    while offset + 12 <= png_bytes.len() {
        let len = u32::from_be_bytes(png_bytes[offset..offset + 4].try_into().unwrap()) as usize;
        let kind = &png_bytes[offset + 4..offset + 8];
        let data = &png_bytes[offset + 8..offset + 8 + len];
        let stored_crc =
            u32::from_be_bytes(png_bytes[offset + 8 + len..offset + 12 + len].try_into().unwrap());
        let mut crc_input = kind.to_vec();
        crc_input.extend_from_slice(data);
        assert_eq!(crc32(&crc_input), stored_crc, "CRC for chunk {:?}", kind);

        match kind {
            b"IHDR" => {
                saw_ihdr = true;
                assert_eq!(
                    u32::from_be_bytes(data[0..4].try_into().unwrap()) as usize,
                    WIDTH
                );
                assert_eq!(
                    u32::from_be_bytes(data[4..8].try_into().unwrap()) as usize,
                    HEIGHT
                );
                assert_eq!(data[8], 8, "bit depth");
                assert_eq!(data[9], 6, "color type RGBA");
            }
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => saw_iend = true,
            _ => {}
        }
        offset += 12 + len;
    }
    assert!(saw_ihdr && saw_iend, "IHDR and IEND present");

    let raw = inflate_stored(&idat);
    let stride = 1 + WIDTH * 4;
    assert_eq!(raw.len(), stride * HEIGHT, "decoded IDAT size");
    for y in 0..HEIGHT {
        assert_eq!(raw[y * stride], 0, "filter type for row {}", y);
        for x in 0..WIDTH {
            let off = y * stride + 1 + x * 4;
            assert_eq!(
                raw[off..off + 4].to_vec(),
                expected_rgba(x, y).to_vec(),
                "PNG pixel ({}, {})",
                x,
                y
            );
        }
    }
}

/// Decode a zlib stream made only of stored deflate blocks.
fn inflate_stored(zlib: &[u8]) -> Vec<u8> {
    assert_eq!(zlib[0], 0x78, "zlib CMF");
    let mut out = Vec::new();
    let mut i = 2;
    loop {
        let header = zlib[i];
        let final_block = header & 1;
        let len = u16::from_le_bytes([zlib[i + 1], zlib[i + 2]]) as usize;
        let nlen = u16::from_le_bytes([zlib[i + 3], zlib[i + 4]]) as usize;
        assert_eq!(len ^ nlen, 0xFFFF, "stored block length check");
        i += 5;
        out.extend_from_slice(&zlib[i..i + len]);
        i += len;
        if final_block == 1 {
            break;
        }
    }
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    crc ^ 0xFFFF_FFFF
}
