// Control flow, objects, and system opcodes

//! Control flow, object, ownership, pattern-matching, closure and exception
//! opcodes.
//!
//! Invariants:
//! - Operands are read from the current chunk in fixed widths: jumps and
//!   handler targets are `i32`/`u32`, function/class/string indices are `u16`,
//!   local slots and small counts are `u8`. The instruction pointer advances
//!   past every operand before the opcode runs.
//! - Jumps are relative to the position after the offset was read and are
//!   rejected if the target is negative.
//! - `RET`, `CALL_SUPER` and frame-pushing calls keep `frame.base` pointing at
//!   the callee's slot 0 (`this` for methods/constructors); `RET` truncates the
//!   stack back to that base before pushing the result.
//! - Errors are returned as `Err(String)` for the run loop to turn into
//!   `fatal_error`; an opcode that errors must not leave a half-applied frame
//!   or stack change.

use super::super::frame::{ExceptionHandler, Frame};
use super::super::opcodes::{CastTarget, OpCode, TypeTag};
use super::super::value::Value;
use std::cell::RefCell;
use std::rc::Rc;

use super::call_hashmap::pad_values;
use super::Vm;

/// Base class name of a possibly module-qualified, possibly specialized name:
/// `"tt.lang.Optional.Optional__int"` -> `"Optional"`.
///
/// Generic specializations append `__<type>`, so strip that first; then take
/// the last dot-separated segment to drop the module prefix.
fn simple_class_name(name: &str) -> &str {
    let base = name.split("__").next().unwrap_or(name);
    base.rsplit('.').next().unwrap_or(base)
}

/// Whether a runtime type name matches an `is <target>` name: prefix match
/// (generic specializations), module-qualified suffix match, or simple name.
fn name_matches(actual: &str, target: &str) -> bool {
    actual.starts_with(target)
        || actual
            .strip_suffix(target)
            .is_some_and(|prefix| prefix.ends_with('.'))
        || simple_class_name(actual) == target
}

impl Vm {
    /// Whether the runtime class `runtime_name` implements interface `iface`,
    /// directly or through an `extends` chain. Interface lists are expanded
    /// transitively at compile time, so only the class parent chain is walked.
    fn class_implements_interface(&self, runtime_name: &str, iface: &str) -> bool {
        let simple = simple_class_name(runtime_name);
        for (start, cd) in self.classes.iter().enumerate() {
            if simple_class_name(&cd.name) != simple {
                continue;
            }
            let mut seen = std::collections::HashSet::new();
            let mut current = Some(start);
            while let Some(idx) = current {
                if idx >= self.classes.len() || !seen.insert(idx) {
                    break;
                }
                let class = &self.classes[idx];
                if class.interfaces.iter().any(|n| name_matches(n, iface)) {
                    return true;
                }
                current = class.parent.map(|p| p as usize);
            }
        }
        false
    }

    /// Move the instruction pointer by a signed offset, rejecting a negative
    /// target (which would read before the start of the chunk).
    fn apply_relative_jump(&mut self, offset: i32) -> Result<(), String> {
        let ip = self.current_frame().ip as i64;
        let target = ip + offset as i64;
        if target < 0 {
            return Err(format!("Jump target {} is negative", target));
        }
        self.current_frame_mut().ip = target as usize;
        Ok(())
    }

