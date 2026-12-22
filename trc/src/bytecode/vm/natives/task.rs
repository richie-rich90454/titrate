// Titrate Alpha 0.2 – bytecode virtual machine: isolated task natives
// Precision in every step – richie-rich90454, 2026
//
// An isolated task runs its function in a fresh `Vm` on its own OS thread.
// The program code is shared read-only through `Arc<SharedProgram>`; nothing
// from the spawning VM (heap, globals, stack, open handles) crosses the thread
// boundary. Only `SendValue`s may be passed in or returned.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, LazyLock, Mutex as StdMutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use crate::bytecode::chunk::Chunk;
use crate::bytecode::frame::{ClassDef, EnumDef, FieldDef, FunctionDef, VariantDef};
use crate::bytecode::value::Value;
use crate::runtime_policy::RuntimePolicy;

use super::super::Vm;

// ---------------------------------------------------------------------------
// Send-only boundary type
// ---------------------------------------------------------------------------

/// A value that may cross a task boundary. Primitives, strings, and
/// arrays/tuples/results built from them are allowed; everything backed by
/// `Rc` shared state (class instances, closures, open handles) is rejected.
#[derive(Clone, Debug)]
pub enum SendValue {
    Null,
    Bool(bool),
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Vast(i128),
    Uvast(u128),
    Float(f32),
    Double(f64),
    Half(f32),
    Quad(f64),
    Char(char),
    String(String),
    Array(Vec<SendValue>),
    Tuple(Vec<SendValue>),
    ResultOk(Box<SendValue>),
    ResultErr(Box<SendValue>),
}

fn value_kind(value: &Value) -> &'static str {
    match value {
        Value::Void => "Void",
        Value::Null => "Null",
        Value::Moved => "Moved",
        Value::Bool(_) => "Bool",
        Value::Byte(_) => "Byte",
        Value::Short(_) => "Short",
        Value::Int(_) => "Int",
        Value::Long(_) => "Long",
        Value::Vast(_) => "Vast",
        Value::Uvast(_) => "Uvast",
        Value::Float(_) => "Float",
        Value::Double(_) => "Double",
        Value::Half(_) => "Half",
        Value::Quad(_) => "Quad",
        Value::Char(_) => "Char",
        Value::String(_) => "String",
        Value::ClassInstance { .. } => "class instance",
        Value::EnumInstance { .. } => "enum instance",
        Value::Array { .. } => "Array",
        Value::Tuple { .. } => "Tuple",
        Value::Owned(_) => "Owned",
        Value::Ref(_) => "reference",
        Value::RawPtr(_) => "raw pointer",
        Value::Function(_) => "function",
        Value::NativeFn(_) => "native function",
        Value::ResultOk(_) => "Result.Ok",
        Value::ResultErr(_) => "Result.Err",
        Value::EnumVariant { .. } => "enum variant",
        Value::FileHandle(_) => "file handle",
        Value::Socket(_) => "socket",
        Value::Listener(_) => "listener",
        Value::Closure { .. } => "closure",
        Value::Cell(_) => "captured cell",
    }
}

