// Bytecode verification.
//
// Runs before a compiled program is executed (see `Vm::load_program`). It
// decodes every instruction from the opcode table, checks that operands which
// name jumps, locals, globals, functions and strings are in range, and walks
// the control-flow graph propagating the abstract stack height to catch
// underflow, merge-point mismatches and falling off the end of a function.
//
// The pass is deliberately conservative: opcodes whose stack effect depends on
// runtime values (the pattern-match opcodes) are treated as "unknown height"
// rather than guessed, so a valid program is never rejected on a false
// positive. Everything else is modelled from what the VM actually does.

use std::collections::{HashMap, VecDeque};
use std::fmt;

use super::chunk::Chunk;
use super::compiler::CompiledProgram;
use super::frame::FunctionDef;
use super::opcodes::OpCode;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// What went wrong while verifying one function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyErrorKind {
    /// An instruction's operands run past the end of the chunk.
    TruncatedInstruction {
        ip: usize,
        operand_bytes: usize,
        available: usize,
    },
    /// The byte at `ip` is not a defined opcode.
    InvalidOpcode { ip: usize, byte: u8 },
    /// A relative jump points outside `[0, code_len)`.
    JumpOutOfRange { ip: usize, target: i64 },
    /// A jump (or handler target) does not land on an instruction boundary.
    JumpNotBoundary { ip: usize, target: usize },
    /// A local slot index is not below the function's `local_count`.
    LocalIndexOutOfRange {
        ip: usize,
        index: u16,
        local_count: usize,
    },
    /// A global slot index is not below the program's `global_count`.
    GlobalIndexOutOfRange {
        ip: usize,
        index: u16,
        global_count: usize,
    },
    /// A function index is not below the function table length.
    FunctionIndexOutOfRange {
        ip: usize,
        index: u16,
        function_count: usize,
    },
    /// A string-table index is not below the chunk's string count.
    StringIndexOutOfRange {
        ip: usize,
        index: u16,
        string_count: usize,
    },
    /// An opcode popped more values than the path had on the stack.
    StackUnderflow {
        ip: usize,
        needed: usize,
        available: usize,
    },
    /// Two control-flow paths reach the same instruction with different
    /// stack heights.
    StackHeightMismatch {
        ip: usize,
        expected: usize,
        found: usize,
    },
    /// Execution can run past the last instruction (a function that should
    /// return a value ends without `RET`/`JMP`/`THROW`/`TAIL_CALL`).
    FallsOffEnd { ip: usize },
}

impl fmt::Display for VerifyErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TruncatedInstruction { ip, operand_bytes, available } => write!(
                f,
                "operand out of bounds: instruction at ip {} needs {} operand bytes but only {} remain",
                ip, operand_bytes, available
            ),
            Self::InvalidOpcode { ip, byte } => {
                write!(f, "invalid opcode 0x{:02x} at ip {}", byte, ip)
            }
            Self::JumpOutOfRange { ip, target } => write!(
                f,
                "jump at ip {} targets {}, outside the chunk",
                ip, target
            ),
            Self::JumpNotBoundary { ip, target } => write!(
                f,
                "jump at ip {} targets {}, which is not an instruction boundary",
                ip, target
            ),
            Self::LocalIndexOutOfRange { ip, index, local_count } => write!(
                f,
                "local index {} at ip {} is out of range (local_count {})",
                index, ip, local_count
            ),
            Self::GlobalIndexOutOfRange { ip, index, global_count } => write!(
                f,
                "global index {} at ip {} is out of range (global_count {})",
                index, ip, global_count
            ),
            Self::FunctionIndexOutOfRange { ip, index, function_count } => write!(
                f,
                "function index {} at ip {} is out of range (function_count {})",
                index, ip, function_count
            ),
            Self::StringIndexOutOfRange { ip, index, string_count } => write!(
                f,
                "string index {} at ip {} is out of range (string_count {})",
                index, ip, string_count
            ),
            Self::StackUnderflow { ip, needed, available } => write!(
                f,
                "stack underflow at ip {}: needs {} value(s), only {} on the stack",
                ip, needed, available
            ),
            Self::StackHeightMismatch { ip, expected, found } => write!(
                f,
                "stack height mismatch at ip {}: one path has {}, another has {}",
                ip, expected, found
            ),
            Self::FallsOffEnd { ip } => write!(
                f,
                "execution falls off the end of the function after ip {}",
                ip
            ),
        }
    }
}

