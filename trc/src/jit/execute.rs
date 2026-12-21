// Titrate Alpha 0.2 - JIT tier: executable subset of a Titrate program
//
// `trc --jit` lowers a supported subset of a program to textual LLVM IR whose
// entry has the `i64 ()` ABI the engine already expects, compiles it through
// `JitEngine`, and runs it.
//
// Supported: declarations, assignment, integer/boolean/double arithmetic and
// comparisons, ternary, if/else, while, for over integer ranges,
// break/continue, return, calls to user functions with int/bool/string/double
// parameters and return values (including recursion), string equality and
// concatenation, and `io::println` of int/bool/double/string.
//
// Anything else lowers to an explicit error and the caller keeps running the
// program on the VM; the fallback is never silent.
//
// Values are uniformly `i64`: ints are direct, bools are 0/1, strings are
// pointers to null-terminated UTF-8, and doubles are stored as their bit
// pattern. `int` values are kept sign-extended from i32 so arithmetic wraps at
// 32 bits exactly like the VM, while `long` (and the other wide integer types)
// use the full i64. Each user function is lowered exactly once into the module,
// so every call site - including recursive ones - reuses the same compiled code.
//
// Calls to user functions do not branch directly: they go through the typed
// dispatcher in `jit::tiering` (`trc_jit_dispatch_<arity>`), which counts calls
// and loop back-edges. Once a function is hot it is compiled a second time as
// its own module, entered through a typed wrapper `fn_entry_<id>_t1`, and the
// dispatcher calls that version from then on. Functions that cannot be
// compiled separately keep running the baseline code, and the dispatcher logs
// why. Every function is entered through `fn_entry_<id>(i64, ...) -> i64`, so
// the entry ABI carries real parameters instead of being zero-argument.
//
// Calls into the runtime are plain `extern "C"` functions in this module. They
// are mapped into the ORC session by address in `jit/compile.rs`, so the IR
// needs no host symbol lookup.

use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, CStr, CString};

use crate::ast::{
    Block, Declaration, Expr, FnDecl, ForStmt, IfStmt, Literal, Operator, Program, Stmt, Type, UnOp,
    WhileStmt,
};
use crate::jit::tiering::{self, FunctionId, MAX_DISPATCH_ARGS};
use crate::jit::JitEngine;

/// Entry symbol the engine resolves. Matches `compile::entry_symbol("main")`.
const ENTRY: &str = "main_jit_entry";

/// Runtime symbols the lowered IR may reference, paired with their addresses.
/// `compile::JitSession` registers each one before loading the module.
pub(crate) fn helper_symbols() -> Vec<(&'static str, usize)> {
    let mut symbols = tiering::helper_symbols();
    symbols.extend([
        ("trc_jit_print_int", print_int as *const () as usize),
        ("trc_jit_print_bool", print_bool as *const () as usize),
        ("trc_jit_print_double", print_double as *const () as usize),
        ("trc_jit_print_str", print_str as *const () as usize),
        ("trc_jit_str_eq", str_eq as *const () as usize),
        ("trc_jit_str_concat", str_concat as *const () as usize),
    ]);
    symbols
}

extern "C" fn print_int(value: i64) {
    println!("{}", value);
}

extern "C" fn print_bool(value: i64) {
    println!("{}", if value != 0 { "true" } else { "false" });
}

/// Doubles cross the ABI as their `i64` bit pattern, like every other value.
extern "C" fn print_double(bits: i64) {
    println!("{}", f64::from_bits(bits as u64));
}

extern "C" fn print_str(ptr: i64) {
    if ptr == 0 {
        println!();
        return;
    }
    // Only null-terminated static UTF-8 strings from this module reach here.
    let text = unsafe { CStr::from_ptr(ptr as *const c_char) };
    println!("{}", text.to_string_lossy());
}

/// Read a string value produced by this module.
fn cstr(ptr: i64) -> String {
    if ptr == 0 {
        return String::new();
    }
    unsafe { CStr::from_ptr(ptr as *const c_char) }
        .to_string_lossy()
        .into_owned()
}

extern "C" fn str_eq(a: i64, b: i64) -> i64 {
    i64::from(cstr(a) == cstr(b))
}

extern "C" fn str_concat(a: i64, b: i64) -> i64 {
    let mut joined = cstr(a);
    joined.push_str(&cstr(b));
    // The JIT runs once per process and strings are immutable in Titrate, so
    // the allocation is deliberately leaked for the program's lifetime.
    CString::new(joined)
        .map(|s| s.into_raw() as i64)
        .unwrap_or(0)
}

/// Compile and run `main` natively, tiering hot functions as they are called.
///
/// `Ok(())` means `main` executed in the JIT. `Err(reason)` means it did not
/// (unsupported construct, unavailable backend, or a compile failure) and the
/// caller must log `reason` and continue on the VM.
pub fn run_main(program: &Program) -> Result<(), String> {
    let mut module = Module::new(program);
    if !module.has_function("main") {
        return Err("no 'main' function to compile".to_string());
    }
    let main_sig = module.signature("main")?;
    if !main_sig.params.is_empty() {
        return Err("main with parameters is not supported".to_string());
    }
    module.lower_function("main")?;

    // Every function reachable from main has a typed wrapper in the baseline
    // module, so it can be entered with its real parameters.
    let mut targets: Vec<(FunctionId, String, usize)> = module
        .lowered
        .iter()
        .filter_map(|name| {
            let id = *module.function_ids.get(name)?;
            let arity = module.signatures.get(name)?.params.len();
            Some((id, name.clone(), arity))
        })
        .collect();
    targets.sort_by_key(|(id, _, _)| id.0);
    let ir = module.finish(true);

    let engine: &'static JitEngine = Box::leak(Box::new(JitEngine::new()));
    engine.register_module_ir("main", &ir);
    // Standalone IR for each function that may tier up. Functions that cannot
    // be lowered on their own simply have none and keep their baseline code.
    for (id, name, _) in &targets {
        if let Ok(tier_ir) = standalone_ir(program, name) {
            engine.register_module_ir_with_entry(
                &tiering::tier_key(name),
                &tiering::typed_entry_symbol(id.0, 1),
                &tier_ir,
            );
        }
    }

    engine
        .compile("main")
        .map_err(|e| format!("could not compile main: {}", e))?;

    tiering::reset();
    tiering::set_compiler(Box::new(move |key: &str| engine.compile(key)));
    tiering::set_logging(true);
    for (id, name, arity) in &targets {
        if let Ok(code) = engine.resolve(&tiering::typed_entry_symbol(id.0, 0)) {
            let entry = tiering::NativeEntry { address: code.address, arity: *arity };
            tiering::register(*id, name, *arity, Some(entry));
        }
    }

    let result = engine.invoke("main");
    // Background compiles may still be running; let them report before the
    // tier state (and its worker) is torn down, so the log is complete.
    tiering::wait_for_pending();
    tiering::reset();
    result.map_err(|e| format!("could not run compiled main: {}", e))?;
    Ok(())
}

