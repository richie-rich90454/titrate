# Diagnostics

`trc` reports compiler errors with a stable error code. The catalog lives in
`trc/src/errors.rs`; this page documents the `E0xxx` lexical and `E2xxx`
semantic ranges.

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

## E2xxx catalog

Semantic errors are free-form messages from the analyzer, mapped to a code by
`classify_semantic_error` in `trc/src/errors.rs`. Only the first line of the
message is matched; the `  help: ...` suggestion lines appended by
`CompileError`'s `Display` never affect the code.

Every message the analyzer can produce has a specific code. `E2999` remains for
messages that come from outside the catalog (for example a custom error built by
a caller), not as a bucket for real analyzer errors.

| Code | Constant | Message template | Meaning | Example |
|------|----------|------------------|---------|---------|
| `E2000` | `SEM_UNDECLARED_IDENTIFIER` | `undeclared identifier...` | A name is used before it is declared or imported. Also covers `undeclared identifier in assignment`. | `undeclared identifier: 'cont'` |
| `E2001` | `SEM_USE_OF_MOVED_VARIABLE` | `use of moved variable...` | A value was moved and is used again. | `use of moved variable: 'x'` |
| `E2002` | `SEM_DUPLICATE_DECLARATION` | `duplicate declaration...` | A name is declared twice in the same scope (function, class, interface, enum, variant). | `duplicate declaration: 'foo' is already declared in this scope` |
| `E2003` | `SEM_TYPE_MISMATCH` | `type mismatch...` | Initializer or assigned value is not assignable to the declared type. | `type mismatch in variable 'x': cannot assign string to int` |
| `E2004` | `SEM_RETURN_TYPE_MISMATCH` | `return type mismatch...` | `return` expression type differs from the function return type. | `return type mismatch in function 'f': expected int, found string` |
| `E2005` | `SEM_MISSING_RETURN` | `... is missing a return statement` / `... must return a value` | A non-void function can fall off the end, or `return;` has no value. | `function 'f' is missing a return statement: expected return type int` |
| `E2006` | `SEM_CONDITION_NOT_BOOL` | `... condition must be bool` | `if`/`while`/`do`/`for` condition is not `bool`. | `if condition must be bool, found int` |
| `E2007` | `SEM_FIELD_NOT_FOUND` | `field ... not found` | *Reserved:* no analyzer message emits this yet. | — |
| `E2008` | `SEM_METHOD_NOT_FOUND` | `method ... not found` | *Reserved:* no analyzer message emits this yet. | — |
| `E2009` | `SEM_NOT_AN_ENUM_VARIANT` | `... is not an enum variant` | A `switch` case constructor names a symbol that is not a variant. | `'c' is not an enum variant` |
| `E2010` | `SEM_VARIANT_NOT_IN_ENUM` | `variant ... does not belong to enum...` | A case uses a variant from a different enum than the matched value. | `variant 'Circle' does not belong to enum 'Color'` |
| `E2011` | `SEM_TUPLE_ARITY_MISMATCH` | `tuple destructuring expects...` | Number of names differs from the tuple element count. | `tuple destructuring expects 2 elements, found 1` |
| `E2012` | `SEM_TUPLE_NOT_TUPLE_TYPE` | `tuple destructuring requires a tuple type...` | Right-hand side of a tuple destructuring is not a tuple. | `tuple destructuring requires a tuple type, found int` |
| `E2013` | `SEM_REGION_ESCAPE` | `region-allocated value...` | A region-allocated value escapes its region (e.g. returned). | `region-allocated value 'buf' escapes its region` |
| `E2014` | `SEM_RETURN_BORROW_LOCAL` | `cannot return a borrow of a local...` | Returning a reference to a local that dies with the frame. | `cannot return a borrow of a local variable` |
| `E2015` | `SEM_PATTERN_BINDING_ARITY` | `pattern for variant...` | A variant pattern binds a different number of names than the variant has fields. | `pattern for variant 'Some' binds 2 name(s) but the variant has 1 field(s)` |
| `E2016` | `SEM_NON_EXHAUSTIVE_MATCH` | `non-exhaustive pattern match...` | A `switch` on an enum misses variants and has no default/wildcard (only reported as an error in `ExhaustiveMode::Error`). | `non-exhaustive pattern match: missing variant Green` |
| `E2017` | `SEM_BORROW_CONFLICT` | `cannot read/borrow/assign ...` | Borrow-checker conflict: read or assignment while borrowed, borrow while borrowed or moved, or a second mutable borrow. | `cannot mutably borrow 'x' while it is immutably borrowed` |
| `E2018` | `SEM_ARGUMENT_COUNT` | `function/method/constructor ... expects ... arguments...` | Call argument count differs from the declaration. | `function 'add' expects 2 arguments, found 1` |
| `E2019` | `SEM_INVALID_OPERANDS` | `operator ... cannot be applied` / `arithmetic/logical/bitwise operator...` | Binary operator applied to incompatible operand types. | `operator + cannot be applied to bool and int` |
| `E2020` | `SEM_INVALID_UNARY_OPERAND` | `unary ...` | Unary `-`, `!` or `~` applied to an incompatible type. | `unary - requires numeric operand, found string` |
| `E2021` | `SEM_UNDECLARED_TYPE` | `undeclared type...` | A type name used in `new T(...)` is neither declared nor imported. | `undeclared type: 'Widget'` |
| `E2022` | `SEM_NOT_A_TYPE` | `... is a variable/function/variant, not a type` | A value or callable name is used where a type is expected. | `'x' is a variable, not a type` |
| `E2023` | `SEM_INVALID_DEREFERENCE` | `dereference requires...` | `*expr` on something that is not `Owned<T>` or a reference. | `dereference requires Owned or reference type, found int` |
| `E2024` | `SEM_OWNED_TYPE_MISMATCH` | `Owned<...> cannot hold...` | `Owned<T>(value)` where the value is not assignable to `T`. | `Owned<int> cannot hold string` |
| `E2025` | `SEM_INVALID_ERROR_PROPAGATION` | `? operator...` | `?` used outside a function returning `Result`, or with no return type. | `? operator can only be used in functions returning Result, found return type int in function 'f'` |
| `E2026` | `SEM_INVALID_AWAIT` | `'await'...` | `await` outside an `async fn`, or awaiting a non-`Result` value. | `'await' is only allowed inside an async function, found in 'f'` |
| `E2027` | `SEM_INVALID_CAST` | `cannot cast from...` | Unsupported `as` cast (allowed: numeric↔numeric, numeric↔bool, int↔char). | `cannot cast from string to int` |
| `E2028` | `SEM_NOT_A_CLASS` | `... is not a class` | Static call target is neither a class nor a builtin module. | `'foo' is not a class` |
| `E2029` | `SEM_ASSIGN_TO_IMMUTABLE` | `cannot assign to immutable variable...` | Assignment to a `let`/`const`. | `cannot assign to immutable variable: 'x'` |
| `E2030` | `SEM_ASSIGN_TO_NON_VARIABLE` | `cannot assign to non-variable...` | Assignment target resolves to a function/class/variant. | `cannot assign to non-variable: 'foo'` |
| `E2031` | `SEM_INVALID_ASSIGNMENT_TARGET` | `invalid assignment target` | Left-hand side is not a variable, field access, or index. | `invalid assignment target` |
| `E2032` | `SEM_CLOSURE_RETURN_MISMATCH` | `closure return type mismatch...` | Closure expression type differs from its declared return type. | `closure return type mismatch: expected int, found string` |
| `E2033` | `SEM_CLOSURE_MISSING_RETURN` | `closure is missing a return statement...` | A non-void closure body has no expression and does not always return. | `closure is missing a return statement for type int` |
| `E2999` | `SEM_UNKNOWN` | anything unmatched by the above | Fallback for semantic messages from outside the catalog. | `some custom analyzer message` |

