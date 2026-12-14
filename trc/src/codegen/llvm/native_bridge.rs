//! Native function bridge for the LLVM codegen.
//!
//! This module provides the mapping from Titrate native function names
//! (e.g. `Math_sin`) to C-ABI wrapper symbols (e.g. `titrate_Math_sin`),
//! and the marshalling code that converts between LLVM-level values and
//! the C-ABI `TitrateValue` tagged union.
//!
//! All native wrappers share the same C signature:
//!   `TitrateValue titrate_<Name>(const TitrateValue* args, size_t arg_count)`
//!
//! The LLVM representation of `TitrateValue` is:
//!   `{ i32 tag, i32 pad, [16 x i8] payload }`  (24 bytes)
//!
//! Marshalling strategy:
//! - Primitives (int, long, double, float, bool, char) are stored directly
//!   in the 16-byte payload via type-punning through an alloca.
//! - Strings (`{ i64, i8* }`) are stored directly (they fit in 16 bytes).
//! - The result is unmarshalled by reading the payload back as the expected
//!   LLVM type.

use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::types::{BasicTypeEnum, StructType};
use inkwell::values::{BasicValueEnum, PointerValue, StructValue};
use inkwell::AddressSpace;

use crate::ast::{Expr, Type};
use crate::bytecode::vm::natives::lookup_builtin_native;
use super::types as llvm_types;

// C-ABI type tags (must match titrate_native/src/lib.rs).
pub const TV_VOID: i32 = 0;
pub const TV_NULL: i32 = 1;
pub const TV_BOOL: i32 = 2;
pub const TV_BYTE: i32 = 3;
pub const TV_SHORT: i32 = 4;
pub const TV_INT: i32 = 5;
pub const TV_LONG: i32 = 6;
/// Vast/Uvast values are carried as handles registered in the runtime's
/// thread-local registry (the C payload union cannot hold i128 directly).
pub const TV_VAST: i32 = 7;
pub const TV_UVAST: i32 = 8;
pub const TV_DOUBLE: i32 = 10;
pub const TV_FLOAT: i32 = 9;
pub const TV_CHAR: i32 = 11;
pub const TV_STRING: i32 = 12;
pub const TV_ARRAY: i32 = 13;
/// Opaque handle (JsonValue, class instances registered by the native runtime).
pub const TV_CLASS_INSTANCE: i32 = 14;
/// Tuple payload: a `TitrateArray` of boxed elements (same layout as TV_ARRAY).
pub const TV_TUPLE: i32 = 18;
/// Runtime halves are stored as f32; LLVM lowers `half` to f16.
pub const TV_HALF: i32 = 19;
/// Runtime quads are f64 (Value::Quad(f64)); codegen lowers `quad` to f64 too.
pub const TV_QUAD: i32 = 20;

/// Build an alloca in the function's entry block so loop-body temporaries do
/// not grow the stack on every iteration.
fn entry_alloca<'ctx>(
    builder: &Builder<'ctx>,
    ty: BasicTypeEnum<'ctx>,
    name: &str,
) -> Result<PointerValue<'ctx>, String> {
    let saved = builder.get_insert_block();
    if let Some(entry) = saved
        .and_then(|b| b.get_parent())
        .and_then(|f| f.get_first_basic_block())
    {
        if let Some(first) = entry.get_first_instruction() {
            builder.position_before(&first);
        } else {
            builder.position_at_end(entry);
        }
    }
    let result = builder
        .build_alloca(ty, name)
        .map_err(|e| format!("build_alloca '{}' failed: {:?}", name, e));
    // Mirror Rust's 8-byte TitrateValue alignment (LLVM computes only 4 for
    // {i32, i32, [16 x i8]}); native array iteration dereferences aligned.
    // Never reduce a type's natural alignment: fp128 requires 16 and an
    // 8-aligned fp128 slot faults on an aligned store.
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
        builder.position_at_end(saved);
    }
    result
}

/// Return the LLVM struct type for `TitrateValue`: `{ i32, i32, [16 x i8] }`.
pub fn titrate_value_type<'ctx>(context: &'ctx Context) -> StructType<'ctx> {
    let i32_ty = context.i32_type();
    let payload_ty = context.i8_type().array_type(16);
    context.struct_type(&[i32_ty.into(), i32_ty.into(), payload_ty.into()], false)
}

/// Return the LLVM struct type for `TitrateArray`: `{ i64, ptr }`.
pub fn titrate_array_type<'ctx>(context: &'ctx Context) -> StructType<'ctx> {
    let i64_ty = context.i64_type();
    let ptr_ty = context.ptr_type(AddressSpace::default());
    context.struct_type(&[i64_ty.into(), ptr_ty.into()], false)
}

/// Convert a native function name (e.g. `Math_sin`) to its C wrapper symbol
/// (e.g. `titrate_Math_sin`).
pub fn native_name_to_c_name(name: &str) -> String {
    format!("titrate_{}", name)
}

/// Native names called directly by stdlib `.tr` modules but implemented only
/// by the native bridge (no bytecode-VM registration). Without this table a
/// bare call such as `Nntp_connect(...)` is treated as an unknown user function
/// and codegen aborts with "codegen: unknown function". The runtime side of the
/// bridge provides neutral values for these names (see
/// `titrate_native::wrappers::stdlib_native_stub`).
const STDLIB_BRIDGE_NATIVE_RETURNS: &[(&str, &str)] = &[
    ("File_readText", "string"),
    ("Nntp_connect", "long"),
    ("Nntp_readLine", "string"),
    ("Nntp_write", "void"),
    ("Nntp_close", "void"),
    ("Pop3_connect", "long"),
    ("Pop3_readLine", "string"),
    ("Pop3_write", "void"),
    ("Pop3_close", "void"),
    ("Pop3_md5Hex", "string"),
    ("Smtp_connect", "bool"),
    ("Smtp_authenticate", "bool"),
    ("Smtp_send", "bool"),
    ("Smtp_disconnect", "void"),
    ("Telnet_connect", "long"),
    ("Telnet_read", "string"),
    ("Telnet_write", "void"),
    ("Telnet_setTimeout", "void"),
    ("Telnet_close", "void"),
    ("XmlRpc_post", "string"),
    ("XmlRpc_serve", "void"),
    ("XmlRpc_stop", "void"),
];

/// Return true if `name` is a registered native function.
pub fn is_native_function(name: &str) -> bool {
    lookup_builtin_native(name).is_some()
        || STDLIB_BRIDGE_NATIVE_RETURNS
            .iter()
            .any(|(native, _)| *native == name)
}

/// True when a Titrate type name crosses the C ABI as an object reference or
/// an opaque runtime handle rather than as a primitive scalar/struct. Such
/// values are carried as 64-bit bits under a class-instance tag; storing them
/// under `TV_INT` would truncate a pointer and mislabel the payload.
pub fn is_opaque_reference_type(name: &str) -> bool {
    if matches!(
        name,
        "bool"
            | "byte"
            | "short"
            | "int"
            | "long"
            | "vast"
            | "uvast"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "size"
            | "float"
            | "double"
            | "half"
            | "quad"
            | "char"
            | "string"
            | "void"
            | "array"
            | "ArrayList"
            | "HashMap"
            | "Result"
            | "Ok"
            | "Err"
            | "Optional"
    ) {
        return false;
    }
    name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

/// Convert an object pointer or handle id into the 64-bit payload slot used
/// by the class-instance / handle tags.
fn opaque_payload_bits<'ctx>(
    context: &'ctx Context,
    builder: &Builder<'ctx>,
    value: BasicValueEnum<'ctx>,
    name: &str,
) -> Result<BasicValueEnum<'ctx>, String> {
    let i64_ty = context.i64_type();
    if value.is_pointer_value() {
        let bits = builder
            .build_ptr_to_int(value.into_pointer_value(), i64_ty, name)
            .map_err(|e| format!("build_ptr_to_int {} failed: {:?}", name, e))?;
        Ok(bits.into())
    } else if value.is_int_value() {
        let iv = value.into_int_value();
        let width = iv.get_type().get_bit_width();
        if width == 64 {
            Ok(iv.into())
        } else if width < 64 {
            let ext = builder
                .build_int_z_extend(iv, i64_ty, name)
                .map_err(|e| format!("build_int_z_extend {} failed: {:?}", name, e))?;
            Ok(ext.into())
        } else {
            let trunc = builder
                .build_int_truncate(iv, i64_ty, name)
                .map_err(|e| format!("build_int_truncate {} failed: {:?}", name, e))?;
            Ok(trunc.into())
        }
    } else {
        Err(format!("codegen: cannot marshal '{}' value as an opaque handle", name))
    }
}

