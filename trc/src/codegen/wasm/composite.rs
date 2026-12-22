//! Lowering for composite values: collections, tuples, enums, Result and
//! the operations on them. All composite values are host object handles.

use std::collections::HashMap;

use super::dtypes::{is_module_ident, DType};
use super::{CtrlLabel, LoopCtx, WasmBackend, WTy};
use crate::ast::{Expr, ForStmt, Literal, Stmt};
use wasm_encoder::{BlockType, Instruction::*};

/// Pick the closure argument in a HOF call. `reduce` also accepts the VM's
/// `(init, closure)` form, where the closure is the second argument.
fn hof_closure_index(args: &[Expr], method: &str, dt: &dyn Fn(&Expr) -> DType) -> usize {
    if method == "reduce" && args.len() >= 2 && matches!(dt(&args[1]), DType::ClosureT(_, _)) {
        1
    } else {
        0
    }
}

fn map_key_kind(key: &DType) -> &'static str {
    match key {
        DType::I32 | DType::I64 => "i64",
        DType::F64 => "f64",
        DType::Bool => "bool",
        _ => "str",
    }
}

fn setter_for(wty: WTy) -> &'static str {
    match wty {
        WTy::F64 => "field_set_f64",
        WTy::Bool => "field_set_bool",
        WTy::Str | WTy::Char => "field_set_str",
        WTy::Handle => "field_set_obj",
        WTy::I64 | WTy::Void | WTy::Unknown => "field_set_i64",
    }
}

#[derive(Clone)]
pub(crate) struct ClosureMeta {
    pub(crate) slot: u32,
    pub(crate) captures: Vec<(String, DType)>,
}

struct ClosureParts {
    params: Vec<(String, crate::ast::Type)>,
    return_type: crate::ast::Type,
    body: Vec<Stmt>,
    expr: Option<Box<Expr>>,
    captured: Vec<String>,
}

impl<'a> WasmBackend<'a> {
    /// Compile an expression that constructs a collection instance.
    pub(crate) fn compile_collection_new(&mut self, class: &str) -> Option<Result<WTy, String>> {
        match class {
            "ArrayList" => {
                let r = self.call_host("list_new");
                Some(r.map(|_| WTy::Handle))
            }
            "HashMap" => {
                let r = self.call_host("map_new");
                Some(r.map(|_| WTy::Handle))
            }
            _ => None,
        }
    }

    /// Compile a call whose callee is a member access on a composite value.
    /// Returns `None` when the receiver is not a known composite.
    pub(crate) fn compile_composite_call(
        &mut self,
        obj: &Expr,
        method: &str,
        args: &[Expr],
    ) -> Option<Result<WTy, String>> {
        let dt = self.dtype_of(obj);
        let result = match &dt {
            DType::List(elem) => self.compile_list_call(obj, method, args, elem),
            DType::Map(key, val) => self.compile_map_call(obj, method, args, key, val),
            DType::ResultT(ok, _) => self.compile_result_call(obj, method, args, ok),
            DType::Enum(_) if method == "toString" => {
                let r = self.compile_expr(obj).and_then(|_| self.call_host("enum_display"));
                r.map(|_| WTy::Str)
            }
            DType::Tuple(_) if method == "toString" => {
                let r = self.compile_expr(obj).and_then(|_| self.call_host("tuple_display"));
                r.map(|_| WTy::Str)
            }
            DType::Obj(name) if name.starts_with("Iterator__") => {
                self.compile_iterator_call(obj, method, args)
            }
            _ => return None,
        };
        Some(result)
    }

    fn compile_list_call(
        &mut self,
        obj: &Expr,
        method: &str,
        args: &[Expr],
        elem: &DType,
    ) -> Result<WTy, String> {
        let suffix = elem.suffix();
        match method {
            "add" => {
                self.compile_expr(obj)?;
                if args.is_empty() {
                    return Err("wasm: ArrayList.add expects a value".to_string());
                }
                self.push_boxed_value(&args[0])?;
                self.call_host("list_add")?;
                Ok(WTy::Void)
            }
            "set" => {
                self.compile_expr(obj)?;
                self.compile_index_expr(&args[0])?;
                self.push_boxed_value(&args[1])?;
                self.call_host("list_set")?;
                Ok(WTy::Void)
            }
            "get" => {
                self.compile_expr(obj)?;
                self.compile_index_expr(&args[0])?;
                self.call_host(&format!("list_get_{}", suffix))?;
                Ok(elem.wty())
            }
            "remove" | "removeAt" => {
                self.compile_expr(obj)?;
                self.compile_index_expr(&args[0])?;
                self.call_host(&format!("list_remove_{}", suffix))?;
                Ok(elem.wty())
            }
            "pop" => {
                self.compile_expr(obj)?;
                self.call_host(&format!("list_pop_{}", suffix))?;
                Ok(elem.wty())
            }
            "addAll" => {
                self.compile_expr(obj)?;
                let from = self.compile_expr(&args[0])?;
                self.coerce(from, WTy::Handle)?;
                self.call_host("list_add_all")?;
                Ok(WTy::Void)
            }
            "size" | "length" => {
                self.compile_expr(obj)?;
                self.call_host("list_size")?;
                Ok(WTy::I64)
            }
            "isEmpty" => {
                self.compile_expr(obj)?;
                self.call_host("list_size")?;
                self.push(I64Eqz);
                Ok(WTy::Bool)
            }
            "contains" => {
                self.compile_expr(obj)?;
                self.push_boxed_value(&args[0])?;
                self.call_host("list_contains")?;
                Ok(WTy::Bool)
            }
            "indexOf" => {
                self.compile_expr(obj)?;
                self.push_boxed_value(&args[0])?;
                self.call_host("list_index_of")?;
                Ok(WTy::I64)
            }
            "lastIndexOf" => {
                self.compile_expr(obj)?;
                self.push_boxed_value(&args[0])?;
                self.call_host("list_last_index_of")?;
                Ok(WTy::I64)
            }
            "max" | "min" => {
                let host = match suffix {
                    "i64" | "f64" => format!("list_{}_{}", method, suffix),
                    _ => {
                        return Err(format!(
                            "wasm: ArrayList.{} requires a numeric element type",
                            method
                        ))
                    }
                };
                self.compile_expr(obj)?;
                self.call_host(&host)?;
                Ok(elem.wty())
            }
            "reverse" => {
                self.compile_expr(obj)?;
                self.call_host("list_reverse")?;
                Ok(WTy::Void)
            }
            "sort" => {
                if !args.is_empty() {
                    return Err(
                        "wasm: ArrayList.sort with a comparator is unsupported".to_string()
                    );
                }
                self.compile_expr(obj)?;
                self.call_host("list_sort")?;
                Ok(WTy::Void)
            }
            "subList" => {
                self.compile_expr(obj)?;
                self.compile_index_expr(&args[0])?;
                self.compile_index_expr(&args[1])?;
                self.call_host("list_sub_list")?;
                Ok(WTy::Handle)
            }
            "clone" => {
                self.compile_expr(obj)?;
                self.call_host("list_clone")?;
                Ok(WTy::Handle)
            }
            "toString" => {
                self.compile_expr(obj)?;
                self.call_host("list_display")?;
                Ok(WTy::Str)
            }
            "clear" => {
                self.compile_expr(obj)?;
                self.call_host("list_clear")?;
                Ok(WTy::Void)
            }
            "forEach" | "filter" | "map" | "reduce" => self.compile_list_hof(obj, method, args, elem),
            "iterator" => self.compile_list_iterator(obj, elem),
            _ => Err(format!("wasm: unsupported ArrayList method '{}'", method)),
        }
    }

    /// Lower a closure-valued ArrayList higher-order method inline: a WASM
    /// loop drives `call_indirect` on the captured closure handle per element.
    fn compile_list_hof(
        &mut self,
        obj: &Expr,
        method: &str,
        args: &[Expr],
        elem: &DType,
    ) -> Result<WTy, String> {
        let (params, _ret) = match args.first().map(|a| self.dtype_of(a)) {
            Some(DType::ClosureT(p, r)) => (p, r),
            _ => {
                return Err(format!(
                    "wasm: ArrayList.{} requires a closure argument",
                    method
                ))
            }
        };
        let expected = if method == "reduce" { 2 } else { 1 };
        if params.len() != expected {
            return Err(format!(
                "wasm: ArrayList.{} closure expects {} parameter(s)",
                method, expected
            ));
        }

        self.compile_expr(obj)?;
        let h = self.add_local(WTy::Handle);
        self.push(LocalSet(h));
        let cl_idx = hof_closure_index(args, method, &|a| self.dtype_of(a));
        self.compile_expr(&args[cl_idx])?;
        let cl = self.add_local(WTy::Handle);
        self.push(LocalSet(cl));
        let init = if method == "reduce" && cl_idx == 1 {
            Some(&args[0])
        } else {
            None
        };
        self.compile_list_hof_at(h, elem, method, cl, args, init)
    }

