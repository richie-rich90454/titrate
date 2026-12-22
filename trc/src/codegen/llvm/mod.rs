//! LLVM-based native code generation backend.
//!
//! This module lowers the typed Titrate AST to LLVM IR using the `inkwell`
//! crate, then emits a native object file.
//!
//! Phase 1 supports:
//! - All primitive literals (int, float, bool, char, string)
//! - `let`/`var`/`const` declarations for all primitive types
//! - Assignment to primitive and string variables
//! - String concatenation with `+`
//! - `io::println(...)` calls with any primitive argument
//! - Arithmetic, comparison, logical, and bitwise operators
//! - Control flow: if/else, while, do-while, for, switch, ternary
//! - Function declarations, calls, and recursion
//!
//! String values are represented at the LLVM level as a struct `{ i64, i8* }`
//! where the `i8*` points to a UTF-8 byte buffer of exactly `len` bytes. The
//! runtime helpers `titrate_println`, `titrate_string_concat`, and
//! `titrate_free` (provided by the `titrate_native` crate) operate on this
//! representation. Primitive values use the natural LLVM representation
//! (i32 for int, f64 for double, i1 for bool, etc.).

pub mod enum_codegen;
pub mod freestanding;
pub mod linker;
pub mod native_bridge;
pub mod ownership;
pub mod target_wrappers;
pub mod tuple_codegen;
pub mod tir_lower;
pub mod types;
pub mod vtable;

use std::collections::HashMap;
use std::path::Path;

use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::types::BasicTypeEnum;
use inkwell::values::{FunctionValue, IntValue, PointerValue};

mod strings;
mod infer;
mod numeric;
mod assign;
mod binary;
mod binary_cmp;
mod calls_helpers;
mod calls_member;
mod calls;
mod calls_static;
mod arrays;
mod mono;
mod objects;
mod classes;
mod stmts;
mod flow;
mod closures;
mod program;
mod binary_num;

use crate::ast::{ClassDecl, Expr, FnDecl, InterfaceDecl, Program, Stmt, Type};
use super::llvm::enum_codegen::EnumInfo;
use super::llvm::vtable::{ClassInfo, InterfaceInfo};

/// String value tracked during codegen: the byte length and the pointer to
/// the underlying UTF-8 buffer.
#[derive(Clone, Copy)]
struct StringValue<'ctx> {
    len: IntValue<'ctx>,
    ptr: PointerValue<'ctx>,
}

/// A method's resolved implementation for transparency analysis: the
/// owning class, its body, and its (name, type) parameters.
type MethodBody = (String, crate::ast::Block, Vec<(String, Type)>);

/// A local variable's storage info: the alloca pointer and the LLVM type
/// stored at that pointer.
#[derive(Clone)]
struct LocalVar<'ctx> {
    ptr: PointerValue<'ctx>,
    ty: BasicTypeEnum<'ctx>,
    /// Original Titrate type name for native call resolution (e.g., "ArrayList", "HashMap").
    titrate_type: Option<String>,
    /// Full Titrate type including generic parameters (e.g., ArrayList<int>).
    full_type: Option<Type>,
    /// True when `ptr` aliases storage owned elsewhere (a caller's slot or
    /// another variable's slot). Container mutations through the slot are
    /// shared; whole-value rebinding detaches to a private copy.
    shared: bool,
    /// Present when this local was initialized by a closure literal in the
    /// current scope: the declared signature, used to type indirect
    /// invocations through the local. Cleared on rebinding.
    closure_sig: Option<ClosureSig>,
}

/// Identity of a storage slot that can own a container header: a real LLVM
/// slot (local, parameter alias, backing box) or the field of `this`.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum ContainerSlotKey<'ctx> {
    Slot(PointerValue<'ctx>),
    ThisField(String),
    /// A container field of a local object (`h.m`): identified by the object
    /// slot, class and field name so separately emitted GEPs still match.
    Field {
        base: PointerValue<'ctx>,
        class: String,
        field: String,
    },
}

