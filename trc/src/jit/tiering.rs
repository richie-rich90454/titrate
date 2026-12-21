// Titrate Alpha 0.2 - JIT tier: hot-function tiering and the typed entry ABI
//
// A JIT-compiled function is entered through a typed wrapper
// (`fn_entry_<id>(i64, ...) -> i64`) instead of the zero-argument `main` entry,
// so a function can be invoked with its real parameters. Calls in lowered code
// go through `trc_jit_dispatch_<arity>`, which counts calls (and loop
// back-edges through `trc_jit_tick`), asks the engine to compile a function
// once it is hot, and then calls the freshly compiled entry. Until a function
// is hot - or when it cannot be compiled - the dispatcher keeps calling the
// baseline entry it was registered with, so no call is ever lost.

use std::cell::RefCell;

use crate::jit::NativeCode;

/// Maximum parameter count a dispatcher helper exists for. Functions with
/// more parameters still run, but they are called directly instead of through
/// the tiering dispatcher.
pub const MAX_DISPATCH_ARGS: usize = 6;

/// Calls (or loop back-edges) after which a function is compiled.
const DEFAULT_THRESHOLD: u64 = 50;

/// Stable identifier of one Titrate function within a program.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FunctionId(pub u32);

/// Address and signature of a compiled typed entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeEntry {
    pub address: usize,
    pub arity: usize,
}

/// Entry chosen for one call, plus the baseline entry to retry with if the
/// chosen one cannot be called.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CallSite {
    pub entry: NativeEntry,
    pub fallback: Option<NativeEntry>,
}

/// Invoke a typed entry. Arguments are already in the JIT's uniform `i64`
/// representation (ints direct, bools 0/1, doubles as bit patterns, strings as
/// pointers).
pub fn call_typed(entry: NativeEntry, args: &[i64]) -> Result<i64, String> {
    if entry.address == 0 {
        return Err("cannot invoke JIT entry at address 0".to_string());
    }
    if args.len() != entry.arity {
        return Err(format!(
            "JIT entry expects {} argument(s), got {}",
            entry.arity,
            args.len()
        ));
    }
    let address = entry.address;
    let value = unsafe {
        match args.len() {
            0 => call_0(address),
            1 => call_1(address, args[0]),
            2 => call_2(address, args[0], args[1]),
            3 => call_3(address, args[0], args[1], args[2]),
            4 => call_4(address, args[0], args[1], args[2], args[3]),
            5 => call_5(address, args[0], args[1], args[2], args[3], args[4]),
            6 => call_6(address, args[0], args[1], args[2], args[3], args[4], args[5]),
            n => return Err(format!("JIT entry arity {} is not supported", n)),
        }
    };
    Ok(value)
}

unsafe fn call_0(address: usize) -> i64 {
    let f: unsafe extern "C" fn() -> i64 = unsafe { std::mem::transmute(address) };
    unsafe { f() }
}

unsafe fn call_1(address: usize, a: i64) -> i64 {
    let f: unsafe extern "C" fn(i64) -> i64 = unsafe { std::mem::transmute(address) };
    unsafe { f(a) }
}

unsafe fn call_2(address: usize, a: i64, b: i64) -> i64 {
    let f: unsafe extern "C" fn(i64, i64) -> i64 = unsafe { std::mem::transmute(address) };
    unsafe { f(a, b) }
}

unsafe fn call_3(address: usize, a: i64, b: i64, c: i64) -> i64 {
    let f: unsafe extern "C" fn(i64, i64, i64) -> i64 = unsafe { std::mem::transmute(address) };
    unsafe { f(a, b, c) }
}

unsafe fn call_4(address: usize, a: i64, b: i64, c: i64, d: i64) -> i64 {
    let f: unsafe extern "C" fn(i64, i64, i64, i64) -> i64 = unsafe { std::mem::transmute(address) };
    unsafe { f(a, b, c, d) }
}

unsafe fn call_5(address: usize, a: i64, b: i64, c: i64, d: i64, e: i64) -> i64 {
    let f: unsafe extern "C" fn(i64, i64, i64, i64, i64) -> i64 = unsafe { std::mem::transmute(address) };
    unsafe { f(a, b, c, d, e) }
}

unsafe fn call_6(address: usize, a: i64, b: i64, c: i64, d: i64, e: i64, g: i64) -> i64 {
    let f: unsafe extern "C" fn(i64, i64, i64, i64, i64, i64) -> i64 =
        unsafe { std::mem::transmute(address) };
    unsafe { f(a, b, c, d, e, g) }
}

