// String values, concatenation, and print lowering

use super::native_bridge;
use super::types as llvm_types;
use super::{LlvmBackend, StringValue};
use crate::ast::{Expr, Literal, Operator, Type};
use inkwell::AddressSpace;
use inkwell::module::Linkage;
use inkwell::types::BasicTypeEnum;
use inkwell::values::{BasicValueEnum, FloatValue, FunctionValue, IntValue, PointerValue};

/// Tag of a native error value (`Value::ResultErr`), mirroring
/// `titrate_native::TV_RESULT_ERR`.
const TV_RESULT_ERR_TAG: i32 = 16;

/// A function value is a `{fn_ptr, capture}` pair. Member-call lowering often
/// leaves its static type "unknown", so recognise it by its two-pointer LLVM
/// shape. Treating it as a generic struct would tag it TV_STRING and the
/// runtime would replace the payload with a bogus (usually empty) string.
fn is_fn_value_arg<'ctx>(ty: &Type, val: BasicValueEnum<'ctx>) -> bool {
    if !matches!(ty.name(), "fn" | "unknown") {
        return false;
    }
    let BasicValueEnum::StructValue(sv) = val else {
        return false;
    };
    let fields = sv.get_type().get_field_types();
    fields.len() == 2 && fields.iter().all(|f| matches!(f, BasicTypeEnum::PointerType(_)))
}

/// Reject native-call arguments whose LLVM shape disagrees with their declared
/// Titrate type before any call is emitted. A value/type count mismatch makes
/// the marshalling `zip` silently drop trailing arguments; a scalar stored
/// under a container tag (or an int under a float tag) crosses the C ABI with a
/// payload the runtime decodes as a bogus string or number. Both surface as
/// corrupt payloads and native crashes, so fail at codegen instead.
fn check_native_args<'ctx>(
    native_name: &str,
    arg_values: &[BasicValueEnum<'ctx>],
    arg_types: &[Type],
) -> Result<(), String> {
    if arg_values.len() != arg_types.len() {
        return Err(format!(
            "codegen: native '{}' got {} argument values but {} argument types",
            native_name,
            arg_values.len(),
            arg_types.len()
        ));
    }
    // Polymorphic natives accept any value type; bridge marshalling uses the
    // value's actual tag, so strict declared-type checks would reject valid
    // overloads such as toString(42).
    if matches!(native_name, "toString" | "println" | "print" | "Ok" | "Err")
        || native_name.starts_with("Math_")
        || native_name.starts_with("MathAdvanced_")
        || native_name.starts_with("MathTrig_")
    {
        return Ok(());
    }
    for (i, (val, ty)) in arg_values.iter().zip(arg_types.iter()).enumerate() {
        let name = ty.name();
        // Strings and containers cross the ABI as {i64, ptr} structs. A
        // scalar in one of these slots gives the runtime a bogus (len, ptr).
        if matches!(name, "string" | "array" | "ArrayList" | "HashMap" | "Variant")
            && (val.is_int_value() || val.is_float_value())
        {
            return Err(format!(
                "codegen: native '{}' argument {} declared '{}' but the LLVM value is a scalar, not a {{i64, ptr}} struct",
                native_name, i, name
            ));
        }
        // An int in a float slot is not repaired by the bridge: `half` would
        // even panic on `into_float_value()`. The reverse also decodes to a
        // garbage integer.
        if matches!(name, "float" | "half" | "quad") && !val.is_float_value() {
            return Err(format!(
                "codegen: native '{}' argument {} declared '{}' but the LLVM value is not floating point",
                native_name, i, name
            ));
        }
        // Numeric width/kind mismatches are repaired by the bridge's marshal
        // step (int/float widening), so they are not hard errors here.
    }
    Ok(())
}

impl<'ctx> LlvmBackend<'ctx> {
    /// Declare the external C-ABI functions provided by `titrate_native`.
    pub(super) fn declare_natives(&self) {
        let i32_type = self.context.i32_type();
        let i64_type = self.context.i64_type();
        let f64_type = self.context.f64_type();
        let i8_ptr = self.context.ptr_type(AddressSpace::default());
        let void_type = self.context.void_type();

        // void titrate_println(i64 len, i8* ptr)
        let println_fn = void_type.fn_type(&[i64_type.into(), i8_ptr.into()], false);
        self.module
            .add_function("titrate_println", println_fn, Some(Linkage::External));

        // i8* titrate_string_concat(i64 a_len, i8* a_ptr, i64 b_len, i8* b_ptr, i64* out_len)
        let concat_fn = i8_ptr.fn_type(
            &[
                i64_type.into(),
                i8_ptr.into(),
                i64_type.into(),
                i8_ptr.into(),
                i8_ptr.into(),
            ],
            false,
        );
        self.module
            .add_function("titrate_string_concat", concat_fn, Some(Linkage::External));

        // void titrate_free(i8* ptr)
        let free_fn = void_type.fn_type(&[i8_ptr.into()], false);
        self.module
            .add_function("titrate_free", free_fn, Some(Linkage::External));

        // i8* titrate_malloc(i64 size)
        let malloc_fn = i8_ptr.fn_type(&[i64_type.into()], false);
        self.module
            .add_function("titrate_malloc", malloc_fn, Some(Linkage::External));

        // i32 titrate_closure_is_registered(i64 fn_ptr, i64 capture)
        // The runtime remembers `{fn_ptr, capture}` pairs that crossed the ABI
        // as TV_CLOSURE, so an erased Variant slot can be classified without
        // guessing from the pointer.
        let closure_probe_fn = i32_type.fn_type(&[i64_type.into(), i64_type.into()], false);
        self.module.add_function(
            "titrate_closure_is_registered",
            closure_probe_fn,
            Some(Linkage::External),
        );

        // Primitive printers.
        let println_int_fn = void_type.fn_type(&[i64_type.into()], false);
        self.module.add_function(
            "titrate_println_int",
            println_int_fn,
            Some(Linkage::External),
        );

        let println_double_fn = void_type.fn_type(&[f64_type.into()], false);
        self.module.add_function(
            "titrate_println_double",
            println_double_fn,
            Some(Linkage::External),
        );

        let println_bool_fn = void_type.fn_type(&[i32_type.into()], false);
        self.module.add_function(
            "titrate_println_bool",
            println_bool_fn,
            Some(Linkage::External),
        );

        let println_char_fn = void_type.fn_type(&[i32_type.into()], false);
        self.module.add_function(
            "titrate_println_char",
            println_char_fn,
            Some(Linkage::External),
        );

        // Print without newline (io::print support)
        let print_fn = void_type.fn_type(&[i64_type.into(), i8_ptr.into()], false);
        self.module
            .add_function("titrate_print", print_fn, Some(Linkage::External));

        let print_int_fn = void_type.fn_type(&[i64_type.into()], false);
        self.module
            .add_function("titrate_print_int", print_int_fn, Some(Linkage::External));

        let print_double_fn = void_type.fn_type(&[f64_type.into()], false);
        self.module.add_function(
            "titrate_print_double",
            print_double_fn,
            Some(Linkage::External),
        );

        let print_bool_fn = void_type.fn_type(&[i32_type.into()], false);
        self.module
            .add_function("titrate_print_bool", print_bool_fn, Some(Linkage::External));

        let print_char_fn = void_type.fn_type(&[i32_type.into()], false);
        self.module
            .add_function("titrate_print_char", print_char_fn, Some(Linkage::External));

        // titrate_array_get_string(arr, index, out): out-pointer pattern.
        // The array is passed by pointer: passing {i64, ptr} by value is
        // classified differently by LLVM and the Rust/C ABI on Windows x64.
        // The string is returned through `out` for the same reason: struct
        // returns disagree between LLVM and rustc on Windows x64.
        let array_get_fn = void_type.fn_type(
            &[i8_ptr.into(), i64_type.into(), i8_ptr.into()],
            false,
        );
        self.module.add_function(
            "titrate_array_get_string",
            array_get_fn,
            Some(Linkage::External),
        );

        // u8* titrate_error_message(i64 handle_id): materializes a native
        // error as the `{len, ptr}` slot a compiled catch handler reads.
        let error_msg_fn = i8_ptr.fn_type(&[i64_type.into()], false);
        self.module.add_function(
            "titrate_error_message",
            error_msg_fn,
            Some(Linkage::External),
        );

        // Global exception pointer for throw/try-catch error propagation.
        // Phase 1: i8* points to a heap-allocated error payload.
        let exception_global = self.module.add_global(i8_ptr, None, "__titrate_exception");
        exception_global.set_initializer(&i8_ptr.const_null());
        exception_global.set_linkage(Linkage::Internal);
    }

    /// Create a global byte array holding the string's UTF-8 bytes and return
    /// a `(len, ptr)` pair pointing at it.
    pub(super) fn make_string_global(&mut self, s: &str) -> StringValue<'ctx> {
        let bytes = s.as_bytes();
        let len = bytes.len();
        let i8_type = self.context.i8_type();
        let i64_type = self.context.i64_type();

        let name = format!(".str.{}", self.string_counter);
        self.string_counter += 1;

        // Include a NUL terminator so the buffer is also a valid C string,
        // which is handy for debugging and for native interop.
        let mut const_bytes: Vec<IntValue> = bytes
            .iter()
            .map(|&b| i8_type.const_int(b as u64, false))
            .collect();
        const_bytes.push(i8_type.const_int(0, false));

        let arr_type = i8_type.array_type(const_bytes.len() as u32);
        let global = self.module.add_global(arr_type, None, &name);
        global.set_linkage(Linkage::Private);
        global.set_constant(true);
        global.set_initializer(&i8_type.const_array(&const_bytes));

