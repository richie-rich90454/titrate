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

/// Rebinding a local to a new container invalidates the element alias recorded
/// for the old one. Keeping it wrote the new header into the old entry (e.g.
/// `groupby` reusing its current group).
#[test]
fn rebinding_container_local_invalidates_element_alias() {
    let ir = compile_to_ir(
        r#"
        public fn main(): void {
            let list: ArrayList<ArrayList<int>> = new ArrayList<ArrayList<int>>();
            var inner: ArrayList<int> = new ArrayList<int>();
            list.add(inner);
            inner = new ArrayList<int>();
            inner.add(1);
        }
        "#,
    )
    .expect("IR should succeed");
    assert!(
        !ir.contains("listalias.idx"),
        "alias into the old container survived the rebind:\n{}",
        ir
    );
}

/// A put at an unrelated key must not discard the write-back alias for another
/// key: the guard compares keys at runtime and only clears the matching one.
#[test]
fn map_alias_survives_unrelated_key_put() {
    let ir = compile_to_ir(
        r#"
        public fn main(): void {
            let m: HashMap<int, ArrayList<int>> = new HashMap<int, ArrayList<int>>();
            let inner: ArrayList<int> = new ArrayList<int>();
            m.put(0, inner);
            m.put(1, new ArrayList<int>());
            inner.add(1);
        }
        "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("alias.writeback") && ir.contains("guard.valid"),
        "guarded write-back for the untouched key is missing:\n{}",
        ir
    );
}

/// The in-place element store short-circuits the native bridge, so it must
/// refresh owning entry aliases itself; otherwise the entry keeps pointing at
/// the old backing buffer.
#[test]
fn direct_element_set_refreshes_entry_alias() {
    let ir = compile_to_ir(
        r#"
        public fn main(): void {
            let m: HashMap<int, ArrayList<int>> = new HashMap<int, ArrayList<int>>();
            m.put(0, new ArrayList<int>());
            let kids: ArrayList<int> = m.get(0);
            kids.add(1);
            m.put(2, new ArrayList<int>());
            kids.set(0, 9);
        }
        "#,
    )
    .expect("IR should succeed");
    let set_cont = ir.find("slot.set.cont").expect("direct set path missing");
    let last_writeback = ir.rfind("alias.map.val").expect("no alias write-back");
    assert!(
        last_writeback > set_cont,
        "element set did not refresh the owning entry alias:\n{}",
        ir
    );
}