    /// Execute a single control-flow/object/system opcode.
    ///
    /// One opcode per call; operand bytes are consumed via `read_*`, so the
    /// frame's `ip` is only consistent between calls. Pushing a frame (CALL,
    /// NEW constructor, STATIC_CALL, CALL_SUPER, ...) transfers execution to the
    /// callee on the next step, with the caller's state preserved on the stack.
    pub(super) fn step_flow(&mut self, op: OpCode) -> Result<(), String> {
        match op {
            OpCode::JMP => {
                let offset = self.read_i32()?;
                self.apply_relative_jump(offset)?;
            }
            OpCode::JMP_IF_FALSE => {
                let offset = self.read_i32()?;
                let val = self.pop();
                if !val.is_truthy() {
                    self.apply_relative_jump(offset)?;
                }
            }
            OpCode::JMP_IF_TRUE => {
                let offset = self.read_i32()?;
                let val = self.pop();
                if val.is_truthy() {
                    self.apply_relative_jump(offset)?;
                }
            }
            OpCode::CALL => {
                let func_idx = self.read_u16()?;
                let arg_count = self.read_u8()?;
                self.call_function(func_idx, arg_count)?;
            }
            OpCode::TAIL_CALL => {
                let func_idx = self.read_u16()?;
                let arg_count = self.read_u8()?;
                self.tail_call_function(func_idx, arg_count)?;
            }
            OpCode::RET => {
                let return_value = self.pop();
                let frame = match self.frames.pop() {
                    Some(f) => f,
                    None => return Err("RET: no frame to return from".to_string()),
                };
                // If returning from a constructor, the result is the instance ("this")
                let result = if self
                    .functions
                    .get(frame.function_index as usize)
                    .is_some_and(|f| f.is_constructor)
                {
                    self.stack.get(frame.base).cloned().unwrap_or(return_value)
                } else {
                    return_value
                };
                // If this was the last frame, push the return value and we're done
                if self.frames.is_empty() {
                    self.push(result);
                } else {
                    // Trim the callee's locals off the stack
                    self.stack.truncate(frame.base);
                    self.push(result);
                }
            }
            OpCode::CALL_NATIVE => {
                let native_idx = self.read_u16()?;
                let arg_count = self.read_u8()?;
                self.call_native_fn(native_idx, arg_count)?;
            }
            OpCode::CALL_CLOSURE => {
                let arg_count = self.read_u8()?;
                self.call_closure_from_stack(arg_count)?;
            }

            // -- Variables -------------------------------------------------------
            OpCode::LOAD_LOCAL => {
                let slot = self.read_u8()?;
                let base = self.current_frame().base;
                let idx = base + slot as usize;
                if idx < self.stack.len() {
                    let val = self.stack[idx].clone();
                    // Auto-dereference Cell values so that captured locals
                    // read through the shared cell.
                    let val = match &val {
                        Value::Cell(rc) => rc.borrow().clone(),
                        _ => val,
                    };
                    self.push(val);
                } else {
                    // Slot was pre-allocated but popped by end_scope or similar.
                    // Push Null as the default value.
                    self.push(Value::Null);
                }
            }
            OpCode::STORE_LOCAL => {
                let slot = self.read_u8()?;
                let val = self.stack.pop().unwrap_or(Value::Null);
                let base = self.current_frame().base;
                let idx = base + slot as usize;
                // Ensure the stack is large enough to hold this slot.
                // This handles the case where pre-allocated slots were popped
                // by end_scope or other operations.
                while self.stack.len() <= idx {
                    self.stack.push(Value::Null);
                }
                // If the slot holds a Cell (captured local), write through
                // the shared cell so mutations are visible to closures.
                match &self.stack[idx] {
                    Value::Cell(rc) => {
                        *rc.borrow_mut() = val;
                    }
                    _ => {
                        self.stack[idx] = val;
                    }
                }
            }
            OpCode::LOAD_GLOBAL => {
                let idx = self.read_u16()? as usize;
                if idx < self.globals.len() {
                    self.push(self.globals[idx].clone());
                } else {
                    return Err(format!("LOAD_GLOBAL: index {} out of bounds (globals count {})", idx, self.globals.len()));
                }
            }
            OpCode::STORE_GLOBAL => {
                let idx = self.read_u16()? as usize;
                let val = self.stack.pop().unwrap_or(Value::Null);
                if idx < self.globals.len() {
                    self.globals[idx] = val;
                } else {
                    return Err(format!("STORE_GLOBAL: index {} out of bounds (globals count {})", idx, self.globals.len()));
                }
            }
            OpCode::LOAD_UPVALUE => {
                let slot = self.read_u8()? as usize;
                let upvalues = self.current_frame().upvalues.clone();
                match &upvalues {
                    Some(uvs) => {
                        if slot < uvs.len() {
                            self.push(uvs[slot].borrow().clone());
                        } else {
                            return Err(format!(
                                "LOAD_UPVALUE: index {} out of bounds (upvalue count {})",
                                slot,
                                uvs.len()
                            ));
                        }
                    }
                    None => {
                        return Err("LOAD_UPVALUE: no upvalues in current frame".to_string());
                    }
                }
            }
            OpCode::STORE_UPVALUE => {
                let slot = self.read_u8()? as usize;
                let val = self.pop();
                let upvalues = self.current_frame_mut().upvalues.as_mut();
                match upvalues {
                    Some(uvs) => {
                        if slot < uvs.len() {
                            *uvs[slot].borrow_mut() = val;
                        } else {
                            return Err(format!(
                                "STORE_UPVALUE: index {} out of bounds (upvalue count {})",
                                slot,
                                uvs.len()
                            ));
                        }
                    }
                    None => {
                        return Err("STORE_UPVALUE: no upvalues in current frame".to_string());
                    }
                }
            }

            // -- Objects ---------------------------------------------------------
            OpCode::NEW => {
                let class_idx = self.read_u16()?;
                let arg_count = self.read_u8()?;
                self.exec_new(class_idx, arg_count)?;
            }
            OpCode::INVOKE_VIRTUAL => {
                let method_name_idx = self.read_u16()?;
                let arg_count = self.read_u8()?;
                self.invoke_method(method_name_idx, arg_count)?;
            }
            OpCode::INVOKE_OPERATOR => {
                let method_name_idx = self.read_u16()?;
                let arg_count = self.read_u8()?;
                self.invoke_operator(method_name_idx, arg_count)?;
            }
            OpCode::GET_FIELD => {
                let field_name_idx = self.read_u16()?;
                let field_name = self.chunk_string(field_name_idx)?;
                let instance = self.pop();
                match &instance {
                    Value::ClassInstance { fields, .. } => {
                        let val = fields
                            .borrow()
                            .get(&field_name)
                            .cloned()
                            .unwrap_or(Value::Null);
                        self.push(val);
                    }
                    Value::Tuple { elements } => {
                        // Numeric tuple field access: t.0, t.1, ...
                        match field_name.parse::<usize>() {
                            Ok(idx) if idx < elements.len() => {
                                self.push(elements[idx].clone());
                            }
                            _ => {
                                return Err(format!(
                                    "GET_FIELD: invalid tuple index '{}' on tuple of length {}",
                                    field_name, elements.len()
                                ))
                            }
                        }
                    }
                    _ => {
                        return Err(format!(
                            "GET_FIELD: cannot get field '{}' on {:?}",
                            field_name, instance
                        ))
                    }
                }
            }
            OpCode::SET_FIELD => {
                let field_name_idx = self.read_u16()?;
                let field_name = self.chunk_string(field_name_idx)?;
                let instance = self.pop();
                let value = self.pop();
                match &instance {
                    Value::ClassInstance { fields, .. } => {
                        fields.borrow_mut().insert(field_name, value.clone());
                        self.push(value);
                    }
                    _ => {
                        return Err(format!(
                            "SET_FIELD: cannot set field '{}' on {:?}",
                            field_name, instance
                        ))
                    }
                }
            }

            // -- Arrays ----------------------------------------------------------
            OpCode::ARRAY_NEW => {
                let size = self.read_u16()? as usize;
                let mut elements = Vec::with_capacity(size);
                for _ in 0..size {
                    elements.push(Value::Null);
                }
                // Pop `size` values from the stack and fill in reverse order
                for i in (0..size).rev() {
                    elements[i] = self.pop();
                }
                self.push(Value::Array { elements });
            }
            OpCode::ARRAY_GET => {
                let index = self.pop();
                let array = self.pop();
                match (&array, &index) {
                    (Value::String(s), Value::Int(i)) => {
                        let idx = *i as usize;
                        match s.chars().nth(idx) {
                            Some(ch) => self.push(Value::Char(ch)),
                            None => return Err(format!("String index out of bounds: {}", idx)),
                        }
                    }
                    // for-in indices are Long (ARRAY_LEN pushes Long).
                    (Value::String(s), Value::Long(i)) => {
                        let idx = *i as usize;
                        match s.chars().nth(idx) {
                            Some(ch) => self.push(Value::Char(ch)),
                            None => return Err(format!("String index out of bounds: {}", idx)),
                        }
                    }
                    (Value::Array { elements }, Value::Int(i)) => {
                        let idx = *i as usize;
                        if idx < elements.len() {
                            self.push(elements[idx].clone());
                        } else {
                            return Err(format!("Array index out of bounds: {}", idx));
                        }
                    }
                    (Value::Array { elements }, Value::Long(i)) => {
                        let idx = *i as usize;
                        if idx < elements.len() {
                            self.push(elements[idx].clone());
                        } else {
                            return Err(format!("Array index out of bounds: {}", idx));
                        }
                    }
                    // Tuples index like arrays (t[0]); t.0 already works via
                    // GET_FIELD, but the bracket form lowered to ARRAY_GET.
                    (Value::Tuple { elements }, Value::Int(i)) => {
                        let idx = *i as usize;
                        if idx < elements.len() {
                            self.push(elements[idx].clone());
                        } else {
                            return Err(format!("Tuple index out of bounds: {}", idx));
                        }
                    }
                    (Value::Tuple { elements }, Value::Long(i)) => {
                        let idx = *i as usize;
                        if idx < elements.len() {
                            self.push(elements[idx].clone());
                        } else {
                            return Err(format!("Tuple index out of bounds: {}", idx));
                        }
                    }
                    // ArrayList support: get from _elements field
                    (Value::ClassInstance { class_name, fields, .. }, Value::Int(i))
                        if class_name.starts_with("ArrayList") =>
                    {
                        let idx = *i as usize;
                        match fields.borrow().get("_elements") {
                            Some(Value::Array { elements }) => {
                                if idx < elements.len() {
                                    self.push(elements[idx].clone());
                                } else {
                                    return Err(format!("ArrayList index out of bounds: {}", idx));
                                }
                            }
                            _ => return Err("ArrayList has no elements".to_string()),
                        }
                    }
                    (Value::ClassInstance { class_name, fields, .. }, Value::Long(i))
                        if class_name.starts_with("ArrayList") =>
                    {
                        let idx = *i as usize;
                        match fields.borrow().get("_elements") {
                            Some(Value::Array { elements }) => {
                                if idx < elements.len() {
                                    self.push(elements[idx].clone());
                                } else {
                                    return Err(format!("ArrayList index out of bounds: {}", idx));
                                }
                            }
                            _ => return Err("ArrayList has no elements".to_string()),
                        }
                    }
                    // HashMap support: index into the _keys array so
                    // for-in over a map yields its keys.
                    (Value::ClassInstance { class_name, fields, .. }, Value::Int(i))
                        if class_name.starts_with("HashMap") =>
                    {
                        let idx = *i as usize;
                        match fields.borrow().get("_keys") {
                            Some(Value::Array { elements }) => {
                                if idx < elements.len() {
                                    self.push(elements[idx].clone());
                                } else {
                                    return Err(format!("HashMap index out of bounds: {}", idx));
                                }
                            }
                            _ => return Err("HashMap has no keys".to_string()),
                        }
                    }
                    (Value::ClassInstance { class_name, fields, .. }, Value::Long(i))
                        if class_name.starts_with("HashMap") =>
                    {
                        let idx = *i as usize;
                        match fields.borrow().get("_keys") {
                            Some(Value::Array { elements }) => {
                                if idx < elements.len() {
                                    self.push(elements[idx].clone());
                                } else {
                                    return Err(format!("HashMap index out of bounds: {}", idx));
                                }
                            }
                            _ => return Err("HashMap has no keys".to_string()),
                        }
                    }
                    _ => {
                        return Err(format!(
                            "ARRAY_GET: invalid index type on array: {:?}[{:?}]",
                            array, index
                        ))
                    }
                }
            }
            OpCode::ARRAY_SET => {
                let index = self.pop();
                let array = self.pop();
                let value = self.pop();
                match (array, &index) {
                    (Value::Array { elements }, Value::Int(i)) => {
                        let idx = *i as usize;
                        let mut elements = elements;
                        if idx < elements.len() {
                            elements[idx] = value.clone();
                            self.push(Value::Array { elements });
                        } else {
                            return Err(format!("Array index out of bounds: {}", idx));
                        }
                    }
                    (Value::Array { elements }, Value::Long(i)) => {
                        let idx = *i as usize;
                        let mut elements = elements;
                        if idx < elements.len() {
                            elements[idx] = value.clone();
                            self.push(Value::Array { elements });
                        } else {
                            return Err(format!("Array index out of bounds: {}", idx));
                        }
                    }
                    (Value::ClassInstance { class_name, fields, vtable }, Value::Int(i))
                        if class_name.starts_with("ArrayList") =>
                    {
                        let idx = *i as usize;
                        let mut f = fields.borrow_mut();
                        match f.get_mut("_elements") {
                            Some(Value::Array { elements }) => {
                                if idx < elements.len() {
                                    elements[idx] = value.clone();
                                } else {
                                    return Err(format!("ArrayList index out of bounds: {}", idx));
                                }
                            }
                            _ => return Err("ArrayList has no elements".to_string()),
                        }
                        drop(f);
                        self.push(Value::ClassInstance { class_name, fields, vtable });
                    }
                    (Value::ClassInstance { class_name, fields, vtable }, Value::Long(i))
                        if class_name.starts_with("ArrayList") =>
                    {
                        let idx = *i as usize;
                        let mut f = fields.borrow_mut();
                        match f.get_mut("_elements") {
                            Some(Value::Array { elements }) => {
                                if idx < elements.len() {
                                    elements[idx] = value.clone();
                                } else {
                                    return Err(format!("ArrayList index out of bounds: {}", idx));
                                }
                            }
                            _ => return Err("ArrayList has no elements".to_string()),
                        }
                        drop(f);
                        self.push(Value::ClassInstance { class_name, fields, vtable });
                    }
                    (Value::ClassInstance { class_name, fields, vtable }, key)
                        if class_name.starts_with("HashMap") =>
                    {
                        let mut keys = match fields.borrow().get("_keys") {
                            Some(Value::Array { elements }) => elements.clone(),
                            _ => vec![],
                        };
                        let mut values = match fields.borrow().get("_values") {
                            Some(Value::Array { elements }) => elements.clone(),
                            _ => vec![],
                        };
                        pad_values(&keys, &mut values);
                        let mut found = false;
                        for (i, k) in keys.iter().enumerate() {
                            if k == key {
                                values[i] = value.clone();
                                found = true;
                                break;
                            }
                        }
                        if !found {
                            keys.push(key.clone());
                            values.push(value.clone());
                        }
                        let mut f = fields.borrow_mut();
                        f.insert("_keys".to_string(), Value::Array { elements: keys });
                        f.insert("_values".to_string(), Value::Array { elements: values });
                        drop(f);
                        self.push(Value::ClassInstance { class_name, fields, vtable });
                    }
                    (array, index) => {
                        return Err(format!(
                            "ARRAY_SET: invalid index type on array: {:?}[{:?}]",
                            array, index
                        ))
                    }
                }
            }
            OpCode::ARRAY_LEN => {
                let array = self.pop();
                match array {
                    Value::Array { elements } => {
                        self.push(Value::Long(elements.len() as i64));
                    }
                    // for-in over a string iterates Unicode characters; the
                    // index is a character offset, matching String.charAt.
                    Value::String(s) => {
                        self.push(Value::Long(s.chars().count() as i64));
                    }
                    Value::ClassInstance { class_name, fields, .. } if class_name.starts_with("ArrayList") => {
                        match fields.borrow().get("_elements") {
                            Some(Value::Array { elements }) => {
                                self.push(Value::Long(elements.len() as i64));
                            }
                            _ => self.push(Value::Long(0)),
                        }
                    }
                    // HashMap length is its key count so for-in iterates keys.
                    Value::ClassInstance { class_name, fields, .. } if class_name.starts_with("HashMap") => {
                        match fields.borrow().get("_keys") {
                            Some(Value::Array { elements }) => {
                                self.push(Value::Long(elements.len() as i64));
                            }
                            _ => self.push(Value::Long(0)),
                        }
                    }
                    _ => return Err(format!("ARRAY_LEN: not an array: {:?}", array)),
                }
            }

            // -- Ownership -------------------------------------------------------
            OpCode::BOX_VALUE => {
                let val = self.pop();
                self.push(Value::Owned(Box::new(val)));
            }
            OpCode::UNBOX_VALUE => {
                let val = self.pop();
                match val {
                    Value::Owned(inner) => self.push(*inner),
                    _ => return Err(format!("UNBOX_VALUE: not an Owned value: {:?}", val)),
                }
            }
            OpCode::REGION_ALLOC => {
                let val = self.pop();
                let idx = self.heap.len();
                self.heap.push(val);
                if let Some(region) = self.region_stack.last_mut() {
                    region.push(idx);
                }
                self.push(Value::Ref(idx));
            }
            OpCode::FREE_REGION => {
                // Pop the current region and mark its heap slots as freed.
                if let Some(indices) = self.region_stack.pop() {
                    for idx in indices {
                        if idx < self.heap.len() {
                            self.heap[idx] = Value::Null;
                        }
                    }
                }
            }
            OpCode::REF_IMMUTABLE => {
                let val = self.pop();
                let idx = self.heap.len();
                self.heap.push(val);
                self.push(Value::Ref(idx));
            }
            OpCode::REF_MUTABLE => {
                let val = self.pop();
                let idx = self.heap.len();
                self.heap.push(val);
                self.push(Value::Ref(idx));
            }
            OpCode::DEREF => {
                let val = self.pop();
                match val {
                    Value::Ref(idx) => {
                        let heap_val = self.heap.get(idx).cloned().ok_or_else(|| {
                            format!("DEREF: invalid heap reference {}", idx)
                        })?;
                        self.push(heap_val);
                    }
                    Value::Owned(inner) => self.push(*inner),
                    _ => return Err(format!("DEREF: not a Ref or Owned value: {:?}", val)),
                }
            }

            // -- Enum ------------------------------------------------------------
            OpCode::ENUM_NEW => {
                let enum_name_idx = self.read_u16()?;
                let variant_name_idx = self.read_u16()?;
                let field_count = self.read_u8()? as usize;
                let enum_name = self.chunk_string(enum_name_idx)?;
                let variant = self.chunk_string(variant_name_idx)?;
                let mut fields = Vec::with_capacity(field_count);
                for _ in 0..field_count {
                    fields.push(self.pop());
                }
                fields.reverse();
                self.push(Value::EnumInstance {
                    enum_name: enum_name.into(),
                    variant: variant.into(),
                    fields: Box::new(fields),
                });
            }

            // -- Result ----------------------------------------------------------
            OpCode::RESULT_OK => {
                let val = self.pop();
                self.push(Value::ResultOk(Box::new(val)));
            }
            OpCode::RESULT_ERR => {
                let val = self.pop();
                self.push(Value::ResultErr(Box::new(val)));
            }
            OpCode::UNWRAP_OR_PROPAGATE => {
                let val = self.pop();
                match &val {
                    Value::ResultErr(_) => {
                        // Propagate: return from the current function with the Err
                        let frame = match self.frames.pop() {
                            Some(f) => f,
                            None => return Err("UNWRAP_OR_PROPAGATE: no frame to return from".to_string()),
                        };
                        if self.frames.is_empty() {
                            self.push(val);
                        } else {
                            self.stack.truncate(frame.base);
                            self.push(val);
                            // Signal that we need to keep propagating up
                            // We do this by returning from this step and letting
                            // the outer frame encounter the ResultErr on its stack
                            // and continue propagation.
                            // Actually, we should keep popping frames until we find
                            // a handler. The simplest approach: return the Err as
                            // the function's return value. The caller's code will
                            // have another UNWRAP_OR_PROPAGATE if needed.
                            return Ok(());
                        }
                    }
                    Value::ResultOk(inner) => {
                        self.push(*inner.clone());
                    }
                    _ => {
                        return Err(format!(
                            "UNWRAP_OR_PROPAGATE: not a Result: {:?}",
                            val
                        ))
                    }
                }
            }

            // -- Cast ------------------------------------------------------------
            OpCode::CAST => {
                let target_byte = self.read_u8()?;
                let target = CastTarget::try_from(target_byte)
                    .map_err(|v| format!("Unknown cast target: {}", v))?;
                let val = self.pop();
                let result = self.eval_cast(&val, target)?;
                self.push(result);
            }

            // -- Iteration -------------------------------------------------------
            OpCode::ITER_NEXT => {
                let offset = self.read_i32()?;
                // The iterator state is stored as a local variable.
                // We expect the top of stack to hold the iterator value.
                // If it's exhausted (Null or past end), jump by offset.
                // Otherwise push the next element.
                // For simplicity, the compiler manages the iterator counter
                // as a local. The VM just checks: if the value on top is
                // a "sentinel" (Null), jump. Otherwise the value is already
                // the next element.
                let val = self.peek(0);
                if val == Value::Null {
                    // Exhausted – consume the iterator marker and jump
                    self.pop();
                    self.apply_relative_jump(offset)?;
                }
                // If not Null, the value stays on the stack as the iteration value
            }

            // -- Pattern matching ------------------------------------------------
            OpCode::MATCH_ENUM => {
                let variant_name_idx = self.read_u16()?;
                let _offset = self.read_i32()?; // consumed but not used for jumping
                let val = self.pop();
                match &val {
                    Value::EnumInstance { variant, fields, .. } => {
                        let expected_variant = self.chunk_string(variant_name_idx)?;
                        if variant.as_ref() == expected_variant.as_str() {
                            // Match: push the fields as individual values, then true
                            for f in fields.iter() {
                                self.push(f.clone());
                            }
                            self.push(Value::Bool(true));
                        } else {
                            // No match: push false
                            self.push(Value::Bool(false));
                        }
                    }
                    _ => {
                        // Not an enum instance: push false
                        self.push(Value::Bool(false));
                    }
                }
            }
            OpCode::MATCH_OK => {
                let _offset = self.read_i32()?; // consumed but not used for jumping
                let val = self.pop();
                match &val {
                    Value::ResultOk(inner) => {
                        self.push(*inner.clone());
                        self.push(Value::Bool(true));
                    }
                    _ => {
                        // Not ResultOk: push false
                        self.push(Value::Bool(false));
                    }
                }
            }
            OpCode::MATCH_ERR => {
                let _offset = self.read_i32()?; // consumed but not used for jumping
                let val = self.pop();
                match &val {
                    Value::ResultErr(inner) => {
                        self.push(*inner.clone());
                        self.push(Value::Bool(true));
                    }
                    _ => {
                        // Not ResultErr: push false
                        self.push(Value::Bool(false));
                    }
                }
            }

            // -- Static calls ----------------------------------------------------
            OpCode::STATIC_CALL => {
                let class_name_idx = self.read_u16()?;
                let method_name_idx = self.read_u16()?;
                let arg_count = self.read_u8()?;
                self.exec_static_call(class_name_idx, method_name_idx, arg_count)?;
            }

            // -- Type narrowing --------------------------------------------------
            OpCode::TYPE_CHECK => {
                let tag_byte = self.read_u8()?;
                let tag = TypeTag::try_from(tag_byte)
                    .map_err(|v| format!("Unknown type tag: {}", v))?;
                let val = self.pop();
                let matches = self.check_type_tag(&val, tag);
                self.push(Value::Bool(matches));
            }

            // -- Instance-of check (class) ----------------------------------------
            OpCode::INSTANCE_OF => {
                let class_name_idx = self.read_u16()?;
                let class_name = self.chunk_string(class_name_idx)?;
                let val = self.pop();
                let matches = match &val {
                    Value::ClassInstance { class_name: cn, .. } => {
                        // Match by simple class name. Imported classes are
                        // stored with a mangled module-qualified name (e.g.
                        // "tt.lang.Variant"), so we accept both a prefix match
                        // (covers generic specializations like "ArrayList__int")
                        // and a "<module>.<class>" suffix match. A module-
                        // qualified specialization ("tt.lang.Optional.Optional__int")
                        // matches neither, so also compare the base name with
                        // the generic suffix and module prefix removed.
                        // An interface target matches when the runtime class
                        // implements it, directly or through a parent class.
                        name_matches(cn, &class_name)
                            || self.class_implements_interface(cn, &class_name)
                    }
                    Value::EnumInstance { enum_name: en, .. } |
                    Value::EnumVariant { enum_name: en, .. } => {
                        en.as_ref() == class_name.as_str()
                            || en.starts_with(class_name.as_str())
                            || en.strip_suffix(class_name.as_str())
                                .is_some_and(|prefix| prefix.ends_with('.'))
                    }
                    // null and every other value are never an instance.
                    _ => false,
                };
                self.push(Value::Bool(matches));
            }

            // -- Super constructor call -----------------------------------------
            OpCode::CALL_SUPER => {
                // Operands: func_idx (u16), user_arg_count (u8)
                // Stack: [this, user_arg0, user_arg1, ...]
                // This is like CALL but the base is set to `this` position
                // and arity check uses user_arg_count (not including `this`).
                let func_idx = self.read_u16()?;
                let user_arg_count = self.read_u8()? as usize;
                let fi = func_idx as usize;
                if fi >= self.functions.len() {
                    return Err(format!("CALL_SUPER: function index {} out of range", func_idx));
                }
                // The total items on stack for this call: 1 (this) + user_arg_count
                // Base points to `this`
                let base = self
                    .stack
                    .len()
                    .checked_sub(1)
                    .and_then(|n| n.checked_sub(user_arg_count))
                    .ok_or_else(|| format!(
                        "CALL_SUPER: stack has {} values, need {}",
                        self.stack.len(),
                        user_arg_count + 1
                    ))?;
                self.frames.push(Frame::new(func_idx, base));
                // Pre-allocate local slots
                let local_count = self.functions[fi].local_count;
                let needed = base + local_count;
                if self.stack.len() < needed {
                    self.stack.resize(needed, Value::Null);
                }
            }
            OpCode::TUPLE_NEW => {
                let count = self.read_u16()? as usize;
                let mut elements = Vec::with_capacity(count);
                for _ in 0..count {
                    elements.push(Value::Null);
                }
                // Pop values from stack in reverse order
                for i in (0..count).rev() {
                    elements[i] = self.pop();
                }
                self.push(Value::Tuple { elements });
            }
            OpCode::TUPLE_GET => {
                let index = self.read_u8()? as usize;
                let tuple = self.pop();
                match &tuple {
                    Value::Tuple { elements } => {
                        if index < elements.len() {
                            self.push(elements[index].clone());
                        } else {
                            return Err(format!(
                                "TUPLE_GET: index {} out of bounds (length {})",
                                index,
                                elements.len()
                            ));
                        }
                    }
                    _ => {
                        return Err(format!(
                            "TUPLE_GET: expected tuple, found {:?}",
                            tuple
                        ))
                    }
                }
            }

            // -- Closures --------------------------------------------------------
            OpCode::CLOSURE_NEW => {
                let func_idx = self.read_u16()? as usize;
                self.closure_funcs.insert(func_idx as u16);
                let upvalue_count = self.read_u8()? as usize;
                let mut upvalues = Vec::with_capacity(upvalue_count);
                for _ in 0..upvalue_count {
                    upvalues.push(self.pop());
                }
                upvalues.reverse();
                // If a captured value is a Cell, extract its inner Rc so that
                // the closure shares the same cell as the enclosing scope.
                // Otherwise wrap the value in a fresh cell as before.
                let shared: Vec<Rc<RefCell<Value>>> = upvalues
                    .into_iter()
                    .map(|v| match v {
                        Value::Cell(rc) => rc,
                        other => Rc::new(RefCell::new(other)),
                    })
                    .collect();
                for cell in &shared {
                    self.tracked.track_cell(cell);
                }
                self.push(Value::Closure {
                    func_idx,
                    upvalues: Box::new(shared),
                });
            }
            OpCode::GET_UPVALUE => {
                let slot = self.read_u8()? as usize;
                let upvalues = self.current_frame().upvalues.clone();
                match &upvalues {
                    Some(uvs) => {
                        if slot < uvs.len() {
                            self.push(uvs[slot].borrow().clone());
                        } else {
                            return Err(format!(
                                "GET_UPVALUE: index {} out of bounds (upvalue count {})",
                                slot,
                                uvs.len()
                            ));
                        }
                    }
                    None => {
                        return Err("GET_UPVALUE: no upvalues in current frame".to_string());
                    }
                }
            }
            OpCode::SET_UPVALUE => {
                let slot = self.read_u8()? as usize;
                let val = self.pop();
                let upvalues = self.current_frame_mut().upvalues.as_mut();
                match upvalues {
                    Some(uvs) => {
                        if slot < uvs.len() {
                            *uvs[slot].borrow_mut() = val;
                        } else {
                            return Err(format!(
                                "SET_UPVALUE: index {} out of bounds (upvalue count {})",
                                slot,
                                uvs.len()
                            ));
                        }
                    }
                    None => {
                        return Err("SET_UPVALUE: no upvalues in current frame".to_string());
                    }
                }
            }
            OpCode::CLOSURE_NEW_CAPTURED => {
                let func_idx = self.read_u16()? as usize;
                self.closure_funcs.insert(func_idx as u16);
                let capture_count = self.read_u8()? as usize;
                let mut upvalues = Vec::with_capacity(capture_count);
                for _ in 0..capture_count {
                    upvalues.push(self.pop());
                }
                upvalues.reverse();
                let shared: Vec<Rc<RefCell<Value>>> = upvalues
                    .into_iter()
                    .map(|v| Rc::new(RefCell::new(v)))
                    .collect();
                for cell in &shared {
                    self.tracked.track_cell(cell);
                }
                self.push(Value::Closure {
                    func_idx,
                    upvalues: Box::new(shared),
                });
            }
            OpCode::CLOSURE_CAPTURE => {
                let slot = self.read_u8()? as usize;
                let frame = self.current_frame();
                let base = frame.base;
                if base + slot < self.stack.len() {
                    let val = self.stack[base + slot].clone();
                    self.push(val);
                } else {
                    return Err(format!(
                        "CLOSURE_CAPTURE: local slot {} out of bounds (stack len {})",
                        slot,
                        self.stack.len()
                    ));
                }
            }
            OpCode::CAPTURE_LOCAL => {
                // Box a local variable into a shared Cell so that closures
                // capturing it see mutations and vice versa. If the local is
                // already a Cell (captured by an earlier closure), reuse the
                // existing cell. Otherwise, wrap the current value in a new
                // Cell and replace the stack slot.
                let slot = self.read_u8()? as usize;
                let base = self.current_frame().base;
                let idx = base + slot;
                if idx < self.stack.len() {
                    let cell = match &self.stack[idx] {
                        Value::Cell(rc) => rc.clone(),
                        other => {
                            let rc = Rc::new(RefCell::new(other.clone()));
                            self.stack[idx] = Value::Cell(rc.clone());
                            rc
                        }
                    };
                    self.tracked.track_cell(&cell);
                    self.push(Value::Cell(cell));
                } else {
                    return Err(format!(
                        "CAPTURE_LOCAL: local slot {} out of bounds (stack len {})",
                        slot,
                        self.stack.len()
                    ));
                }
            }

            // -- Exception handling ----------------------------------------------
            OpCode::THROW => {
                let val = self.pop();
                // Look for the nearest exception handler.
                self.pop_stale_handlers();
                if let Some(handler) = self.exception_handlers.last().cloned() {
                    // Unwind frames until we reach the handler's frame depth.
                    while self.frames.len() > handler.frame_depth {
                        self.frames.pop();
                    }
                    if self.frames.is_empty() {
                        // No frame to return to — treat as uncaught.
                        let msg = match val {
                            Value::String(s) => (*s).clone(),
                            ref v => format!("{:?}", v),
                        };
                        return Err(msg);
                    }
                    // Restore the stack to the handler's recorded depth.
                    while self.stack.len() > handler.stack_depth {
                        self.stack.pop();
                    }
                    // Push the thrown value for the catch block to consume.
                    self.push(val);
                    // Jump to the catch block entry point.
                    self.current_frame_mut().ip = handler.catch_ip;
                    // Pop the handler now that it has been consumed.
                    self.exception_handlers.pop();
                } else {
                    // No active handler — convert to a VM error so the
                    // outermost run loop terminates with a message.
                    let msg = match val {
                        Value::String(s) => (*s).clone(),
                        ref v => format!("{:?}", v),
                    };
                    return Err(msg);
                }
            }
            OpCode::PUSH_HANDLER => {
                let catch_ip = self.read_u32()? as usize;
                let function_index = self.current_frame().function_index;
                let stack_depth = self.stack.len();
                let frame_depth = self.frames.len();
                self.exception_handlers.push(ExceptionHandler {
                    function_index,
                    catch_ip,
                    stack_depth,
                    frame_depth,
                });
            }
            OpCode::POP_HANDLER => {
                self.exception_handlers.pop();
            }
            _ => return Err(format!("step_flow: unexpected opcode {:?}", op)),         }          Ok(())     } }

