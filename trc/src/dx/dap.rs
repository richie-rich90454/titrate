//! Minimal Debug Adapter Protocol server (`trc dap`).
//!
//! Speaks DAP over stdio using the same `Content-Length` framing as the
//! language server ([`crate::dx::lsp`]), so both the framing helpers and the
//! dependency-free [`Json`] value are reused from there.
//!
//! Supported requests: `initialize`, `launch`, `configurationDone`,
//! `setBreakpoints`, `setExceptionBreakpoints`, `threads`, `stackTrace`,
//! `scopes`, `variables`, `evaluate`, `continue`, `next`, `stepIn`, `stepOut`,
//! `pause` (rejected), `disconnect` and `terminate`.
//!
//! ## What runs
//!
//! `launch` compiles the program with the normal pipeline (lexer, parser,
//! analyzer, bytecode compiler). `configurationDone` starts a worker thread
//! that owns the [`bytecode::Vm`] (`Vm` is not `Send`, so it is created inside
//! the thread) and runs it to completion. Output is forwarded as `output`
//! events, followed by `terminated`/`exited`.
//!
//! ## How execution is paused
//!
//! `launch` maps breakpoints against the compiler's line table. The worker
//! installs a [`DebugHook`] on the VM ([`bytecode::Vm::set_debug_hook`]); the
//! VM calls it before each instruction with the current frame's function
//! index, `ip`, source line and depth. The hook consults the shared
//! [`DebugState`], and when it should stop it captures a [`StopSnapshot`] of
//! the live frames and locals, emits `stopped`, and blocks on the command
//! channel until the client sends `continue`, `next`, `stepIn` or `stepOut`.
//! `stackTrace`, `scopes`, `variables` and `evaluate` are served from that
//! snapshot while paused.

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use crate::bytecode::frame::FunctionDef;
use crate::bytecode::vm::{DebugAction, DebugHook, DebugView};
use crate::bytecode::{self, CompiledProgram};
use crate::dx::lsp::Json;

pub use crate::dx::lsp::{read_message, write_message};

// ---------------------------------------------------------------------------
// JSON helpers
// ---------------------------------------------------------------------------

fn jstr(value: &str) -> Json {
    Json::String(value.to_string())
}

fn jnum(value: impl ToString) -> Json {
    Json::Number(value.to_string())
}

fn jobj(entries: Vec<(&str, Json)>) -> Json {
    Json::Object(entries.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

// ---------------------------------------------------------------------------
// Breakpoint mapping (source line -> bytecode location)
// ---------------------------------------------------------------------------

/// A bytecode location: an instruction offset inside one compiled function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Breakpoint {
    pub function: u16,
    pub ip: usize,
}

/// Source line -> the first bytecode location that executes it, per function.
///
/// The compiler records one source line per byte in `Chunk::source_lines`, so
/// a line maps to the earliest instruction offset carrying it. Only the first
/// offset per `(line, function)` is kept: stopping once per line is what a
/// debugger wants, and it keeps `should_stop` a cheap membership test.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BreakpointMap {
    by_line: HashMap<u32, Vec<Breakpoint>>,
}

impl BreakpointMap {
    /// Build the full line table of a compiled program.
    pub fn from_functions(functions: &[FunctionDef]) -> Self {
        let mut by_line: HashMap<u32, Vec<Breakpoint>> = HashMap::new();
        for (index, def) in functions.iter().enumerate() {
            for (ip, &line) in def.chunk.source_lines.iter().enumerate() {
                if line == 0 {
                    continue;
                }
                let entry = by_line.entry(line).or_default();
                if entry.iter().any(|bp| bp.function == index as u16) {
                    continue;
                }
                entry.push(Breakpoint { function: index as u16, ip });
            }
        }
        Self { by_line }
    }

    /// Restrict the table to the requested lines (used for the active
    /// breakpoint set checked by the VM hook).
    pub fn filter_lines(&self, lines: &[u32]) -> Self {
        let mut by_line = HashMap::new();
        for line in lines {
            if let Some(locations) = self.by_line.get(line) {
                by_line.insert(*line, locations.clone());
            }
        }
        Self { by_line }
    }

    /// Locations executing `line` (empty when the line has no code).
    pub fn offsets_for_line(&self, line: u32) -> &[Breakpoint] {
        self.by_line.get(&line).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Whether `line` has any executable code.
    pub fn is_verified(&self, line: u32) -> bool {
        self.by_line.contains_key(&line)
    }

    /// Whether `location` is a stored breakpoint.
    pub fn contains(&self, location: Breakpoint) -> bool {
        self.by_line
            .values()
            .any(|locations| locations.contains(&location))
    }
}

/// Source line of `ip` in `function`, if the program has that location.
pub fn line_at(functions: &[FunctionDef], function: u16, ip: usize) -> Option<u32> {
    functions
        .get(function as usize)?
        .chunk
        .source_lines
        .get(ip)
        .copied()
}

// ---------------------------------------------------------------------------
// Shared debug state (the VM step hook would consult this)
// ---------------------------------------------------------------------------

/// How the debuggee should proceed from the current stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RunMode {
    #[default]
    Paused,
    Continue,
    StepIn,
    StepOver,
    StepOut,
}