/// Try to extract a native function name from a call callee expression.
///
/// Returns `Some("Math_sin")` for:
/// - `Math.sin(x)`  -> MemberAccess(Identifier("Math"), "sin")
/// - `Math::sin(x)` -> StaticCall { class_name: "Math", method: "sin" }
///
/// Returns `Some("parseInt")` for:
/// - `parseInt(s)`  -> Identifier("parseInt")
///
/// Returns `None` if the callee is not a recognizable native call pattern.
pub fn try_native_call_name(callee: &Expr) -> Option<String> {
    match callee {
        // Module.method(args): Math.sin(x) -> Math_sin
        Expr::MemberAccess(namespace, method, _) => {
            if let Expr::Identifier(ns, _) = &**namespace {
                // These are stdlib wrappers that return compiled class objects
                // (Json.parse converts a native handle, File.open builds a real
                // File instance). Calling the same-named native directly would
                // leave an opaque handle where compiled code expects a pointer.
                if (ns == "Json" && (method == "parse" || method == "stringify"))
                    || (ns == "File" && method == "open")
                {
                    return None;
                }
                let native_name = format!("{}_{}", ns, method);
                if is_native_function(&native_name) {
                    return Some(native_name);
                }
            }
            None
        }
        // ClassName::method(args): Math::sin(x) -> Math_sin
        Expr::StaticCall { class_name, method, .. } => {
            let native_name = format!("{}_{}", class_name, method);
            if is_native_function(&native_name) {
                return Some(native_name);
            }
            None
        }
        // Bare function: parseInt(s) -> parseInt
        Expr::Identifier(name, _) => {
            if is_native_function(name) {
                Some(name.clone())
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Declare a single native wrapper function in the LLVM module.
///
/// The function signature is:
///   `TitrateValue titrate_<name>(TitrateValue* args, usize arg_count)`
pub fn declare_native<'ctx>(
    context: &'ctx Context,
    module: &Module<'ctx>,
    native_name: &str,
) {
    let tv_ty = titrate_value_type(context);
    let tv_ptr = context.ptr_type(AddressSpace::default());
    let usize_type = if cfg!(target_pointer_width = "64") {
        context.i64_type()
    } else {
        context.i32_type()
    };
    let fn_ty = tv_ty.fn_type(&[tv_ptr.into(), usize_type.into()], false);
    let c_name = native_name_to_c_name(native_name);
    if module.get_function(&c_name).is_none() {
        module.add_function(&c_name, fn_ty, Some(Linkage::External));
    }
}

/// Declare all native wrapper functions in the LLVM module.
pub fn declare_all_natives<'ctx>(context: &'ctx Context, module: &Module<'ctx>) {
    // We declare natives lazily (on first use) to avoid declaring 359
    // functions that may never be called. The `declare_native` function
    // is called from `emit_native_call` when a native is first referenced.
    let _ = (context, module);
}

/// Marshal an LLVM value into a `TitrateValue` struct value.
///
/// The `ty` parameter is the Titrate type of the value, used to determine
/// the correct tag.
pub fn marshal_to_titrate<'ctx>(
    context: &'ctx Context,
    builder: &Builder<'ctx>,
    value: BasicValueEnum<'ctx>,
    ty: &Type,
    marker: Option<PointerValue<'ctx>>,
) -> Result<inkwell::values::StructValue<'ctx>, String> {
    let i32_ty = context.i32_type();
    let payload_ty = context.i8_type().array_type(16);
    let tv_ty = titrate_value_type(context);

    let type_name = ty.name();
    // The C ABI carries vast/uvast through a thread-local handle registry that
    // generated IR cannot populate. Reject it instead of corrupting the operand.
    if type_name == "vast" || type_name == "uvast" {
        return Err(format!(
            "codegen: native bridge cannot marshal '{}': the runtime carries it through a handle registry that generated IR cannot populate",
            type_name
        ));
    }

    let (tag, stored_value): (i32, BasicValueEnum<'ctx>) = match type_name {
        "bool" => (TV_BOOL, value),
        "byte" => (TV_BYTE, value),
        "short" => (TV_SHORT, value),
        "int" | "u8" | "u16" | "u32" => (TV_INT, value),
        "long" | "u64" | "size" => (TV_LONG, value),
        "float" => (TV_FLOAT, value),
        // The runtime's Half payload is an f32; widen the LLVM f16 so the
        // first four payload bytes decode to the exact original value.
        "half" => {
            let f16 = value.into_float_value();
            let f32 = builder
                .build_float_ext(f16, context.f32_type(), "tv.half.ext")
                .map_err(|e| format!("build_float_ext half failed: {:?}", e))?;
            (TV_HALF, f32.into())
        }
        "double" => (TV_DOUBLE, value),
        // The runtime stores quads as f64 (Value::Quad(f64)), exactly like the
        // VM, and codegen lowers `quad` to f64 as well. Keep the narrowing
        // defensive in case an fp128 operand ever reaches this point.
        "quad" => {
            let f128 = value.into_float_value();
            let f64 = if f128.get_type() == context.f64_type() {
                f128
            } else {
                builder
                    .build_float_trunc(f128, context.f64_type(), "tv.quad.f64")
                    .map_err(|e| format!("build_float_trunc quad failed: {:?}", e))?
            };
            (TV_QUAD, f64.into())
        }
        "char" => (TV_CHAR, value),
        "string" => (TV_STRING, value),
        "array" | "ArrayList" | "HashMap" | "Variant" => {
            // A bare pointer here is an opaque handle to a container (e.g.
            // Json_parse's map cast to HashMap), not the inline {i64, ptr}
            // slot. Send it as a class-instance handle so the runtime can
            // look the real value up, and keep a null pointer as a null.
            if value.is_pointer_value() {
                let p = value.into_pointer_value();
                if p.is_null() {
                    (TV_NULL, context.i64_type().const_zero().into())
                } else {
                    let bits = opaque_payload_bits(context, builder, value, "tv.handle.bits")?;
                    (TV_CLASS_INSTANCE, bits)
                }
            } else {
                (TV_ARRAY, value)
            }
        }
        // Tuples cross the ABI as TV_TUPLE: a TitrateArray of boxed element
        // values. Storing the raw LLVM struct in the 16-byte payload truncated
        // (or overflowed) it and reads came back as the first field only.
        "tuple" => {
            let Type::Tuple(elems) = ty else {
                return Err("codegen: native bridge 'tuple' is not a Tuple type".to_string());
            };
            let BasicValueEnum::StructValue(sv) = value else {
                return Err(format!(
                    "codegen: native bridge cannot marshal tuple from LLVM value '{}'",
                    value.get_type().print_to_string()
                ));
            };
            let tv_ty = titrate_value_type(context);
            let count = elems.len().max(1) as u32;
            let elem_array_ty = tv_ty.array_type(count);
            let elems_alloca = entry_alloca(builder, elem_array_ty.into(), "tuple.elems")?;
            for (i, elem_ty) in elems.iter().enumerate() {
                let field = builder
                    .build_extract_value(sv, i as u32, "tuple.field")
                    .map_err(|e| format!("extract tuple field {} failed: {:?}", i, e))?;
                let elem_tv = marshal_to_titrate(context, builder, field, elem_ty, marker)?;
                let elem_ptr = unsafe {
                    builder.build_in_bounds_gep(
                        elem_array_ty,
                        elems_alloca,
                        &[
                            i32_ty.const_zero(),
                            i32_ty.const_int(i as u64, false),
                        ],
                        "tuple.elem",
                    )
                }
                .map_err(|e| format!("tuple element gep {} failed: {:?}", i, e))?;
                builder
                    .build_store(elem_ptr, elem_tv)
                    .map_err(|e| format!("store tuple element {} failed: {:?}", i, e))?;
            }
            let arr_ty = titrate_array_type(context);
            let arr = builder
                .build_insert_value(
                    arr_ty.const_zero(),
                    context.i64_type().const_int(elems.len() as u64, false),
                    0,
                    "tuple.len",
                )
                .map_err(|e| format!("tuple len insert failed: {:?}", e))?;
            let arr = builder
                .build_insert_value(arr, elems_alloca, 1, "tuple.data")
                .map_err(|e| format!("tuple data insert failed: {:?}", e))?;
            match arr {
                inkwell::values::AggregateValueEnum::StructValue(sv) => {
                    (TV_TUPLE, BasicValueEnum::StructValue(sv))
                }
                _ => return Err("expected struct value for tuple payload".to_string()),
            }
        }
        // Only the `null` literal infers to void; tag it NULL so string
        // conversion yields "null" like the VM instead of int 0.
        "void" => (TV_NULL, value),
        // JsonValue, user classes and runtime handles all carry a 64-bit
        // pointer/id in the payload. Class-instance ids that are absent from
        // the runtime registry are preserved verbatim by the C ABI, so raw
        // compiled object pointers survive the round trip.
        name if is_opaque_reference_type(name) => {
            let bits = opaque_payload_bits(context, builder, value, "tv.obj.bits")?;
            (TV_CLASS_INSTANCE, bits)
        }
        _ if value.is_pointer_value() => {
            let bits = opaque_payload_bits(context, builder, value, "tv.ptr.bits")?;
            (TV_CLASS_INSTANCE, bits)
        }
        _ => (TV_INT, value),
    };

    // `null` passed through a Variant/container slot lowers to `{ i64 0,
    // ptr null }`; an inferred scalar type would tag that as TV_LONG/TV_INT
    // and the runtime would read it as a real zero (e.g. a slice stop index
    // of 0 instead of "use the default"). Recognise the statically known
    // empty-and-null slot and carry it as TV_NULL instead.
    let is_null_ptr = if let BasicValueEnum::PointerValue(ptr) = value {
        builder
            .build_ptr_to_int(ptr, context.i64_type(), "tv.null.arg.bits")
            .ok()
            .and_then(|bits| bits.get_zero_extended_constant())
            .is_some_and(|bits| bits == 0)
    } else {
        false
    };
    let is_null_slot = if let BasicValueEnum::StructValue(sv) = value {
        if sv.get_type().count_fields() == 2 {
            let len = builder.build_extract_value(sv, 0, "tv.null.len").ok();
            let ptr = builder.build_extract_value(sv, 1, "tv.null.ptr").ok();
            if let (Some(BasicValueEnum::IntValue(len)), Some(BasicValueEnum::PointerValue(ptr))) =
                (len, ptr)
            {
                let len_zero = len
                    .get_zero_extended_constant()
                    .is_some_and(|bits| bits == 0);
                let ptr_zero = builder
                    .build_ptr_to_int(ptr, context.i64_type(), "tv.null.ptr.bits")
                    .ok()
                    .and_then(|bits| bits.get_zero_extended_constant())
                    .is_some_and(|bits| bits == 0);
                len_zero && ptr_zero
            } else {
                false
            }
        } else {
            false
        }
    } else {
        false
    };
    let (tag, stored_value) = if is_null_slot || is_null_ptr {
        (TV_NULL, context.i64_type().const_zero().into())
    } else {
        (tag, stored_value)
    };

    // A `Variant` slot is `{ i64, ptr }` with no runtime tag of its own. Recover
    // the two cases that are unambiguous from the words: an all-zero slot is
    // null, and a boxed number keeps the shared numeric marker in its second
    // word (the first word is the payload). Everything else stays TV_ARRAY,
    // which is how containers and strings already cross the bridge.
    let mut variant_tag: Option<inkwell::values::IntValue<'ctx>> = None;
    if type_name == "Variant" {
        if let BasicValueEnum::StructValue(sv) = value {
            if sv.get_type().count_fields() == 2 {
                let f0 = builder
                    .build_extract_value(sv, 0, "tv.variant.word0")
                    .map_err(|e| format!("extract Variant word0 failed: {:?}", e))?
                    .into_int_value();
                let f1 = builder
                    .build_extract_value(sv, 1, "tv.variant.word1")
                    .map_err(|e| format!("extract Variant word1 failed: {:?}", e))?
                    .into_pointer_value();
                let zero = builder
                    .build_int_compare(
                        inkwell::IntPredicate::EQ,
                        f0,
                        f0.get_type().const_zero(),
                        "tv.variant.zero",
                    )
                    .map_err(|e| format!("Variant word0 compare failed: {:?}", e))?;
                let null_ptr = builder
                    .build_is_null(f1, "tv.variant.nullptr")
                    .map_err(|e| format!("Variant null ptr check failed: {:?}", e))?;
                let is_null = builder
                    .build_and(zero, null_ptr, "tv.variant.isnull")
                    .map_err(|e| format!("Variant null and failed: {:?}", e))?;
                let non_null_tag = {
                    // `{ nonzero, null }` is a number whose marker was dropped
                    // by an erased generic (a real string/container always has
                    // a data pointer, and `{ 0, null }` is null above).
                    let int_without_marker = builder
                        .build_and(
                            builder
                                .build_not(zero, "tv.variant.nonzero")
                                .map_err(|e| format!("Variant nonzero failed: {:?}", e))?,
                            null_ptr,
                            "tv.variant.intnomarker",
                        )
                        .map_err(|e| format!("Variant int-without-marker failed: {:?}", e))?;
                    let mut is_int = int_without_marker;
                    if let Some(marker) = marker {
                        let is_marker = builder
                            .build_int_compare(
                                inkwell::IntPredicate::EQ,
                                f1,
                                marker,
                                "tv.variant.ismarker",
                            )
                            .map_err(|e| format!("Variant marker compare failed: {:?}", e))?;
                        is_int = builder
                            .build_or(is_int, is_marker, "tv.variant.isint")
                            .map_err(|e| format!("Variant is-int or failed: {:?}", e))?;
                    }
                    builder
                        .build_select(
                            is_int,
                            i32_ty.const_int(TV_INT as u64, false),
                            i32_ty.const_int(TV_ARRAY as u64, false),
                            "tv.variant.kind",
                        )
                        .map_err(|e| format!("Variant kind select failed: {:?}", e))?
                        .into_int_value()
                };
                variant_tag = Some(
                    builder
                        .build_select(
                            is_null,
                            i32_ty.const_int(TV_NULL as u64, false),
                            non_null_tag,
                            "tv.variant.tag",
                        )
                        .map_err(|e| format!("Variant tag select failed: {:?}", e))?
                        .into_int_value(),
                );
            }
        }
    }

    // A `long`/`u64` argument can arrive as a narrower LLVM integer when the
    // call site's static type is the generic parameter (e.g. `ArrayList.add`
    // erases `T` to `int`). Storing the i32 verbatim zero-fills the payload's
    // upper word, so a negative value reads back as a huge positive one. Widen
    // to the 64-bit payload slot with the extension the source type implies:
    // signed for `long`, unsigned for `u64`/`size`.
    let stored_value: BasicValueEnum<'ctx> = match (tag, stored_value) {
        (TV_LONG, BasicValueEnum::IntValue(iv)) if iv.get_type().get_bit_width() < 64 => {
            let i64_ty = context.i64_type();
            let widened = if type_name == "u64" || type_name == "size" {
                builder.build_int_z_extend(iv, i64_ty, "tv.long.zext")
            } else {
                builder.build_int_s_extend(iv, i64_ty, "tv.long.sext")
            }
            .map_err(|e| format!("extend '{}' to the long payload failed: {:?}", type_name, e))?;
            widened.into()
        }
        (_, v) => v,
    };

    let tag_val = match variant_tag {
        Some(tag) => tag,
        None => i32_ty.const_int(tag as u64, false),
    };
    let pad_val = i32_ty.const_int(0, false);

    // Build the payload by storing the value into a [16 x i8] alloca.
    let payload_alloca = entry_alloca(builder, payload_ty.into(), "tv.payload")?;

    // Zero the payload first so the load below never reads uninitialized
    // (poison) bytes. Reading poison makes LLVM's optimizer treat the
    // marshalled value as undefined; when the stored value carries a `range`
    // attribute from an inlined function, it mis-compiles the marshal (into
    // `store to poison`), corrupting the argument or crashing the binary.
    builder.build_store(payload_alloca, payload_ty.const_zero())
        .map_err(|e| format!("build_store payload zero failed: {:?}", e))?;

    // Bitcast the payload alloca to the value's type and store.
    let val_ptr = builder.build_bit_cast(payload_alloca, context.ptr_type(AddressSpace::default()), "tv.valptr")
        .map_err(|e| format!("build_bit_cast valptr failed: {:?}", e))?
        .into_pointer_value();
    builder.build_store(val_ptr, stored_value)
        .map_err(|e| format!("build_store payload failed: {:?}", e))?;

    // Load the payload bytes.
    let payload_val = builder.build_load(payload_ty, payload_alloca, "tv.payload.val")
        .map_err(|e| format!("build_load payload failed: {:?}", e))?;

    // Assemble the struct.
    let undef = tv_ty.const_zero();
    let result = builder.build_insert_value(undef, tag_val, 0, "tv.tag")
        .map_err(|e| format!("build_insert_value tag failed: {:?}", e))?;
    let result = builder.build_insert_value(result, pad_val, 1, "tv.pad")
        .map_err(|e| format!("build_insert_value pad failed: {:?}", e))?;
    let result = builder.build_insert_value(result, payload_val, 2, "tv.payload.final")
        .map_err(|e| format!("build_insert_value payload failed: {:?}", e))?;

    match result {
        inkwell::values::AggregateValueEnum::StructValue(sv) => Ok(sv),
        _ => Err("expected struct value from insert_value".to_string()),
    }
}

