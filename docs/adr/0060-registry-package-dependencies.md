# 0060 — Registry package dependencies

Status: accepted. Date: 2026-12-17.

## Context

ADR 0059 added Git dependencies pinned to a full commit. A package can now be
shared through a repository, but a registry still needs a source syntax, a
metadata format, an integrity check and an offline cache. Publishing is a
separate workflow and is not part of this decision.

The compiler already shells out to `git` for Git sources. It also uses `curl`
for update checks and `tar` is available on the supported build machines. The
registry path should not add a new crate or a TLS stack to the compiler.

## Decision

1. **A registry dependency names a base URL and an exact version.**

   ```toml
   [dependencies]
   utils = { registry = "https://packages.example.com", version = "0.1.0" }
   ```

   `kode add utils --registry <url> --version <version>` writes this entry. A
   dependency has exactly one source: `path`, `git` + `rev`, or `registry` +
   `version`.

2. **Metadata is one TOML-like file per package and version.** The compiler
   fetches `<base>/<name>/<version>.toml`:

   ```toml
   name = "utils"
   version = "0.1.0"
   archive = "utils-0.1.0.tar.gz"
   sha256 = "<64-hex archive digest>"
   ```

   `name` and `version` must match the request. `archive` is a plain file name
   in the same registry folder. The archive is fetched from
   `<base>/<name>/<archive>`.

3. **Downloads use `curl` and extraction uses `tar`.** No new crate is added.
   The archive must be a `.tar.gz` with the package files at its root. Entries
   with an absolute path, `..`, a backslash or a symbolic link are rejected
   before or after extraction.

4. **Integrity is the archive SHA-256 plus a clean extracted tree.** The
   downloaded archive is hashed and compared with `sha256` before extraction.
   The extracted tree is hashed deterministically and the digest is stored in a
   cache marker. A mismatch is E0418 and the cache entry is not used.

5. **The cache is shared with Git sources.** A registry checkout lives under
   `registry/<sha256(base-url)>/<name>/<version>/<archive-sha256>/` in the same
   package cache (`KODE_PACKAGE_CACHE` or the platform cache folder). Cached
   metadata and a verified checkout are reused without network access.

6. **The lockfile records the source and checksum.**

   ```toml
   [[package]]
   name = "utils"
   version = "0.1.0"
   source = "registry+https://packages.example.com"
   checksum = "<64-hex archive digest>"
   ```

   The cache path is not written, so the lockfile is reproducible across
   machines.

7. **Publishing is not in this slice.** `kode publish` and registry
   authentication need their own trust and credential design. The metadata and
   archive layout above is the contract a future publish command must write.

## Consequences

- A project can depend on a versioned package from a registry without copying
  it or using Git.
- `kode install` is deterministic and works offline once the metadata and
  verified checkout are cached.
- A bad URL, missing version, checksum mismatch or modified cache produces
  E0418 with a specific message and fix hint.
- `curl` and `tar` must be installed to fetch a new registry package. Building
  from a verified cache does not need the network.
- Registry URLs and checksums are public in `kode.toml` and `kode.lock`.
  Credentials must not be embedded in the URL.

## Alternatives

- **Add an HTTP/TLS crate to the compiler.** Adds a dependency tree and binary
  size for one download path; rejected while `curl` is already used by the
  toolchain.
- **Use a custom archive format.** Avoids `tar`, but every publisher and mirror
  would need new tooling; rejected.
- **Trust the registry without a checksum.** A mirror or transport error could
  change package contents silently; rejected.
- **Store the cache path in `kode.lock`.** Breaks reproducibility and leaks a
  local path; rejected.
