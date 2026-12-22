use super::compile_to_ir;

/// An alias recorded inside a branch holds an index slot that only the branch
/// initializes. Mutating the source container on the sibling path must not
/// read that slot (it used to lower to a store into the list at a garbage
/// index, crashing the native binary).
#[test]
fn branch_alias_does_not_leak_into_sibling_path() {
    let ir = compile_to_ir(
        r#"
        public fn main(): void {
            let c: bool = true;
            let list: ArrayList<ArrayList<int>> = new ArrayList<ArrayList<int>>();
            let inner: ArrayList<int> = new ArrayList<int>();
            if (c) {
                list.add(inner);
            }
            inner.add(1);
        }
        "#,
    )
    .expect("IR should succeed");
    assert!(
        !ir.contains("listalias.idx"),
        "alias recorded in a branch leaked into the sibling path:\n{}",
        ir
    );
}

/// A `let` declared in a branch is only live there, so its element alias must
/// not reach code after the branch either.
#[test]
fn branch_local_get_alias_does_not_leak() {
    let ir = compile_to_ir(
        r#"
        public fn main(): void {
            let c: bool = true;
            let m: HashMap<int, ArrayList<int>> = new HashMap<int, ArrayList<int>>();
            let fresh: ArrayList<int> = new ArrayList<int>();
            m.put(0, fresh);
            if (c) {
                let kids: ArrayList<int> = m.get(0);
                kids.add(1);
            }
        }
        "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("alias.map.val"),
        "write-back inside the branch is still expected:\n{}",
        ir
    );
}

/// Aliases recorded in a loop body must be dropped at the back edge: the next
/// iteration would otherwise rewrite the element using a stale index.
#[test]
fn loop_body_alias_does_not_survive_the_loop() {
    let ir = compile_to_ir(
        r#"
        public fn main(): void {
            let list: ArrayList<ArrayList<int>> = new ArrayList<ArrayList<int>>();
            let inner: ArrayList<int> = new ArrayList<int>();
            var i: int = 0;
            while (i < 3) {
                list.add(inner);
                i = i + 1;
            }
            inner.add(1);
        }
        "#,
    )
    .expect("IR should succeed");
    assert!(
        !ir.contains("listalias.idx"),
        "alias recorded in a loop body survived the loop:\n{}",
        ir
    );
}

/// The same-block case must keep working: the alias is recorded and used
/// before the block ends.
#[test]
fn same_block_alias_still_writes_back() {
    let ir = compile_to_ir(
        r#"
        public fn main(): void {
            let list: ArrayList<ArrayList<int>> = new ArrayList<ArrayList<int>>();
            let inner: ArrayList<int> = new ArrayList<int>();
            list.add(inner);
            inner.add(1);
        }
        "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("listalias.idx"),
        "same-block write-back was lost:\n{}",
        ir
    );
}
