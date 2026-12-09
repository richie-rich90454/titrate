# Module System (Internals)

Every `.tr` file is a module. This page documents how import paths become module
names, how each module gets its own symbol scope, how a module's own declarations
shadow imports, how `STATIC_CALL` dispatches, and the naming rule that keeps
top-level names unambiguous.

The implementation lives in
`trc/src/bytecode/compiler/resolver.rs` and
`trc/src/bytecode/compiler/mod.rs`, with the call paths in
`expr_call.rs` / `expr_access.rs` and the runtime dispatch in
`trc/src/bytecode/vm/object.rs`.

## Module naming rule

An import path is resolved to a file first, and the module name is derived from
that file path, not from the import path.

`ModuleResolver::resolve` (`resolver.rs`) searches, in order: `root_dir`,
`root_dir/lib`, then the `lib/` directory of every ancestor of `root_dir`. For an
import path `[a, b, c, d]` it tries progressively shorter prefixes:
`a/b/c/d.tr`, `a/b/c.tr`, `a/b.tr`, `a.tr`. This is what allows a nested-type
import such as `import tt::calculus::Symbolic::Expr;` to resolve to
`tt/calculus/Symbolic.tr` when `Expr` is a class declared inside `Symbolic.tr`.

`Compiler::path_to_dotted_name` (`resolver.rs`) then turns the resolved file path
into the dotted module name:

- It canonicalizes the path, finds the **last** `lib` component (`rposition`),
  and joins every component after it with `.`. So `lib/tt/lang/Integer.tr`
  becomes `tt.lang.Integer`, and the doc comment's example
  `lib.tt.algo.Graph` becomes `tt.algo.Graph`.
- If there is no `lib` component, it makes the path relative to `root_dir`,
  drops `..` and drive components, strips a leading `lib`, and joins the rest
  with `.`.

`Compiler::process_imports` (`resolver.rs`) loads each resolved file under that
derived name, so the loaded module is `tt.calculus.Symbolic`, not
`tt.calculus.Symbolic.Expr`. `Compiler::load_module` (`mod.rs`) deduplicates by
dotted name through `module_map`. Glob imports (`import tt::io::*`) go through
`ModuleResolver::resolve_glob`, which enumerates the `.tr` files in the
corresponding directory.

## Per-module symbol scope

`Compiler::compile_with_modules` (`mod.rs`) drives multi-file compilation:

1. Process imports from the root program, then recursively from every loaded
   module until no new modules appear.
2. Topologically sort modules by their imports (`topological_sort`). Cycles are
   broken by skipping the back-edge (`topo_visit`), which is safe because
   declarations are registered before bodies are compiled.
3. First pass: register **all** module declarations with mangled names
   (`register_module_declarations`), so every module's symbols exist before any
   import is resolved. This is what makes circular imports work.
4. Second pass, per module: set `current_module`, **clear `symbol_table`**,
   register only that module's imports (`register_imported_symbols`), then
   compile it (`compile_module_program`).

The symbol table is a single table that is swapped per module, not a nested
scope. The comment in `compile_with_modules` is explicit: it is rebuilt from the
module's own imports only, otherwise imports registered for an earlier module
leak in and a same-named symbol from another module can win.

`Compiler::register_imported_symbols` (`resolver.rs`) fills the table:

- Glob imports register all public symbols of every module whose name matches
  the directory prefix.
- A multi-segment import treats the last segment as a symbol name and the rest
  as the module path, preferring the file module `parent.Symbol` over the parent
  directory module, and registers **all** public declarations of the resolved
  module (not just the named symbol).

`Compiler::register_public_symbols_from_module_index` (`resolver.rs`) only
registers public declarations: functions need `public`, while classes, enums and
constants are registered unconditionally by this function. Names are keyed by
their short name in the symbol table, backed by the mangled
`module_name.decl_name` entry. Module-level variables and constants are also
stored as mangled globals (`register_module_declarations`), and imported
constants become `Symbol::Global`.

`Compiler::lookup_global` (`mod.rs`) resolves a global by trying
`current_module.name` first and the short name second.

## Current-module shadowing

Inside a module, its own declarations win over same-named imports.

- **Functions** – `compile_call` (`expr_call.rs`) checks
  `<current_module>.<name>` in `function_map` before consulting
  `symbol_table`. The comment states that a module's private helpers must shadow
  same-named imported functions. The same block also checks the module's own
  generic functions via `generic_function_map`.
- **Generics** – the same `compile_call` block handles local generics. In the
  symbol table, an imported generic also takes priority over an imported
  non-generic function with the same name
  (`register_public_symbols_from_module_index`).