/// IR for one function compiled on its own, with calls to other functions
/// routed through the tiering dispatcher.
fn standalone_ir(program: &Program, name: &str) -> Result<String, String> {
    let mut module = Module::tier(program, "_t1");
    module.lower_function(name)?;
    Ok(module.finish(false))
}

/// Whole-program IR, as `run_main` builds it. Used by the lowering tests.
#[cfg(test)]
fn lower_program(program: &Program) -> Result<String, String> {
    let mut module = Module::new(program);
    if !module.has_function("main") {
        return Err("no 'main' function to compile".to_string());
    }
    module.lower_function("main")?;
    Ok(module.finish(true))
}

/// Runtime representation of a value. Every one is an `i64` in the IR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ty {
    /// 32-bit `int`: values are kept sign-extended from i32, so arithmetic
    /// wraps exactly like the VM's `Value::Int`.
    Int,
    /// 64-bit integer (`long` and the other wide integer types): no wrapping.
    Long,
    Bool,
    Str,
    Double,
}

/// Parameter and return types of a user function.
#[derive(Clone, Debug)]
struct Sig {
    params: Vec<Ty>,
    ret: Ty,
}

#[derive(Clone)]
struct Var {
    slot: String,
    ty: Ty,
}

fn ty_of(typ: &Type) -> Result<Ty, String> {
    match typ {
        Type::Named { name, params } if params.is_empty() => match name.as_str() {
            // Only `int` wraps at 32 bits. The other integer types keep the
            // JIT's existing 64-bit lowering (`long` is genuinely 64-bit; the
            // rest are not modelled at their own widths here).
            "int" | "void" => Ok(Ty::Int),
            "long" | "short" | "byte" | "u8" | "u16" | "u32" | "u64" | "vast" | "uvast"
            | "size" => Ok(Ty::Long),
            "bool" => Ok(Ty::Bool),
            "string" => Ok(Ty::Str),
            "double" | "float" | "half" | "quad" => Ok(Ty::Double),
            _ => Err(format!("type '{}' is not supported by the JIT", typ)),
        },
        _ => Err(format!("type '{}' is not supported by the JIT", typ)),
    }
}

/// Shared state for one compiled program: the function table, the IR of every
/// lowered function, and the string constants they reference.
struct Module<'a> {
    functions: HashMap<&'a str, &'a FnDecl>,
    /// Stable id per function, assigned in declaration order.
    function_ids: HashMap<String, FunctionId>,
    signatures: HashMap<String, Sig>,
    lowered: HashSet<String>,
    lowering: HashSet<String>,
    /// Static call counts. Each function is lowered once no matter how often
    /// it is called; the counts only describe reuse (and hotness) of that code.
    call_counts: HashMap<String, u64>,
    strings: String,
    defs: String,
    next_str: usize,
    /// Suffix on every emitted symbol: empty for the baseline module, `_t1`
    /// for the separately compiled tier.
    suffix: String,
    /// A tier module lowers one function only; callees stay external and are
    /// reached through the dispatcher.
    standalone: bool,
}

impl<'a> Module<'a> {
    fn new(program: &'a Program) -> Self {
        Self::with_suffix(program, "", false)
    }

    fn tier(program: &'a Program, suffix: &str) -> Self {
        Self::with_suffix(program, suffix, true)
    }

    fn with_suffix(program: &'a Program, suffix: &str, standalone: bool) -> Self {
        let mut functions = HashMap::new();
        let mut function_ids = HashMap::new();
        for decl in &program.declarations {
            if let Declaration::Function(function) = decl {
                let id = FunctionId(function_ids.len() as u32);
                function_ids.insert(function.name.clone(), id);
                functions.insert(function.name.as_str(), function);
            }
        }
        Self {
            functions,
            function_ids,
            signatures: HashMap::new(),
            lowered: HashSet::new(),
            lowering: HashSet::new(),
            call_counts: HashMap::new(),
            strings: String::new(),
            defs: String::new(),
            next_str: 0,
            suffix: suffix.to_string(),
            standalone,
        }
    }

    fn has_function(&self, name: &str) -> bool {
        self.functions.contains_key(name)
    }

    /// Resolve (and cache) the parameter and return types of `name`.
    fn signature(&mut self, name: &str) -> Result<Sig, String> {
        if let Some(sig) = self.signatures.get(name) {
            return Ok(sig.clone());
        }
        let decl = *self
            .functions
            .get(name)
            .ok_or_else(|| format!("unknown function '{}'", name))?;
        if !decl.type_params.is_empty() {
            return Err(format!("generic function '{}' is not supported", name));
        }
        let params = decl
            .params
            .iter()
            .map(|param| ty_of(&param.typ))
            .collect::<Result<Vec<_>, _>>()?;
        let ret = match &decl.return_type {
            Some(typ) => ty_of(typ)?,
            None => Ty::Int,
        };
        let sig = Sig { params, ret };
        self.signatures.insert(name.to_string(), sig.clone());
        Ok(sig)
    }

    fn string_global(&mut self, text: &str) -> String {
        let name = if self.suffix.is_empty() {
            format!("@.str.{}", self.next_str)
        } else {
            format!("@.str{}.{}", self.suffix, self.next_str)
        };
        self.next_str += 1;
        let bytes = text.as_bytes();
        let mut escaped = String::new();
        for &b in bytes {
            match b {
                b'\\' => escaped.push_str("\\5C"),
                b'"' => escaped.push_str("\\22"),
                0x20..=0x7e => escaped.push(b as char),
                _ => escaped.push_str(&format!("\\{:02X}", b)),
            }
        }
        self.strings.push_str(&format!(
            "{} = private unnamed_addr constant [{} x i8] c\"{}\\00\", align 1\n",
            name,
            bytes.len() + 1,
            escaped
        ));
        name
    }

    /// Lower `name` (and, transitively, everything it calls) exactly once.
    fn lower_function(&mut self, name: &str) -> Result<(), String> {
        if self.lowered.contains(name) || self.lowering.contains(name) {
            return Ok(());
        }
        let decl = *self
            .functions
            .get(name)
            .ok_or_else(|| format!("unknown function '{}'", name))?;
        if !decl.type_params.is_empty() {
            return Err(format!("generic function '{}' is not supported", name));
        }
        if decl.is_async {
            return Err(format!("async function '{}' is not supported", name));
        }
        let sig = self.signature(name)?;
        // Marked before the body is lowered so recursive calls reuse it.
        self.lowering.insert(name.to_string());
        let mut lowerer = FnLowerer::new(self, name, sig);
        lowerer.bind_params(decl);
        let terminated = lowerer.lower_block(&decl.body)?;
        lowerer.finish(terminated);
        Ok(())
    }

