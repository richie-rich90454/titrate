---
description: Normative specification of the Titrate language - lexing, parsing, name resolution, types, evaluation, ownership, numerics, concurrency, FFI, and the behavior the implementation leaves open.
---

# Language Specification

This document is the normative specification of the Titrate programming
language. It states what a conforming implementation **must** do, what it
**should** do, and what it **may** choose. The formal grammar lives in
[Grammar](./grammar); this document references it for the syntactic grammar
and defines everything else itself.

Where the implementation and this document disagree, the disagreement is
recorded in §25 (Known divergences) rather than being declared correct. A
backend is not the definition of the language.

## 1. Scope and conformance

### 1.1 Scope

This specification covers the Titrate source language: its lexical and
syntactic structure, static semantics (names, types, ownership), dynamic
semantics (evaluation, numerics, concurrency), and the interfaces to the
host (FFI, platform services). It does not specify the standard library
(`lib/tt/`), the command-line tools, the bytecode format, or the internal
Rust APIs of the compiler.

### 1.2 Conformance of a program

A program conforms if it is accepted by the front end (lexer, parser,
analyzer) and every construct it uses is within the supported set of the
backend it targets. A program that is rejected by the analyzer is not a
conforming Titrate program, regardless of whether some backend would run it.

### 1.3 Conformance of an implementation

An implementation conforms if:

- it accepts every program this specification says is valid, with the same
  static meaning;
- for defined programs, it produces the results this specification
  requires, up to the freedom granted in §§22–24;
- it treats every construct this specification lists as undefined in §23 as
  either rejected, diagnosed, or free to do anything.

### 1.4 Normative terminology

The key words **MUST**, **MUST NOT**, **SHOULD**, **SHOULD NOT**, and **MAY**
are to be interpreted as in RFC 2119. Text in a blockquote labelled
*Implementation note* or *Non-normative* describes the current implementation
and is not binding on other implementations.

## 2. Lexical grammar