/// One local slot captured at a stop.
#[derive(Debug, Clone)]
struct LocalSnapshot {
    name: String,
    type_name: String,
    value: String,
}

/// One frame captured at a stop.
#[derive(Debug, Clone)]
struct FrameSnapshot {
    name: String,
    line: u32,
    locals: Vec<LocalSnapshot>,
}

/// Frames and locals captured when the VM stopped, served to inspection
/// requests while execution is paused.
#[derive(Debug, Clone, Default)]
struct StopSnapshot {
    /// Innermost frame first.
    frames: Vec<FrameSnapshot>,
}

/// Breakpoints and step target shared between the DAP front end and the
/// worker running the VM.
#[derive(Debug, Default)]
pub struct DebugState {
    mode: RunMode,
    /// Frame depth at the last stop, the anchor for step over/out.
    stop_depth: usize,
    /// Source line of the last stop, so a step cannot stop on it again.
    stop_line: u32,
    /// Set after a step request so the instruction that triggered it is not
    /// mistaken for the step's destination (or breakpoint).
    armed: bool,
    breakpoints: BreakpointMap,
    terminated: bool,
    snapshot: Option<StopSnapshot>,
}

impl DebugState {
    /// Arm a step request from the current stop at `depth` on `line`.
    pub fn begin_step(&mut self, mode: RunMode, depth: usize, line: u32) {
        self.mode = mode;
        self.stop_depth = depth;
        self.stop_line = line;
        self.armed = true;
    }

    /// Decide whether the VM should pause before executing `ip` in
    /// `function` (source `line`) at frame `depth`.
    ///
    /// In `Continue` mode only stored breakpoints stop. A step ignores the
    /// instruction that triggered it and then stops on the next source line
    /// (`StepIn`), at the same-or-shallower depth (`StepOver`) or at a
    /// shallower depth (`StepOut`).
    pub fn should_stop(&mut self, function: u16, ip: usize, line: u32, depth: usize) -> bool {
        if self.armed {
            self.armed = false;
            return false;
        }
        match self.mode {
            RunMode::Paused => false,
            RunMode::Continue => {
                let location = Breakpoint { function, ip };
                if self.breakpoints.offsets_for_line(line).contains(&location) {
                    self.mode = RunMode::Paused;
                    self.stop_depth = depth;
                    self.stop_line = line;
                    return true;
                }
                false
            }
            mode => {
                // A step advances to a different source line before it stops.
                if line == self.stop_line {
                    return false;
                }
                let hit = match mode {
                    RunMode::StepIn => true,
                    RunMode::StepOver => depth <= self.stop_depth,
                    RunMode::StepOut => depth < self.stop_depth,
                    RunMode::Paused | RunMode::Continue => false,
                };
                if hit {
                    self.mode = RunMode::Paused;
                    self.stop_depth = depth;
                    self.stop_line = line;
                }
                hit
            }
        }
    }
}

/// Commands sent from the DAP front end to the worker thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkerCommand {
    Continue,
    StepIn,
    StepOver,
    StepOut,
    Disconnect,
}

/// Shared output writer for events emitted from the worker thread.
type Output = Arc<Mutex<Box<dyn Write + Send>>>;

/// State shared by the front end and the worker.
struct Shared {
    seq: AtomicI64,
    state: Mutex<DebugState>,
}

impl Shared {
    fn new() -> Self {
        Shared {
            seq: AtomicI64::new(1),
            state: Mutex::new(DebugState::default()),
        }
    }