/// Produces native code for a tier key (see [`tier_key`]).
pub type TierCompiler = Box<dyn Fn(&str) -> Result<NativeCode, String>>;

#[derive(Debug)]
struct FunctionTier {
    name: String,
    arity: usize,
    /// Typed entry of the baseline module; always callable.
    baseline: Option<NativeEntry>,
    /// Typed entry of the separately compiled version; callable once hot.
    tiered: Option<NativeEntry>,
    calls: u64,
    tier_up_attempted: bool,
    tiered_call_logged: bool,
}

/// Bookkeeping for one program run: per-function counters and entries, the
/// compiler used to tier up, and a log of the decisions taken.
#[derive(Default)]
pub struct TieringState {
    functions: Vec<Option<FunctionTier>>,
    threshold: u64,
    compiler: Option<TierCompiler>,
    logging: bool,
    events: Vec<String>,
}

impl TieringState {
    pub fn new() -> Self {
        Self {
            functions: Vec::new(),
            threshold: DEFAULT_THRESHOLD,
            compiler: None,
            logging: false,
            events: Vec::new(),
        }
    }

    pub fn with_threshold(threshold: u64) -> Self {
        let mut state = Self::new();
        state.threshold = threshold.max(1);
        state
    }

    pub fn set_threshold(&mut self, threshold: u64) {
        self.threshold = threshold.max(1);
    }

    pub fn set_compiler(&mut self, compiler: TierCompiler) {
        self.compiler = Some(compiler);
    }

    pub fn set_logging(&mut self, logging: bool) {
        self.logging = logging;
    }

    pub fn events(&self) -> &[String] {
        &self.events
    }

    /// Register a function and the typed entry of its baseline code.
    pub fn register(&mut self, id: FunctionId, name: &str, arity: usize, baseline: Option<NativeEntry>) {
        let index = id.0 as usize;
        if self.functions.len() <= index {
            self.functions.resize_with(index + 1, || None);
        }
        self.functions[index] = Some(FunctionTier {
            name: name.to_string(),
            arity,
            baseline,
            tiered: None,
            calls: 0,
            tier_up_attempted: false,
            tiered_call_logged: false,
        });
    }

    /// Typed entry currently installed for `id`, preferring the tiered one.
    pub fn entry(&self, id: FunctionId) -> Option<NativeEntry> {
        let function = self.functions.get(id.0 as usize)?.as_ref()?;
        function.tiered.or(function.baseline)
    }

    pub fn is_tiered(&self, id: FunctionId) -> bool {
        self.functions
            .get(id.0 as usize)
            .and_then(|entry| entry.as_ref())
            .is_some_and(|function| function.tiered.is_some())
    }

    /// Count one call and return the entry to run. Compiles the function when
    /// this call made it hot.
    pub fn prepare_call(&mut self, id: FunctionId) -> Option<CallSite> {
        let threshold = self.threshold;
        let index = id.0 as usize;
        let calls = {
            let function = self.functions.get_mut(index)?.as_mut()?;
            function.calls += 1;
            function.calls
        };
        if calls >= threshold {
            self.tier_up(id);
        }
        let function = self.functions.get(index)?.as_ref()?;
        let entry = function.tiered.or(function.baseline)?;
        let fallback = match (function.tiered, function.baseline) {
            (Some(_), Some(baseline)) => Some(baseline),
            _ => None,
        };
        let first_tiered_call = function.tiered.is_some() && !function.tiered_call_logged;
        if first_tiered_call {
            let name = function.name.clone();
            if let Some(function) = self.functions[index].as_mut() {
                function.tiered_call_logged = true;
            }
            self.log(format!("running tiered '{}'", name));
        }
        Some(CallSite { entry, fallback })
    }

    /// Count one loop back-edge. Enough back-edges also make a function hot,
    /// so a function called once but looping heavily still gets tiered.
    pub fn tick(&mut self, id: FunctionId) {
        let threshold = self.threshold;
        let index = id.0 as usize;
        let hot = {
            let Some(function) = self.functions.get_mut(index).and_then(|entry| entry.as_mut()) else {
                return;
            };
            function.calls += 1;
            function.calls >= threshold
        };
        if hot {
            self.tier_up(id);
        }
    }

