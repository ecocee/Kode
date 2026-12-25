//! What Kode can build for.
//!
//! One table, one type. `kode-llvm` reads the triple and data layout from here,
//! `kode-link` reads the linker's system libraries and executable format, and the
//! CLI reads the runtime archive selection and the ABI. Nothing downstream asks
//! the *host* what to do: the host is only the default [`TargetSpec`].
//!
//! Deliberately data-only: no traits, no registry, no loading. A new target is a
//! new row in [`TARGETS`] and, if it is foreign, an archive in the runtime store.

/// ABI marker in the runtime (`kode-rt/src/lib.rs`, `kode_rt_abi_0006`).
///
/// Bumping this means the runtime changed in a way the compiler must notice.
pub const RUNTIME_ABI: &str = "0006";

/// Layout revision of the runtime objects the emitted IR indexes directly.
///
/// `kode-llvm` writes `getelementptr … i64 16/24/32` for a list header, so those
/// offsets are part of the IR contract, not an implementation detail of the
/// runtime. Change them and the revision must change, which makes the compiler
/// refuse a runtime built for a different layout.
pub const LIST_LAYOUT_REV: &str = "list-v1";
/// Offset of a list's length field in bytes.
pub const LIST_LEN_OFFSET: u64 = 16;
/// Offset of a list's capacity field in bytes.
pub const LIST_CAP_OFFSET: u64 = 24;
/// Offset of a list's data pointer field in bytes.
pub const LIST_DATA_OFFSET: u64 = 32;
/// Offset of a string's byte-length field in bytes.
pub const STR_LEN_OFFSET: u64 = 16;
/// Offset of a string's first data byte in bytes.
pub const STR_DATA_OFFSET: u64 = 24;

/// Revision of the tag's own key set. Bump it when the keys change, even if no
/// offset does.
pub const LAYOUT_TAG_REV: &str = "3";
/// Layout revision of maps. A map is `[rc][kind][pointer]`; the pairs live in a
/// heap `MapInner`.
pub const MAP_LAYOUT_REV: &str = "map-v1";
/// Offset of a map's pointer field in bytes.
pub const MAP_PTR_OFFSET: u64 = 16;

/// Offsets of the class-instance fields the emitted IR indexes directly.
/// Every class instance is weak-capable: `[rc][kind][refmask][weakmask][weakrc]`
/// and fields start at 40.
pub const OBJECT_RC_OFFSET: u64 = 0;
pub const OBJECT_KIND_OFFSET: u64 = 8;
pub const OBJECT_REFMASK_OFFSET: u64 = 16;
pub const OBJECT_WEAKMASK_OFFSET: u64 = 24;
pub const OBJECT_WEAKRC_OFFSET: u64 = 32;
pub const OBJECT_FIELD_OFFSET: u64 = 40;

/// The layout the emitted IR indexes, as one string both sides embed.
///
/// `kode-rt` publishes this exact text from a `#[used]` static
/// (`KODE_RT_LAYOUT`), so the compiler can find it inside the archive it is
/// about to link and compare it with what it is about to emit. That is the
/// difference between *validating* the ABI and printing the number the compiler
/// expected to see.
pub const LAYOUT_TAG: &str = "kode-layout/abi=0006/layout=3/hdr=16/rc=0/kind=8/refmask=16/weakmask=24/weakrc=32/field=40/mask=bitset64/ext=16/list=list-v1/len=16/cap=24/data=32/map=map-v1/mapptr=16";

/// What a published record starts with. `abi=` is what makes it unambiguous:
/// the bare `kode-layout/` prefix also appears in this crate's own code, so
/// searching for it alone would match a string table of target names instead of
/// the runtime's record.
const LAYOUT_TAG_NEEDLE: &[u8] = b"kode-layout/abi=";

/// Refuse an archive whose layout record is not exactly the one this compiler
/// emits. Exact equality, not a prefix check: any offset change must fail.
pub fn check_layout(archive: &[u8]) -> Result<(), String> {
    check_layout_set(&[archive])
}