/// Unmarshal a `TitrateValue` struct back into an LLVM value of the expected type.
///
/// This reads the 16-byte payload and reinterprets it as the expected type
/// via type-punning through an alloca. Use
/// [`unmarshal_from_titrate_declared`] when the call site knows the declared
/// Titrate return type; the name-table-inferred `expected_ty` is only a last
/// resort and can misclassify generic or user-typed calls (e.g. an
/// `ArrayList.get` element declared as a class but listed as `string`).
pub fn unmarshal_from_titrate<'ctx>(
    context: &'ctx Context,
    builder: &Builder<'ctx>,
    tv: inkwell::values::StructValue<'ctx>,
    expected_ty: &Type,
) -> Result<BasicValueEnum<'ctx>, String> {
    unmarshal_from_titrate_declared(context, builder, tv, expected_ty, None)
}

/// Unmarshal with the call site's declared Titrate return type taking
/// precedence over the name-table-inferred type. `void`/`unknown` declarations
/// carry no usable shape and are ignored.
pub fn unmarshal_from_titrate_declared<'ctx>(
    context: &'ctx Context,
    builder: &Builder<'ctx>,
    tv: inkwell::values::StructValue<'ctx>,
    expected_ty: &Type,
    declared_ty: Option<&Type>,
) -> Result<BasicValueEnum<'ctx>, String> {
    let declared = declared_ty.filter(|t| {
        !matches!(t.name(), "void" | "unknown" | "")
    });
    let type_name = declared.unwrap_or(expected_ty).name();
    // Vast/Uvast arrive as handles whose value lives only in the runtime's
    // registry (not in the payload). Quads arrive as f64 and are widened below.
    if type_name == "vast" || type_name == "uvast" {
        return Err(format!(
            "codegen: native bridge cannot unmarshal '{}': the runtime returns a handle whose value is not present in the payload",
            type_name
        ));
    }

    let payload_ty = context.i8_type().array_type(16);

    // Tuples arrive as TV_TUPLE: a TitrateArray of boxed element values.
    // Rebuild the anonymous struct field by field so the caller sees its real
    // shape instead of the raw {i64, ptr} payload.
    let shape = declared.unwrap_or(expected_ty);
    if let Type::Tuple(elems) = shape {
        let struct_ty = llvm_types::llvm_type(context, shape)?.into_struct_type();
        let payload = builder.build_extract_value(tv, 2, "tuple.result.payload")
            .map_err(|e| format!("tuple result payload extract failed: {:?}", e))?;
        let payload_alloca = entry_alloca(builder, payload_ty.into(), "tuple.result.alloca")?;
        builder.build_store(payload_alloca, payload)
            .map_err(|e| format!("tuple result payload store failed: {:?}", e))?;
        let arr_ty = titrate_array_type(context);
        let arr_ptr = builder
            .build_bit_cast(
                payload_alloca,
                context.ptr_type(AddressSpace::default()),
                "tuple.result.arrptr",
            )
            .map_err(|e| format!("tuple result arrptr failed: {:?}", e))?
            .into_pointer_value();
        let arr = builder.build_load(arr_ty, arr_ptr, "tuple.result.arr")
            .map_err(|e| format!("tuple result arr load failed: {:?}", e))?
            .into_struct_value();
        let data = builder.build_extract_value(arr, 1, "tuple.result.data")
            .map_err(|e| format!("tuple result data extract failed: {:?}", e))?
            .into_pointer_value();
        let tv_ty = titrate_value_type(context);
        let mut result = struct_ty.const_zero();
        for (i, elem_ty) in elems.iter().enumerate() {
            let elem_ptr = unsafe {
                builder.build_gep(
                    tv_ty,
                    data,
                    &[context.i64_type().const_int(i as u64, false)],
                    "tuple.result.elem",
                )
            }
            .map_err(|e| format!("tuple result elem gep {} failed: {:?}", i, e))?;
            let elem_tv = builder.build_load(tv_ty, elem_ptr, "tuple.result.tv")
                .map_err(|e| format!("tuple result tv load {} failed: {:?}", i, e))?
                .into_struct_value();
            let elem_val =
                unmarshal_from_titrate_declared(context, builder, elem_tv, elem_ty, Some(elem_ty))?;
            let inserted = builder
                .build_insert_value(result, elem_val, i as u32, "tuple.result.field")
                .map_err(|e| format!("tuple result field insert {} failed: {:?}", i, e))?;
            result = match inserted {
                inkwell::values::AggregateValueEnum::StructValue(sv) => sv,
                _ => return Err("expected struct value from tuple field insert".to_string()),
            };
        }
        return Ok(result.into());
    }

    // Extract the payload from the TitrateValue struct (field 2 in {i32, i32, [16xi8]}).
    let payload = builder.build_extract_value(tv, 2, "tv.result.payload")
        .map_err(|e| format!("build_extract_value payload failed: {:?}", e))?;

    // Store the payload bytes into an alloca.
    let payload_alloca = entry_alloca(builder, payload_ty.into(), "tv.result.alloca")?;
    builder.build_store(payload_alloca, payload)
        .map_err(|e| format!("build_store result payload failed: {:?}", e))?;

    // Object pointers and runtime handles are carried as 64-bit bits. Reading
    // them as i32 truncates the address (the `{i64,ptr}` -> `{ptr,ptr}`
    // mismatch), so load i64 and reconstruct the pointer explicitly.
    let opaque = is_opaque_reference_type(type_name);

    // Determine the expected LLVM type and load from the alloca.
    let target_ty: BasicTypeEnum<'ctx> = match type_name {
        "bool" => context.bool_type().into(),
        "byte" => context.i8_type().into(),
        "short" => context.i16_type().into(),
        "int" | "u8" | "u16" | "u32" => context.i32_type().into(),
        "long" | "u64" | "size" | "JsonValue" => context.i64_type().into(),
        // Runtime halves are f32; load f32 then narrow to LLVM f16 below.
        "float" | "half" => context.f32_type().into(),
        "double" => context.f64_type().into(),
        // The runtime carries quads as f64; load that and widen below.
        "quad" => context.f64_type().into(),
        "char" => context.i32_type().into(),
        "string" => context.struct_type(
            &[context.i64_type().into(), context.ptr_type(AddressSpace::default()).into()],
            false,
        ).into(),
        "array" | "ArrayList" | "HashMap" | "Variant" => context.struct_type(
            &[context.i64_type().into(), context.ptr_type(AddressSpace::default()).into()],
            false,
        ).into(),
        "void" => {
            // Void return: return a dummy i32.
            return Ok(context.i32_type().const_int(0, false).into());
        }
        _ if opaque => context.i64_type().into(),
        _ => context.i32_type().into(),
    };

    let val_ptr = builder.build_bit_cast(
        payload_alloca,
        context.ptr_type(AddressSpace::default()),
        "tv.result.valptr",
    )
    .map_err(|e| format!("build_bit_cast result valptr failed: {:?}", e))?
    .into_pointer_value();

    let mut loaded = builder.build_load(target_ty, val_ptr, "tv.result.val")
        .map_err(|e| format!("build_load result val failed: {:?}", e))?;
    // A null result unmarshalled into an integer slot becomes the signed
    // minimum sentinel instead of 0, so `0 == null` stays false like the VM
    // (Int is never Null) while a genuine null still compares equal to null.
    if matches!(
        type_name,
        "int" | "u8" | "u16" | "u32" | "long" | "u64" | "size" | "byte" | "short"
    ) && loaded.is_int_value()
    {
        let iv = loaded.into_int_value();
        let width = iv.get_type().get_bit_width();
        if width > 1 {
            let tag = builder
                .build_extract_value(tv, 0, "tv.result.tag")
                .map_err(|e| format!("extract result tag failed: {:?}", e))?
                .into_int_value();
            let is_null = builder
                .build_int_compare(
                    inkwell::IntPredicate::EQ,
                    tag,
                    tag.get_type().const_int(TV_NULL as u64, false),
                    "tv.result.isnull",
                )
                .map_err(|e| format!("compare result tag failed: {:?}", e))?;
            let sentinel = iv.get_type().const_int(
                (i64::MIN >> (64 - width)) as u64,
                true,
            );
            loaded = builder
                .build_select(is_null, sentinel, iv, "tv.result.nullable")
                .map_err(|e| format!("select result null failed: {:?}", e))?;
        }
    }
    if type_name == "half" {
        let f32 = loaded.into_float_value();
        let f16 = builder
            .build_float_trunc(f32, context.f16_type(), "tv.result.half")
            .map_err(|e| format!("build_float_trunc half failed: {:?}", e))?;
        Ok(f16.into())
    } else if type_name == "quad" {
        // Quads are carried as f64 end to end (Value::Quad(f64)).
        Ok(loaded)
    } else if opaque && loaded.is_int_value() {
        let ptr = builder
            .build_int_to_ptr(
                loaded.into_int_value(),
                context.ptr_type(AddressSpace::default()),
                "tv.result.objptr",
            )
            .map_err(|e| format!("build_int_to_ptr result objptr failed: {:?}", e))?;
        Ok(ptr.into())
    } else {
        Ok(loaded)
    }
}

