# 0059 — Git package dependencies

Status: accepted. Date: 2026-12-17.

## Context

Kode packages resolve dependencies by path only (ADR 0022). That works on one
machine but cannot share a package across projects without copying it. The
package manager has no registry, no version resolution and no cache.

A full registry and publishing flow is larger than this step. Git already
provides immutable content identities and a transport that works with hosted
repositories, local folders and CI fixtures. The compiler must choose how to
fetch a Git package, where to keep it, what to write into `kode.lock`, and how
to fail when the network, the revision or the cache is wrong.

## Decision

1. **A Git dependency is pinned to one full commit.** `kode.toml` writes:

   ```toml
   [dependencies]
   utils = { git = "https://example.com/utils.git", rev = "<40-hex commit>" }
   ```

   `rev` must be a full 40-character SHA-1 or 64-character SHA-256 commit id.
   A branch or tag name is rejected (E0406), so the manifest cannot move on its
   own. `kode add <name> --git <url> --rev <commit>` writes this entry. A
   dependency has either `path` or `git`, never both.

2. **The compiler shells out to `git`.** No Git crate is added to the binary.
   It runs `git clone --no-checkout` and `git checkout --detach <rev>` with
   `GIT_TERMINAL_PROMPT=0`, so a missing credential fails instead of prompting.

3. **Checkouts live in a cache.** The cache is `KODE_PACKAGE_CACHE` when set,
   then `XDG_CACHE_HOME/kode/packages`, `LOCALAPPDATA/kode/packages`, or
   `~/.cache/kode/packages`. A checkout is stored under
   `git/<sha256(url)>/<rev>/`, so the cache path does not expose a URL with
   credentials. A cached checkout is reused without network access when its
   `HEAD` equals the pinned commit and `git status --porcelain` is empty.

4. **Integrity is the commit id plus a clean checkout.** The checkout must
   resolve to the pinned commit and must have no modified or untracked files.
   A mismatch is E0418, with a hint to remove the cache folder and run
   `kode install` again. It is not silently repaired.

5. **The lockfile records reproducible sources.** A Git package writes:

   ```toml
   [[package]]
   name = "utils"
   version = "0.1.0"
   source = "git+https://example.com/utils.git"
   rev = "<40-hex commit>"
   ```

   It does not write the cache path, so the lockfile is the same on every
   machine. Path dependencies keep the existing relative `path` record.

6. **Path dependencies are unchanged.** Existing `{ path = "..." }` manifests,
   lockfiles and tests keep their behavior.

7. **The registry is deferred.** A registry name and version rule needs its own
   trust model for metadata, archives, checksums and publishing. This ADR
   decides only Git sources; a future ADR will add a registry and can reuse the
   `source` field and the cache directory.

## Consequences

- A project can depend on a package from a Git URL without copying it.
- `kode install` is deterministic and works offline once the pinned checkout
  is cached.
- A wrong URL, a missing revision and a modified cache produce E0418 with a
  specific message and a fix hint.
- Git must be installed to fetch a new dependency. Building from an existing
  cache does not run Git's network code, but it still verifies the checkout
  with `git`.
- A URL written in `kode.toml` and `kode.lock` is public. Credentials must not
  be embedded in the URL.
- The cache is per user, not per project. Removing a cache entry is safe; the
  next install checks it out again.
- Submodules are not fetched. A package must contain the files it needs in the
  pinned commit.

## Alternatives

- **Link a Git library.** Adds a crate and a dependency tree to every compiler
  binary for an operation the user already has `git` for; rejected.
- **Allow a branch or tag in `kode.toml`.** Convenient, but the lockfile could
  drift from the manifest and two machines could resolve different commits;
  rejected for the first slice.
- **Copy packages into the repository (vendoring).** Reproducible, but it
  bloats the project and still needs a fetch command; the cache covers the
  offline case without changing the tree.
- **Store the cache path in `kode.lock`.** Breaks reproducibility across
  machines and leaks a local path; rejected.