/// Check a runtime made of several archives (the embedded core and net pair, or
/// a pack). The record needs to appear in at least one of them — the linker
/// keeps the object that holds it in one archive — and every record that does
/// appear must be the compiler's.
pub fn check_layout_set(archives: &[&[u8]]) -> Result<(), String> {
    let mut found_ours = false;
    for bytes in archives {
        if let Some(tag) = scan_layout_tag(bytes) {
            if tag != LAYOUT_TAG {
                return Err(format!(
                    "the runtime archive declares layout `{tag}`, but this compiler emits \
                     `{LAYOUT_TAG}`; rebuild the runtime with `cargo build -p kode-rt`"
                ));
            }
            found_ours = true;
        }
    }
    if found_ours {
        Ok(())
    } else {
        Err(format!(
            "the runtime archives have no layout record; they were built for another \
             compiler or ABI — rebuild them with `cargo build -p kode-rt` (expected \
             `{LAYOUT_TAG}`)"
        ))
    }
}

/// The tag stored in a runtime archive, if it has one.
///
/// An archive is a bag of object files, so this scans for the record and reads
/// the printable run after it, which ends at the NUL `kode-rt` puts there. A
/// library built before the tag existed has none, and that is reported as `None`
/// rather than guessed at.
pub fn scan_layout_tag(archive: &[u8]) -> Option<&str> {
    let start = archive
        .windows(LAYOUT_TAG_NEEDLE.len())
        .position(|w| w == LAYOUT_TAG_NEEDLE)?;
    let rest = &archive[start..];
    let end = rest
        .iter()
        .position(|b| !(0x20..0x7f).contains(b))
        .unwrap_or(rest.len());
    std::str::from_utf8(&rest[..end]).ok()
}

/// Byte order of the target.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Endian {
    Little,
    Big,
}

/// Pointer width in bits. Only 64 is supported: the inlined object offsets above
/// and the runtime's fields are 8 bytes wide.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PointerWidth {
    W32,
    W64,
}

/// Object and executable format.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExeFormat {
    MachO,
    Elf,
    Coff,
    /// WebAssembly module (wasm32-wasi), linked with wasm-ld/rust-lld.
    Wasm,
}

/// C library the target links against.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Libc {
    /// The system's libc (Apple libSystem, glibc, MSVC or MinGW).
    System,
    Musl,
    Mingw,
}

const ANY: &[&str] = &[];
const MACOS_LIBS: &[&str] = &["-lm", "-liconv"];
const LINUX_LIBS: &[&str] = &[
    "-lgcc_s",
    "-lutil",
    "-lrt",
    "-lpthread",
    "-lm",
    "-ldl",
    "-lc",
];
/// musl has no `libgcc_s`, no `libutil` and no separate `librt`; asking a musl
/// linker for them fails on a target that is otherwise perfectly linkable.
/// Rust's musl standard library lowers panics through the unwinder and does not
/// carry one, so `-lunwind` comes before libc; the pack's sysroot holds the
/// `libunwind.a` that rustc ships for the target.
const LINUX_LIBS_MUSL: &[&str] = &["-lunwind", "-lm", "-lpthread", "-lc"];
const WINDOWS_LIBS: &[&str] = &[
    "-lws2_32",
    "-lsynchronization",
    "-lbcrypt",
    "-luserenv",
    "-lntdll",
    "-ladvapi32",
    "-lm",
];

/// Where the runtime archives for a target come from.
///
/// Deliberately separate from [`TargetSpec`]: whether a target *is* is a fact
/// about the world, while whether this compiler carries an archive for it is a
/// fact about this build. Conflating the two made every Linux and Windows build
/// refuse its own host (fixed in Phase 4).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RuntimeSource {
    /// [`TargetSpec::host`]: the archives compiled into this binary.
    Embedded,
    /// A pack installed under `~/.kode/runtimes/<name>`.
    Pack(&'static str),
    /// A minimal wasm runtime shim compiled from `tools/wasm/runtime.c`.
    Wasm,
    /// Nothing to link with; `check()` refuses the target.
    Missing,
}

