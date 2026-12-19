# Support

Kode is a small open-source project maintained by one person. Clear reports and
small reproductions are the fastest way to get help.

## Where to go

- **Bug:** open an issue with the bug template. Include the smallest `.kode`
  program that shows the problem, the error code, and the output of
  `kode doctor` (version, target, backend, runtime ABI).
- **Feature or language change:** open an issue with the feature template.
  Language changes need a test and a short ADR; see
  [CONTRIBUTING.md](CONTRIBUTING.md).
- **Security problem:** do **not** open a public issue. Follow
  [SECURITY.md](SECURITY.md) and email `info@ecocee.in` with a `[security]`
  subject, or use GitHub's private vulnerability reporting.
- **Documentation or installation trouble:** check
  [INSTALLATION.md](docs/INSTALLATION.md), [docs/STATUS.md](docs/STATUS.md) and
  [docs/VERSIONING.md](docs/VERSIONING.md) first; then open an issue with the
  command you ran and its output.

## Supported versions

Only the latest published release receives fixes. Kode programs embed the
runtime, so a runtime fix requires rebuilding the program. The current status
and feature-support matrix are in [docs/STATUS.md](docs/STATUS.md); platform
limits are in [docs/reference/platforms.md](docs/reference/platforms.md).

## Response expectations

The maintainer works on Kode in spare time: expect days, not minutes. A small
reproduction and a focused pull request are reviewed first. Participation is
covered by [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