/// A container value copied into a map entry. The map stores a by-value copy
/// of the `{ len, data }` header, so later mutations of the source slot must be
/// written back into the map or the entry stays stale (the VM shares the
/// reference instead).
#[derive(Clone)]
struct ContainerAlias<'ctx> {
    /// Slot holding the container that was copied into the map.
    source: ContainerSlotKey<'ctx>,
    /// Slot holding the map value.
    map: ContainerSlotKey<'ctx>,
    /// Slot holding the key value captured when the alias was recorded.
    key_slot: PointerValue<'ctx>,
    /// LLVM type stored in `key_slot`, needed to load it back.
    key_llvm: BasicTypeEnum<'ctx>,
    /// Validity flag for the entry this alias tracks. A `put`/`remove` at the
    /// same key clears it, so a stale alias cannot clobber the new value.
    valid_slot: PointerValue<'ctx>,
    /// Full map type (e.g. HashMap<int, ArrayList<int>>).
    map_ty: Type,
    /// Key type.
    key_ty: Type,
}

/// A container value copied into an ArrayList element. Like a map entry, the
/// element slot holds a by-value copy of the header, so mutations of the
/// source slot must be written back into the element.
#[derive(Clone)]
struct ContainerListAlias<'ctx> {
    /// Slot holding the container that was copied into the list element.
    source: ContainerSlotKey<'ctx>,
    /// Slot holding the list value.
    list: ContainerSlotKey<'ctx>,
    /// Slot holding the element index captured when the alias was recorded.
    index_slot: PointerValue<'ctx>,
    /// LLVM type stored in `index_slot`.
    index_llvm: BasicTypeEnum<'ctx>,
}

/// A module-level (global) variable: its LLVM storage, value type, and the
/// initializer expression to run at the start of `main`.
#[derive(Clone)]
struct GlobalVar<'ctx> {
    ptr: PointerValue<'ctx>,
    ty: BasicTypeEnum<'ctx>,
    /// Declared Titrate type; container globals share the string LLVM layout,
    /// so the LLVM type alone cannot tell native marshalling which tag to use.
    titrate_ty: crate::ast::Type,
    init: Option<Expr>,
}

/// A closure literal's declared signature, used to type indirect
/// invocations through the local holding the closure value.
#[derive(Clone)]
struct ClosureSig {
    /// Declared parameter types (container params pass as slot pointers).
    params: Vec<Type>,
    /// Declared return type.
    ret: Type,
    /// Index of the parameter a passthrough body returns (`return <param>`),
    /// if any. Lets callers alias that argument's slot (VM reference
    /// semantics) instead of snapshotting the result.
    returns_param: Option<usize>,
}

/// True when a Titrate type still mentions a generic type parameter
/// (single uppercase letter by convention, possibly nested). Such types
/// have no concrete LLVM calling convention, so indirect calls through
/// them stay honestly unsupported until monomorphization exists.
fn fn_sig_has_type_param(ty: &Type) -> bool {
    match ty {
        Type::Named { name, params } => {
            (name.len() == 1
                && name.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
                || params.iter().any(fn_sig_has_type_param)
        }
        Type::Ref(inner) | Type::MutRef(inner) => fn_sig_has_type_param(inner),
        Type::Tuple(elements) => elements.iter().any(fn_sig_has_type_param),
    }
}

/// Declared signature of one interface method, used to shape indirect calls
/// through interface dispatch exactly like the implementations expect.
#[derive(Clone)]
struct IfaceMethodSig {
    /// Declared parameter types.
    params: Vec<Type>,
    /// Declared return type.
    ret: Option<Type>,
}

/// Loop context for break/continue codegen.
struct LoopContext<'ctx> {
    continue_block: inkwell::basic_block::BasicBlock<'ctx>,
    break_block: inkwell::basic_block::BasicBlock<'ctx>,
}

/// State for compiler-level elimination of self-recursive direct tail calls.
/// Parameter allocas live in the entry block, so a tail call can rebind them
/// and branch back to the body header without growing the native stack -- a
/// guarantee that does not depend on LLVM honoring the `tail` hint at -O0.
#[derive(Clone)]
struct TcoTrampoline<'ctx> {
    /// The function being compiled; only calls back into it are trampolined.
    current_fn: FunctionValue<'ctx>,
    /// Loop header at the start of the body, containing no allocas.
    loop_block: inkwell::basic_block::BasicBlock<'ctx>,
    /// Parameter storage slots (entry-block allocas) rebound each iteration.
    param_slots: Vec<PointerValue<'ctx>>,
    /// Declared Titrate parameter types, used to coerce the rebound arguments.
    param_types: Vec<Type>,
}