    fn finish(self, emit_main_entry: bool) -> String {
        let main_symbol = self.symbol("main");
        let wrappers = self.wrappers();
        let mut out = self.strings;
        for arity in 0..=MAX_DISPATCH_ARGS {
            let params = vec!["i64"; arity + 1].join(", ");
            out.push_str(&format!("declare i64 @trc_jit_dispatch_{}({})\n", arity, params));
        }
        out.push_str("declare void @trc_jit_tick(i64)\n");
        out.push_str("declare void @trc_jit_print_int(i64)\n");
        out.push_str("declare void @trc_jit_print_bool(i64)\n");
        out.push_str("declare void @trc_jit_print_double(i64)\n");
        out.push_str("declare void @trc_jit_print_str(i64)\n");
        out.push_str("declare i64 @trc_jit_str_eq(i64, i64)\n");
        out.push_str("declare i64 @trc_jit_str_concat(i64, i64)\n");
        if emit_main_entry {
            out.push_str(&format!(
                "define i64 @{}() {{\nentry:\n  %entry_result = call i64 @{}()\n  ret i64 %entry_result\n}}\n",
                ENTRY, main_symbol
            ));
        }
        out.push_str(&self.defs);
        out.push_str(&wrappers);
        out
    }

    /// Symbol of `name` in this module.
    fn symbol(&self, name: &str) -> String {
        format!("tfn_{}{}", sanitize(name), self.suffix)
    }

    /// Typed wrapper symbol for `id` in this module.
    fn wrapper(&self, id: FunctionId) -> String {
        tiering::typed_entry_symbol(id.0, if self.suffix.is_empty() { 0 } else { 1 })
    }

    /// One `fn_entry_<id>` wrapper per lowered function. The wrapper takes the
    /// function's parameters as `i64` and forwards them, giving every function
    /// a typed entry the dispatcher can call with real arguments.
    fn wrappers(&self) -> String {
        let mut lowered: Vec<(&str, FunctionId, Sig)> = self
            .lowered
            .iter()
            .filter_map(|name| {
                let id = *self.function_ids.get(name)?;
                let sig = self.signatures.get(name)?;
                Some((name.as_str(), id, sig.clone()))
            })
            .collect();
        lowered.sort_by_key(|(_, id, _)| id.0);
        let mut out = String::new();
        for (name, id, sig) in lowered {
            let params: Vec<String> =
                (0..sig.params.len()).map(|index| format!("i64 %arg{}", index)).collect();
            out.push_str(&format!(
                "define i64 @{}({}) {{\nentry:\n  %result = call i64 @{}({})\n  ret i64 %result\n}}\n",
                self.wrapper(id),
                params.join(", "),
                self.symbol(name),
                params.join(", ")
            ));
        }
        out
    }
}

/// Per-function lowering state. One instance exists at a time while a
/// function body is lowered; callees get their own instance.
struct FnLowerer<'m, 'a> {
    module: &'m mut Module<'a>,
    name: String,
    sig: Sig,
    /// `alloca` lines, emitted at the top of the entry block.
    allocas: String,
    /// Instructions of the function body.
    body: String,
    next_tmp: usize,
    next_label: usize,
    next_slot: usize,
    scopes: Vec<HashMap<String, Var>>,
    /// (break target, continue target) for each enclosing loop.
    loops: Vec<(String, String)>,
}

impl<'m, 'a> FnLowerer<'m, 'a> {
    fn new(module: &'m mut Module<'a>, name: &str, sig: Sig) -> Self {
        Self {
            module,
            name: name.to_string(),
            sig,
            allocas: String::new(),
            body: String::new(),
            next_tmp: 0,
            next_label: 0,
            next_slot: 0,
            scopes: vec![HashMap::new()],
            loops: Vec::new(),
        }
    }

    fn bind_params(&mut self, decl: &FnDecl) {
        for (index, param) in decl.params.iter().enumerate() {
            let ty = self.sig.params[index];
            let var = self.declare_var(&param.name, ty);
            self.emit(format!("store i64 %arg{}, ptr {}", index, var.slot));
        }
    }

    fn fresh(&mut self) -> String {
        let name = format!("%t{}", self.next_tmp);
        self.next_tmp += 1;
        name
    }

    fn label(&mut self) -> String {
        let name = format!("L{}", self.next_label);
        self.next_label += 1;
        name
    }

    fn emit(&mut self, line: String) {
        self.body.push_str("  ");
        self.body.push_str(&line);
        self.body.push('\n');
    }

    fn label_line(&mut self, label: &str) {
        self.body.push_str(label);
        self.body.push_str(":\n");
    }

    /// Report one loop back-edge to the tiering dispatcher, so a function
    /// called once but looping heavily still becomes hot.
    fn emit_tick(&mut self) {
        if let Some(id) = self.module.function_ids.get(&self.name).copied() {
            self.emit(format!("call void @trc_jit_tick(i64 {})", id.0));
        }
    }

    /// Reserve an `i64` stack slot for a value that must merge across blocks.
    fn alloc_slot(&mut self) -> String {
        let slot = format!("%s{}", self.next_slot);
        self.next_slot += 1;
        self.allocas.push_str(&format!("  {} = alloca i64\n", slot));
        slot
    }

    fn finish(self, terminated: bool) {
        let params = (0..self.sig.params.len())
            .map(|index| format!("i64 %arg{}", index))
            .collect::<Vec<_>>()
            .join(", ");
        let mut out = format!("define i64 @{}({}) {{\nentry:\n", self.module.symbol(&self.name), params);
        out.push_str(&self.allocas);
        out.push_str(&self.body);
        if !terminated {
            out.push_str("  ret i64 0\n");
        }
        out.push_str("}\n");
        self.module.defs.push_str(&out);
        self.module.lowered.insert(self.name.clone());
        self.module.lowering.remove(&self.name);
    }

    /// Lower a block. Returns whether it ended in a terminator (`return`,
    /// `break`, `continue`), in which case the caller must not emit after it.
    fn lower_block(&mut self, block: &Block) -> Result<bool, String> {
        self.scopes.push(HashMap::new());
        let result = self.lower_block_in_scope(block);
        self.scopes.pop();
        result
    }

    fn lower_block_in_scope(&mut self, block: &Block) -> Result<bool, String> {
        let mut terminated = false;
        for stmt in block {
            if terminated {
                break;
            }
            terminated = self.lower_stmt(stmt)?;
        }
        Ok(terminated)
    }