/// Convert a VM value into the Send-only boundary representation.
pub fn to_send_value(value: &Value) -> Result<SendValue, String> {
    Ok(match value {
        Value::Null | Value::Void => SendValue::Null,
        Value::Bool(v) => SendValue::Bool(*v),
        Value::Byte(v) => SendValue::Byte(*v),
        Value::Short(v) => SendValue::Short(*v),
        Value::Int(v) => SendValue::Int(*v),
        Value::Long(v) => SendValue::Long(*v),
        Value::Vast(v) => SendValue::Vast(*v),
        Value::Uvast(v) => SendValue::Uvast(*v),
        Value::Float(v) => SendValue::Float(*v),
        Value::Double(v) => SendValue::Double(*v),
        Value::Half(v) => SendValue::Half(*v),
        Value::Quad(v) => SendValue::Quad(*v),
        Value::Char(v) => SendValue::Char(*v),
        Value::String(s) => SendValue::String((**s).clone()),
        Value::Array { elements } => SendValue::Array(
            elements
                .iter()
                .map(to_send_value)
                .collect::<Result<_, _>>()?,
        ),
        Value::Tuple { elements } => SendValue::Tuple(
            elements
                .iter()
                .map(to_send_value)
                .collect::<Result<_, _>>()?,
        ),
        Value::ResultOk(inner) => SendValue::ResultOk(Box::new(to_send_value(inner)?)),
        Value::ResultErr(inner) => SendValue::ResultErr(Box::new(to_send_value(inner)?)),
        Value::Owned(inner) => to_send_value(inner)?,
        other => {
            return Err(format!(
                "{} is not Send-safe: only primitives, strings, arrays, tuples and results can cross a task boundary",
                value_kind(other)
            ))
        }
    })
}

/// Rebuild a VM value from a Send-only boundary value.
pub fn from_send_value(value: &SendValue) -> Value {
    match value {
        SendValue::Null => Value::Null,
        SendValue::Bool(v) => Value::Bool(*v),
        SendValue::Byte(v) => Value::Byte(*v),
        SendValue::Short(v) => Value::Short(*v),
        SendValue::Int(v) => Value::Int(*v),
        SendValue::Long(v) => Value::Long(*v),
        SendValue::Vast(v) => Value::Vast(*v),
        SendValue::Uvast(v) => Value::Uvast(*v),
        SendValue::Float(v) => Value::Float(*v),
        SendValue::Double(v) => Value::Double(*v),
        SendValue::Half(v) => Value::Half(*v),
        SendValue::Quad(v) => Value::Quad(*v),
        SendValue::Char(v) => Value::Char(*v),
        SendValue::String(v) => Value::String(Rc::new(v.clone())),
        SendValue::Array(elements) => Value::Array {
            elements: elements.iter().map(from_send_value).collect(),
        },
        SendValue::Tuple(elements) => Value::Tuple {
            elements: elements.iter().map(from_send_value).collect(),
        },
        SendValue::ResultOk(inner) => Value::ResultOk(Box::new(from_send_value(inner))),
        SendValue::ResultErr(inner) => Value::ResultErr(Box::new(from_send_value(inner))),
    }
}

// ---------------------------------------------------------------------------
// Shared, immutable program code
// ---------------------------------------------------------------------------

/// A `FunctionDef` in a Send-shareable form (the original is not `Clone`).
#[derive(Clone)]
pub(crate) struct SharedFunction {
    name: String,
    arity: usize,
    chunk: Chunk,
    is_method: bool,
    is_constructor: bool,
    local_count: usize,
    param_types: Vec<String>,
}

impl SharedFunction {
    fn capture(def: &FunctionDef) -> Self {
        Self {
            name: def.name.clone(),
            arity: def.arity,
            chunk: def.chunk.clone(),
            is_method: def.is_method,
            is_constructor: def.is_constructor,
            local_count: def.local_count,
            param_types: def.param_types.clone(),
        }
    }

    fn to_function_def(&self) -> FunctionDef {
        FunctionDef {
            name: self.name.clone(),
            arity: self.arity,
            chunk: self.chunk.clone(),
            is_method: self.is_method,
            is_constructor: self.is_constructor,
            local_count: self.local_count,
            param_types: self.param_types.clone(),
        }
    }
}

#[derive(Clone)]
struct SharedClass {
    name: String,
    parent: Option<u16>,
    fields: Vec<(String, bool)>,
    methods: HashMap<String, Vec<u16>>,
    constructor: Option<u16>,
    field_inits: Vec<(String, Chunk)>,
    interfaces: Vec<String>,
}