    /// Compile `id` once. Failures are logged and keep the baseline entry.
    fn tier_up(&mut self, id: FunctionId) {
        let index = id.0 as usize;
        let (name, arity, calls) = {
            let Some(function) = self.functions.get_mut(index).and_then(|entry| entry.as_mut()) else {
                return;
            };
            if function.tier_up_attempted || function.tiered.is_some() {
                return;
            }
            function.tier_up_attempted = true;
            (function.name.clone(), function.arity, function.calls)
        };
        let key = tier_key(&name);
        let result = match self.compiler.as_ref() {
            Some(compiler) => compiler(&key),
            None => Err("no JIT compiler is installed".to_string()),
        };
        match result {
            Ok(code) => {
                let entry = NativeEntry { address: code.address, arity };
                if let Some(function) = self.functions[index].as_mut() {
                    function.tiered = Some(entry);
                }
                self.log(format!("tiered '{}' to native after {} call(s)", name, calls));
            }
            Err(reason) => self.log(format!("keeping baseline for '{}': {}", name, reason)),
        }
    }

    fn log(&mut self, message: String) {
        if self.logging {
            eprintln!("jit: {}", message);
        }
        self.events.push(message);
    }

    fn log_dispatch_failure(&mut self, id: i64, reason: &str) {
        self.log(format!("dispatch of function {} failed: {}", id, reason));
    }
}

/// Key under which a function's standalone (tier) IR is registered.
pub fn tier_key(function: &str) -> String {
    format!("{}#tier", function)
}

/// Symbol of the typed wrapper that enters function `id` compiled with
/// `generation` (0 is the baseline module). The wrapper takes the function's
/// parameters as `i64` and returns `i64`, so any arity can be invoked.
pub fn typed_entry_symbol(id: u32, generation: u32) -> String {
    if generation == 0 {
        format!("fn_entry_{}", id)
    } else {
        format!("fn_entry_{}_t{}", id, generation)
    }
}

// ---------------------------------------------------------------------------
// Process-wide state used by the dispatcher helpers called from JIT code.
// ---------------------------------------------------------------------------

thread_local! {
    static TIERING: RefCell<TieringState> = RefCell::new(TieringState::new());
}

pub fn set_compiler(compiler: TierCompiler) {
    TIERING.with(|state| state.borrow_mut().set_compiler(compiler));
}

pub fn set_logging(logging: bool) {
    TIERING.with(|state| state.borrow_mut().set_logging(logging));
}

pub fn register(id: FunctionId, name: &str, arity: usize, baseline: Option<NativeEntry>) {
    TIERING.with(|state| state.borrow_mut().register(id, name, arity, baseline));
}

pub fn is_tiered(id: FunctionId) -> bool {
    TIERING.with(|state| state.borrow().is_tiered(id))
}

/// Forget every function and the compiler. Called before and after one run.
pub fn reset() {
    TIERING.with(|state| *state.borrow_mut() = TieringState::new());
}

pub fn event_log() -> Vec<String> {
    TIERING.with(|state| state.borrow().events().to_vec())
}

/// One call from lowered code. Returns the call result.
fn dispatch(id: i64, args: &[i64]) -> i64 {
    let Some(site) = TIERING.with(|state| state.borrow_mut().prepare_call(FunctionId(id as u32))) else {
        return 0;
    };
    match call_typed(site.entry, args) {
        Ok(value) => value,
        Err(reason) => {
            TIERING.with(|state| state.borrow_mut().log_dispatch_failure(id, &reason));
            site.fallback
                .and_then(|entry| call_typed(entry, args).ok())
                .unwrap_or(0)
        }
    }
}

macro_rules! dispatch_helper {
    ($name:ident $(, $arg:ident)*) => {
        pub(crate) extern "C" fn $name(id: i64 $(, $arg: i64)*) -> i64 {
            dispatch(id, &[$($arg),*])
        }
    };
}

dispatch_helper!(dispatch_0);
dispatch_helper!(dispatch_1, a0);
dispatch_helper!(dispatch_2, a0, a1);
dispatch_helper!(dispatch_3, a0, a1, a2);
dispatch_helper!(dispatch_4, a0, a1, a2, a3);
dispatch_helper!(dispatch_5, a0, a1, a2, a3, a4);
dispatch_helper!(dispatch_6, a0, a1, a2, a3, a4, a5);

/// One loop back-edge from lowered code.
pub(crate) extern "C" fn tick(id: i64) {
    TIERING.with(|state| state.borrow_mut().tick(FunctionId(id as u32)));
}