    /// Lower a closure-valued HOF against a list handle already in `h`.
    fn compile_list_hof_at(
        &mut self,
        h: u32,
        elem: &DType,
        method: &str,
        cl: u32,
        args: &[Expr],
        init: Option<&Expr>,
    ) -> Result<WTy, String> {
        let cl_idx = hof_closure_index(args, method, &|a| self.dtype_of(a));
        let (params, ret) = match self.dtype_of(&args[cl_idx]) {
            DType::ClosureT(p, r) => (p, r),
            _ => return Err("wasm: HOF requires a closure argument".to_string()),
        };
        let expected = if method == "reduce" { 2 } else { 1 };
        if params.len() != expected {
            return Err(format!(
                "wasm: HOF closure expects {} parameter(s)",
                expected
            ));
        }

        self.push(LocalGet(h));
        self.call_host("list_size")?;
        let n = self.add_local(WTy::I64);
        self.push(LocalSet(n));

        // An empty reduce yields the VM's dynamic `null`, not a trap.

        // Without an explicit init, element 0 seeds the accumulator.
        let i = self.add_local(WTy::I64);
        self.i64c(if method == "reduce" && init.is_none() { 1 } else { 0 });
        self.push(LocalSet(i));

        let acc = if method == "reduce" {
            let a = self.add_local(ret.wty());
            match init {
                Some(e) => {
                    let from = self.compile_expr(e)?;
                    self.coerce(from, ret.wty())?;
                }
                None => {
                    self.push(LocalGet(h));
                    self.i64c(0);
                    self.call_host(&format!("list_get_{}", elem.suffix()))?;
                }
            }
            self.push(LocalSet(a));
            Some(a)
        } else {
            None
        };

        let out = if method == "filter" || method == "map" {
            self.call_host("list_new")?;
            let o = self.add_local(WTy::Handle);
            self.push(LocalSet(o));
            Some(o)
        } else if method == "any" || method == "all" {
            let o = self.add_local(WTy::Bool);
            self.i32c((method == "all") as i32);
            self.push(LocalSet(o));
            Some(o)
        } else if method == "find" {
            Some(self.add_local(elem.wty()))
        } else if method == "position" {
            Some(self.add_local(WTy::I64))
        } else {
            None
        };
        let found = if method == "find" {
            let f = self.add_local(WTy::Bool);
            self.i32c(0);
            self.push(LocalSet(f));
            Some(f)
        } else {
            None
        };

        let exit = self.labels.len() as u32;
        self.labels.push(CtrlLabel::Block);
        self.push(Block(BlockType::Empty));
        let head = self.labels.len() as u32;
        self.labels.push(CtrlLabel::LoopHead);
        self.push(Loop(BlockType::Empty));
        self.loops.push(LoopCtx {
            exit_label: exit,
            head_label: head,
        });

        self.push(LocalGet(i));
        self.push(LocalGet(n));
        self.push(I64GeS);
        let d = self.label_depth(exit);
        self.push(BrIf(d));

        self.bind_list_element(h, elem, i, "__hof_elem")?;
        if let Some(a) = acc {
            self.local_map.insert("__hof_acc".to_string(), (a, ret.wty()));
            self.local_dtypes.insert("__hof_acc".to_string(), (*ret).clone());
        }
        let span = crate::ast::Span::unknown();
        let call_args: Vec<Expr> = if method == "reduce" {
            vec![
                Expr::Identifier("__hof_acc".to_string(), span),
                Expr::Identifier("__hof_elem".to_string(), span),
            ]
        } else {
            vec![Expr::Identifier("__hof_elem".to_string(), span)]
        };
        self.emit_indirect_closure_call_at(cl, &params, &ret, &call_args)?;

        match method {
            "forEach" => {
                if ret.wty() != WTy::Void && ret.wty() != WTy::Unknown {
                    self.push(Drop);
                }
            }
            "filter" => {
                self.coerce(ret.wty(), WTy::Bool)?;
                self.labels.push(CtrlLabel::Block);
                self.push(If(BlockType::Empty));
                self.push(LocalGet(out.unwrap()));
                self.push_boxed_value(&Expr::Identifier("__hof_elem".to_string(), span))?;
                self.call_host("list_add")?;
                self.push(End);
                self.labels.pop();
            }
            "map" => {
                let boxed = self.box_top_to_local(&ret);
                self.push(LocalGet(out.unwrap()));
                self.emit_boxed_parts(boxed, &ret);
                self.call_host("list_add")?;
            }
            "any" | "all" => {
                self.coerce(ret.wty(), WTy::Bool)?;
                if method == "all" {
                    self.push(I32Eqz);
                }
                self.labels.push(CtrlLabel::Block);
                self.push(If(BlockType::Empty));
                self.i32c((method == "any") as i32);
                self.push(LocalSet(out.unwrap()));
                let d = self.label_depth(exit);
                self.push(Br(d));
                self.push(End);
                self.labels.pop();
            }
            "reduce" => {
                self.push(LocalSet(acc.unwrap()));
            }
            "find" | "position" => {
                self.coerce(ret.wty(), WTy::Bool)?;
                self.labels.push(CtrlLabel::Block);
                self.push(If(BlockType::Empty));
                if method == "find" {
                    let (el, _) = *self.local_map.get("__hof_elem").unwrap();
                    self.push(LocalGet(el));
                    self.push(LocalSet(out.unwrap()));
                    self.i32c(1);
                    self.push(LocalSet(found.unwrap()));
                } else {
                    self.push(LocalGet(i));
                    self.push(LocalSet(out.unwrap()));
                }
                let d = self.label_depth(exit);
                self.push(Br(d));
                self.push(End);
                self.labels.pop();
            }
            _ => unreachable!(),
        }

        self.push(LocalGet(i));
        self.i64c(1);
        self.push(I64Add);
        self.push(LocalSet(i));
        self.br_to(head);
        self.push(End);
        self.push(End);
        self.labels.pop();
        self.labels.pop();
        self.labels.pop();
        self.loops.pop();

        match method {
            "forEach" => Ok(WTy::Void),
            "filter" | "map" => {
                self.push(LocalGet(out.unwrap()));
                Ok(WTy::Handle)
            }
            "any" | "all" => {
                self.push(LocalGet(out.unwrap()));
                Ok(WTy::Bool)
            }
            "reduce" => {
                // Box the accumulator so an empty list can return a dynamic
                // null that prints and stringifies exactly like the VM value.
                self.push(LocalGet(n));
                self.push(I64Eqz);
                self.labels.push(CtrlLabel::Block);
                self.push(If(BlockType::Result(wasm_encoder::ValType::I32)));
                if init.is_some() {
                    self.push(LocalGet(acc.unwrap()));
                    self.emit_boxed_from_top(&ret);
                    self.call_host("box_value")?;
                } else {
                    self.call_host("null_new")?;
                }
                self.push(Else);
                self.push(LocalGet(acc.unwrap()));
                self.emit_boxed_from_top(&ret);
                self.call_host("box_value")?;
                self.push(End);
                self.labels.pop();
                Ok(WTy::Handle)
            }
            "find" => {
                // Box the found element (or a dynamic null) so it prints and
                // stringifies exactly like the VM value.
                self.push(LocalGet(found.unwrap()));
                self.labels.push(CtrlLabel::Block);
                self.push(If(BlockType::Result(wasm_encoder::ValType::I32)));
                self.push(LocalGet(out.unwrap()));
                self.emit_boxed_from_top(elem);
                self.call_host("box_value")?;
                self.push(Else);
                self.call_host("null_new")?;
                self.push(End);
                self.labels.pop();
                Ok(WTy::Handle)
            }
            "position" => {
                self.push(LocalGet(out.unwrap()));
                Ok(WTy::I64)
            }
            _ => unreachable!(),
        }
    }

    /// Read `list[h][i]` into a fresh local and expose it under `name`.
    fn bind_list_element(
        &mut self,
        h: u32,
        elem: &DType,
        i: u32,
        name: &str,
    ) -> Result<(), String> {
        self.push(LocalGet(h));
        self.push(LocalGet(i));
        self.call_host(&format!("list_get_{}", elem.suffix()))?;
        let ty = elem.wty();
        let idx = self.add_local(if ty == WTy::Unknown { WTy::I64 } else { ty });
        self.push(LocalSet(idx));
        self.local_map.insert(name.to_string(), (idx, ty));
        self.local_dtypes.insert(name.to_string(), elem.clone());
        Ok(())
    }

    /// Lower `ArrayList.iterator()` to a host iterator handle. The element
    /// type is carried by the expression's `DType` so later method calls can
    /// pick the correct typed list accessors.
    fn compile_list_iterator(&mut self, obj: &Expr, _elem: &DType) -> Result<WTy, String> {
        self.compile_expr(obj)?;
        self.call_host("iterator_new")?;
        Ok(WTy::Handle)
    }

    /// Build a list handle holding the iterator's remaining elements
    /// (`_elements[_index..]`) and return its local.
    fn emit_iterator_remaining(&mut self, elems: u32, idx: u32) -> Result<u32, String> {
        self.push(LocalGet(elems));
        self.push(LocalGet(idx));
        self.push(LocalGet(elems));
        self.call_host("list_size")?;
        self.call_host("list_sub_list")?;
        let rem = self.add_local(WTy::Handle);
        self.push(LocalSet(rem));
        Ok(rem)
    }

