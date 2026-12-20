//! Structured target specification for freestanding builds.
//!
//! Acceptance is decided by [`crate::freestanding`] so a triple accepted by
//! `--target` means the same thing everywhere. This module adds the fields a
//! build needs (width, byte order, boot protocol) without re-deriving validity
//! from the triple a second time.

pub use crate::freestanding::{
    validate_build_request, validate_panic_strategy, validate_target, FreestandingTarget,
    PanicStrategy, TargetError, TargetErrorKind, DEFAULT_ENTRY_SYMBOL, SUPPORTED_TRIPLES,
};

use std::fmt;

/// Directory holding target specification JSON, relative to the `trc` crate root.
pub const TARGET_SPEC_DIR: &str = "targets";

/// Linker script for the image, relative to the repository root.
pub const LINKER_SCRIPT_PATH: &str = "trc/src/freestanding/x86_64-none.ld";

/// Target specification JSON for a triple, if one is shipped.
///
/// `x86_64-unknown-none` is also a built-in rustc target, so the JSON is only
/// needed by toolchains that take a custom spec (`-Z build-std`). The `-elf`
/// spelling describes the same image, so it resolves to the same spec.
pub fn target_specification(triple: &str) -> Option<&'static str> {
    match triple {
        "x86_64-unknown-none" | "x86_64-unknown-none-elf" => {
            Some(include_str!("../../targets/x86_64-unknown-none.json"))
        }
        _ => None,
    }
}

/// Byte order of values in the target's memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Endian {
    Little,
    Big,
}

impl Endian {
    /// Canonical lowercase spelling used in diagnostics.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Little => "little",
            Self::Big => "big",
        }
    }
}

impl fmt::Display for Endian {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A validated target description with the fields a freestanding image needs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TargetSpec {
    triple: String,
    arch: String,
    vendor: String,
    os: String,
    environment: Option<String>,
    pointer_width: u16,
    endian: Endian,
    panic: PanicStrategy,
}

impl TargetSpec {
    fn from_validated(triple: &str, panic: PanicStrategy) -> Self {
        let mut parts = triple.split('-');
        let arch = parts.next().unwrap_or("").to_string();
        let vendor = parts.next().unwrap_or("").to_string();
        let os = parts.next().unwrap_or("").to_string();
        let environment = parts.next().map(str::to_string);
        let pointer_width = if arch.contains("64") { 64 } else { 32 };
        // Validation currently admits only x86_64. The branch keeps the field
        // meaningful when another architecture gains a boot stub.
        let endian = if arch == "x86_64" {
            Endian::Little
        } else {
            Endian::Big
        };
        Self {
            triple: triple.to_string(),
            arch,
            vendor,
            os,
            environment,
            pointer_width,
            endian,
            panic,
        }
    }

    /// Validated triple this spec was built from.
    pub fn triple(&self) -> &str {
        &self.triple
    }

    /// Architecture component, for example `x86_64`.
    pub fn architecture(&self) -> &str {
        &self.arch
    }

    /// Vendor component, for example `unknown`.
    pub fn vendor(&self) -> &str {
        &self.vendor
    }

    /// Operating-system component; always `none` after validation.
    pub fn operating_system(&self) -> &str {
        &self.os
    }

    /// Optional environment component, for example `elf`.
    pub fn environment(&self) -> Option<&str> {
        self.environment.as_deref()
    }

    /// Pointer width in bits.
    pub fn pointer_width(&self) -> u16 {
        self.pointer_width
    }

    /// Memory byte order.
    pub fn endian(&self) -> Endian {
        self.endian
    }

    /// Panic strategy; always abort after validation.
    pub fn panic_strategy(&self) -> PanicStrategy {
        self.panic
    }

    /// Symbol the loader transfers control to.
    pub fn entry_symbol(&self) -> &'static str {
        DEFAULT_ENTRY_SYMBOL
    }

    /// Linker script that lays out this image.
    pub fn linker_script(&self) -> &'static str {
        "x86_64-none.ld"
    }

    /// Boot protocol the stub implements.
    pub fn boot_protocol(&self) -> &'static str {
        "multiboot2"
    }

    /// Target specification JSON for this triple, if one is shipped.
    pub fn target_specification(&self) -> Option<&'static str> {
        target_specification(&self.triple)
    }
}

impl fmt::Display for TargetSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ({} endian, {} bit, boot {})",
            self.triple,
            self.endian,
            self.pointer_width,
            self.boot_protocol()
        )
    }
}

