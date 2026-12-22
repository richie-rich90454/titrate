use super::*;

use crate::ast::Type;
use crate::codegen::llvm::native_bridge;
use inkwell::builder::Builder;

/// Build a probe function entry block so marshalling helpers can emit IR.
fn probe<'ctx>(context: &'ctx Context) -> (inkwell::module::Module<'ctx>, Builder<'ctx>) {
    let module = context.create_module("variant_object");
    let builder = context.create_builder();
    let fn_ty = context.void_type().fn_type(&[], false);
    let f = module.add_function("probe_fn", fn_ty, None);
    let entry = context.append_basic_block(f, "entry");
    builder.position_at_end(entry);
    (module, builder)
}

/// A compiled class pointer passed as a Variant must marshal as
/// TV_COMPILED_OBJECT, not TV_LONG: the long tag loses the instance on the way
/// back and a field read then sees 0.
#[test]
fn variant_pointer_marshals_as_compiled_object() {
    let context = Context::create();
    let (module, builder) = probe(&context);
    let object = builder
        .build_int_to_ptr(
            context.i64_type().const_int(0x2000, false),
            context.ptr_type(Default::default()),
            "object",
        )
        .expect("inttoptr");

    native_bridge::marshal_to_titrate(
        &context,
        &builder,
        object.into(),
        &Type::simple("Variant"),
    )
    .expect("object pointer must marshal");

    let ir = module.print_to_string().to_string();
    assert!(
        ir.contains(&format!("i32 {}", native_bridge::TV_COMPILED_OBJECT)),
        "expected the compiled-object tag:\n{}",
        ir
    );
}

/// A TV_COMPILED_OBJECT result must be turned back into the compiled
/// `{ 0, object }` Variant slot rather than the raw `{ pointer, 0 }`.
#[test]
fn compiled_object_result_rebuilds_variant_slot() {
    let context = Context::create();
    let (module, builder) = probe(&context);
    let tv_ty = native_bridge::titrate_value_type(&context);
    let tv = builder
        .build_insert_value(
            tv_ty.const_zero(),
            context
                .i32_type()
                .const_int(native_bridge::TV_COMPILED_OBJECT as u64, false),
            0,
            "tag",
        )
        .expect("insert tag")
        .into_struct_value();

    let value = native_bridge::unmarshal_from_titrate_declared(
        &context,
        &builder,
        tv,
        &Type::simple("Variant"),
        None,
    )
    .expect("Variant result must unmarshal");

    let ir = module.print_to_string().to_string();
    // The tag compare is constant-folded here, so look for the reconstruction
    // itself: the pointer moved into word 1 behind a select.
    assert!(
        ir.contains("tv.result.obj.slot") && ir.contains("inttoptr") && ir.contains("select"),
        "expected the object slot reconstruction:\n{}",
        ir
    );
    assert!(value.is_struct_value(), "Variant is a two-word slot");
}