    /// Lower the common Iterator protocol methods against the host iterator
    /// object produced by `ArrayList.iterator()`.
    fn compile_iterator_call(
        &mut self,
        obj: &Expr,
        method: &str,
        args: &[Expr],
    ) -> Result<WTy, String> {
        let elem_name = match self.dtype_of(obj) {
            DType::Obj(name) => name
                .strip_prefix("Iterator__")
                .unwrap_or("")
                .to_string(),
            _ => String::new(),
        };
        if method == "collect" {
            self.compile_expr(obj)?;
            self.call_host("iterator_collect")?;
            return Ok(WTy::Handle);
        }
        if method == "reset" {
            self.compile_expr(obj)?;
            let off = self.intern_string("_index");
            self.i32c(off);
            self.i64c(0);
            self.call_host("field_set_i64")?;
            return Ok(WTy::Void);
        }
        let elem = self.dtype_of_display_name(&elem_name);
        if elem == DType::Unknown {
            return Err(format!(
                "wasm: Iterator.{} over '{}' elements is unsupported",
                method, elem_name
            ));
        }

        self.compile_expr(obj)?;
        let it = self.add_local(WTy::Handle);
        self.push(LocalSet(it));
        let elems_off = self.intern_string("_elements");
        let idx_off = self.intern_string("_index");

        self.push(LocalGet(it));
        self.i32c(elems_off);
        self.call_host("field_get_obj")?;
        let elems = self.add_local(WTy::Handle);
        self.push(LocalSet(elems));

        self.push(LocalGet(it));
        self.i32c(idx_off);
        self.call_host("field_get_i64")?;
        let idx = self.add_local(WTy::I64);
        self.push(LocalSet(idx));

        match method {
            "hasNext" => {
                self.push(LocalGet(idx));
                self.push(LocalGet(elems));
                self.call_host("list_size")?;
                self.push(I64LtS);
                Ok(WTy::Bool)
            }
            "count" => {
                self.push(LocalGet(elems));
                self.call_host("list_size")?;
                self.push(LocalGet(idx));
                self.push(I64Sub);
                Ok(WTy::I64)
            }
            "next" => {
                self.push(LocalGet(elems));
                self.push(LocalGet(idx));
                self.call_host(&format!("list_get_{}", elem.suffix()))?;
                self.push(LocalGet(it));
                self.i32c(idx_off);
                self.push(LocalGet(idx));
                self.i64c(1);
                self.push(I64Add);
                self.call_host("field_set_i64")?;
                Ok(elem.wty())
            }
            "forEach" | "forEachRemaining" | "map" | "filter" | "reduce" | "any" | "all" => {
                let cl_idx = hof_closure_index(args, method, &|a| self.dtype_of(a));
                self.compile_expr(&args[cl_idx])?;
                let cl = self.add_local(WTy::Handle);
                self.push(LocalSet(cl));
                let hof = if method == "forEachRemaining" {
                    "forEach"
                } else {
                    method
                };
                let init = if method == "reduce" && cl_idx == 1 {
                    Some(&args[0])
                } else {
                    None
                };
                let result = self.compile_list_hof_at(elems, &elem, hof, cl, args, init)?;
                if (method == "map" || method == "filter") && result == WTy::Handle {
                    self.call_host("iterator_from_list")?;
                }
                Ok(result)
            }
            "find" | "position" => {
                let cl_idx = hof_closure_index(args, method, &|a| self.dtype_of(a));
                self.compile_expr(&args[cl_idx])?;
                let cl = self.add_local(WTy::Handle);
                self.push(LocalSet(cl));
                let rem = self.emit_iterator_remaining(elems, idx)?;
                self.compile_list_hof_at(rem, &elem, method, cl, args, None)
            }
            "take" | "skip" => {
                self.compile_expr(&args[0])?;
                let n = self.add_local(WTy::I64);
                self.push(LocalSet(n));
                self.push(LocalGet(elems));
                if method == "take" {
                    self.push(LocalGet(idx));
                    self.push(LocalGet(idx));
                    self.push(LocalGet(n));
                    self.push(I64Add);
                } else {
                    self.push(LocalGet(idx));
                    self.push(LocalGet(n));
                    self.push(I64Add);
                    self.push(LocalGet(elems));
                    self.call_host("list_size")?;
                }
                self.call_host("list_sub_list")?;
                self.call_host("iterator_from_list")?;
                Ok(WTy::Handle)
            }
            "chain" => {
                self.compile_expr(&args[0])?;
                let other = self.add_local(WTy::Handle);
                self.push(LocalSet(other));
                self.call_host("list_new")?;
                let merged = self.add_local(WTy::Handle);
                self.push(LocalSet(merged));
                // This iterator's remaining elements.
                self.push(LocalGet(merged));
                self.push(LocalGet(elems));
                self.push(LocalGet(idx));
                self.push(LocalGet(elems));
                self.call_host("list_size")?;
                self.call_host("list_sub_list")?;
                self.call_host("list_add_all")?;
                // The other iterator's remaining elements.
                let oelems = self.add_local(WTy::Handle);
                self.push(LocalGet(other));
                self.i32c(elems_off);
                self.call_host("field_get_obj")?;
                self.push(LocalSet(oelems));
                let oidx = self.add_local(WTy::I64);
                self.push(LocalGet(other));
                self.i32c(idx_off);
                self.call_host("field_get_i64")?;
                self.push(LocalSet(oidx));
                self.push(LocalGet(merged));
                self.push(LocalGet(oelems));
                self.push(LocalGet(oidx));
                self.push(LocalGet(oelems));
                self.call_host("list_size")?;
                self.call_host("list_sub_list")?;
                self.call_host("list_add_all")?;
                self.push(LocalGet(merged));
                self.call_host("iterator_from_list")?;
                Ok(WTy::Handle)
            }
            "max" | "min" => {
                let rem = self.emit_iterator_remaining(elems, idx)?;
                let host = match elem {
                    DType::I32 | DType::I64 => format!("list_{}_i64", method),
                    DType::F64 => format!("list_{}_f64", method),
                    _ => {
                        return Err(format!(
                            "wasm: Iterator.{} requires a numeric element type",
                            method
                        ))
                    }
                };
                self.push(LocalGet(rem));
                self.call_host(&host)?;
                Ok(elem.wty())
            }
            "sum" | "product" => {
                self.push(LocalGet(it));
                self.call_host(if method == "sum" {
                    "iterator_sum"
                } else {
                    "iterator_product"
                })?;
                Ok(WTy::F64)
            }
            "nth" => {
                self.compile_expr(&args[0])?;
                let n = self.add_local(WTy::I64);
                self.push(LocalSet(n));
                self.push(LocalGet(idx));
                self.push(LocalGet(n));
                self.push(I64Add);
                let target = self.add_local(WTy::I64);
                self.push(LocalSet(target));
                self.push(LocalGet(elems));
                self.push(LocalGet(target));
                self.call_host(&format!("list_get_{}", elem.suffix()))?;
                let size = self.add_local(WTy::I64);
                self.push(LocalGet(elems));
                self.call_host("list_size")?;
                self.push(LocalSet(size));
                self.push(LocalGet(target));
                self.push(LocalGet(size));
                self.push(I64LtS);
                self.labels.push(CtrlLabel::Block);
                self.push(If(BlockType::Empty));
                self.push(LocalGet(it));
                self.i32c(idx_off);
                self.push(LocalGet(target));
                self.i64c(1);
                self.push(I64Add);
                self.call_host("field_set_i64")?;
                self.push(Else);
                self.push(LocalGet(it));
                self.i32c(idx_off);
                self.push(LocalGet(size));
                self.call_host("field_set_i64")?;
                self.push(End);
                self.labels.pop();
                Ok(elem.wty())
            }
            "last" => {
                let rem = self.emit_iterator_remaining(elems, idx)?;
                self.push(LocalGet(rem));
                self.push(LocalGet(rem));
                self.call_host("list_size")?;
                self.i64c(1);
                self.push(I64Sub);
                self.call_host(&format!("list_get_{}", elem.suffix()))?;
                Ok(elem.wty())
            }
            _ => Err(format!("wasm: unsupported Iterator method '{}'", method)),
        }
    }