/// Runtime symbols the lowered IR may reference, paired with their addresses.
pub(crate) fn helper_symbols() -> Vec<(&'static str, usize)> {
    vec![
        ("trc_jit_dispatch_0", dispatch_0 as *const () as usize),
        ("trc_jit_dispatch_1", dispatch_1 as *const () as usize),
        ("trc_jit_dispatch_2", dispatch_2 as *const () as usize),
        ("trc_jit_dispatch_3", dispatch_3 as *const () as usize),
        ("trc_jit_dispatch_4", dispatch_4 as *const () as usize),
        ("trc_jit_dispatch_5", dispatch_5 as *const () as usize),
        ("trc_jit_dispatch_6", dispatch_6 as *const () as usize),
        ("trc_jit_tick", tick as *const () as usize),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn double(value: i64) -> i64 {
        value * 2
    }

    extern "C" fn triple(value: i64) -> i64 {
        value * 3
    }

    fn address(function: unsafe extern "C" fn(i64) -> i64) -> usize {
        function as *const () as usize
    }

    fn baseline() -> NativeEntry {
        NativeEntry { address: address(double), arity: 1 }
    }

    fn tiered() -> NativeEntry {
        NativeEntry { address: address(triple), arity: 1 }
    }

    fn events(state: &TieringState) -> Vec<&str> {
        state.events().iter().map(String::as_str).collect()
    }

    #[test]
    fn typed_calls_reach_the_registered_function() {
        assert_eq!(call_typed(baseline(), &[7]), Ok(14));
        assert_eq!(call_typed(tiered(), &[7]), Ok(21));
    }

    #[test]
    fn typed_calls_reject_bad_addresses_and_arities() {
        assert_eq!(
            call_typed(NativeEntry { address: 0, arity: 0 }, &[]).expect_err("null entry"),
            "cannot invoke JIT entry at address 0"
        );
        let err = call_typed(baseline(), &[1, 2]).expect_err("wrong arity");
        assert!(err.contains("expects 1 argument(s), got 2"), "unexpected error: {}", err);
    }

    #[test]
    fn calls_below_the_threshold_use_the_baseline() {
        let mut state = TieringState::with_threshold(3);
        state.register(FunctionId(0), "double", 1, Some(baseline()));
        for value in [1, 2] {
            let site = state.prepare_call(FunctionId(0)).expect("registered");
            assert_eq!(site.entry, baseline());
            assert_eq!(call_typed(site.entry, &[value]).expect("call"), value * 2);
        }
        assert!(!state.is_tiered(FunctionId(0)));
    }

    #[test]
    fn hot_calls_compile_and_run_the_tiered_entry() {
        let mut state = TieringState::with_threshold(2);
        state.register(FunctionId(0), "double", 1, Some(baseline()));
        state.set_compiler(Box::new(|key: &str| {
            assert_eq!(key, "double#tier");
            Ok(NativeCode { address: address(triple), size: 0 })
        }));
        let first = state.prepare_call(FunctionId(0)).expect("registered");
        assert_eq!(first.entry, baseline());
        let second = state.prepare_call(FunctionId(0)).expect("registered");
        assert_eq!(second.entry, tiered());
        assert_eq!(second.fallback, Some(baseline()));
        assert_eq!(call_typed(second.entry, &[2]).expect("call"), 6);
        assert!(state.is_tiered(FunctionId(0)));
        assert!(events(&state).contains(&"tiered 'double' to native after 2 call(s)"));
        assert!(events(&state).contains(&"running tiered 'double'"));
    }

    #[test]
    fn a_failed_compile_keeps_the_baseline_and_is_logged() {
        let mut state = TieringState::with_threshold(1);
        state.register(FunctionId(0), "double", 1, Some(baseline()));
        state.set_compiler(Box::new(|_| Err("unsupported".to_string())));
        let site = state.prepare_call(FunctionId(0)).expect("registered");
        assert_eq!(site.entry, baseline());
        assert!(!state.is_tiered(FunctionId(0)));
        assert!(events(&state)
            .iter()
            .any(|event| event.contains("keeping baseline for 'double': unsupported")));
    }

    #[test]
    fn loop_back_edges_also_make_a_function_hot() {
        let mut state = TieringState::with_threshold(3);
        state.register(FunctionId(0), "double", 1, Some(baseline()));
        state.set_compiler(Box::new(|_| Ok(NativeCode { address: address(triple), size: 0 })));
        state.tick(FunctionId(0));
        state.tick(FunctionId(0));
        assert!(!state.is_tiered(FunctionId(0)));
        state.tick(FunctionId(0));
        assert!(state.is_tiered(FunctionId(0)));
    }

    #[test]
    fn unregistered_functions_have_no_entry() {
        let mut state = TieringState::new();
        assert_eq!(state.prepare_call(FunctionId(9)), None);
        assert_eq!(state.entry(FunctionId(9)), None);
    }
}