    fn lower_stmt(&mut self, stmt: &Stmt) -> Result<bool, String> {
        match stmt {
            Stmt::Block(block) => self.lower_block(block),
            Stmt::Expr(expr) => {
                self.lower_expr(expr)?;
                Ok(false)
            }
            Stmt::VarDecl(decl) | Stmt::ConstDecl(decl) => {
                let declared = decl.typ.as_ref().map(ty_of).transpose()?;
                let (mut value, mut ty) = match &decl.init {
                    Some(init) => self.lower_expr(init)?,
                    None => ("0".to_string(), declared.unwrap_or(Ty::Int)),
                };
                if let Some(want) = declared {
                    value = self.coerce(value, ty, want)?;
                    ty = want;
                }
                let var = self.declare_var(&decl.name, ty);
                self.emit(format!("store i64 {}, ptr {}", value, var.slot));
                Ok(false)
            }
            Stmt::If(ifs) => self.lower_if(ifs),
            Stmt::While(wh) => self.lower_while(wh),
            Stmt::For(for_stmt) => self.lower_for(for_stmt),
            Stmt::Return(expr) => {
                let (value, ty) = match expr {
                    Some(expr) => self.lower_expr(expr)?,
                    None => ("0".to_string(), Ty::Int),
                };
                let value = self.coerce(value, ty, self.sig.ret)?;
                self.emit(format!("ret i64 {}", value));
                Ok(true)
            }
            Stmt::Break => {
                let target = self
                    .loops
                    .last()
                    .map(|(brk, _)| brk.clone())
                    .ok_or_else(|| "'break' outside a loop".to_string())?;
                self.emit(format!("br label %{}", target));
                Ok(true)
            }
            Stmt::Continue => {
                let target = self
                    .loops
                    .last()
                    .map(|(_, cont)| cont.clone())
                    .ok_or_else(|| "'continue' outside a loop".to_string())?;
                self.emit(format!("br label %{}", target));
                Ok(true)
            }
            other => Err(format!("unsupported statement: {}", stmt_kind(other))),
        }
    }

    fn lower_if(&mut self, ifs: &IfStmt) -> Result<bool, String> {
        let (cond, ty) = self.lower_expr(&ifs.condition)?;
        let condition = self.as_condition(&cond, ty)?;
        let then_label = self.label();
        let else_label = self.label();
        let merge_label = self.label();
        let next = if ifs.else_branch.is_some() { &else_label } else { &merge_label };
        self.emit(format!(
            "br i1 {}, label %{}, label %{}",
            condition, then_label, next
        ));

        self.label_line(&then_label);
        if !self.lower_block(&ifs.then_branch)? {
            self.emit(format!("br label %{}", merge_label));
        }

        if let Some(else_branch) = &ifs.else_branch {
            self.label_line(&else_label);
            if !self.lower_block(else_branch)? {
                self.emit(format!("br label %{}", merge_label));
            }
        }

        self.label_line(&merge_label);
        Ok(false)
    }

    fn lower_while(&mut self, wh: &WhileStmt) -> Result<bool, String> {
        let head_label = self.label();
        let body_label = self.label();
        let exit_label = self.label();

        self.emit(format!("br label %{}", head_label));
        self.label_line(&head_label);
        let (cond, ty) = self.lower_expr(&wh.condition)?;
        let condition = self.as_condition(&cond, ty)?;
        self.emit(format!(
            "br i1 {}, label %{}, label %{}",
            condition, body_label, exit_label
        ));

        self.label_line(&body_label);
        self.loops.push((exit_label.clone(), head_label.clone()));
        let terminated = self.lower_block(&wh.body);
        self.loops.pop();
        if !terminated? {
            self.emit_tick();
            self.emit(format!("br label %{}", head_label));
        }

        self.label_line(&exit_label);
        Ok(false)
    }

    /// `for (x in start..end)` and `for (x in start..=end)` over integers.
    fn lower_for(&mut self, for_stmt: &ForStmt) -> Result<bool, String> {
        let (start, end, inclusive) = match &for_stmt.iterable {
            Expr::Range(start, end, _) => (start, end, false),
            Expr::RangeInclusive(start, end, _) => (start, end, true),
            _ => return Err("for loops are only supported over integer ranges".to_string()),
        };
        let (start_value, start_ty) = self.lower_expr(start)?;
        let (end_value, end_ty) = self.lower_expr(end)?;
        if !matches!(start_ty, Ty::Int | Ty::Long) || !matches!(end_ty, Ty::Int | Ty::Long) {
            return Err("range bounds must be integers".to_string());
        }
        // The loop variable is an `int`, so it wraps at 32 bits like the VM's.
        let start_value = self.coerce(start_value, start_ty, Ty::Int)?;

        let head_label = self.label();
        let body_label = self.label();
        let inc_label = self.label();
        let exit_label = self.label();

        self.scopes.push(HashMap::new());
        let var = self.declare_var(&for_stmt.var, Ty::Int);
        self.emit(format!("store i64 {}, ptr {}", start_value, var.slot));
        self.emit(format!("br label %{}", head_label));

        self.label_line(&head_label);
        let current = self.fresh();
        self.emit(format!("{} = load i64, ptr {}", current, var.slot));
        let cmp = self.fresh();
        let predicate = if inclusive { "sle" } else { "slt" };
        self.emit(format!("{} = icmp {} i64 {}, {}", cmp, predicate, current, end_value));
        self.emit(format!("br i1 {}, label %{}, label %{}", cmp, body_label, exit_label));

        self.label_line(&body_label);
        // `continue` must reach the increment, not the condition, or the loop
        // would repeat the same iteration forever.
        self.loops.push((exit_label.clone(), inc_label.clone()));
        let terminated = self.lower_block(&for_stmt.body);
        self.loops.pop();
        if !terminated? {
            self.emit(format!("br label %{}", inc_label));
        }

        self.label_line(&inc_label);
        let current = self.fresh();
        self.emit(format!("{} = load i64, ptr {}", current, var.slot));
        let next = self.fresh();
        self.emit(format!("{} = add i64 {}, 1", next, current));
        let next = self.normalize_int(&next);
        self.emit(format!("store i64 {}, ptr {}", next, var.slot));
        self.emit_tick();
        self.emit(format!("br label %{}", head_label));

        self.label_line(&exit_label);
        self.scopes.pop();
        Ok(false)
    }

    fn declare_var(&mut self, name: &str, ty: Ty) -> Var {
        let slot = format!("%v{}.{}", self.next_slot, sanitize(name));
        self.next_slot += 1;
        self.allocas.push_str(&format!("  {} = alloca i64\n", slot));
        let var = Var { slot, ty };
        self.scopes
            .last_mut()
            .expect("a scope is always open")
            .insert(name.to_string(), var.clone());
        var
    }

    fn lookup(&self, name: &str) -> Result<Var, String> {
        for scope in self.scopes.iter().rev() {
            if let Some(var) = scope.get(name) {
                return Ok(var.clone());
            }
        }
        Err(format!("unknown variable '{}'", name))
    }

    /// Normalize a value to the `i1` a branch needs.
    fn as_condition(&mut self, value: &str, ty: Ty) -> Result<String, String> {
        match ty {
            Ty::Int | Ty::Long | Ty::Bool => {
                let cond = self.fresh();
                self.emit(format!("{} = icmp ne i64 {}, 0", cond, value));
                Ok(cond)
            }
            Ty::Double => {
                let double = self.coerce_to_double(value.to_string(), ty)?;
                let cond = self.fresh();
                // `une` treats NaN as true, matching Rust's `NaN != 0.0`.
                self.emit(format!("{} = fcmp une double {}, 0.000000e+00", cond, double));
                Ok(cond)
            }
            Ty::Str => Err("string conditions are not supported".to_string()),
        }
    }

