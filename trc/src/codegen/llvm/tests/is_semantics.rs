use super::compile_program_to_ir;

/// Return the body of the first function whose definition line contains `name`.
fn function_ir(ir: &str, name: &str) -> String {
    let marker = format!("@{}(", name);
    let at = ir
        .lines()
        .position(|l| l.starts_with("define ") && l.contains(&marker))
        .unwrap_or_else(|| panic!("function {} not found", name));
    let joined = ir.lines().skip(at).collect::<Vec<_>>().join("\n");
    let end = joined.find("\n}").map(|e| e + 2).unwrap_or(joined.len());
    joined[..end].to_string()
}

/// `is` against an interface matches when the runtime class implements it,
/// mirroring the VM's INSTANCE_OF, which consults the class's interface list.
#[test]
fn interface_is_matches_implementers() {
    let ir = compile_program_to_ir(
        r#"
        interface Animal { fn sound(): string; }
        class Dog implements Animal {
            public fn sound(): string { return "woof"; }
        }
        public fn main(): void {
            let d: Dog = new Dog();
            let a: Animal = d;
            io::println((d is Animal) ? "t" : "f");
            io::println((a is Animal) ? "t" : "f");
            io::println((d is Dog) ? "t" : "f");
        }
        "#,
    )
    .expect("interface is must compile");
    let main = function_ir(&ir, "main");
    // The interface check compares the object's vtable against the vtable of
    // every implementer, so Dog's vtable is in the match set.
    assert!(
        main.contains("is.cmp") && main.contains("@_vtable_Dog"),
        "interface membership must compare against the implementer's vtable:\n{}",
        main
    );
}

/// With no class implementing the interface, no value can be an instance, so
/// the check folds to false without a vtable comparison.
#[test]
fn interface_is_false_without_implementers() {
    let ir = compile_program_to_ir(
        r#"
        interface Animal { fn sound(): string; }
        class Rock { }
        public fn main(): void {
            let r: Rock = new Rock();
            io::println((r is Animal) ? "t" : "f");
        }
        "#,
    )
    .expect("interface is must compile");
    let main = function_ir(&ir, "main");
    assert!(
        !main.contains("is.cmp"),
        "no implementer means the check is statically false:\n{}",
        main
    );
}

/// `is` on a generic class must match every specialization of that class, like
/// the VM's name-prefix rule. Inside `Box__int_same`, `other is Box` used to
/// compare against `Box__string` (the first specialization compiled), so the
/// check returned false for a `Box<int>`.
#[test]
fn generic_is_matches_its_own_specialization() {
    let ir = compile_program_to_ir(
        r#"
        public class Box<T> {
            public T v;
            public fn init(v: T) { this.v = v; }
            public fn same(other: Box<T>): bool {
                if (!(other is Box)) { return false; }
                return true;
            }
        }
        public fn main(): void {
            let s: Box<string> = new Box<string>("x");
            let i: Box<int> = new Box<int>(1);
            io::println(i.same(i) ? "y" : "n");
        }
        "#,
    )
    .expect("generic is must compile");
    let same = function_ir(&ir, "Box__int_same");
    assert!(
        same.contains("@_vtable_Box__int"),
        "`other is Box` must match Box__int itself:\n{}",
        same
    );
}

/// A null stored in an `ArrayList<Variant>` must cross the slot as TV_NULL, so
/// it reads back as null instead of the boxed number 0.
#[test]
fn arraylist_variant_null_stores_the_null_tag() {
    let ir = compile_program_to_ir(
        r#"
        import tt::util::ArrayList;
        import tt::lang::Variant;
        public fn main(): void {
            let l: ArrayList<Variant> = new ArrayList<Variant>();
            l.add(null);
            let n: Variant = l.get(0);
            io::println((n == null) ? "y" : "n");
        }
        "#,
    )
    .expect("null Variant element must compile");
    assert!(
        ir.contains("store i32 1, ptr %slot.elem"),
        "null Variant element must be tagged TV_NULL:\n{}",
        ir
    );
}