- **Classes** – `compile_new` (`expr_access.rs`) builds `local_class_key`
  (`<current_module>.<class>`) and checks it first. The comment says a module's
  own class must shadow same-named imported classes (`new Url(...)` inside
  `tt::net::Url` must not resolve to `UrlBuilder`'s `Url`). Generic class
  resolution prefers the local key too.
- **Static calls** – `compile_static_call` (`expr_access.rs`) prefers the
  current module's function when several modules export the same
  `Class.method`.

None of this applies to `<main>`: `local_class_key` is `None` and
`prefer_local` is false when `current_module` is `<main>`.

## `STATIC_CALL` dispatch

There are two layers.

**Compile time.** `compile_call` routes a `Class.method` member call to
`compile_static_call` when the object is a builtin object, or names a class in
`class_map` (exact or `.<name>` suffix match). A bare `Module_function`
identifier (e.g. `Math_sqrt`) is also emitted as `STATIC_CALL` before the
`native_map` check. `compile_static_call` (`expr_access.rs`) first searches
`self.functions` for a non-method function named `*.Class.method` with matching
arity, preferring the current module, and emits a normal `CALL` if found.
Otherwise it interns the class and method strings and emits `STATIC_CALL`.

**Runtime.** `OpCode::STATIC_CALL` (`vm/step_flow.rs`) reads the two string
indices and the argument count and calls `exec_static_call`
(`vm/object.rs`). The dispatch order is:

1. **Inline method natives** – `exec_static_part_a`, then
   `exec_static_part_b`. These handle many built-in class/method pairs directly.
2. **Native function** – `Class_method` in `native_names`, then
   `lookup_builtin_native` if it was not registered yet. Natives are checked
   before class methods to avoid infinite recursion when a class method
   delegates to its native.
3. **Module-level function** – exact `tt.lang.Class.method` (non-method,
   arity-matched, then ignoring arity), then suffix `.Class.method`
   (non-method, arity-matched, then ignoring arity).
4. **Class method** – class exact match then `.<Class>` suffix match; method by
   name, arity-matched then first overload. Since there is no receiver, a
   `null` `this` placeholder is pushed before the arguments.
5. Otherwise it fails with `Unknown static call: Class.method`.

## Known ambiguity rule: keep top-level names unique

In `<main>` there is no module context, so the "prefer current module" logic
cannot run and resolution falls back to order-dependent matching:

- `lookup_global` only tries the mangled `current_module.name` when
  `current_module` is not `<main>`; in `<main>` it looks up the short name.
- In `compile_call`'s mangled-name fallback, `in_module` is always false for
  `<main>`, so the choice is arity match first, otherwise the first `HashMap`
  candidate. Iteration order is not a stable contract.
- In `compile_static_call`, `prefer_local` is false for `<main>`, so "the first
  match in load order wins".

Consequently, if two modules export the same top-level name, code in `<main>`
can bind to either one depending on load and map iteration order. Keep
top-level names unique across modules. The same suffix-matching caution applies
to classes resolved by `compile_new`.

## Common errors

| Error string | Emitted by | Usual cause |
|---|---|---|
| `Cannot resolve function '<name>' at line <n>` | `compile_call` (`expr_call.rs`) | A bare call that matched no local/global closure, function, enum variant, symbol-table entry, or mangled candidate. Often a missing import, a typo, or a private helper imported from another module. |
| `Unknown static call: <Class>.<method>` | `compile_call` (`expr_call.rs`) and `exec_static_call` (`vm/object.rs`) | `Class.method` was neither a native nor a module-level function nor a class method. At compile time it is raised when the object names a known module but the method does not exist. |
| `<name> is a variable, not a type` | `Analyzer::analyze_expr`, `ast::Expr::New` (`analyzer/exprs.rs`) | A variable was used as a type in a `new` expression (or similar type position) and it is not one of the known native wrapper types. Often a name collision between a variable and a class, or a missing import. |
| `Unknown class '<name>' in new expression` | `compile_new` (`expr_access.rs`) | `new` named a class that is not registered in `class_map` or reachable by suffix/import. Usually a missing import. |
| `Cannot resolve module '<path>' – searched in <dirs>` | `ModuleResolver::resolve` (`resolver.rs`) | No `.tr` file matched the import path in the searched directories. Check the path relative to the project root or `lib/`. |
| `Duplicate class '<name>'` | `register_class` (`symbols.rs`) | Two non-generic classes with the same name were registered in the same scope. |