/// The LLVM backend. Owns the inkwell `Context`, `Module`, and `Builder`.
pub struct LlvmBackend<'ctx> {
    context: &'ctx Context,
    module: Module<'ctx>,
    builder: Builder<'ctx>,
    /// Local variables in the current function scope: name -> storage.
    locals: HashMap<String, LocalVar<'ctx>>,
    /// Module-level variables, initialized at the start of `main`.
    globals: HashMap<String, GlobalVar<'ctx>>,
    /// Per-module binding of a bare global name to its key in `globals`.
    /// Modules may declare globals with the same name (`_cache` in Linecache
    /// and DataFile); each module's own declaration shadows the flat table.
    global_scopes: HashMap<String, HashMap<String, String>>,
    /// Declaration order of `globals`. Initializers must run in source order:
    /// iterating the HashMap instead made a `const` run before the container
    /// global it fills, so results changed between compilations.
    global_order: Vec<String>,
    /// Counter for generating unique global string names.
    string_counter: usize,
    /// Display indices assigned to borrow expressions, mirroring the VM's
    /// heap-slot indices for Value::Ref so `println(&x)` prints `ref(n)`.
    ref_counter: usize,
    ref_indices: HashMap<String, usize>,
    /// Stack of loop contexts for break/continue.
    loop_stack: Vec<LoopContext<'ctx>>,
    /// Map from function name to LLVM function value (for non-generic functions).
    functions: HashMap<String, FunctionValue<'ctx>>,
    /// Overloaded functions keyed by (name, arity) to their LLVM value.
    fn_overloads: HashMap<(String, usize), FunctionValue<'ctx>>,
    /// Functions keyed by (name, parameter type names) for type-aware overloads.
    fn_typed: HashMap<(String, Vec<String>), FunctionValue<'ctx>>,
    /// Non-fatal warnings for distinct declarations that compete for the same
    /// overload key. First-wins resolution stays correct, but the chosen
    /// declaration must never be an invisible, declaration-order accident.
    overload_warnings: Vec<String>,
    /// LLVM function per (defining module, name, parameter type names). Module-
    /// qualified calls (e.g. `DataFile.load(...)`) use this so a same-signature
    /// overload from another module (Json.load) cannot be selected instead.
    module_fn_typed: HashMap<(String, String, Vec<String>), FunctionValue<'ctx>>,
    /// Module file stem to use for module-qualified user-function resolution,
    /// set around the dispatch of a `Module.fn(...)` call.
    call_module_hint: Option<String>,
    /// Direct imports of each module, keyed by module identity (the import
    /// path joined with `::`). A bare call resolves like the VM: the current
    /// module's own declaration first, then those of the modules it imports.
    module_imports: HashMap<String, Vec<String>>,
    /// Identity of the module whose declaration is currently being compiled,
    /// used to scope bare-name function resolution. `None` outside compilation.
    current_module: Option<String>,
    /// Map from a user function declaration to the unique LLVM symbol chosen
    /// for it. Two declarations with the same name and signature (e.g. `exp`
    /// in Math and MathCompat) must not share a symbol: appending a second
    /// entry block to one function leaves dead blocks with self-recursive
    /// calls when the first body is a wrapper that forwards by bare name.
    fn_decl_symbols: Vec<(crate::ast::FnDecl, String)>,
    /// Function declarations keyed by (name, arity) for call-site coercion.
    fn_decl_overloads: HashMap<(String, usize), FnDecl>,
    /// Declarations keyed by (name, parameter type names) for typed coercion.
    fn_decl_typed: HashMap<(String, Vec<String>), FnDecl>,
    /// Map from function name to its declaration (for late compilation / recursion).
    function_decls: HashMap<String, FnDecl>,
    /// Generic function declarations by name (each a list of overloads),
    /// instantiated on demand with concrete type arguments.
    generic_fn_decls: HashMap<String, Vec<FnDecl>>,
    /// Completed monomorphizations (mangled class/function names), guarding
    /// against infinite instantiation recursion.
    mono_cache: std::collections::HashSet<String>,
    /// In-progress monomorphizations (struct registered, bodies compiling).
    /// Re-entrant uses resolve by name; genuine cycles still hit mono_depth.
    mono_active: std::collections::HashSet<String>,
    /// Current monomorphization nesting depth (second bound on recursion).
    mono_depth: u32,
    /// Ownership / region / cleanup state.
    ownership: ownership::OwnershipContext<'ctx>,
    /// Counter for generating unique closure function names.
    #[allow(dead_code)]
    closure_counter: usize,
    /// Declared signature of each interface method: (interface, method) ->
    /// signature. Used to shape indirect calls through interface dispatch
    /// (container slot sharing, fat-pointer wrapping, return type).
    iface_method_sigs: HashMap<(String, String), IfaceMethodSig>,
    /// Declared return type of the function/method/closure currently being
    /// compiled. Used to wrap object values returned where an interface is
    /// declared (fat pointer) instead of mis-casting pointer to struct.
    current_ret_ty: Option<Type>,
    /// Stack of catch blocks for throw/try-catch codegen. Each entry is
    /// the basic block that a `throw` should branch to, plus the alloca
    /// where the thrown error value should be stored.
    #[allow(dead_code)]
    catch_stack: Vec<CatchContext<'ctx>>,
    /// Class info map: class name -> compiled class info (struct layout, vtable, etc.).
    #[allow(dead_code)]
    class_infos: HashMap<String, ClassInfo<'ctx>>,
    /// Classes whose declaration pass has fully run (vtable + ctor published).
    /// A `new B()` inside an earlier class's method must not use B's skeleton.
    classes_compiled: std::collections::HashSet<String>,
    /// Guard against recursive on-demand class compilation.
    classes_compiling: std::collections::HashSet<String>,
    /// Nesting depth of interface-default clone compilation. Interface-returning
    /// defaults are only specialized at depth 0 so an iterator family
    /// (`enumerate` returning another `EnumeratedIterator`) cannot grow types
    /// without bound.
    default_clone_depth: u32,
    /// Private slots created when a shared container local is rebound. Kept so
    /// a loop-body restore does not discard the detached slot: the next
    /// iteration (and code after the loop) must read the rebound value.
    detached_slots: HashMap<String, inkwell::values::PointerValue<'ctx>>,
    /// Map entries holding a copy of a container that is still live in a slot.
    /// Mutating that slot writes the updated header back into the map.
    container_aliases: Vec<ContainerAlias<'ctx>>,
    /// List elements holding a copy of a container that is still live in a slot.
    container_list_aliases: Vec<ContainerListAlias<'ctx>>,
    /// True while a call is re-dispatched after its map key was captured, so
    /// the nested dispatch does not record the alias a second time.
    suppress_container_alias: bool,
    /// Class method return types: class name -> method name -> return type.
    /// Used by `infer_expr_type` so that `obj.method()` calls on user classes
    /// infer the correct result type (e.g. a double-returning method must not
    /// be treated as int).
    class_method_returns: HashMap<String, HashMap<String, Type>>,
    /// Class declarations by name, used to compute inherited field layouts.
    class_decls: HashMap<String, ClassDecl>,
    /// Type ID assignment: class name -> unique type_id.
    #[allow(dead_code)]
    class_type_ids: HashMap<String, u32>,
    /// Next available type_id.
    #[allow(dead_code)]
    next_type_id: u32,
    /// Current 'this' pointer in method codegen (None if not in a method).
    #[allow(dead_code)]
    current_this: Option<PointerValue<'ctx>>,
    /// Current class name when compiling a method (None if not in a method).
    current_class_name: Option<String>,
    /// Interface info map: interface name -> compiled interface info.
    #[allow(dead_code)]
    interface_infos: HashMap<String, InterfaceInfo<'ctx>>,
    /// Interface declarations, retained so monomorphized classes can clone
    /// default method bodies when building their interface vtables.
    interface_decls: Vec<InterfaceDecl>,
    /// Interface vtable globals: (interface_name, class_name) -> vtable global.
    #[allow(dead_code)]
    interface_vtables: HashMap<(String, String), inkwell::values::GlobalValue<'ctx>>,
    /// Enum info map: enum name -> compiled enum info.
    #[allow(dead_code)]
    enum_infos: HashMap<String, EnumInfo<'ctx>>,
    /// Field type cache: "ClassName_fieldName" -> full Titrate type.
    /// Used by infer_expr_type to resolve field types, preserving generics.
    field_titrate_type_names: HashMap<String, Type>,
    /// Whether release-mode optimizations (inline hints, fast-cc, memset,
    /// vectorization metadata) should be emitted. Set from `compile_program`.
    release_mode: bool,
    /// Enclosing scopes with cleanup code (with / region). Tail calls are
    /// disabled inside them so cleanup is never skipped.
    cleanup_scope_depth: usize,
    /// Current expression-lowering nesting depth. Bounds deeply nested
    /// constant expressions before the recursive compiler overflows the stack.
    expr_depth: u32,
    /// Active self-recursion trampoline, set while compiling a function whose
    /// parameters all have private allocas and can be safely rebound.
    tco_trampoline: Option<TcoTrampoline<'ctx>>,
}