/// Authoritative return type for every explicitly named native. Each native
/// appears exactly once. Earlier revisions used overlapping `matches!` lists
/// where the first matching list won, so a name could be silently reclassified
/// by an edit to an unrelated list. Prefix rules below apply only to names that
/// are absent from this table.
const NAMED_NATIVE_RETURNS: &[(&str, &str)] = &[
    // graphics and audio primitives
    ("Graphics_windowCreate", "string"),
    ("Graphics_windowIsAvailable", "bool"),
    ("Graphics_inputPush", "void"),
    ("Graphics_inputPoll", "int"),
    ("Graphics_bufferCreate", "long"),
    ("Graphics_bufferDestroy", "bool"),
    ("Graphics_bufferSet", "bool"),
    ("Graphics_bufferGet", "long"),
    ("Graphics_bufferClear", "bool"),
    ("Graphics_bufferWidth", "long"),
    ("Graphics_bufferHeight", "int"),
    ("AudioDevice_isAvailable", "bool"),
    ("AudioDevice_status", "int"),
    ("AudioDevice_play", "string"),
    ("Synth_sine", "array"),
    ("Synth_square", "array"),
    ("Synth_saw", "array"),
    ("Synth_noise", "array"),
    ("Synth_mix", "array"),
    // stdin helpers used by io::readLine / io::readAll in native builds
    ("IO_readLine", "string"),
    ("IO_readAll", "string"),
    // void
    ("println", "void"),
    ("Sys_exit", "void"),
    ("Sys_sleep", "void"),
    ("Sys_setEnv", "void"),
    ("Thread_sleep", "void"),
    ("Thread_yield", "void"),
    ("Thread_detach", "void"),
    ("Mutex_lock", "void"),
    ("Mutex_unlock", "void"),
    ("RecursiveMutex_lock", "void"),
    ("RecursiveMutex_unlock", "void"),
    ("SharedMutex_sharedLock", "void"),
    ("SharedMutex_sharedUnlock", "void"),
    ("SharedMutex_uniqueLock", "void"),
    ("SharedMutex_uniqueUnlock", "void"),
    ("CondVar_notifyOne", "void"),
    ("CondVar_notifyAll", "void"),
    ("Semaphore_release", "void"),
    ("Semaphore_acquire", "void"),
    ("File_close", "void"),
    ("File_flush", "void"),
    ("File_write", "bool"),
    ("File_writeBytes", "void"),
    ("File_truncate", "void"),
    ("File_setModified", "void"),
    ("Socket_close", "void"),
    ("UdpSocket_close", "void"),
    ("Ssl_close", "void"),
    ("Sqlite_close", "void"),
    ("Mmap_close", "void"),
    ("Mmap_flush", "void"),
    ("ZipFile_close", "void"),
    ("ZipWriter_close", "void"),
    ("Hasher_reset", "void"),
    ("Hasher_close", "void"),
    ("Gc_collect", "void"),
    ("Random_seed", "long"),
    ("Os_chmod", "Result"),
    ("Os_makedirs", "Result"),
    ("Os_symlink", "Result"),
    ("Os_kill", "void"),
    ("Os_umask", "long"),
    ("Os_removedirs", "void"),
    ("Os_renames", "void"),
    ("Os_replace", "bool"),
    ("Os_link", "void"),
    ("Os_utime", "void"),
    ("Os_unsetenv", "void"),
    ("Signal_raise", "int"),
    ("File_delete", "bool"),
    ("File_rename", "bool"),
    ("Dir_remove", "bool"),
    ("Dir_removeTree", "bool"),
    ("Env_set", "void"),
    ("Os_setenv", "void"),
    ("Os_chdir", "void"),
    ("OnceFlag_callOnce", "void"),
    ("AtomicInt_set", "void"),
    ("AtomicBool_set", "void"),
    ("AtomicLong_set", "void"),
    ("AtomicRef_set", "void"),
    // long (includes the four math natives that return Value::Long)
    ("Math_absInt", "long"),
    ("Math_maxInt", "long"),
    ("Math_minInt", "long"),
    ("Math_round", "long"),
    ("Time_now", "long"),
    ("Time_millis", "long"),
    ("Time_monotonic", "long"),
    ("Time_perfCounter", "long"),
    ("Time_epochSeconds", "double"),
    ("Time_nanos", "long"),
    ("Time_sleep", "void"),
    ("Thread_getId", "long"),
    ("Thread_currentId", "long"),
    ("Process_id", "long"),
    ("Os_getpid", "long"),
    ("Os_getppid", "long"),
    ("Random_nextLong", "long"),
    ("File_size", "long"),
    ("File_tell", "long"),
    ("File_lastModified", "long"),
    ("Fs_size", "long"),
    ("Fs_totalSpace", "long"),
    ("Fs_freeSpace", "long"),
    ("Sqlite_lastInsertId", "long"),
    ("Sqlite_getInt", "long"),
    ("Sqlite_getDouble", "double"),
    ("Socket_getLocalPort", "long"),
    ("Socket_getRemotePort", "long"),
    ("UdpSocket_lastSenderPort", "long"),
    // double
    ("JsonValue_asNumber", "double"),
    ("Double_parseDouble", "double"),
    ("Double_parse", "double"),
    // The native returns Value::Long (a frexp-style exponent), not a double:
    // reading the payload as f64 turned 3 into ~1.5e-323.
    ("Math_getExponent", "long"),
    // JsonValue handle
    ("Json_parse", "JsonValue"),
    // string
    ("toString", "string"),
    ("String_trim", "string"),
    ("String_trimStart", "string"),
    ("String_trimEnd", "string"),
    ("String_toUpperCase", "string"),
    ("String_toLowerCase", "string"),
    ("String_replace", "string"),
    ("String_fromCharCode", "string"),
    ("String_charAt", "string"),
    ("String_substring", "string"),
    ("String_padLeft", "string"),
    ("String_padRight", "string"),
    ("String_join", "string"),
    ("Path_join", "string"),
    ("Path_basename", "string"),
    ("Path_dirname", "string"),
    ("Path_extension", "string"),
    ("Json_stringify", "string"),
    ("Os_name", "string"),
    ("Os_arch", "string"),
    ("Os_family", "string"),
    ("Os_userName", "string"),
    ("Os_hostName", "string"),
    ("Os_release", "string"),
    ("Os_version", "string"),
    ("Os_strerror", "string"),
    ("Os_uname", "string"),
    ("Titrate_version", "string"),
    ("Hash_md5", "string"),
    ("Hash_sha1", "string"),
    ("Hash_sha256", "string"),
    ("Hash_sha384", "string"),
    ("Hash_sha512", "string"),
    ("Hash_sha224", "string"),
    ("Hash_sha3_256", "string"),
    ("Hash_sha3_384", "string"),
    ("Hash_sha3_512", "string"),
    ("Hash_sha3_224", "string"),
    ("Hash_blake2b", "string"),
    ("Hash_blake2s", "string"),
    ("Hash_shake128", "string"),
    ("Hash_shake256", "string"),
    ("Hasher_hexDigest", "string"),
    ("Hash_crc32", "string"),
    ("Base64_encode", "string"),
    ("Base64_decode", "string"),
    ("Hex_encode", "string"),
    ("Hex_decode", "string"),
    ("Url_encode", "string"),
    ("Url_decode", "string"),
    ("TypeName_of", "string"),
    ("Regex_replace", "string"),
    ("Regex_subN", "string"),
    // Regex finders return the "start,end,text" wire format as a string;
    // reading that payload as an int yields garbage and can loop forever.
    ("Regex_find", "string"),
    ("Regex_findGroups", "string"),
    ("Regex_findWithFlags", "string"),
    ("Regex_findNamedCapture", "string"),
    ("Regex_findAllNamedCaptures", "string"),
    ("Time_format", "string"),
    ("Sqlite_columnName", "string"),
    ("Sqlite_getString", "string"),
    ("Socket_getLocalAddress", "string"),
    ("Socket_getRemoteAddress", "string"),
    ("Socket_inetNtop", "string"),
    ("Socket_getAddrInfo", "string"),
    ("UdpSocket_lastSenderHost", "string"),
    ("ArrayList_get", "string"),
    ("ArrayList_first", "string"),
    ("ArrayList_last", "string"),
    ("ArrayList_toString", "string"),
    ("HashMap_get", "string"),
    ("HashMap_toString", "string"),
    ("File_readFile", "string"),
    ("File_readLine", "string"),
    ("File_readChunk", "string"),
    ("File_readBytes", "string"),
    ("File_readLines", "array"),
    ("Boolean_toString", "string"),
    ("Integer_toString", "string"),
    ("Long_toString", "string"),
    ("Double_toString", "string"),
    ("Float_toString", "string"),
    ("Sys_workingDir", "string"),
    ("Sys_env", "string"),
    ("Os_getcwd", "string"),
    ("Os_getenv", "string"),
    ("Os_environ", "string"),
    // CSPRNG wrapper returns a hex string; without this entry the fallback
    // `int` shape reaches `Hex.decodeToBytes(string)` as an i32 and aborts LLVM.
    ("Os_urandom", "string"),
    ("JsonValue_asString", "string"),
    // bool (one-byte payload; reading it as i32 picks up garbage)
    ("Regex_match", "bool"),
    ("Regex_fullMatch", "bool"),
    ("Regex_matchWithFlags", "bool"),
    ("Path_exists", "bool"),
    ("Path_isFile", "bool"),
    ("Path_isDir", "bool"),
    ("Path_isSymlink", "bool"),
    ("Fs_exists", "bool"),
    ("Fs_isFile", "bool"),
    ("Fs_isDir", "bool"),
    ("Mutex_tryLock", "bool"),
    ("RecursiveMutex_tryLock", "bool"),
    ("SharedMutex_trySharedLock", "bool"),
    ("SharedMutex_tryUniqueLock", "bool"),
    ("Semaphore_tryAcquire", "bool"),
    ("AtomicBool_get", "bool"),
    ("AtomicInt_compareAndSwap", "bool"),
    ("AtomicBool_compareAndSwap", "bool"),
    ("AtomicLong_compareAndSwap", "bool"),
    ("AtomicRef_compareAndSwap", "bool"),
    ("Hmac_compareDigest", "bool"),
    ("Os_access", "bool"),
    ("String_startsWith", "bool"),
    ("String_endsWith", "bool"),
    ("String_contains", "bool"),
    ("JsonValue_isNull", "bool"),
    ("JsonValue_isBool", "bool"),
    ("JsonValue_isNumber", "bool"),
    ("JsonValue_isString", "bool"),
    ("JsonValue_isArray", "bool"),
    ("JsonValue_isObject", "bool"),
    ("JsonValue_hasKey", "bool"),
    ("ArrayList_contains", "bool"),
    ("ArrayList_isEmpty", "bool"),
    ("HashMap_containsKey", "bool"),
    ("HashMap_hasKey", "bool"),
    ("HashMap_containsValue", "bool"),
    ("HashMap_isEmpty", "bool"),
    // int
    ("parseInt", "int"),
    ("Integer_parseOr", "int"),
    ("String_length", "int"),
    ("String_indexOf", "int"),
    ("Regex_groupCount", "int"),
    ("Time_getYear", "int"),
    ("Time_getMonth", "int"),
    ("Time_getDay", "int"),
    ("Time_getHour", "int"),
    ("Time_getMinute", "int"),
    ("Time_getSecond", "int"),
    ("Time_dayOfWeek", "int"),
    ("Time_dayOfYear", "int"),
    ("Os_cpuCount", "int"),
    ("ZipFile_entryCount", "int"),
    ("Sqlite_columnCount", "int"),
    ("Sqlite_nextRow", "int"),
    ("Socket_createConnection", "int"),
    ("Socket_createServer", "int"),
    ("Semaphore_availablePermits", "int"),
    ("AtomicInt_get", "int"),
    ("AtomicInt_fetchAdd", "int"),
    ("AtomicInt_fetchSub", "int"),
    ("AtomicInt_fetchOr", "int"),
    ("AtomicInt_fetchAnd", "int"),
    ("AtomicInt_fetchXor", "int"),
    ("AtomicInt_exchange", "int"),
    ("AtomicLong_get", "long"),
    ("AtomicLong_fetchAdd", "long"),
    ("AtomicLong_fetchSub", "long"),
    // AtomicRef is generic: the runtime returns whatever T was stored, so
    // decode it as a Variant slot ({i64, ptr}) instead of an i32 that keeps
    // only the low half of a string length or pointer.
    ("AtomicRef_get", "Variant"),
    ("Long_parseLong", "long"),
    ("Socket_inetPton", "string"),
    ("Subprocess_popenWrite", "string"),
    ("ArrayList_size", "int"),
    ("HashMap_size", "int"),
    ("JsonValue_size", "int"),
    // array
    ("Sys_args", "array"),
    // Slice returns a string for string inputs and an ArrayList for container
    // inputs; both arrive as a tagged two-word slot. The old "int" fallback
    // kept only the low word (the array length) and codegen rebuilt the slot
    // with a null data pointer, so indexing the result faulted.
    ("Slice_slice", "array"),
    ("String_split", "array"),
    ("Dir_list", "array"),
    ("HashMap_keys", "array"),
    ("JsonValue_keys", "array"),
    ("ZipFile_entries", "array"),
    ("Regex_split", "array"),
    ("ArrayList_new", "array"),
    ("HashMap_new", "array"),
    ("ArrayList_keys", "array"),
    ("ArrayList_values", "array"),
    ("ArrayList_entries", "array"),
    ("HashMap_entries", "array"),
    ("HashMap_iterator", "array"),
    ("ArrayList_add", "array"),
    ("ArrayList_set", "array"),
    ("ArrayList_remove", "array"),
    ("ArrayList_removeAt", "array"),
    ("ArrayList_clear", "array"),
    ("ArrayList_pop", "array"),
    ("ArrayList_addAll", "array"),
    ("ArrayList_removeAll", "array"),
    ("ArrayList_retainAll", "array"),
    ("HashMap_put", "array"),
    ("HashMap_remove", "array"),
    ("HashMap_clear", "array"),
    ("HashMap_putIfAbsent", "array"),
    ("HashMap_replace", "array"),
    ("HashMap_merge", "array"),
    // Compression payloads are Latin-1 strings of arbitrary bytes. Without
    // these entries the fallback `int` shape keeps only the low payload word
    // and the compressed data is truncated to a bogus short string.
    ("Zlib_compress", "string"),
    ("Zlib_decompress", "string"),
    ("Gzip_compress", "string"),
    ("Gzip_decompress", "string"),
    ("Zstd_compress", "string"),
    ("Zstd_decompress", "string"),
    ("Zstd_compressWithDict", "string"),
    ("Zstd_decompressWithDict", "string"),
    ("Zstd_compressWithParams", "string"),
    ("Zstd_decompressFrame", "string"),
    ("Zstd_trainDictionary", "string"),
    // int_or_long: the Int case is sign-extended in the payload, so a 64-bit
    // read is correct for both and never truncates a large value.
    ("Zstd_compressBound", "long"),
    ("Zstd_getFrameContentSize", "long"),
    ("Zstd_frameBlockSizeMax", "long"),
    ("Zstd_frameWindowSize", "long"),
    ("Zstd_isFrame", "bool"),
    ("Lz4_compress", "string"),
    ("Lz4_decompress", "string"),
    ("Lz4_frameCompress", "string"),
    ("Lz4_frameDecompress", "string"),
    ("Lz4_highSpeedCompress", "string"),
    ("Lz4_highCompressionCompress", "string"),
    ("Lz4_compressWithAcceleration", "string"),
    ("Lz4_decompressSafe", "string"),
    ("Lz4_xxhash64", "long"),
    ("Lz4_frameContentSize", "long"),
    ("Lzma_compress", "string"),
    ("Lzma_decompress", "string"),
    // StructExt pack/unpack (tt::binary::StructExt)
    ("StructExt_pack", "string"),
    ("StructExt_unpack", "array"),
    ("StructExt_packInto", "void"),
    ("StructExt_unpackFrom", "array"),
    // AES-GCM and IMAP natives (crypto/net stdlib)
    ("AES_encrypt", "array"),
    ("AES_decrypt", "array"),
    ("AES_gcm_encrypt", "array"),
    ("AES_gcm_decrypt", "array"),
    ("Imap_connect", "long"),
    ("Imap_readLine", "string"),
    ("Imap_write", "void"),
    ("Imap_close", "void"),
    // Crypt(3) hashes are Latin-1 strings; without this they decode as an int.
    ("CryptoExt_desCrypt", "string"),
    ("CryptoExt_bcryptCrypt", "string"),
    // Hmac_compute returns ArrayList<int>; the int fallback kept only the length.
    ("Hmac_compute", "array"),

    // ---- parity audit: natives whose payload the `int` fallback truncates ----
    // Strings: {len, ptr} read as i32 keeps a bogus length / drops the pointer.
    ("Net_receive", "string"),
    ("Net_recv", "string"),
    ("Net_getLocalAddress", "string"),
    ("Net_getRemoteAddress", "string"),
    ("Http_get", "string"),
    ("Http_post", "string"),
    ("Http_put", "string"),
    ("Http_delete", "string"),
    ("Http_patch", "string"),
    ("Http_head", "string"),
    ("Dns_reverseLookup", "string"),
    ("Env_get", "string"),
    ("Hasher_digest", "string"),
    ("Subprocess_exec", "string"),
    ("Tempfile_create", "string"),
    ("Socket_recv", "string"),
    ("UdpSocket_recvFrom", "string"),
    ("Ftp_readLine", "string"),
    ("Ftp_readData", "string"),
    ("Ftp_getLocalAddress", "string"),
    ("Ssl_recv", "string"),
    ("Ssl_peerCertificate", "string"),
    ("Ssl_getPeerCertHash", "string"),
    ("CryptoExt_ed25519Sign", "string"),
    ("CryptoExt_curve25519KeyExchange", "string"),
    ("CryptoExt_chacha20Poly1305Encrypt", "string"),
    ("CryptoExt_chacha20Poly1305Decrypt", "string"),
    ("CryptoExt_hkdfExtract", "string"),
    ("CryptoExt_hkdfExpand", "string"),
    ("ZipFile_entryName", "string"),
    ("ZipFile_readEntry", "string"),
    ("Tar_parse", "string"),
    ("Tar_build", "string"),
    // Bools: the payload is one meaningful byte.
    ("File_writeFile", "bool"),
    ("File_writeText", "bool"),
    ("File_append", "bool"),
    ("File_tryLock", "bool"),
    ("File_unlock", "bool"),
    ("File_exists", "bool"),
    ("Dir_create", "bool"),
    ("Dir_mkdir", "bool"),
    ("Fs_deleteFile", "bool"),
    ("Ws_connect", "bool"),
    ("Ws_sendFrame", "bool"),
    ("Ftp_close", "bool"),
    ("CondVar_waitFor", "bool"),
    ("Subprocess_popenRunning", "bool"),
    ("CryptoExt_ed25519Verify", "bool"),
    ("WinSound_Beep", "bool"),
    ("WinSound_PlaySound", "bool"),
    ("WinSound_MessageBeep", "bool"),
    // Longs: 64-bit handle ids and timestamps, truncated by an i32 read.
    ("System_currentTimeMillis", "long"),
    // Socket/Listener handles carry namespaced ids (>= 2^62); an i32 unmarshal
    // truncates them, so TcpServer's long field loses the Listener.
    ("Net_bind", "long"),
    ("Net_accept", "long"),
    ("Net_connect", "long"),
    ("Hasher_new", "long"),
    ("Thread_spawn", "long"),
    ("Thread_spawnRunnable", "long"),
    ("Mutex_new", "long"),
    ("RecursiveMutex_new", "long"),
    ("SharedMutex_new", "long"),
    ("OnceFlag_new", "long"),
    ("CondVar_new", "long"),
    ("Semaphore_new", "long"),
    ("AtomicInt_new", "long"),
    ("AtomicBool_new", "long"),
    ("AtomicLong_new", "long"),
    ("AtomicRef_new", "long"),
    ("Socket_new", "long"),
    ("Socket_accept", "long"),
    ("UdpSocket_new", "long"),
    ("Ftp_connect", "long"),
    ("Ftp_listen", "long"),
    ("Ftp_accept", "long"),
    ("Ssl_contextNew", "long"),
    ("Ssl_connect", "long"),
    ("Sqlite_open", "long"),
    ("Sqlite_query", "long"),
    ("Mmap_open", "long"),
    ("ZipFile_open", "long"),
    ("ZipWriter_open", "long"),
    ("Process_spawn", "long"),
    ("Queue_new", "long"),
    ("Ctypes_dlopen", "long"),
    ("Ctypes_dlsym", "long"),
    // Doubles: the f64 bits are split by an i32 read.
    ("Random_nextDouble", "double"),
    ("Float_fromF32Bits", "double"),
    // Arrays/tuples: {len, data} read as a scalar loses the data pointer.
    ("Dns_lookup", "array"),
    ("Env_vars", "array"),
    ("Fs_pollWatchEvents", "array"),
    ("Process_args", "array"),
    ("Dir_walk", "array"),
    ("Sqlite_queryPrepared", "array"),
    ("Os_scandir", "array"),
    ("Os_environMap", "array"),
    ("Os_lstat", "array"),
    ("HashMap_values", "array"),
    ("Resource_getrusage", "array"),
    ("Pty_openpty", "array"),
    ("Resource_getrlimit", "array"),
];