    fn compile_map_call(
        &mut self,
        obj: &Expr,
        method: &str,
        args: &[Expr],
        key: &DType,
        val: &DType,
    ) -> Result<WTy, String> {
        let ks = map_key_kind(key);
        match method {
            "put" => {
                self.compile_expr(obj)?;
                self.compile_map_key(&args[0], key)?;
                self.push_boxed_value(&args[1])?;
                self.call_host(&format!("map_put_{}", ks))?;
                Ok(WTy::Void)
            }
            "get" => {
                self.compile_expr(obj)?;
                self.compile_map_key(&args[0], key)?;
                self.call_host(&format!("map_get_{}_{}", ks, val.suffix()))?;
                Ok(val.wty())
            }
            "getOrDefault" => {
                self.compile_expr(obj)?;
                self.compile_map_key(&args[0], key)?;
                self.push_boxed_value(&args[1])?;
                self.call_host(&format!("map_get_or_default_{}_{}", ks, val.suffix()))?;
                Ok(val.wty())
            }
            "putIfAbsent" => {
                self.compile_expr(obj)?;
                let h = self.add_local(WTy::Handle);
                self.push(LocalSet(h));
                self.compile_map_key(&args[0], key)?;
                let kt = match key {
                    DType::I32 | DType::I64 => WTy::I64,
                    DType::F64 => WTy::F64,
                    DType::Bool => WTy::Bool,
                    _ => WTy::Str,
                };
                let kl = self.add_local(kt);
                self.push(LocalSet(kl));
                let vt = val.wty();
                let t = self.compile_expr(&args[1])?;
                self.coerce(t, vt)?;
                let vl = self.add_local(vt);
                self.push(LocalSet(vl));
                self.push(LocalGet(h));
                self.push(LocalGet(kl));
                self.call_host(&format!("map_contains_{}", ks))?;
                let bt = vt
                    .val_type()
                    .map(BlockType::Result)
                    .unwrap_or(BlockType::Empty);
                self.labels.push(CtrlLabel::Block);
                self.push(If(bt));
                self.push(LocalGet(h));
                self.push(LocalGet(kl));
                self.call_host(&format!("map_get_{}_{}", ks, val.suffix()))?;
                self.push(Else);
                self.push(LocalGet(h));
                self.push(LocalGet(kl));
                self.emit_boxed_parts(vl, val);
                self.call_host(&format!("map_put_{}", ks))?;
                self.push(LocalGet(vl));
                self.push(End);
                self.labels.pop();
                Ok(vt)
            }
            "remove" => {
                self.compile_expr(obj)?;
                let h = self.add_local(WTy::Handle);
                self.push(LocalSet(h));
                self.compile_map_key(&args[0], key)?;
                let kt = match key {
                    DType::I32 | DType::I64 => WTy::I64,
                    DType::F64 => WTy::F64,
                    _ => WTy::Str,
                };
                let klocal = self.add_local(kt);
                self.push(LocalSet(klocal));
                self.push(LocalGet(h));
                self.push(LocalGet(klocal));
                self.call_host(&format!("map_get_{}_{}", ks, val.suffix()))?;
                let vlocal = self.add_local(val.wty());
                self.push(LocalSet(vlocal));
                self.push(LocalGet(h));
                self.push(LocalGet(klocal));
                self.call_host(&format!("map_remove_{}", ks))?;
                self.push(LocalGet(vlocal));
                Ok(val.wty())
            }
            "size" => {
                self.compile_expr(obj)?;
                self.call_host("map_size")?;
                Ok(WTy::I64)
            }
            "isEmpty" => {
                self.compile_expr(obj)?;
                self.call_host("map_size")?;
                self.push(I64Eqz);
                Ok(WTy::Bool)
            }
            "clear" => {
                self.compile_expr(obj)?;
                self.call_host("map_clear")?;
                Ok(WTy::Void)
            }
            "containsKey" => {
                self.compile_expr(obj)?;
                self.compile_map_key(&args[0], key)?;
                self.call_host(&format!("map_contains_{}", ks))?;
                Ok(WTy::Bool)
            }
            "containsValue" => {
                self.compile_expr(obj)?;
                self.push_boxed_value(&args[0])?;
                self.call_host(&format!("map_contains_value_{}", val.suffix()))?;
                Ok(WTy::Bool)
            }
            "toString" => {
                self.compile_expr(obj)?;
                self.call_host("map_display")?;
                Ok(WTy::Str)
            }
            "keys" | "values" | "entries" => {
                self.compile_expr(obj)?;
                let host = match method {
                    "keys" => "map_keys",
                    "values" => "map_values",
                    _ => "map_entries",
                };
                self.call_host(host)?;
                Ok(WTy::Handle)
            }
            "iterator" => {
                self.compile_expr(obj)?;
                self.call_host("map_keys")?;
                Ok(WTy::Handle)
            }
            "loadFactor" => {
                self.compile_expr(obj)?;
                self.call_host("map_size")?;
                let s = self.add_local(WTy::I64);
                self.push(LocalSet(s));
                self.push(LocalGet(s));
                self.push(I64Eqz);
                self.labels.push(CtrlLabel::Block);
                self.push(If(BlockType::Result(wasm_encoder::ValType::F64)));
                self.f64c(0.0);
                self.push(Else);
                self.push(LocalGet(s));
                self.push(F64ConvertI64S);
                self.push(LocalGet(s));
                self.push(F64ConvertI64S);
                self.f64c(2.0);
                self.push(F64Mul);
                self.f64c(1.0);
                self.push(F64Add);
                self.push(F64Div);
                self.push(End);
                self.labels.pop();
                Ok(WTy::F64)
            }
            // The VM HashMap has no hash table to rehash or reserve.
            "rehash" | "reserve" => {
                self.compile_expr(obj)?;
                self.push(Drop);
                for a in args {
                    let t = self.compile_expr(a)?;
                    if t != WTy::Void {
                        self.push(Drop);
                    }
                }
                Ok(WTy::Void)
            }
            "clone" => {
                self.compile_expr(obj)?;
                self.call_host("map_clone")?;
                Ok(WTy::Handle)
            }
            "setDefault" => {
                self.compile_expr(obj)?;
                let h = self.add_local(WTy::Handle);
                self.push(LocalSet(h));
                self.compile_map_key(&args[0], key)?;
                let kt = match key {
                    DType::I32 | DType::I64 => WTy::I64,
                    DType::F64 => WTy::F64,
                    DType::Bool => WTy::Bool,
                    _ => WTy::Str,
                };
                let kl = self.add_local(kt);
                self.push(LocalSet(kl));
                let vt = val.wty();
                let t = self.compile_expr(&args[1])?;
                self.coerce(t, vt)?;
                let vl = self.add_local(vt);
                self.push(LocalSet(vl));
                self.push(LocalGet(h));
                self.push(LocalGet(kl));
                self.call_host(&format!("map_contains_{}", ks))?;
                let bt = vt
                    .val_type()
                    .map(BlockType::Result)
                    .unwrap_or(BlockType::Empty);
                self.labels.push(CtrlLabel::Block);
                self.push(If(bt));
                self.push(LocalGet(h));
                self.push(LocalGet(kl));
                self.call_host(&format!("map_get_{}_{}", ks, val.suffix()))?;
                self.push(Else);
                self.push(LocalGet(h));
                self.push(LocalGet(kl));
                self.emit_boxed_parts(vl, val);
                self.call_host(&format!("map_put_{}", ks))?;
                self.push(LocalGet(vl));
                self.push(End);
                self.labels.pop();
                Ok(vt)
            }
            "equalRange" => {
                self.compile_expr(obj)?;
                let h = self.add_local(WTy::Handle);
                self.push(LocalSet(h));
                self.compile_map_key(&args[0], key)?;
                let kt = match key {
                    DType::I32 | DType::I64 => WTy::I64,
                    DType::F64 => WTy::F64,
                    DType::Bool => WTy::Bool,
                    _ => WTy::Str,
                };
                let kl = self.add_local(kt);
                self.push(LocalSet(kl));
                self.call_host("list_new")?;
                let out = self.add_local(WTy::Handle);
                self.push(LocalSet(out));
                self.push(LocalGet(h));
                self.push(LocalGet(kl));
                self.call_host(&format!("map_contains_{}", ks))?;
                self.labels.push(CtrlLabel::Block);
                self.push(If(BlockType::Empty));
                self.push(LocalGet(out));
                self.push(LocalGet(h));
                self.push(LocalGet(kl));
                self.call_host(&format!("map_get_{}_{}", ks, val.suffix()))?;
                self.emit_boxed_from_top(val);
                self.call_host("list_add")?;
                self.push(End);
                self.labels.pop();
                self.push(LocalGet(out));
                Ok(WTy::Handle)
            }
            "forEach" => self.compile_map_for_each(obj, args, key, val),
            _ => Err(format!("wasm: unsupported HashMap method '{}'", method)),
        }
    }