impl SharedClass {
    fn capture(def: &ClassDef) -> Self {
        Self {
            name: def.name.clone(),
            parent: def.parent,
            fields: def.fields.iter().map(|f| (f.name.clone(), f.has_init)).collect(),
            methods: def.methods.clone(),
            constructor: def.constructor,
            field_inits: def.field_inits.clone(),
            interfaces: def.interfaces.clone(),
        }
    }

    fn to_class_def(&self) -> ClassDef {
        ClassDef {
            name: self.name.clone(),
            parent: self.parent,
            fields: self
                .fields
                .iter()
                .map(|(name, has_init)| FieldDef {
                    name: name.clone(),
                    has_init: *has_init,
                })
                .collect(),
            methods: self.methods.clone(),
            constructor: self.constructor,
            field_inits: self.field_inits.clone(),
            interfaces: self.interfaces.clone(),
        }
    }
}

#[derive(Clone)]
struct SharedEnum {
    name: String,
    variants: Vec<(String, usize)>,
}

impl SharedEnum {
    fn capture(def: &EnumDef) -> Self {
        Self {
            name: def.name.clone(),
            variants: def
                .variants
                .iter()
                .map(|v| (v.name.clone(), v.field_count))
                .collect(),
        }
    }

    fn to_enum_def(&self) -> EnumDef {
        EnumDef {
            name: self.name.clone(),
            variants: self
                .variants
                .iter()
                .map(|(name, field_count)| VariantDef {
                    name: name.clone(),
                    field_count: *field_count,
                })
                .collect(),
        }
    }
}

/// Immutable program code shared by every task spawned from the same program.
pub(crate) struct SharedProgram {
    functions: Vec<SharedFunction>,
    classes: Vec<SharedClass>,
    enums: Vec<SharedEnum>,
    native_names: Vec<String>,
    global_count: usize,
}

impl SharedProgram {
    /// Number of functions in the shared program.
    pub(crate) fn function_count(&self) -> usize {
        self.functions.len()
    }

    /// Index of the first function with this name.
    #[allow(dead_code)] // used by the thread registry tests
    pub(crate) fn function_index(&self, name: &str) -> Option<usize> {
        self.functions.iter().position(|f| f.name == name)
    }
}

thread_local! {
    /// Program code of the VM running on this thread, installed by
    /// `Vm::load_program` (and by a task's worker before it runs).
    static CURRENT_PROGRAM: RefCell<Option<Arc<SharedProgram>>> = const { RefCell::new(None) };
}

/// Snapshot the loaded program so `Task_spawn` can rebuild it in a new thread.
pub(crate) fn publish_program(
    functions: &[FunctionDef],
    classes: &[ClassDef],
    enums: &[EnumDef],
    native_names: &[String],
    global_count: usize,
) {
    let program = SharedProgram {
        functions: functions.iter().map(SharedFunction::capture).collect(),
        classes: classes.iter().map(SharedClass::capture).collect(),
        enums: enums.iter().map(SharedEnum::capture).collect(),
        native_names: native_names.to_vec(),
        global_count,
    };
    CURRENT_PROGRAM.with(|slot| *slot.borrow_mut() = Some(Arc::new(program)));
}

pub(crate) fn current_program() -> Option<Arc<SharedProgram>> {
    CURRENT_PROGRAM.with(|slot| slot.borrow().clone())
}

pub(crate) fn install_program(program: Arc<SharedProgram>) {
    CURRENT_PROGRAM.with(|slot| *slot.borrow_mut() = Some(program));
}

/// Build a fresh Vm in this thread from shared program code. The Vm (and all
/// its `Rc` state) is created here and never crosses a thread boundary.
pub(crate) fn build_vm(program: &SharedProgram) -> Vm {
    let mut vm = Vm::new();
    vm.functions = program.functions.iter().map(SharedFunction::to_function_def).collect();
    vm.classes = program.classes.iter().map(SharedClass::to_class_def).collect();
    vm.enums = program.enums.iter().map(SharedEnum::to_enum_def).collect();
    vm.globals = vec![Value::Null; program.global_count];
    // Re-create the native bindings the program was compiled against.
    for name in &program.native_names {
        if !vm.native_names.contains_key(name) {
            if let Some(func) = super::lookup_builtin_native(name) {
                vm.register_native(name, func);
            }
        }
    }
    vm
}

