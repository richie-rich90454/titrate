//! Parity tests for collections and for-in loops.

mod wasm_common;

use wasm_common::{assert_parity, assert_parity_with_root};

#[test]
fn arraylist_basic() {
    assert_parity(
        r#"
public fn main(): void {
    let list = new ArrayList<int>();
    list.add(3);
    list.add(1);
    list.add(2);
    io::println(list.toString());
    io::println(Integer.toString(list.size()));
    io::println(Integer.toString(list.get(1)));
    io::println(Boolean.toString(list.contains(2)));
    io::println(Integer.toString(list.indexOf(1)));
    list.set(0, 9);
    io::println(list.toString());
    for (x in list) { io::println(Integer.toString(x)); }
}
"#,
    );
}

#[test]
fn arraylist_strings() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<string>();
    xs.add("alpha");
    xs.add("beta");
    io::println(xs.toString());
    for (s in xs) { io::println(s); }
    io::println(Boolean.toString(xs.contains("beta")));
}
"#,
    );
}

#[test]
fn arraylist_remove_pop_addall() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    xs.add(1); xs.add(2); xs.add(3);
    io::println(Integer.toString(xs.remove(1)));
    io::println(xs.toString());
    io::println(Integer.toString(xs.removeAt(0)));
    io::println(Integer.toString(xs.pop()));
    io::println(Boolean.toString(xs.isEmpty()));
    let more = new ArrayList<int>();
    more.add(8); more.add(9);
    xs.addAll(more);
    io::println(xs.toString());
    io::println(Integer.toString(xs.lastIndexOf(9)));
    xs.reverse();
    io::println(xs.toString());
}
"#,
    );
}

#[test]
fn arraylist_max_min_strings() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    xs.add(5); xs.add(2); xs.add(9);
    io::println(Integer.toString(xs.max()));
    io::println(Integer.toString(xs.min()));
    let ss = new ArrayList<string>();
    ss.add("a"); ss.add("b"); ss.add("a");
    io::println(Integer.toString(ss.lastIndexOf("a")));
}
"#,
    );
}

#[test]
fn hashmap_extended_methods() {
    assert_parity(
        r#"
public fn main(): void {
    let m = new HashMap<string, int>();
    m.put("a", 1);
    m.put("b", 2);
    io::println(Boolean.toString(m.containsValue(2)));
    io::println(Boolean.toString(m.containsValue(9)));
    io::println(Boolean.toString(m.isEmpty()));
    io::println(Integer.toString(m.remove("a")));
    io::println(Integer.toString(m.size()));
    m.clear();
    io::println(Boolean.toString(m.isEmpty()));
}
"#,
    );
}

#[test]
fn hashmap_put_if_absent_keys_values() {
    assert_parity(
        r#"
public fn main(): void {
    let m = new HashMap<string, int>();
    m.put("a", 1);
    io::println(Integer.toString(m.putIfAbsent("a", 9)));
    io::println(Integer.toString(m.putIfAbsent("b", 7)));
    io::println(Integer.toString(m.get("b")));
    io::println(m.keys().toString());
    io::println(m.values().toString());
    io::println(Integer.toString(m.size()));
}
"#,
    );
}

#[test]
fn hashmap_basic() {
    assert_parity(
        r#"
public fn main(): void {
    let m = new HashMap<string, int>();
    m.put("a", 1);
    m.put("b", 2);
    m.put("a", 3);
    io::println(m.toString());
    io::println(Integer.toString(m.get("a")));
    io::println(Integer.toString(m.size()));
    io::println(Boolean.toString(m.containsKey("b")));
}
"#,
    );
}

#[test]
fn hashmap_for_in_keys() {
    assert_parity(
        r#"
public fn main(): void {
    let m = new HashMap<string, int>();
    m.put("x", 10);
    m.put("y", 20);
    for (k in m) { io::println(k); }
}
"#,
    );
}

#[test]
fn index_assignment_on_list_and_map() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    xs.add(1); xs.add(2); xs.add(3);
    xs[1] = 20;
    io::println(xs.toString());
    let m = new HashMap<string, int>();
    m["a"] = 1;
    m["b"] = 2;
    io::println(Integer.toString(m.get("a")));
    io::println(Integer.toString(m.get("b")));
    io::println(Integer.toString(m.size()));
}
"#,
    );
}

#[test]
fn range_for_in_counts() {
    assert_parity(
        r#"
public fn main(): void {
    var sum: int = 0;
    for (i in 0..4) { sum = sum + i; }
    io::println(Integer.toString(sum));
    for (j in 1..=3) { io::println(Integer.toString(j)); }
    for (k in 5..5) { io::println("never"); }
}
"#,
    );
}

