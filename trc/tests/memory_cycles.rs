//! Memory-cycle evidence for the bytecode VM value graph.
//!
//! The runtime value graph is reference counted (`Rc`/`RefCell`), so a cycle
//! can never be reclaimed by reference counting alone. This test records the
//! shapes that occur and checks what the VM does about them:
//!
//! 1. A raw value-graph cycle is unreclaimable: after every external handle
//!    is dropped the nodes still upgrade from a `Weak`.
//! 2. A `Vm` tracks the capture cells and instance field maps it creates and
//!    breaks the cycles it owns when it is dropped (see
//!    `trc/src/bytecode/vm/heap.rs`). Running many cyclic programs in
//!    throwaway VMs therefore stays bounded instead of growing per run.
//!
//! Known cost: an unreachable cycle created *during* one long-running program
//! is not reclaimed until that program's VM is dropped; there is no tracing
//! collector by design.
//!
//! Single test on purpose: a counting allocator is process-wide, so two tests
//! running in parallel would pollute each other's measurement.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicIsize, Ordering};

use trc::bytecode;
use trc::bytecode::value::Value;
use trc::lexer;
use trc::parser;

// ---------------------------------------------------------------------------
// Counting allocator: live requested bytes, so a leak shows up exactly.
// ---------------------------------------------------------------------------

struct CountingAllocator;

static LIVE_BYTES: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            LIVE_BYTES.fetch_add(layout.size() as isize, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        LIVE_BYTES.fetch_sub(layout.size() as isize, Ordering::Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = unsafe { System.realloc(ptr, layout, new_size) };
        if !new_ptr.is_null() {
            LIVE_BYTES.fetch_add(new_size as isize - layout.size() as isize, Ordering::Relaxed);
        }
        new_ptr
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn live_bytes() -> isize {
    LIVE_BYTES.load(Ordering::Relaxed)
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn run_source(source: &str) {
    let tokens = lexer::tokenize(source).expect("tokenize");
    let ast = parser::parse(tokens).expect("parse");
    let mut compiler = bytecode::Compiler::new();
    let compiled = compiler.compile(&ast).expect("compile");
    let mut vm = bytecode::Vm::new();
    vm.load_program(compiled);
    vm.run().expect("run");
    // `vm` is dropped here; the VM's tracker breaks the cycles it owns.
}

/// Instance <-> closure: `h.self = h` plus a closure capturing `h` stored in
/// `h.cb`. Both shapes reach themselves through the instance.
const CYCLIC: &str = r#"
public class Holder {
    public Holder self;
    public fn(int): int cb;
    public int value;
    public fn init() {
        this.self = null;
        this.cb = null;
        this.value = 1;
    }
}
public fn main(): void {
    let h = new Holder();
    h.self = h;
    let f = fn(n: int): int {
        return h.value + n;
    };
    h.cb = f;
}
"#;

/// Same allocation volume and class, but no back reference: the closure does
/// not capture `h`, so nothing forms a cycle.
const ACYCLIC: &str = r#"
public class Holder {
    public Holder self;
    public fn(int): int cb;
    public int value;
    public fn init() {
        this.self = null;
        this.cb = null;
        this.value = 1;
    }
}
public fn main(): void {
    let h = new Holder();
    let f = fn(n: int): int {
        return n + 1;
    };
    h.cb = f;
}
"#;

const ROUNDS: usize = 300;
/// Generous allowance for allocator noise between two measurements. A single
/// leaked cycle is already several hundred bytes, so 300 leaked cycles are far
/// above this bound.
const SLACK_BYTES: isize = 32 * 1024;

#[test]
fn value_cycles_leak_but_vm_breaks_its_own_on_drop() {
    // 1. Raw cycles: reference counting alone can never free these. This is
    //    the property that makes the VM's teardown necessary.
    {
        // closure <-> capture cell
        let cell = Rc::new(RefCell::new(Value::Null));
        *cell.borrow_mut() = Value::Closure {
            func_idx: 0,
            upvalues: vec![cell.clone()],
        };
        let cell_weak = Rc::downgrade(&cell);
        drop(cell);
        assert!(
            cell_weak.upgrade().is_some(),
            "a closure/cell cycle survives every external drop"
        );

        // instance <-> field map
        let fields = Rc::new(RefCell::new(HashMap::new()));
        fields.borrow_mut().insert(
            "next".to_string(),
            Value::ClassInstance {
                class_name: "Node".to_string(),
                fields: fields.clone(),
                vtable: HashMap::new(),
            },
        );
        let fields_weak = Rc::downgrade(&fields);
        drop(fields);
        assert!(
            fields_weak.upgrade().is_some(),
            "a self-referential instance survives every external drop"
        );
    }

    // 2. Across VM lifetimes the cycles are reclaimed at teardown, so memory
    //    stays bounded instead of growing per run.
    let cyclic_baseline = live_bytes();
    for _ in 0..ROUNDS {
        run_source(CYCLIC);
    }
    let cyclic_growth = live_bytes() - cyclic_baseline;

    let acyclic_baseline = live_bytes();
    for _ in 0..ROUNDS {
        run_source(ACYCLIC);
    }
    let acyclic_growth = live_bytes() - acyclic_baseline;

    assert!(
        cyclic_growth <= acyclic_growth + SLACK_BYTES,
        "cyclic runs leaked: cyclic={} bytes, acyclic={} bytes over {} rounds",
        cyclic_growth,
        acyclic_growth,
        ROUNDS
    );
}
