# Build the serial-output kernel for x86_64-unknown-none and print the QEMU
# command. Requires the rust-std component for the target
# (`rustup target add x86_64-unknown-none`) and qemu-system-x86_64 on PATH;
# this script installs neither.
$ErrorActionPreference = "Stop"

$target = "x86_64-unknown-none"
$repo = (Resolve-Path (Join-Path $PSScriptRoot "../../..")).Path
$linkerScript = Join-Path $repo "trc/src/freestanding/x86_64-none.ld"

if (-not (rustup target list --installed | Select-String -SimpleMatch $target)) {
    throw "target $target is not installed; run: rustup target add $target"
}

# The runtime's linker script places the multiboot2 header in the first
# megabyte and names _start as the entry symbol.
$env:RUSTFLAGS = "-C link-arg=-T$linkerScript"
cargo build --manifest-path (Join-Path $PSScriptRoot "Cargo.toml") --target $target

$elf = Join-Path $PSScriptRoot "target/$target/debug/kernel"
Write-Host ""
Write-Host "Boot with:"
Write-Host "  qemu-system-x86_64 -kernel `"$elf`" -serial stdio -display none"