/// Catch context for try/catch codegen.
#[allow(dead_code)]
struct CatchContext<'ctx> {
    /// Block to branch to when an exception is thrown.
    catch_block: inkwell::basic_block::BasicBlock<'ctx>,
    /// Alloca (i8*) where the thrown error pointer is stored.
    error_alloca: PointerValue<'ctx>,
}


    /// True when a statement is (or contains, at any depth) a `return`.
    /// Closure literals are separate scopes: their returns never escape,
    /// so their bodies are skipped.
    fn stmt_contains_return(stmt: &Stmt) -> bool {
        match stmt {
            Stmt::Return(_) => true,
            Stmt::Break | Stmt::Continue => false,
            Stmt::Block(b) => b.iter().any(stmt_contains_return),
            Stmt::Expr(e) | Stmt::Throw(e, _) => expr_contains_return(e),
            Stmt::If(i) => {
                i.then_branch.iter().any(stmt_contains_return)
                    || i.else_branch
                        .as_ref()
                        .map(|b| b.iter().any(stmt_contains_return))
                        .unwrap_or(false)
            }
            Stmt::While(w) => w.body.iter().any(stmt_contains_return),
            Stmt::DoWhile(d) => d.body.iter().any(stmt_contains_return),
            Stmt::WhileLet(w) => {
                expr_contains_return(&w.expr) || w.body.iter().any(stmt_contains_return)
            }
            Stmt::For(f) => {
                expr_contains_return(&f.iterable) || f.body.iter().any(stmt_contains_return)
            }
            Stmt::CFor(c) => {
                c.init
                    .as_ref()
                    .map(|s| stmt_contains_return(s))
                    .unwrap_or(false)
                    || c.condition
                        .as_ref()
                        .map(expr_contains_return)
                        .unwrap_or(false)
                    || c.increment
                        .as_ref()
                        .map(expr_contains_return)
                        .unwrap_or(false)
                    || c.body.iter().any(stmt_contains_return)
            }
            Stmt::Switch(s) => {
                s.cases.iter().any(|c| c.body.iter().any(stmt_contains_return))
                    || s.default
                        .as_ref()
                        .map(|b| b.iter().any(stmt_contains_return))
                        .unwrap_or(false)
            }
            Stmt::With(w) => {
                expr_contains_return(&w.resource_expr)
                    || w.body.iter().any(stmt_contains_return)
            }
            Stmt::VarDecl(d) | Stmt::ConstDecl(d) => d
                .init
                .as_ref()
                .map(expr_contains_return)
                .unwrap_or(false),
            Stmt::TupleDestructure { expr, .. } => expr_contains_return(expr),
            Stmt::TryCatch { try_block, catch_block, .. } => {
                try_block.iter().any(stmt_contains_return)
                    || catch_block.iter().any(stmt_contains_return)
            }
        }
    }

    /// True when an expression contains a `return` escaping to the enclosing
    /// function: only `unsafe` blocks hold statements inline; closures are
    /// separate scopes and never count.
    fn expr_contains_return(expr: &Expr) -> bool {
        match expr {
            Expr::Closure { .. } => false,
            Expr::UnsafeBlock(b, _) | Expr::RegionBlock(b, _) => b.iter().any(stmt_contains_return),
            Expr::Literal(_, _)
            | Expr::Identifier(_, _)
            | Expr::This(_)
            | Expr::Super(_)
            | Expr::Unit(_) => false,
            Expr::Binary(l, _, r, _)
            | Expr::Assign(l, r, _)
            | Expr::Range(l, r, _)
            | Expr::RangeInclusive(l, r, _) => {
                expr_contains_return(l) || expr_contains_return(r)
            }
            Expr::Unary(_, e, _)
            | Expr::OwnedDeref(e, _)
            | Expr::OwnedBox(_, e, _)
            | Expr::RegionAlloc(_, e, _)
            | Expr::RefExpr(e, _, _)
            | Expr::ErrorPropagation(e, _)
            | Expr::Await(e, _)
            | Expr::Cast(e, _, _)
            | Expr::Is(e, _, _) => expr_contains_return(e),
            Expr::Call(callee, args, _, _) => {
                expr_contains_return(callee) || args.iter().any(expr_contains_return)
            }
            Expr::MemberAccess(o, _, _) | Expr::Index(o, _, _) => expr_contains_return(o),
            Expr::New(_, args, _) => args.iter().any(expr_contains_return),
            Expr::StaticCall { args, .. } => args.iter().any(expr_contains_return),
            Expr::Ternary { condition, then_expr, else_expr, .. } => {
                expr_contains_return(condition)
                    || expr_contains_return(then_expr)
                    || expr_contains_return(else_expr)
            }
            Expr::Tuple(elements, _) => elements.iter().any(expr_contains_return),
        }
    }

    /// True when `stmts` binds `name` at any depth (shadowing hazard for
    /// transparency analysis). Closure literals are separate scopes and are
    /// skipped, as are their parameters.
    fn body_binds_name(stmts: &[Stmt], name: &str) -> bool {
        stmts.iter().any(|stmt| match stmt {
            Stmt::VarDecl(d) | Stmt::ConstDecl(d) => {
                d.name == name
                    || d.init
                        .as_ref()
                        .map(|e| expr_binds_name(e, name))
                        .unwrap_or(false)
            }
            Stmt::TupleDestructure { names, expr, .. } => {
                names.iter().any(|n| n == name) || expr_binds_name(expr, name)
            }
            Stmt::Block(b) => body_binds_name(b, name),
            Stmt::Expr(e) | Stmt::Throw(e, _) => expr_binds_name(e, name),
            Stmt::If(i) => {
                body_binds_name(&i.then_branch, name)
                    || i.else_branch
                        .as_ref()
                        .map(|b| body_binds_name(b, name))
                        .unwrap_or(false)
            }
            Stmt::While(w) => body_binds_name(&w.body, name),
            Stmt::DoWhile(d) => body_binds_name(&d.body, name),
            Stmt::WhileLet(w) => w.var_name == name || body_binds_name(&w.body, name),
            Stmt::For(f) => f.var == name || body_binds_name(&f.body, name),
            Stmt::CFor(c) => {
                c.init
                    .as_ref()
                    .map(|s| body_binds_name(std::slice::from_ref(s.as_ref()), name))
                    .unwrap_or(false)
                    || body_binds_name(&c.body, name)
            }
            Stmt::Switch(s) => {
                s.cases.iter().any(|c| body_binds_name(&c.body, name))
                    || s.default
                        .as_ref()
                        .map(|b| body_binds_name(b, name))
                        .unwrap_or(false)
            }
            Stmt::With(w) => {
                w.var_name.as_ref().map(|n| n == name).unwrap_or(false)
                    || body_binds_name(&w.body, name)
            }
            Stmt::TryCatch { try_block, catch_var, catch_block, .. } => {
                catch_var == name
                    || body_binds_name(try_block, name)
                    || body_binds_name(catch_block, name)
            }
            Stmt::Return(_) | Stmt::Break | Stmt::Continue => false,
        })
    }

    /// True when an expression contains a nested binding of `name`
    /// (closures skipped: separate scope).
    fn expr_binds_name(expr: &Expr, name: &str) -> bool {
        match expr {
            Expr::Closure { .. } => false,
            Expr::UnsafeBlock(b, _) | Expr::RegionBlock(b, _) => body_binds_name(b, name),
            Expr::Literal(_, _)
            | Expr::Identifier(_, _)
            | Expr::This(_)
            | Expr::Super(_)
            | Expr::Unit(_) => false,
            Expr::Binary(l, _, r, _)
            | Expr::Assign(l, r, _)
            | Expr::Range(l, r, _)
            | Expr::RangeInclusive(l, r, _) => {
                expr_binds_name(l, name) || expr_binds_name(r, name)
            }
            Expr::Unary(_, e, _)
            | Expr::OwnedDeref(e, _)
            | Expr::OwnedBox(_, e, _)
            | Expr::RegionAlloc(_, e, _)
            | Expr::RefExpr(e, _, _)
            | Expr::ErrorPropagation(e, _)
            | Expr::Await(e, _)
            | Expr::Cast(e, _, _)
            | Expr::Is(e, _, _) => expr_binds_name(e, name),
            Expr::Call(callee, args, _, _) => {
                expr_binds_name(callee, name) || args.iter().any(|a| expr_binds_name(a, name))
            }
            Expr::MemberAccess(o, _, _) | Expr::Index(o, _, _) => expr_binds_name(o, name),
            Expr::New(_, args, _) => args.iter().any(|a| expr_binds_name(a, name)),
            Expr::StaticCall { args, .. } => args.iter().any(|a| expr_binds_name(a, name)),
            Expr::Ternary { condition, then_expr, else_expr, .. } => {
                expr_binds_name(condition, name)
                    || expr_binds_name(then_expr, name)
                    || expr_binds_name(else_expr, name)
            }
            Expr::Tuple(elements, _) => elements.iter().any(|e| expr_binds_name(e, name)),
        }
    }