    /// Convert an `i64` value to an SSA `double`.
    fn coerce_to_double(&mut self, value: String, ty: Ty) -> Result<String, String> {
        match ty {
            Ty::Double => {
                let double = self.fresh();
                self.emit(format!("{} = bitcast i64 {} to double", double, value));
                Ok(double)
            }
            Ty::Int | Ty::Long | Ty::Bool => {
                let double = self.fresh();
                self.emit(format!("{} = sitofp i64 {} to double", double, value));
                Ok(double)
            }
            Ty::Str => Err("cannot use a string as a number".to_string()),
        }
    }

    /// Adapt a value to an expected type. Only widening conversions exist:
    /// int/bool to double, and no-op when the types already match.
    fn coerce(&mut self, value: String, from: Ty, to: Ty) -> Result<String, String> {
        if from == to {
            return Ok(value);
        }
        match (from, to) {
            (Ty::Int | Ty::Long | Ty::Bool, Ty::Double) => {
                let double = self.coerce_to_double(value, from)?;
                let bits = self.fresh();
                self.emit(format!("{} = bitcast double {} to i64", bits, double));
                Ok(bits)
            }
            // An int is already sign-extended, which is exactly its long value.
            (Ty::Int | Ty::Bool, Ty::Long) => Ok(value),
            // Narrowing a long to int truncates and wraps like the VM's cast.
            (Ty::Long, Ty::Int) => Ok(self.normalize_int(&value)),
            _ => Err(format!("cannot use a {:?} value where {:?} is expected", from, to)),
        }
    }

    /// Force a value into the canonical `int` representation: truncate to i32
    /// and sign-extend back to i64. This makes 32-bit overflow wrap exactly
    /// like the VM's `i32` arithmetic while every value stays an i64.
    fn normalize_int(&mut self, value: &str) -> String {
        let narrow = self.fresh();
        self.emit(format!("{} = trunc i64 {} to i32", narrow, value));
        let wide = self.fresh();
        self.emit(format!("{} = sext i32 {} to i64", wide, narrow));
        wide
    }

    fn lower_expr(&mut self, expr: &Expr) -> Result<(String, Ty), String> {
        match expr {
            Expr::Literal(lit, _) => match lit {
                Literal::Int(n) => {
                    // The VM keeps literals that do not fit i32 as `long`, so
                    // the JIT must not narrow them to 32 bits.
                    if i32::try_from(*n).is_ok() {
                        Ok((n.to_string(), Ty::Int))
                    } else {
                        Ok((n.to_string(), Ty::Long))
                    }
                }
                Literal::Bool(b) => Ok(((if *b { "1" } else { "0" }).to_string(), Ty::Bool)),
                Literal::Float(n) => {
                    let tmp = self.fresh();
                    self.emit(format!("{} = bitcast double 0x{:016X} to i64", tmp, n.to_bits()));
                    Ok((tmp, Ty::Double))
                }
                Literal::String(s) => {
                    let global = self.module.string_global(s);
                    let tmp = self.fresh();
                    self.emit(format!("{} = ptrtoint ptr {} to i64", tmp, global));
                    Ok((tmp, Ty::Str))
                }
                other => Err(format!("unsupported literal: {:?}", other)),
            },
            Expr::Identifier(name, _) => {
                let var = self.lookup(name)?;
                let tmp = self.fresh();
                self.emit(format!("{} = load i64, ptr {}", tmp, var.slot));
                Ok((tmp, var.ty))
            }
            Expr::Binary(left, op, right, _) => self.lower_binary(left, op, right),
            Expr::Unary(op, operand, _) => self.lower_unary(op, operand),
            Expr::Call(callee, args, _, _) => self.lower_call(callee, args),
            Expr::Assign(target, value, _) => {
                let (operand, ty) = self.lower_expr(value)?;
                match &**target {
                    Expr::Identifier(name, _) => {
                        let var = self.lookup(name)?;
                        let operand = self.coerce(operand, ty, var.ty)?;
                        self.emit(format!("store i64 {}, ptr {}", operand, var.slot));
                        Ok((operand, var.ty))
                    }
                    _ => Err("unsupported assignment target".to_string()),
                }
            }
            Expr::Ternary { condition, then_expr, else_expr, .. } => {
                let (cond, cond_ty) = self.lower_expr(condition)?;
                let condition = self.as_condition(&cond, cond_ty)?;
                let then_label = self.label();
                let else_label = self.label();
                let merge_label = self.label();
                let slot = self.alloc_slot();

                self.emit(format!(
                    "br i1 {}, label %{}, label %{}",
                    condition, then_label, else_label
                ));
                self.label_line(&then_label);
                let (then_value, then_ty) = self.lower_expr(then_expr)?;
                self.emit(format!("store i64 {}, ptr {}", then_value, slot));
                self.emit(format!("br label %{}", merge_label));

                self.label_line(&else_label);
                let (else_value, else_ty) = self.lower_expr(else_expr)?;
                if then_ty != else_ty {
                    return Err("ternary branches have different types".to_string());
                }
                self.emit(format!("store i64 {}, ptr {}", else_value, slot));
                self.emit(format!("br label %{}", merge_label));

                self.label_line(&merge_label);
                let result = self.fresh();
                self.emit(format!("{} = load i64, ptr {}", result, slot));
                Ok((result, then_ty))
            }
            other => Err(format!("unsupported expression: {}", expr_kind(other))),
        }
    }

    fn lower_unary(&mut self, op: &UnOp, operand: &Expr) -> Result<(String, Ty), String> {
        let (value, ty) = self.lower_expr(operand)?;
        let tmp = self.fresh();
        match op {
            UnOp::Neg => match ty {
                Ty::Int | Ty::Long => {
                    self.emit(format!("{} = sub i64 0, {}", tmp, value));
                    if ty == Ty::Int {
                        let wrapped = self.normalize_int(&tmp);
                        Ok((wrapped, Ty::Int))
                    } else {
                        Ok((tmp, Ty::Long))
                    }
                }
                Ty::Double => {
                    let double = self.coerce_to_double(value, ty)?;
                    let negated = self.fresh();
                    self.emit(format!("{} = fneg double {}", negated, double));
                    self.emit(format!("{} = bitcast double {} to i64", tmp, negated));
                    Ok((tmp, Ty::Double))
                }
                _ => Err("unary '-' is only supported on numbers".to_string()),
            },
            UnOp::BitNot => match ty {
                Ty::Int | Ty::Long => {
                    self.emit(format!("{} = xor i64 {}, -1", tmp, value));
                    if ty == Ty::Int {
                        let wrapped = self.normalize_int(&tmp);
                        Ok((wrapped, Ty::Int))
                    } else {
                        Ok((tmp, Ty::Long))
                    }
                }
                _ => Err("unary '~' is only supported on integers".to_string()),
            },
            UnOp::Not => {
                let cond = self.as_condition(&value, ty)?;
                let inverted = self.fresh();
                self.emit(format!("{} = xor i1 {}, true", inverted, cond));
                self.emit(format!("{} = zext i1 {} to i64", tmp, inverted));
                Ok((tmp, Ty::Bool))
            }
        }
    }