    /// Lower `HashMap.forEach`: walk the key list, fetch each value and call
    /// the two-parameter closure `(key, value)`.
    fn compile_map_for_each(
        &mut self,
        obj: &Expr,
        args: &[Expr],
        key: &DType,
        val: &DType,
    ) -> Result<WTy, String> {
        let (params, ret) = match args.first().map(|a| self.dtype_of(a)) {
            Some(DType::ClosureT(p, r)) => (p, r),
            _ => return Err("wasm: HashMap.forEach requires a closure argument".to_string()),
        };
        if params.len() != 2 {
            return Err("wasm: HashMap.forEach closure expects 2 parameters".to_string());
        }
        self.compile_expr(obj)?;
        let h = self.add_local(WTy::Handle);
        self.push(LocalSet(h));
        self.compile_expr(&args[0])?;
        let cl = self.add_local(WTy::Handle);
        self.push(LocalSet(cl));

        self.push(LocalGet(h));
        self.call_host("map_keys")?;
        let keys = self.add_local(WTy::Handle);
        self.push(LocalSet(keys));
        self.push(LocalGet(keys));
        self.call_host("list_size")?;
        let n = self.add_local(WTy::I64);
        self.push(LocalSet(n));
        let i = self.add_local(WTy::I64);
        self.i64c(0);
        self.push(LocalSet(i));

        let exit = self.labels.len() as u32;
        self.labels.push(CtrlLabel::Block);
        self.push(Block(BlockType::Empty));
        let head = self.labels.len() as u32;
        self.labels.push(CtrlLabel::LoopHead);
        self.push(Loop(BlockType::Empty));
        self.loops.push(LoopCtx {
            exit_label: exit,
            head_label: head,
        });

        self.push(LocalGet(i));
        self.push(LocalGet(n));
        self.push(I64GeS);
        let d = self.label_depth(exit);
        self.push(BrIf(d));

        self.bind_list_element(keys, key, i, "__map_k")?;
        let (kl, _) = *self.local_map.get("__map_k").unwrap();
        self.push(LocalGet(h));
        self.push(LocalGet(kl));
        self.call_host(&format!("map_get_{}_{}", map_key_kind(key), val.suffix()))?;
        let vt = val.wty();
        let vl = self.add_local(if vt == WTy::Unknown { WTy::I64 } else { vt });
        self.push(LocalSet(vl));
        self.local_map.insert("__map_v".to_string(), (vl, vt));
        self.local_dtypes.insert("__map_v".to_string(), val.clone());

        let span = crate::ast::Span::unknown();
        let call_args = vec![
            Expr::Identifier("__map_k".to_string(), span),
            Expr::Identifier("__map_v".to_string(), span),
        ];
        self.emit_indirect_closure_call_at(cl, &params, &ret, &call_args)?;
        if ret.wty() != WTy::Void && ret.wty() != WTy::Unknown {
            self.push(Drop);
        }

        self.push(LocalGet(i));
        self.i64c(1);
        self.push(I64Add);
        self.push(LocalSet(i));
        self.br_to(head);
        self.push(End);
        self.push(End);
        self.labels.pop();
        self.labels.pop();
        self.loops.pop();
        Ok(WTy::Void)
    }

    fn compile_result_call(
        &mut self,
        obj: &Expr,
        method: &str,
        args: &[Expr],
        ok: &DType,
    ) -> Result<WTy, String> {
        let _ = args;
        match method {
            "unwrap" => {
                self.compile_expr(obj)?;
                self.call_host(&format!("result_unwrap_{}", ok.suffix()))?;
                Ok(ok.wty())
            }
            "isOk" => {
                self.compile_expr(obj)?;
                self.call_host("result_is_ok")?;
                Ok(WTy::Bool)
            }
            "isErr" => {
                self.compile_expr(obj)?;
                self.call_host("result_is_ok")?;
                self.push(I32Eqz);
                Ok(WTy::Bool)
            }
            "unwrapOr" => {
                if args.is_empty() {
                    return Err("wasm: Result.unwrapOr expects a default value".to_string());
                }
                self.compile_expr(obj)?;
                let h = self.add_local(WTy::Handle);
                self.push(LocalSet(h));
                self.push(LocalGet(h));
                self.call_host("result_is_ok")?;
                let rt = ok.wty();
                // The VM evaluates the default argument eagerly, before the call.
                let t = self.compile_expr(&args[0])?;
                self.coerce(t, rt)?;
                let dflt = self.add_local(rt);
                self.push(LocalSet(dflt));
                let bt = rt
                    .val_type()
                    .map(BlockType::Result)
                    .unwrap_or(BlockType::Empty);
                self.labels.push(CtrlLabel::Block);
                self.push(If(bt));
                self.push(LocalGet(h));
                self.call_host(&format!("result_unwrap_{}", ok.suffix()))?;
                self.push(Else);
                self.push(LocalGet(dflt));
                self.push(End);
                self.labels.pop();
                Ok(rt)
            }
            _ => Err(format!("wasm: unsupported Result method '{}'", method)),
        }
    }

    fn compile_index_expr(&mut self, e: &Expr) -> Result<(), String> {
        let t = self.compile_expr(e)?;
        self.coerce(t, WTy::I64)
    }

    fn compile_map_key(&mut self, e: &Expr, key: &DType) -> Result<(), String> {
        let mut t = self.compile_expr(e)?;
        if key == &DType::Char && t == WTy::Char {
            self.call_host("to_string_char")?;
            t = WTy::Str;
        }
        match key {
            DType::I32 | DType::I64 => self.coerce(t, WTy::I64),
            DType::F64 => self.coerce(t, WTy::F64),
            DType::Bool => self.coerce(t, WTy::Bool),
            _ => self.coerce(t, WTy::Str),
        }
    }

    /// Compile `Ok(expr)` / `Err(expr)` and enum-variant constructor calls.
    pub(crate) fn compile_tagged_call(
        &mut self,
        name: &str,
        args: &[Expr],
    ) -> Option<Result<WTy, String>> {
        if name == "Ok" || name == "Err" {
            return Some((|| {
                self.i32c(if name == "Ok" { 1 } else { 0 });
                if args.is_empty() {
                    self.i32c(0);
                    self.i64c(0);
                    self.f64c(0.0);
                    self.i32c(0);
                } else {
                    self.push_boxed_value(&args[0])?;
                }
                self.call_host("result_new")?;
                Ok(WTy::Handle)
            })());
        }
        if let Some(ename) = self.variant_enum.get(name).cloned() {
            return Some((|| {
                let noff = self.intern_string(&ename);
                let voff = self.intern_string(name);
                self.i32c(noff);
                self.i32c(voff);
                self.i64c(args.len() as i64);
                self.call_host("enum_new")?;
                let h = self.add_local(WTy::Handle);
                self.push(LocalSet(h));
                for (i, a) in args.iter().enumerate() {
                    self.push(LocalGet(h));
                    self.i64c(i as i64);
                    self.push_boxed_value(a)?;
                    self.call_host("enum_set")?;
                }
                self.push(LocalGet(h));
                Ok(WTy::Handle)
            })());
        }
        None
    }

    /// Compile tuple construction.
    pub(crate) fn compile_tuple(&mut self, elems: &[Expr]) -> Result<WTy, String> {
        self.i64c(elems.len() as i64);
        self.call_host("tuple_new")?;
        let h = self.add_local(WTy::Handle);
        self.push(LocalSet(h));
        for (i, e) in elems.iter().enumerate() {
            self.push(LocalGet(h));
            self.i64c(i as i64);
            self.push_boxed_value(e)?;
            self.call_host("tuple_set")?;
        }
        self.push(LocalGet(h));
        Ok(WTy::Handle)
    }

    /// Compile indexing into a list, map or tuple.
    pub(crate) fn compile_index(&mut self, obj: &Expr, idx: &Expr) -> Result<WTy, String> {
        let dt = self.dtype_of(obj);
        let elem = match &dt {
            DType::List(e) | DType::Map(_, e) => Some(e.as_ref().clone()),
            DType::Tuple(elems) => {
                let literal = match idx {
                    Expr::Literal(Literal::Int(n), _) if *n >= 0 => Some(*n as usize),
                    _ => None,
                };
                match literal {
                    Some(i) if i < elems.len() => Some(elems[i].clone()),
                    Some(i) => {
                        return Err(format!("wasm: tuple index {} out of bounds", i));
                    }
                    None if elems.iter().all(|e| e == &elems[0]) => {
                        Some(elems.first().cloned().unwrap_or(DType::I64))
                    }
                    None => {
                        return Err(
                            "wasm: dynamic tuple index requires homogeneous element types".to_string(),
                        )
                    }
                }
            }
            _ => return Err("wasm: index requires a collection or tuple".to_string()),
        };
        let suffix = elem.as_ref().map(|e| e.suffix()).unwrap_or("i64");
        self.compile_expr(obj)?;
        match &dt {
            DType::Map(k, _) => self.compile_map_key(idx, k)?,
            _ => self.compile_index_expr(idx)?,
        }
        let host = match dt {
            DType::List(_) => format!("list_get_{}", suffix),
            DType::Tuple(_) => format!("tuple_get_{}", suffix),
            DType::Map(_, _) => {
                let ks = map_key_kind(match &dt {
                    DType::Map(k, _) => k,
                    _ => unreachable!(),
                });
                format!("map_get_{}_{}", ks, suffix)
            }
            _ => unreachable!(),
        };
        self.call_host(&host)?;
        Ok(elem.map(|e| e.wty()).unwrap_or(WTy::I64))
    }

    /// Compile `xs[i] = v` for lists and maps.
    pub(crate) fn compile_index_assign(
        &mut self,
        obj: &Expr,
        idx: &Expr,
        value: &Expr,
    ) -> Result<WTy, String> {
        match self.dtype_of(obj) {
            DType::List(_) => {
                self.compile_expr(obj)?;
                self.compile_index_expr(idx)?;
                self.push_boxed_value(value)?;
                self.call_host("list_set")?;
                Ok(WTy::Void)
            }
            DType::Map(k, _) => {
                self.compile_expr(obj)?;
                self.compile_map_key(idx, &k)?;
                self.push_boxed_value(value)?;
                self.call_host(&format!("map_put_{}", map_key_kind(&k)))?;
                Ok(WTy::Void)
            }
            _ => Err("wasm: index assignment requires a list or map".to_string()),
        }
    }