/// Run `func_idx` with `args` to completion on `vm`, mirroring `Vm::run`'s
/// error and exception handling. Returns the function's return value.
pub(crate) fn run_function(vm: &mut Vm, func_idx: usize, args: &[Value]) -> Result<Value, String> {
    if func_idx >= vm.functions.len() {
        return Err(format!("task function index {} out of range", func_idx));
    }
    for arg in args {
        vm.stack.push(arg.clone());
    }
    vm.call_function(func_idx as u16, args.len() as u8)?;
    drive_frames(vm)
}

/// Run a closure with its captured upvalues on `vm`. The upvalues are rebuilt
/// in this thread from Send-safe copies, so the closure's cells are private to
/// the task and mutations do not reach the caller.
pub(crate) fn run_closure(
    vm: &mut Vm,
    func_idx: usize,
    upvalues: Vec<Rc<RefCell<Value>>>,
    args: &[Value],
) -> Result<Value, String> {
    if func_idx >= vm.functions.len() {
        return Err(format!("task function index {} out of range", func_idx));
    }
    vm.stack.push(Value::Closure { func_idx, upvalues: Box::new(upvalues) });
    for arg in args {
        vm.stack.push(arg.clone());
    }
    vm.call_closure_from_stack(args.len() as u8)?;
    drive_frames(vm)
}

/// Step `vm` until the current call stack unwinds, handling exceptions the
/// same way `Vm::run` does. Returns the value left on top of the stack.
fn drive_frames(vm: &mut Vm) -> Result<Value, String> {
    while !vm.frames.is_empty() {
        if let Err(e) = vm.step() {
            if let Some(fatal) = vm.fatal_error.take() {
                return Err(fatal);
            }
            vm.pop_stale_handlers();
            if let Some(handler) = vm.exception_handlers.last().cloned() {
                while vm.frames.len() > handler.frame_depth {
                    vm.frames.pop();
                }
                if vm.frames.is_empty() {
                    return Err(e);
                }
                while vm.stack.len() > handler.stack_depth {
                    vm.stack.pop();
                }
                vm.stack.push(Value::String(Rc::new(e)));
                if let Some(frame) = vm.frames.last_mut() {
                    frame.ip = handler.catch_ip;
                }
                vm.exception_handlers.pop();
            } else {
                return Err(e);
            }
        }
        if let Some(fatal) = vm.fatal_error.take() {
            return Err(fatal);
        }
    }

    Ok(vm.stack.pop().unwrap_or(Value::Null))
}

// ---------------------------------------------------------------------------
// Caller policy snapshot
// ---------------------------------------------------------------------------

/// Send-only view of the spawning VM's runtime policy, captured on the spawning
/// thread and rebuilt into a full `RuntimePolicy` inside the task's VM.
///
/// The native ABI only exposes the policy state that `Vm::set_policy` publishes
/// to the natives module (sandbox root, allocation budget, wall deadline), so
/// these are what crosses the thread boundary. A `Some` sandbox root means the
/// caller is untrusted: `RuntimePolicy` has no other way to produce one.
/// shortcut: step/output/call-depth budgets fall back to the untrusted defaults,
//  so a caller-tightened budget is not inherited exactly; upgrade by passing the
//  whole policy through the native context (see vm/mod.rs `set_policy`).
#[derive(Clone)]
pub(crate) struct PolicySnapshot {
    sandbox_root: Option<PathBuf>,
    allocation_budget: usize,
    wall_deadline: Option<Instant>,
}

