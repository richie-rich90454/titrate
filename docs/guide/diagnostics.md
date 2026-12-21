# Diagnostics

`trc` reports compiler errors with a stable error code. The catalog lives in
`trc/src/errors.rs`; this page documents the `E0xxx` lexical range.

## Stable identifiers

Error codes are stable identifiers: once a code is assigned to a kind of error
it does not change meaning. Match on the code (not the message text) in tooling,
CI filters, editor plugins, and tests. Message templates may gain detail over
time, but the code for a given class of error stays the same.

The catalog is split by compiler phase:

| Range | Phase |
|-------|-------|
| `E0xxx` | Lexer (this page) |
| `E1xxx` | Parser |
| `E2xxx` | Analyzer (semantic) |
| `E3xxx` | Codegen |

`E0xx99`/`E1999`/`E2999`/`E3999` are per-phase "unknown" fallbacks.

## How the CLI prints them

The default output is text:

```text
error[E0001]: Unterminated string
  --> bad.tr:1:9
   |
 1 | let s = "abc
   |         ^
```

Semantic errors can add `  help: ...` lines after the caret.

With `--diagnostics-format=json` the same diagnostics go to stderr as JSON:

- Lexer and parser errors: one object per line.
- Analyzer errors: one array of objects per line, even when there are several.

```json
{"code":"E0001","message":"Unterminated string","line":1,"column":9,"suggestions":[]}
```

Keys are always in this order: `code`, `message`, `line`, `column`,
`suggestions`. `line`/`column` are 1-based or `null`. A suggestion is
`{"message": "...", "replacement": "..."}` with `replacement` possibly `null`.
The flag changes only rendering, not which diagnostics are produced or the exit
code (1 on error). Warnings and module-resolution/runtime errors stay plain
text.

## Strict vs `--compat` analysis

Analyzer errors (`E2xxx`) are produced after the lexer and parser succeed.

- **Strict (default):** `trc` loads imported modules, seeds the analyzer with
  their public names, then checks the root program. Every analyzer error is
  reported.
- **`--compat`:** keeps the legacy permissive behavior. The analyzer runs
  without imported modules, and if it fails on a file that has imports, those
  analyzer errors are discarded instead of failing the build. Files without
  imports still report errors normally.

`--compat` does not change lexical or parse diagnostics.

## E0xxx catalog

Every code below is defined in `trc/src/errors.rs`. "Message template" is the
prefix the lexer message must have for `classify_lexer_error` to return that
code. Codes marked *reserved* are defined but are not currently returned by the
classifier, so they cannot appear in output today.