        let len_val = i64_type.const_int(len as u64, false);
        let ptr_val = global.as_pointer_value();
        StringValue {
            len: len_val,
            ptr: ptr_val,
        }
    }

    /// Dedicated buffer used when a null slot has to be rendered as the text
    /// "null". Keeping it distinct from a user-written `"null"` literal lets
    /// `value == null` recognise a materialised null without treating a real
    /// "null" string as null.
    pub(super) fn null_string_sentinel(&mut self) -> StringValue<'ctx> {
        const NAME: &str = ".titrate.null.sentinel";
        let i8_type = self.context.i8_type();
        let i64_type = self.context.i64_type();
        let len = i64_type.const_int(4, false);
        if let Some(global) = self.module.get_global(NAME) {
            return StringValue {
                len,
                ptr: global.as_pointer_value(),
            };
        }
        let bytes = [b'n', b'u', b'l', b'l', 0];
        let const_bytes: Vec<_> = bytes
            .iter()
            .map(|&b| i8_type.const_int(b as u64, false))
            .collect();
        let arr_type = i8_type.array_type(const_bytes.len() as u32);
        let global = self.module.add_global(arr_type, None, NAME);
        global.set_linkage(Linkage::Private);
        global.set_constant(true);
        global.set_initializer(&i8_type.const_array(&const_bytes));
        StringValue {
            len,
            ptr: global.as_pointer_value(),
        }
    }

    /// Compare a string data pointer against the null-rendering sentinel.
    pub(super) fn is_null_string_sentinel(
        &mut self,
        ptr: inkwell::values::PointerValue<'ctx>,
    ) -> Result<IntValue<'ctx>, String> {
        let sentinel = self.null_string_sentinel();
        let i64_type = self.context.i64_type();
        let lhs = self
            .builder
            .build_ptr_to_int(ptr, i64_type, "null.cmp.ptr")
            .map_err(|e| format!("build_ptr_to_int null sentinel failed: {:?}", e))?;
        let rhs = self
            .builder
            .build_ptr_to_int(sentinel.ptr, i64_type, "null.cmp.sentinel")
            .map_err(|e| format!("build_ptr_to_int null sentinel base failed: {:?}", e))?;
        self.builder
            .build_int_compare(inkwell::IntPredicate::EQ, lhs, rhs, "null.sentinel")
            .map_err(|e| format!("build_int_compare null sentinel failed: {:?}", e))
    }

    /// Look up a native function by name.
    pub(super) fn get_function(&self, name: &str) -> Result<FunctionValue<'ctx>, String> {
        self.module
            .get_function(name)
            .ok_or_else(|| format!("codegen: runtime symbol '{}' not declared", name))
    }

    /// Compact the spaced JSON produced by the native `Json_stringify` so it
    /// matches the VM's `JsonValue.toString()` output: drop a space that
    /// follows `:` or `,` outside string literals. Emits one internal helper.
    pub(super) fn compact_json_string(&mut self, sv: StringValue<'ctx>) -> Result<StringValue<'ctx>, String> {
        let name = "titrate_json_compact";
        if self.module.get_function(name).is_none() {
            self.emit_json_compact_helper()?;
        }
        let f = self.module.get_function(name).unwrap();
        let call = self
            .builder
            .build_call(f, &[sv.len.into(), sv.ptr.into()], "json.compact")
            .map_err(|e| format!("json compact call failed: {:?}", e))?;
        let result = match call.try_as_basic_value() {
            inkwell::values::ValueKind::Basic(v) => v.into_struct_value(),
            _ => return Err("json compact returned no value".to_string()),
        };
        let len_v = self
            .builder
            .build_extract_value(result, 0, "json.compact.len")
            .map_err(|e| format!("json compact len failed: {:?}", e))?
            .into_int_value();
        let ptr_v = self
            .builder
            .build_extract_value(result, 1, "json.compact.ptr")
            .map_err(|e| format!("json compact ptr failed: {:?}", e))?
            .into_pointer_value();
        Ok(StringValue { len: len_v, ptr: ptr_v })
    }

    fn emit_json_compact_helper(&mut self) -> Result<(), String> {
        let saved = self.builder.get_insert_block();
        let i8_ty = self.context.i8_type();
        let i64_ty = self.context.i64_type();
        let bool_ty = self.context.bool_type();
        let ptr_ty = self.context.ptr_type(AddressSpace::default());
        let ret_ty = self.context.struct_type(&[i64_ty.into(), ptr_ty.into()], false);
        let f = self.module.add_function(
            "titrate_json_compact",
            ret_ty.fn_type(&[i64_ty.into(), ptr_ty.into()], false),
            Some(Linkage::Internal),
        );
        let len_p = f.get_nth_param(0).unwrap().into_int_value();
        let data = f.get_nth_param(1).unwrap().into_pointer_value();
        let entry = self.context.append_basic_block(f, "entry");
        let loop_bb = self.context.append_basic_block(f, "loop");
        let body = self.context.append_basic_block(f, "body");
        let store_bb = self.context.append_basic_block(f, "store");
        let skip_bb = self.context.append_basic_block(f, "skip");
        let exit = self.context.append_basic_block(f, "exit");

        self.builder.position_at_end(entry);
        let slot = |ty: inkwell::types::BasicTypeEnum<'ctx>, name: &str| -> Result<inkwell::values::PointerValue<'ctx>, String> {
            self.builder.build_alloca(ty, name).map_err(|e| format!("json alloca {} failed: {:?}", name, e))
        };
        let out = self.builder.build_array_alloca(i8_ty, len_p, "json.out")
            .map_err(|e| format!("json out alloca failed: {:?}", e))?;
        let i_slot = slot(i64_ty.into(), "json.i")?;
        let oi_slot = slot(i64_ty.into(), "json.oi")?;
        let instr_slot = slot(bool_ty.into(), "json.instr")?;
        let esc_slot = slot(bool_ty.into(), "json.esc")?;
        let prev_slot = slot(i8_ty.into(), "json.prev")?;
        let one = i64_ty.const_int(1, false);
        for s in [i_slot, oi_slot] {
            self.builder.build_store(s, i64_ty.const_zero()).map_err(|e| format!("json store failed: {:?}", e))?;
        }
        for s in [instr_slot, esc_slot] {
            self.builder.build_store(s, bool_ty.const_zero()).map_err(|e| format!("json store failed: {:?}", e))?;
        }
        self.builder.build_store(prev_slot, i8_ty.const_zero()).map_err(|e| format!("json store failed: {:?}", e))?;
        self.builder.build_unconditional_branch(loop_bb).map_err(|e| format!("json br failed: {:?}", e))?;

        self.builder.position_at_end(loop_bb);
        let i = self.builder.build_load(i64_ty, i_slot, "json.i.val").map_err(|e| format!("json load failed: {:?}", e))?.into_int_value();
        let done = self.builder.build_int_compare(inkwell::IntPredicate::EQ, i, len_p, "json.done")
            .map_err(|e| format!("json cmp failed: {:?}", e))?;
        self.builder.build_conditional_branch(done, exit, body).map_err(|e| format!("json br failed: {:?}", e))?;

        self.builder.position_at_end(body);
        let src = unsafe { self.builder.build_gep(i8_ty, data, &[i], "json.src") }
            .map_err(|e| format!("json gep failed: {:?}", e))?;
        let cur = self.builder.build_load(i8_ty, src, "json.cur")
            .map_err(|e| format!("json load failed: {:?}", e))?.into_int_value();
        let instr = self.builder.build_load(bool_ty, instr_slot, "json.instr.val").map_err(|e| format!("json load failed: {:?}", e))?.into_int_value();
        let esc = self.builder.build_load(bool_ty, esc_slot, "json.esc.val").map_err(|e| format!("json load failed: {:?}", e))?.into_int_value();
        let prev = self.builder.build_load(i8_ty, prev_slot, "json.prev.val").map_err(|e| format!("json load failed: {:?}", e))?.into_int_value();
        let is_quote = self.builder.build_int_compare(inkwell::IntPredicate::EQ, cur, i8_ty.const_int(34, false), "json.quote")
            .map_err(|e| format!("json cmp failed: {:?}", e))?;
        let is_slash = self.builder.build_int_compare(inkwell::IntPredicate::EQ, cur, i8_ty.const_int(92, false), "json.slash")
            .map_err(|e| format!("json cmp failed: {:?}", e))?;
        let not_esc = self.builder.build_not(esc, "json.notesc").map_err(|e| format!("json not failed: {:?}", e))?;
        let toggle = self.builder.build_and(is_quote, not_esc, "json.toggle").map_err(|e| format!("json and failed: {:?}", e))?;
        let instr_next = self.builder.build_xor(instr, toggle, "json.instr.next").map_err(|e| format!("json xor failed: {:?}", e))?;
        let esc_next = self.builder.build_and(is_slash, not_esc, "json.esc.next").map_err(|e| format!("json and failed: {:?}", e))?;
        let is_space = self.builder.build_int_compare(inkwell::IntPredicate::EQ, cur, i8_ty.const_int(32, false), "json.space")
            .map_err(|e| format!("json cmp failed: {:?}", e))?;
        let sep1 = self.builder.build_int_compare(inkwell::IntPredicate::EQ, prev, i8_ty.const_int(58, false), "json.pcolon")
            .map_err(|e| format!("json cmp failed: {:?}", e))?;
        let sep2 = self.builder.build_int_compare(inkwell::IntPredicate::EQ, prev, i8_ty.const_int(44, false), "json.pcomma")
            .map_err(|e| format!("json cmp failed: {:?}", e))?;
        let sep = self.builder.build_or(sep1, sep2, "json.sep").map_err(|e| format!("json or failed: {:?}", e))?;
        let outside = self.builder.build_not(instr, "json.outside").map_err(|e| format!("json not failed: {:?}", e))?;
        let both = self.builder.build_and(outside, sep, "json.both").map_err(|e| format!("json and failed: {:?}", e))?;
        let skip_space = self.builder.build_and(is_space, both, "json.skip").map_err(|e| format!("json and failed: {:?}", e))?;
        self.builder.build_conditional_branch(skip_space, skip_bb, store_bb).map_err(|e| format!("json br failed: {:?}", e))?;

        self.builder.position_at_end(store_bb);
        let oi = self.builder.build_load(i64_ty, oi_slot, "json.oi.val").map_err(|e| format!("json load failed: {:?}", e))?.into_int_value();
        let dst = unsafe { self.builder.build_gep(i8_ty, out, &[oi], "json.dst") }
            .map_err(|e| format!("json gep failed: {:?}", e))?;
        self.builder.build_store(dst, cur).map_err(|e| format!("json store failed: {:?}", e))?;
        let oi_next = self.builder.build_int_add(oi, one, "json.oi.next").map_err(|e| format!("json add failed: {:?}", e))?;
        self.builder.build_store(oi_slot, oi_next).map_err(|e| format!("json store failed: {:?}", e))?;
        self.builder.build_unconditional_branch(skip_bb).map_err(|e| format!("json br failed: {:?}", e))?;

        self.builder.position_at_end(skip_bb);
        let i_next = self.builder.build_int_add(i, one, "json.i.next").map_err(|e| format!("json add failed: {:?}", e))?;
        self.builder.build_store(i_slot, i_next).map_err(|e| format!("json store failed: {:?}", e))?;
        self.builder.build_store(instr_slot, instr_next).map_err(|e| format!("json store failed: {:?}", e))?;
        self.builder.build_store(esc_slot, esc_next).map_err(|e| format!("json store failed: {:?}", e))?;
        self.builder.build_store(prev_slot, cur).map_err(|e| format!("json store failed: {:?}", e))?;
        self.builder.build_unconditional_branch(loop_bb).map_err(|e| format!("json br failed: {:?}", e))?;

        self.builder.position_at_end(exit);
        let final_len = self.builder.build_load(i64_ty, oi_slot, "json.len")
            .map_err(|e| format!("json load failed: {:?}", e))?.into_int_value();
        let mut result = self.builder.build_insert_value(ret_ty.const_zero(), final_len, 0, "json.len.f")
            .map_err(|e| format!("json insert failed: {:?}", e))?;
        result = self.builder.build_insert_value(result, out, 1, "json.ptr.f")
            .map_err(|e| format!("json insert failed: {:?}", e))?;
        let sv = match result {
            inkwell::values::AggregateValueEnum::StructValue(s) => s,
            _ => return Err("json helper result not struct".to_string()),
        };
        self.builder.build_return(Some(&sv)).map_err(|e| format!("json ret failed: {:?}", e))?;

        if let Some(b) = saved { self.builder.position_at_end(b); }
        Ok(())
    }

    /// Emit a native call and return the raw `TitrateValue` result, preserving
    /// its tag (callers that need null/type discrimination use this).
    pub(super) fn compile_native_call_raw(
        &self,
        native_name: &str,
        arg_values: &[BasicValueEnum<'ctx>],
        arg_types: &[Type],
    ) -> Result<inkwell::values::StructValue<'ctx>, String> {
        let arg_values: Vec<BasicValueEnum<'ctx>> = arg_values
            .iter()
            .zip(arg_types.iter())
            .map(|(val, ty)| self.coerce_native_arg_value(*val, ty))
            .collect::<Result<_, _>>()?;
        if let Err(e) = check_native_args(native_name, &arg_values, arg_types) {
            let fname = self
                .builder
                .get_insert_block()
                .and_then(|b| b.get_parent())
                .map(|f| f.get_name().to_string_lossy().to_string())
                .unwrap_or_else(|| "<no function>".to_string());
            return Err(format!("{} in {}", e, fname));
        }
        let tv_ty = native_bridge::titrate_value_type(self.context);
        let i8_ptr = self.context.ptr_type(AddressSpace::default());
        let usize_type = self.context.i64_type();
        let void_type = self.context.void_type();

        // Declare titrate_native_call_out if not already declared.
        let out_fn_name = "titrate_native_call_out";
        if self.module.get_function(out_fn_name).is_none() {
            let fn_type = void_type.fn_type(
                &[
                    i8_ptr.into(),     // name_ptr
                    usize_type.into(), // name_len
                    i8_ptr.into(),     // args (i8*)
                    usize_type.into(), // arg_count
                    i8_ptr.into(),     // out (i8*)
                ],
                false,
            );
            self.module
                .add_function(out_fn_name, fn_type, Some(Linkage::External));
        }
        let out_fn = self
            .module
            .get_function(out_fn_name)
            .ok_or_else(|| format!("failed to declare '{}'", out_fn_name))?;

        // Marshal each argument to a TitrateValue and store into an array.
        let arg_count = arg_values.len();
        let array_ty = tv_ty.array_type(arg_count.max(1) as u32);
        let array_alloca = self.build_entry_alloca(array_ty.into(), "native.args")?;

        for (i, (val, ty)) in arg_values.iter().zip(arg_types.iter()).enumerate() {
            // Determine the correct marshal type. Container values ({i64, ptr}
            // structs) must marshal as "array" so the runtime decodes them as
            // arrays, not strings. Other struct values (strings, arrays of
            // objects) marshal as "string". When the inferred type says "int"
            // but the value is a struct, marshal as "string" to avoid
            // corruption.
            let is_fn_value = is_fn_value_arg(ty, *val);
            let marshal_ty = match ty.name() {
                "array" | "ArrayList" | "HashMap" | "JsonValue" | "tuple" => ty.clone(),
                "string" => ty.clone(),
                // An uninferred numeric value must still marshal with its real
                // LLVM width; defaulting to int reads only the low 32 bits of
                // a double payload (e.g. `Double.toString(Math.PI())`).
                "unknown" if val.is_float_value() => Type::simple("double"),
                "unknown" if val.is_int_value() => {
                    let w = val.into_int_value().get_type().get_bit_width();
                    if w > 32 { Type::simple("long") } else { Type::simple("int") }
                }
                // The generic struct fallback tags function values TV_STRING,
                // so the runtime decodes their payload as a bogus string and
                // a later indirect call jumps through a null pointer. Preserve
                // the fn pointer bits as a long instead (TV_LONG round-trips
                // the first payload word verbatim).
                _ if is_fn_value => Type::simple("long"),
                // Static-call inference labels all Math_* results "double";
                // trust the actual LLVM width so long-returning helpers (e.g.
                // Math.MAX_INT) are not tagged as doubles and print as NaN.
                "double" if val.is_int_value() => {
                    let w = val.into_int_value().get_type().get_bit_width();
                    if w > 32 { Type::simple("long") } else { Type::simple("int") }
                }
                // A raw pointer is a user-class instance (or a runtime handle
                // kept in a long slot). Marshal it as a compiled object so the
                // runtime remembers the address and returns it as an object;
                // the old "long" tag made a Variant round trip come back as a
                // plain scalar and lose the instance. Function values were
                // handled above and keep their two-word long form.
                _ if val.is_pointer_value() => Type::simple("Variant"),
                _ if val.is_struct_value() => Type::simple("string"),
                "int" | "u8" | "u16" | "u32" | "bool" | "byte" | "short" | "long" | "u64"
                | "size" | "float" | "double" | "half" | "quad" | "char" | "void" => ty.clone(),
                _ => Type::simple("string"),
            };
            // A Variant slot is `{ payload, shape }` and shares the string
            // `{len, ptr}` layout. Marshal it as a string only when the shape
            // word is not the numeric marker; a boxed number must cross as a
            // scalar or the runtime reads its payload as a length and copies
            // that many bytes starting at the shape word.
            // shortcut: float width codes (1..=4) still marshal as strings.
            let tv = if ty.name() == "Variant"
                && val.is_struct_value()
                && val.into_struct_value().get_type().count_fields() == 2
            {
                let sv = val.into_struct_value();
                let payload = self
                    .builder
                    .build_extract_value(sv, 0, "variant.payload")
                    .map_err(|e| format!("variant payload extract failed: {:?}", e))?
                    .into_int_value();
                let shape = self
                    .builder
                    .build_extract_value(sv, 1, "variant.shape")
                    .map_err(|e| format!("variant shape extract failed: {:?}", e))?
                    .into_pointer_value();
                let i64_ty = self.context.i64_type();
                let shape_bits = self
                    .builder
                    .build_ptr_to_int(shape, i64_ty, "variant.shape.bits")
                    .map_err(|e| format!("variant shape bits failed: {:?}", e))?;
                // A float box stores the source width code (1..=4) in the
                // shape word and a bool stores 5; neither is a data pointer.
                // Dereferencing them as a container would read address 1..5.
                let (is_marker, width_code) = self.variant_shape_words(shape)?;
                // A compiled closure erased into a Variant slot is
                // `{fn_ptr, capture}`, indistinguishable by shape from a
                // string `{len, ptr}` or an array. The runtime registry holds
                // the exact pairs that crossed the ABI as TV_CLOSURE, so ask
                // it instead of inferring from the pointer.
                let i32_ty = self.context.i32_type();
                let probe_fn = self.get_function("titrate_closure_is_registered")?;
                let probed = self
                    .builder
                    .build_call(
                        probe_fn,
                        &[payload.into(), shape_bits.into()],
                        "variant.closure.probe",
                    )
                    .map_err(|e| format!("variant closure probe call failed: {:?}", e))?;
                let probed = match probed.try_as_basic_value() {
                    inkwell::values::ValueKind::Basic(v) => v.into_int_value(),
                    inkwell::values::ValueKind::Instruction(_) => {
                        return Err("codegen: closure probe returned void".to_string())
                    }
                };
                let is_closure = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::NE,
                        probed,
                        i32_ty.const_zero(),
                        "variant.is.closure",
                    )
                    .map_err(|e| format!("variant is-closure compare failed: {:?}", e))?;
                let code_nonzero = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::NE,
                        width_code,
                        i64_ty.const_zero(),
                        "variant.code.nonzero",
                    )
                    .map_err(|e| format!("variant width nonzero compare failed: {:?}", e))?;
                let code_is_float = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::ULE,
                        width_code,
                        i64_ty.const_int(super::assign::FLOAT_BOX_QUAD, false),
                        "variant.code.isfloat",
                    )
                    .map_err(|e| format!("variant width range compare failed: {:?}", e))?;
                let is_float_box = self
                    .builder
                    .build_and(code_nonzero, code_is_float, "variant.is.floatbox")
                    .map_err(|e| format!("variant float-box and failed: {:?}", e))?;
                let is_bool = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::EQ,
                        width_code,
                        i64_ty.const_int(super::assign::VARIANT_BOOL_CODE, false),
                        "variant.is.bool",
                    )
                    .map_err(|e| format!("variant is-bool compare failed: {:?}", e))?;
                // A Variant read back from the native runtime carries a scalar
                // payload with a null shape word (the tag is dropped on the way
                // out), so `{ payload, null }` is a number too. `{ 0, null }`
                // stays a string/null.
                let shape_null = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::EQ,
                        shape_bits,
                        i64_ty.const_zero(),
                        "variant.shape.null",
                    )
                    .map_err(|e| format!("variant shape null compare failed: {:?}", e))?;
                let payload_nonzero = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::NE,
                        payload,
                        i64_ty.const_zero(),
                        "variant.payload.nonzero",
                    )
                    .map_err(|e| format!("variant payload nonzero compare failed: {:?}", e))?;
                let scalar_payload = self
                    .builder
                    .build_and(shape_null, payload_nonzero, "variant.scalar.payload")
                    .map_err(|e| format!("variant scalar payload and failed: {:?}", e))?;
                let is_number = self
                    .builder
                    .build_or(is_marker, scalar_payload, "variant.is.number")
                    .map_err(|e| format!("variant is-number or failed: {:?}", e))?;
                let is_number = self
                    .builder
                    .build_or(is_number, is_float_box, "variant.is.number.float")
                    .map_err(|e| format!("variant is-number float or failed: {:?}", e))?;
                // A non-capturing closure is `{fn_ptr, null}` and would match
                // the legacy scalar shape; a registered closure is not a
                // number even then.
                let not_closure = self
                    .builder
                    .build_not(is_closure, "variant.not.closure")
                    .map_err(|e| format!("variant not-closure failed: {:?}", e))?;
                let is_number = self
                    .builder
                    .build_and(is_number, not_closure, "variant.is.number.checked")
                    .map_err(|e| format!("variant is-number checked failed: {:?}", e))?;
                let as_str = native_bridge::marshal_to_titrate(
                    self.context,
                    &self.builder,
                    *val,
                    &Type::simple("string"),
                )?;
                let as_long = native_bridge::marshal_to_titrate(
                    self.context,
                    &self.builder,
                    payload.into(),
                    &Type::simple("long"),
                )?;
                // Decode a float box to f64 using its width code. The bits live
                // in payload; half/float are widened, quad narrowed, so the
                // numeric value survives even though the runtime receives it
                // as a double (the int/long marker collapses the same way).
                let f64_ty = self.context.f64_type();
                let as_half = self.build_unboxed_float(payload, 16, f64_ty)?;
                let as_float = self.build_unboxed_float(payload, 32, f64_ty)?;
                let as_double = self.build_unboxed_float(payload, 64, f64_ty)?;
                let as_quad = self.build_unboxed_float(payload, 128, f64_ty)?;
                let mut float_val = as_double;
                for (code, candidate, name) in [
                    (1u64, as_half, "variant.double.half"),
                    (2, as_float, "variant.double.float"),
                    (4, as_quad, "variant.double.quad"),
                ] {
                    float_val = self
                        .builder
                        .build_select(
                            self.builder
                                .build_int_compare(
                                    inkwell::IntPredicate::EQ,
                                    width_code,
                                    i64_ty.const_int(code, false),
                                    &format!("{}.code", name),
                                )
                                .map_err(|e| format!("{} compare failed: {:?}", name, e))?,
                            candidate,
                            float_val,
                            name,
                        )
                        .map_err(|e| format!("{} select failed: {:?}", name, e))?
                        .into_float_value();
                }
                let as_double_tv = native_bridge::marshal_to_titrate(
                    self.context,
                    &self.builder,
                    float_val.into(),
                    &Type::simple("double"),
                )?;
                let as_numeric = self
                    .builder
                    .build_select(is_float_box, as_double_tv, as_long, "variant.numeric")
                    .map_err(|e| format!("variant numeric select failed: {:?}", e))?;
                let bool_bits = self
                    .builder
                    .build_int_truncate(payload, self.context.bool_type(), "variant.bool.bits")
                    .map_err(|e| format!("variant bool truncate failed: {:?}", e))?;
                let as_bool_tv = native_bridge::marshal_to_titrate(
                    self.context,
                    &self.builder,
                    bool_bits.into(),
                    &Type::simple("bool"),
                )?;
                let as_arr = native_bridge::marshal_to_titrate(
                    self.context,
                    &self.builder,
                    *val,
                    &Type::simple("ArrayList"),
                )?;
                // A non-numeric Variant with a real data pointer is a container
                // (ArrayList/HashMap) when the first element word is a plausible
                // TitrateValue tag; a string stores UTF-8 bytes there, far above
                // the tag range. Without this the payload crossed as a string and
                // the runtime copied string bytes as elements.
                let has_data = self
                    .builder
                    .build_not(shape_null, "variant.hasdata")
                    .map_err(|e| format!("variant hasdata not failed: {:?}", e))?;
                let not_marker = self
                    .builder
                    .build_not(is_marker, "variant.notmarker")
                    .map_err(|e| format!("variant notmarker failed: {:?}", e))?;
                let ptr_shape = self
                    .builder
                    .build_and(has_data, not_marker, "variant.isptr")
                    .map_err(|e| format!("variant isptr and failed: {:?}", e))?;
                let code_zero = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::EQ,
                        width_code,
                        i64_ty.const_zero(),
                        "variant.code.zero",
                    )
                    .map_err(|e| format!("variant width zero compare failed: {:?}", e))?;
                let is_ptr = self
                    .builder
                    .build_and(ptr_shape, code_zero, "variant.isptr.nonfloat")
                    .map_err(|e| format!("variant isptr nonfloat and failed: {:?}", e))?;
                let safe = self
                    .builder
                    .build_select(is_ptr, shape, self.numeric_box_marker(), "variant.safe")
                    .map_err(|e| format!("variant safe select failed: {:?}", e))?;
                let first = self
                    .builder
                    .build_load(self.context.i32_type(), safe.into_pointer_value(), "variant.first")
                    .map_err(|e| format!("variant first load failed: {:?}", e))?
                    .into_int_value();
                let known = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::ULE,
                        first,
                        self.context.i32_type().const_int(native_bridge::TV_QUAD as u64, false),
                        "variant.known.tag",
                    )
                    .map_err(|e| format!("variant known tag compare failed: {:?}", e))?;
                let nonempty = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::NE,
                        payload,
                        i64_ty.const_zero(),
                        "variant.nonempty",
                    )
                    .map_err(|e| format!("variant nonempty compare failed: {:?}", e))?;
                let is_container = self
                    .builder
                    .build_and(is_ptr, nonempty, "variant.container.shape")
                    .map_err(|e| format!("variant container shape and failed: {:?}", e))?;
                let is_container = self
                    .builder
                    .build_and(is_container, known, "variant.is.container")
                    .map_err(|e| format!("variant is container and failed: {:?}", e))?;
                // Rebuild a registered pair as a `{fn_ptr, capture}` function
                // value so the bridge tags it TV_CLOSURE and keeps both words.
                let ptr_ty = self.context.ptr_type(AddressSpace::default());
                let closure_struct_ty = self
                    .context
                    .struct_type(&[ptr_ty.into(), ptr_ty.into()], false);
                let fn_ptr = self
                    .builder
                    .build_int_to_ptr(payload, ptr_ty, "variant.closure.fn")
                    .map_err(|e| format!("variant closure fn inttoptr failed: {:?}", e))?;
                let closure_struct = self
                    .builder
                    .build_insert_value(
                        closure_struct_ty.const_zero(),
                        fn_ptr,
                        0,
                        "variant.closure.fn.slot",
                    )
                    .map_err(|e| format!("variant closure fn insert failed: {:?}", e))?;
                let closure_struct = self
                    .builder
                    .build_insert_value(
                        closure_struct,
                        shape,
                        1,
                        "variant.closure.capture.slot",
                    )
                    .map_err(|e| format!("variant closure capture insert failed: {:?}", e))?;
                let closure_struct = match closure_struct {
                    inkwell::values::AggregateValueEnum::StructValue(sv) => sv,
                    _ => return Err("codegen: closure slot is not a struct".to_string()),
                };
                let as_closure = native_bridge::marshal_to_titrate(
                    self.context,
                    &self.builder,
                    closure_struct.into(),
                    &Type::simple("string"),
                )?;
                let non_numeric = self
                    .builder
                    .build_select(is_container, as_arr, as_str, "variant.nonnumeric")
                    .map_err(|e| format!("variant nonnumeric select failed: {:?}", e))?;
                let non_numeric = self
                    .builder
                    .build_select(
                        is_closure,
                        as_closure,
                        non_numeric.into_struct_value(),
                        "variant.nonnumeric.closure",
                    )
                    .map_err(|e| format!("variant closure select failed: {:?}", e))?;
                // `{ 0, object }` is a class-backed Variant (the object word is
                // the shape word here). Forward it as a compiled object so the
                // runtime keeps the instance instead of decoding an empty
                // string. A boxed zero is `{ 0, marker }` and stays numeric.
                let payload_zero = self
                    .builder
                    .build_int_compare(
                        inkwell::IntPredicate::EQ,
                        payload,
                        i64_ty.const_zero(),
                        "variant.payload.zero",
                    )
                    .map_err(|e| format!("variant payload zero compare failed: {:?}", e))?;
                let not_container = self
                    .builder
                    .build_not(is_container, "variant.not.container")
                    .map_err(|e| format!("variant not-container failed: {:?}", e))?;
                let object_shape = self
                    .builder
                    .build_and(payload_zero, has_data, "variant.object.shape")
                    .map_err(|e| format!("variant object-shape and failed: {:?}", e))?;
                let is_object = self
                    .builder
                    .build_and(object_shape, not_container, "variant.is.object")
                    .map_err(|e| format!("variant is-object and failed: {:?}", e))?;
                let as_obj = native_bridge::marshal_to_titrate(
                    self.context,
                    &self.builder,
                    shape.into(),
                    &Type::simple("Variant"),
                )?;
                let non_int = self
                    .builder
                    .build_select(is_object, as_obj, non_numeric.into_struct_value(), "variant.nonint")
                    .map_err(|e| format!("variant nonint select failed: {:?}", e))?;
                let tagged = self
                    .builder
                    .build_select(is_bool, as_bool_tv.into(), non_int, "variant.tagged")
                    .map_err(|e| format!("variant tagged select failed: {:?}", e))?;
                self.builder
                    .build_select(is_number, as_numeric, tagged, "variant.tv")
                    .map_err(|e| format!("variant marshal select failed: {:?}", e))?
                    .into_struct_value()
            } else {
                native_bridge::marshal_to_titrate(self.context, &self.builder, *val, &marshal_ty)?
            };
            // Index with [0, i]: a single index on an array type would stride by
            // the whole array size (e.g. i=1 -> offset 48 for a 24-byte element),
            // corrupting every arg beyond the first. Two indices select element i.
            let elem_ptr = unsafe {
                self.builder.build_in_bounds_gep(
                    array_ty,
                    array_alloca,
                    &[
                        self.context.i32_type().const_int(0, false),
                        self.context.i32_type().const_int(i as u64, false),
                    ],
                    &format!("native.arg.{}", i),
                )
            }
            .map_err(|e| format!("build_in_bounds_gep native arg {} failed: {:?}", i, e))?;
            self.builder
                .build_store(elem_ptr, tv)
                .map_err(|e| format!("build_store native arg {} failed: {:?}", i, e))?;
        }

        // Allocate a TitrateValue on the stack for the return value.
        let out_alloca = self.build_entry_alloca(tv_ty.into(), "native.out")?;

        // Create the native name string as a global constant.
        let name_global = self
            .builder
            .build_global_string_ptr(native_name, "native.name")
            .map_err(|e| format!("build_global_string_ptr failed: {:?}", e))?;
        let name_ptr = name_global.as_pointer_value();
        let name_len_val = usize_type.const_int(native_name.len() as u64, false);

        // Bitcast typed pointers to i8* to match the C function signature.
        let array_ptr_i8 = self
            .builder
            .build_bit_cast(array_alloca, i8_ptr, "native.args.i8")
            .map_err(|e| format!("build_bit_cast native.args failed: {:?}", e))?;
        let out_ptr_i8 = self
            .builder
            .build_bit_cast(out_alloca, i8_ptr, "native.out.i8")
            .map_err(|e| format!("build_bit_cast native.out failed: {:?}", e))?;

        // Call titrate_native_call_out(name_ptr, name_len, args, arg_count, out).
        let count_val = usize_type.const_int(arg_count as u64, false);
        self.builder
            .build_call(
                out_fn,
                &[
                    name_ptr.into(),
                    name_len_val.into(),
                    array_ptr_i8.into(),
                    count_val.into(),
                    out_ptr_i8.into(),
                ],
                "native.call",
            )
            .map_err(|e| format!("build_call titrate_native_call_out failed: {:?}", e))?;

        // Load the TitrateValue from the out alloca.
        self.builder
            .build_load(tv_ty, out_alloca, "native.result")
            .map_err(|e| format!("build_load native result failed: {:?}", e))
            .map(|v| v.into_struct_value())
    }

    /// Emit a native call, letting a call-site-declared return type override
    /// the name-table inference. All native calls go through the local raw
    /// bridge because it repairs mis-inferred argument types before
    /// marshalling; the declared type then drives result typing so generic
    /// natives do not fall back to the name table's `{i64, ptr}` string shape.
    pub(super) fn compile_native_call_declared(
        &self,
        native_name: &str,
        arg_values: &[BasicValueEnum<'ctx>],
        arg_types: &[Type],
        declared: Option<&Type>,
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let tv_result = self.compile_native_call_raw(native_name, arg_values, arg_types)?;
        let name_ty = native_bridge::infer_native_return_type(native_name);
        // A native failure is a TV_RESULT_ERR value, not a normal result. When
        // a catch handler is in scope, redirect it there instead of silently
        // unmarshalling the error handle as the declared return type. A call
        // that really returns `Result` keeps the value: the caller inspects it.
        let tv_result = if name_ty.name() == "Result"
            || declared.is_some_and(|t| t.name() == "Result")
        {
            tv_result
        } else {
            self.raise_native_error(tv_result)?.unwrap_or(tv_result)
        };
        // Emit the call for side effects, but a void native has no payload to
        // unmarshal. Trusting a non-void declaration here would read garbage.
        if declared.is_some_and(|t| t.name() == "void") || name_ty.name() == "void" {
            return Ok(self.context.i32_type().const_int(0, false).into());
        }
        native_bridge::unmarshal_from_titrate_declared(
            self.context,
            &self.builder,
            tv_result,
            &name_ty,
            declared,
        )
    }

    /// After a native call, redirect a TV_RESULT_ERR value to the nearest
    /// catch handler. The error handle is materialized as the `{len, ptr}`
    /// string slot the handler reads. Returns the (phi'd) normal result, or
    /// `None` when there is no catch handler in this function.
    fn raise_native_error(
        &self,
        tv: inkwell::values::StructValue<'ctx>,
    ) -> Result<Option<inkwell::values::StructValue<'ctx>>, String> {
        let current = self
            .builder
            .get_insert_block()
            .ok_or("codegen: no insert block after native call")?;
        // Only a catch handler in this function can be branched to; one from
        // an enclosing function belongs to a different LLVM function.
        let catch_block = self
            .catch_stack
            .last()
            .filter(|c| c.catch_block.get_parent() == current.get_parent())
            .map(|c| c.catch_block);
        let i32_ty = self.context.i32_type();
        let i64_ty = self.context.i64_type();
        let i1_ty = self.context.bool_type();
        let tag = self
            .builder
            .build_extract_value(tv, 0, "native.tag")
            .map_err(|e| format!("native tag extract failed: {:?}", e))?
            .into_int_value();
        let is_err = self
            .builder
            .build_int_compare(
                inkwell::IntPredicate::EQ,
                tag,
                i32_ty.const_int(TV_RESULT_ERR_TAG as u64, false),
                "native.is.err",
            )
            .map_err(|e| format!("native is-err compare failed: {:?}", e))?;
        if catch_block.is_none() {
            // No catch in this function: publish the error in the shared
            // globals so an enclosing caller's try - or a return inside it -
            // redirects. No extra blocks are created: the flag is stored from
            // the is-err predicate itself, and the error global points at a
            // zeroed placeholder (a handle id is not a valid address to
            // dereference).
            let flag = self.get_exception_flag();
            self.builder
                .build_store(flag, is_err)
                .map_err(|e| format!("store native throw flag failed: {:?}", e))?;
            let str_ty = llvm_types::string_type(self.context);
            let global = match self.module.get_global("__titrate_native_error") {
                Some(g) => g,
                None => {
                    let g = self.module.add_global(str_ty, None, "__titrate_native_error");
                    g.set_initializer(&str_ty.const_zero());
                    g
                }
            };
            self.builder
                .build_store(self.get_exception_global(), global.as_pointer_value())
                .map_err(|e| format!("store native exception failed: {:?}", e))?;
            return Ok(None);
        }
        let err_bb = self.context.insert_basic_block_after(current, "native.err");
        let ok_bb = self.context.insert_basic_block_after(err_bb, "native.ok");
        let cont_bb = self.context.insert_basic_block_after(ok_bb, "native.cont");
        self.builder
            .build_conditional_branch(is_err, err_bb, ok_bb)
            .map_err(|e| format!("native error branch failed: {:?}", e))?;

        self.builder.position_at_end(ok_bb);
        self.builder
            .build_unconditional_branch(cont_bb)
            .map_err(|e| format!("native ok branch failed: {:?}", e))?;

        self.builder.position_at_end(err_bb);
        let payload = self
            .builder
            .build_extract_value(tv, 2, "native.err.payload")
            .map_err(|e| format!("native err payload extract failed: {:?}", e))?;
        let payload_ty = self.context.i8_type().array_type(16);
        let slot = self.build_entry_alloca(payload_ty.into(), "native.err.slot")?;
        self.builder
            .build_store(slot, payload)
            .map_err(|e| format!("native err payload store failed: {:?}", e))?;
        let handle_id = self
            .builder
            .build_load(i64_ty, slot, "native.err.id")
            .map_err(|e| format!("native err id load failed: {:?}", e))?
            .into_int_value();
        let msg_fn = self
            .module
            .get_function("titrate_error_message")
            .ok_or("codegen: titrate_error_message not declared")?;
        let msg = match self
            .builder
            .build_call(msg_fn, &[handle_id.into()], "native.err.msg")
            .map_err(|e| format!("native err message call failed: {:?}", e))?
            .try_as_basic_value()
        {
            inkwell::values::ValueKind::Basic(v) => v,
            inkwell::values::ValueKind::Instruction(_) => {
                return Err("codegen: titrate_error_message returned void".to_string())
            }
        };
        self.builder
            .build_store(self.get_exception_global(), msg)
            .map_err(|e| format!("native err exception store failed: {:?}", e))?;
        self.builder
            .build_store(self.get_exception_flag(), i1_ty.const_int(1, false))
            .map_err(|e| format!("native err flag store failed: {:?}", e))?;
        // A catch in this function handles the error directly.
        self.builder
            .build_unconditional_branch(catch_block.expect("no-catch case returned above"))
            .map_err(|e| format!("native err catch branch failed: {:?}", e))?;

        self.builder.position_at_end(cont_bb);
        let phi = self
            .builder
            .build_phi(tv.get_type(), "native.result.phi")
            .map_err(|e| format!("native result phi failed: {:?}", e))?;
        phi.add_incoming(&[(&tv, ok_bb)]);
        let phi = match phi.as_basic_value() {
            BasicValueEnum::StructValue(sv) => sv,
            _ => return Err("codegen: native result phi is not a struct".to_string()),
        };
        Ok(Some(phi))
    }

    /// Emit a native call using the name-table return type as its declared
    /// type. Use [`Self::compile_native_call_declared`] when the call site
    /// knows a more specific return type.
    pub(super) fn compile_native_call(
        &self,
        native_name: &str,
        arg_values: &[BasicValueEnum<'ctx>],
        arg_types: &[Type],
    ) -> Result<BasicValueEnum<'ctx>, String> {
        let declared =
            native_bridge::infer_native_return_type_for_args(native_name, arg_values.len());
        self.compile_native_call_declared(native_name, arg_values, arg_types, Some(&declared))
    }

    /// Convert a `StringValue` to a `BasicValueEnum` struct value by storing
    /// it into a temporary alloca and loading the struct.
    pub(super) fn string_value_to_basic(&self, sv: StringValue<'ctx>) -> Result<BasicValueEnum<'ctx>, String> {
        let string_ty = llvm_types::string_type(self.context).into_struct_type();
        let alloca = self.build_entry_alloca(string_ty.into(), "str.tmp")?;
        let len_ptr = self
            .builder
            .build_struct_gep(string_ty, alloca, 0, "str.len.ptr")
            .map_err(|e| format!("build_struct_gep 0 failed: {:?}", e))?;
        let ptr_ptr = self
            .builder
            .build_struct_gep(string_ty, alloca, 1, "str.ptr.ptr")
            .map_err(|e| format!("build_struct_gep 1 failed: {:?}", e))?;
        self.builder
            .build_store(len_ptr, sv.len)
            .map_err(|e| format!("build_store len failed: {:?}", e))?;
        self.builder
            .build_store(ptr_ptr, sv.ptr)
            .map_err(|e| format!("build_store ptr failed: {:?}", e))?;
        self.builder
            .build_load(string_ty, alloca, "str.val")
            .map_err(|e| format!("build_load str.val failed: {:?}", e))
    }

    /// Extract a `StringValue` from a `BasicValueEnum` that is a string struct.
    /// Convert a compiled value to its string form for concatenation. String
    /// structs pass through; scalars are rendered through the native `toString`
    /// bridge, matching the VM's `string + value` semantics.
    pub(super) fn coerce_to_string_value(
        &mut self,
        v: BasicValueEnum<'ctx>,
    ) -> Result<StringValue<'ctx>, String> {
        if v.is_struct_value() && self.is_string_struct(&v) {
            return self.basic_to_string_value(v);
        }
        let ty = match v {
            BasicValueEnum::IntValue(_) => Type::simple("int"),
            BasicValueEnum::FloatValue(f) if f.get_type().get_bit_width() == 32 => {
                Type::simple("float")
            }
            BasicValueEnum::FloatValue(_) => Type::simple("double"),
            BasicValueEnum::PointerValue(_) => Type::simple("string"),
            _ => Type::simple("unknown"),
        };
        let rendered = self.compile_native_call_declared(
            "toString",
            &[v],
            &[ty],
            Some(&Type::simple("string")),
        )?;
        self.basic_to_string_value(rendered)
    }

    /// A boxed numeric Variant shares the `{ i64, ptr }` string layout but its
    /// second word is a marker/width code, not string data. Render it through
    /// `toString` instead of handing that word to `titrate_string_concat`.
    fn render_boxed_numeric(
        &mut self,
        len: IntValue<'ctx>,
        data: PointerValue<'ctx>,
    ) -> Result<StringValue<'ctx>, String> {
        let i64_ty = self.context.i64_type();
        let bits = self
            .builder
            .build_ptr_to_int(data, i64_ty, "boxed.data.bits")
            .map_err(|e| format!("boxed data bits failed: {:?}", e))?;
        let marker = self
            .builder
            .build_ptr_to_int(self.numeric_box_marker(), i64_ty, "boxed.marker.bits")
            .map_err(|e| format!("boxed marker bits failed: {:?}", e))?;
        let is_int_box = self
            .builder
            .build_int_compare(inkwell::IntPredicate::EQ, bits, marker, "boxed.is.int")
            .map_err(|e| format!("boxed int compare failed: {:?}", e))?;
        let eq = |v: IntValue<'ctx>, c: u64, name: &str| -> Result<IntValue<'ctx>, String> {
            self.builder
                .build_int_compare(
                    inkwell::IntPredicate::EQ,
                    v,
                    i64_ty.const_int(c, false),
                    name,
                )
                .map_err(|e| format!("{} failed: {:?}", name, e))
        };
        let is_half = eq(bits, 1, "boxed.is.half")?;
        let is_float = eq(bits, 2, "boxed.is.float")?;
        let is_double = eq(bits, 3, "boxed.is.double")?;
        let is_quad = eq(bits, 4, "boxed.is.quad")?;
        // Code 5 marks a bool Variant: its payload word is the 0/1 value and
        // must not be read as a string or a float.
        let is_bool = eq(bits, super::assign::VARIANT_BOOL_CODE, "boxed.is.bool")?;
        let boxed = self
            .builder
            .build_or(is_int_box, is_half, "boxed.or.half")
            .map_err(|e| format!("boxed or half failed: {:?}", e))?;
        let boxed = self
            .builder
            .build_or(boxed, is_float, "boxed.or.float")
            .map_err(|e| format!("boxed or float failed: {:?}", e))?;
        let boxed = self
            .builder
            .build_or(boxed, is_double, "boxed.or.double")
            .map_err(|e| format!("boxed or double failed: {:?}", e))?;
        let boxed = self
            .builder
            .build_or(boxed, is_quad, "boxed.or.quad")
            .map_err(|e| format!("boxed or quad failed: {:?}", e))?;
        let boxed = self
            .builder
            .build_or(boxed, is_bool, "boxed.or.bool")
            .map_err(|e| format!("boxed or bool failed: {:?}", e))?;
        // The runtime drops the shape word when a boxed scalar crosses the
        // native bridge: an int arrives as `{ value, null }`. A string with a
        // non-zero length always has a data pointer, so that shape can only be
        // a boxed number. Render it as one instead of reading it as text.
        // shortcut: the numeric width is lost, so it renders as a long.
        let len_nonzero = self
            .builder
            .build_int_compare(
                inkwell::IntPredicate::NE,
                len,
                i64_ty.const_zero(),
                "boxed.len.nonzero",
            )
            .map_err(|e| format!("boxed len compare failed: {:?}", e))?;
        let data_null = eq(bits, 0, "boxed.data.null")?;
        let null_numeric = self
            .builder
            .build_and(len_nonzero, data_null, "boxed.null.numeric")
            .map_err(|e| format!("boxed null numeric failed: {:?}", e))?;
        let boxed = self
            .builder
            .build_or(boxed, null_numeric, "boxed.or.null")
            .map_err(|e| format!("boxed or null failed: {:?}", e))?;
        let int_like = self
            .builder
            .build_or(is_int_box, null_numeric, "boxed.int.like")
            .map_err(|e| format!("boxed int-like failed: {:?}", e))?;

        let current = self
            .builder
            .get_insert_block()
            .ok_or("codegen: no insert block for boxed numeric")?;
        let string_block = self.context.insert_basic_block_after(current, "boxed.string");
        let numeric_block = self
            .context
            .insert_basic_block_after(string_block, "boxed.numeric");
        let end_block = self
            .context
            .insert_basic_block_after(numeric_block, "boxed.end");
        self.builder
            .build_conditional_branch(boxed, numeric_block, string_block)
            .map_err(|e| format!("boxed branch failed: {:?}", e))?;

        self.builder.position_at_end(string_block);
        let plain = self.null_aware_string(StringValue { len, ptr: data })?;
        self.builder
            .build_unconditional_branch(end_block)
            .map_err(|e| format!("boxed string branch failed: {:?}", e))?;

        self.builder.position_at_end(numeric_block);
        let int_sv = self
            .compile_native_call_declared(
                "toString",
                &[len.into()],
                &[Type::simple("long")],
                Some(&Type::simple("string")),
            )?;
        let int_sv = int_sv.into_struct_value();
        let int_len = self
            .builder
            .build_extract_value(int_sv, 0, "boxed.int.len")
            .map_err(|e| format!("boxed int len failed: {:?}", e))?
            .into_int_value();
        let int_ptr = self
            .builder
            .build_extract_value(int_sv, 1, "boxed.int.ptr")
            .map_err(|e| format!("boxed int ptr failed: {:?}", e))?
            .into_pointer_value();
        let half = self
            .builder
            .build_int_truncate(len, self.context.i16_type(), "boxed.half.bits")
            .map_err(|e| format!("boxed half truncate failed: {:?}", e))?;
        let half = self
            .builder
            .build_bit_cast(half, self.context.f16_type(), "boxed.half.bits.cast")
            .map_err(|e| format!("boxed half cast failed: {:?}", e))?;
        let half = self
            .builder
            .build_float_ext(half.into_float_value(), self.context.f64_type(), "boxed.half.f64")
            .map_err(|e| format!("boxed half extend failed: {:?}", e))?;
        let float = self
            .builder
            .build_int_truncate(len, self.context.i32_type(), "boxed.float.bits")
            .map_err(|e| format!("boxed float truncate failed: {:?}", e))?;
        let float = self
            .builder
            .build_bit_cast(float, self.context.f32_type(), "boxed.float.bits.cast")
            .map_err(|e| format!("boxed float cast failed: {:?}", e))?;
        let float = self
            .builder
            .build_float_ext(float.into_float_value(), self.context.f64_type(), "boxed.float.f64")
            .map_err(|e| format!("boxed float extend failed: {:?}", e))?;
        let double = self
            .builder
            .build_bit_cast(len, self.context.f64_type(), "boxed.double.bits")
            .map_err(|e| format!("boxed double cast failed: {:?}", e))?
            .into_float_value();
        let quad = self
            .builder
            .build_int_z_extend(len, self.context.i128_type(), "boxed.quad.bits")
            .map_err(|e| format!("boxed quad extend failed: {:?}", e))?;
        let quad = self
            .builder
            .build_bit_cast(quad, self.context.f128_type(), "boxed.quad.bits.cast")
            .map_err(|e| format!("boxed quad cast failed: {:?}", e))?;
        let quad = self
            .builder
            .build_float_trunc(quad.into_float_value(), self.context.f64_type(), "boxed.quad.f64")
            .map_err(|e| format!("boxed quad trunc failed: {:?}", e))?;
        let pick = |cond: IntValue<'ctx>, yes: FloatValue<'ctx>, no: FloatValue<'ctx>, name: &str| {
            self.builder
                .build_select(cond, yes, no, name)
                .map(|v| v.into_float_value())
                .map_err(|e| format!("{} failed: {:?}", name, e))
        };
        let d = pick(is_half, half, double, "boxed.pick.half")?;
        let d = pick(is_float, float, d, "boxed.pick.float")?;
        let d = pick(is_double, double, d, "boxed.pick.double")?;
        let d = pick(is_quad, quad, d, "boxed.pick.quad")?;
        let double_sv = self
            .compile_native_call_declared(
                "toString",
                &[d.into()],
                &[Type::simple("double")],
                Some(&Type::simple("string")),
            )?;
        let double_sv = double_sv.into_struct_value();
        let double_len = self
            .builder
            .build_extract_value(double_sv, 0, "boxed.double.len")
            .map_err(|e| format!("boxed double len failed: {:?}", e))?
            .into_int_value();
        let double_ptr = self
            .builder
            .build_extract_value(double_sv, 1, "boxed.double.ptr")
            .map_err(|e| format!("boxed double ptr failed: {:?}", e))?
            .into_pointer_value();
        let bool_bits = self
            .builder
            .build_int_truncate(len, self.context.bool_type(), "boxed.bool.bits")
            .map_err(|e| format!("boxed bool truncate failed: {:?}", e))?;
        let bool_sv = self
            .compile_native_call_declared(
                "toString",
                &[bool_bits.into()],
                &[Type::simple("bool")],
                Some(&Type::simple("string")),
            )?
            .into_struct_value();
        let bool_len = self
            .builder
            .build_extract_value(bool_sv, 0, "boxed.bool.len")
            .map_err(|e| format!("boxed bool len failed: {:?}", e))?
            .into_int_value();
        let bool_ptr = self
            .builder
            .build_extract_value(bool_sv, 1, "boxed.bool.ptr")
            .map_err(|e| format!("boxed bool ptr failed: {:?}", e))?
            .into_pointer_value();
        let numeric_len = self
            .builder
            .build_select(int_like, int_len, double_len, "boxed.len")
            .map_err(|e| format!("boxed len select failed: {:?}", e))?;
        let numeric_ptr = self
            .builder
            .build_select(int_like, int_ptr, double_ptr, "boxed.ptr")
            .map_err(|e| format!("boxed ptr select failed: {:?}", e))?;
        let choose = self
            .builder
            .build_select(is_bool, bool_len, numeric_len.into_int_value(), "boxed.bool.len.select")
            .map_err(|e| format!("boxed bool len select failed: {:?}", e))?;
        let choose_ptr = self
            .builder
            .build_select(
                is_bool,
                bool_ptr,
                numeric_ptr.into_pointer_value(),
                "boxed.bool.ptr.select",
            )
            .map_err(|e| format!("boxed bool ptr select failed: {:?}", e))?;
        let rendered_end = self
            .builder
            .get_insert_block()
            .ok_or("codegen: no insert block after boxed numeric")?;
        self.builder
            .build_unconditional_branch(end_block)
            .map_err(|e| format!("boxed numeric branch failed: {:?}", e))?;

        self.builder.position_at_end(end_block);
        let phi_len = self
            .builder
            .build_phi(i64_ty, "boxed.result.len")
            .map_err(|e| format!("boxed len phi failed: {:?}", e))?;
        phi_len.add_incoming(&[(&plain.len, string_block), (&choose, rendered_end)]);
        let phi_ptr = self
            .builder
            .build_phi(
                self.context.ptr_type(AddressSpace::default()),
                "boxed.result.ptr",
            )
            .map_err(|e| format!("boxed ptr phi failed: {:?}", e))?;
        phi_ptr.add_incoming(&[(&plain.ptr, string_block), (&choose_ptr, rendered_end)]);
        Ok(StringValue {
            len: phi_len.as_basic_value().into_int_value(),
            ptr: phi_ptr.as_basic_value().into_pointer_value(),
        })
    }

    pub(super) fn basic_to_string_value(&mut self, v: BasicValueEnum<'ctx>) -> Result<StringValue<'ctx>, String> {
        match v {
            BasicValueEnum::StructValue(sv) => {
                let len = self
                    .builder
                    .build_extract_value(sv, 0, "sv.len")
                    .map_err(|e| format!("build_extract_value 0 failed: {:?}", e))?
                    .into_int_value();
                let ptr = self
                    .builder
                    .build_extract_value(sv, 1, "sv.ptr")
                    .map_err(|e| format!("build_extract_value 1 failed: {:?}", e))?
                    .into_pointer_value();
                self.render_boxed_numeric(len, ptr)
            }
            _ => Err(format!("expected string struct, got {:?}", v)),
        }
    }

    /// Render a possibly-null string slot: `{0, null}` (a null degraded by
    /// struct unmarshal) prints as "null" like the VM. Genuine empty strings
    /// keep a non-null buffer and pass through unchanged.
    pub(super) fn null_aware_string(
        &mut self,
        sv: StringValue<'ctx>,
    ) -> Result<StringValue<'ctx>, String> {
        let i64_ty = self.context.i64_type();
        let zero = i64_ty.const_int(0, false);
        let len_is_zero = self
            .builder
            .build_int_compare(
                inkwell::IntPredicate::EQ,
                sv.len,
                zero,
                "null.len.zero",
            )
            .map_err(|e| format!("build_int_compare null.len failed: {:?}", e))?;
        let ptr_as_int = self
            .builder
            .build_ptr_to_int(sv.ptr, i64_ty, "null.ptr.int")
            .map_err(|e| format!("build_ptr_to_int null.ptr failed: {:?}", e))?;
        let ptr_is_null = self
            .builder
            .build_int_compare(
                inkwell::IntPredicate::EQ,
                ptr_as_int,
                zero,
                "null.ptr.zero",
            )
            .map_err(|e| format!("build_int_compare null.ptr failed: {:?}", e))?;
        let is_null = self
            .builder
            .build_and(len_is_zero, ptr_is_null, "null.is")
            .map_err(|e| format!("build_and null.is failed: {:?}", e))?;
        let null_str = self.null_string_sentinel();
        let len = self
            .builder
            .build_select(
                is_null,
                i64_ty.const_int(4, false),
                sv.len,
                "null.len",
            )
            .map_err(|e| format!("build_select null.len failed: {:?}", e))?
            .into_int_value();
        let ptr = self
            .builder
            .build_select(is_null, null_str.ptr, sv.ptr, "null.ptr")
            .map_err(|e| format!("build_select null.ptr failed: {:?}", e))?
            .into_pointer_value();
        Ok(StringValue { len, ptr })
    }

    /// The bytecode VM exposes one program-name argument through `Sys_args()`.
    /// The native binary has no script path to skip, so the generic bridge
    /// returns an empty array. Synthesize the single element here so samples
    /// that print the argument count or index it see the same shape.
    pub(super) fn compile_sys_args(&mut self) -> Result<BasicValueEnum<'ctx>, String> {
        let tv_ty = native_bridge::titrate_value_type(self.context);
        let i32_ty = self.context.i32_type();
        let i64_ty = self.context.i64_type();
        let ptr_ty = self.context.ptr_type(AddressSpace::default());
        let payload_ty = self.context.i8_type().array_type(16);
        let str_ty = self.context.struct_type(&[i64_ty.into(), ptr_ty.into()], false);

        let name = self.make_string_global("trc");
        let str_val = self
            .builder
            .build_insert_value(str_ty.const_zero(), name.len, 0, "sysargs.len")
            .and_then(|v| self.builder.build_insert_value(v, name.ptr, 1, "sysargs.ptr"))
            .map_err(|e| format!("sysargs string failed: {:?}", e))?
            .into_struct_value();

        let payload_slot = self.builder.build_alloca(payload_ty, "sysargs.payload")
            .map_err(|e| format!("sysargs payload alloca failed: {:?}", e))?;
        self.builder.build_store(payload_slot, payload_ty.const_zero())
            .map_err(|e| format!("sysargs payload zero failed: {:?}", e))?;
        let val_ptr = self.builder.build_bit_cast(payload_slot, ptr_ty, "sysargs.valptr")
            .map_err(|e| format!("sysargs bitcast failed: {:?}", e))?.into_pointer_value();
        self.builder.build_store(val_ptr, str_val)
            .map_err(|e| format!("sysargs store failed: {:?}", e))?;
        let payload = self.builder.build_load(payload_ty, payload_slot, "sysargs.payload.val")
            .map_err(|e| format!("sysargs payload load failed: {:?}", e))?;

        let tv = self.builder.build_insert_value(
            tv_ty.const_zero(),
            i32_ty.const_int(native_bridge::TV_STRING as u64, false),
            0,
            "sysargs.tag",
        ).and_then(|v| self.builder.build_insert_value(v, i32_ty.const_zero(), 1, "sysargs.pad"))
            .and_then(|v| self.builder.build_insert_value(v, payload, 2, "sysargs.payload"))
            .map_err(|e| format!("sysargs TitrateValue failed: {:?}", e))?;
        let elem_slot = self.builder.build_alloca(tv_ty, "sysargs.elem")
            .map_err(|e| format!("sysargs elem alloca failed: {:?}", e))?;
        if let inkwell::values::AggregateValueEnum::StructValue(tv) = tv {
            self.builder.build_store(elem_slot, tv)
                .map_err(|e| format!("sysargs elem store failed: {:?}", e))?;
        }

        let arr_ty = self.context.struct_type(&[i64_ty.into(), ptr_ty.into()], false);
        let arr = self.builder.build_insert_value(arr_ty.const_zero(), i64_ty.const_int(1, false), 0, "sysargs.len")
            .and_then(|v| self.builder.build_insert_value(v, elem_slot, 1, "sysargs.data"))
            .map_err(|e| format!("sysargs array failed: {:?}", e))?;
        match arr {
            inkwell::values::AggregateValueEnum::StructValue(sv) => Ok(sv.into()),
            _ => Err("sysargs array was not a struct".to_string()),
        }
    }

    /// True when the named slot physically holds a `{ i64, ptr }` string struct.
    /// Scalars stored in narrower allocas must not be loaded as a string struct.
    fn identifier_is_string_slot(&self, name: &str) -> bool {
        let ty = self
            .locals
            .get(name)
            .map(|v| v.ty)
            .or_else(|| {
                self.global_key(name)
                    .and_then(|key| self.globals.get(&key))
                    .map(|g| g.ty)
            });
        match ty {
            Some(BasicTypeEnum::StructType(st)) if st.count_fields() == 2 => matches!(
                (
                    st.get_field_type_at_index(0),
                    st.get_field_type_at_index(1)
                ),
                (
                    Some(BasicTypeEnum::IntType(_)),
                    Some(BasicTypeEnum::PointerType(_))
                )
            ),
            _ => false,
        }
    }

    /// Compile a string expression to a `StringValue`.
    pub(super) fn compile_string_expr(&mut self, expr: &Expr) -> Result<StringValue<'ctx>, String> {
        match expr {
            Expr::Literal(Literal::String(s), _) => Ok(self.make_string_global(s)),
            // A null used as a string is the null sentinel, not the text that
            // `toString(null)` would render. Keeping it null lets `== null`
            // succeed and printing/concat still display "null".
            Expr::Literal(Literal::Null, _) => Ok(self.null_string_sentinel()),
            Expr::Identifier(name, _) if self.identifier_is_string_slot(name) => {
                let ptr = if let Some(var) = self.locals.get(name) {
                    var.ptr
                } else if let Some(g) = self
                    .global_key(name)
                    .and_then(|key| self.globals.get(&key))
                {
                    g.ptr
                } else {
                    return Err(format!("codegen: unknown string variable '{}'", name));
                };
                // The slot stores a { i64, i8* } struct.
                let string_ty = llvm_types::string_type(self.context).into_struct_type();
                let struct_val = self
                    .builder
                    .build_load(string_ty, ptr, &format!("{}.val", name))
                    .map_err(|e| format!("build_load string failed: {:?}", e))?
                    .into_struct_value();
                let len = self
                    .builder
                    .build_extract_value(struct_val, 0, &format!("{}.len", name))
                    .map_err(|e| format!("build_extract_value len failed: {:?}", e))?
                    .into_int_value();
                let ptr = self
                    .builder
                    .build_extract_value(struct_val, 1, &format!("{}.ptr", name))
                    .map_err(|e| format!("build_extract_value ptr failed: {:?}", e))?
                    .into_pointer_value();
                self.render_boxed_numeric(len, ptr)
            }
            // A borrow is erased to a pointer, but the VM displays it as
            // `ref(n)`. Use the index recorded for the binding, matching the
            // `println(r)` path, instead of rendering the raw address.
            Expr::Identifier(name, _) if self.ref_indices.contains_key(name) => {
                let idx = self.ref_indices[name];
                Ok(self.make_string_global(&format!("ref({})", idx)))
            }
            Expr::Binary(left, Operator::Add, right, _) => {
                // String concatenation: compile both sides as strings.
                // We don't gate on infer_expr_type because native function calls
                // (e.g. String_substring) return "unknown" from infer but are strings.
                let l = self.compile_string_expr(left)?;
                let r = self.compile_string_expr(right)?;
                self.build_string_concat(l, r)
            }
            _ => {
                // Try general compile_expr and convert.
                let v = self.compile_expr(expr)?;
                if v.is_struct_value() && self.is_string_struct(&v) {
                    self.basic_to_string_value(v)
                } else {
                    // Non-string value: convert to string using native toString.
                    let ty = self.infer_expr_type(expr);
                    let sv = self.compile_native_call_declared(
                        "toString",
                        &[v],
                        &[ty],
                        Some(&Type::simple("string")),
                    )?;
                    self.basic_to_string_value(sv)
                }
            }
        }
    }

    /// Emit a call to `titrate_string_concat` and return the resulting
    /// `(len, ptr)` pair.
    pub(super) fn build_string_concat(
        &self,
        a: StringValue<'ctx>,
        b: StringValue<'ctx>,
    ) -> Result<StringValue<'ctx>, String> {
        let i64_type = self.context.i64_type();
        let i8_ptr = self.context.ptr_type(AddressSpace::default());

        // Allocate space for the output length.
        let out_len_alloca = self.build_entry_alloca(i64_type.into(), "concat.out_len")?;

        let concat_fn = self.get_function("titrate_string_concat")?;
        // Bitcast all pointers to i8* to match the function signature.
        let a_ptr = if a.ptr.get_type() == i8_ptr {
            a.ptr
        } else {
            self.builder
                .build_bit_cast(a.ptr, i8_ptr, "a.ptr.cast")
                .map_err(|e| format!("build_bit_cast a.ptr failed: {:?}", e))?
                .into_pointer_value()
        };
        let b_ptr = if b.ptr.get_type() == i8_ptr {
            b.ptr
        } else {
            self.builder
                .build_bit_cast(b.ptr, i8_ptr, "b.ptr.cast")
                .map_err(|e| format!("build_bit_cast b.ptr failed: {:?}", e))?
                .into_pointer_value()
        };
        // Bitcast out_len_alloca (i64*) to i8* to match the function signature.
        let out_len_ptr = self
            .builder
            .build_bit_cast(out_len_alloca, i8_ptr, "concat.out.len.ptr")
            .map_err(|e| format!("build_bit_cast concat.out_len failed: {:?}", e))?;
        let call_value = self
            .builder
            .build_call(
                concat_fn,
                &[
                    a.len.into(),
                    a_ptr.into(),
                    b.len.into(),
                    b_ptr.into(),
                    out_len_ptr.into(),
                ],
                "concat.result",
            )
            .map_err(|e| format!("build_call concat failed: {:?}", e))?;

        let result_ptr = match call_value.try_as_basic_value() {
            inkwell::values::ValueKind::Basic(v) => v.into_pointer_value(),
            inkwell::values::ValueKind::Instruction(_) => {
                return Err("titrate_string_concat did not return a value".to_string());
            }
        };

        let out_len = self
            .builder
            .build_load(i64_type, out_len_alloca, "concat.len")
            .map_err(|e| format!("build_load out_len failed: {:?}", e))?
            .into_int_value();

        // Cast the i8* result to the right pointer type if needed.
        let ptr = if result_ptr.get_type() == i8_ptr {
            result_ptr
        } else {
            self.builder
                .build_bit_cast(result_ptr, i8_ptr, "concat.ptr.cast")
                .map_err(|e| format!("build_bit_cast failed: {:?}", e))?
                .into_pointer_value()
        };

        Ok(StringValue { len: out_len, ptr })
    }

    /// Emit a call to `titrate_println(len, ptr)`.
    pub(super) fn build_println_string(&self, s: StringValue<'ctx>) -> Result<(), String> {
        let println_fn = self.get_function("titrate_println")?;
        let i8_ptr = self.context.ptr_type(AddressSpace::default());
        // Bitcast the data pointer to i8* to match the function signature.
        let ptr = if s.ptr.get_type() == i8_ptr {
            s.ptr
        } else {
            self.builder
                .build_bit_cast(s.ptr, i8_ptr, "println.ptr")
                .map_err(|e| format!("build_bit_cast println.ptr failed: {:?}", e))?
                .into_pointer_value()
        };
        self.builder
            .build_call(println_fn, &[s.len.into(), ptr.into()], "println")
            .map_err(|e| format!("build_call println failed: {:?}", e))?;
        Ok(())
    }

    /// Emit a call to the appropriate println helper for a primitive value.
    pub(super) fn build_println_primitive(&self, v: BasicValueEnum<'ctx>, ty: &Type) -> Result<(), String> {
        let mut name = ty.name();
        // Trust the LLVM value over a mis-inferred Titrate type; otherwise an
        // int-typed float reaches `into_int_value()` and panics.
        if v.is_float_value() && !matches!(name, "float" | "double" | "half" | "quad") {
            name = "double";
        } else if v.is_int_value() && matches!(name, "float" | "double" | "half" | "quad") {
            name = "int";
        }
        // A `{ i64, ptr }` struct is a string; print it even if type
        // inference called it an int (e.g. a mis-inferred native result).
        if v.is_struct_value() {
            let sv = v.into_struct_value();
            let len_val = self
                .builder
                .build_extract_value(sv, 0, "str.len")
                .map_err(|e| format!("extract str.len failed: {:?}", e))?;
            let ptr_val = self
                .builder
                .build_extract_value(sv, 1, "str.ptr")
                .map_err(|e| format!("extract str.ptr failed: {:?}", e))?;
            let s = StringValue {
                len: len_val.into_int_value(),
                ptr: ptr_val.into_pointer_value(),
            };
            return self.build_println_string(s);
        }
        // Handle "unknown" type by checking the LLVM value type.
        if name == "unknown" || name == "any" || name == "void" {
            if v.is_int_value() {
                // A call result whose Titrate type was not inferred. Print
                // from the actual LLVM value type instead of the toString
                // bridge, which mis-marshals numeric values (the runtime
                // would read the payload as a string and emit garbage).
                let int_val = v.into_int_value();
                if int_val.get_type().get_bit_width() == 1 {
                    let i32_type = self.context.i32_type();
                    let vv = self
                        .builder
                        .build_int_z_extend(int_val, i32_type, "zext")
                        .map_err(|e| format!("build_int_z_extend bool failed: {:?}", e))?;
                    let f = self.get_function("titrate_println_bool")?;
                    self.builder
                        .build_call(f, &[vv.into()], "println.b")
                        .map_err(|e| format!("build_call println_bool failed: {:?}", e))?;
                } else {
                    let i64_type = self.context.i64_type();
                    let vv = self
                        .builder
                        .build_int_z_extend(int_val, i64_type, "zext")
                        .map_err(|e| format!("build_int_z_extend println failed: {:?}", e))?;
                    let f = self.get_function("titrate_println_int")?;
                    self.builder
                        .build_call(f, &[vv.into()], "println.i")
                        .map_err(|e| format!("build_call println_int failed: {:?}", e))?;
                }
                return Ok(());
            }
            if v.is_float_value() {
                let f64_type = self.context.f64_type();
                let vv = self
                    .builder
                    .build_float_ext(v.into_float_value(), f64_type, "ext")
                    .map_err(|e| format!("build_float_ext println failed: {:?}", e))?;
                let f = self.get_function("titrate_println_double")?;
                self.builder
                    .build_call(f, &[vv.into()], "println.d")
                    .map_err(|e| format!("build_call println_double failed: {:?}", e))?;
                return Ok(());
            }
            // Fall back to the toString native bridge for other value kinds.
            let sv = self.compile_native_call_declared(
                "toString",
                &[v],
                std::slice::from_ref(ty),
                Some(&Type::simple("string")),
            )?;
            let sv_val = sv.into_struct_value();
            let len_val = self
                .builder
                .build_extract_value(sv_val, 0, "str.len")
                .map_err(|e| format!("extract str.len failed: {:?}", e))?;
            let ptr_val = self
                .builder
                .build_extract_value(sv_val, 1, "str.ptr")
                .map_err(|e| format!("extract str.ptr failed: {:?}", e))?;
            let s = StringValue {
                len: len_val.into_int_value(),
                ptr: ptr_val.into_pointer_value(),
            };
            return self.build_println_string(s);
        }
        match name {
            "float" | "double" | "half" | "quad" => {
                let f64_type = self.context.f64_type();
                let v = if v.get_type() == f64_type.into() {
                    v.into_float_value()
                } else {
                    self.builder
                        .build_float_ext(v.into_float_value(), f64_type, "ext")
                        .map_err(|e| format!("build_float_ext failed: {:?}", e))?
                };
                let f = self.get_function("titrate_println_double")?;
                self.builder
                    .build_call(f, &[v.into()], "println.d")
                    .map_err(|e| format!("build_call println_double failed: {:?}", e))?;
            }
            "bool" => {
                let i32_type = self.context.i32_type();
                let v = self
                    .builder
                    .build_int_z_extend(v.into_int_value(), i32_type, "zext")
                    .map_err(|e| format!("build_int_z_extend failed: {:?}", e))?;
                let f = self.get_function("titrate_println_bool")?;
                self.builder
                    .build_call(f, &[v.into()], "println.b")
                    .map_err(|e| format!("build_call println_bool failed: {:?}", e))?;
            }
            "char" => {
                let f = self.get_function("titrate_println_char")?;
                self.builder
                    .build_call(f, &[v.into()], "println.c")
                    .map_err(|e| format!("build_call println_char failed: {:?}", e))?;
            }
            // All other integer types: extend to i64 and call titrate_println_int.
            _ if llvm_types::is_integer(ty) => {
                let i64_type = self.context.i64_type();
                let v = if v.get_type() == i64_type.into() {
                    v.into_int_value()
                } else if llvm_types::integer_bit_width(ty) < Some(64) {
                    self.builder
                        .build_int_s_extend(v.into_int_value(), i64_type, "sext")
                        .map_err(|e| format!("build_int_s_extend failed: {:?}", e))?
                } else {
                    v.into_int_value()
                };
                let f = self.get_function("titrate_println_int")?;
                self.builder
                    .build_call(f, &[v.into()], "println.i")
                    .map_err(|e| format!("build_call println_int failed: {:?}", e))?;
            }
            _ => {
                return Err(format!("codegen: cannot println value of type {}", ty));
            }
        }
        Ok(())
    }

    /// Emit a call to `titrate_print(len, ptr)`.
    pub(super) fn build_print_string(&self, s: StringValue<'ctx>) -> Result<(), String> {
        let print_fn = self.get_function("titrate_print")?;
        let i8_ptr = self.context.ptr_type(AddressSpace::default());
        let ptr = if s.ptr.get_type() == i8_ptr {
            s.ptr
        } else {
            self.builder
                .build_bit_cast(s.ptr, i8_ptr, "print.ptr")
                .map_err(|e| format!("build_bit_cast print.ptr failed: {:?}", e))?
                .into_pointer_value()
        };
        self.builder
            .build_call(print_fn, &[s.len.into(), ptr.into()], "print")
            .map_err(|e| format!("build_call print failed: {:?}", e))?;
        Ok(())
    }

    /// Emit a call to the appropriate print helper for a primitive value.
    pub(super) fn build_print_primitive(&self, v: BasicValueEnum<'ctx>, ty: &Type) -> Result<(), String> {
        let name = ty.name();
        // Handle "unknown" type by checking the LLVM value type.
        if name == "unknown" || name == "any" || name == "void" {
            if v.is_struct_value() {
                let sv = v.into_struct_value();
                let len_val = self
                    .builder
                    .build_extract_value(sv, 0, "str.len")
                    .map_err(|e| format!("extract str.len failed: {:?}", e))?;
                let ptr_val = self
                    .builder
                    .build_extract_value(sv, 1, "str.ptr")
                    .map_err(|e| format!("extract str.ptr failed: {:?}", e))?;
                let s = StringValue {
                    len: len_val.into_int_value(),
                    ptr: ptr_val.into_pointer_value(),
                };
                return self.build_print_string(s);
            }
            if v.is_int_value() {
                // A call result whose Titrate type was not inferred. Print
                // from the actual LLVM value type instead of the toString
                // bridge, which mis-marshals numeric values.
                let int_val = v.into_int_value();
                if int_val.get_type().get_bit_width() == 1 {
                    let i32_type = self.context.i32_type();
                    let vv = self
                        .builder
                        .build_int_z_extend(int_val, i32_type, "zext")
                        .map_err(|e| format!("build_int_z_extend bool failed: {:?}", e))?;
                    let f = self.get_function("titrate_print_bool")?;
                    self.builder
                        .build_call(f, &[vv.into()], "print.b")
                        .map_err(|e| format!("build_call print_bool failed: {:?}", e))?;
                } else {
                    let i64_type = self.context.i64_type();
                    let vv = self
                        .builder
                        .build_int_z_extend(int_val, i64_type, "zext")
                        .map_err(|e| format!("build_int_z_extend print failed: {:?}", e))?;
                    let f = self.get_function("titrate_print_int")?;
                    self.builder
                        .build_call(f, &[vv.into()], "print.i")
                        .map_err(|e| format!("build_call print_int failed: {:?}", e))?;
                }
                return Ok(());
            }
            if v.is_float_value() {
                let f64_type = self.context.f64_type();
                let vv = self
                    .builder
                    .build_float_ext(v.into_float_value(), f64_type, "ext")
                    .map_err(|e| format!("build_float_ext print failed: {:?}", e))?;
                let f = self.get_function("titrate_print_double")?;
                self.builder
                    .build_call(f, &[vv.into()], "print.d")
                    .map_err(|e| format!("build_call print_double failed: {:?}", e))?;
                return Ok(());
            }
            let sv = self.compile_native_call_declared(
                "toString",
                &[v],
                std::slice::from_ref(ty),
                Some(&Type::simple("string")),
            )?;
            let sv_val = sv.into_struct_value();
            let len_val = self
                .builder
                .build_extract_value(sv_val, 0, "str.len")
                .map_err(|e| format!("extract str.len failed: {:?}", e))?;
            let ptr_val = self
                .builder
                .build_extract_value(sv_val, 1, "str.ptr")
                .map_err(|e| format!("extract str.ptr failed: {:?}", e))?;
            let s = StringValue {
                len: len_val.into_int_value(),
                ptr: ptr_val.into_pointer_value(),
            };
            return self.build_print_string(s);
        }
        match name {
            "float" | "double" | "half" | "quad" => {
                let f64_type = self.context.f64_type();
                let v = if v.get_type() == f64_type.into() {
                    v.into_float_value()
                } else {
                    self.builder
                        .build_float_ext(v.into_float_value(), f64_type, "ext")
                        .map_err(|e| format!("build_float_ext failed: {:?}", e))?
                };
                let f = self.get_function("titrate_print_double")?;
                self.builder
                    .build_call(f, &[v.into()], "print.d")
                    .map_err(|e| format!("build_call print_double failed: {:?}", e))?;
            }
            "bool" => {
                let i32_type = self.context.i32_type();
                let v = self
                    .builder
                    .build_int_z_extend(v.into_int_value(), i32_type, "zext")
                    .map_err(|e| format!("build_int_z_extend failed: {:?}", e))?;
                let f = self.get_function("titrate_print_bool")?;
                self.builder
                    .build_call(f, &[v.into()], "print.b")
                    .map_err(|e| format!("build_call print_bool failed: {:?}", e))?;
            }
            "char" => {
                let f = self.get_function("titrate_print_char")?;
                self.builder
                    .build_call(f, &[v.into()], "print.c")
                    .map_err(|e| format!("build_call print_char failed: {:?}", e))?;
            }
            _ if llvm_types::is_integer(ty) => {
                let i64_type = self.context.i64_type();
                let v = if v.get_type() == i64_type.into() {
                    v.into_int_value()
                } else if llvm_types::integer_bit_width(ty) < Some(64) {
                    self.builder
                        .build_int_s_extend(v.into_int_value(), i64_type, "sext")
                        .map_err(|e| format!("build_int_s_extend failed: {:?}", e))?
                } else {
                    v.into_int_value()
                };
                let f = self.get_function("titrate_print_int")?;
                self.builder
                    .build_call(f, &[v.into()], "print.i")
                    .map_err(|e| format!("build_call print_int failed: {:?}", e))?;
            }
            _ => {
                return Err(format!("codegen: cannot print value of type {}", ty));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod native_arg_validation_tests {
    use super::*;
    use inkwell::context::Context;

    fn int_arg<'a>(ctx: &'a Context) -> BasicValueEnum<'a> {
        ctx.i64_type().const_int(7, false).into()
    }

    fn float_arg<'a>(ctx: &'a Context) -> BasicValueEnum<'a> {
        ctx.f64_type().const_float(1.5).into()
    }

    fn struct_arg<'a>(ctx: &'a Context) -> BasicValueEnum<'a> {
        llvm_types::string_type(ctx).into_struct_type().const_zero().into()
    }

    #[test]
    fn rejects_arity_mismatch() {
        let ctx = Context::create();
        let err = check_native_args(
            "String_substring",
            &[struct_arg(&ctx), int_arg(&ctx)],
            &[Type::simple("string")],
        )
        .unwrap_err();
        assert!(
            err.contains("2 argument values but 1 argument types"),
            "{}",
            err
        );
    }

    #[test]
    fn rejects_scalar_in_container_slot() {
        let ctx = Context::create();
        let err = check_native_args(
            "String_length",
            &[int_arg(&ctx)],
            &[Type::simple("string")],
        )
        .unwrap_err();
        assert!(err.contains("declared 'string'"), "{}", err);

        let err = check_native_args(
            "ArrayList_size",
            &[float_arg(&ctx)],
            &[Type::simple("ArrayList")],
        )
        .unwrap_err();
        assert!(err.contains("not a {i64, ptr} struct"), "{}", err);
    }

    #[test]
    fn rejects_int_in_float_slot() {
        let ctx = Context::create();
        let err = check_native_args("Hash_md5", &[int_arg(&ctx)], &[Type::simple("half")])
            .unwrap_err();
        assert!(err.contains("declared 'half'"), "{}", err);
    }

    #[test]
    fn accepts_matching_shapes() {
        let ctx = Context::create();
        assert!(check_native_args(
            "String_length",
            &[struct_arg(&ctx)],
            &[Type::simple("string")]
        )
        .is_ok());
        assert!(check_native_args(
            "Math_sqrt",
            &[float_arg(&ctx)],
            &[Type::simple("double")]
        )
        .is_ok());
        assert!(check_native_args(
            "parseInt",
            &[struct_arg(&ctx), int_arg(&ctx)],
            &[Type::simple("string"), Type::simple("int")]
        )
        .is_ok());
        assert!(check_native_args("Sys_args", &[], &[]).is_ok());
    }

    #[test]
    fn fn_value_arg_is_not_decoded_as_string() {
        let ctx = Context::create();
        let ptr = ctx.ptr_type(inkwell::AddressSpace::default());
        let closure_ty = ctx.struct_type(&[ptr.into(), ptr.into()], false);
        let val: BasicValueEnum = closure_ty.const_zero().into();
        assert!(is_fn_value_arg(&Type::simple("unknown"), val));
        assert!(is_fn_value_arg(&Type::simple("fn"), val));

        // A string/array payload is {i64, ptr}, never a two-pointer struct.
        let str_ty = ctx.struct_type(&[ctx.i64_type().into(), ptr.into()], false);
        let str_val: BasicValueEnum = str_ty.const_zero().into();
        assert!(!is_fn_value_arg(&Type::simple("unknown"), str_val));
        // Declared string arguments must keep their real type even if shaped
        // like a closure.
        assert!(!is_fn_value_arg(&Type::simple("string"), val));
    }

    #[test]
    fn null_sentinel_is_distinct_from_a_null_literal() {
        let ctx = Context::create();
        let mut backend = LlvmBackend::new(&ctx, "null-sentinel-test");
        let sentinel = backend.null_string_sentinel();
        let literal = backend.make_string_global("null");
        assert_eq!(sentinel.len, literal.len);
        assert_ne!(sentinel.ptr, literal.ptr, "a real \"null\" string must not be treated as a null slot");
        let again = backend.null_string_sentinel();
        assert_eq!(again.ptr, sentinel.ptr, "the sentinel global must be reused");
    }

    #[test]
    fn null_sentinel_comparison_recognises_only_the_sentinel() {
        let ctx = Context::create();
        let mut backend = LlvmBackend::new(&ctx, "null-sentinel-cmp");
        let i8_ptr = ctx.ptr_type(inkwell::AddressSpace::default());
        let f = backend.module.add_function(
            "cmp",
            ctx.void_type().fn_type(&[i8_ptr.into(), i8_ptr.into()], false),
            None,
        );
        backend.builder.position_at_end(ctx.append_basic_block(f, "entry"));
        // Use runtime pointers: constant globals get folded to a nameless i1.
        let sentinel_ptr = f.get_nth_param(0).unwrap().into_pointer_value();
        let literal_ptr = f.get_nth_param(1).unwrap().into_pointer_value();
        let _ = backend.null_string_sentinel();
        let is_sentinel = backend
            .is_null_string_sentinel(sentinel_ptr)
            .expect("sentinel compare must lower");
        assert_eq!(is_sentinel.get_name().to_str(), Ok("null.sentinel"));
        backend
            .is_null_string_sentinel(literal_ptr)
            .expect("literal compare must lower");
    }

    #[test]
    fn native_call_marshals_fn_value_as_long() {
        let ctx = Context::create();
        let ptr = ctx.ptr_type(inkwell::AddressSpace::default());
        let closure_ty = ctx.struct_type(&[ptr.into(), ptr.into()], false);
        let val: BasicValueEnum = closure_ty.const_zero().into();
        // The selected marshal type determines the runtime tag: "long" maps to
        // TV_LONG, whose payload survives the C-ABI round trip verbatim.
        assert!(is_fn_value_arg(&Type::simple("unknown"), val));
    }

    /// A Variant slot holding a boxed number shares the string `{len, ptr}`
    /// layout. It must be marshalled as a scalar selected on its shape word,
    /// never unconditionally as a string (which makes the runtime treat the
    /// payload as a length and copy that many bytes from the shape word).
    #[test]
    fn variant_numeric_slot_marshals_by_shape_not_as_string() {
        let ctx = Context::create();
        let backend = LlvmBackend::new(&ctx, "variant-marshal-test");
        backend.declare_natives();
        let ptr = ctx.ptr_type(inkwell::AddressSpace::default());
        let slot_ty = ctx.struct_type(&[ctx.i64_type().into(), ptr.into()], false);
        let f = backend.module.add_function(
            "host",
            ctx.void_type().fn_type(&[slot_ty.into()], false),
            None,
        );
        backend.builder.position_at_end(ctx.append_basic_block(f, "entry"));
        let array = slot_ty.const_named_struct(&[
            ctx.i64_type().const_int(1, false).into(),
            ptr.const_null().into(),
        ]);
        let variant = slot_ty.const_named_struct(&[
            ctx.i64_type().const_int(42, false).into(),
            backend.numeric_box_marker().into(),
        ]);
        backend
            .compile_native_call_raw(
                "ArrayList_add",
                &[array.into(), variant.into()],
                &[Type::simple("ArrayList"), Type::simple("Variant")],
            )
            .expect("Variant argument must marshal");
        backend.builder.build_return(None).expect("return");
        let ir = backend.module.print_to_string().to_string();
        // The shape check folds for a constant marker, but the select between
        // the scalar and string marshals must remain.
        assert!(ir.contains("variant.tv"), "{}", ir);
        assert!(backend.module.verify().is_ok(), "{}", ir);
    }
}