impl PolicySnapshot {
    pub(crate) fn capture() -> Self {
        Self {
            sandbox_root: super::SANDBOX_ROOT.with(|root| root.borrow().clone()),
            allocation_budget: super::ALLOCATION_BUDGET.with(|budget| *budget.borrow()),
            wall_deadline: super::wall_deadline(),
        }
    }

    /// Rebuild the caller's policy in the task's VM. Trusted callers stay
    /// trusted; untrusted callers keep their sandbox root and the budgets that
    /// are observable, tightened rather than loosened.
    pub(crate) fn to_policy(&self) -> RuntimePolicy {
        let Some(root) = &self.sandbox_root else {
            return RuntimePolicy::trusted();
        };
        let mut budgets = RuntimePolicy::untrusted(root.clone()).budgets().clone();
        budgets.max_allocation = self.allocation_budget.min(budgets.max_allocation);
        if let Some(deadline) = self.wall_deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            budgets.max_wall_time = Some(match budgets.max_wall_time {
                Some(cap) => remaining.min(cap),
                None => remaining,
            });
        }
        RuntimePolicy::untrusted(root.clone()).with_budgets(budgets)
    }
}

// ---------------------------------------------------------------------------
// Task handle registry
// ---------------------------------------------------------------------------

type TaskResult = Result<SendValue, String>;

static TASK_REGISTRY: LazyLock<StdMutex<HashMap<i64, JoinHandle<TaskResult>>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));
static TASK_NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);

/// Extract a task/channel handle from an Int or Long argument.
pub(crate) fn handle_arg(value: Option<&Value>, what: &str) -> Result<i64, String> {
    match value {
        Some(Value::Long(h)) => Ok(*h),
        Some(Value::Int(h)) => Ok(*h as i64),
        _ => Err(format!("{}: expected an Int/Long handle", what)),
    }
}

/// Resolve the function index and captured upvalues from a closure/function
/// argument. Upvalues are copied across the boundary as Send-safe values when
/// the task starts (see `native_task_spawn`); a capture set that is not
/// Send-safe makes the spawn fail instead of silently sharing `Rc` state.
type CapturedUpvalues = Option<Vec<Rc<RefCell<Value>>>>;

fn task_callable(value: Option<&Value>) -> Result<(usize, CapturedUpvalues), String> {
    match value {
        Some(Value::Closure { func_idx, upvalues }) => Ok((
            *func_idx,
            if upvalues.is_empty() {
                None
            } else {
                Some(upvalues.as_ref().clone())
            },
        )),
        Some(Value::Function(idx)) => Ok((*idx as usize, None)),
        Some(Value::Cell(cell)) => task_callable(Some(&cell.borrow())),
        _ => Err("Task_spawn: expected a function or closure".to_string()),
    }
}

/// Convert a capture set into Send-only values, or fail with the reason the
/// first captured value cannot cross a task boundary.
fn captured_send_values(
    captures: CapturedUpvalues,
) -> Result<Option<Vec<SendValue>>, String> {
    let Some(upvalues) = captures else {
        return Ok(None);
    };
    let mut converted = Vec::with_capacity(upvalues.len());
    for upvalue in &upvalues {
        let value = upvalue.borrow().clone();
        converted.push(
            to_send_value(&value)
                .map_err(|reason| format!("Task_spawn: captured value is {}", reason))?,
        );
    }
    Ok(Some(converted))
}