/// Everything the compiler and linker need to know about one target.
///
/// `pack` names a foreign runtime pack this build might find; it is not
/// availability. Use [`TargetSpec::runtime_source`] for that.
#[derive(Clone, Copy, Debug)]
pub struct TargetSpec {
    /// The CLI spelling, e.g. `macos-aarch64`, `linux-x86_64`.
    pub name: &'static str,
    pub triple: &'static str,
    pub data_layout: &'static str,
    pub endian: Endian,
    pub pointer_width: PointerWidth,
    pub exe_format: ExeFormat,
    pub libc: Libc,
    /// Minimum OS version the binary claims, when the platform has one.
    pub min_os: Option<&'static str>,
    /// CPU the backend may assume. `generic` keeps binaries portable.
    pub cpu: &'static str,
    /// Linker system libraries, in the order the driver should see them.
    pub system_libs: &'static [&'static str],
    /// Name of the runtime pack for a foreign target, when one exists.
    pub pack: Option<&'static str>,
    /// Wasm modules use the small runtime shim in `tools/wasm`, not a native archive.
    pub wasm: bool,
}

impl TargetSpec {
    /// The target this compiler runs on. The only place the host is inspected.
    pub fn host() -> &'static TargetSpec {
        if cfg!(target_os = "macos") && cfg!(target_arch = "aarch64") {
            &MACOS_AARCH64
        } else if cfg!(target_os = "macos") && cfg!(target_arch = "x86_64") {
            &MACOS_X86_64
        } else if cfg!(target_os = "linux") && cfg!(target_arch = "x86_64") {
            &LINUX_X86_64
        } else if cfg!(target_os = "linux") && cfg!(target_arch = "aarch64") {
            &LINUX_AARCH64
        } else if cfg!(target_os = "windows") && cfg!(target_arch = "x86_64") {
            &WINDOWS_X86_64
        } else {
            // An unlisted host still compiles for itself, as before this crate
            // existed; it just cannot be named on the command line.
            &UNLISTED
        }
    }

    /// Every target Kode knows how to describe.
    pub fn all() -> &'static [TargetSpec] {
        &[
            MACOS_AARCH64,
            MACOS_X86_64,
            LINUX_X86_64,
            LINUX_AARCH64,
            LINUX_X86_64_MUSL,
            LINUX_AARCH64_MUSL,
            WINDOWS_X86_64,
            WASM32_WASI,
        ]
    }

    /// Look a target up by its CLI name, alias or full triple.
    ///
    /// `linux-arm64` and `linux-aarch64` are the same target, and both spellings
    /// appear in the brief and in the docs, so both resolve rather than one of
    /// them failing with "unknown target".
    pub fn by_name(name: &str) -> Option<&'static TargetSpec> {
        let canonical = match name {
            "linux-arm64" => "linux-aarch64",
            "linux-x64" => "linux-x86_64",
            "linux-x64-musl" => "linux-x86_64-musl",
            "linux-arm64-musl" => "linux-aarch64-musl",
            "macos-arm64" => "macos-aarch64",
            "macos-x64" => "macos-x86_64",
            "windows-x64" => "windows-x86_64",
            other => other,
        };
        Self::all()
            .iter()
            .find(|t| t.name == canonical || t.triple == canonical)
    }

    pub fn is_host(&self) -> bool {
        self.triple == Self::host().triple
    }

    /// Where this build gets the runtime archives for `self`.
    ///
    /// A host target is always [`RuntimeSource::Embedded`]: the archives inside
    /// the binary were built for the machine that runs it, on every platform.
    pub fn runtime_source(&self) -> RuntimeSource {
        if self.is_host() {
            return RuntimeSource::Embedded;
        }
        if self.wasm {
            return RuntimeSource::Wasm;
        }
        match self.pack {
            Some(name) => RuntimeSource::Pack(name),
            None => RuntimeSource::Missing,
        }
    }

    pub fn is_buildable(&self) -> bool {
        self.check().is_ok()
    }

    /// Why this target cannot be built here, or `Ok(())` if it can.
    ///
    /// The two checks are the ones that would otherwise produce a binary that
    /// looks fine and misbehaves: a 32-bit target cannot be described by the
    /// inlined offsets, and a target without a runtime archive cannot link.
    pub fn check(&self) -> Result<(), String> {
        if self.pointer_width != PointerWidth::W64 && !self.wasm {
            return Err(format!(
                "`{}` is a 32-bit target; Kode's generated code assumes 64-bit object \
                 headers, so it cannot build one yet",
                self.name
            ));
        }
        match self.runtime_source() {
            RuntimeSource::Embedded | RuntimeSource::Pack(_) | RuntimeSource::Wasm => Ok(()),
            RuntimeSource::Missing => Err(format!(
                "cross-compiling to `{}` is not available yet: this compiler carries no \
                 runtime archive for it (only `{}` is built in)",
                self.name,
                Self::host().name
            )),
        }
    }
}

