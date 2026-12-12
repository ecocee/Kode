# Kode documentation

One page that tells you which page to read. If you are new, start with the
[README](../README.md) and the [cheat sheet](cheatsheet.md); everything else can
wait until you need it.

## Guides

| I want to… | Read |
| --- | --- |
| go from an empty machine to a deployed binary | [getting-started.md](getting-started.md) |
| install, pin a version, upgrade, uninstall | [install.md](install.md) |
| add a dependency, or understand `kode.toml` | [packages.md](packages.md) |
| learn the language in one page | [cheatsheet.md](cheatsheet.md) |
| read the exact syntax and semantics | [spec/](spec/) |
| try real programs | [examples/](../examples/README.md) |
| use my editor, completion and rename | [editors.md](editors.md) |
| know what is implemented today | [STATUS.md](STATUS.md) |
| see which systems are supported | [platforms.md](platforms.md) |
| understand the Windows situation | [windows.md](windows.md) |
| build from source and pick a toolchain | [toolchain.md](toolchain.md) |
| look up an error or warning code | [errors/index.md](errors/index.md) |
| cut a release | [releasing.md](releasing.md) |
| understand how the compiler and runtime fit together | [architecture.md](architecture.md) |
| understand database support architecture | [database.md](database.md) |
| read the measurements | [benchmarks/report.md](../benchmarks/report.md) |

## Design and history

These explain *why* the language and compiler look the way they do. They are
reference material, not tutorials.

- [Architecture decisions (ADRs)](adr/) — one record per decision.
- [Design notes](design/) — longer working documents.
- [Roadmap](ROADMAP.md) and [plan for v1](PLAN-v1.md) — what comes next.
- [Self-hosting plan](PLAN-self-hosting.md) — the compiler ported to Kode.
- [VS Code extension plan](PLAN-vscode-extension.md) — moving the extension into
  this repository, and what that needs first.
- [Language decisions for 0.4](PROPOSAL-0.4-language-decisions.md) — checked
  arithmetic, `weak` references and Windows release reliability, as a proposal.
- [Website plan](PLAN-website.md) — what the deployed site says today, and the
  generated snapshot that replaces retyped version and feature copy.
- [Audit](KODE_AUDIT.md) and
  [LLVM distribution and Windows DX](LLVM_DISTRIBUTION_AND_WINDOWS_DX.md) —
  measurements behind the toolchain decisions.

## Contributing to the docs

Documentation changes land with the code they describe. If a link here is
wrong, fixing it is a welcome first pull request; see
[CONTRIBUTING.md](../CONTRIBUTING.md).