    fn lower_call(&mut self, callee: &Expr, args: &[Expr]) -> Result<(String, Ty), String> {
        if is_io_println(callee) {
            return self.lower_println(args);
        }
        if let Expr::Identifier(name, _) = callee {
            if self.module.has_function(name) {
                return self.lower_user_call(name, args);
            }
        }
        Err(format!("unsupported call: {}", callee_kind(callee)))
    }

    fn lower_println(&mut self, args: &[Expr]) -> Result<(String, Ty), String> {
        if args.len() > 1 {
            return Err("io::println with more than one argument".to_string());
        }
        match args.first() {
            None => {
                let global = self.module.string_global("");
                let ptr = self.fresh();
                self.emit(format!("{} = ptrtoint ptr {} to i64", ptr, global));
                self.emit(format!("call void @trc_jit_print_str(i64 {})", ptr));
            }
            Some(arg) => {
                let (value, ty) = self.lower_expr(arg)?;
                let helper = match ty {
                    Ty::Int | Ty::Long => "trc_jit_print_int",
                    Ty::Bool => "trc_jit_print_bool",
                    Ty::Double => "trc_jit_print_double",
                    Ty::Str => "trc_jit_print_str",
                };
                self.emit(format!("call void @{}(i64 {})", helper, value));
            }
        }
        Ok(("0".to_string(), Ty::Int))
    }

    fn lower_user_call(&mut self, name: &str, args: &[Expr]) -> Result<(String, Ty), String> {
        let sig = self.module.signature(name)?;
        if sig.params.len() != args.len() {
            return Err(format!(
                "function '{}' expects {} arguments, got {}",
                name,
                sig.params.len(),
                args.len()
            ));
        }
        let mut values = Vec::with_capacity(args.len());
        for (arg, want) in args.iter().zip(&sig.params) {
            let (value, ty) = self.lower_expr(arg)?;
            values.push(self.coerce(value, ty, *want)?);
        }
        // Emit the callee's definition if this is its first call. Recursion is
        // safe: a function already being lowered is only referenced, not
        // re-lowered. A tier module lowers one function only, so its callees
        // stay external and are reached through the dispatcher.
        if !self.module.standalone {
            self.module.lower_function(name)?;
        }
        *self.module.call_counts.entry(name.to_string()).or_insert(0) += 1;
        let id = self
            .module
            .function_ids
            .get(name)
            .copied()
            .ok_or_else(|| format!("unknown function '{}'", name))?;
        let tmp = self.fresh();
        let arg_list = values
            .iter()
            .map(|value| format!("i64 {}", value))
            .collect::<Vec<_>>()
            .join(", ");
        if sig.params.len() <= MAX_DISPATCH_ARGS {
            let args = if arg_list.is_empty() {
                format!("i64 {}", id.0)
            } else {
                format!("i64 {}, {}", id.0, arg_list)
            };
            self.emit(format!(
                "{} = call i64 @trc_jit_dispatch_{}({})",
                tmp,
                sig.params.len(),
                args
            ));
        } else {
            // Very wide signatures have no dispatcher helper; call directly.
            // shortcut: these calls bypass tiering, and a tier module cannot
            // link them (it does not lower callees); upgrade by generating
            // dispatchers for wider arities if such functions become common.
            self.emit(format!("{} = call i64 @{}({})", tmp, self.module.symbol(name), arg_list));
        }
        Ok((tmp, sig.ret))
    }

    fn lower_binary(
        &mut self,
        left: &Expr,
        op: &Operator,
        right: &Expr,
    ) -> Result<(String, Ty), String> {
        // Logical operators short-circuit, so the right operand is lowered
        // inside its own block instead of eagerly.
        if matches!(op, Operator::And | Operator::Or) {
            return self.lower_logical(left, op, right);
        }
        let (lhs, lhs_ty) = self.lower_expr(left)?;
        let (rhs, rhs_ty) = self.lower_expr(right)?;

        if lhs_ty == Ty::Str || rhs_ty == Ty::Str {
            return self.lower_string_binary(lhs, lhs_ty, op, rhs, rhs_ty);
        }
        if lhs_ty == Ty::Double || rhs_ty == Ty::Double {
            return self.lower_float_binary(lhs, lhs_ty, op, rhs, rhs_ty);
        }
        self.lower_integer_binary(lhs, lhs_ty, op, rhs, rhs_ty)
    }

    fn lower_string_binary(
        &mut self,
        lhs: String,
        lhs_ty: Ty,
        op: &Operator,
        rhs: String,
        rhs_ty: Ty,
    ) -> Result<(String, Ty), String> {
        if lhs_ty != Ty::Str || rhs_ty != Ty::Str {
            return Err(
                "mixing strings with other types in a binary expression is not supported"
                    .to_string(),
            );
        }
        match op {
            Operator::Add => {
                let tmp = self.fresh();
                self.emit(format!(
                    "{} = call i64 @trc_jit_str_concat(i64 {}, i64 {})",
                    tmp, lhs, rhs
                ));
                Ok((tmp, Ty::Str))
            }
            Operator::Eq | Operator::Ne => {
                let equal = self.fresh();
                self.emit(format!(
                    "{} = call i64 @trc_jit_str_eq(i64 {}, i64 {})",
                    equal, lhs, rhs
                ));
                if matches!(op, Operator::Ne) {
                    let tmp = self.fresh();
                    self.emit(format!("{} = xor i64 {}, 1", tmp, equal));
                    Ok((tmp, Ty::Bool))
                } else {
                    Ok((equal, Ty::Bool))
                }
            }
            _ => Err("this operator is not supported on strings".to_string()),
        }
    }

    fn lower_float_binary(
        &mut self,
        lhs: String,
        lhs_ty: Ty,
        op: &Operator,
        rhs: String,
        rhs_ty: Ty,
    ) -> Result<(String, Ty), String> {
        let a = self.coerce_to_double(lhs, lhs_ty)?;
        let b = self.coerce_to_double(rhs, rhs_ty)?;
        match op {
            Operator::Add | Operator::Sub | Operator::Mul | Operator::Div | Operator::Mod => {
                let opcode = match op {
                    Operator::Add => "fadd",
                    Operator::Sub => "fsub",
                    Operator::Mul => "fmul",
                    Operator::Div => "fdiv",
                    _ => "frem",
                };
                let result = self.fresh();
                self.emit(format!("{} = {} double {}, {}", result, opcode, a, b));
                let bits = self.fresh();
                self.emit(format!("{} = bitcast double {} to i64", bits, result));
                Ok((bits, Ty::Double))
            }
            Operator::Eq | Operator::Ne | Operator::Lt | Operator::Gt | Operator::Le
            | Operator::Ge => {
                let predicate = match op {
                    Operator::Eq => "oeq",
                    // `une` is true for NaN, matching Rust's `!=`.
                    Operator::Ne => "une",
                    Operator::Lt => "olt",
                    Operator::Gt => "ogt",
                    Operator::Le => "ole",
                    _ => "oge",
                };
                let cmp = self.fresh();
                self.emit(format!("{} = fcmp {} double {}, {}", cmp, predicate, a, b));
                let extended = self.fresh();
                self.emit(format!("{} = zext i1 {} to i64", extended, cmp));
                Ok((extended, Ty::Bool))
            }
            _ => Err("this operator is not supported on floating-point values".to_string()),
        }
    }

