// Titrate Alpha 0.2 – bytecode virtual machine: value-graph memory model
// Precision in every step – richie-rich90454, 2026

//! Memory model of the VM value graph: reference-counted nodes and their cycles.
//!
//! The language's type system is ownership/regions, but the *runtime* value
//! graph is built from `Rc`/`RefCell` nodes, so a reference cycle can never be
//! freed by reference counting alone.
//!
//! # Nodes that can participate in a cycle
//!
//! | Node | Rc payload | Cycles? |
//! |------|------------|---------|
//! | `ClassInstance.fields` | `Rc<RefCell<HashMap<String, Value>>>` | yes |
//! | `Closure.upvalues` | `Vec<Rc<RefCell<Value>>>` | yes |
//! | `Cell` | `Rc<RefCell<Value>>` | yes |
//! | `String` | `Rc<String>` | no (leaf) |
//! | `FileHandle`/`Socket`/`Listener` | `Rc<RefCell<Option<..>>>` | no (leaf resource) |
//! | `Frame.upvalues` | clones of capture cells | holds, never creates |
//!
//! `Vm.globals`, `Vm.stack` and `Vm.heap` are *roots*: they keep values alive
//! but are not nodes of the graph (read/write copies values in and out).
//!
//! # Cycle shapes seen from Titrate
//!
//! 1. Self-referential instance: `n.next = n`.
//! 2. Parent/child back pointers: `p.child = c; c.parent = p`.
//! 3. Instance <-> closure: a field holds a closure whose captured cell holds
//!    the instance (`h.cb = fn(n) { return h.value + n; }`).
//! 4. Closure capture cell shared by two closures that reach each other
//!    through an instance.
//!
//! # Known cost
//!
//! An *unreachable* cycle is not reclaimed while the program runs: there is no
//! tracing collector by design. A long-running Titrate program that keeps
//! creating cyclic values in a loop therefore grows steadily. What this module
//! guarantees is narrower: when the `Vm` is dropped, every cycle it still owns
//! is broken, so a process that runs many programs (REPL, server, test
//! harness) does not leak across runs.
//!
//! Limits of the teardown:
//! * the probe stops at [`MAX_PROBE_DEPTH`] hops, so a cycle longer than that
//!   is not detected and leaks until process exit;
//! * field maps created by native helpers rather than by `NEW` are not
//!   tracked. A collection stored inside itself still cycles through the outer
//!   instance that `NEW` created, which is tracked.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use super::super::value::Value;

/// Shared field map of a class instance.
pub(super) type FieldMap = Rc<RefCell<HashMap<String, Value>>>;

/// Depth limit for the cycle probe. A cycle is found within a few hops; the
/// cap keeps teardown bounded on pathologically deep (acyclic) graphs.
// shortcut: the probe stops at 64 hops, so a cycle longer than 64 nodes leaks
// until process exit; raise the cap if such graphs ever become realistic.
const MAX_PROBE_DEPTH: usize = 64;

/// Identity of a tracked heap node: its address plus which kind it is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Node {
    Cell(usize),
    Fields(usize),
}

fn addr<T>(rc: &Rc<T>) -> usize {
    Rc::as_ptr(rc) as *const () as usize
}

/// Weak handles to the reference-counted nodes the VM created.
///
/// Tracking is weak, so it never keeps a value alive. The list is pruned each
/// time it doubles, so a long run does not accumulate entries for nodes that
/// were already freed normally.
#[derive(Default)]
pub(super) struct TrackedNodes {
    cells: Vec<Weak<RefCell<Value>>>,
    fields: Vec<Weak<RefCell<HashMap<String, Value>>>>,
}

impl TrackedNodes {
    /// Remember a capture cell. Duplicates are harmless: breaking the same
    /// cycle twice is a no-op.
    pub(super) fn track_cell(&mut self, cell: &Rc<RefCell<Value>>) {
        if self.cells.len() >= 32 && self.cells.len().is_power_of_two() {
            self.cells.retain(|w| w.strong_count() > 0);
        }
        self.cells.push(Rc::downgrade(cell));
    }

    /// Remember a class instance field map.
    pub(super) fn track_fields(&mut self, fields: &FieldMap) {
        if self.fields.len() >= 32 && self.fields.len().is_power_of_two() {
            self.fields.retain(|w| w.strong_count() > 0);
        }
        self.fields.push(Rc::downgrade(fields));
    }

    /// Break every cycle still owned by the VM.
    ///
    /// Called when the VM is dropped. Only nodes that (transitively) reference
    /// themselves are cleared, so a value the host still holds is untouched
    /// unless it is part of a cycle. Clearing one node of a cycle is enough:
    /// the remaining `Rc`s then drop to zero normally.
    pub(super) fn break_cycles(&mut self) {
        for weak in self.cells.drain(..) {
            let Some(cell) = weak.upgrade() else { continue };
            let target = Node::Cell(addr(&cell));
            let content = match cell.try_borrow() {
                Ok(content) => content.clone(),
                Err(_) => continue,
            };
            if reaches(&content, target, &mut Vec::new(), 0) {
                if let Ok(mut slot) = cell.try_borrow_mut() {
                    *slot = Value::Null;
                }
            }
        }
        for weak in self.fields.drain(..) {
            let Some(fields) = weak.upgrade() else { continue };
            let target = Node::Fields(addr(&fields));
            let cyclic = match fields.try_borrow() {
                Ok(map) => map.values().any(|v| reaches(v, target, &mut Vec::new(), 0)),
                Err(_) => false,
            };
            if cyclic {
                if let Ok(mut map) = fields.try_borrow_mut() {
                    map.clear();
                }
            }
        }
    }
}