/// Task_spawn(task: fn, args...) -> long
///
/// Runs `task` on a new OS thread in its own isolated VM. Arguments must be
/// Send-safe values; the returned handle is joined with Task_join. A closure's
/// captured upvalues are copied across as Send-safe values, so mutations the
/// task makes to them stay inside the task.
pub(crate) fn native_task_spawn(args: &[Value]) -> Result<Value, String> {
    let (func_idx, captures) = task_callable(args.first())?;
    let capture_values = captured_send_values(captures)?;
    let program = current_program().ok_or_else(|| {
        // A native executable has no bytecode program to rebuild a child VM
        // from. Re-entering compiled code on an OS thread would have to deliver
        // its result through a captured cell, and the native closure-capture
        // codegen does not seed such a cell reliably when the same closure site
        // runs twice before a join, so the caller runs the work synchronously.
        "Task_spawn: no program code is installed for this VM (load a program first)".to_string()
    })?;
    if func_idx >= program.functions.len() {
        return Err(format!("Task_spawn: function index {} out of range", func_idx));
    }
    let task_args: Vec<SendValue> = args[1..]
        .iter()
        .map(to_send_value)
        .collect::<Result<_, _>>()?;
    // A task starts a fresh VM, which defaults to a trusted policy. Carry the
    // spawner's restriction across the boundary so a sandboxed program cannot
    // regain capabilities by spawning.
    let policy = PolicySnapshot::capture();

    let handle = TASK_NEXT_HANDLE.fetch_add(1, Ordering::SeqCst);
    let join_handle = thread::Builder::new()
        .name(format!("titrate-task-{}", handle))
        .spawn(move || -> TaskResult {
            install_program(program.clone());
            let mut vm = build_vm(&program);
            vm.set_policy(policy.to_policy());
            let vm_args: Vec<Value> = task_args.iter().map(from_send_value).collect();
            let result = match capture_values {
                Some(captures) => {
                    let upvalues: Vec<Rc<RefCell<Value>>> = captures
                        .iter()
                        .map(|value| Rc::new(RefCell::new(from_send_value(value))))
                        .collect();
                    run_closure(&mut vm, func_idx, upvalues, &vm_args)
                }
                None => run_function(&mut vm, func_idx, &vm_args),
            }?;
            to_send_value(&result)
        })
        .map_err(|e| format!("Task_spawn: failed to start thread: {}", e))?;

    let mut registry = super::lock_registry(&TASK_REGISTRY)?;
    registry.insert(handle, join_handle);
    Ok(Value::Long(handle))
}