/// A verification failure tied to the function it occurred in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyError {
    pub function_index: usize,
    pub function_name: String,
    pub ip: usize,
    pub kind: VerifyErrorKind,
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "bytecode verification failed in function #{} '{}' at ip {}: {}",
            self.function_index, self.function_name, self.ip, self.kind
        )
    }
}

impl std::error::Error for VerifyError {}

// ---------------------------------------------------------------------------
// Public entry points
// ---------------------------------------------------------------------------

/// Whether bytecode verification should run for this process.
///
/// Enabled by default. Set `TITRATE_SKIP_BYTECODE_VERIFY=1` (or `true`/`yes`/`on`)
/// to skip it for trusted internal bytecode.
pub fn verification_enabled() -> bool {
    match std::env::var("TITRATE_SKIP_BYTECODE_VERIFY") {
        Ok(value) => !matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => true,
    }
}

/// Verify every compiled function in a program.
pub fn verify_program(program: &CompiledProgram) -> Result<(), VerifyError> {
    let function_count = program.functions.len();
    for (index, function) in program.functions.iter().enumerate() {
        verify_function(index, function, function_count, program.global_count)?;
    }
    Ok(())
}

/// Verify a single compiled function.
pub fn verify_function(
    function_index: usize,
    function: &FunctionDef,
    function_count: usize,
    global_count: usize,
) -> Result<(), VerifyError> {
    let chunk = &function.chunk;
    // An empty chunk is never executed as-is (some placeholder functions carry
    // no code); nothing to verify and nothing that could be rejected.
    if chunk.code.is_empty() {
        return Ok(());
    }

    let wrap = |kind: VerifyErrorKind| VerifyError {
        function_index,
        function_name: function.name.clone(),
        ip: match &kind {
            VerifyErrorKind::InvalidOpcode { ip, .. }
            | VerifyErrorKind::JumpOutOfRange { ip, .. }
            | VerifyErrorKind::JumpNotBoundary { ip, .. }
            | VerifyErrorKind::LocalIndexOutOfRange { ip, .. }
            | VerifyErrorKind::GlobalIndexOutOfRange { ip, .. }
            | VerifyErrorKind::FunctionIndexOutOfRange { ip, .. }
            | VerifyErrorKind::StringIndexOutOfRange { ip, .. }
            | VerifyErrorKind::StackUnderflow { ip, .. }
            | VerifyErrorKind::StackHeightMismatch { ip, .. }
            | VerifyErrorKind::FallsOffEnd { ip } => *ip,
            VerifyErrorKind::TruncatedInstruction { ip, .. } => *ip,
        },
        kind,
    };

    let instrs = decode(chunk).map_err(wrap)?;
    let boundaries: HashMap<usize, usize> = instrs
        .iter()
        .enumerate()
        .map(|(i, instr)| (instr.ip, i))
        .collect();

    for instr in &instrs {
        check_operands(
            instr,
            chunk,
            &boundaries,
            function_count,
            global_count,
            function.local_count,
        )
        .map_err(wrap)?;
    }

    stack_analysis(&instrs, &boundaries, chunk.code.len(), function.local_count).map_err(wrap)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Decoding
// ---------------------------------------------------------------------------

struct Instr {
    ip: usize,
    op: OpCode,
    operands: Vec<u8>,
}

impl Instr {
    fn len(&self) -> usize {
        1 + self.operands.len()
    }
}

fn decode(chunk: &Chunk) -> Result<Vec<Instr>, VerifyErrorKind> {
    let code = &chunk.code;
    let mut instrs = Vec::new();
    let mut ip = 0;
    while ip < code.len() {
        let byte = code[ip];
        let op = OpCode::try_from(byte).map_err(|byte| VerifyErrorKind::InvalidOpcode { ip, byte })?;
        let size = op.operand_size();
        let start = ip + 1;
        let end = start + size;
        if end > code.len() {
            return Err(VerifyErrorKind::TruncatedInstruction {
                ip,
                operand_bytes: size,
                available: code.len() - start,
            });
        }
        instrs.push(Instr {
            ip,
            op,
            operands: code[start..end].to_vec(),
        });
        ip = end;
    }
    Ok(instrs)
}

// Operand readers. The decoder guarantees the operand slice is exactly the
// width the opcode declares, so these offsets are always in bounds for the
// opcodes that use them.
fn u16_at(o: &[u8], i: usize) -> u16 {
    u16::from_be_bytes([o[i], o[i + 1]])
}

fn i32_at(o: &[u8], i: usize) -> i32 {
    i32::from_be_bytes([o[i], o[i + 1], o[i + 2], o[i + 3]])
}

fn u32_at(o: &[u8], i: usize) -> u32 {
    u32::from_be_bytes([o[i], o[i + 1], o[i + 2], o[i + 3]])
}

// ---------------------------------------------------------------------------
// Operand validation
// ---------------------------------------------------------------------------

fn check_jump(
    ip: usize,
    len: usize,
    offset: i32,
    code_len: usize,
    boundaries: &HashMap<usize, usize>,
) -> Result<(), VerifyErrorKind> {
    let target = (ip + len) as i64 + offset as i64;
    if target < 0 || target >= code_len as i64 {
        return Err(VerifyErrorKind::JumpOutOfRange { ip, target });
    }
    let target = target as usize;
    if !boundaries.contains_key(&target) {
        return Err(VerifyErrorKind::JumpNotBoundary { ip, target });
    }
    Ok(())
}

fn check_string(ip: usize, index: u16, chunk: &Chunk) -> Result<(), VerifyErrorKind> {
    if index as usize >= chunk.strings.len() {
        return Err(VerifyErrorKind::StringIndexOutOfRange {
            ip,
            index,
            string_count: chunk.strings.len(),
        });
    }
    Ok(())
}

fn check_local(ip: usize, index: u16, local_count: usize) -> Result<(), VerifyErrorKind> {
    if index as usize >= local_count {
        return Err(VerifyErrorKind::LocalIndexOutOfRange {
            ip,
            index,
            local_count,
        });
    }
    Ok(())
}

fn check_function(ip: usize, index: u16, function_count: usize) -> Result<(), VerifyErrorKind> {
    if index as usize >= function_count {
        return Err(VerifyErrorKind::FunctionIndexOutOfRange {
            ip,
            index,
            function_count,
        });
    }
    Ok(())
}

fn check_operands(
    instr: &Instr,
    chunk: &Chunk,
    boundaries: &HashMap<usize, usize>,
    function_count: usize,
    global_count: usize,
    local_count: usize,
) -> Result<(), VerifyErrorKind> {
    let ip = instr.ip;
    let o = &instr.operands;
    match instr.op {
        // Local slots.
        OpCode::LOAD_LOCAL
        | OpCode::STORE_LOCAL
        | OpCode::CAPTURE_LOCAL
        | OpCode::CLOSURE_CAPTURE => check_local(ip, o[0] as u16, local_count)?,

        // Globals.
        OpCode::LOAD_GLOBAL | OpCode::STORE_GLOBAL => {
            let index = u16_at(o, 0);
            if index as usize >= global_count {
                return Err(VerifyErrorKind::GlobalIndexOutOfRange {
                    ip,
                    index,
                    global_count,
                });
            }
        }

        // Function references.
        OpCode::CALL
        | OpCode::TAIL_CALL
        | OpCode::CALL_SUPER
        | OpCode::CLOSURE_NEW
        | OpCode::CLOSURE_NEW_CAPTURED => check_function(ip, u16_at(o, 0), function_count)?,

        // String-table references.
        OpCode::PUSH_STRING
        | OpCode::GET_FIELD
        | OpCode::SET_FIELD
        | OpCode::INVOKE_VIRTUAL
        | OpCode::INVOKE_OPERATOR
        | OpCode::INSTANCE_OF
        | OpCode::MATCH_ENUM => check_string(ip, u16_at(o, 0), chunk)?,
        OpCode::ENUM_NEW => {
            check_string(ip, u16_at(o, 0), chunk)?;
            check_string(ip, u16_at(o, 2), chunk)?;
        }
        OpCode::STATIC_CALL => {
            check_string(ip, u16_at(o, 0), chunk)?;
            check_string(ip, u16_at(o, 2), chunk)?;
        }

        // Relative jumps.
        OpCode::JMP | OpCode::JMP_IF_FALSE | OpCode::JMP_IF_TRUE | OpCode::ITER_NEXT => {
            check_jump(ip, instr.len(), i32_at(o, 0), chunk.code.len(), boundaries)?;
        }

        // Absolute exception-handler target.
        OpCode::PUSH_HANDLER => {
            let target = u32_at(o, 0) as usize;
            if target >= chunk.code.len() {
                return Err(VerifyErrorKind::JumpOutOfRange {
                    ip,
                    target: target as i64,
                });
            }
            if !boundaries.contains_key(&target) {
                return Err(VerifyErrorKind::JumpNotBoundary { ip, target });
            }
        }

        _ => {}
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Stack analysis
// ---------------------------------------------------------------------------

/// Abstract stack height state for one instruction.
#[derive(Clone, Copy, PartialEq, Eq)]
enum St {
    Unvisited,
    Known(usize),
    /// Height could not be determined (a runtime-dependent opcode was on the
    /// path); merges involving this never report a mismatch.
    Unknown,
}

/// The stack behaviour of one opcode.
enum Flow {
    /// Pops `pops`, pushes `pushes`, falls through.
    Linear { pops: usize, pushes: usize },
    /// Unconditional jump; pops `pops` first.
    Jump { pops: usize },
    /// Conditional jump; pops `pops`, both branches continue.
    CondJump { pops: usize },
    /// Iterator probe: fallthrough keeps the value, the jump pops it.
    IterNext,
    /// Returns / throws / tail-calls: pops `pops`, no successors.
    Terminal { pops: usize },
    /// Runtime-dependent effect; only the minimum pops are known.
    Unknown { min_pops: usize },
}

impl Flow {
    fn min_pops(&self) -> usize {
        match self {
            Flow::Linear { pops, .. }
            | Flow::Jump { pops }
            | Flow::CondJump { pops }
            | Flow::Terminal { pops } => *pops,
            Flow::IterNext => 1,
            Flow::Unknown { min_pops } => *min_pops,
        }
    }
}

fn classify(op: OpCode, o: &[u8]) -> Flow {
    use Flow::*;
    match op {
        // -- Constants ------------------------------------------------------
        OpCode::PUSH_I8
        | OpCode::PUSH_I16
        | OpCode::PUSH_I32
        | OpCode::PUSH_I64
        | OpCode::PUSH_F32
        | OpCode::PUSH_F64
        | OpCode::PUSH_BOOL
        | OpCode::PUSH_CHAR
        | OpCode::PUSH_STRING
        | OpCode::PUSH_NULL
        | OpCode::PUSH_VOID => Linear { pops: 0, pushes: 1 },

        // -- Stack ----------------------------------------------------------
        OpCode::POP => Linear { pops: 1, pushes: 0 },
        OpCode::DUP => Linear { pops: 1, pushes: 2 },
        OpCode::SWAP => Linear { pops: 2, pushes: 2 },

        // -- Arithmetic / bitwise ------------------------------------------
        OpCode::ADD_I32
        | OpCode::ADD_I64
        | OpCode::ADD_F32
        | OpCode::ADD_F64
        | OpCode::SUB_I32
        | OpCode::SUB_I64
        | OpCode::SUB_F32
        | OpCode::SUB_F64
        | OpCode::MUL_I32
        | OpCode::MUL_I64
        | OpCode::MUL_F32
        | OpCode::MUL_F64
        | OpCode::DIV_I32
        | OpCode::DIV_I64
        | OpCode::DIV_F32
        | OpCode::DIV_F64
        | OpCode::MOD_I32
        | OpCode::MOD_I64
        | OpCode::MOD_F32
        | OpCode::MOD_F64
        | OpCode::BITAND_I32
        | OpCode::BITAND_I64
        | OpCode::BITOR_I32
        | OpCode::BITOR_I64
        | OpCode::BITXOR_I32
        | OpCode::BITXOR_I64
        | OpCode::SHL_I32
        | OpCode::SHL_I64
        | OpCode::SHR_I32
        | OpCode::SHR_I64
        | OpCode::USHR_I32
        | OpCode::USHR_I64 => Linear { pops: 2, pushes: 1 },

        OpCode::NEG_I32
        | OpCode::NEG_I64
        | OpCode::NEG_F32
        | OpCode::NEG_F64
        | OpCode::BITNOT_I32
        | OpCode::BITNOT_I64 => Linear { pops: 1, pushes: 1 },

        // -- Comparison ------------------------------------------------------
        OpCode::EQ_I32
        | OpCode::EQ_I64
        | OpCode::EQ_F32
        | OpCode::EQ_F64
        | OpCode::EQ_BOOL
        | OpCode::EQ_CHAR
        | OpCode::EQ_STRING
        | OpCode::NE_I32
        | OpCode::NE_I64
        | OpCode::NE_F32
        | OpCode::NE_F64
        | OpCode::LT_I32
        | OpCode::LT_I64
        | OpCode::LT_F32
        | OpCode::LT_F64
        | OpCode::LE_I32
        | OpCode::LE_I64
        | OpCode::LE_F32
        | OpCode::LE_F64
        | OpCode::GT_I32
        | OpCode::GT_I64
        | OpCode::GT_F32
        | OpCode::GT_F64
        | OpCode::GE_I32
        | OpCode::GE_I64
        | OpCode::GE_F32
        | OpCode::GE_F64 => Linear { pops: 2, pushes: 1 },

        // -- Logic -----------------------------------------------------------
        OpCode::AND | OpCode::OR => Linear { pops: 2, pushes: 1 },
        OpCode::NOT => Linear { pops: 1, pushes: 1 },

        // -- String ----------------------------------------------------------
        OpCode::STR_CONCAT | OpCode::STR_CONCAT_RIGHT | OpCode::STR_CONCAT_LEFT => {
            Linear { pops: 2, pushes: 1 }
        }

        // -- Control flow ----------------------------------------------------
        OpCode::JMP => Jump { pops: 0 },
        OpCode::JMP_IF_FALSE | OpCode::JMP_IF_TRUE => CondJump { pops: 1 },
        OpCode::CALL | OpCode::CALL_NATIVE => Linear {
            pops: o[2] as usize,
            pushes: 1,
        },
        OpCode::TAIL_CALL => Terminal {
            pops: o[2] as usize,
        },
        OpCode::RET => Terminal { pops: 1 },

        // -- Variables -------------------------------------------------------
        OpCode::LOAD_LOCAL | OpCode::LOAD_UPVALUE | OpCode::LOAD_GLOBAL => {
            Linear { pops: 0, pushes: 1 }
        }
        OpCode::STORE_LOCAL | OpCode::STORE_UPVALUE | OpCode::STORE_GLOBAL => {
            Linear { pops: 1, pushes: 0 }
        }

        // -- Objects ---------------------------------------------------------
        OpCode::NEW => Linear {
            pops: o[2] as usize,
            pushes: 1,
        },
        OpCode::INVOKE_VIRTUAL | OpCode::INVOKE_OPERATOR => Linear {
            pops: o[2] as usize + 1,
            pushes: 1,
        },
        OpCode::GET_FIELD => Linear { pops: 1, pushes: 1 },
        OpCode::SET_FIELD => Linear { pops: 2, pushes: 1 },

        // -- Arrays ----------------------------------------------------------
        OpCode::ARRAY_NEW => Linear {
            pops: u16_at(o, 0) as usize,
            pushes: 1,
        },
        OpCode::ARRAY_GET => Linear { pops: 2, pushes: 1 },
        OpCode::ARRAY_SET => Linear { pops: 3, pushes: 1 },
        OpCode::ARRAY_LEN => Linear { pops: 1, pushes: 1 },

        // -- Ownership -------------------------------------------------------
        OpCode::BOX_VALUE
        | OpCode::UNBOX_VALUE
        | OpCode::REGION_ALLOC
        | OpCode::REF_IMMUTABLE
        | OpCode::REF_MUTABLE
        | OpCode::DEREF => Linear { pops: 1, pushes: 1 },
        OpCode::FREE_REGION => Linear { pops: 0, pushes: 0 },

        // -- Enum ------------------------------------------------------------
        OpCode::ENUM_NEW => Linear {
            pops: o[4] as usize,
            pushes: 1,
        },

        // -- Result ----------------------------------------------------------
        // UNWRAP_OR_PROPAGATE returns from the function on the Err path; the
        // continuing path is the Ok one, which is net zero.
        OpCode::RESULT_OK | OpCode::RESULT_ERR | OpCode::UNWRAP_OR_PROPAGATE => {
            Linear { pops: 1, pushes: 1 }
        }

        // -- Cast ------------------------------------------------------------
        OpCode::CAST => Linear { pops: 1, pushes: 1 },

        // -- Iteration -------------------------------------------------------
        OpCode::ITER_NEXT => IterNext,

        // -- Pattern matching ------------------------------------------------
        // Variadic: the number of values pushed depends on the runtime
        // variant/result, so the height becomes unknown rather than guessed.
        OpCode::MATCH_ENUM | OpCode::MATCH_OK | OpCode::MATCH_ERR => Unknown { min_pops: 1 },

        // -- Static calls ----------------------------------------------------
        OpCode::STATIC_CALL => Linear {
            pops: o[4] as usize,
            pushes: 1,
        },

        // -- Type narrowing --------------------------------------------------
        OpCode::TYPE_CHECK | OpCode::INSTANCE_OF => Linear { pops: 1, pushes: 1 },

        // -- Super constructor call ------------------------------------------
        OpCode::CALL_SUPER => Linear {
            pops: o[2] as usize + 1,
            pushes: 1,
        },

        // -- Closures --------------------------------------------------------
        OpCode::CLOSURE_NEW => Linear {
            pops: o[2] as usize,
            pushes: 1,
        },
        OpCode::GET_UPVALUE => Linear { pops: 0, pushes: 1 },
        OpCode::SET_UPVALUE => Linear { pops: 1, pushes: 0 },
        OpCode::TUPLE_NEW => Linear {
            pops: u16_at(o, 0) as usize,
            pushes: 1,
        },
        OpCode::TUPLE_GET => Linear { pops: 1, pushes: 1 },
        OpCode::CLOSURE_NEW_CAPTURED => Linear {
            pops: o[2] as usize,
            pushes: 1,
        },
        OpCode::CLOSURE_CAPTURE | OpCode::CAPTURE_LOCAL => Linear { pops: 0, pushes: 1 },

        // -- Closure call ----------------------------------------------------
        OpCode::CALL_CLOSURE => Linear {
            pops: o[0] as usize + 1,
            pushes: 1,
        },

        // -- Exception handling ----------------------------------------------
        OpCode::THROW => Terminal { pops: 1 },
        OpCode::PUSH_HANDLER | OpCode::POP_HANDLER => Linear { pops: 0, pushes: 0 },
    }
}

#[allow(clippy::too_many_arguments)]
fn merge_successor(
    state: &mut [St],
    work: &mut VecDeque<usize>,
    boundaries: &HashMap<usize, usize>,
    instrs: &[Instr],
    code_len: usize,
    from_ip: usize,
    target_ip: usize,
    new_height: Option<usize>,
) -> Result<(), VerifyErrorKind> {
    if target_ip >= code_len {
        return Err(VerifyErrorKind::FallsOffEnd { ip: from_ip });
    }
    let idx = match boundaries.get(&target_ip) {
        Some(&idx) => idx,
        None => {
            return Err(VerifyErrorKind::JumpNotBoundary {
                ip: from_ip,
                target: target_ip,
            })
        }
    };
    let new_st = match new_height {
        Some(h) => St::Known(h),
        None => St::Unknown,
    };
    match state[idx] {
        St::Unvisited => {
            state[idx] = new_st;
            work.push_back(idx);
        }
        St::Known(existing) => match new_st {
            St::Known(found) if found != existing => {
                return Err(VerifyErrorKind::StackHeightMismatch {
                    ip: instrs[idx].ip,
                    expected: existing,
                    found,
                });
            }
            St::Unknown => {
                state[idx] = St::Unknown;
                work.push_back(idx);
            }
            _ => {}
        },
        St::Unknown => {}
    }
    Ok(())
}

fn stack_analysis(
    instrs: &[Instr],
    boundaries: &HashMap<usize, usize>,
    code_len: usize,
    entry_height: usize,
) -> Result<(), VerifyErrorKind> {
    let mut state = vec![St::Unvisited; instrs.len()];
    let mut work = VecDeque::new();
    state[0] = St::Known(entry_height);
    work.push_back(0);

    while let Some(idx) = work.pop_front() {
        let height = match state[idx] {
            St::Known(h) => Some(h),
            St::Unknown => None,
            St::Unvisited => continue,
        };
        let instr = &instrs[idx];
        let flow = classify(instr.op, &instr.operands);

        if let Some(h) = height {
            let needed = flow.min_pops();
            if h < needed {
                return Err(VerifyErrorKind::StackUnderflow {
                    ip: instr.ip,
                    needed,
                    available: h,
                });
            }
        }

        let next_ip = instr.ip + instr.len();
        match flow {
            Flow::Linear { pops, pushes } => {
                let nh = height.map(|h| h - pops + pushes);
                merge_successor(
                    &mut state, &mut work, boundaries, instrs, code_len, instr.ip, next_ip, nh,
                )?;
            }
            Flow::Jump { pops } => {
                let target = jump_target(instr);
                let nh = height.map(|h| h - pops);
                merge_successor(
                    &mut state, &mut work, boundaries, instrs, code_len, instr.ip, target, nh,
                )?;
            }
            Flow::CondJump { pops } => {
                let target = jump_target(instr);
                let nh = height.map(|h| h - pops);
                merge_successor(
                    &mut state, &mut work, boundaries, instrs, code_len, instr.ip, target, nh,
                )?;
                merge_successor(
                    &mut state, &mut work, boundaries, instrs, code_len, instr.ip, next_ip, nh,
                )?;
            }
            Flow::IterNext => {
                let target = jump_target(instr);
                merge_successor(
                    &mut state,
                    &mut work,
                    boundaries,
                    instrs,
                    code_len,
                    instr.ip,
                    target,
                    height.map(|h| h - 1),
                )?;
                merge_successor(
                    &mut state, &mut work, boundaries, instrs, code_len, instr.ip, next_ip, height,
                )?;
            }
            Flow::Terminal { .. } => {}
            Flow::Unknown { .. } => {
                merge_successor(
                    &mut state, &mut work, boundaries, instrs, code_len, instr.ip, next_ip, None,
                )?;
            }
        }
    }
    Ok(())
}

fn jump_target(instr: &Instr) -> usize {
    let after = instr.ip + instr.len();
    (after as i64 + i32_at(&instr.operands, 0) as i64) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytecode::frame::FunctionDef;

    fn function(name: &str, local_count: usize, chunk: Chunk) -> FunctionDef {
        FunctionDef {
            name: name.to_string(),
            arity: 0,
            chunk,
            is_method: false,
            is_constructor: false,
            local_count,
            param_types: Vec::new(),
        }
    }

    fn program(functions: Vec<FunctionDef>) -> CompiledProgram {
        CompiledProgram {
            functions,
            classes: Vec::new(),
            enums: Vec::new(),
            native_names: Vec::new(),
            global_count: 16,
        }
    }

    fn verify_one(chunk: Chunk, local_count: usize) -> Result<(), VerifyError> {
        verify_program(&program(vec![function("test", local_count, chunk)]))
    }

    fn simple_returning_chunk() -> Chunk {
        let mut chunk = Chunk::new();
        chunk.write_opcode(OpCode::PUSH_VOID, 0);
        chunk.write_opcode(OpCode::RET, 0);
        chunk
    }

    #[test]
    fn valid_minimal_function_passes() {
        verify_one(simple_returning_chunk(), 0).expect("valid chunk");
    }

    #[test]
    fn bad_jump_target_is_rejected() {
        let mut chunk = Chunk::new();
        chunk.write_opcode(OpCode::JMP, 0);
        chunk.write_i32(100, 0);
        let err = verify_one(chunk, 0).expect_err("out-of-range jump");
        assert!(matches!(err.kind, VerifyErrorKind::JumpOutOfRange { .. }));
    }

    #[test]
    fn jump_to_non_boundary_is_rejected() {
        let mut chunk = Chunk::new();
        chunk.write_opcode(OpCode::JMP, 0);
        chunk.write_i32(1, 0); // target = 5 + 1 = 6, inside the PUSH_I32 below
        chunk.write_opcode(OpCode::PUSH_I32, 0);
        chunk.write_i32(0, 0);
        chunk.write_opcode(OpCode::POP, 0);
        chunk.write_opcode(OpCode::PUSH_VOID, 0);
        chunk.write_opcode(OpCode::RET, 0);
        let err = verify_one(chunk, 0).expect_err("misaligned jump");
        assert!(matches!(err.kind, VerifyErrorKind::JumpNotBoundary { .. }));
    }

    #[test]
    fn out_of_range_local_is_rejected() {
        let mut chunk = Chunk::new();
        chunk.write_opcode(OpCode::LOAD_LOCAL, 0);
        chunk.write_u8(3, 0);
        chunk.write_opcode(OpCode::POP, 0);
        chunk.write_opcode(OpCode::PUSH_VOID, 0);
        chunk.write_opcode(OpCode::RET, 0);
        let err = verify_one(chunk, 1).expect_err("local index out of range");
        assert!(matches!(err.kind, VerifyErrorKind::LocalIndexOutOfRange { .. }));
    }

    #[test]
    fn stack_underflow_is_rejected() {
        let mut chunk = Chunk::new();
        chunk.write_opcode(OpCode::POP, 0);
        chunk.write_opcode(OpCode::PUSH_VOID, 0);
        chunk.write_opcode(OpCode::RET, 0);
        let err = verify_one(chunk, 0).expect_err("stack underflow");
        assert!(matches!(err.kind, VerifyErrorKind::StackUnderflow { .. }));
    }

    #[test]
    fn merge_height_mismatch_is_rejected() {
        let mut chunk = Chunk::new();
        // 0: PUSH_NULL                (h = 1)
        chunk.write_opcode(OpCode::PUSH_NULL, 0);
        // 1: JMP_IF_FALSE +7  -> target 13 (h = 0)
        chunk.write_opcode(OpCode::JMP_IF_FALSE, 0);
        chunk.write_i32(7, 0);
        // 6: PUSH_NULL                (h = 1)
        chunk.write_opcode(OpCode::PUSH_NULL, 0);
        // 7: PUSH_NULL                (h = 2)
        chunk.write_opcode(OpCode::PUSH_NULL, 0);
        // 8: JMP +0 -> target 13      (h = 2)
        chunk.write_opcode(OpCode::JMP, 0);
        chunk.write_i32(0, 0);
        // 13: merge point
        chunk.write_opcode(OpCode::PUSH_VOID, 0);
        chunk.write_opcode(OpCode::RET, 0);
        let err = verify_one(chunk, 0).expect_err("merge mismatch");
        assert!(matches!(err.kind, VerifyErrorKind::StackHeightMismatch { .. }));
    }
}
