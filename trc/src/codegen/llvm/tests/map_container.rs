use super::compile_to_ir;

/// A container stored in a map is a by-value header copy. Mutating the
/// original local afterwards must write the updated header back into the map
/// entry, or `map.get(k)` keeps returning the stale copy (the VM shares the
/// reference).
#[test]
fn arraylist_in_hashmap_local_mutation_writes_back() {
    let ir = compile_to_ir(
        r#"
        public fn main(): void {
            let m: HashMap<int, ArrayList<int>> = new HashMap<int, ArrayList<int>>();
            let list: ArrayList<int> = new ArrayList<int>();
            m.put(0, list);
            list.add(5);
            let n: int = m.get(0).size();
        }
        "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("alias.map.val") && ir.contains("alias.key.val"),
        "map entry write-back missing:\n{}",
        ir
    );
    assert!(
        ir.contains("HashMap_put") && ir.contains("ArrayList_add"),
        "write-back must re-put the grown list:\n{}",
        ir
    );
}

/// The mirror case: a map stored as an ArrayList element is also a header
/// copy, so mutating the map local must write back into the element slot.
#[test]
fn hashmap_in_arraylist_local_mutation_writes_back() {
    let ir = compile_to_ir(
        r#"
        public fn main(): void {
            let list: ArrayList<HashMap<int, int>> = new ArrayList<HashMap<int, int>>();
            let m: HashMap<int, int> = new HashMap<int, int>();
            list.add(m);
            m.put(1, 5);
            let n: int = list.get(0).size();
        }
        "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("listalias.list") && ir.contains("listalias.idx"),
        "list element write-back missing:\n{}",
        ir
    );
}

/// Nested containers: a list inside a map inside a map. The innermost
/// mutation must cascade through both owning entries.
#[test]
fn nested_container_mutation_cascades_through_entries() {
    let ir = compile_to_ir(
        r#"
        public fn main(): void {
            let outer: HashMap<int, HashMap<int, ArrayList<int>>> =
                new HashMap<int, HashMap<int, ArrayList<int>>>();
            let inner: HashMap<int, ArrayList<int>> = new HashMap<int, ArrayList<int>>();
            let leaf: ArrayList<int> = new ArrayList<int>();
            outer.put(0, inner);
            inner.put(0, leaf);
            leaf.add(9);
            let n: int = outer.get(0).get(0).size();
        }
        "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("alias.map.val") && ir.contains("HashMap_put"),
        "nested write-back missing:\n{}",
        ir
    );
}

/// Reading a container element into a local snapshots it; mutations of that
/// local must still reach the owning map entry.
#[test]
fn container_read_into_local_tracks_owning_map_entry() {
    let ir = compile_to_ir(
        r#"
        public fn main(): void {
            let m: HashMap<int, ArrayList<int>> = new HashMap<int, ArrayList<int>>();
            let fresh: ArrayList<int> = new ArrayList<int>();
            m.put(0, fresh);
            let kids: ArrayList<int> = m.get(0);
            kids.add(1);
        }
        "#,
    )
    .expect("IR should succeed");
    assert!(
        ir.contains("alias.map.val") && ir.contains("alias.get.idx"),
        "get-into-local write-back missing:\n{}",
        ir
    );
}