/// Task_join(handle: long) -> value
///
/// Waits for the task to finish and returns its result (must be Send-safe).
pub(crate) fn native_task_join(args: &[Value]) -> Result<Value, String> {
    let handle = handle_arg(args.first(), "Task_join")?;
    let join_handle = {
        let mut registry = super::lock_registry(&TASK_REGISTRY)?;
        registry
            .remove(&handle)
            .ok_or_else(|| "Task_join: invalid handle or already joined".to_string())?
    };
    let result = join_handle
        .join()
        .map_err(|_| "Task_join: task thread panicked".to_string())?;
    result.map(|value| from_send_value(&value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn send_value_round_trips_primitives_and_containers() {
        let value = Value::Tuple {
            elements: vec![
                Value::Int(7),
                Value::String(Rc::new("hi".to_string())),
                Value::Array {
                    elements: vec![Value::Bool(true), Value::Double(1.5)],
                },
                Value::ResultOk(Box::new(Value::Long(9))),
            ],
        };
        let sent = to_send_value(&value).expect("tuple is Send-safe");
        match from_send_value(&sent) {
            Value::Tuple { elements } => {
                assert!(matches!(elements[0], Value::Int(7)));
                assert!(matches!(&elements[1], Value::String(s) if s.as_str() == "hi"));
                assert!(matches!(elements[3], Value::ResultOk(_)));
            }
            other => panic!("expected tuple, got {:?}", other),
        }
    }

    #[test]
    fn class_instances_are_rejected() {
        let value = Value::ClassInstance {
            class_name: Rc::new("Point".to_string()),
            fields: Rc::new(RefCell::new(HashMap::new())),
            vtable: Rc::new(HashMap::new()),
        };
        let err = to_send_value(&value).expect_err("class instance is not Send-safe");
        assert!(err.contains("class instance"), "unexpected error: {}", err);
    }

    #[test]
    fn capturing_closure_keeps_its_upvalues() {
        let closure = Value::Closure {
            func_idx: 1,
            upvalues: Box::new(vec![Rc::new(RefCell::new(Value::Int(1)))]),
        };
        let (idx, captures) = task_callable(Some(&closure)).expect("captures are resolved");
        assert_eq!(idx, 1);
        assert_eq!(captures.expect("one upvalue").len(), 1);
    }

    #[test]
    fn non_capturing_closure_yields_index() {
        let closure = Value::Closure {
            func_idx: 42,
            upvalues: Box::new(Vec::new()),
        };
        let (idx, captures) = task_callable(Some(&closure)).unwrap();
        assert_eq!(idx, 42);
        assert!(captures.is_none());
    }

    #[test]
    fn non_sendable_capture_is_rejected_with_a_reason() {
        let closure = Value::Closure {
            func_idx: 1,
            upvalues: Box::new(vec![Rc::new(RefCell::new(Value::ClassInstance {
                class_name: Rc::new("Point".to_string()),
                fields: Rc::new(RefCell::new(HashMap::new())),
                vtable: Rc::new(HashMap::new()),
            }))]),
        };
        let (_, captures) = task_callable(Some(&closure)).unwrap();
        let err = captured_send_values(captures).expect_err("a class instance is not Send-safe");
        assert!(err.contains("class instance"), "unexpected error: {}", err);
    }

    #[test]
    fn capturing_closure_runs_in_isolated_task() {
        let source = r#"
public fn makeAdder(base: int): fn(int): int {
    return fn(x: int): int { return base + x; };
}

public fn main(): void {
}
"#;
        let tokens = crate::lexer::tokenize(source).expect("tokens");
        let ast = crate::parser::parse(tokens).expect("ast");
        let mut compiler = crate::bytecode::Compiler::new();
        let compiled = compiler.compile(&ast).expect("compile");
        let mut vm = Vm::new();
        vm.load_program(compiled);
        let make_adder = vm
            .functions
            .iter()
            .position(|f| f.name == "makeAdder")
            .expect("makeAdder function");

        let closure = run_function(&mut vm, make_adder, &[Value::Int(40)]).expect("build closure");
        assert!(matches!(closure, Value::Closure { .. }));

        let handle = native_task_spawn(&[closure, Value::Int(2)]).expect("spawn capturing task");
        let result = native_task_join(&[handle]).expect("join");
        assert_eq!(result, Value::Int(42));
    }

    #[test]
    fn untrusted_policy_is_inherited_by_spawned_task() {
        let root = std::env::temp_dir().join(format!("titrate_task_policy_{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("create sandbox root");

        // Sys_sleep is not in the untrusted allowlist, so the task must see the
        // same denial the spawning VM would.
        let source = r#"
public fn attempt(): void {
    Sys_sleep(0);
}

public fn main(): void {
}
"#;
        let tokens = crate::lexer::tokenize(source).expect("tokens");
        let ast = crate::parser::parse(tokens).expect("ast");
        let mut compiler = crate::bytecode::Compiler::new();
        let compiled = compiler.compile(&ast).expect("compile");

        let mut vm = Vm::new();
        vm.load_program(compiled);
        vm.set_policy(RuntimePolicy::untrusted(root.clone()));
        let attempt = vm
            .functions
            .iter()
            .position(|f| f.name == "attempt")
            .expect("attempt function");

        // Call the native directly: this test is about the task's policy, not
        // about whether the spawning VM may reach Task_spawn itself.
        let handle = native_task_spawn(&[Value::Function(attempt as u16)]).expect("spawn task");
        let err = native_task_join(&[handle]).expect_err("the task must inherit the sandbox");

        assert!(err.contains("E5001"), "unexpected error: {}", err);

        // Restore trusted thread-local state in case tests share a thread.
        vm.set_policy(RuntimePolicy::trusted());
        std::fs::remove_dir_all(&root).ok();
    }
}