impl<'ctx> LlvmBackend<'ctx> {
    fn record_fn(&mut self, name: String, f: FunctionValue<'ctx>) {
        self.functions.insert(name, f);
    }

    /// Allocate in the function's entry block so the slot dominates every
    /// use, even when the binding is rebound inside a nested branch.
    fn build_entry_alloca(
        &self,
        ty: inkwell::types::BasicTypeEnum<'ctx>,
        name: &str,
    ) -> Result<inkwell::values::PointerValue<'ctx>, String> {
        let saved = self.builder.get_insert_block();
        if let Some(entry) = saved
            .and_then(|b| b.get_parent())
            .and_then(|f| f.get_first_basic_block())
        {
            if let Some(first) = entry.get_first_instruction() {
                self.builder.position_before(&first);
            } else {
                self.builder.position_at_end(entry);
            }
        }
        let result = self.builder.build_alloca(ty, name)
            .map_err(|e| format!("build_alloca '{}' failed: {:?}", name, e));
        // Rust's TitrateValue contains 8-byte fields, but LLVM computes only
        // 4-byte alignment for its {i32, i32, [16 x i8]} mirror. Over-align so
        // the runtime's aligned array-element dereferences stay valid. Keep
        // the type's natural alignment when it is larger (fp128 needs 16):
        // an 8-aligned fp128 slot makes the aligned store fault at runtime.
        if let Ok(ptr) = &result {
            if let Some(instr) = ptr.as_instruction() {
                let align = match ty {
                    BasicTypeEnum::FloatType(f) if f.get_bit_width() > 64 => 16,
                    _ => 8,
                };
                let _ = instr.set_alignment(align);
            }
        }
        if let Some(saved) = saved {
            self.builder.position_at_end(saved);
        }
        result
    }

    pub fn new(context: &'ctx Context, module_name: &str) -> Self {
        let module = context.create_module(module_name);
        let builder = context.create_builder();
        LlvmBackend {
            context,
            module,
            builder,
            locals: HashMap::new(),
            globals: HashMap::new(),
            global_scopes: HashMap::new(),
            global_order: Vec::new(),
            string_counter: 0,
            ref_counter: 0,
            ref_indices: HashMap::new(),
            loop_stack: Vec::new(),
            functions: HashMap::new(),
            fn_overloads: HashMap::new(),
            fn_typed: HashMap::new(),
            overload_warnings: Vec::new(),
            module_fn_typed: HashMap::new(),
            call_module_hint: None,
            module_imports: HashMap::new(),
            current_module: None,
            fn_decl_symbols: Vec::new(),
            fn_decl_overloads: HashMap::new(),
            fn_decl_typed: HashMap::new(),
            function_decls: HashMap::new(),
            generic_fn_decls: HashMap::new(),
            mono_cache: std::collections::HashSet::new(),
            mono_active: std::collections::HashSet::new(),
            mono_depth: 0,
            ownership: ownership::OwnershipContext::new(),
            closure_counter: 0,
            iface_method_sigs: HashMap::new(),
            current_ret_ty: None,
            catch_stack: Vec::new(),
            class_infos: HashMap::new(),
            classes_compiled: std::collections::HashSet::new(),
            classes_compiling: std::collections::HashSet::new(),
            default_clone_depth: 0,
            detached_slots: HashMap::new(),
            container_aliases: Vec::new(),
            container_list_aliases: Vec::new(),
            suppress_container_alias: false,
            class_method_returns: HashMap::new(),
            class_decls: HashMap::new(),
            class_type_ids: HashMap::new(),
            next_type_id: 0,
            current_this: None,
            current_class_name: None,
            interface_infos: HashMap::new(),
            interface_decls: Vec::new(),
            interface_vtables: HashMap::new(),
            enum_infos: HashMap::new(),
            field_titrate_type_names: HashMap::new(),
            release_mode: false,
            cleanup_scope_depth: 0,
            expr_depth: 0,
            tco_trampoline: None,
        }
    }
}