/// Validate a triple and describe it. Panic strategy defaults to abort.
pub fn parse(triple: &str) -> Result<TargetSpec, TargetError> {
    validate_target(triple)?;
    Ok(TargetSpec::from_validated(triple, PanicStrategy::Abort))
}

/// Validate a complete build request and describe it.
pub fn parse_build_request(
    triple: &str,
    panic: PanicStrategy,
) -> Result<TargetSpec, TargetError> {
    validate_build_request(triple, panic)?;
    Ok(TargetSpec::from_validated(triple, panic))
}

/// Kind of artifact a freestanding compilation emits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArtifactKind {
    /// A single relocatable object (`rustc --emit=obj`).
    Object,
    /// A static archive (`rustc --crate-type staticlib`).
    StaticLib,
}

impl ArtifactKind {
    /// Canonical lowercase spelling used in diagnostics.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Object => "object",
            Self::StaticLib => "staticlib",
        }
    }

    /// Arguments that select this artifact on the `rustc` command line.
    fn rustc_args(self) -> &'static [&'static str] {
        match self {
            Self::Object => &["--emit=obj"],
            Self::StaticLib => &["--crate-type", "staticlib"],
        }
    }
}

impl fmt::Display for ArtifactKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Host-side description of a freestanding compilation.
///
/// This is data, not an executed command. The CLI flag that consumes it is not
/// wired yet: `trc --target x86_64-unknown-none` is the intended one-line
/// follow-up in the CLI (see `docs/guide/freestanding.md`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FreestandingBuild {
    target: TargetSpec,
    artifact: ArtifactKind,
}

impl FreestandingBuild {
    /// Validated target description.
    pub fn target(&self) -> &TargetSpec {
        &self.target
    }

    /// Artifact this plan emits.
    pub fn artifact(&self) -> ArtifactKind {
        self.artifact
    }

    /// Target specification JSON for a custom-spec toolchain.
    pub fn target_specification(&self) -> Option<&'static str> {
        self.target.target_specification()
    }

    /// Linker script that lays out the final image.
    pub fn linker_script(&self) -> &'static str {
        include_str!("../freestanding/x86_64-none.ld")
    }

    /// Arguments for the `rustc` invocation that emits the artifact.
    pub fn rustc_args(&self) -> Vec<String> {
        let mut args = vec![
            "--target".to_string(),
            self.target.triple().to_string(),
            "-C".to_string(),
            "panic=abort".to_string(),
        ];
        args.extend(self.artifact.rustc_args().iter().map(|arg| arg.to_string()));
        args
    }

    /// Arguments for the final link of the image against the runtime.
    pub fn linker_args(&self) -> Vec<String> {
        vec![
            "-nostdlib".to_string(),
            "-nostartfiles".to_string(),
            "-nodefaultlibs".to_string(),
            format!("-T{}", LINKER_SCRIPT_PATH),
        ]
    }
}

