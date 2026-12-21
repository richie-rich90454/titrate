# Grammar

Formal grammar of Titrate in EBNF. It is derived from the language specification
(`AGENTS.md`) and checked against the recursive-descent parser in
`trc/src/parser/`. Where the two disagree, the parser wins for what actually
compiles; see [Spec vs. implementation](#spec-vs-implementation).

Notation: `::=` defines a production, `|` is alternation, `(...)` groups,
`?` marks an optional item, `*` repeats zero or more times, `+` repeats one or
more times, `'text'` is a literal token, and `(* ... *)` is a comment.

## Lexical grammar

```
program_text ::= (token | whitespace | comment)*

comment      ::= '//' (any_char - newline)*
             | '/*' any_char* '*/'

identifier   ::= (letter | '_') (letter | digit | '_')*

integer_literal ::= decimal_integer | hex_integer | oct_integer | bin_integer
decimal_integer ::= [0-9] [0-9_]* ('L' | 'l')?
hex_integer     ::= '0' ('x' | 'X') [0-9a-fA-F] [0-9a-fA-F_]* ('L' | 'l')?
oct_integer     ::= '0' ('o' | 'O') [0-7] [0-7_]*
bin_integer     ::= '0' ('b' | 'B') [01] [01_]*

(* A float needs a fraction, an exponent, or both. The dot must be followed
   by a digit. Suffixes select half (h) or quad (q) precision. *)
float_literal ::= decimal_digits '.' decimal_digits exponent? ('h' | 'q')?
                | decimal_digits exponent ('h' | 'q')?
exponent      ::= ('e' | 'E') ('+' | '-')? [0-9] [0-9_]*
decimal_digits ::= [0-9] [0-9_]*

string_literal ::= '"' (string_char | escape | interpolation)* '"'
interpolation   ::= '${' expression '}'
escape          ::= '\' ( 'n' | 't' | 'r' | '\' | '"' | "'" | '0' | 'b' | 'f'
                        | 'x' hex_digit+
                        | 'u' hex_digit hex_digit hex_digit hex_digit )

(* Raw strings: no escapes, no interpolation, may span lines. The number of
   '#' after the opening quote must match the closing delimiter. *)
raw_string_literal ::= 'r' '#'* '"' any_char* '"' '#'*

char_literal ::= "'" (any_char - "'" | escape) "'"
byte_literal ::= 'b' "'" (ascii_char | escape) "'"

bool_literal ::= 'true' | 'false'
null_literal ::= 'null'
```

### Keywords

```
access_kw    ::= 'public' | 'private'
decl_kw      ::= 'fn' | 'class' | 'interface' | 'enum' | 'let' | 'var' | 'const'
             | 'import' | 'module'
async_kw     ::= 'async' | 'await'
control_kw   ::= 'if' | 'else' | 'while' | 'for' | 'do' | 'switch' | 'case'
             | 'default' | 'return' | 'break' | 'continue' | 'with' | 'where'
             | 'try' | 'catch' | 'finally' | 'throw'
oop_kw       ::= 'new' | 'this' | 'super' | 'extends' | 'implements'
type_kw      ::= 'as' | 'is' | 'type'
result_kw    ::= 'Result' | 'Ok' | 'Err'
owner_kw     ::= 'Owned' | 'region' | 'unsafe'
primitive_kw ::= 'void' | 'bool' | 'byte' | 'short' | 'int' | 'long' | 'vast'
             | 'uvast' | 'float' | 'double' | 'half' | 'quad' | 'char'
             | 'string' | 'size' | 'u8' | 'u16' | 'u32' | 'u64'
literal_kw   ::= 'true' | 'false' | 'null'
```

`in` is **not** a keyword: the parser matches it as the identifier `"in"`.
`module` is a lexer keyword but has no parser production (see below).

### Operators and punctuation

```
op ::= '+' | '-' | '*' | '/' | '%' | '==' | '!=' | '<' | '>' | '<=' | '>='
    | '&&' | '||' | '!' | '&' | '|' | '^' | '~' | '<<' | '>>' | '>>>'
    | '=' | '+=' | '-=' | '*=' | '/=' | '%=' | '&=' | '|=' | '^='
    | '<<=' | '>>=' | '>>>=' | '++' | '--' | '..' | '..=' | '?' | '::'
    | '->' | '=>' | '|>' | '&mut' | '.' | ',' | ';' | ':' | '(' | ')'
    | '{' | '}' | '[' | ']'
```

## Program structure

```
program      ::= item*
item         ::= import | declaration

import       ::= 'import' name (('::' | '.') name)* (('::' | '.') '*')? ';'

declaration  ::= access? declaration_body
access       ::= 'public' | 'private'          (* default: private *)
declaration_body ::= fn_decl
                 | 'async' fn_decl
                 | class_decl
                 | interface_decl
                 | enum_decl
                 | let_decl
                 | var_decl
                 | const_decl
                 | sugar_decl

name         ::= identifier | primitive_kw | 'Result' | 'Ok' | 'Err' | 'Owned'
             | 'new' | 'this' | 'super' | 'fn' | 'var' | 'where' | 'async'
             | 'await' | 'null'
             (* Keywords usable as names in declarations, members and calls. *)
```

Imports and declarations may be interleaved in any order. The first import
segment must be a `name` token.

## Declarations

```
fn_decl      ::= 'fn' name type_params? '(' param_list? ')' (':' type)?
                 where_clause? block

type_params  ::= '<' type_param (',' type_param)* '>'
type_param   ::= identifier (':' type)?
where_clause ::= 'where' type_param (',' type_param)*

param_list   ::= param (',' param)*
param        ::= name ':' type
             | 'self'                        (* type defaults to Self *)

sugar_params ::= type name (',' type name)*

(* C-family sugar: "Type name(...) { }" or "Type name [= expr];" *)
sugar_decl   ::= primitive_kw identifier '(' sugar_params? ')'
                 where_clause? block
             | primitive_kw identifier ('=' expression)? ';'

let_decl     ::= 'let' name (':' type)? ('=' expression)? ';'
var_decl     ::= 'var' name (':' type)? ('=' expression)? ';'
const_decl   ::= 'const' ('let' name (':' type)? ('=' expression)? ';'
                       | 'var' name (':' type)? ('=' expression)? ';'
                       | primitive_kw identifier '=' expression ';'
                       | name (':' type)? '=' expression ';')
```

In `const let` / `const var` the binding is immutable regardless of the inner
keyword.

### Classes

```
class_decl   ::= 'class' name type_params? ('extends' type)?
                 ('implements' type (',' type)*)?
                 '{' class_member* '}'

class_member ::= access? member_body

member_body  ::= constructor
             | method
             | field

constructor  ::= 'fn' ('init' | CLASS_NAME) type_params? '(' param_list? ')'
                 (':' type)? where_clause? block
             | CLASS_NAME '(' sugar_params? ')' block

method       ::= 'fn' name type_params? '(' param_list? ')' (':' type)?
                 where_clause? block
             | 'fn' 'operator' overload_op type_params? '(' param_list? ')'
                 (':' type)? block
             | type name '(' sugar_params? ')' where_clause? block

overload_op  ::= '+' | '-' | '*' | '/' | '%' | '==' | '!=' | '<' | '>'
             | '<=' | '>=' | '&' | '|' | '^' | '<<' | '>>' | '>>>'

field        ::= ('var' | 'let' | 'const') name (':' type)? ('=' expression)? ';'
             | type name ('=' expression)? ';'
             | name ':' type ('=' expression)? ';'
```

A `fn init(...)` or `fn ClassName(...)` is a constructor; the parser records it
as `new`. Fields default to private when the access modifier is omitted.

### Interfaces

```
interface_decl ::= 'interface' name type_params? ('extends' type (',' type)*)?
                   '{' method_sig* '}'

method_sig   ::= access? 'fn' name type_params? '(' param_list? ')'
                 (':' type)? (';' | block)
```

### Enums

```
enum_decl    ::= 'enum' name type_params? '{'
                 (variant (',' variant)* ','?)? '}'
variant      ::= identifier ('(' variant_field (',' variant_field)* ')')?
variant_field ::= identifier ':' type
              | type
```

Named variant fields (`Variant(name: Type)`) and bare types
(`Variant(Type)`, named `_0`, `_1`, ... internally) are both accepted.

## Statements

```
block        ::= '{' statement* '}'

statement    ::= block
             | if_stmt
             | while_stmt
             | do_while_stmt
             | for_stmt
             | c_for_stmt
             | switch_stmt
             | with_stmt
             | try_stmt
             | throw_stmt
             | return_stmt
             | break_stmt
             | continue_stmt
             | let_stmt
             | var_stmt
             | const_stmt
             | unsafe_stmt
             | region_stmt
             | typed_var_stmt
             | expr_stmt

if_stmt      ::= 'if' condition block ('else' (if_stmt | block))?

(* Parentheses are optional in the parser. *)
condition    ::= '(' expression ')' | expression

while_stmt   ::= 'while' condition block
             | 'while' 'let' identifier '=' condition block

do_while_stmt ::= 'do' block 'while' condition ';'?

for_stmt     ::= 'for' '('? 'var'? identifier 'in' expression ')'? block

(* C-style loop. The parentheses are required. *)
c_for_stmt   ::= 'for' '(' (c_for_init | ';') expression? ';' expression? ')'
                 block
c_for_init   ::= let_decl | var_decl | expression ';'

switch_stmt  ::= 'switch' expression '{' switch_arm* '}'
switch_arm   ::= 'case' pattern '=>' case_body
             | 'default' '=>' case_body
case_body    ::= statement | block

with_stmt    ::= 'with' '(' expression ')' block
             | 'with' '(' 'let' identifier (':' type)? '=' expression ')'
               block

try_stmt     ::= 'try' block 'catch' '(' identifier (':' type)? ')'
                 block ('finally' block)?
             | 'try' block 'finally' block

throw_stmt   ::= 'throw' expression ';'
return_stmt  ::= 'return' expression? ';'
break_stmt   ::= 'break' ';'
continue_stmt ::= 'continue' ';'

let_stmt     ::= 'let' identifier (':' type)? ('=' expression)? ';'
             | 'let' '(' tuple_binding (',' tuple_binding)* ')' (':' type)?
               '=' expression ';'
var_stmt     ::= 'var' identifier (':' type)? ('=' expression)? ';'
             | 'var' '(' tuple_binding (',' tuple_binding)* ')' (':' type)?
               '=' expression ';'
tuple_binding ::= identifier (':' type)?
const_stmt   ::= 'const' ('let' identifier (':' type)? ('=' expression)? ';'
                       | 'var' identifier (':' type)? ('=' expression)? ';'
                       | identifier (':' type)? '=' expression ';')

unsafe_stmt  ::= 'unsafe' block
region_stmt  ::= 'region' identifier block

(* C-style typed local: "int x = 1;" *)
typed_var_stmt ::= primitive_kw name ('=' expression)? ';'

expr_stmt    ::= expression ';'
```

`unsafe { ... }` and `region name { ... }` are also expressions (see below), so
they are accepted wherever an expression is.

## Patterns

Used by `switch` arms.

```
pattern      ::= '_'
             | integer_literal | float_literal | string_literal
             | char_literal | bool_literal | 'null'
             | constructor_pattern

constructor_pattern ::= ('Ok' | 'Err' | identifier)
                        ('(' binding (',' binding)* ')')?
binding      ::= identifier | '_'
```

## Expressions

Precedence, loosest first. Every binary level is left-associative except
assignment and the ternary, which are right-associative.

| Level | Operators | Notes |
|-------|-----------|-------|
| 1 | `\|>` | Pipe, desugars to `f(a)` or `f(a, ...)` |
| 2 | `=` `+=` `-=` `*=` `/=` `%=` `&=` `\|=` `^=` `<<=` `>>=` `>>>=` | Right-associative |
| 3 | `?:` | Right-associative |
| 4 | `in` | Membership; right-associative |
| 5 | `..` `..=` | Range |
| 6 | `\|\|` | Logical or |
| 7 | `&&` | Logical and |
| 8 | `==` `!=` | Equality |
| 9 | `<` `>` `<=` `>=` | Comparison |
| 10 | `\|` `^` `&` `<<` `>>` `>>>` | Bitwise (single level) |
| 11 | `+` `-` | Additive |
| 12 | `*` `/` `%` | Multiplicative |
| 13 | prefix `await` `++` `--` `!` `-` `~` `*` `&` `&mut` | Unary |
| 14 | postfix | Calls, members, generics, index/slice, `?`, `as`, `is`, `++`, `--` |
| 15 | primary | Literals, names, grouping, tuples, `new`, closures, ... |

```
expression   ::= pipe_expr

pipe_expr    ::= assignment_expr ('|>' assignment_expr)*

assignment_expr ::= ternary_expr
                    ( assign_op assignment_expr )?
assign_op    ::= '=' | '+=' | '-=' | '*=' | '/=' | '%=' | '&=' | '|='
             | '^=' | '<<=' | '>>=' | '>>>='

ternary_expr ::= in_expr ('?' ternary_expr ':' ternary_expr)?
in_expr      ::= range_expr ('in' in_expr)?
range_expr   ::= or_expr (('..' | '..=') or_expr)?
or_expr      ::= and_expr ('||' and_expr)*
and_expr     ::= equality_expr ('&&' equality_expr)*
equality_expr ::= comparison_expr (('==' | '!=') comparison_expr)*
comparison_expr ::= bitwise_expr (('<' | '>' | '<=' | '>=') bitwise_expr)*
bitwise_expr ::= additive_expr
                 (('|' | '^' | '&' | '<<' | '>>' | '>>>') additive_expr)*
additive_expr ::= multiplicative_expr (('+' | '-') multiplicative_expr)*
multiplicative_expr ::= unary_expr (('*' | '/' | '%') unary_expr)*

unary_expr   ::= prefix_op unary_expr | postfix_expr
prefix_op    ::= 'await' | '++' | '--' | '!' | '-' | '~' | '*' | '&' | '&mut'

postfix_expr ::= primary_expr postfix_op*
postfix_op   ::= '(' argument_list? ')'
             | '.' (name | integer_literal)
             | '::' name
             | generic_args
             | '[' expression ']'
             | '[' slice_part? ':' slice_part? (':' slice_part?)? ']'
             | '?'
             | 'as' type
             | 'is' type
             | '++'
             | '--'
generic_args ::= '<' type (',' type)* '>'
             (* Accepted only when followed by '(', '.' or '::'. *)
slice_part   ::= expression

argument_list ::= expression (',' expression)*

primary_expr ::= literal
             | name
             | 'this'
             | 'super'
             | '(' ')'
             | '(' expression ')'
             | '(' expression ',' expression (',' expression)* ')'
             | 'new' type '(' argument_list? ')'
             | 'Ok' '(' expression ')'
             | 'Err' '(' expression ')'
             | closure_expr
             | 'unsafe' block
             | 'region' identifier block
             | 'Owned' '<' type '>' '(' expression ')'

literal      ::= integer_literal | float_literal | string_literal
             | raw_string_literal | char_literal | byte_literal
             | bool_literal | null_literal

closure_expr ::= 'fn' '(' closure_params? ')' (':' type)?
                 ('=>' expression | block)
closure_params ::= closure_param (',' closure_param)*
closure_param ::= identifier (':' type)?      (* untyped defaults to `auto` *)
```

Notes on the postfix chain:

- `name` in a member position may be a keyword-as-name token.
- After `.`, a decimal or long integer literal is a tuple field access
  (`pair.0`).
- `<Type, ...>` is parsed as generic arguments only if `(`, `.` or `::`
  follows; otherwise it is a comparison.
- A postfix `?` is error propagation unless a `:` at the same nesting depth
  follows, which makes it a ternary.
- `x[a:b:c]`, `x[:b]` and `x[a:]` are slices; they desugar to
  `Slice_slice(x, start, stop, step)` with `null` for omitted parts.
- `a in b` desugars to `b.contains(a)`; `a in s..e` desugars to
  `a >= s && a < e` (and `<= e` for `..=`).
- `|>` desugars to a call: `x |> f` is `f(x)`, `x |> f(y)` is `f(x, y)`.

## Types

```
type         ::= reference_type
             | fn_type
             | tuple_type
             | named_type

reference_type ::= '&' 'mut'? type
fn_type      ::= 'fn' '(' fn_type_param (',' fn_type_param)* ')' (':' type)?
             | 'fn' '(' ')' (':' type)?
fn_type_param ::= type | identifier ':' type

tuple_type   ::= '(' type ')'
             | '(' type ',' type (',' type)* ')'
             | '(' ')'

named_type   ::= type_name type_args?
type_name    ::= primitive_kw | 'Owned' | 'Result'
             | identifier (('.' | '::') identifier)*
type_args    ::= '<' type (',' type)* '>'
```

`(T)` is grouping, `()` is `void`, and `(T, U)` is a tuple. A function type
without a return type defaults to `void`. `&mut T` may be written as the single
`&mut` token or as `&` followed by `mut`.

## Spec vs. implementation

The parser accepts more than `AGENTS.md` documents. The full list below is
grouped by kind; everything marked *parser only* is valid input that the
specification does not describe.

### Accepted by the parser, not documented

| Construct | Parser behavior |
|---|---|
| `\|>` pipe operator | Lowest precedence; desugars to a call. Listed as an operator in the spec but absent from its precedence table. |
| `in` membership | Sits between `?:` and `..`. Listed as an operator, absent from the precedence table. |
| `>>>` and `>>>=` | Unsigned right shift and its compound assignment; missing from the spec's bitwise list. |
| Index and slice | `x[i]`, `x[a:b]`, `x[a:b:c]`, `x[:b]`, `x[a:]`; slices desugar to `Slice_slice`. Indexing is not described at all. |
| `try { } finally { }` and `catch` + `finally` | The spec documents only `try`/`catch`. |
| Optional parentheses | `if`, `while`, `for` conditions may omit the parentheses the spec calls required. |
| `async fn` / `await` | `async fn` is a top-level declaration; `await` is a unary prefix operator (missing from the spec's unary list). |
| `where` clauses | Accepted on free functions, methods and sugar methods; the spec only lists `where` as a keyword. |
| `interface I extends A, B` | Interface inheritance; the spec's interface production has no `extends`. |
| Generic enums and named variant fields | `enum E<T> { V(name: Type, Type) }`; the spec shows only bare variant types. |
| Fields without access modifiers | `Type name;`, `name: Type;`, `var name: Type;` all default to private; the spec says fields must be `public` or `private`. |
| `self` without a type | Defaults to type `Self`. |
| C-family declarations | `int x = 1;`, `void main() { }`, `const int N = 3;` at the top level, and `int x = 1;` in statement position. |
| Numeric literal forms | `L`/`l` integer suffix, `h`/`q` float suffixes, scientific notation (`1e5`, `1.5e-3`). The spec's literal grammar shows only a decimal point and `h`/`q`. |
| String escapes | `\uXXXX` and `\xNN` in addition to the escapes the spec lists. |
| String interpolation | `${expr}` inside ordinary strings is implemented and desugared to `+`; the spec text says it is planned, while its example says it is available. Raw strings never interpolate. |
| Call-site generics | `f<int>(x)` and `Result<int, string>::ok(v)`. |
| Tuple field access | `pair.0` (numeric member name). |
| `Owned<T>(expr)` | Expression form of an owned box. |
| `unsafe` / `region` as expressions | Both blocks are also primary expressions, not only statements. |
| Missing return types | The parser allows `fn f() { }` (defaults to `void`); the spec says return types must always be declared. |
| `const X = expr;` | Type annotation is optional; the spec's production requires `const X: type = ...`. |
| Optional trailing `;` after `do { } while (c)` | The parser accepts it with or without the semicolon. |
| `private` on top-level declarations | Parsed, though the spec's examples mostly use `public`. |

### Documented by the spec, not implemented by the parser

| Construct | Reality |
|---|---|
| `module` declarations | `module` is a lexer keyword but the parser has no production for it; a `module` statement is a parse error. |
| Parentheses as mandatory | The spec calls `if (x)`, `while (x)`, `for (x in y)` required; the parser treats them as optional. |
| `const` requiring `: type` | The parser accepts untyped `const X = ...`. |
| "Return types must always be explicitly declared" | The parser accepts functions without one. |

The spec's `case Ok(v) => ...` pattern form, the `with (let f: T = ...)`
resource form, tuple destructuring, and both canonical and sugar function
declarations match the parser.