| Code | Constant | Message template | Meaning | Trigger |
|------|----------|------------------|---------|---------|
| `E0001` | `LEX_UNTERMINATED_STRING` | `Unterminated string at {line}:{col}` | String literal reaches end of line or file. | `let s = "abc` |
| `E0002` | `LEX_UNTERMINATED_CHAR` | `Unterminated char literal at {line}:{col}` | Char literal ends at end of file. | `let c = '` (end of file) |
| `E0003` | `LEX_INVALID_STRING_ESCAPE` | `Unknown char escape \{ch} at {line}:{col}` or `Unterminated string escape at {line}:{col}` | Bad escape in a char literal, or a string escape cut off by EOF. | `let c = '\q';` |
| `E0004` | `LEX_INVALID_HEX_ESCAPE` | `Invalid hex escape \x{hex} at {line}:{col}[: {reason}]` | `\x` escape is empty or not valid hex. | `let s = "\x";` |
| `E0005` | `LEX_INVALID_UNICODE_ESCAPE` | `Invalid unicode escape \u{...} at {line}:{col}[: {reason}]` | `\u` escape has invalid digits or is not a Unicode scalar. | `let s = "\uZZZZ";` |
| `E0006` | `LEX_EMPTY_UNICODE_ESCAPE` | `Empty unicode escape \u{} at {line}:{col}` | Braced `\u{}` escape contains no digits. | `let s = "\u{}";` |
| `E0007` | `LEX_UNTERMINATED_UNICODE_ESCAPE` | `Unterminated unicode escape \u{hex} at {line}:{col}` | Unbraced `\uXXXX` escape hits EOF before four digits. | `let s = "\u12` (end of file) |
| `E0008` | `LEX_INVALID_CHAR_ESCAPE` | *reserved* | Bad char escape. | — |
| `E0009` | `LEX_INVALID_HEX_LITERAL` | `Invalid hex literal at {line}:{col}: {reason}` | `0x` literal has no digits or does not fit. | `let n = 0x;` |
| `E0010` | `LEX_INVALID_OCT_LITERAL` | `Invalid octal literal at {line}:{col}: {reason}` | `0o` literal has no digits or does not fit. | `let n = 0o8;` |
| `E0011` | `LEX_INVALID_BIN_LITERAL` | `Invalid binary literal at {line}:{col}: {reason}` | `0b` literal has no digits or does not fit. | `let n = 0b2;` |
| `E0012` | `LEX_INVALID_DEC_LITERAL` | *reserved* | Bad decimal literal. | — |
| `E0013` | `LEX_INVALID_FLOAT_LITERAL` | `Invalid float literal at {line}:{col}: {reason}` | Float text cannot be parsed. | `let x = 1e+;` |
| `E0014` | `LEX_INVALID_CHAR_LITERAL` | *reserved* | Bad char literal. | — |
| `E0015` | `LEX_INVALID_BYTE_LITERAL` | `Invalid byte literal character at {line}:{col}` | Byte literal contains a non-ASCII character. | `let b = b'é';` |
| `E0016` | `LEX_NUMBER_OUT_OF_RANGE` | *reserved* (`... out of range ...`) | Numeric literal out of range. | — |
| `E0017` | `LEX_INVALID_RAW_STRING_DELIM` | *reserved* | Bad raw-string delimiter. | — |
| `E0018` | `LEX_UNTERMINATED_RAW_STRING` | `Unterminated raw string at {line}:{col}` | Raw string has no closing delimiter. | `let s = r"abc` |
| `E0019` | `LEX_INVALID_NUMBER_SUFFIX` | *reserved* | Bad integer suffix. | — |
| `E0020` | `LEX_INVALID_FLOAT_SUFFIX` | *reserved* | Bad float suffix. | — |
| `E0021` | `LEX_MALFORMED_NUMBER` | *reserved* | Malformed number. | — |
| `E0022` | `LEX_UNTERMINATED_BLOCK_COMMENT` | *reserved* | Unterminated `/* ... */`. | — |
| `E0023` | `LEX_UNRECOGNIZED_CHAR` | *reserved* | Unrecognized character. | — |
| `E0099` | `LEX_UNKNOWN` | anything unmatched by the above | Fallback for lexer messages with no specific code. | `let s = "\q";` |

Some lexer failures deliberately land in `E0099` because their message does not
match a specific prefix. For example an invalid escape in a *string*
(`Unknown escape \q`) is not the char-literal message and falls through, while
an unknown *char* escape is `E0003`.

Note that an unrecognized character is currently emitted as a lexer
`Error` token rather than a lexer error, and an unterminated block comment is
consumed silently to EOF; neither currently produces `E0023`/`E0022`.

## Developer commands (`trc fmt`, `trc lint`)

- `trc fmt <file>` prints formatted source to stdout; `trc fmt <file> --write` rewrites the file in place. The formatter is conservative and line-based: it strips trailing whitespace, expands leading tabs to four spaces, trims trailing blank lines, and ensures one final newline. It never reorders or rewrites tokens.
- `trc lint <file>` prints advisory warnings and exits with status 1 when any are found. It runs the real lexer and parser, then reports `L0001` for an import whose last path segment is never used later in the file and `L0002` for a `TODO`/`FIXME` marker in a comment. Syntax errors are left to the compiler.

## Language server (`trc lsp`)

`trc lsp` starts a language server that speaks LSP over stdio (JSON-RPC with
`Content-Length` framing), for editor integration.

Supported requests and notifications:

- lifecycle: `initialize`, `initialized`, `shutdown`, `exit`
- documents: `textDocument/didOpen`, `didChange`, `didClose`
- features: `textDocument/publishDiagnostics` (pushed after every document
  change), `textDocument/formatting`, `textDocument/hover`,
  `textDocument/completion`, `textDocument/definition`,
  `textDocument/documentSymbol`, `textDocument/references`,
  `textDocument/prepareRename`, `textDocument/rename`,
  `textDocument/codeAction`, `textDocument/inlayHint`

Diagnostics are the same lexer, parser and analyzer errors the compiler
produces, with positions translated from the compiler's 1-based line/column to
LSP's 0-based line and UTF-16 character. Formatting applies the `trc fmt`
formatter. Hover shows the signature of the declaration under the cursor, or the
enclosing function when the cursor is on something else.

Completion offers parameters, locals declared before the cursor, class fields,
the document's declarations and its imported module names. After a `.` or `::`
it instead lists the members of the matching stdlib module. Definition jumps to
the declaration of an identifier (local, parameter, field, or top-level
function/class/interface/enum). Document symbols return a hierarchical outline,
and references return every occurrence of the identifier under the cursor.

Rename is offered for locals, parameters and top-level declarations:
`prepareRename` returns the identifier range (or null when the position is not
renameable), and `rename` returns a `WorkspaceEdit` rewriting every occurrence
found by the references logic, rejecting new names that are not a single valid
identifier. Code actions offer one quick fix today: when a parser diagnostic
reads `Expected ;, ...`, an action inserts the missing semicolon after the last
non-whitespace character before the reported position. Inlay hints annotate
`let`/`var` declarations without a type annotation when the initializer has an
obvious type: an int, double, string, char or bool literal, or a
`new Type(...)` constructor.

Known limits: scope is approximated from declaration order (the innermost
declaration that starts at or before the cursor), so shadowing and nested scopes
are not modeled and references/rename do not distinguish shadowed names. Rename
therefore rewrites every occurrence of the same spelling in the document, and
field declarations are not offered as rename targets. Code actions are limited
to what the diagnostic text alone makes computable; there is no unused-import
fix because unused imports are a `trc lint` warning, not an LSP diagnostic.
Stdlib member completion reads the module file from the workspace `lib/tt`
directory; it prefers the path named by an import and otherwise searches for a
file whose stem matches the receiver case-insensitively, and returns nothing
when no file is found. The server reads documents from memory (never writes
files); the only disk reads are stdlib module sources for member completion.

## Debug adapter (`trc dap`)

`trc dap` runs a minimal Debug Adapter Protocol server over stdio, using the
same `Content-Length` framing as the language server, for debugger integration
in editors.

Supported requests:

- lifecycle: `initialize`, `launch`, `configurationDone`, `disconnect`,
  `terminate`
- execution: `continue`, `next`, `stepIn`, `stepOut` (`pause` is rejected)
- inspection: `threads`, `stackTrace`, `scopes`, `variables`, `evaluate`
- breakpoints: `setBreakpoints`, `setExceptionBreakpoints`

`launch` takes `{ "program": "<path.tr>", "stopOnEntry": true|false }` and
compiles the program with the normal pipeline (lexer, parser, analyzer,
bytecode compiler). `configurationDone` starts the program in a worker thread.
`setBreakpoints` maps each requested source line to the first bytecode offset
that executes it, using the compiler's per-chunk `source_lines` line table; a
line with no compiled code is reported `verified: false`. Breakpoints can be
changed while the program runs.

The worker installs a debug hook on the VM that runs before every instruction.
The hook checks the active breakpoints and the pending step request; when it
stops it captures the live call frames and the active frame's locals, emits a
`stopped` event and blocks until the client sends `continue`, `next`, `stepIn`
or `stepOut`. While paused, `stackTrace` reports every live frame, `scopes`
offers a `Locals` scope per frame, `variables` returns the captured locals and
`evaluate` resolves a local's name (falling back to scalar literals). A step
advances to the next source line: `next` stays in the current frame,
`stepIn` may enter a callee and `stepOut` returns to a shallower frame.

Local names come from the slot layout, since the compiler does not keep local
names in the bytecode: `this` for a method receiver, `argN` for parameters and
`localN` for other slots. Program output is forwarded as `output` events,
followed by `terminated`/`exited`.