/// Plan a freestanding compilation for a triple.
///
/// The triple is validated exactly as `--target` would validate it and the
/// panic strategy is fixed to abort, so a plan never describes an image the
/// runtime cannot boot.
pub fn plan_freestanding_build(
    triple: &str,
    artifact: ArtifactKind,
) -> Result<FreestandingBuild, TargetError> {
    let target = parse_build_request(triple, PanicStrategy::Abort)?;
    Ok(FreestandingBuild { target, artifact })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_triples_produce_usable_specs() {
        for triple in SUPPORTED_TRIPLES {
            let spec = parse(triple).expect("supported triple must produce a spec");
            assert_eq!(spec.triple(), *triple);
            assert_eq!(spec.architecture(), "x86_64");
            assert_eq!(spec.vendor(), "unknown");
            assert_eq!(spec.operating_system(), "none");
            assert_eq!(spec.pointer_width(), 64);
            assert_eq!(spec.endian(), Endian::Little);
            assert_eq!(spec.panic_strategy(), PanicStrategy::Abort);
            assert_eq!(spec.entry_symbol(), "_start");
            assert_eq!(spec.linker_script(), "x86_64-none.ld");
            assert_eq!(spec.boot_protocol(), "multiboot2");
        }
    }

    #[test]
    fn environment_component_is_preserved() {
        let spec = parse("x86_64-unknown-none-elf").expect("elf triple is supported");
        assert_eq!(spec.environment(), Some("elf"));
        assert_eq!(parse("x86_64-unknown-none").unwrap().environment(), None);
    }

    #[test]
    fn unsupported_targets_carry_the_same_precise_errors() {
        let hosted = parse("x86_64-unknown-linux-gnu").unwrap_err();
        assert_eq!(hosted.kind(), TargetErrorKind::HostedTarget);
        assert!(hosted.reason().contains("'linux'"));

        let arch = parse("aarch64-unknown-none").unwrap_err();
        assert_eq!(arch.kind(), TargetErrorKind::UnsupportedArchitecture);

        let env = parse("x86_64-unknown-none-uefi").unwrap_err();
        assert_eq!(env.kind(), TargetErrorKind::UnsupportedComponent);
    }

    #[test]
    fn build_request_rejects_unwind_without_touching_the_spec() {
        let err = parse_build_request("x86_64-unknown-none", PanicStrategy::Unwind).unwrap_err();
        assert_eq!(err.kind(), TargetErrorKind::UnsupportedOption);
        assert_eq!(err.option(), "-C panic");
        let spec = parse_build_request("x86_64-unknown-none", PanicStrategy::Abort)
            .expect("abort is the supported strategy");
        assert_eq!(spec.panic_strategy(), PanicStrategy::Abort);
    }

    #[test]
    fn spec_display_names_triple_and_boot_protocol() {
        let spec = parse("x86_64-unknown-none").unwrap();
        let text = spec.to_string();
        assert!(text.starts_with("x86_64-unknown-none ("));
        assert!(text.contains("multiboot2"));
        assert_eq!(Endian::Little.as_str(), "little");
        assert_eq!(Endian::Big.to_string(), "big");
    }

    #[test]
    fn reexported_validation_is_the_canonical_one() {
        let via_module = validate_target("x86_64-unknown-none").unwrap();
        let via_spec = parse("x86_64-unknown-none").unwrap();
        assert_eq!(via_module.triple(), via_spec.triple());
        let direct = FreestandingTarget::parse("x86_64-unknown-none").unwrap();
        assert_eq!(direct.triple(), via_spec.triple());
    }

    #[test]
    fn target_specification_matches_the_validated_architecture() {
        for triple in SUPPORTED_TRIPLES {
            let spec = parse(triple).unwrap();
            let json = spec.target_specification().expect("supported triple ships a spec");
            for field in [
                "\"arch\": \"x86_64\"",
                "\"os\": \"none\"",
                "\"vendor\": \"unknown\"",
                "\"panic-strategy\": \"abort\"",
                "\"llvm-target\": \"x86_64-unknown-none\"",
                "\"target-pointer-width\": \"64\"",
                "\"target-endian\": \"little\"",
            ] {
                assert!(json.contains(field), "{} missing from spec for {}", field, triple);
            }
        }
        assert_eq!(target_specification("aarch64-unknown-none"), None);
        assert_eq!(TARGET_SPEC_DIR, "targets");
    }

    #[test]
    fn object_plan_carries_target_and_artifact_arguments() {
        let plan = plan_freestanding_build("x86_64-unknown-none", ArtifactKind::Object)
            .expect("supported triple plans");
        assert_eq!(plan.artifact(), ArtifactKind::Object);
        assert_eq!(plan.target().triple(), "x86_64-unknown-none");
        assert_eq!(
            plan.rustc_args(),
            ["--target", "x86_64-unknown-none", "-C", "panic=abort", "--emit=obj"]
        );
        assert!(plan.target_specification().is_some());
    }

    #[test]
    fn staticlib_plan_links_against_the_runtime_layout() {
        let plan = plan_freestanding_build("x86_64-unknown-none-elf", ArtifactKind::StaticLib)
            .expect("elf triple plans");
        let args = plan.rustc_args();
        assert!(args
            .windows(2)
            .any(|pair| pair[0] == "--crate-type" && pair[1] == "staticlib"));
        assert_eq!(plan.artifact().as_str(), "staticlib");
        assert_eq!(ArtifactKind::Object.to_string(), "object");

        let linker = plan.linker_args();
        assert!(linker.iter().any(|arg| arg == "-nostdlib"));
        assert!(linker.iter().any(|arg| arg == "-Ttrc/src/freestanding/x86_64-none.ld"));
        let script = plan.linker_script();
        assert!(script.contains("ENTRY(_start)"));
        assert!(script.contains("OUTPUT_FORMAT(elf64-x86-64)"));
    }

    #[test]
    fn plan_rejects_unbootable_targets() {
        let hosted = plan_freestanding_build("x86_64-pc-windows-msvc", ArtifactKind::Object)
            .unwrap_err();
        assert_eq!(hosted.kind(), TargetErrorKind::HostedTarget);
        let arch = plan_freestanding_build("aarch64-unknown-none", ArtifactKind::Object)
            .unwrap_err();
        assert_eq!(arch.kind(), TargetErrorKind::UnsupportedArchitecture);
    }
}