    /// WebAssembly type a Titrate primitive name lowers to, if any.
    fn primitive_wty(name: &str) -> Option<WTy> {
        match name {
            "bool" => Some(WTy::Bool),
            "char" => Some(WTy::Char),
            "string" | "String" => Some(WTy::Str),
            "double" | "float" | "half" | "quad" => Some(WTy::F64),
            "int" | "long" | "byte" | "short" | "vast" | "uvast" | "size" | "u8" | "u16"
            | "u32" | "u64" => Some(WTy::I64),
            _ => None,
        }
    }

    /// Compile the logical-type check `value is Type`.
    ///
    /// Mirrors the bytecode VM's `TYPE_CHECK`/`INSTANCE_OF`: a primitive target
    /// only matches a value already represented as that primitive, and an
    /// object target only matches a handle. A value that is statically a
    /// primitive can never be an object at runtime, so the check is decided
    /// statically instead of assuming the operand is a handle.
    pub(crate) fn compile_is(&mut self, expr: &Expr, typ: &crate::ast::Type) -> Result<WTy, String> {
        let from = self.compile_expr(expr)?;
        let name = typ.name().to_string();
        if let Some(prim) = Self::primitive_wty(&name) {
            if from != WTy::Void {
                self.push(Drop);
            }
            self.i32c(if from == prim { 1 } else { 0 });
            return Ok(WTy::Bool);
        }
        if from != WTy::Handle {
            if from != WTy::Void {
                self.push(Drop);
            }
            self.i32c(0);
            return Ok(WTy::Bool);
        }
        let h = self.add_local(WTy::Handle);
        self.push(LocalSet(h));
        if self.iface_impls.contains_key(&name) {
            // Interface markers are set at construction (`set_vtbl_fields`).
            // The bytecode VM does not model interface implementation in
            // INSTANCE_OF (it degrades to class-name matching and reports
            // false here); that VM limitation is recorded rather than
            // reproduced, since the interface declaration is the intent.
            let off = self.intern_string(&format!("__iface_{}", name));
            self.push(LocalGet(h));
            self.i32c(off);
            self.call_host("field_get_bool")?;
        } else {
            self.push(LocalGet(h));
            let off = self.intern_string(&name);
            self.i32c(off);
            self.call_host("class_is")?;
        }
        Ok(WTy::Bool)
    }

    /// Store dispatch slots on a freshly constructed object handle, which is
    /// expected on top of the stack. Leaves the handle on the stack.
    pub(crate) fn set_vtbl_fields(&mut self, class: &str) -> Result<(), String> {
        let slots: Vec<(String, u32)> = self
            .method_slots
            .iter()
            .filter(|((c, _), _)| c == class)
            .map(|((_, key), slot)| (key.vtbl_field(), *slot))
            .collect();
        let implements_iface = self
            .iface_impls
            .values()
            .any(|v| v.iter().any(|c| c == class));
        if slots.is_empty() && !implements_iface {
            return Ok(());
        }
        let h = self.add_local(WTy::Handle);
        self.push(LocalSet(h));
        for (field, slot) in slots {
            let off = self.intern_string(&field);
            self.push(LocalGet(h));
            self.i32c(off);
            self.i64c(slot as i64);
            self.call_host("field_set_i64")?;
        }
        let ifaces: Vec<String> = self.iface_impls.keys().cloned().collect();
        for iface in ifaces {
            if self.iface_impls[&iface].iter().any(|c| c == class) {
                let off = self.intern_string(&format!("__iface_{}", iface));
                self.push(LocalGet(h));
                self.i32c(off);
                self.i32c(1);
                self.call_host("field_set_bool")?;
            }
        }
        self.push(LocalGet(h));
        Ok(())
    }

    fn closure_sig(key: &[WTy], ret: WTy) -> String {
        format!("{:?}|{:?}", key, ret)
    }

    /// Pre-pass: register every closure literal so generated functions and
    /// dispatch tables are known before the function/element sections are
    /// emitted.
    pub(crate) fn collect_closures(&mut self) {
        use crate::ast::{ClassMember, Declaration};
        let decls = self.program.declarations.clone();
        let mut types = HashMap::new();
        for d in &decls {
            match d {
                Declaration::Function(f) => {
                    types.clear();
                    for p in &f.params {
                        types.insert(p.name.clone(), self.dtype_of_type(&p.typ));
                    }
                    self.scan_block(&f.body, &mut types);
                }
                Declaration::Class(c) => {
                    for m in &c.members {
                        if let ClassMember::Method(md) | ClassMember::Constructor(md) = m {
                            let mut t = HashMap::new();
                            for p in &md.params {
                                t.insert(p.name.clone(), self.dtype_of_type(&p.typ));
                            }
                            self.scan_block(&md.body, &mut t);
                        }
                    }
                }
                Declaration::Interface(i) => {
                    for m in &i.methods {
                        if let Some(b) = &m.body {
                            self.scan_block(b, &mut HashMap::new());
                        }
                    }
                }
                Declaration::VarDecl(v) | Declaration::ConstDecl(v) => {
                    if let Some(e) = &v.init {
                        self.scan_expr(e, &mut types);
                    }
                }
                _ => {}
            }
        }
    }

    fn scan_block(&mut self, block: &[Stmt], types: &mut HashMap<String, DType>) {
        for s in block {
            self.scan_stmt(s, types);
        }
    }

    fn scan_stmt(&mut self, s: &Stmt, types: &mut HashMap<String, DType>) {
        use crate::ast::Stmt;
        match s {
            Stmt::Expr(e) | Stmt::Throw(e, _) => self.scan_expr(e, types),
            Stmt::VarDecl(v) | Stmt::ConstDecl(v) => {
                if let Some(e) = &v.init {
                    self.scan_expr(e, types);
                }
                let dt = v
                    .typ
                    .as_ref()
                    .map(|t| self.dtype_of_type(t))
                    .or_else(|| v.init.as_ref().map(|e| self.dtype_of(e)))
                    .unwrap_or(DType::I64);
                types.insert(v.name.clone(), dt);
            }
            Stmt::Block(b) => self.scan_block(b, types),
            Stmt::If(i) => {
                self.scan_expr(&i.condition, types);
                self.scan_block(&i.then_branch, types);
                if let Some(e) = &i.else_branch {
                    self.scan_block(e, types);
                }
            }
            Stmt::While(w) => {
                self.scan_expr(&w.condition, types);
                self.scan_block(&w.body, types);
            }
            Stmt::DoWhile(d) => {
                self.scan_expr(&d.condition, types);
                self.scan_block(&d.body, types);
            }
            Stmt::For(f) => {
                self.scan_expr(&f.iterable, types);
                self.scan_block(&f.body, types);
            }
            Stmt::CFor(c) => {
                if let Some(i) = &c.init {
                    self.scan_stmt(i, types);
                }
                if let Some(x) = &c.condition {
                    self.scan_expr(x, types);
                }
                if let Some(x) = &c.increment {
                    self.scan_expr(x, types);
                }
                self.scan_block(&c.body, types);
            }
            Stmt::Return(Some(e)) => self.scan_expr(e, types),
            Stmt::Switch(sw) => {
                self.scan_expr(&sw.expr, types);
                for c in &sw.cases {
                    self.scan_block(&c.body, types);
                }
                if let Some(d) = &sw.default {
                    self.scan_block(d, types);
                }
            }
            Stmt::TryCatch {
                try_block, catch_block, ..
            } => {
                self.scan_block(try_block, types);
                self.scan_block(catch_block, types);
            }
            Stmt::TupleDestructure { expr, .. } => self.scan_expr(expr, types),
            Stmt::WhileLet(w) => {
                self.scan_expr(&w.expr, types);
                self.scan_block(&w.body, types);
            }
            Stmt::With(w) => {
                self.scan_expr(&w.resource_expr, types);
                self.scan_block(&w.body, types);
            }
            _ => {}
        }
    }

    fn scan_expr(&mut self, e: &Expr, types: &mut HashMap<String, DType>) {
        use crate::ast::Literal;
        match e {
            Expr::Literal(Literal::String(_), _) => {}
            Expr::Binary(a, _, b, _) => {
                self.scan_expr(a, types);
                self.scan_expr(b, types);
            }
            Expr::Unary(_, a, _) | Expr::Cast(a, _, _) | Expr::Is(a, _, _) => self.scan_expr(a, types),
            Expr::Call(c, args, ..) => {
                self.scan_expr(c, types);
                for a in args {
                    self.scan_expr(a, types);
                }
            }
            Expr::StaticCall { args, .. } | Expr::New(_, args, _) => {
                for a in args {
                    self.scan_expr(a, types);
                }
            }
            Expr::Assign(a, b, _) => {
                self.scan_expr(a, types);
                self.scan_expr(b, types);
            }
            Expr::Ternary {
                condition,
                then_expr,
                else_expr,
                ..
            } => {
                self.scan_expr(condition, types);
                self.scan_expr(then_expr, types);
                self.scan_expr(else_expr, types);
            }
            Expr::Index(o, i, _) => {
                self.scan_expr(o, types);
                self.scan_expr(i, types);
            }
            Expr::MemberAccess(o, _, _) => self.scan_expr(o, types),
            Expr::Tuple(xs, _) => {
                for x in xs {
                    self.scan_expr(x, types);
                }
            }
            Expr::ErrorPropagation(x, _) => self.scan_expr(x, types),
            Expr::Closure {
                params,
                return_type,
                body,
                expr,
                captured_vars,
                span,
            } => {
                for x in body {
                    self.scan_stmt(x, types);
                }
                if let Some(x) = expr {
                    self.scan_expr(x, types);
                }
                let parts = ClosureParts {
                    params: params.clone(),
                    return_type: return_type.clone(),
                    body: body.clone(),
                    expr: expr.clone(),
                    captured: captured_vars.clone(),
                };
                self.register_closure(&parts, types, *span);
            }
            _ => {}
        }
    }

