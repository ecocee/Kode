# Kode documentation

Start with the [project README](../README.md) and the
[cheat sheet](reference/cheatsheet.md). This page is the map of everything else.

| Section | What it holds | Entry point |
| --- | --- | --- |
| Guides | install, packages, editors, toolchain | [guides/](guides/README.md) |
| Reference | the language spec, error codes, platforms | [reference/](reference/README.md) |
| Architecture | compiler, runtime, memory, tests, self-hosting | [architecture/](architecture/README.md) |
| Decisions | one ADR per design choice | [adr/](adr/README.md) |
| Audits | dated evidence snapshots | [audits/](audits/README.md) |
| Planning | roadmaps, plans and proposals | [planning/](planning/README.md) |
| Operations | releasing, CI, sanitizers | [operations/](operations/README.md) |
| Status | what is implemented today, support matrix and limits | [STATUS.md](STATUS.md) |
| Project pages | architecture overview, install/dev/test/release entry points, versioning, support | [ARCHITECTURE.md](ARCHITECTURE.md), [INSTALLATION.md](INSTALLATION.md), [DEVELOPMENT.md](DEVELOPMENT.md), [TESTING.md](TESTING.md), [RELEASING.md](RELEASING.md), [VERSIONING.md](VERSIONING.md), [SUPPORT.md](../SUPPORT.md) |

## Common tasks

| I want to… | Read |
| --- | --- |
| go from an empty machine to a running program | [guides/getting-started.md](guides/getting-started.md) |
| install, pin a version, upgrade, uninstall | [INSTALLATION.md](INSTALLATION.md) / [guides/install.md](guides/install.md) |
| understand version numbers, ABI and compatibility | [VERSIONING.md](VERSIONING.md) |
| set up a development checkout | [DEVELOPMENT.md](DEVELOPMENT.md) |
| run tests, fuzzing and self-host gates | [TESTING.md](TESTING.md) |
| add a dependency, or understand `kode.toml` | [guides/packages.md](guides/packages.md) |
| learn the language in one page | [reference/cheatsheet.md](reference/cheatsheet.md) |
| read the exact syntax and semantics | [reference/spec/](reference/spec/) |
| try real programs | [../examples/README.md](../examples/README.md) |
| use my editor | [guides/editors.md](guides/editors.md) |
| know what is implemented today | [STATUS.md](STATUS.md) |
| see which systems are supported | [reference/platforms.md](reference/platforms.md) |
| understand the Windows situation | [reference/windows.md](reference/windows.md) |
| build from source and pick a toolchain | [guides/toolchain.md](guides/toolchain.md) |
| look up an error or warning code | [reference/errors/index.md](reference/errors/index.md) |
| cut a release | [RELEASING.md](RELEASING.md) / [operations/releasing.md](operations/releasing.md) |
| understand how the compiler and runtime fit together | [ARCHITECTURE.md](ARCHITECTURE.md) / [architecture/compiler.md](architecture/compiler.md) |
| get help or report a problem | [SUPPORT.md](../SUPPORT.md) |
| set up Kode from a coding agent | [agents/setup.md](agents/setup.md) (published at https://kode.ecocee.in/setup.md) |
| give an agent a compact list of Kode pages | [llms.txt](https://kode.ecocee.in/llms.txt) |

## Design and history

- [Architecture decisions](adr/README.md) — one record per decision, plus the
  numbering gaps.
- [Architecture](architecture/README.md) — the compiler, runtime, memory model and
  self-hosting port.
- [Standard-library boundaries](architecture/stdlib-boundaries.md) — intrinsic,
  runtime function, native library, Kode module or package.
- [Audits](audits/README.md) — dated evidence, not current documentation.
- [Planning](planning/README.md) — the roadmap, the v1 plan and proposals.
- [Restructure tracker](planning/restructure.md) — the phases and their status.

## Contributing to the docs

Documentation changes land with the code they describe. Read
[guides/documentation-conventions.md](guides/documentation-conventions.md) before
you add a page. `scripts/check-links.py` checks every relative link and runs in
CI.