/// Infer the return type of a native function based on its name.
///
/// Named natives are looked up in the single authoritative table above;
/// prefix rules cover the open-ended math and JsonValue-constructor families.
pub fn infer_native_return_type(native_name: &str) -> Type {
    if let Some((_, ty)) = NAMED_NATIVE_RETURNS
        .iter()
        .find(|(name, _)| *name == native_name)
    {
        return Type::simple(ty);
    }
    if let Some((_, ty)) = STDLIB_BRIDGE_NATIVE_RETURNS
        .iter()
        .find(|(name, _)| *name == native_name)
    {
        return Type::simple(ty);
    }
    // JsonValue constructors return runtime handles; their Titrate wrappers
    // (JsonValue.ofStr etc.) build real class instances.
    if native_name.starts_with("JsonValue_of") {
        return Type::simple("JsonValue");
    }
    // Unlisted math-family natives return double. The handful of exceptions
    // (Math_absInt and friends) are pinned to long in the table.
    if native_name.starts_with("Math_")
        || native_name.starts_with("MathAdvanced_")
        || native_name.starts_with("MathTrig_")
    {
        return Type::simple("double");
    }
    Type::simple("int")
}

/// Arity-aware native return type. A few natives change their result shape by
/// argument count: `Random_nextLong()` returns a plain long, while
/// `Random_nextLong(s0, s1)` returns `[new_s0, new_s1, result]`. Using the
/// name-only table for the 2-argument form decodes an array payload as an i64
/// handle with a null data pointer, and indexing it faults.
pub fn infer_native_return_type_for_args(native_name: &str, argc: usize) -> Type {
    match (native_name, argc) {
        ("Random_nextLong", 2) => Type::generic("array", vec![Type::simple("long")]),
        ("Random_nextDouble", _) => Type::simple("double"),
        ("Random_nextInt", _) => Type::simple("int"),
        _ => infer_native_return_type(native_name),
    }
}