    fn register_closure(
        &mut self,
        parts: &ClosureParts,
        types: &HashMap<String, DType>,
        span: crate::ast::Span,
    ) {
        use super::{GenFn, Param};
        let ClosureParts { params, return_type, body, expr, captured } = parts;
        let mut ptypes: Vec<WTy> = Vec::new();
        let mut plist: Vec<Param> = Vec::new();
        plist.push(Param {
            name: "__env".to_string(),
            typ: crate::ast::Type::simple("Handle"),
        });
        for (n, t) in params {
            ptypes.push(self.dtype_of_type(t).wty());
            plist.push(Param { name: n.clone(), typ: t.clone() });
        }
        let ret = self.dtype_of_type(return_type).wty();
        let key = Self::closure_sig(&ptypes, ret);
        let (table, type_idx) = if let Some(&v) = self.closure_tables.get(&key) {
            v
        } else {
            let t = self.next_table;
            self.next_table += 1;
            self.table_elems.insert(t, Vec::new());
            let v = (t, 0u32);
            self.closure_tables.insert(key.clone(), v);
            v
        };
        let mut fn_body: Vec<Stmt> = body.to_vec();
        if let Some(e) = expr {
            fn_body.push(Stmt::Return(Some((**e).clone())));
        }
        let name = format!("$closure_{}", self.closure_counter);
        self.closure_counter += 1;
        let captures: Vec<(String, DType)> = captured
            .iter()
            .map(|n| (n.clone(), types.get(n).cloned().unwrap_or(DType::Unknown)))
            .collect();
        let func_idx = super::IMPORT_COUNT + self.func_order.len() as u32 + self.gen_funcs.len() as u32;
        self.functions.insert(
            name.clone(),
            super::FuncInfo {
                params: {
                    let mut v = vec![WTy::Handle];
                    v.extend(ptypes.iter().copied());
                    v
                },
                ret,
                ret_dtype: self.dtype_of_type(return_type),
                func_idx,
                handle_ret: false,
            },
        );
        self.gen_funcs.push(GenFn {
            name,
            params: plist,
            return_type: Some(return_type.clone()),
            body: fn_body,
            handle_ret: false,
            this_class: None,
            captures: captures.clone(),
        });
        let elems = self.table_elems.get_mut(&table).unwrap();
        let slot = elems.len() as u32;
        elems.push(func_idx);
        if type_idx == 0 {
            self.closure_tables.insert(key, (table, func_idx));
        }
        self.closure_meta.insert(
            (span.line, span.column),
            ClosureMeta { slot, captures },
        );
    }

    /// Emit the host object creation for a previously registered closure.
    pub(crate) fn compile_closure(
        &mut self,
        span: crate::ast::Span,
        captured: &[String],
    ) -> Result<WTy, String> {
        let meta = self
            .closure_meta
            .get(&(span.line, span.column))
            .cloned()
            .ok_or_else(|| "wasm: closure was not registered".to_string())?;
        let _ = captured;
        self.i64c(meta.slot as i64);
        self.call_host("closure_new")?;
        let cl = self.add_local(WTy::Handle);
        self.push(LocalSet(cl));
        for (n, _) in &meta.captures {
            // The analyzer sometimes reports module qualifiers (for example
            // `io`) as closure captures; those are not local values.
            if self.lookup_local(n).is_none() && is_module_ident(n) {
                continue;
            }
            let (idx, wty) = self
                .lookup_local(n)
                .ok_or_else(|| format!("wasm: cannot capture unknown variable '{}'", n))?;
            let off = self.intern_string(&format!("__cap_{}", n));
            self.push(LocalGet(cl));
            self.i32c(off);
            self.push(LocalGet(idx));
            self.call_host(setter_for(wty))?;
        }
        self.push(LocalGet(cl));
        Ok(WTy::Handle)
    }