#[test]
fn string_split_replace_contains_compare_isempty() {
    assert_parity(
        r#"
public fn main(): void {
    let s = "a,b,c";
    let parts = s.split(",");
    for (p in parts) { io::println(p); }
    io::println(Integer.toString(parts.size()));
    io::println(String.replace(s, "b", "X"));
    io::println(Boolean.toString(s.contains("b")));
    io::println(Boolean.toString(s.contains("z")));
    io::println(Integer.toString(String.compareTo(s, "a,b,d")));
    io::println(Integer.toString(String.compareTo(s, "a,b,c")));
    io::println(Integer.toString(String.compareTo(s, "a,b,a")));
    io::println(Boolean.toString(s.isEmpty()));
    io::println(Boolean.toString("".isEmpty()));
}
"#,
    );
}

#[test]
fn string_index_of_and_substring_forms() {
    assert_parity(
        r#"
public fn main(): void {
    let s = "a,b,c,b";
    io::println(Integer.toString(String.indexOf(s, "b")));
    io::println(Integer.toString(String.indexOf(s, "b", 3)));
    io::println(Integer.toString(String.indexOf(s, "z")));
    io::println(Integer.toString(String.indexOf(s, "b", 99)));
    io::println(Integer.toString(String.lastIndexOf(s, "b")));
    io::println(Integer.toString(String.lastIndexOf(s, "z")));
    io::println(String.substring("hello", 1, 3));
    io::println(String.substring("hello", 2));
}
"#,
    );
}

#[test]
fn string_trim_start_end_and_padding() {
    assert_parity(
        r#"
public fn main(): void {
    io::println("[" + String.trimStart("  hi  ") + "]");
    io::println("[" + String.trimEnd("  hi  ") + "]");
    io::println(String.padLeft("7", 3, "0"));
    io::println(String.padRight("7", 3, "0"));
    io::println(String.padLeft("abcd", 2, "0"));
}
"#,
    );
}

#[test]
fn integer_and_double_module_helpers() {
    assert_parity_with_root(
        r#"
import tt::lang::Integer;
import tt::lang::Double;
public fn main(): void {
    io::println(Integer.toString(Integer.max(3, 7)));
    io::println(Integer.toString(Integer.min(3, 7)));
    io::println(Integer.toString(Integer.compare(3, 7)));
    io::println(Double.toString(Double.max(2.5, 1.5)));
    io::println(Double.toString(Double.min(2.5, 1.5)));
}
"#,
        "..",
    );
}

#[test]
fn string_repeat() {
    assert_parity_with_root(
        r#"
import tt::lang::String;
public fn main(): void {
    io::println(String.repeat("ab", 3));
    io::println("[" + String.repeat("x", 0) + "]");
    io::println("[" + String.repeat("x", -2) + "]");
}
"#,
        "..",
    );
}

#[test]
fn arraylist_sub_list_and_clone() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    xs.add(1); xs.add(2); xs.add(3); xs.add(4);
    io::println(xs.subList(1, 3).toString());
    io::println(xs.subList(0, 4).toString());
    io::println(xs.subList(2, 2).toString());
    io::println(xs.subList(3, 1).toString());
    io::println(xs.subList(0, 99).toString());
    let ys = xs.clone();
    ys.add(5);
    ys.set(0, 9);
    io::println(xs.toString());
    io::println(ys.toString());
    let ss = new ArrayList<string>();
    ss.add("a"); ss.add("b");
    let copy = ss.clone();
    copy.add("c");
    io::println(ss.toString());
    io::println(copy.toString());
}
"#,
    );
}

#[test]
fn arraylist_sort_and_map_get_or_default() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    xs.add(3); xs.add(1); xs.add(2);
    xs.sort();
    io::println(xs.toString());
    let ss = new ArrayList<string>();
    ss.add("banana"); ss.add("apple"); ss.add("cherry");
    ss.sort();
    io::println(ss.toString());
    let ds = new ArrayList<double>();
    ds.add(2.5); ds.add(0.5); ds.add(1.5);
    ds.sort();
    io::println(ds.toString());

    let m = new HashMap<string, int>();
    m.put("a", 7);
    io::println(Integer.toString(m.getOrDefault("a", 0)));
    io::println(Integer.toString(m.getOrDefault("zz", 42)));
    let names = new HashMap<int, string>();
    names.put(1, "one");
    io::println(names.getOrDefault(1, "?"));
    io::println(names.getOrDefault(9, "?"));
}
"#,
    );
}