## Developer commands (`trc fmt`, `trc lint`)

- `trc fmt <file>` prints formatted source to stdout; `trc fmt <file> --write` rewrites the file in place. The formatter is conservative and line-based: it strips trailing whitespace, expands leading tabs to four spaces, trims trailing blank lines, and ensures one final newline. It never reorders or rewrites tokens.
- `trc lint <file>` prints advisory warnings and exits with status 1 when any are found. It runs the real lexer and parser, then reports `L0001` for an import whose last path segment is never used later in the file and `L0002` for a `TODO`/`FIXME` marker in a comment. Syntax errors are left to the compiler.

## Language server (`trc lsp`)

`trc lsp` starts a language server that speaks LSP over stdio (JSON-RPC with
`Content-Length` framing), for editor integration.

Supported requests and notifications:

- lifecycle: `initialize`, `initialized`, `shutdown`, `exit`
- documents: `textDocument/didOpen`, `didChange`, `didSave`, `didClose`,
  `workspace/didChangeWatchedFiles`
- features: `textDocument/publishDiagnostics` (pushed after every document
  change), `textDocument/formatting`, `textDocument/hover`,
  `textDocument/completion`, `textDocument/definition`,
  `textDocument/documentSymbol`, `textDocument/references`,
  `textDocument/prepareRename`, `textDocument/rename`,
  `textDocument/codeAction`, `textDocument/inlayHint`