The complete lexical grammar is in [Grammar § Lexical
grammar](./grammar#lexical-grammar). This section fixes the semantics.

### 2.1 Source encoding

Source files MUST be UTF-8. A byte-order mark at the start of a file is not
part of the first token. The lexer operates on Unicode scalar values; the
`\u` escapes and character literals denote Unicode scalar values, and strings
are sequences of Unicode scalar values encoded as UTF-8.

### 2.2 Whitespace and comments

Space, tab, carriage return, line feed, and form feed separate tokens and are
otherwise discarded. Indentation is never significant. Comments are
discarded and do not produce tokens:

- `//` starts a line comment that ends at the next line terminator or EOF.
- `/* ... */` is a block comment. Block comments do not nest: the first `*/`
  closes the comment.

### 2.3 Identifiers and keywords

```
identifier ::= (letter | '_') (letter | digit | '_')*
```

The reserved words are the keywords listed in the grammar. A keyword cannot
be used as an ordinary identifier. A small, fixed set of keywords is also
accepted where the grammar expects a *name* (see `name` in the grammar); this
lets declarations such as `fn where(...)` and members named after primitive
types parse. Whether a given keyword is accepted in name position is
determined by the `name` production of [Grammar](./grammar).

### 2.4 Integer literals

An integer literal is a decimal, hexadecimal (`0x`), octal (`0o`), or binary
(`0b`) digit sequence with optional `_` separators. An `L`/`l` suffix marks
the literal as `long`.

The analyzer gives every integer literal the static type `int`, with or
without the `L` suffix (the suffix records `long` intent but is not preserved
in the typed AST). The literal's *value* is always exact: if a literal does
not fit in `int`, it is not silently truncated (see §25.3).

### 2.5 Floating-point literals

A floating-point literal has a fraction, an exponent, or both, and an
optional `h` (half) or `q` (quad) suffix. The default type is `double`; `h`
selects `half` and `q` selects `quad`. The value is the nearest representable
value of the target format (IEEE 754 round-to-nearest, ties-to-even).

### 2.6 String literals and escapes

A regular string is enclosed in double quotes. The recognized escapes are:

| Escape | Meaning |
|---|---|
| `\n` `\t` `\r` `\0` `\b` `\f` | The corresponding control character |
| `\\` `\"` `\'` | Literal backslash, double quote, single quote |
| `\xHH` | The byte with hex value `HH` |
| `\uXXXX` / `\u{...}` | A Unicode scalar value |

`${ expression }` inside a regular string interpolates: the containing string
is rewritten to a concatenation of its pieces and `toString` of the
expression. An interpolation is evaluated exactly once, in left-to-right
order with the surrounding text. Raw strings never interpolate.

An unknown escape, an unterminated string, or an escape that is not a valid
Unicode scalar value is a lexical error.

### 2.7 Raw strings

A raw string is `r`, zero or more `#`, `"`, the content, `"`, and the same
number of `#`. Raw strings process no escapes and may span lines. The content
is exactly the characters between the quotes.

### 2.8 Character and byte literals

A character literal `'c'` denotes one Unicode scalar value. A byte literal
`b'c'` denotes one byte (0–255); its type is `byte`. Both accept the escapes
of §2.6 where the target can represent them.

### 2.9 Boolean and null literals

`true` and `false` are the boolean literals. `null` is the null reference
literal (§18.4).

### 2.10 Tokenization rule

The lexer MUST use longest match: when several tokens share a prefix, the
longest token wins (`=` vs `==` vs `=>`, `..` vs `..=`, `>>` vs `>>>` vs
`>>>=`, `&` vs `&mut`). A character that cannot start any token is a lexical
error.

## 3. Syntactic grammar

The complete EBNF grammar is [Grammar](./grammar). The parser is recursive
descent and accepts exactly the language described there; the grammar is the
normative syntax. The following points are normative clarifications:

### 3.1 Parentheses in conditions

The grammar permits `if`, `while`, and `for` conditions with or without
parentheses. Parenthesized conditions are a grouping expression, so
`if (x)` and `if x` mean the same thing. The C-style `for (init; cond; step)`
loop always requires its parentheses.

### 3.2 Statement terminators

`let`, `var`, `const`, expression statements, `return`, `break`, `continue`,
`throw`, and `import` end with `;`. Block statements (`if`, `while`, `for`,
`switch`, `with`, `try`, `unsafe`, `region`) do not. The `;` after
`do { } while (c)` is optional.

### 3.3 Trailing commas and separators

Enum variant lists permit a trailing comma. Other comma-separated lists
(arguments, parameters, type arguments) permit it only where the
[grammar](./grammar) shows a `','?`; otherwise a trailing comma is a syntax
error.

### 3.4 Blocks are expressions

`unsafe { ... }` and `region name { ... }` are both statements and primary
expressions. The type of such a block is the type of its final expression
statement, or `void` if it has none.

### 3.5 Ambiguity between generics and comparison

`<` after a primary expression begins a generic-argument list only if the
matching `>` is followed by `(`, `.`, or `::`. Otherwise it is the comparison
operator. This is a purely syntactic rule; a program that wants
`f<T>(x)` written as a comparison must parenthesize.

### 3.6 Ambiguity between `?` propagation and ternary

A postfix `?` is error propagation unless a `:` at the same bracket depth
follows it, in which case it is the ternary operator's `?`.

## 4. Operator precedence and associativity

Precedence from loosest to tightest:

| Level | Operators | Associativity |
|---|---|---|
| 1 | `\|>` | left |
| 2 | `=` `+=` `-=` `*=` `/=` `%=` `&=` `\|=` `^=` `<<=` `>>=` `>>>=` | right |
| 3 | `?:` | right |
| 4 | `in` | right |
| 5 | `..` `..=` | none (non-associative) |
| 6 | `\|\|` | left |
| 7 | `&&` | left |
| 8 | `==` `!=` | left |
| 9 | `<` `>` `<=` `>=` | left |
| 10 | `\|` `^` `&` `<<` `>>` `>>>` | left (single level) |
| 11 | `+` `-` | left |
| 12 | `*` `/` `%` | left |
| 13 | prefix `await` `++` `--` `!` `-` `~` `*` `&` `&mut` | prefix |
| 14 | postfix: call, `.`, `::`, generics, index/slice, `?`, `as`, `is`, `++`, `--` | left |
| 15 | primary | — |

Assignment is right-associative and is an expression whose value is the
assigned value. `a = b = c` assigns `c` to `b`, then the result to `a`.
The range operator is non-associative: `a..b..c` is a syntax error.
All bitwise operators share one level, so `a & b | c` groups as
`(a & b) | c` by left associativity, not by C's separate `&`/`^`/`|` levels.

## 5. Names, scopes, and shadowing

### 5.1 Lexical scoping

Every block `{ ... }` introduces a scope. Names are visible from their point
of declaration to the end of the enclosing block, including in nested
blocks. A name declared in a block is not visible after that block ends.
Function parameters are in scope for the whole function body. `for` loop
variables are scoped to the loop body. `catch` variables are scoped to the
`catch` block. `with` resources are scoped to the `with` body.

### 5.2 Shadowing

An inner declaration may reuse an outer name; the inner declaration hides
the outer one until the inner scope ends. Shadowing is always by declaration
order: a reference resolves to the nearest enclosing declaration that is in
scope at that point.

### 5.3 Declaration kinds and mutability

| Form | Mutable | Type |
|---|---|---|
| `let x = e;` | yes | inferred |
| `let x: T = e;` | yes | `T` |
| `var x: T = e;` | yes | `T` |
| `const x = e;` / `const let x = e;` | no | inferred |
| `const x: T = e;` / `const var x: T = e;` | no | `T` |
| `T x = e;` (C-style sugar) | yes | `T` |

`let` and `var` create mutable bindings. `const` creates an immutable
binding regardless of the inner keyword. Assigning to an immutable binding
is a static error.

### 5.4 Class members and `this`/`super`

Inside a method, fields and methods of the enclosing class are reachable
through `this` (preferred) or an implicit receiver, and through `self` when
the method declares a `self` parameter. `super` names the parent class for
constructor and method calls. A field name resolves to the instance field
before any same-named local only if written as `this.field`; a bare name
resolves first to locals and parameters (§10.2).

### 5.5 Qualified names

`Module.name` and `Module::name` are equivalent (`::` is accepted as an
alternative to `.`). A qualifier is resolved as a module name when it names
an imported module, and as a value (class instance, class, or namespace
object) otherwise.

## 6. Visibility and access control

### 6.1 Default is private

A declaration without `public` is private. Private top-level declarations
are visible only within their own module. `public` makes a top-level
declaration importable and callable from other modules.

### 6.2 Class members

Class members may be `public` or `private`. Every member declared without a
modifier is private, including fields written in the C-style sugar form
`T name;`. There is no `protected`: Titrate has only `public` and `private`.
Private members are accessible only from methods of the declaring class.

### 6.3 Visibility is a static property

Access violations are static errors. Visibility has no runtime representation
and cannot be bypassed by `unsafe`.

## 7. Modules and import resolution

### 7.1 Module identity

Every `.tr` file is a module. Its module path is derived from its location
relative to the project root, using `::` as the separator (for example
`tt::util::ArrayList`). The stdlib root is `lib/tt/`. The module containing
`public fn main()` is the entry module.

### 7.2 Import forms

```
import a::b::C;   // import one name
import a.b.C;     // dot form, equivalent
import a::b::*;   // glob: every public name of a::b
```

Imports and declarations may be interleaved in any order at top level.
Importing a private name is a static error.

### 7.3 Resolution and cycles

Imports are resolved transitively before code generation. A direct or
transitive import cycle is a static error and MUST be reported with the
cycle path. The compiler MUST NOT enter an infinite loop on a cyclic import
graph.

### 7.4 Name resolution across imports

Two imported modules may export the same short name. An unqualified call is
resolved by the following order (this is the cross-module rule):

1. **Current module first.** A function declared in the current module with
   that name shadows imported functions. Among same-named functions the
   overload whose arity matches the call is preferred.
2. **Exact parameter match.** Among imported candidates, a candidate whose
   declared parameter types match the argument types is chosen. Unknown
   argument types (for example a variable whose type is not tracked) impose
   no constraint. If exactly one candidate matches exactly, it wins.
3. **Unique arity match.** Otherwise, if exactly one candidate accepts the
   number of arguments passed, it wins.
4. **Ambiguity.** Otherwise the call is ambiguous and MUST be a static error
   naming every candidate module. The implementation MUST NOT silently pick
   the last import.

A fully qualified call `Module.fn(...)` always resolves to exactly that
module's function and is never subject to these rules.

> **Implementation note.** Candidates are keyed per module so import order
> cannot change the result. Exact matching compares the declared parameter
> type names against the inferred argument types; `any`/`unknown` arguments
> match anything.

## 8. Type system

### 8.1 Type identity

Two types are identical when:

- both are the same primitive type name; or
- both are named types with the same fully qualified type name and pairwise
  identical type arguments; or
- both are tuples with the same length and pairwise identical element types;
  or
- both are function types with pairwise identical parameter types and
  identical return type; or
- both are reference types of the same kind (`&` or `&mut`) over identical
  inner types.

Named types are **nominal**: `class A {}` and `class B {}` are distinct even
if structurally identical. Tuples and function types are **structural**.
Primitive types are distinct from each other and from all named types.

### 8.2 Type forms

- Primitive: `void bool byte short int long vast uvast float double half
  quad char string size u8 u16 u32 u64`.
- Reference: `&T`, `&mut T`.
- Tuple: `()`, `(T)`, `(T, U, ...)`. `()` is the unit/`void` type; `(T)` is
  grouping, not a one-element tuple.
- Function: `fn(P, ...): R`; an omitted `R` is `void`.
- Named: `Name` or `Name<A, B, ...>` where `Name` is a class, interface,
  enum, or one of the built-in generic names `Owned`, `Result`, `Optional`,
  `Variant`, `Range`, or a stdlib type such as `ArrayList`.

### 8.3 Assignability

`source` is assignable to `target` if any of the following holds (the rules
are applied in this order):

1. `source` and `target` are identical.
2. `source` is `any` or `unknown` (the result of an untyped builtin).
3. `source` is `&mut U` and `target` is `&V`, with `U` assignable to `V`
   (a mutable reference is usable as an immutable one).
4. Both are references of the same kind over assignable inner types.
5. `source` is `int` and `target` is any integer type (an integer literal
   can initialize any integer type).
6. `source` is `double` and `target` is any floating type.
7. `source` is an integer type and `target` is a floating type (widening).
8. `source` is `void` (the type of `null`) and `target` is `Owned<T>`.
9. Both are `Owned<...>` with identical type arguments.
10. `target` is `Owned<T>` and `source` is assignable to `T` (a `new T(...)`
    value can initialize an `Owned<T>`).
11. `source` is `Result<any, any>` and `target` is any `Result<T, E>`.

If none applies, the value is not assignable. Subtyping (§8.4) is checked in
addition to assignability at use sites that require it (arguments, returns,
field initializers).

### 8.4 Subtyping

A class or interface `S` is a subtype of `T` if `T` is reachable from `S`
through `extends` or `implements` edges (transitively). For example, if
`class Dog extends Animal implements Pet`, then `Dog` is a subtype of both
`Animal` and `Pet`. A value of a subtype may be used wherever the supertype is
expected. `&mut T` is a subtype of `&T`.

### 8.5 Implicit conversions

The only implicit conversions are those implied by assignability:

- integer → wider integer (a literal typed `int` to any integer type);
- integer → floating point;
- `double` literal → any floating type;
- `&mut T` → `&T`;
- `T` → `Owned<T>` in an initialization;
- subtype → supertype.

No other implicit conversion exists. In particular there is no implicit
string conversion (use `toString`), and no implicit conversion from `void`
except for `null` into `Owned`.

### 8.6 Explicit conversions (`as`)

`e as T` has static type `T`. Numeric conversions truncate or round to the
target representation; integer-to-integer conversions truncate to the
target width (two's complement); float-to-integer truncates toward zero
(out-of-range results are implementation-defined, §22); integer-to-float
rounds to the nearest representable value. `as` between a class and an
interface checks the runtime type: the result is the value re-typed if it is
an instance of `T`, and otherwise a runtime type error. `as char` from an
integer requires a valid Unicode scalar value.

### 8.7 `is` type tests

`e is T` has type `bool` and is `true` iff the runtime value of `e` is an
instance of `T` (for classes: the value's class is `T` or a subtype; for
interfaces: the value's class implements `T`, directly or through a superclass
or an `Interface extends` chain; for primitives: the value's runtime
representation matches `T`). A null value is never an instance of any type.
For interfaces this is the same subtype relation as §8.4: `e is T` is `true`
when `T` is reachable from the runtime class of `e` by following `extends` and
`implements` edges.

### 8.8 Type inference

The type of `let x = e;` is the type of `e`. Inference is local and
bidirectional only in these cases: a literal's default type may narrow to an
expected integer/float type; a `new C<...>(...)` is typed by its explicit type
arguments; a generic call's type arguments are inferred from argument types
when omitted. A ternary has the type of its two branches when they agree,
otherwise `auto`. Unresolved inferred types are `unknown`, which is
assignable everywhere.

### 8.9 Generic instantiation

Generic classes and functions are monomorphized: for each distinct set of
type arguments the compiler generates a specialized copy with the parameters
substituted. Type arguments are supplied explicitly (`Box<int>`,
`id<int>(x)`) or inferred from the arguments of a call. Inference fills the
parameters it can determine and leaves the rest unbound; an unbound parameter
remains a symbolic type parameter inside the instantiated body. There is no
runtime type dispatch for generics (except through the explicit `Variant`
dynamic type).

## 9. Functions, methods, and operators

### 9.1 Declarations

A function declaration is `[access] [async] fn name[<T,...>](params): Ret
[where ...] block`. `Ret` may be omitted only in the parser's permissive
grammar; a well-formed program declares it. Parameters are `name: Type`, or
`self` (defaulting to `Self`). Methods are declared inside a class; the
constructor is `fn init(...)` or `fn ClassName(...)`, and exactly one
constructor per class is supported.

### 9.2 Call resolution

For a call `f(args)`:

1. If `f` is a local, upvalue, or global binding that holds a callable, call
   it.
2. Otherwise resolve `f` as a function name: current-module functions first,
   then imported candidates by §7.4, then generic functions, then built-in
   natives (`println`, `Ok`, `Err`, ...).
3. If `f` is `recv.member`, dispatch on the runtime class of `recv` (walking
   the `extends` chain and then interfaces), choosing the overload whose
   arity and parameter types match; for `super.member`, dispatch starts at
   the parent.
4. If `f` is `Module.name`, resolve only within `Module`.

An overload set may contain several functions with the same name and
different arity or parameter types. Resolution prefers an exact match, then a
unique arity match, and otherwise reports ambiguity. Interface default
methods are inherited by implementing classes that do not redeclare the
name; a class method overrides them.

### 9.2.1 `this(...)` constructor delegation

Inside a constructor, `this(args)` invokes another constructor of the same
class with matching arity.

### 9.3 Operator resolution

For `a op b` with a non-primitive `a`, if `a`'s class declares
`operator<op>` (for example `operator+`), that method is invoked with `b` as
its argument, and its return type is the expression's type. Otherwise the
built-in operator is applied. `&&` and `||` are never overloadable and always
short-circuit. Overloadable operators are `+ - * / % == != < > <= >= & | ^ <<
>> >>>`.

### 9.4 Closures

A closure literal `fn(params): Ret => expr` or `fn(params): Ret { ... }`
creates a callable value. Its type is the function type
`fn(P...): Ret`. Untyped parameters default to `auto` and take their types
from the expected function type. Closures capture their environment (see
§9.5).

### 9.5 Closure capture

A closure captures the variables of enclosing scopes that it references.
Capture is by reference: the closure shares the variable's storage (a
captured cell), so a mutation made inside the closure is visible outside and
vice versa. Captured variables live as long as any closure that captured
them. A closure may capture a variable that is itself captured by another
closure, and nested closures capture transitively. Capturing a variable does
not copy it; assigning to the variable after the closure is created changes
what the closure observes. The closure's *type* does not include its
captures: two closures with the same parameters and return type have the same
function type.

> **Implementation note.** The VM represents captured variables as heap cells
> shared through `Rc`. Closure equality compares the code index and the
> identity of those cells (§19.7).

## 10. Evaluation order

### 10.1 General rule

Expressions are evaluated left to right, and an operator's operands are
evaluated before the operator is applied. For a binary operation `a op b`,
`a` is evaluated before `b`. Call arguments are evaluated left to right
before the call. Tuple elements are evaluated left to right.

### 10.2 Short-circuit operators

`a && b` evaluates `a`; if `a` is `false`, `b` is not evaluated and the result
is `false`. `a || b` evaluates `a`; if `a` is `true`, `b` is not evaluated and
the result is `true`. Otherwise `b` is evaluated and the result is its boolean
value.

### 10.3 Assignment

For `lhs = rhs`, `rhs` is evaluated first, then the target is stored into.
For a member or index target, the receiver (and index) are evaluated after the
right-hand side.

Compound assignments are literal sugar: `lhs op= rhs` is exactly
`lhs = lhs op rhs`. Consequently, if `lhs` is a member or index expression,
its receiver and index are evaluated twice (once for the read in the
right-hand side and once for the store), and any side effects occur twice.
`++x`/`x++`/`--x`/`x--` are likewise `x = x + 1` / `x = x - 1`.

### 10.4 Ternary

`c ? a : b` evaluates `c` first, then exactly one of `a` or `b`.

### 10.5 Increment and decrement

`++x`, `x++`, `--x`, `x--` are all equivalent to `x = x + 1` / `x = x - 1`.
Unlike C, none of them yields the old value; the expression's value is the new
value.

## 11. Control flow

### 11.1 `if`/`else`

The condition is evaluated and must be `bool`. Exactly one branch runs.

### 11.2 Loops

`while c { }` evaluates `c` before each iteration. `do { } while (c)` runs the
body once then checks `c`. `for (x in it)` evaluates `it` once, obtains an
iterator, and binds each element to `x`. `while let x = e { }` evaluates `e`
each iteration and binds the `Ok` payload of a `Result`; the loop stops when
`e` is `Err`.

`break` exits the innermost loop; `continue` skips to the next iteration.
`break`/`continue` outside a loop are static errors.

### 11.3 `switch`

`switch e { case p => body ... }` evaluates `e` once, then tests patterns in
order. The first matching arm runs; `default` runs when none match.
Exhaustiveness over enum variants is checked: a non-exhaustive `switch` is a
warning by default (an error under `ExhaustiveMode::Error`). A `case` body
may be one statement or a block.

### 11.4 `with`

`with (r) { body }` evaluates `r` once, binds it (to `__with_resource`, or to
a named variable with `with (let f: T = r)`), runs the body, then on normal
completion invokes `r.close()` and discards its result.

### 11.5 `try`/`catch`/`finally` and `throw`

`throw e` transfers control to the nearest enclosing `catch` in the current
call frame or a caller frame. `try { } catch (x) { }` runs the catch block
with `x` bound to the thrown value when the try block throws. `finally`
always runs on both normal and exceptional exit. A thrown value that is never
caught terminates the program (or the task, §20) with an error.

### 11.6 `return`

`return e` evaluates `e`, runs pending `finally` blocks and `with` close
calls, and returns `e` from the enclosing function. A bare `return` returns
`void`.

## 12. Ownership

### 12.1 `Owned<T>`

`Owned<T>` is a single-owner smart pointer. It is created by `Owned(expr)` or
`Owned<T>(expr)` and holds a value with unique ownership. A class instance
created by `new` may be assigned directly to an `Owned<T>` binding (§8.3 rule
10).

### 12.2 Move semantics

Assigning or passing an `Owned<T>` moves ownership: the destination becomes
the owner and the source becomes invalid. Using a moved value is a static
error outside `unsafe`. Returning an `Owned<T>` from a function moves it to
the caller; passing it to a parameter that takes ownership moves it into the
callee.

### 12.3 Drop

When the owner of an `Owned<T>` goes out of scope, the value is dropped. Drop
happens on all normal exits and on unwinding paths (`return`, `break`,
`continue`, and thrown errors caught by an enclosing `try`).

## 13. Borrowing

### 13.1 Borrow forms

`&e` is an immutable borrow and `&mut e` is a mutable borrow; the operand must
be an lvalue. A borrow has type `&T` or `&mut T`.

### 13.2 Borrow rules

- Any number of immutable borrows may coexist.
- At most one mutable borrow may exist, and no immutable borrow may coexist
  with it.
- A value may not be moved or assigned while borrowed.
- A borrow may not outlive the value it borrows (borrow-escape is a static
  error: a function may not return a borrow of a local).

These are static checks. Violating them is a compile error, not runtime
behavior.

### 13.3 Reborrowing and scope

A borrow is live from its creation to the last use within its scope. Once the
borrow goes out of scope, the owner can be borrowed again.

## 14. Region lifetimes

`region name { ... }` creates a scoped allocation arena. Values allocated in
the region (for example with `name.alloc(v)`) are valid only while the region
is alive. At the end of the region block all its allocations are freed in
bulk. A value that escapes its region (is stored outside, or returned) is a
static error. Regions may nest; an inner region's values may not outlive the
inner region.

## 15. Destruction and resource cleanup

Cleanup occurs at scope exit in reverse order of declaration (last declared,
first destroyed), for each of:

- `Owned<T>` values: dropped;
- `with` resources: `close()` called on normal completion;
- `region` arenas: all allocations freed;
- file/socket handles: released when their `Rc` count reaches zero.

On `return`, `break`, `continue`, and caught `throw`, the `Owned` values of
the scopes being exited are dropped. `finally` blocks run after the try
block's cleanup and before the enclosing scope's cleanup (§11.5); the edge
cases that are not guaranteed are listed in §25.12. Whether a `with`
resource's `close()` runs on an early exit from its body is
implementation-defined; it is guaranteed only on normal completion.

## 16. Error propagation

`e?` evaluates `e`. If it is `Ok(v)` the expression is `v`. If it is `Err(err)`
the enclosing function returns `Err(err)` immediately. The enclosing
function's return type must be a `Result`. `?` on a non-`Result` value is a
static error.

`await` on a `Result<T, E>` behaves like `?` (unwraps `Ok`, returns `Err`
from the enclosing function). See §20.3.

## 17. Pattern matching

Patterns appear in `switch` arms and `while let`. The forms are:

- `_` wildcard: matches anything;
- literal patterns (integer, float, string, char, boolean, `null`): match by
  equality;
- constructor patterns `Name` or `Name(bindings...)`: match an enum variant,
  `Ok`/`Err`, or class constructor, binding payload fields to names or `_`.

Bindings are immutable within the arm. Matching is by variant identity and
structural equality of the payload for literal components. Nested patterns
are matched recursively. A pattern whose constructor name does not exist for
the matched type is a static error, as is a binding count that does not match
the variant's field count.

## 18. Object and value representation

### 18.1 Value categories

Value types (data copied on assignment): all primitive numeric types, `bool`,
`char`, and tuples of value types. Reference types (data shared on
assignment): class instances and `string`. `Owned<T>` is a move type.

### 18.2 Class instances

A class instance stores its class name, a field map from field name to value,
and a vtable from method name to the method's function index. `extends`
inheritance gives an instance the fields and methods of its ancestors.
Identity equality is by the shared field map (§19.7).

### 18.3 `string`

`string` is immutable, heap-allocated UTF-8. Assignment shares the data by
reference count. `String.length` returns the number of Unicode scalar
values (O(n)).

### 18.4 `null`

`null` is a distinguished value. Its static type from the analyzer is
`void`, which is assignable to `Owned<T>` (§8.3). At runtime, `null == null`
is `true`, `null == x` is `false` for any non-null `x`, and a null used where
a method receiver or field is required raises a runtime error.

### 18.5 Enums and `Result`

An enum value stores its enum name, variant name, and payload fields in
declaration order. `Result<T, E>` is `Ok(value)` or `Err(error)`. Enum
equality is structural (same enum, same variant, equal payload).

### 18.6 Tuples

A tuple is an ordered, fixed-size sequence of values. Element access is by
zero-based index with `t.0`, `t.1`, ...; destructuring is `let (a, b) = t;`.

## 19. Numeric behavior

### 19.1 Integer representations

`byte` is 8-bit, `short` 16-bit, `int` 32-bit, `long` 64-bit, all two's
complement signed. `u8`/`u16`/`u32`/`u64` are the corresponding unsigned
widths. `size` is an unsigned integer the width of a pointer (§24). `char` is
a 32-bit Unicode scalar value.

### 19.2 Wraparound

Integer arithmetic wraps modulo 2^N, where N is the bit width of the
operation's result type. Overflow never traps and never has undefined
behavior. For example `2147483647 + 1` is `-2147483648` as an `int`, and
`byte` arithmetic wraps at 8 bits.

### 19.3 Promotion

The result type of an arithmetic or bitwise operation is the wider of the
operand types on the ladder `byte` < `short` < `int` < `long` (and the
corresponding unsigned widths): `int + long` is `long`, `byte + byte` is
`byte`. When either operand is a floating type, the operation is performed
in floating point (the VM computes in `double`). The operation is performed
at the result type's width and wraps there. The exact result type for
unusual mixed widths (for example `byte` with `short`) is
implementation-defined; programs SHOULD cast to `int` first.

### 19.4 Division and remainder

Integer division truncates toward zero. `a % b` has the sign of `a`. Division
or remainder by zero for an integer type is a runtime error that aborts the
program or task; it is not represented as a `Result` value and it is not
undefined behavior. Floating-point division by zero follows IEEE 754 (`x/0.0` is
`±inf` for `x != 0`, `0.0/0.0` is `NaN`).

`INT_MIN / -1` wraps to `INT_MIN` (and `LONG_MIN / -1` to `LONG_MIN`).

### 19.5 Shifts

`a << b`, `a >> b`, `a >>> b`: `>>` is arithmetic (sign-extending) right
shift, `>>>` is logical (zero-filling) right shift. The shift count is taken
modulo the bit width of the left operand's type: 32 for `int`, 64 for `long`.
A shift count equal to or greater than the width therefore wraps (for
example `1 << 32` is `1` as an `int`). A negative shift count is not defined
by this specification; the VM rejects it at runtime (§25).

### 19.6 Floating point

Floating arithmetic follows IEEE 754 binary32 (`float`), binary64
(`double`), binary16 (`half`), and binary128 (`quad`). Rounding is
round-to-nearest, ties-to-even. `NaN` compares unequal to everything,
including itself; `-0.0 == 0.0` is `true`. `Float`/`Double` conversions to
integers truncate toward zero.

### 19.7 Equality

`a == b` is defined as follows: numeric values compare by numeric value after
promotion; `bool` by value; `char` by scalar value; `string` by content;
`null` equals only `null`; class instances compare by identity; enum values
structurally; tuples and arrays element-wise; closures by code index and
captured-cell identity; functions by index. Comparing values of unrelated
types yields `false` (except where the implementation raises a type error,
§25). NaN is never equal to anything.

## 20. Concurrency

### 20.1 Execution units

- **Isolated task** (`Task_spawn`): runs a callable in a fresh VM on its own
  OS thread. Nothing from the spawning VM (heap, globals, stack, open
  handles) is shared. Only values convertible to the task-boundary form
  (primitives, strings, and arrays/tuples/Results built from them) may be
  passed in or returned. Class instances, closures, and handles are rejected
  at the boundary. `Task_join` waits for the task and returns its result or
  re-raises its error.
- **Thread** (`Thread_spawn`): runs a callable on a thread. Because general
  VM values are reference-counted and not thread-safe, the bytecode VM runs
  the closure synchronously on the calling thread and returns a handle (see
  §25). `Thread_join` waits.
- **Channel** (`Channel_new`/`send`/`receive`/`close`): an unbounded
  multi-producer/single-consumer queue identified by an integer handle. A
  value crossing a channel is converted to the task-boundary form. `send`
  returns `false` when the channel is closed; `receive` blocks until a value
  arrives or returns `null` when the channel is closed and drained.

### 20.2 Shared synchronous state

Primitives intended for shared state between threads (`Mutex`, `RwLock`,
`Semaphore`, `Atomic*`, `ConditionVariable`) synchronize access but still
move only the values the boundary permits. They are the supported way to
share state between isolated tasks.

### 20.3 `async`/`await`

`async fn` is a marker allowing `await` in the body; an async function still
runs eagerly when called and returns its plain value, not a `Future`.
`await e` is total:

1. if `e` is a `Future<T>`, call its `awaitResult()`; a pending future runs
   its task to completion and yields the value (or rethrows its error);
2. if `e` is a `Result<T, E>`, behave like `?` (§16);
3. otherwise the value is yielded unchanged.

`Future.spawn(f)` stores `f` without running it; the first `await` runs it,
later awaits return the cached result. There is no suspension or stack
switching.

## 21. Foreign function interface (FFI)

The FFI surface is the set of host-provided native functions. A native
function has the host signature `fn(&[Value]) -> Result<Value, String>` and is
reachable from Titrate as `Module_function` (for example `Math_sin`,
`String_length`). The standard library wraps most natives in ordinary `.tr`
functions.

- Native functions are declared in the standard library with the internal
  `@native` annotation; the annotation is not user syntax.
- On the native backend, native calls are marshalled through a C ABI struct
  `{ tag: i32, pad: i32, payload: [16 x i8] }`; the linkage type is
  `TitrateValue titrate_<Name>(const TitrateValue* args, size_t n)`.
- Raw pointers, pointer arithmetic, and dereferencing are available only in
  `unsafe` blocks. A Titrate program may not name a host pointer outside
  `unsafe`.
- The `Ffi` capability gates access to C-interop natives in untrusted mode
  (§22.2).

## 22. Implementation-defined behavior

An implementation MUST document its choice for each of the following, and a
program SHOULD NOT depend on a particular choice:

1. The width of `size` (equal to the target's pointer width).
2. The iteration order of `HashMap`/`HashSet` and of fields when displayed.
3. The exact text of diagnostics and `toString()` of floating-point values.
4. Maximum call depth, heap size, output size, and wall-clock limits, and
   the behavior on exceeding them.
5. Whether the JIT is used, how code is tiered, and how the interpreter,
   bytecode VM, native backend, and WASM backend are selected.
6. The payload and sign of NaN, and the result of float-to-int conversion
   when the value is out of range.
7. Whether an overflowing `int` constant expression is folded at `int` or
   `long` width (§25.1).
8. The result of comparing a `char` with a `string` (§25.7).
9. The scheduling of OS threads and the order in which concurrent tasks
   interleave.
10. The representation of `half` and `quad` values at runtime (§25.4).

### 22.1 Resource limits

A host MAY impose step, allocation, output, call-depth, and wall-clock
budgets. Exceeding a budget terminates the program with an error; it is not
undefined behavior.

### 22.2 Untrusted mode

A host MAY run a program in an untrusted policy that restricts native calls
by capability and confines file paths under a sandbox root. In untrusted
mode the default capabilities are `Pure`, `Io`, `FileSystemRead`, and
`FileSystemWrite`; `Process`, `Network`, `Ffi`, `Signals`, `Registry`,
`SystemControl`, `Threading`, `Database`, `Graphics`, `Audio`, `Environment`,
and `ResourceBudget` are withheld unless granted. Path confinement is
best-effort and is not a hardened security boundary.

## 23. Undefined behavior

The following have no specified meaning. A conforming implementation may do
anything, including crash, corrupt data, or silently produce a value:

1. Reading a moved `Owned<T>` value inside an `unsafe` block.
2. Dereferencing an invalid raw pointer, or reading/writing out of bounds
   through a raw pointer, in `unsafe`.
3. Use-after-free of a value obtained through `unsafe`.
4. Data races: accessing the same mutable state concurrently without
   synchronization, or sending a non-`Send`-safe value across a thread
   boundary through `unsafe` or a raw handle.
5. Violating any invariant that `unsafe` is documented to suspend (borrow
   rules, move checks, null checks, bounds checks).
6. A shift count for which the implementation does not define a result
   (negative counts are rejected by the VM but not guaranteed elsewhere).

`unsafe` disables the static checks; it does not make the operations defined.
The programmer is responsible for upholding the invariants.

Integer overflow, division by zero, and out-of-bounds access on a checked
array are **not** undefined behavior in defined (non-`unsafe`) code:
overflow wraps, division by zero aborts, and checked indexing raises a
runtime error.

## 24. Platform-dependent behavior

The following depend on the target platform and MUST be documented by each
implementation:

1. `size` is 32 bits on a 32-bit target and 64 bits on a 64-bit target.
2. `Os_*`, `Platform_*`, `Sys_*`, `Process_*`, `Signal_*`, `Path_*`,
   `File_*`, `Dir_*`, socket and SSL natives reflect the host OS. Some are
   Unix-only (for example `Os_kill` via `libc::kill`, `Os_strerror`,
   `Os_access`, `Os_getppid`); on other platforms they may be absent or
   emulated.
3. Text output and file I/O use the host's line-ending conventions; string
   content itself is always UTF-8.
4. Path separators differ (`/` vs `\`); path natives accept the host's form.
5. `size`, pointer arithmetic, and FFI struct layout depend on the target
   ABI and endianness.
6. Whether `half`/`quad` map to native binary16/binary128 or to promoted
   `float`/`double` storage.
7. The set of available native functions (the host decides what it binds).
8. Graphics, audio, and window facilities are available only on supported
   platforms.

## 25. Known divergences

This section records places where the backends (tree-walking interpreter,
bytecode VM, LLVM native backend, WASM backend) or the documentation
disagree. No single backend is blessed for these; a program that depends on
any of them is not portable.

Last reconciled 2026-12-22 by code inspection against the current sources
(`trc/src/bytecode/vm`, `trc/src/codegen/{llvm,wasm}`, `trc/src/interpreter`,
`trc/src/parser`). Entries marked *Resolved* no longer reproduce and are kept
for history; the rest still describe current behavior.

### 25.1 Constant folding width

Resolved. The bytecode optimizer now folds `PUSH_I32; PUSH_I32; ADD_I32` (and
`SUB_I32`/`MUL_I32`) in 32-bit `i32` arithmetic with `wrapping_*` and re-emits a
`PUSH_I32`, so a folded constant wraps exactly like the runtime
(`trc/src/bytecode/compiler/optimization.rs`). The `I64` forms fold in `i64`.

### 25.2 `int` width on WASM

Resolved. The WASM backend now distinguishes `DType::I32` (Titrate `int` and the
narrower integer types) from `DType::I64` (`long`, handles, sizes), on both the
AST path (`trc/src/codegen/wasm/lower.rs`) and the TIR path
(`trc/src/codegen/wasm/tir_lower.rs`). `int` arithmetic wraps at 32 bits and
shift counts for `int` mask modulo 32, matching the bytecode VM and the native
backend (§19.2, §19.5). Values are still carried in an `i64` slot
(`trc/src/codegen/wasm/dtypes.rs`), but each `int` operation narrows through
`i32`.

### 25.3 Integer literals wider than `int`

Partly resolved. An unsuffixed integer literal that fits in `i32` is now typed
and emitted as `int` (`PUSH_I32`). A literal whose value does not fit in `i32`
is still emitted as a 64-bit value (`PUSH_I64`) even though its static type is
`int`, so the static type and the runtime representation still disagree for
those values (`trc/src/bytecode/compiler/expr.rs`). A program SHOULD write such
a literal with an `L` suffix or in a `long` context.

### 25.4 `half` and `quad` storage

In the bytecode VM, `half` values are stored as `f32` and `quad` values as
`f64`; they do not have binary16/binary128 precision at runtime despite their
declared types. `vast`/`uvast` are stored as `i128`/`u128`, not truly
arbitrary precision. The WASM backend maps floats to `f64`.

### 25.5 `INT_MIN / -1`

Resolved. §19.4 defines the result: `INT_MIN / -1` wraps to `INT_MIN` and
`INT_MIN % -1` is `0`. The bytecode VM wraps, the LLVM native backend guards
the otherwise undefined `sdiv`/`srem` overflow case with an explicit check and
selects the wrapped result (`trc/src/codegen/llvm/numeric.rs`), and the WASM
backend applies the same guard on both the AST path
(`trc/src/codegen/wasm/lower.rs`) and the TIR path
(`trc/src/codegen/wasm/tir_lower.rs`) instead of trapping.

### 25.6 Division-by-zero mechanism

Resolved for the AST lowering path. The normative outcome is §19.4: integer
division or remainder by zero is a runtime error that aborts the program or
task. The bytecode VM raises it as a catchable error (`"Division by zero"`),
and the LLVM native backend lowers it to the same catchable error instead of a
hardware trap.

The WASM backend no longer lowers integer `/` and `%` to `i32.div_s`/
`i64.div_s` (which trap without a catchable value). It calls checked host
imports (`int_div`, `int_rem`, `long_div`, `long_rem`) that compute with the
VM's wrapping semantics and, on a zero divisor, store the VM's message in the
error cell and raise a `div_flag`. The lowering then takes the same error path
as `throw`: it branches to the enclosing `try` handler when there is one, so
`try { 1 / 0 } catch (e) { ... }` yields the VM's message and control flow, and
otherwise aborts (`unreachable`) like the VM. The TIR lowering path uses the
same imports but has no error cell (`try`/`catch` is desugared to a flag and a
break), so a zero divisor there still aborts.

### 25.7 `char`/`string` comparison

Resolved. The bytecode VM now compares a `char` with a `string` by requiring
the string to hold exactly that one character (equal UTF-8 length and matching
prefix), so `'a' == "abc"` is `false` and `'a' == "a"` is `true`
(`trc/src/bytecode/vm/step_cmp_logic.rs`). Implementations SHOULD still compare
a `char` only with a `char` and a `string` only with a `string`.

### 25.8 `Thread_spawn` execution

Partially resolved. In the bytecode VM, `Thread_spawn` now runs a
non-capturing closure on a real OS thread in an isolated VM (the `Task_spawn`
model, §20.1) and returns its handle immediately; `join`/`detach` operate on
that thread. A capturing closure still runs synchronously on the calling
thread before `Thread_spawn` returns, and its handle refers to an
already-finished no-op thread. Captures are shared cells that alias the
caller's stack: even when the contained values are individually `Send`-safe,
isolating the closure would copy them and silently drop the mutations that
`join` is expected to make visible to the caller. Set `TITRATE_THREAD_DEBUG`
to log the fallback reason. On the native backend the same call may run on a
real OS thread.

### 25.9 `USHR_I64` shift-count defect

Resolved. The bytecode VM's `USHR_I64` fallback arm now shifts a `u64` with
`wrapping_shr`, which masks the count modulo 64 instead of panicking
(`trc/src/bytecode/vm/step_stack_arith.rs`). §19.5 defines the normative masked
result.

### 25.10 Interpreter shift width

Resolved. The tree-walking interpreter now masks the shift count by the
operand's width: `int`-width operands modulo 32, `long` and wider modulo 64,
matching the bytecode VM's `SHL_I32`/`SHL_I64` (§19.5)
(`trc/src/interpreter/operators.rs`).

### 25.11 Ownership enforcement on WASM

The WASM backend lowers `Owned`, `region`, `unsafe`, and references as
pass-through expressions with no observational effect. Ownership is a static
property enforced by the analyzer; the WASM backend therefore does not
enforce at runtime what the analyzer already accepted.

### 25.12 `finally` edge cases

`finally` is honored on every exit that leaves the protected blocks (§11.5,
§11.6). It runs exactly once for:

- normal completion of the `try` block;
- a caught error (after the `catch` block);
- a `return` (the return value is evaluated first);
- a `break` or `continue` that leaves the protected blocks;
- an error thrown by the `catch` block (the error is re-raised after
  `finally`).

It is lowered by the parser into ordinary `try`/`catch`, so every backend
agrees. The following are the remaining limits:

- a `break`/`continue` that targets a loop nested *inside* the protected block
  does not leave it, so it does not run `finally` (this is correct scoping);
- a `finally` body that itself exits abnormally (`return`, `throw`, `break`)
  may cause the body to run more than once, and its exit overrides the pending
  one;
- the `finally` body is duplicated at each exit during lowering, so it must
  not reference variables that are out of scope on some of those paths (for
  example a `catch` variable when the exit is a `break` from the `try`).

`with` resources still close only on normal completion (§11.4, §15).

### 25.13 Grammar versus parser

Historically the parser accepted constructs the prose spec did not describe
(and vice versa). Those items are now folded into [Grammar](./grammar) and
this document. If a construct is accepted by the parser but absent here, it is
a documentation defect, not a language feature; report it rather than relying
on it.