    fn next_seq(&self) -> i64 {
        self.seq.fetch_add(1, Ordering::Relaxed)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, DebugState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

// ---------------------------------------------------------------------------
// VM debug hook
// ---------------------------------------------------------------------------

/// Name of a local slot. The compiler does not keep local names in the
/// bytecode, so slots are reported by position: `this` for a method receiver,
/// `argN` for parameters and `localN` for other locals.
fn local_name(function: Option<&FunctionDef>, slot: usize) -> String {
    match function {
        Some(def) if def.is_method && slot == 0 => "this".to_string(),
        Some(def) if slot < def.arity => format!("arg{}", slot),
        _ => format!("local{}", slot),
    }
}

/// Debug hook installed on the VM by the worker thread.
struct DapHook {
    shared: Arc<Shared>,
    out: Output,
    commands: Receiver<WorkerCommand>,
    /// Stop before the first instruction when `stopOnEntry` was requested.
    entry_pending: bool,
}

impl DapHook {
    fn snapshot(view: &DebugView<'_>) -> StopSnapshot {
        let innermost = view.depth();
        let frames = view
            .frames()
            .into_iter()
            .map(|frame| {
                let function = view.function(frame.function_index);
                let locals = if frame.depth == innermost {
                    view.locals()
                        .into_iter()
                        .map(|(slot, value)| LocalSnapshot {
                            name: local_name(function, slot),
                            type_name: value.type_name().to_string(),
                            value: value.display_string(),
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                FrameSnapshot {
                    name: frame.name.to_string(),
                    line: frame.line,
                    locals,
                }
            })
            .collect();
        StopSnapshot { frames }
    }
}

impl DebugHook for DapHook {
    fn on_step(&mut self, view: &DebugView<'_>) -> DebugAction {
        let Some(current) = view.current() else {
            return DebugAction::Continue;
        };
        let reason;
        {
            let mut state = self.shared.state();
            if state.terminated {
                return DebugAction::Abort;
            }
            if self.entry_pending {
                self.entry_pending = false;
                state.mode = RunMode::Paused;
                state.stop_depth = current.depth;
                state.stop_line = current.line;
                reason = "entry";
            } else {
                let before = state.mode;
                if !state.should_stop(
                    current.function_index,
                    current.ip,
                    current.line,
                    current.depth,
                ) {
                    return DebugAction::Continue;
                }
                reason = if before == RunMode::Continue {
                    "breakpoint"
                } else {
                    "step"
                };
            }
            state.snapshot = Some(DapHook::snapshot(view));
        }
        emit_event(
            &self.shared,
            &self.out,
            "stopped",
            jobj(vec![
                ("reason", jstr(reason)),
                ("threadId", jnum(1)),
                ("allThreadsStopped", Json::Bool(true)),
            ]),
        );
        let mode = match self.commands.recv() {
            Ok(WorkerCommand::Continue) => RunMode::Continue,
            Ok(WorkerCommand::StepIn) => RunMode::StepIn,
            Ok(WorkerCommand::StepOver) => RunMode::StepOver,
            Ok(WorkerCommand::StepOut) => RunMode::StepOut,
            Ok(WorkerCommand::Disconnect) | Err(_) => return DebugAction::Abort,
        };
        self.shared
            .state()
            .begin_step(mode, current.depth, current.line);
        DebugAction::Continue
    }
}

// ---------------------------------------------------------------------------
// Program information for stack traces
// ---------------------------------------------------------------------------

/// Program path kept by the front end after the compiled program has moved
/// into the worker.
struct ProgramInfo {
    path: PathBuf,
}

impl ProgramInfo {
    fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
        }
    }

    fn file_name(&self) -> String {
        self.path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("")
            .to_string()
    }
}

// ---------------------------------------------------------------------------
// Compilation
// ---------------------------------------------------------------------------

/// Compile `path` with the normal pipeline, without running it.
fn compile_program(path: &Path) -> Result<CompiledProgram, String> {
    let source = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read '{}': {}", path.display(), e))?;
    let tokens = crate::lexer::tokenize(&source).map_err(|e| e.to_string())?;
    let program = crate::parser::parse(tokens).map_err(|e| e.to_string())?;
    let root_dir = path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let imported = bytecode::Compiler::load_imported_programs(&program, &root_dir)?;
    let typed = crate::analyzer::analyze_with_imports(&program, &imported)
        .map_err(|errors| errors.join("\n"))?
        .0;

    let mut compiler = bytecode::Compiler::new();
    if typed.imports.is_empty() {
        compiler.compile(&typed)
    } else {
        compiler.compile_with_modules(&typed, &root_dir)
    }
}

// ---------------------------------------------------------------------------
// Worker thread
// ---------------------------------------------------------------------------

/// Run the compiled program in this thread (the VM is created here because it
/// is not `Send`), forwarding output and lifecycle events to the client.
fn worker_main(
    compiled: CompiledProgram,
    stop_on_entry: bool,
    shared: Arc<Shared>,
    out: Output,
    commands: Receiver<WorkerCommand>,
) {
    let mut vm = bytecode::Vm::new();
    vm.load_program(compiled);
    {
        let mut state = shared.state();
        state.mode = RunMode::Continue;
    }
    vm.set_debug_hook(Some(Box::new(DapHook {
        shared: Arc::clone(&shared),
        out: Arc::clone(&out),
        commands,
        entry_pending: stop_on_entry,
    })));

    let result = vm.run();
    for line in &vm.output {
        emit_event(
            &shared,
            &out,
            "output",
            jobj(vec![
                ("category", jstr("stdout")),
                ("output", jstr(&format!("{}\n", line))),
            ]),
        );
    }
    let exit_code = match result {
        Ok(()) => 0,
        Err(error) => {
            emit_event(
                &shared,
                &out,
                "output",
                jobj(vec![
                    ("category", jstr("stderr")),
                    ("output", jstr(&format!("{}\n", error))),
                ]),
            );
            1
        }
    };
    shared.state().terminated = true;
    emit_event(&shared, &out, "terminated", jobj(vec![]));
    emit_event(&shared, &out, "exited", jobj(vec![("exitCode", jnum(exit_code))]));
}

fn emit_event(shared: &Shared, out: &Mutex<Box<dyn Write + Send>>, event: &str, body: Json) {
    let message = jobj(vec![
        ("seq", jnum(shared.next_seq())),
        ("type", jstr("event")),
        ("event", jstr(event)),
        ("body", body),
    ]);
    if let Ok(mut out) = out.lock() {
        let mut writer = &mut **out;
        let _ = write_message(&mut writer, &message.to_json());
    }
}

// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

struct Server {
    shared: Arc<Shared>,
    out: Output,
    /// Executable line table of the launched program.
    line_table: BreakpointMap,
    /// Breakpoint lines requested per source path.
    requested: HashMap<PathBuf, Vec<u32>>,
    info: Option<ProgramInfo>,
    compiled: Option<CompiledProgram>,
    commands: Option<Sender<WorkerCommand>>,
    stop_on_entry: bool,
}

impl Server {
    fn new() -> Self {
        Server {
            shared: Arc::new(Shared::new()),
            out: Arc::new(Mutex::new(Box::new(io::stdout()))),
            line_table: BreakpointMap::default(),
            requested: HashMap::new(),
            info: None,
            compiled: None,
            commands: None,
            stop_on_entry: false,
        }
    }

    fn respond(
        &self,
        writer: &mut impl Write,
        request: &Json,
        success: bool,
        body: Option<Json>,
        message: Option<&str>,
    ) -> io::Result<()> {
        let command = request.get("command").and_then(Json::as_str).unwrap_or("");
        let request_seq = request.get("seq").and_then(Json::as_i64).unwrap_or(0);
        let mut entries = vec![
            ("seq", jnum(self.shared.next_seq())),
            ("type", jstr("response")),
            ("request_seq", jnum(request_seq)),
            ("success", Json::Bool(success)),
            ("command", jstr(command)),
        ];
        if let Some(message) = message {
            entries.push(("message", jstr(message)));
        }
        if let Some(body) = body {
            entries.push(("body", body));
        }
        write_message(writer, &jobj(entries).to_json())
    }

    fn send_event(&self, writer: &mut impl Write, event: &str, body: Json) -> io::Result<()> {
        let message = jobj(vec![
            ("seq", jnum(self.shared.next_seq())),
            ("type", jstr("event")),
            ("event", jstr(event)),
            ("body", body),
        ]);
        write_message(writer, &message.to_json())
    }

    /// Handle one framed message. Returns `false` when the session should end.
    fn handle(&mut self, body: &str, writer: &mut impl Write) -> io::Result<bool> {
        let message = match Json::parse(body) {
            Ok(message) => message,
            Err(_) => return Ok(true),
        };
        if message.get("type").and_then(Json::as_str) != Some("request") {
            return Ok(true);
        }
        let command = message.get("command").and_then(Json::as_str).unwrap_or("");
        let arguments = message.get("arguments").cloned().unwrap_or(Json::Null);

        match command {
            "initialize" => {
                let capabilities = jobj(vec![
                    ("supportsConfigurationDoneRequest", Json::Bool(true)),
                    ("supportsEvaluateForHovers", Json::Bool(true)),
                    ("supportsSetVariable", Json::Bool(false)),
                    ("supportsConditionalBreakpoints", Json::Bool(false)),
                    ("supportsFunctionBreakpoints", Json::Bool(false)),
                    ("supportsStepBack", Json::Bool(false)),
                    ("exceptionBreakpointFilters", Json::Array(vec![])),
                ]);
                self.respond(writer, &message, true, Some(capabilities), None)?;
                self.send_event(writer, "initialized", jobj(vec![]))?;
            }
            "launch" => match self.launch(&arguments) {
                Ok(()) => self.respond(writer, &message, true, None, None)?,
                Err(error) => self.respond(writer, &message, false, None, Some(&error))?,
            },
            "setBreakpoints" => {
                let path = arguments
                    .get("source")
                    .and_then(|source| source.get("path"))
                    .and_then(Json::as_str)
                    .unwrap_or("");
                let lines: Vec<u32> = arguments
                    .get("breakpoints")
                    .and_then(Json::as_array)
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(|bp| bp.get("line").and_then(Json::as_i64))
                    .map(|line| line.max(1) as u32)
                    .collect();
                let verified = self.set_breakpoints(Path::new(path), &lines);
                let items: Vec<Json> = verified
                    .into_iter()
                    .map(|(line, ok)| {
                        jobj(vec![("verified", Json::Bool(ok)), ("line", jnum(line))])
                    })
                    .collect();
                let body = jobj(vec![("breakpoints", Json::Array(items))]);
                self.respond(writer, &message, true, Some(body), None)?;
            }
            "setExceptionBreakpoints" => {
                self.respond(writer, &message, true, None, None)?;
            }
            "configurationDone" => match self.start() {
                Ok(()) => self.respond(writer, &message, true, None, None)?,
                Err(error) => self.respond(writer, &message, false, None, Some(&error))?,
            },
            "threads" => {
                let threads = Json::Array(vec![jobj(vec![
                    ("id", jnum(1)),
                    ("name", jstr("main")),
                ])]);
                self.respond(writer, &message, true, Some(jobj(vec![("threads", threads)])), None)?;
            }
            "stackTrace" => {
                let frames = self.stack_frames();
                let body = jobj(vec![
                    ("stackFrames", Json::Array(frames.clone())),
                    ("totalFrames", jnum(frames.len())),
                ]);
                self.respond(writer, &message, true, Some(body), None)?;
            }
            "scopes" => {
                let frame_id = arguments.get("frameId").and_then(Json::as_i64).unwrap_or(0);
                let scopes = if self.is_paused() {
                    vec![jobj(vec![
                        ("name", jstr("Locals")),
                        ("variablesReference", jnum(frame_id + 1)),
                        ("expensive", Json::Bool(false)),
                    ])]
                } else {
                    vec![]
                };
                self.respond(writer, &message, true, Some(jobj(vec![("scopes", Json::Array(scopes))])), None)?;
            }
            "variables" => {
                let reference = arguments
                    .get("variablesReference")
                    .and_then(Json::as_i64)
                    .unwrap_or(0);
                let variables = self.variables(reference);
                self.respond(
                    writer,
                    &message,
                    true,
                    Some(jobj(vec![("variables", Json::Array(variables))])),
                    None,
                )?;
            }
            "evaluate" => {
                let expression = arguments
                    .get("expression")
                    .and_then(Json::as_str)
                    .unwrap_or("");
                match self.evaluate(expression) {
                    Ok(result) => {
                        let body = jobj(vec![
                            ("result", jstr(&result)),
                            ("variablesReference", jnum(0)),
                        ]);
                        self.respond(writer, &message, true, Some(body), None)?;
                    }
                    Err(error) => self.respond(writer, &message, false, None, Some(&error))?,
                }
            }
            "continue" | "next" | "stepIn" | "stepOut" => {
                let worker_command = match command {
                    "continue" => WorkerCommand::Continue,
                    "next" => WorkerCommand::StepOver,
                    "stepIn" => WorkerCommand::StepIn,
                    _ => WorkerCommand::StepOut,
                };
                match self.resume(worker_command) {
                    Ok(()) => {
                        let body = if command == "continue" {
                            Some(jobj(vec![("allThreadsContinued", Json::Bool(true))]))
                        } else {
                            None
                        };
                        self.respond(writer, &message, true, body, None)?;
                    }
                    Err(error) => self.respond(writer, &message, false, None, Some(&error))?,
                }
            }
            "pause" => {
                self.respond(writer, &message, false, None, Some("pause is not supported"))?;
            }
            "disconnect" | "terminate" => {
                self.shared.state().terminated = true;
                if let Some(commands) = &self.commands {
                    let _ = commands.send(WorkerCommand::Disconnect);
                }
                self.respond(writer, &message, true, None, None)?;
                return Ok(false);
            }
            other => {
                let reason = format!("unsupported command '{}'", other);
                self.respond(writer, &message, false, None, Some(&reason))?;
            }
        }
        Ok(true)
    }

    fn launch(&mut self, arguments: &Json) -> Result<(), String> {
        let program = arguments
            .get("program")
            .and_then(Json::as_str)
            .ok_or("launch requires a 'program' path")?;
        let path = PathBuf::from(program);
        let compiled = compile_program(&path)?;
        self.line_table = BreakpointMap::from_functions(&compiled.functions);
        self.info = Some(ProgramInfo::new(&path));
        self.stop_on_entry = matches!(
            arguments.get("stopOnEntry"),
            Some(Json::Bool(true))
        );
        self.compiled = Some(compiled);
        self.rebuild_breakpoints();
        Ok(())
    }

    fn set_breakpoints(&mut self, path: &Path, lines: &[u32]) -> Vec<(u32, bool)> {
        self.requested.insert(path.to_path_buf(), lines.to_vec());
        self.rebuild_breakpoints();
        lines
            .iter()
            .map(|line| (*line, self.line_table.is_verified(*line)))
            .collect()
    }

    fn rebuild_breakpoints(&mut self) {
        let lines: Vec<u32> = self.requested.values().flatten().copied().collect();
        let active = self.line_table.filter_lines(&lines);
        self.shared.state().breakpoints = active;
    }

    fn start(&mut self) -> Result<(), String> {
        let compiled = self
            .compiled
            .take()
            .ok_or("no program has been launched")?;
        let (sender, receiver) = mpsc::channel();
        self.commands = Some(sender);
        let shared = Arc::clone(&self.shared);
        let out = Arc::clone(&self.out);
        let stop_on_entry = self.stop_on_entry;
        thread::spawn(move || worker_main(compiled, stop_on_entry, shared, out, receiver));
        Ok(())
    }

    fn resume(&mut self, command: WorkerCommand) -> Result<(), String> {
        {
            let state = self.shared.state();
            if state.terminated {
                return Err("the program has terminated".to_string());
            }
            if state.mode != RunMode::Paused {
                return Err("the program is not stopped".to_string());
            }
        }
        let commands = self
            .commands
            .as_ref()
            .ok_or("no debug session is running")?;
        commands
            .send(command)
            .map_err(|_| "the debug session has ended".to_string())
    }

    fn is_paused(&self) -> bool {
        let state = self.shared.state();
        state.mode == RunMode::Paused && !state.terminated
    }

    /// The frames captured at the last stop, cloned out of the shared state.
    fn snapshot(&self) -> Option<StopSnapshot> {
        self.shared.state().snapshot.clone()
    }

    fn stack_frames(&self) -> Vec<Json> {
        if !self.is_paused() {
            return Vec::new();
        }
        let Some(snapshot) = self.snapshot() else {
            return Vec::new();
        };
        let (name, path) = match &self.info {
            Some(info) => (info.file_name(), info.path.to_string_lossy().to_string()),
            None => (String::new(), String::new()),
        };
        snapshot
            .frames
            .iter()
            .enumerate()
            .map(|(id, frame)| {
                jobj(vec![
                    ("id", jnum(id)),
                    ("name", jstr(&frame.name)),
                    ("line", jnum(frame.line)),
                    ("column", jnum(1)),
                    (
                        "source",
                        jobj(vec![("name", jstr(&name)), ("path", jstr(&path))]),
                    ),
                ])
            })
            .collect()
    }

    /// Variables of the frame behind a `variablesReference` (`0` is the
    /// frame id, so reference `n + 1` is frame `n`).
    fn variables(&self, reference: i64) -> Vec<Json> {
        if !self.is_paused() || reference < 1 {
            return Vec::new();
        }
        let Some(snapshot) = self.snapshot() else {
            return Vec::new();
        };
        let Some(frame) = snapshot.frames.get((reference - 1) as usize) else {
            return Vec::new();
        };
        frame
            .locals
            .iter()
            .map(|local| {
                jobj(vec![
                    ("name", jstr(&local.name)),
                    ("value", jstr(&local.value)),
                    ("type", jstr(&local.type_name)),
                    ("variablesReference", jnum(0)),
                ])
            })
            .collect()
    }

    fn evaluate(&self, expression: &str) -> Result<String, String> {
        if !self.is_paused() {
            return Err("cannot evaluate: the program is not stopped".to_string());
        }
        let name = expression.trim();
        if let Some(snapshot) = self.snapshot() {
            if let Some(frame) = snapshot.frames.first() {
                if let Some(local) = frame.locals.iter().find(|local| local.name == name) {
                    return Ok(local.value.clone());
                }
            }
        }
        parse_literal(expression).ok_or_else(|| {
            format!("cannot evaluate '{}': no local with that name", expression)
        })
    }
}

/// Evaluate a scalar literal without touching any frame state.
fn parse_literal(expression: &str) -> Option<String> {
    let expression = expression.trim();
    match expression {
        "true" | "false" | "null" => return Some(expression.to_string()),
        _ => {}
    }
    if expression.len() >= 2 && expression.starts_with('"') && expression.ends_with('"') {
        return Some(expression[1..expression.len() - 1].to_string());
    }
    if expression.parse::<i64>().is_ok() || expression.parse::<f64>().is_ok() {
        return Some(expression.to_string());
    }
    None
}

/// Run the debug adapter on stdio until `disconnect`/`terminate` or end of input.
pub fn run() -> io::Result<()> {
    let stdin = io::stdin();
    let mut reader = io::BufReader::new(stdin.lock());
    let mut server = Server::new();
    while let Some(body) = read_message(&mut reader)? {
        let out = Arc::clone(&server.out);
        let mut writer = out.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if !server.handle(&body, &mut &mut **writer)? {
            break;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytecode::Chunk;
    use std::cell::RefCell;
    use std::io::Cursor;
    use std::rc::Rc;

    /// A compiled function whose line table is `lines` (one entry per byte).
    fn function(name: &str, lines: &[u32]) -> FunctionDef {
        let mut chunk = Chunk::new();
        for &line in lines {
            chunk.write_u8(0, line);
        }
        FunctionDef {
            name: name.to_string(),
            arity: 0,
            chunk,
            is_method: false,
            is_constructor: false,
            local_count: 0,
            param_types: Vec::new(),
        }
    }

    #[test]
    fn framing_roundtrip() {
        let body = r#"{"seq":1,"type":"request"}"#;
        let mut buffer = Vec::new();
        write_message(&mut buffer, body).unwrap();
        assert_eq!(
            String::from_utf8(buffer.clone()).unwrap(),
            format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
        );
        let mut reader = io::BufReader::new(Cursor::new(buffer));
        assert_eq!(read_message(&mut reader).unwrap(), Some(body.to_string()));
        assert_eq!(read_message(&mut reader).unwrap(), None);
    }

    #[test]
    fn framing_uses_byte_length_for_unicode() {
        let body = "{\"name\":\"héllo\"}";
        let mut buffer = Vec::new();
        write_message(&mut buffer, body).unwrap();
        assert_eq!(
            String::from_utf8(buffer.clone()).unwrap(),
            format!("Content-Length: {}\r\n\r\n{}", body.len(), body)
        );
        let mut reader = io::BufReader::new(Cursor::new(buffer));
        assert_eq!(read_message(&mut reader).unwrap(), Some(body.to_string()));
    }

    #[test]
    fn breakpoint_map_keeps_first_offset_per_line() {
        let map = BreakpointMap::from_functions(&[function("main", &[1, 1, 2, 3])]);
        assert_eq!(map.offsets_for_line(1), &[Breakpoint { function: 0, ip: 0 }]);
        assert_eq!(map.offsets_for_line(2), &[Breakpoint { function: 0, ip: 2 }]);
        assert!(map.is_verified(3));
        assert!(!map.is_verified(4));
    }

    #[test]
    fn breakpoint_map_covers_multiple_functions() {
        let map = BreakpointMap::from_functions(&[
            function("main", &[1, 2]),
            function("helper", &[2, 3]),
        ]);
        assert_eq!(
            map.offsets_for_line(2),
            &[Breakpoint { function: 0, ip: 1 }, Breakpoint { function: 1, ip: 0 }]
        );
    }

    #[test]
    fn breakpoint_map_ignores_line_zero() {
        let map = BreakpointMap::from_functions(&[function("main", &[0, 7])]);
        assert!(map.offsets_for_line(0).is_empty());
        assert_eq!(map.offsets_for_line(7), &[Breakpoint { function: 0, ip: 1 }]);
    }

    #[test]
    fn filter_lines_keeps_only_requested_breakpoints() {
        let table = BreakpointMap::from_functions(&[function("main", &[1, 2, 3])]);
        let active = table.filter_lines(&[2]);
        assert!(!active.is_verified(1));
        assert!(active.is_verified(2));
        assert!(!active.is_verified(3));
        assert!(active.contains(Breakpoint { function: 0, ip: 1 }));
    }

    #[test]
    fn line_at_reads_the_line_table() {
        let functions = [function("main", &[4, 5])];
        assert_eq!(line_at(&functions, 0, 1), Some(5));
        assert_eq!(line_at(&functions, 0, 9), None);
        assert_eq!(line_at(&functions, 3, 0), None);
    }

    #[test]
    fn continue_stops_at_a_breakpoint() {
        let map = BreakpointMap::from_functions(&[function("main", &[10, 10, 11])]);
        let mut state = DebugState {
            mode: RunMode::Continue,
            breakpoints: map,
            ..DebugState::default()
        };
        // (function, ip, line, depth)
        assert!(!state.should_stop(0, 1, 10, 0));
        assert!(state.should_stop(0, 0, 10, 0));
        assert_eq!(state.mode, RunMode::Paused);
        // Already paused: no further stops until resumed.
        assert!(!state.should_stop(0, 2, 11, 0));
    }

    #[test]
    fn step_in_stops_at_the_next_line() {
        let mut state = DebugState::default();
        state.begin_step(RunMode::StepIn, 2, 1);
        // The instruction that triggered the step is skipped.
        assert!(!state.should_stop(0, 5, 1, 2));
        // The next instruction stops, even inside a callee.
        assert!(state.should_stop(1, 0, 2, 3));
    }

    #[test]
    fn step_over_waits_for_the_caller_depth() {
        let mut state = DebugState::default();
        state.begin_step(RunMode::StepOver, 2, 1);
        assert!(!state.should_stop(0, 10, 1, 2));
        assert!(!state.should_stop(1, 0, 1, 3));
        assert!(state.should_stop(0, 11, 2, 2));
    }

    #[test]
    fn step_out_waits_for_a_shallower_frame() {
        let mut state = DebugState::default();
        state.begin_step(RunMode::StepOut, 3, 1);
        assert!(!state.should_stop(2, 0, 1, 3));
        assert!(!state.should_stop(2, 1, 2, 3));
        assert!(state.should_stop(1, 4, 5, 2));
    }

    #[test]
    fn evaluate_parses_literals_only() {
        assert_eq!(parse_literal("42").as_deref(), Some("42"));
        assert_eq!(parse_literal(" 3.5 ").as_deref(), Some("3.5"));
        assert_eq!(parse_literal("true").as_deref(), Some("true"));
        assert_eq!(parse_literal("null").as_deref(), Some("null"));
        assert_eq!(parse_literal("\"hi\"").as_deref(), Some("hi"));
        assert_eq!(parse_literal("x + 1"), None);
    }

    #[test]
    fn initialize_reports_capabilities_and_initialized_event() {
        let mut server = Server::new();
        let mut output = Vec::new();
        let request = r#"{"seq":1,"type":"request","command":"initialize","arguments":{}}"#;
        assert!(server.handle(request, &mut output).unwrap());
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("\"supportsConfigurationDoneRequest\":true"));
        assert!(text.contains("\"event\":\"initialized\""));
        assert!(text.contains("\"request_seq\":1"));
    }

    #[test]
    fn breakpoints_are_unverified_before_launch() {
        let mut server = Server::new();
        let mut output = Vec::new();
        let request = r#"{"seq":2,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"a.tr"},"breakpoints":[{"line":3}]}}"#;
        server.handle(request, &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("\"verified\":false,\"line\":3"));
    }

    #[test]
    fn breakpoints_verify_against_the_line_table() {
        let mut server = Server::new();
        server.line_table = BreakpointMap::from_functions(&[function("main", &[1, 2, 5])]);
        let mut output = Vec::new();
        let request = r#"{"seq":3,"type":"request","command":"setBreakpoints","arguments":{"source":{"path":"a.tr"},"breakpoints":[{"line":2},{"line":4}]}}"#;
        server.handle(request, &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("\"verified\":true,\"line\":2"));
        assert!(text.contains("\"verified\":false,\"line\":4"));
    }

    #[test]
    fn unsupported_command_gets_an_error_response() {
        let mut server = Server::new();
        let mut output = Vec::new();
        let request = r#"{"seq":4,"type":"request","command":"pause","arguments":{}}"#;
        server.handle(request, &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("\"success\":false"));
        assert!(text.contains("pause is not supported"));
    }

    // -- Live VM hook -------------------------------------------------------

    fn compile_source(source: &str) -> CompiledProgram {
        let tokens = crate::lexer::tokenize(source).expect("tokenize");
        let program = crate::parser::parse(tokens).expect("parse");
        let typed = crate::analyzer::analyze(&program).expect("analyze");
        bytecode::Compiler::new().compile(&typed).expect("compile")
    }

    /// Hook that records stops and optionally steps once after the first one.
    struct RecordingHook {
        state: DebugState,
        stops: Rc<RefCell<Vec<(u32, usize)>>>,
        limit: usize,
        step: Option<RunMode>,
    }

    impl DebugHook for RecordingHook {
        fn on_step(&mut self, view: &DebugView<'_>) -> DebugAction {
            let Some(current) = view.current() else {
                return DebugAction::Continue;
            };
            if !self
                .state
                .should_stop(current.function_index, current.ip, current.line, current.depth)
            {
                return DebugAction::Continue;
            }
            let count = {
                let mut stops = self.stops.borrow_mut();
                stops.push((current.line, current.depth));
                stops.len()
            };
            if count >= self.limit {
                return DebugAction::Abort;
            }
            let mode = if count == 1 {
                self.step.unwrap_or(RunMode::Continue)
            } else {
                RunMode::Continue
            };
            self.state.begin_step(mode, current.depth, current.line);
            DebugAction::Continue
        }
    }

    fn line_table(compiled: &CompiledProgram, line: u32) -> BreakpointMap {
        BreakpointMap::from_functions(&compiled.functions).filter_lines(&[line])
    }

    #[test]
    fn breakpoint_in_a_loop_stops_each_iteration() {
        let compiled = compile_source(
            "public fn main(): void {\n    var i: int = 0;\n    while (i < 3) {\n        i = i + 1;\n    }\n}\n",
        );
        let stops = Rc::new(RefCell::new(Vec::new()));
        let hook = RecordingHook {
            state: DebugState {
                mode: RunMode::Continue,
                breakpoints: line_table(&compiled, 4),
                ..DebugState::default()
            },
            stops: Rc::clone(&stops),
            limit: 3,
            step: None,
        };
        let mut vm = bytecode::Vm::new();
        vm.load_program(compiled);
        vm.set_debug_hook(Some(Box::new(hook)));
        let _ = vm.run(); // aborts after the third stop

        let stops = stops.borrow();
        assert_eq!(stops.len(), 3, "one stop per loop iteration: {:?}", stops);
        assert!(stops.iter().all(|(line, _)| *line == 4));
    }

    #[test]
    fn step_over_moves_to_the_next_line() {
        let compiled = compile_source(
            "public fn main(): void {\n    var a: int = 1;\n    var b: int = a + 1;\n    var c: int = b + 1;\n}\n",
        );
        let stops = Rc::new(RefCell::new(Vec::new()));
        let hook = RecordingHook {
            state: DebugState {
                mode: RunMode::Continue,
                breakpoints: line_table(&compiled, 2),
                ..DebugState::default()
            },
            stops: Rc::clone(&stops),
            limit: 2,
            step: Some(RunMode::StepOver),
        };
        let mut vm = bytecode::Vm::new();
        vm.load_program(compiled);
        vm.set_debug_hook(Some(Box::new(hook)));
        let _ = vm.run();

        let stops = stops.borrow();
        assert_eq!(stops.len(), 2, "{:?}", stops);
        assert_eq!(stops[0].0, 2);
        assert_eq!(stops[1].0, 3, "step over advances to the next line");
    }

    #[test]
    fn paused_frame_locals_are_served_as_variables() {
        let compiled = compile_source(
            "public fn main(): void {\n    var x: int = 42;\n    x = x + 1;\n}\n",
        );
        let shared = Arc::new(Shared::new());
        {
            let mut state = shared.state();
            state.mode = RunMode::Continue;
            state.breakpoints = line_table(&compiled, 3);
        }
        let out: Output = Arc::new(Mutex::new(Box::new(io::sink())));
        let (sender, receiver) = mpsc::channel();
        let worker_shared = Arc::clone(&shared);
        let worker = thread::spawn(move || {
            let mut vm = bytecode::Vm::new();
            vm.load_program(compiled);
            vm.set_debug_hook(Some(Box::new(DapHook {
                shared: worker_shared,
                out,
                commands: receiver,
                entry_pending: false,
            })));
            let _ = vm.run(); // disconnect aborts the run
        });
        // The hook stops at line 3; disconnect resumes it into an abort.
        sender.send(WorkerCommand::Disconnect).unwrap();
        worker.join().unwrap();

        let snapshot = shared.state().snapshot.clone().expect("stopped at line 3");
        assert_eq!(snapshot.frames[0].line, 3);
        assert!(
            snapshot.frames[0]
                .locals
                .iter()
                .any(|local| local.name == "local0" && local.value == "42"),
            "{:?}",
            snapshot.frames[0].locals
        );

        // The front end serves those locals through `variables`.
        let mut server = Server::new();
        server.shared = Arc::clone(&shared);
        let mut output = Vec::new();
        let request = r#"{"seq":5,"type":"request","command":"variables","arguments":{"variablesReference":1}}"#;
        server.handle(request, &mut output).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("\"name\":\"local0\""), "{}", text);
        assert!(text.contains("\"value\":\"42\""), "{}", text);
    }
}