/// Compile a typed Titrate program to a native object file.
///
/// `program` is the typed AST produced by `analyzer::analyze`.
/// `object_path` is where the `.o` / `.obj` file will be written.
/// If `release` is true, LLVM optimizations are enabled.
pub fn compile(
    program: &Program,
    object_path: &Path,
    release: bool,
    root_dir: &std::path::Path,
) -> Result<(), String> {
    let context = Context::create();
    let mut backend = LlvmBackend::new(&context, "titrate_main");
    backend.compile_program(program, object_path, release, root_dir)
}

/// Compile a typed Titrate program to LLVM IR text (without writing an object file).
///
/// This is useful for testing and debugging: it runs the full codegen
/// pipeline (including module verification) but returns the IR as a string
/// instead of invoking the system target machine.
///
/// `program` is the typed AST produced by `analyzer::analyze`.
pub fn compile_to_ir_text(program: &Program, root_dir: &std::path::Path) -> Result<String, String> {
    let context = Context::create();
    let mut backend = LlvmBackend::new(&context, "titrate_main");
    backend.compile_program_to_ir_text(program, root_dir)
}

/// Compile a typed Titrate program and write the LLVM IR to a `.ll` file.
///
/// This runs the same codegen pipeline as [`compile`] (including module
/// verification) but writes the IR text to `ir_path` instead of an object
/// file. Useful for inspecting the generated IR. The IR is written via
/// inkwell's `Module::print_to_file`.
///
/// `program` is the typed AST produced by `analyzer::analyze`.
pub fn compile_ir(
    program: &Program,
    ir_path: &Path,
    root_dir: &std::path::Path,
) -> Result<(), String> {
    let context = Context::create();
    let mut backend = LlvmBackend::new(&context, "titrate_main");
    // Run the full codegen pipeline (declare natives, compile all decls,
    // find main, and verify the module). The returned IR string is not needed
    // here; the IR is written via inkwell's `print_to_file` below.
    backend.compile_program_to_ir_text(program, root_dir)?;
    backend
        .module
        .print_to_file(ir_path)
        .map_err(|e| format!("failed to write LLVM IR to {}: {}", ir_path.display(), e))?;
    Ok(())
}