/// Emit a call to a native function using the out-pointer pattern.
///
/// This function:
/// 1. Marshals each argument to a TitrateValue
/// 2. Allocates a stack TitrateValue for the return value
/// 3. Calls titrate_native_call_out(name, name_len, args, arg_count, out)
/// 4. Unmarshals the result from the out pointer
pub fn emit_native_call<'ctx>(
    context: &'ctx Context,
    builder: &Builder<'ctx>,
    module: &Module<'ctx>,
    native_name: &str,
    arg_values: &[BasicValueEnum<'ctx>],
    arg_types: &[Type],
    declared_return: Option<&Type>,
) -> Result<BasicValueEnum<'ctx>, String> {
    let tv_ty = titrate_value_type(context);
    let usize_type = if cfg!(target_pointer_width = "64") {
        context.i64_type()
    } else {
        context.i32_type()
    };

    // Declare titrate_native_call_out if not already declared.
    let out_fn_name = "titrate_native_call_out";
    if module.get_function(out_fn_name).is_none() {
        let i8_ptr = context.ptr_type(AddressSpace::default());
        let void_type = context.void_type();
        let fn_type = void_type.fn_type(&[
            i8_ptr.into(),       // name_ptr
            usize_type.into(),   // name_len
            i8_ptr.into(),       // args
            usize_type.into(),   // arg_count
            i8_ptr.into(),       // out
        ], false);
        module.add_function(out_fn_name, fn_type, Some(Linkage::External));
    }
    let out_fn = module.get_function(out_fn_name)
        .ok_or_else(|| format!("failed to declare '{}'", out_fn_name))?;

    // Marshal each argument to a TitrateValue and store into an array.
    let arg_count = arg_values.len();
    let array_ty = tv_ty.array_type(arg_count.max(1) as u32);
    let array_alloca = entry_alloca(builder, array_ty.into(), "native.args")?;

    for (i, (val, ty)) in arg_values.iter().zip(arg_types.iter()).enumerate() {
        let tv = marshal_to_titrate(
            context,
            builder,
            *val,
            ty,
            module
                .get_global(".titrate.numeric.box")
                .map(|g| g.as_pointer_value()),
        )?;
        // Index with [0, i]: a single index on an array type would stride by
        // the whole array size (e.g. i=1 -> offset 48 for a 24-byte element),
        // corrupting every arg beyond the first. Two indices select element i.
        let elem_ptr = unsafe {
            builder.build_in_bounds_gep(
                array_ty,
                array_alloca,
                &[
                    context.i32_type().const_int(0, false),
                    context.i32_type().const_int(i as u64, false),
                ],
                &format!("native.arg.{}", i),
            )
        }
        .map_err(|e| format!("build_in_bounds_gep native arg {} failed: {:?}", i, e))?;
        builder.build_store(elem_ptr, tv)
            .map_err(|e| format!("build_store native arg {} failed: {:?}", i, e))?;
    }

    // Allocate a TitrateValue on the stack for the return value.
    let out_alloca = entry_alloca(builder, tv_ty.into(), "native.out")?;

    // Create the native name string as a global constant.
    let name_global = builder.build_global_string_ptr(native_name, "native.name")
        .map_err(|e| format!("build_global_string_ptr failed: {:?}", e))?;
    let name_ptr = name_global.as_pointer_value();
    let name_len_val = usize_type.const_int(native_name.len() as u64, false);

    // Call titrate_native_call_out(name_ptr, name_len, args, arg_count, out).
    let count_val = usize_type.const_int(arg_count as u64, false);
    builder.build_call(
        out_fn,
        &[
            name_ptr.into(),
            name_len_val.into(),
            array_alloca.into(),
            count_val.into(),
            out_alloca.into(),
        ],
        "native.call",
    )
    .map_err(|e| format!("build_call titrate_native_call_out failed: {:?}", e))?;

    // Unmarshal the result from the out pointer. The name table is only a
    // fallback: the call site's declared return type wins because the table
    // cannot know a generic element's concrete type.
    let name_ty = infer_native_return_type(native_name);
    let effective_void = match declared_return {
        Some(t) if !matches!(t.name(), "unknown" | "") => t.name() == "void",
        _ => name_ty.name() == "void",
    };
    if effective_void {
        return Ok(context.i32_type().const_int(0, false).into());
    }

    // Load the TitrateValue from the out alloca.
    let tv_result = builder.build_load(tv_ty, out_alloca, "native.result")
        .map_err(|e| format!("build_load native result failed: {:?}", e))?
        .into_struct_value();

    unmarshal_from_titrate_declared(context, builder, tv_result, &name_ty, declared_return)
}