`initialize` reads the workspace roots from `rootUri` and `workspaceFolders`,
and advertises workspace-folder support and `textDocumentSync.save`.

Diagnostics are the same lexer, parser and analyzer errors the compiler
produces, with positions translated from the compiler's 1-based line/column to
LSP's 0-based line and UTF-16 character. Formatting applies the `trc fmt`
formatter. Hover shows the signature of the declaration under the cursor, or the
enclosing function when the cursor is on something else.

Completion offers parameters, locals declared before the cursor, class fields,
the document's declarations and its imported module names. After a `.` or `::`
it instead lists the members of the matching stdlib module. Definition jumps to
the declaration of an identifier (local, parameter, field, or top-level
function/class/interface/enum); when the name is not declared in the current
document it searches the imported modules and other open documents. Document
symbols return a hierarchical outline, and references return every occurrence
of the identifier under the cursor across the workspace.

A module index is built from each workspace root's `lib/tt` tree (file stem and
dotted module path to file). It is rebuilt on `didChangeWatchedFiles` and
`didSave`, and both notifications re-publish diagnostics for every open
document. An `import tt::x::Y` resolves against that index, so definition,
references and rename can jump into imported modules.

Rename is offered for locals, parameters and top-level declarations:
`prepareRename` returns the identifier range (or null when the position is not
renameable), and `rename` returns a `WorkspaceEdit` rewriting every occurrence
found by the references logic across open documents and imported modules,
rejecting new names that are not a single valid identifier. Code actions offer
one quick fix today: when a parser diagnostic reads `Expected ;, ...`, an
action inserts the missing semicolon after the last non-whitespace character
before the reported position. Inlay hints annotate `let`/`var` declarations
without a type annotation when the initializer has an obvious type: an int,
double, string, char or bool literal, or a `new Type(...)` constructor.

Known limits: scope is approximated from declaration order (the innermost
declaration that starts at or before the cursor), so shadowing and nested scopes
are not modeled and references/rename do not distinguish shadowed names. Rename
therefore rewrites every occurrence of the same spelling in the searched
documents, and field declarations are not offered as rename targets. Code
actions are limited to what the diagnostic text alone makes computable; there
is no unused-import fix because unused imports are a `trc lint` warning, not an
LSP diagnostic. Cross-document search covers open documents plus the modules a
document imports; files that are neither open nor imported are not scanned.
Stdlib member completion reads the module file from the workspace `lib/tt`
directory; it prefers the path named by an import and otherwise searches for a
file whose stem matches the receiver case-insensitively, and returns nothing
when no file is found. The server reads documents from memory (never writes
files); the only disk reads are workspace module sources for completion and
cross-document resolution.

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