    /// Indirect call through a closure value.
    pub(crate) fn compile_closure_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        ptypes: &[DType],
        ret: &DType,
    ) -> Result<WTy, String> {
        self.compile_expr(callee)?;
        let cl = self.add_local(WTy::Handle);
        self.push(LocalSet(cl));
        self.emit_indirect_closure_call_at(cl, ptypes, ret, args)?;
        Ok(ret.wty())
    }

    /// Emit a `call_indirect` to the closure handle stored in `cl_local`,
    /// passing `__env` followed by the compiled argument expressions.
    pub(crate) fn emit_indirect_closure_call_at(
        &mut self,
        cl_local: u32,
        ptypes: &[DType],
        ret: &DType,
        args: &[Expr],
    ) -> Result<(), String> {
        use wasm_encoder::Instruction::CallIndirect;
        let wtypes: Vec<WTy> = ptypes.iter().map(|d| d.wty()).collect();
        let key = Self::closure_sig(&wtypes, ret.wty());
        let (table, type_idx) = *self
            .closure_tables
            .get(&key)
            .ok_or_else(|| format!("wasm: unknown closure signature '{}'", key))?;
        if args.len() != ptypes.len() {
            return Err(format!(
                "wasm: closure expects {} args, got {}",
                ptypes.len(),
                args.len()
            ));
        }
        self.push(LocalGet(cl_local));
        for (a, p) in args.iter().zip(ptypes) {
            let from = self.compile_expr(a)?;
            self.coerce(from, p.wty())?;
        }
        let code_off = self.intern_string("__code");
        self.push(LocalGet(cl_local));
        self.i32c(code_off);
        self.call_host("field_get_i64")?;
        self.push(I32WrapI64);
        self.push(CallIndirect {
            type_index: type_idx,
            table_index: table,
        });
        Ok(())
    }

    /// After a checked integer division host call, take the error path when
    /// the divisor was zero: branch to the enclosing `try` handler, or trap
    /// when there is none (the VM aborts in that case too). The host has
    /// already stored the VM's message in the error cell.
    pub(crate) fn emit_division_check(&mut self) -> Result<(), String> {
        use wasm_encoder::{BlockType, Instruction::*};
        self.call_host("div_flag")?;
        self.labels.push(CtrlLabel::Block);
        self.push(If(BlockType::Empty));
        match self.current_error_label {
            Some(label) => self.br_to(label),
            None => self.push(Unreachable),
        }
        self.push(End);
        self.labels.pop();
        Ok(())
    }

    /// Lower `throw expr` as "store error value, branch to nearest try exit".
    pub(crate) fn compile_throw(&mut self, e: &Expr) -> Result<(), String> {
        let label = self
            .current_error_label
            .ok_or_else(|| "wasm: throw outside try/catch".to_string())?;
        self.push_boxed_value(e)?;
        self.call_host("err_set")?;
        self.br_to(label);
        Ok(())
    }

    /// Lower try/catch with a host-side error cell.
    pub(crate) fn compile_try_catch(
        &mut self,
        try_block: &[Stmt],
        catch_var: &str,
        catch_var_type: Option<&crate::ast::Type>,
        catch_block: &[Stmt],
    ) -> Result<(), String> {
        use wasm_encoder::BlockType;
        self.call_host("err_clear")?;
        let after = self.labels.len() as u32;
        self.labels.push(CtrlLabel::Block);
        self.push(Block(BlockType::Empty));

        let try_label = self.labels.len() as u32;
        self.labels.push(CtrlLabel::Block);
        self.push(Block(BlockType::Empty));
        let saved = self.current_error_label;
        self.current_error_label = Some(try_label);
        self.compile_block(try_block)?;
        self.current_error_label = saved;
        self.push(End);
        self.labels.pop();

        self.call_host("err_flag")?;
        self.push(I32Eqz);
        let d = self.label_depth(after);
        self.push(BrIf(d));

        let cdt = catch_var_type
            .map(|t| self.dtype_of_type(t))
            .unwrap_or(DType::Str);
        self.call_host(&format!("err_get_{}", cdt.suffix()))?;
        let ty = cdt.wty();
        let idx = self.add_local(if ty == WTy::Unknown { WTy::I64 } else { ty });
        self.push(LocalSet(idx));
        self.push_scope();
        self.local_map.insert(catch_var.to_string(), (idx, ty));
        self.local_dtypes.insert(catch_var.to_string(), cdt);
        self.compile_block(catch_block)?;
        self.pop_scope();

        self.push(End);
        self.labels.pop();
        Ok(())
    }

    /// Lower the `?` operator: unwrap `Ok`, return the `Err` from this function.
    pub(crate) fn compile_error_propagation(&mut self, inner: &Expr) -> Result<WTy, String> {
        use wasm_encoder::BlockType;
        let dt = self.dtype_of(inner);
        let (ok, is_result) = match &dt {
            DType::ResultT(ok, _) => ((**ok).clone(), true),
            _ => (DType::Unknown, false),
        };
        if !is_result || self.current_ret != WTy::Handle {
            return Err("wasm: '?' requires a Result-valued expression in a Result-returning function".to_string());
        }
        self.compile_expr(inner)?;
        let h = self.add_local(WTy::Handle);
        self.push(LocalSet(h));
        self.push(LocalGet(h));
        self.call_host("result_is_ok")?;
        let bt = if ok == DType::Void {
            BlockType::Empty
        } else {
            match ok.wty().val_type() {
                Some(v) => BlockType::Result(v),
                None => {
                    return Err(format!(
                        "wasm: '?' cannot carry an unknown Result payload type ({:?})",
                        ok
                    ))
                }
            }
        };
        self.labels.push(CtrlLabel::Block);
        self.push(If(bt));
        if ok != DType::Void {
            self.push(LocalGet(h));
            self.call_host(&format!("result_unwrap_{}", ok.suffix()))?;
        }
        self.push(Else);
        self.push(LocalGet(h));
        self.push(Return);
        self.push(End);
        self.labels.pop();
        Ok(ok.wty())
    }

    /// Lower `for (item in collection)` to an indexed WASM loop.
    pub(crate) fn compile_for_in(&mut self, f: &ForStmt) -> Result<(), String> {
        // `for (i in a..b)` / `a..=b` counts instead of indexing a collection.
        let range = match &f.iterable {
            Expr::Range(start, end, _) => Some((start.as_ref(), end.as_ref(), false)),
            Expr::RangeInclusive(start, end, _) => Some((start.as_ref(), end.as_ref(), true)),
            _ => None,
        };
        if let Some((start, end, inclusive)) = range {
            return self.compile_for_range(f, start, end, inclusive);
        }
        let dt = self.dtype_of(&f.iterable);
        let (elem, source) = match &dt {
            DType::List(e) => ((**e).clone(), None),
            DType::Map(k, _) => ((**k).clone(), Some("map_keys")),
            DType::Str => (DType::Str, None),
            _ => return Err("wasm: for-in requires a collection or string".to_string()),
        };
        let ht = if source.is_some() { WTy::Handle } else { dt.wty() };
        self.compile_expr(&f.iterable)?;
        if source.is_some() {
            self.call_host("map_keys")?;
        }
        let h = self.add_local(ht);
        self.push(LocalSet(h));

        if dt == DType::Str {
            self.push(LocalGet(h));
            self.call_host("str_len")?;
            self.push(I64ExtendI32U);
        } else {
            self.push(LocalGet(h));
            self.call_host("list_size")?;
        }
        let n = self.add_local(WTy::I64);
        self.push(LocalSet(n));
        let i = self.add_local(WTy::I64);
        self.i64c(0);
        self.push(LocalSet(i));

        let exit = self.labels.len() as u32;
        self.labels.push(CtrlLabel::Block);
        self.push(Block(BlockType::Empty));
        let head = self.labels.len() as u32;
        self.labels.push(CtrlLabel::LoopHead);
        self.push(Loop(BlockType::Empty));
        self.loops.push(LoopCtx {
            exit_label: exit,
            head_label: head,
        });

        self.push(LocalGet(i));
        self.push(LocalGet(n));
        self.push(I64GeS);
        let d = self.label_depth(exit);
        self.push(BrIf(d));

        let elem_ty = elem.wty();
        let elem_idx = h;
        if dt == DType::Str {
            self.push(LocalGet(elem_idx));
            self.push(LocalGet(i));
            self.push(I32WrapI64);
            self.call_host("str_char_at")?;
        } else {
            self.push(LocalGet(elem_idx));
            self.push(LocalGet(i));
            self.call_host(&format!("list_get_{}", elem.suffix()))?;
        }
        let elem_local = self.add_local(elem_ty);
        self.push(LocalSet(elem_local));

        self.push_scope();
        self.local_map
            .insert(f.var.clone(), (elem_local, elem_ty));
        self.local_dtypes.insert(f.var.clone(), elem.clone());
        self.compile_block(&f.body)?;
        self.pop_scope();

        self.push(LocalGet(i));
        self.i64c(1);
        self.push(I64Add);
        self.push(LocalSet(i));
        self.br_to(head);
        self.push(End);
        self.push(End);
        self.labels.pop();
        self.labels.pop();
        self.loops.pop();
        Ok(())
    }

    /// Lower `for (i in start..end)` and `start..=end` to a counting loop.
    fn compile_for_range(
        &mut self,
        f: &ForStmt,
        start: &Expr,
        end: &Expr,
        inclusive: bool,
    ) -> Result<(), String> {
        use wasm_encoder::BlockType;
        use wasm_encoder::Instruction::*;

        let st = self.compile_expr(start)?;
        self.coerce(st, WTy::I64)?;
        let cur = self.add_local(WTy::I64);
        self.push(LocalSet(cur));
        let et = self.compile_expr(end)?;
        self.coerce(et, WTy::I64)?;
        let limit = self.add_local(WTy::I64);
        self.push(LocalSet(limit));

        let exit = self.labels.len() as u32;
        self.labels.push(CtrlLabel::Block);
        self.push(Block(BlockType::Empty));
        let head = self.labels.len() as u32;
        self.labels.push(CtrlLabel::LoopHead);
        self.push(Loop(BlockType::Empty));
        self.loops.push(LoopCtx {
            exit_label: exit,
            head_label: head,
        });

        self.push(LocalGet(cur));
        self.push(LocalGet(limit));
        self.push(if inclusive { I64GtS } else { I64GeS });
        let d = self.label_depth(exit);
        self.push(BrIf(d));

        self.push_scope();
        let range_dt = if self.dtype_of(start) == DType::I64 || self.dtype_of(end) == DType::I64 {
            DType::I64
        } else {
            DType::I32
        };
        self.local_map.insert(f.var.clone(), (cur, WTy::I64));
        self.local_dtypes.insert(f.var.clone(), range_dt);
        self.compile_block(&f.body)?;
        self.pop_scope();

        self.push(LocalGet(cur));
        self.i64c(1);
        self.push(I64Add);
        self.push(LocalSet(cur));
        self.br_to(head);
        self.push(End);
        self.push(End);
        self.labels.pop();
        self.labels.pop();
        self.loops.pop();
        Ok(())
    }

    /// Lower tuple destructuring `let (a, b) = expr`.
    pub(crate) fn compile_tuple_destructure(
        &mut self,
        names: &[String],
        expr: &Expr,
    ) -> Result<(), String> {
        let dt = self.dtype_of(expr);
        let element_types: Vec<DType> = match &dt {
            DType::Tuple(ts) => ts.clone(),
            _ => vec![DType::Unknown; names.len()],
        };
        self.compile_expr(expr)?;
        let h = self.add_local(WTy::Handle);
        self.push(LocalSet(h));
        for (i, name) in names.iter().enumerate() {
            let edt = element_types.get(i).cloned().unwrap_or(DType::Unknown);
            let suffix = edt.suffix();
            self.push(LocalGet(h));
            self.i64c(i as i64);
            self.call_host(&format!("tuple_get_{}", suffix))?;
            let ty = edt.wty();
            let idx = self.add_local(if ty == WTy::Unknown { WTy::I64 } else { ty });
            self.push(LocalSet(idx));
            self.local_map.insert(name.clone(), (idx, ty));
            self.local_types.insert(name.clone(), crate::ast::Type::simple(""));
            self.local_dtypes.insert(name.clone(), edt);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    fn compile(src: &str) -> Result<Vec<u8>, String> {
        let tokens = crate::lexer::tokenize(src)?;
        let ast = crate::parser::parse(tokens)?;
        let typed = crate::analyzer::analyze(&ast).expect("analyze");
        crate::codegen::wasm::compile_to_wasm(&typed)
    }

    fn assert_valid(src: &str) {
        let bytes = compile(src).expect("compile to wasm");
        let engine = wasmi::Engine::default();
        wasmi::Module::new(&engine, &bytes).expect("valid wasm module");
    }

    /// `is` on a generic operand: the monomorphized `int` instantiation has a
    /// primitive physical type, so the class check must not be emitted as if
    /// the operand were a handle (which produced an invalid module).
    #[test]
    fn is_on_primitive_operand_is_decided_statically() {
        assert_valid(
            r#"
public class Foo { public int a; public fn init() { this.a = 1; } }
public fn check<T>(x: T): bool { return x is Foo; }
public fn main(): void {
    io::println(Boolean.toString(check<Foo>(new Foo())));
    io::println(Boolean.toString(check<int>(3)));
}
"#,
        );
    }

    /// `is` against a primitive target never assumes the operand is a handle.
    #[test]
    fn is_against_primitive_target_does_not_emit_invalid_module() {
        assert_valid(
            r#"
public fn main(): void {
    let x: int = 3;
    io::println(Boolean.toString(x is int));
    io::println(Boolean.toString(x is string));
}
"#,
        );
    }
}
