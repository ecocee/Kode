# Editors

Kode ships a language server. It is the compiler's own front end, so an editor shows
exactly what `kode check` reports: the same codes, the same hints, the same line numbers.

```
kode lsp        # JSON-RPC on stdin/stdout
```

What it does today:

| Feature | Notes |
|---|---|
| Diagnostics | for the open buffer (unsaved changes included), pushed once the typing pauses — about 120 ms — and immediately before any request |
| Hover | type of the expression under the cursor |
| Completion | keywords, top-level items, stdlib functions, namespaces, local variables; stdlib methods after `.` |
| Document symbols | functions, classes, methods, fields, enums, interfaces, constants, tests |
| Formatting | the same re-indenter as `kode fmt` |
| Go to definition | declaration of a call or name under the cursor |
| References | every use of a name in the document |
| Rename | renames a name through the whole document, refusing keywords |
| Code actions | quick fixes for unused variables (prefix with `_`), "did you mean" suggestions, and missing imports that resolve to an existing module |
| Signature help | parameter types and the active parameter inside a call |

A change is not checked per keystroke: the buffer is checked once it has been
quiet for about 120 ms, and a request (hover, completion, formatting) flushes any
pending change first, so an answer never comes from text that has been replaced.

Not yet: inlay hints, workspace-wide rename across files, and a completion that
knows every standard-library method's parameters.

## Visual Studio Code

The extension is its own repository (`ecocee/kode-lsp`, checked out here as the
untracked `kode-lsp/` folder) at version 0.1.7. It contributes the grammar,
snippets, theme and file icons, starts `kode lsp` for hover, completion,
navigation, signature help and formatting, and adds the `Kode` icon theme.

The Marketplace listing (`ECOCEE.kode`) is older than that folder and its
description advertises constructs this language does not have — macros, async
syntax and `::` paths among them. Until it is republished, install the VSIX built
from this repository rather than the listing:

```bash
git clone https://github.com/ecocee/kode-lsp.git
cd kode-lsp
npm ci
npx @vscode/vsce package --out kode.vsix
code --install-extension kode.vsix
```

If `kode` is not on `PATH`, point the extension at the binary in `settings.json`:

```json
{
  "kode.server.path": "/Users/you/Projects/Kode/target/release/kode",
  "kode.trace.server": "off"
}
```

The extension reports a missing server once, with buttons for the install guide
and for that setting, instead of failing silently; everything except the compiler
features (grammar, snippets, theme) still works without it. `kode.trace.server`
shows the JSON-RPC traffic in the `Kode Language Server` output channel when set
to `messages` or `verbose`.

## Neovim

Built-in LSP client, no plugin needed:

```lua
vim.filetype.add({ extension = { kode = "kode" } })

vim.api.nvim_create_autocmd("FileType", {
  pattern = "kode",
  callback = function(args)
    vim.lsp.start({
      name = "kode",
      cmd = { "kode", "lsp" },
      root_dir = vim.fs.dirname(vim.fs.find({ "kode.toml" }, { upward = true })[1])
        or vim.fs.dirname(args.file),
    })
  end,
})
```

Useful mappings while the server is attached:

```lua
vim.keymap.set("n", "K", vim.lsp.buf.hover, { buffer = 0 })
vim.keymap.set("n", "gd", vim.lsp.buf.definition, { buffer = 0 })
vim.keymap.set("n", "<leader>rn", vim.lsp.buf.rename, { buffer = 0 })
vim.keymap.set("n", "<leader>ca", vim.lsp.buf.code_action, { buffer = 0 })
```

## Helix

`languages.toml`:

```toml
[language-server.kode]
command = "kode"
args = ["lsp"]

[[language]]
name = "kode"
scope = "source.kode"
file-types = ["kode"]
comment-token = "//"
language-servers = ["kode"]
indent = { tab-width = 4, unit = "    " }
```

## Debugging the server

The server writes only protocol messages on stdout, so it is safe to pipe it. Anything
unexpected is reported on stderr:

```
kode lsp 2> /tmp/kode-lsp.log
```

A malformed message is logged and skipped; the server stays up.