    fn lower_integer_binary(
        &mut self,
        lhs: String,
        lhs_ty: Ty,
        op: &Operator,
        rhs: String,
        rhs_ty: Ty,
    ) -> Result<(String, Ty), String> {
        // A 64-bit operand keeps the whole operation at 64 bits (as the VM
        // promotes int to long); otherwise the result is a 32-bit int and is
        // wrapped back into range like the VM's i32 arithmetic.
        let wide = lhs_ty == Ty::Long || rhs_ty == Ty::Long;
        let result_ty = if wide { Ty::Long } else { Ty::Int };
        match op {
            Operator::Eq | Operator::Ne | Operator::Lt | Operator::Gt | Operator::Le
            | Operator::Ge => {
                // Narrow values are sign-extended from i32 and wide ones are
                // real i64, so a signed i64 compare is exactly the VM's signed
                // compare at the operand width - including across the wrap
                // boundary.
                let predicate = match op {
                    Operator::Eq => "eq",
                    Operator::Ne => "ne",
                    Operator::Lt => "slt",
                    Operator::Gt => "sgt",
                    Operator::Le => "sle",
                    _ => "sge",
                };
                let cmp = self.fresh();
                self.emit(format!("{} = icmp {} i64 {}, {}", cmp, predicate, lhs, rhs));
                let extended = self.fresh();
                self.emit(format!("{} = zext i1 {} to i64", extended, cmp));
                Ok((extended, Ty::Bool))
            }
            Operator::BitShl | Operator::BitShr | Operator::BitUshr => {
                self.lower_shift(lhs, rhs, wide, op)
            }
            Operator::Add | Operator::Sub | Operator::Mul | Operator::Div | Operator::Mod
            | Operator::BitAnd | Operator::BitOr | Operator::BitXor => {
                let tmp = self.fresh();
                let instruction = match op {
                    Operator::Add => format!("{} = add i64 {}, {}", tmp, lhs, rhs),
                    Operator::Sub => format!("{} = sub i64 {}, {}", tmp, lhs, rhs),
                    Operator::Mul => format!("{} = mul i64 {}, {}", tmp, lhs, rhs),
                    Operator::Div => format!("{} = sdiv i64 {}, {}", tmp, lhs, rhs),
                    Operator::Mod => format!("{} = srem i64 {}, {}", tmp, lhs, rhs),
                    Operator::BitAnd => format!("{} = and i64 {}, {}", tmp, lhs, rhs),
                    Operator::BitOr => format!("{} = or i64 {}, {}", tmp, lhs, rhs),
                    _ => format!("{} = xor i64 {}, {}", tmp, lhs, rhs),
                };
                self.emit(instruction);
                let value = if wide { tmp } else { self.normalize_int(&tmp) };
                Ok((value, result_ty))
            }
            Operator::And | Operator::Or => unreachable!("handled by lower_logical"),
        }
    }

    /// Shifts. The VM masks the count by the operand width (`wrapping_shl`
    /// on i32/i64), so the JIT masks too, and does 32-bit shifts on i32 so a
    /// logical right shift matches `(x as u32) >> y`.
    fn lower_shift(
        &mut self,
        lhs: String,
        rhs: String,
        wide: bool,
        op: &Operator,
    ) -> Result<(String, Ty), String> {
        if wide {
            let count = self.fresh();
            self.emit(format!("{} = and i64 {}, 63", count, rhs));
            let tmp = self.fresh();
            let opcode = match op {
                Operator::BitShl => "shl",
                Operator::BitShr => "ashr",
                _ => "lshr",
            };
            self.emit(format!("{} = {} i64 {}, {}", tmp, opcode, lhs, count));
            return Ok((tmp, Ty::Long));
        }
        let value = self.fresh();
        self.emit(format!("{} = trunc i64 {} to i32", value, lhs));
        let masked = self.fresh();
        self.emit(format!("{} = and i64 {}, 31", masked, rhs));
        let count = self.fresh();
        self.emit(format!("{} = trunc i64 {} to i32", count, masked));
        let shifted = self.fresh();
        let opcode = match op {
            Operator::BitShl => "shl",
            Operator::BitShr => "ashr",
            _ => "lshr",
        };
        self.emit(format!("{} = {} i32 {}, {}", shifted, opcode, value, count));
        let result = self.fresh();
        self.emit(format!("{} = sext i32 {} to i64", result, shifted));
        Ok((result, Ty::Int))
    }

    /// Short-circuiting `&&` / `||` without phi nodes: the taken branch stores
    /// its value in a slot that the merge block loads.
    fn lower_logical(
        &mut self,
        left: &Expr,
        op: &Operator,
        right: &Expr,
    ) -> Result<(String, Ty), String> {
        let (lhs, lhs_ty) = self.lower_expr(left)?;
        let lhs_cond = self.as_condition(&lhs, lhs_ty)?;
        let slot = self.alloc_slot();
        let rhs_label = self.label();
        let short_label = self.label();
        let merge_label = self.label();
        let is_and = matches!(op, Operator::And);
        let (true_target, false_target) = if is_and {
            (&rhs_label, &short_label)
        } else {
            (&short_label, &rhs_label)
        };
        self.emit(format!(
            "br i1 {}, label %{}, label %{}",
            lhs_cond, true_target, false_target
        ));

        self.label_line(&short_label);
        let short_value = if is_and { "0" } else { "1" };
        self.emit(format!("store i64 {}, ptr {}", short_value, slot));
        self.emit(format!("br label %{}", merge_label));

        self.label_line(&rhs_label);
        let (rhs, rhs_ty) = self.lower_expr(right)?;
        let rhs_cond = self.as_condition(&rhs, rhs_ty)?;
        let rhs_value = self.fresh();
        self.emit(format!("{} = zext i1 {} to i64", rhs_value, rhs_cond));
        self.emit(format!("store i64 {}, ptr {}", rhs_value, slot));
        self.emit(format!("br label %{}", merge_label));

        self.label_line(&merge_label);
        let result = self.fresh();
        self.emit(format!("{} = load i64, ptr {}", result, slot));
        Ok((result, Ty::Bool))
    }
}

fn is_io_println(callee: &Expr) -> bool {
    match callee {
        Expr::Identifier(name, _) => name == "println",
        Expr::MemberAccess(base, name, _) => {
            name == "println" && matches!(&**base, Expr::Identifier(module, _) if module == "io")
        }
        _ => false,
    }
}

fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' })
        .collect()
}

fn callee_kind(callee: &Expr) -> String {
    match callee {
        Expr::Identifier(name, _) => name.clone(),
        Expr::MemberAccess(base, name, _) => format!("{}.{}", expr_kind(base), name),
        other => expr_kind(other).to_string(),
    }
}