/// Compile a typed Titrate program to a native object file AND write the
/// LLVM IR to a `.ll` file in a single codegen pass.
///
/// Equivalent to calling [`compile`] (object file) and [`compile_ir`] (IR
/// file) but only runs the codegen pipeline once: after the object file is
/// written, the already-populated module is dumped to `ir_path` via inkwell's
/// `Module::print_to_file`.
///
/// `program` is the typed AST produced by `analyzer::analyze`.
/// `object_path` is where the `.o` / `.obj` file will be written.
/// `ir_path` is where the `.ll` IR file will be written.
/// If `release` is true, LLVM optimizations are enabled.
pub fn compile_with_ir(
    program: &Program,
    object_path: &Path,
    ir_path: &Path,
    release: bool,
    root_dir: &std::path::Path,
) -> Result<(), String> {
    let context = Context::create();
    let mut backend = LlvmBackend::new(&context, "titrate_main");
    // 1. Lower to LLVM IR, verify, and write the object file.
    backend.compile_program(program, object_path, release, root_dir)?;
    // 2. The module is now fully populated; dump it to the .ll file.
    backend
        .module
        .print_to_file(ir_path)
        .map_err(|e| format!("failed to write LLVM IR to {}: {}", ir_path.display(), e))?;
    Ok(())
}


#[cfg(test)]
mod tests;