impl std::fmt::Display for TargetSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.name, self.triple)
    }
}

// The data layouts below are the ones clang itself prints for the triple, so the
// emitted IR and the backend agree byte for byte.
const MACOS_AARCH64: TargetSpec = TargetSpec {
    name: "macos-aarch64",
    triple: "arm64-apple-macosx11.0.0",
    data_layout: "e-m:o-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-n32:64-S128-Fn32",
    endian: Endian::Little,
    pointer_width: PointerWidth::W64,
    exe_format: ExeFormat::MachO,
    libc: Libc::System,
    min_os: Some("11.0"),
    cpu: "generic",
    system_libs: MACOS_LIBS,
    pack: None,
    wasm: false,
};

const MACOS_X86_64: TargetSpec = TargetSpec {
    name: "macos-x86_64",
    triple: "x86_64-apple-macosx10.15.0",
    data_layout: "e-m:o-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128",
    endian: Endian::Little,
    pointer_width: PointerWidth::W64,
    exe_format: ExeFormat::MachO,
    libc: Libc::System,
    min_os: Some("10.15"),
    cpu: "generic",
    system_libs: MACOS_LIBS,
    pack: None,
    wasm: false,
};

const LINUX_X86_64: TargetSpec = TargetSpec {
    name: "linux-x86_64",
    triple: "x86_64-unknown-linux-gnu",
    data_layout: "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128",
    endian: Endian::Little,
    pointer_width: PointerWidth::W64,
    exe_format: ExeFormat::Elf,
    libc: Libc::System,
    min_os: None,
    cpu: "generic",
    system_libs: LINUX_LIBS,
    pack: None,
    wasm: false,
};

const LINUX_AARCH64: TargetSpec = TargetSpec {
    name: "linux-aarch64",
    triple: "aarch64-unknown-linux-gnu",
    data_layout:
        "e-m:e-p270:32:32-p271:32:32-p272:64:64-i8:8:32-i16:16:32-i64:64-i128:128-n32:64-S128-Fn32",
    endian: Endian::Little,
    pointer_width: PointerWidth::W64,
    exe_format: ExeFormat::Elf,
    libc: Libc::System,
    min_os: None,
    cpu: "generic",
    system_libs: LINUX_LIBS,
    pack: None,
    wasm: false,
};

const LINUX_X86_64_MUSL: TargetSpec = TargetSpec {
    name: "linux-x86_64-musl",
    triple: "x86_64-unknown-linux-musl",
    data_layout: "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128",
    endian: Endian::Little,
    pointer_width: PointerWidth::W64,
    exe_format: ExeFormat::Elf,
    libc: Libc::Musl,
    min_os: None,
    cpu: "generic",
    system_libs: LINUX_LIBS_MUSL,
    pack: None,
    wasm: false,
};

const LINUX_AARCH64_MUSL: TargetSpec = TargetSpec {
    name: "linux-aarch64-musl",
    triple: "aarch64-unknown-linux-musl",
    data_layout:
        "e-m:e-p270:32:32-p271:32:32-p272:64:64-i8:8:32-i16:16:32-i64:64-i128:128-n32:64-S128-Fn32",
    endian: Endian::Little,
    pointer_width: PointerWidth::W64,
    exe_format: ExeFormat::Elf,
    libc: Libc::Musl,
    min_os: None,
    cpu: "generic",
    system_libs: LINUX_LIBS_MUSL,
    pack: None,
    wasm: false,
};