fn stmt_kind(stmt: &Stmt) -> &'static str {
    match stmt {
        Stmt::Block(_) => "block",
        Stmt::Expr(_) => "expression",
        Stmt::If(_) => "if",
        Stmt::While(_) => "while",
        Stmt::DoWhile(_) => "do-while",
        Stmt::WhileLet(_) => "while-let",
        Stmt::For(_) => "for",
        Stmt::CFor(_) => "c-style for",
        Stmt::Return(_) => "return",
        Stmt::Break => "break",
        Stmt::Continue => "continue",
        Stmt::Switch(_) => "switch",
        Stmt::With(_) => "with",
        Stmt::VarDecl(_) => "variable declaration",
        Stmt::ConstDecl(_) => "constant declaration",
        Stmt::TupleDestructure { .. } => "tuple destructuring",
        Stmt::Throw(..) => "throw",
        Stmt::TryCatch { .. } => "try/catch",
    }
}

fn expr_kind(expr: &Expr) -> &'static str {
    match expr {
        Expr::Literal(..) => "literal",
        Expr::Identifier(..) => "identifier",
        Expr::Binary(..) => "binary expression",
        Expr::Unary(..) => "unary expression",
        Expr::Call(..) => "call",
        Expr::MemberAccess(..) => "member access",
        Expr::Index(..) => "index",
        Expr::New(..) => "object construction",
        Expr::This(..) => "this",
        Expr::Super(..) => "super",
        Expr::OwnedDeref(..) => "owned dereference",
        Expr::OwnedBox(..) => "owned box",
        Expr::RegionAlloc(..) => "region allocation",
        Expr::RefExpr(..) => "reference",
        Expr::UnsafeBlock(..) => "unsafe block",
        Expr::RegionBlock(..) => "region block",
        Expr::ErrorPropagation(..) => "error propagation",
        Expr::Cast(..) => "cast",
        Expr::Is(..) => "type check",
        Expr::StaticCall { .. } => "static call",
        Expr::Assign(..) => "assignment",
        Expr::Ternary { .. } => "ternary",
        Expr::Range(..) => "range",
        Expr::RangeInclusive(..) => "inclusive range",
        Expr::Unit(..) => "unit",
        Expr::Tuple(..) => "tuple",
        Expr::Closure { .. } => "closure",
        _ => "unsupported expression",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyzer;
    use crate::lexer;
    use crate::parser;

    fn lower(source: &str) -> Result<String, String> {
        let tokens = lexer::tokenize(source).map_err(|e| e.to_string())?;
        let ast = parser::parse(tokens).map_err(|e| e.to_string())?;
        let typed = analyzer::analyze(&ast).map_err(|errs| errs.join("\n"))?;
        lower_program(&typed)
    }

    fn call_counts(source: &str) -> HashMap<String, u64> {
        let tokens = lexer::tokenize(source).expect("tokens");
        let ast = parser::parse(tokens).expect("parse");
        let typed = analyzer::analyze(&ast).expect("analyze");
        let mut module = Module::new(&typed);
        module.lower_function("main").expect("lower main");
        module.call_counts
    }

    #[test]
    fn lowers_arithmetic_and_printing_to_ir() {
        let ir = lower(
            "public fn main(): void {\n\
             io::println(\"hello\");\n\
             let x = 2 + 3 * 4;\n\
             io::println(x);\n\
             }",
        )
        .expect("supported program should lower");
        assert!(ir.contains("define i64 @main_jit_entry()"));
        assert!(ir.contains("define i64 @tfn_main()"));
        assert!(ir.contains("call void @trc_jit_print_str(i64"));
        assert!(ir.contains("call void @trc_jit_print_int(i64"));
        assert!(ir.contains("mul i64"));
        assert!(ir.contains("add i64"));
    }

    #[test]
    fn lowers_loops_without_phi_nodes() {
        let ir = lower(
            "public fn main(): void {\n\
             var i: int = 0;\n\
             while (i < 3) {\n\
             io::println(i);\n\
             i = i + 1;\n\
             }\n\
             }",
        )
        .expect("loop should lower");
        assert!(ir.contains("icmp slt i64"));
        assert!(ir.contains("br i1"));
        assert!(ir.contains("alloca i64"));
    }

    #[test]
    fn lowers_calls_to_user_functions_including_recursion() {
        let ir = lower(
            "public fn fib(n: int): int {\n\
             if (n < 2) { return n; }\n\
             return fib(n - 1) + fib(n - 2);\n\
             }\n\
             public fn main(): void { io::println(fib(10)); }",
        )
        .expect("calls should lower");
        assert_eq!(ir.matches("define i64 @tfn_fib(").count(), 1);
        assert!(ir.contains("call i64 @trc_jit_dispatch_1(i64"));
        assert!(ir.contains("define i64 @fn_entry_"));
    }

    #[test]
    fn lowers_double_arithmetic_with_bitcast_storage() {
        let ir = lower(
            "public fn main(): void {\n\
             let x = 1.5;\n\
             io::println(x * 2.0);\n\
             }",
        )
        .expect("doubles should lower");
        assert!(ir.contains("fmul double"));
        assert!(ir.contains("bitcast i64"));
        assert!(ir.contains("bitcast double"));
        assert!(ir.contains("call void @trc_jit_print_double(i64"));
    }

    #[test]
    fn lowers_for_loops_over_ranges() {
        let ir = lower(
            "public fn main(): void {\n\
             var total: int = 0;\n\
             for (i in 0..5) { total = total + i; }\n\
             io::println(total);\n\
             }",
        )
        .expect("for range should lower");
        assert!(ir.contains("icmp slt i64"));
        assert!(ir.contains("add i64"));
    }

    #[test]
    fn lowers_string_equality_and_concatenation() {
        let ir = lower(
            "public fn main(): void {\n\
             let a = \"hello\";\n\
             io::println(a + \" world\");\n\
             io::println(a == \"hello\");\n\
             }",
        )
        .expect("strings should lower");
        assert!(ir.contains("call i64 @trc_jit_str_concat(i64"));
        assert!(ir.contains("call i64 @trc_jit_str_eq(i64"));
    }

    #[test]
    fn a_called_function_is_lowered_once_and_reused() {
        let counts = call_counts(
            "public fn twice(x: int): int { return x * 2; }\n\
             public fn main(): void {\n\
             io::println(twice(1));\n\
             io::println(twice(2));\n\
             io::println(twice(3));\n\
             }",
        );
        assert_eq!(counts.get("twice"), Some(&3));
    }

    #[test]
    fn unsupported_constructs_are_rejected_with_a_reason() {
        let err = lower(
            "public fn main(): void {\n\
             var i: int = 0;\n\
             do { i = i + 1; } while (i < 3);\n\
             }",
        )
        .expect_err("do-while is outside the subset");
        assert!(err.contains("unsupported statement"), "unexpected error: {}", err);
    }

    #[test]
    fn escaped_strings_are_encoded_for_ir() {
        let program = Program { imports: vec![], declarations: vec![] };
        let mut module = Module::new(&program);
        let name = module.string_global("a\"b\\c\n");
        assert_eq!(name, "@.str.0");
        assert!(module.strings.contains("c\"a\\22b\\5Cc\\0A\\00\""));
    }
}

