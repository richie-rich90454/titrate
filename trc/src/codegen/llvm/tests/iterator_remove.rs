use super::compile_program_to_ir;

/// Function definition fragment for `name`, up to its closing brace.
fn function_fragment<'a>(ir: &'a str, name: &str) -> &'a str {
    let needle = format!("@{}(", name);
    for seg in ir.split("\ndefine ") {
        let header_end = seg.find('\n').unwrap_or(seg.len());
        if seg[..header_end].contains(&needle) {
            let end = seg.find("\n}").unwrap_or(seg.len());
            return &seg[..end];
        }
    }
    panic!("function '{}' missing:\n{}", name, ir)
}

/// A class field holding a container is a by-value header copy. Mutating it
/// through a method must write the updated header back into the slot it was
/// constructed from, or the caller's list stays stale (the VM shares the
/// reference).
#[test]
fn class_list_field_mutation_writes_back_to_owner() {
    let ir = compile_program_to_ir(
        r#"
        public class Box {
            public ArrayList<int> xs;
            public fn init(l: ArrayList<int>) {
                this.xs = l;
            }
            public fn bump(): void {
                this.xs.add(1);
            }
        }
        public fn main(): void {
            let a: ArrayList<int> = new ArrayList<int>();
            let b: Box = new Box(a);
            b.bump();
        }
        "#,
    )
    .expect("IR should succeed");
    let ctor = function_fragment(&ir, "Box_new");
    assert!(
        ctor.contains("$owner$xs.store.gep"),
        "owner companion missing from the class layout:\n{}",
        ctor
    );
    assert!(
        !ctor.contains("store ptr null, ptr %$owner$xs.store.gep"),
        "a named local must be recorded as owner:\n{}",
        ctor
    );
    let bump = function_fragment(&ir, "Box_bump");
    assert!(
        bump.contains("field.owner.store"),
        "field mutation did not write back to the owner:\n{}",
        bump
    );
}

/// An iterator's list field aliases the caller's list: removing through the
/// iterator must shrink that list.
#[test]
fn arraylist_iterator_remove_writes_back() {
    let ir = compile_program_to_ir(
        r#"
        public class IntIt {
            public ArrayList<int> list;
            public fn init(l: ArrayList<int>) {
                this.list = l;
            }
            public fn dropFirst(): void {
                this.list.removeAt(0);
            }
        }
        public fn main(): void {
            let a: ArrayList<int> = new ArrayList<int>();
            a.add(1);
            a.add(2);
            let it: IntIt = new IntIt(a);
            it.dropFirst();
        }
        "#,
    )
    .expect("IR should succeed");
    let ctor = function_fragment(&ir, "IntIt_new");
    assert!(
        !ctor.contains("store ptr null, ptr %$owner$list.store.gep"),
        "iterator's list field must alias the caller's slot:\n{}",
        ctor
    );
    let drop = function_fragment(&ir, "IntIt_dropFirst");
    assert!(
        drop.contains("field.owner.store"),
        "iterator remove did not reach the owning list:\n{}",
        drop
    );
}

/// The same aliasing for a HashMap key iterator: the key list is a container
/// field of the iterator, so removing through it must update the key list.
#[test]
fn hashmap_key_iterator_remove_writes_back() {
    let ir = compile_program_to_ir(
        r#"
        public class StrIt {
            public ArrayList<string> list;
            public fn init(l: ArrayList<string>) {
                this.list = l;
            }
            public fn dropFirst(): void {
                this.list.removeAt(0);
            }
        }
        public fn main(): void {
            let m: HashMap<string, int> = new HashMap<string, int>();
            m.put("a", 1);
            let keys: ArrayList<string> = m.keys();
            let it: StrIt = new StrIt(keys);
            it.dropFirst();
        }
        "#,
    )
    .expect("IR should succeed");
    let ctor = function_fragment(&ir, "StrIt_new");
    assert!(
        !ctor.contains("store ptr null, ptr %$owner$list.store.gep"),
        "key list must be recorded as owner:\n{}",
        ctor
    );
    let drop = function_fragment(&ir, "StrIt_dropFirst");
    assert!(
        drop.contains("field.owner.store"),
        "key iterator remove did not reach the key list:\n{}",
        drop
    );
}