const WINDOWS_X86_64: TargetSpec = TargetSpec {
    name: "windows-x86_64",
    triple: "x86_64-w64-windows-gnu",
    data_layout: "e-m:w-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128",
    endian: Endian::Little,
    pointer_width: PointerWidth::W64,
    exe_format: ExeFormat::Coff,
    libc: Libc::Mingw,
    min_os: None,
    cpu: "generic",
    system_libs: WINDOWS_LIBS,
    pack: None,
    wasm: false,
};

/// WebAssembly with the WASI preview 1 host interface. The first slice
/// supports printing scalar values and strings; heap collections, files,
/// networking and C FFI are refused by the LLVM emitter.
const WASM32_WASI: TargetSpec = TargetSpec {
    name: "wasm32-wasi",
    triple: "wasm32-unknown-wasi",
    data_layout: "e-m:e-p:32:32-p10:8:8-p20:8:8-i64:64-n32:64-S128",
    endian: Endian::Little,
    pointer_width: PointerWidth::W32,
    exe_format: ExeFormat::Wasm,
    libc: Libc::System,
    min_os: None,
    cpu: "generic",
    system_libs: ANY,
    pack: None,
    wasm: true,
};

/// A host this crate does not list. It keeps building for itself, with an empty
/// triple so the backend answers for the data layout.
const UNLISTED: TargetSpec = TargetSpec {
    name: "host",
    triple: "",
    data_layout: "",
    endian: Endian::Little,
    pointer_width: PointerWidth::W64,
    exe_format: ExeFormat::Elf,
    libc: Libc::System,
    min_os: None,
    cpu: "generic",
    system_libs: ANY,
    pack: None,
    wasm: false,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_target_is_listed_and_buildable() {
        let host = TargetSpec::host();
        assert!(TargetSpec::all().iter().any(|t| t.triple == host.triple));
        assert!(host.check().is_ok(), "the host must be buildable");
        assert_eq!(host.runtime_source(), RuntimeSource::Embedded);
    }

    #[test]
    fn every_row_that_is_not_the_host_needs_a_pack() {
        // The regression this guards: Phase 3 tied availability to a table
        // field, so on Linux and Windows the *host* row said "no archive" and
        // `kode build` refused to build for the machine it was running on.
        for row in TargetSpec::all() {
            if row.is_host() {
                assert_eq!(
                    row.runtime_source(),
                    RuntimeSource::Embedded,
                    "{}",
                    row.name
                );
                assert!(row.check().is_ok(), "{}", row.name);
            } else if row.wasm {
                assert_eq!(row.runtime_source(), RuntimeSource::Wasm, "{}", row.name);
                assert!(row.check().is_ok(), "{}", row.name);
            } else {
                assert_eq!(row.runtime_source(), RuntimeSource::Missing, "{}", row.name);
                assert!(row.check().is_err(), "{}", row.name);
            }
        }
    }

    #[test]
    fn a_pack_makes_a_foreign_target_buildable() {
        let mut spec = *TargetSpec::by_name("linux-arm64").unwrap_or(&LINUX_AARCH64);
        // Keep the target foreign on every host so the assertion is stable.
        spec.triple = "kode-test-foreign-triple";
        assert!(!spec.is_host(), "this test needs a foreign target");
        spec.pack = Some("linux-aarch64-gnu");
        assert_eq!(
            spec.runtime_source(),
            RuntimeSource::Pack("linux-aarch64-gnu")
        );
        assert!(spec.check().is_ok());
    }

    #[test]
    fn a_32_bit_target_is_refused_even_with_a_pack() {
        let mut spec = *TargetSpec::by_name("linux-x86_64").unwrap_or(&LINUX_X86_64);
        spec.name = "linux-x86";
        spec.pointer_width = PointerWidth::W32;
        spec.pack = Some("linux-x86-gnu");
        let err = spec.check().unwrap_err();
        assert!(err.contains("32-bit"), "{err}");
    }

    #[test]
    fn the_layout_tag_agrees_with_the_offsets() {
        // One string, one set of numbers: if someone edits an offset without the
        // tag, this fails instead of the compiler emitting IR that disagrees with
        // the runtime it validates against.
        let tag = LAYOUT_TAG;
        assert!(tag.starts_with("kode-layout/abi="), "{tag}");
        for (key, expected) in [
            ("abi", RUNTIME_ABI),
            ("layout", LAYOUT_TAG_REV),
            ("hdr", "16"),
            ("rc", "0"),
            ("kind", "8"),
            ("refmask", "16"),
            ("weakmask", "24"),
            ("weakrc", "32"),
            ("field", "40"),
            ("mask", "bitset64"),
            ("ext", "16"),
            ("list", LIST_LAYOUT_REV),
            ("len", "16"),
            ("cap", "24"),
            ("data", "32"),
            ("map", MAP_LAYOUT_REV),
            ("mapptr", "16"),
        ] {
            let needle = format!("/{key}=");
            let at = tag
                .find(&needle)
                .unwrap_or_else(|| panic!("no {key} in {tag}"));
            let value: String = tag[at + needle.len()..]
                .chars()
                .take_while(|c| *c != '/')
                .collect();
            assert_eq!(value, expected, "{key} in {tag}");
        }
        assert_eq!(LIST_LEN_OFFSET, 16);
        assert_eq!(LIST_CAP_OFFSET, 24);
        assert_eq!(LIST_DATA_OFFSET, 32);
        assert_eq!((STR_LEN_OFFSET, STR_DATA_OFFSET), (16, 24));
        assert_eq!(OBJECT_RC_OFFSET, 0);
        assert_eq!(OBJECT_KIND_OFFSET, 8);
        assert_eq!(OBJECT_REFMASK_OFFSET, 16);
        assert_eq!(OBJECT_WEAKMASK_OFFSET, 24);
        assert_eq!(OBJECT_WEAKRC_OFFSET, 32);
        assert_eq!(OBJECT_FIELD_OFFSET, 40);
        assert_eq!(MAP_PTR_OFFSET, 16);
    }

    #[test]
    fn an_old_layout_record_is_refused() {
        // The tag before the class/weak/map keys. It must not pass as current:
        // that archive's class fields start at 24, not 40.
        let old = b"\0kode-layout/abi=0006/list=list-v1/len=16/cap=24/data=32/hdr=16\0";
        let err = check_layout(old).unwrap_err();
        assert!(err.contains("declares"), "{err}");
        assert!(check_layout(LAYOUT_TAG.as_bytes()).is_ok());
        assert!(check_layout(b"!<arch>\nno record").is_err());
        // A split runtime carries the record in one archive only.
        assert!(check_layout_set(&[b"!<arch>\ncore", LAYOUT_TAG.as_bytes()]).is_ok());
        assert!(check_layout_set(&[b"!<arch>\ncore", b"!<arch>\nnet"]).is_err());
    }

    #[test]
    fn the_tag_can_be_found_inside_an_archive_shaped_blob() {
        let mut archive = vec![0u8; 64];
        archive.extend_from_slice(LAYOUT_TAG.as_bytes());
        archive.extend_from_slice(&[0, 0, 0]);
        assert_eq!(scan_layout_tag(&archive), Some(LAYOUT_TAG));
    }

    #[test]
    fn a_foreign_tag_is_reported_rather_than_confused_with_ours() {
        // An archive built for a different layout must say so, not read as ours.
        let mut archive = b"\0kode-layout/abi=0006/list-v2/len=8/cap=16/data=24/hdr=8\0".to_vec();
        archive.extend_from_slice(b"kode-layout/macos-aarch64");
        assert_eq!(
            scan_layout_tag(&archive),
            Some("kode-layout/abi=0006/list-v2/len=8/cap=16/data=24/hdr=8")
        );
    }

    #[test]
    fn an_archive_without_a_tag_reports_none() {
        assert_eq!(scan_layout_tag(b"!<arch>\nno metadata here"), None);
        assert_eq!(scan_layout_tag(b""), None);
    }

    #[test]
    fn every_listed_target_is_little_endian_with_a_layout() {
        for t in TargetSpec::all() {
            let expected = if t.wasm {
                PointerWidth::W32
            } else {
                PointerWidth::W64
            };
            assert_eq!(t.pointer_width, expected, "{}", t.name);
            assert_eq!(t.endian, Endian::Little, "{}", t.name);
            assert!(!t.data_layout.is_empty(), "{}", t.name);
            assert!(t.triple.contains('-'), "{}", t.name);
        }
    }

    #[test]
    fn a_foreign_target_is_refused_with_an_actionable_message() {
        // Force the target to be foreign on every host: a host triple never
        // matches this sentinel, and no pack is attached, so it has no runtime
        // archive and `check()` must refuse it with an actionable message.
        let mut spec = *TargetSpec::by_name("linux-x86_64").unwrap();
        spec.triple = "kode-test-foreign-triple";
        spec.pack = None;
        let err = spec.check().unwrap_err();
        assert!(err.contains("cross-compiling"), "{err}");
        assert!(err.contains("runtime archive"), "{err}");
    }

    #[test]
    fn the_short_spellings_resolve_to_the_same_rows() {
        assert_eq!(
            TargetSpec::by_name("linux-arm64").unwrap().triple,
            TargetSpec::by_name("linux-aarch64").unwrap().triple
        );
        assert_eq!(
            TargetSpec::by_name("windows-x64").unwrap().triple,
            "x86_64-w64-windows-gnu"
        );
        assert_eq!(
            TargetSpec::by_name("macos-arm64").unwrap().triple,
            TargetSpec::by_name("macos-aarch64").unwrap().triple
        );
    }

    #[test]
    fn the_musl_targets_exist_and_ask_for_musl_libraries() {
        let x64 = TargetSpec::by_name("linux-x86_64-musl").expect("linux-x86_64-musl");
        assert_eq!(x64.triple, "x86_64-unknown-linux-musl");
        assert_eq!(x64.libc, Libc::Musl);
        assert!(!x64.system_libs.contains(&"-lutil"), "musl has no libutil");
        assert!(
            !x64.system_libs.contains(&"-lgcc_s"),
            "musl has no libgcc_s"
        );
        // Without this, every musl link fails on `_Unwind_Resume`.
        assert!(
            x64.system_libs.contains(&"-lunwind"),
            "musl needs the unwinder"
        );
        let arm = TargetSpec::by_name("linux-arm64-musl").expect("alias");
        assert_eq!(arm.triple, "aarch64-unknown-linux-musl");
        assert_eq!(arm.libc, Libc::Musl);
        // Both must be listed, or `kode target list` would not mention them.
        for spec in [x64, arm] {
            assert!(TargetSpec::all().iter().any(|t| t.name == spec.name));
        }
    }

    #[test]
    fn every_listed_target_has_a_name_that_resolves_back_to_it() {
        for spec in TargetSpec::all() {
            let found = TargetSpec::by_name(spec.name).unwrap_or_else(|| panic!("{}", spec.name));
            assert_eq!(found.triple, spec.triple);
        }
    }

    #[test]
    fn names_and_triples_both_resolve() {
        assert_eq!(
            TargetSpec::by_name("linux-aarch64").unwrap().triple,
            "aarch64-unknown-linux-gnu"
        );
        assert!(TargetSpec::by_name("aarch64-unknown-linux-gnu").is_some());
        assert!(TargetSpec::by_name("plan9-mips").is_none());
    }

    #[test]
    fn the_layout_offsets_match_what_the_emitter_writes() {
        // kode-llvm writes these three numbers into the IR; the runtime's fields
        // must stay here if they ever move.
        assert_eq!(
            (LIST_LEN_OFFSET, LIST_CAP_OFFSET, LIST_DATA_OFFSET),
            (16, 24, 32)
        );
        assert_eq!((STR_LEN_OFFSET, STR_DATA_OFFSET), (16, 24));
        assert_eq!(RUNTIME_ABI, "0006");
    }
}
