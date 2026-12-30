//! The Kode-source standard library, embedded in the compiler (ADR 0056).
//!
//! `import "std/math"` resolves to the text below before the driver touches the
//! disk. The files live in `std/` at the repository root and are ordinary Kode
//! source; this table is the only bridge.
//!
//! Adding a module means adding one row here, a file under `std/`, and a test
//! under `tests/std/`. The list is explicit rather than a directory scan so the
//! binary is reproducible and a missing file fails the build, not a user.

use std::path::Path;

/// `(module path without `.kode`, source text)`.
pub static MODULES: &[(&str, &str)] = &[
    (
        "std/collections",
        include_str!("../../../std/collections.kode"),
    ),
    ("std/encoding", include_str!("../../../std/encoding.kode")),
    ("std/fs", include_str!("../../../std/fs.kode")),
    ("std/http", include_str!("../../../std/http.kode")),
    ("std/json", include_str!("../../../std/json.kode")),
    ("std/math", include_str!("../../../std/math.kode")),
    ("std/process", include_str!("../../../std/process.kode")),
    ("std/prop", include_str!("../../../std/prop.kode")),
    ("std/strings", include_str!("../../../std/strings.kode")),
    ("std/test", include_str!("../../../std/test.kode")),
    ("std/time", include_str!("../../../std/time.kode")),
];

/// The module name for a path such as `std/math.kode`, if it is embedded.
pub fn key(path: &Path) -> Option<&'static str> {
    let text = path.to_str()?;
    let text = text.strip_suffix(".kode").unwrap_or(text);
    MODULES
        .iter()
        .find(|(name, _)| *name == text)
        .map(|(name, _)| *name)
}

/// The embedded source of a path such as `std/math.kode`.
pub fn source(path: &Path) -> Option<&'static str> {
    let key = key(path)?;
    MODULES
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, source)| *source)
}