/// Call a native wrapper with already-built `TitrateValue` arguments.
///
/// Codegen occasionally knows the exact C-ABI shape of an argument (e.g. a
/// `TV_CLASS_INSTANCE` handle recovered from a Variant slot) and must not run
/// it through [`marshal_to_titrate`] again. Returns the raw result value.
pub fn emit_native_call_tv<'ctx>(
    context: &'ctx Context,
    builder: &Builder<'ctx>,
    module: &Module<'ctx>,
    native_name: &str,
    tv_args: &[StructValue<'ctx>],
) -> Result<StructValue<'ctx>, String> {
    let tv_ty = titrate_value_type(context);
    let usize_type = if cfg!(target_pointer_width = "64") {
        context.i64_type()
    } else {
        context.i32_type()
    };
    let out_fn_name = "titrate_native_call_out";
    if module.get_function(out_fn_name).is_none() {
        let i8_ptr = context.ptr_type(AddressSpace::default());
        let fn_type = context.void_type().fn_type(
            &[
                i8_ptr.into(),
                usize_type.into(),
                i8_ptr.into(),
                usize_type.into(),
                i8_ptr.into(),
            ],
            false,
        );
        module.add_function(out_fn_name, fn_type, Some(Linkage::External));
    }
    let out_fn = module
        .get_function(out_fn_name)
        .ok_or_else(|| format!("failed to declare '{}'", out_fn_name))?;

    let arg_count = tv_args.len();
    let array_ty = tv_ty.array_type(arg_count.max(1) as u32);
    let array_alloca = entry_alloca(builder, array_ty.into(), "native.args")?;
    for (i, tv) in tv_args.iter().enumerate() {
        let elem_ptr = unsafe {
            builder.build_in_bounds_gep(
                array_ty,
                array_alloca,
                &[
                    context.i32_type().const_int(0, false),
                    context.i32_type().const_int(i as u64, false),
                ],
                &format!("native.arg.{}", i),
            )
        }
        .map_err(|e| format!("build_in_bounds_gep native arg {} failed: {:?}", i, e))?;
        builder
            .build_store(elem_ptr, *tv)
            .map_err(|e| format!("build_store native arg {} failed: {:?}", i, e))?;
    }

    let out_alloca = entry_alloca(builder, tv_ty.into(), "native.out")?;
    let name_global = builder
        .build_global_string_ptr(native_name, "native.name")
        .map_err(|e| format!("build_global_string_ptr failed: {:?}", e))?;
    builder
        .build_call(
            out_fn,
            &[
                name_global.as_pointer_value().into(),
                usize_type.const_int(native_name.len() as u64, false).into(),
                array_alloca.into(),
                usize_type.const_int(arg_count as u64, false).into(),
                out_alloca.into(),
            ],
            "native.call",
        )
        .map_err(|e| format!("build_call titrate_native_call_out failed: {:?}", e))?;
    let result = builder
        .build_load(tv_ty, out_alloca, "native.result")
        .map_err(|e| format!("build_load native result failed: {:?}", e))?
        .into_struct_value();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use inkwell::values::AnyValue;
    use std::collections::HashSet;
    #[test]
    fn native_return_type_table_has_no_duplicate_names() {
        let mut seen = HashSet::new();
        for (name, _) in NAMED_NATIVE_RETURNS {
            assert!(
                seen.insert(*name),
                "duplicate native name in return-type table: {}",
                name
            );
        }
    }

    #[test]
    fn tuple_round_trips_through_titrate_value() {
        let context = Context::create();
        let module = context.create_module("tuple_roundtrip");
        let builder = context.create_builder();
        let fn_ty = context.void_type().fn_type(&[], false);
        let f = module.add_function("harness", fn_ty, None);
        let entry = context.append_basic_block(f, "entry");
        builder.position_at_end(entry);

        let tuple_ty = Type::Tuple(vec![Type::simple("string"), Type::simple("string")]);
        let llvm_tuple = llvm_types::llvm_type(&context, &tuple_ty).expect("tuple type");
        let tuple_struct = llvm_tuple.into_struct_type();
        let i64_ty = context.i64_type();
        let ptr_ty = context.ptr_type(AddressSpace::default());
        let string_ty = context.struct_type(&[i64_ty.into(), ptr_ty.into()], false);
        let mk_string = |len: u64| {
            string_ty.const_named_struct(&[
                i64_ty.const_int(len, false).into(),
                ptr_ty.const_null().into(),
            ])
        };
        let tup = tuple_struct.const_named_struct(&[mk_string(1).into(), mk_string(2).into()]);

        let tv = marshal_to_titrate(&context, &builder, tup.into(), &tuple_ty, None).expect("marshal");
        let ir = module.print_to_string().to_string();
        assert!(
            ir.contains(&format!("i32 {}", TV_TUPLE)),
            "tuple must marshal with the TV_TUPLE tag: {}",
            ir
        );

        let back = unmarshal_from_titrate_declared(
            &context,
            &builder,
            tv,
            &tuple_ty,
            Some(&tuple_ty),
        )
        .expect("unmarshal");
        assert_eq!(back.get_type(), llvm_tuple);
    }

    #[test]
    fn math_get_exponent_unmarshals_as_long() {
        // The native returns Value::Long; reading the payload as f64 turned 3
        // into ~1.5e-323.
        assert_eq!(infer_native_return_type("Math_getExponent").name(), "long");
    }

    #[test]
    fn sys_env_unmarshals_as_string() {
        // A missing table entry decoded the {len, ptr} string as a scalar.
        assert_eq!(infer_native_return_type("Sys_env").name(), "string");
    }

    #[test]
    fn net_handle_natives_unmarshal_as_long() {
        // The handles are namespaced ids (>= 2^62); an i32 read truncates them
        // and TcpServer's long field loses the Listener.
        for name in &["Net_bind", "Net_accept", "Net_connect"] {
            assert_eq!(infer_native_return_type(name).name(), "long", "{}", name);
        }
    }

    #[test]
    fn quad_round_trips_as_f64_through_titrate_value() {
        let context = Context::create();
        let module = context.create_module("quad_roundtrip");
        let builder = context.create_builder();
        let f = module.add_function("harness", context.void_type().fn_type(&[], false), None);
        builder.position_at_end(context.append_basic_block(f, "entry"));

        let quad_ty = Type::simple("quad");
        let f64_ty = context.f64_type();
        let value = f64_ty.const_float(2.5);

        let tv = marshal_to_titrate(&context, &builder, value.into(), &quad_ty, None).expect("marshal");
        let ir = module.print_to_string().to_string();
        assert!(
            ir.contains(&format!("i32 {}", TV_QUAD)),
            "quad must marshal with the TV_QUAD tag: {}",
            ir
        );
        assert!(
            !ir.contains("fp128"),
            "quad must not materialize an fp128 value: {}",
            ir
        );

        let back = unmarshal_from_titrate_declared(
            &context,
            &builder,
            tv,
            &quad_ty,
            Some(&quad_ty),
        )
        .expect("unmarshal");
        assert_eq!(back.get_type(), f64_ty.into());
    }

    #[test]
    fn formerly_ambiguous_natives_resolve_to_their_first_list_type() {
        // These names used to appear in both the bool and int lists; first
        // match won. The authoritative table must preserve that outcome.
        for name in &[
            "Regex_fullMatch",
            "Path_exists",
            "Path_isFile",
            "Path_isDir",
            "Path_isSymlink",
            "AtomicBool_get",
            "String_startsWith",
            "String_endsWith",
            "Hmac_compareDigest",
            "Os_access",
        ] {
            assert_eq!(
                infer_native_return_type(name).name(),
                "bool",
                "{} must remain bool",
                name
            );
        }
        // Double-returning parses also appeared in the int list.
        for name in &["Double_parseDouble", "Double_parse"] {
            assert_eq!(
                infer_native_return_type(name).name(),
                "double",
                "{} must remain double",
                name
            );
        }
        // Process id appeared in both long and int lists.
        assert_eq!(infer_native_return_type("Process_id").name(), "long");
        assert_eq!(infer_native_return_type("Hash_crc32").name(), "string");
    }

    #[test]
    fn audited_native_return_shapes_match_their_runtime_values() {
        // Shapes cross-checked against the native implementations: an i32
        // fallback would truncate or relabel each of these payloads.
        for (name, ty) in [
            ("File_write", "bool"),
            ("Random_seed", "long"),
            ("Os_chmod", "Result"),
            ("Os_makedirs", "Result"),
            ("Os_symlink", "Result"),
            ("Os_umask", "long"),
            ("Signal_raise", "int"),
            ("Time_epochSeconds", "double"),
            ("Time_sleep", "void"),
            ("File_readLines", "array"),
            ("Socket_inetPton", "string"),
            ("Subprocess_popenWrite", "string"),
            ("AtomicLong_get", "long"),
            ("AtomicLong_fetchAdd", "long"),
            ("AtomicLong_fetchSub", "long"),
            ("Long_parseLong", "long"),
        ] {
            assert_eq!(
                infer_native_return_type(name).name(),
                ty,
                "{} must unmarshal as {}",
                name,
                ty
            );
        }
    }

    #[test]
    fn os_urandom_return_type_is_string_not_int() {
        // Secrets.tr passes Os_urandom(n) directly into Hex.decodeToBytes(string).
        // The fallback `int` shape emitted an i32 there, so LLVM aborted the
        // compiler with "Calling a function with a bad signature!".
        assert_eq!(infer_native_return_type("Os_urandom").name(), "string");
        assert_eq!(
            infer_native_return_type_for_args("Os_urandom", 1).name(),
            "string"
        );
    }

    /// The stdlib `.tr` modules call these names directly as bare identifiers.
    /// They have no bytecode-VM registration, so without the bridge table
    /// codegen aborts with "codegen: unknown function" before any code runs.
    #[test]
    fn module_wrapper_resolves_to_native_symbol() {
        use crate::ast::Span;
        for (name, ty) in STDLIB_BRIDGE_NATIVE_RETURNS {
            assert!(
                is_native_function(name),
                "{} must be recognized as a native call",
                name
            );
            assert_eq!(
                infer_native_return_type(name).name(),
                *ty,
                "{} must unmarshal with its declared Titrate type",
                name
            );
            // A bare call (`Nntp_connect(host, port, tls)`) is how the modules
            // actually reach the native; keep that path resolvable too.
            let callee = Expr::Identifier((*name).to_string(), Span::unknown());
            assert_eq!(
                try_native_call_name(&callee).as_deref(),
                Some(*name),
                "{} must resolve through the bare-identifier call path",
                name
            );
        }
    }

    #[test]
    fn stdlib_bridge_native_table_has_no_duplicate_names() {
        let mut seen = HashSet::new();
        for (name, _) in STDLIB_BRIDGE_NATIVE_RETURNS {
            assert!(seen.insert(*name), "duplicate stdlib bridge native: {}", name);
        }
    }

    #[test]
    fn slice_native_result_unmarshals_as_two_word_slot() {
        // Slice returns either a string or an ArrayList; both arrive as a
        // `{ i64, ptr }` payload. The old int fallback kept only the length,
        // so codegen rebuilt the slot with a null pointer and crashed.
        assert_eq!(infer_native_return_type("Slice_slice").name(), "array");
    }

    #[test]
    fn compression_natives_unmarshal_as_string() {
        // These natives return Latin-1 strings of arbitrary bytes. The old
        // `int` fallback kept only the low payload word, so the compressed
        // data was truncated and every round-trip failed natively.
        for name in &[
            "Zlib_compress",
            "Zlib_decompress",
            "Gzip_compress",
            "Gzip_decompress",
            "Zstd_compress",
            "Zstd_decompress",
            "Zstd_decompressFrame",
            "Lz4_compress",
            "Lz4_decompress",
            "Lzma_compress",
            "Lzma_decompress",
        ] {
            assert_eq!(infer_native_return_type(name).name(), "string", "{}", name);
        }
        // int_or_long values must be read as 64-bit so a large value is never
        // truncated; Zstd_isFrame is a one-byte bool payload.
        for name in &[
            "Zstd_getFrameContentSize",
            "Zstd_compressBound",
            "Zstd_frameWindowSize",
            "Lz4_xxhash64",
            "Lz4_frameContentSize",
        ] {
            assert_eq!(infer_native_return_type(name).name(), "long", "{}", name);
        }
        assert_eq!(infer_native_return_type("Zstd_isFrame").name(), "bool");
        assert_eq!(infer_native_return_type("Sqlite_getDouble").name(), "double");
    }

    #[test]
    fn long_argument_from_i32_sign_extends() {
        let context = Context::create();
        let module = context.create_module("long_arg_test");
        let builder = context.create_builder();
        let fn_ty = context.void_type().fn_type(&[], false);
        let f = module.add_function("long_arg_test_fn", fn_ty, None);
        let entry = context.append_basic_block(f, "entry");
        builder.position_at_end(entry);

        let _ = marshal_to_titrate(
            &context,
            &builder,
            context.i32_type().const_int((-1i64) as u64, true).into(),
            &Type::simple("long"),
            None,
        )
        .expect("long arg should marshal");
        builder.build_return(None).expect("return");
        assert!(module.verify().is_ok(), "invalid IR after long marshal");
        let ir = module.print_to_string().to_string();
        assert!(
            ir.contains("i32 6") && ir.contains("store i64 -1"),
            "negative long must be sign-extended into the payload, got:\n{}",
            ir
        );
    }

    #[test]
    fn u64_argument_from_i32_zero_extends() {
        let context = Context::create();
        let module = context.create_module("u64_arg_test");
        let builder = context.create_builder();
        let fn_ty = context.void_type().fn_type(&[], false);
        let f = module.add_function("u64_arg_test_fn", fn_ty, None);
        let entry = context.append_basic_block(f, "entry");
        builder.position_at_end(entry);

        let _ = marshal_to_titrate(
            &context,
            &builder,
            context.i32_type().const_int(u32::MAX as u64, false).into(),
            &Type::simple("u64"),
            None,
        )
        .expect("u64 arg should marshal");
        builder.build_return(None).expect("return");
        assert!(module.verify().is_ok(), "invalid IR after u64 marshal");
        let ir = module.print_to_string().to_string();
        assert!(
            ir.contains("store i64 4294967295"),
            "u64 must be zero-extended into the payload, got:\n{}",
            ir
        );
    }

    #[test]
    fn null_pointer_arg_marshals_with_tv_null_tag() {
        let context = Context::create();
        let module = context.create_module("null_arg_test");
        let builder = context.create_builder();
        let fn_ty = context.void_type().fn_type(&[], false);
        let f = module.add_function("null_arg_test_fn", fn_ty, None);
        let entry = context.append_basic_block(f, "entry");
        builder.position_at_end(entry);

        let tv = marshal_to_titrate(
            &context,
            &builder,
            context.ptr_type(AddressSpace::default()).const_null().into(),
            &Type::simple("long"),
            None,
        )
        .expect("null pointer should marshal");
        let text = tv.print_to_string().to_string();
        assert!(
            text.contains("i32 1, i32 0"),
            "null must carry TV_NULL (1), got {}",
            text
        );
        builder.build_return(None).expect("return");
        assert!(module.verify().is_ok(), "invalid IR after null marshal");
    }
    #[test]
    fn parity_native_return_shapes_are_declared() {
        // Every entry added by the parity audit: an i32 fallback would truncate
        // each of these payloads.
        for (name, ty) in [
        ("Net_receive", "string"),
        ("Net_recv", "string"),
        ("Net_getLocalAddress", "string"),
        ("Net_getRemoteAddress", "string"),
        ("Http_get", "string"),
        ("Http_post", "string"),
        ("Http_put", "string"),
        ("Http_delete", "string"),
        ("Http_patch", "string"),
        ("Http_head", "string"),
        ("Dns_reverseLookup", "string"),
        ("Env_get", "string"),
        ("Hasher_digest", "string"),
        ("Subprocess_exec", "string"),
        ("Tempfile_create", "string"),
        ("Socket_recv", "string"),
        ("UdpSocket_recvFrom", "string"),
        ("Ftp_readLine", "string"),
        ("Ftp_readData", "string"),
        ("Ftp_getLocalAddress", "string"),
        ("Ssl_recv", "string"),
        ("Ssl_peerCertificate", "string"),
        ("Ssl_getPeerCertHash", "string"),
        ("CryptoExt_ed25519Sign", "string"),
        ("CryptoExt_curve25519KeyExchange", "string"),
        ("CryptoExt_chacha20Poly1305Encrypt", "string"),
        ("CryptoExt_chacha20Poly1305Decrypt", "string"),
        ("CryptoExt_hkdfExtract", "string"),
        ("CryptoExt_hkdfExpand", "string"),
        ("ZipFile_entryName", "string"),
        ("ZipFile_readEntry", "string"),
        ("Tar_parse", "string"),
        ("Tar_build", "string"),
        ("File_writeFile", "bool"),
        ("File_writeText", "bool"),
        ("File_append", "bool"),
        ("File_tryLock", "bool"),
        ("File_unlock", "bool"),
        ("File_exists", "bool"),
        ("Dir_create", "bool"),
        ("Dir_mkdir", "bool"),
        ("Fs_deleteFile", "bool"),
        ("Ws_connect", "bool"),
        ("Ws_sendFrame", "bool"),
        ("Ftp_close", "bool"),
        ("CondVar_waitFor", "bool"),
        ("Subprocess_popenRunning", "bool"),
        ("CryptoExt_ed25519Verify", "bool"),
        ("WinSound_Beep", "bool"),
        ("WinSound_PlaySound", "bool"),
        ("WinSound_MessageBeep", "bool"),
        ("System_currentTimeMillis", "long"),
        ("Hasher_new", "long"),
        ("Thread_spawn", "long"),
        ("Thread_spawnRunnable", "long"),
        ("Mutex_new", "long"),
        ("RecursiveMutex_new", "long"),
        ("SharedMutex_new", "long"),
        ("OnceFlag_new", "long"),
        ("CondVar_new", "long"),
        ("Semaphore_new", "long"),
        ("AtomicInt_new", "long"),
        ("AtomicBool_new", "long"),
        ("AtomicLong_new", "long"),
        ("AtomicRef_new", "long"),
        ("Socket_new", "long"),
        ("Socket_accept", "long"),
        ("UdpSocket_new", "long"),
        ("Ftp_connect", "long"),
        ("Ftp_listen", "long"),
        ("Ftp_accept", "long"),
        ("Ssl_contextNew", "long"),
        ("Ssl_connect", "long"),
        ("Sqlite_open", "long"),
        ("Sqlite_query", "long"),
        ("Mmap_open", "long"),
        ("ZipFile_open", "long"),
        ("ZipWriter_open", "long"),
        ("Process_spawn", "long"),
        ("Queue_new", "long"),
        ("Ctypes_dlopen", "long"),
        ("Ctypes_dlsym", "long"),
        ("Random_nextDouble", "double"),
        ("Float_fromF32Bits", "double"),
        ("Dns_lookup", "array"),
        ("Env_vars", "array"),
        ("Fs_pollWatchEvents", "array"),
        ("Process_args", "array"),
        ("Dir_walk", "array"),
        ("Sqlite_queryPrepared", "array"),
        ("Os_scandir", "array"),
        ("Os_environMap", "array"),
        ("Os_lstat", "array"),
        ("HashMap_values", "array"),
        ("Resource_getrusage", "array"),
        ("Pty_openpty", "array"),
        ("Resource_getrlimit", "array"),
        ] {
            assert_eq!(
                infer_native_return_type(name).name(),
                ty,
                "{} must unmarshal as {}",
                name,
                ty
            );
        }
    }

    /// A bare pointer in a container-typed slot is an opaque handle (e.g.
    /// Json_parse's map cast to HashMap), not an inline `{i64, ptr}` array.
    /// It must cross the ABI with the class-instance tag so the runtime can
    /// resolve it, while a null pointer stays null.
    #[test]
    fn container_pointer_marshals_as_class_instance_handle() {
        let context = Context::create();
        let module = context.create_module("container_handle");
        let builder = context.create_builder();
        let fn_ty = context.void_type().fn_type(&[], false);
        let f = module.add_function("harness", fn_ty, None);
        let entry = context.append_basic_block(f, "entry");
        builder.position_at_end(entry);

        let ptr = builder.build_alloca(context.i32_type(), "p").expect("alloca");
        let _ = marshal_to_titrate(&context, &builder, ptr.into(), &Type::simple("HashMap"), None)
            .expect("container pointer should marshal");
        let nullp = context.ptr_type(AddressSpace::default()).const_null();
        let null_tv =
            marshal_to_titrate(&context, &builder, nullp.into(), &Type::simple("ArrayList"), None)
                .expect("null container pointer should marshal");
        builder.build_return(None).expect("return");

        assert!(module.verify().is_ok(), "invalid IR");
        let ir = module.print_to_string().to_string();
        assert!(
            ir.contains(&format!("i32 {}", TV_CLASS_INSTANCE)),
            "a container handle must carry the class-instance tag: {}",
            ir
        );
        assert!(
            null_tv.print_to_string().to_string().contains("i32 1, i32 0"),
            "a null container pointer must stay TV_NULL"
        );
    }
}