/// Whether `value` transitively references the `target` node.
///
/// `seen` holds the addresses already explored, so a cycle cannot recurse
/// forever; the target is checked before the `seen` test so a node that points
/// back at itself is still found.
fn reaches(value: &Value, target: Node, seen: &mut Vec<usize>, depth: usize) -> bool {
    if depth > MAX_PROBE_DEPTH {
        return false;
    }
    match value {
        Value::Cell(cell) => {
            let a = addr(cell);
            if target == Node::Cell(a) {
                return true;
            }
            if seen.contains(&a) {
                return false;
            }
            seen.push(a);
            match cell.try_borrow() {
                Ok(inner) => reaches(&inner, target, seen, depth + 1),
                Err(_) => false,
            }
        }
        Value::ClassInstance { fields, .. } => {
            let a = addr(fields);
            if target == Node::Fields(a) {
                return true;
            }
            if seen.contains(&a) {
                return false;
            }
            seen.push(a);
            match fields.try_borrow() {
                Ok(map) => map.values().any(|v| reaches(v, target, seen, depth + 1)),
                Err(_) => false,
            }
        }
        Value::Closure { upvalues, .. } => upvalues.iter().any(|cell| {
            let a = addr(cell);
            if target == Node::Cell(a) {
                return true;
            }
            if seen.contains(&a) {
                return false;
            }
            seen.push(a);
            match cell.try_borrow() {
                Ok(inner) => reaches(&inner, target, seen, depth + 1),
                Err(_) => false,
            }
        }),
        Value::Array { elements } | Value::Tuple { elements } => {
            elements.iter().any(|v| reaches(v, target, seen, depth + 1))
        }
        Value::EnumInstance { fields, .. } => {
            fields.iter().any(|v| reaches(v, target, seen, depth + 1))
        }
        Value::Owned(inner) | Value::ResultOk(inner) | Value::ResultErr(inner) => {
            reaches(inner, target, seen, depth + 1)
        }
        _ => false,
    }
}

impl Drop for TrackedNodes {
    fn drop(&mut self) {
        // `Vm` declares this field last, so its other fields are already
        // dropped: only cycles (and values the host still holds) remain
        // alive. Breaking them here reclaims the cycles the VM owned.
        self.break_cycles();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(v: Value) -> Rc<RefCell<Value>> {
        Rc::new(RefCell::new(v))
    }

    #[test]
    fn self_referential_cell_cycle_is_broken() {
        let c = cell(Value::Null);
        *c.borrow_mut() = Value::Closure {
            func_idx: 0,
            upvalues: Box::new(vec![c.clone()]),
        };
        let weak = Rc::downgrade(&c);
        let mut tracked = TrackedNodes::default();
        tracked.track_cell(&c);
        tracked.break_cycles();
        drop(c);
        assert!(weak.upgrade().is_none(), "closure/cell cycle must be freed");
    }

    #[test]
    fn acyclic_cell_is_left_intact() {
        let c = cell(Value::Int(1));
        let weak = Rc::downgrade(&c);
        let mut tracked = TrackedNodes::default();
        tracked.track_cell(&c);
        tracked.break_cycles();
        assert_eq!(*weak.upgrade().unwrap().borrow(), Value::Int(1));
    }

    #[test]
    fn self_referential_instance_is_broken() {
        let fields: FieldMap = Rc::new(RefCell::new(HashMap::new()));
        let instance = Value::ClassInstance {
            class_name: Rc::new("Node".to_string()),
            fields: fields.clone(),
            vtable: Rc::new(HashMap::new()),
        };
        fields.borrow_mut().insert("next".to_string(), instance);
        let weak = Rc::downgrade(&fields);
        let mut tracked = TrackedNodes::default();
        tracked.track_fields(&fields);
        tracked.break_cycles();
        drop(fields);
        assert!(weak.upgrade().is_none(), "self-referential instance must be freed");
    }

    #[test]
    fn parent_child_cycle_is_broken() {
        let p: FieldMap = Rc::new(RefCell::new(HashMap::new()));
        let c: FieldMap = Rc::new(RefCell::new(HashMap::new()));
        p.borrow_mut().insert(
            "child".to_string(),
            Value::ClassInstance {
                class_name: Rc::new("Node".to_string()),
                fields: c.clone(),
                vtable: Rc::new(HashMap::new()),
            },
        );
        c.borrow_mut().insert(
            "parent".to_string(),
            Value::ClassInstance {
                class_name: Rc::new("Node".to_string()),
                fields: p.clone(),
                vtable: Rc::new(HashMap::new()),
            },
        );
        let (wp, wc) = (Rc::downgrade(&p), Rc::downgrade(&c));
        let mut tracked = TrackedNodes::default();
        tracked.track_fields(&p);
        tracked.track_fields(&c);
        tracked.break_cycles();
        drop((p, c));
        assert!(wp.upgrade().is_none() && wc.upgrade().is_none());
    }
}
