//! Parity tests for closure-valued collection higher-order methods.

mod wasm_common;

use wasm_common::assert_parity;

#[test]
fn arraylist_for_each() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    xs.add(3); xs.add(1); xs.add(2);
    xs.forEach(fn(x: int): void { io::println("x=" + Integer.toString(x)); });
}
"#,
    );
}

#[test]
fn arraylist_map() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    xs.add(3); xs.add(1); xs.add(2);
    let ys = xs.map(fn(x: int): int => x * 2);
    io::println(ys.toString());
}
"#,
    );
}

#[test]
fn arraylist_filter() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    xs.add(1); xs.add(5); xs.add(10); xs.add(3);
    let ys = xs.filter(fn(x: int): bool => x > 3);
    io::println(ys.toString());
}
"#,
    );
}

#[test]
fn arraylist_reduce() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    xs.add(3); xs.add(1); xs.add(2);
    let total = xs.reduce(fn(a: int, b: int): int => a + b);
    io::println(Integer.toString(total));
}
"#,
    );
}

#[test]
fn arraylist_hof_captures() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    xs.add(1); xs.add(5); xs.add(10);
    let k = 4;
    let big = xs.filter(fn(x: int): bool => x > k);
    io::println(big.toString());
    let added = xs.map(fn(x: int): int => x + k);
    io::println(added.toString());
    let sum = added.reduce(fn(a: int, b: int): int => a + b);
    io::println(Integer.toString(sum));
}
"#,
    );
}

#[test]
fn arraylist_hof_strings() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<string>();
    xs.add("a"); xs.add("bb"); xs.add("ccc");
    let lens = xs.map(fn(s: string): int => String.length(s));
    io::println(lens.toString());
    xs.forEach(fn(s: string): void { io::println(s); });
}
"#,
    );
}

#[test]
fn fn_param_called() {
    assert_parity(
        r#"
public fn apply(f: fn(int): int, x: int): int {
    return f(x);
}

public fn main(): void {
    io::println(Integer.toString(apply(fn(x: int): int => x + 1, 41)));
}
"#,
    );
}

#[test]
fn fn_param_generic() {
    assert_parity(
        r#"
public fn apply<T>(f: fn(T): T, x: T): T {
    return f(x);
}

public fn main(): void {
    io::println(Integer.toString(apply(fn(x: int): int => x + 1, 41)));
    io::println(apply(fn(s: string): string => s + "!", "hi"));
}
"#,
    );
}

#[test]
fn fn_param_called_twice() {
    assert_parity(
        r#"
public fn twice(f: fn(int): int, x: int): int {
    return f(f(x));
}

public fn main(): void {
    io::println(Integer.toString(twice(fn(x: int): int => x * 3, 2)));
}
"#,
    );
}

#[test]
fn empty_reduce_yields_dynamic_null() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    let total = xs.reduce(fn(a: int, b: int): int => a + b);
    io::println(total);
    io::println(Json.stringify(total));
}
"#,
    );
}

#[test]
fn iterator_any_all_short_circuit() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    xs.add(1); xs.add(2); xs.add(3);
    let it = xs.iterator();
    io::println(Boolean.toString(it.any(fn(x: int): bool => x > 2)));
    it.reset();
    io::println(Boolean.toString(it.all(fn(x: int): bool => x > 0)));
    it.reset();
    io::println(Boolean.toString(it.any(fn(x: int): bool => x > 9)));
    it.reset();
    io::println(Boolean.toString(it.all(fn(x: int): bool => x > 1)));
    it.reset();
    io::println(Boolean.toString(it.any(fn(x: int): bool {
        io::println("any " + Integer.toString(x));
        return x > 1;
    })));
    it.reset();
    io::println(Boolean.toString(it.all(fn(x: int): bool {
        io::println("all " + Integer.toString(x));
        return x < 2;
    })));
}
"#,
    );
}

#[test]
fn arraylist_iterator_protocol() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    xs.add(10); xs.add(20); xs.add(30);
    let it = xs.iterator();
    io::println(Boolean.toString(it.hasNext()));
    io::println(Integer.toString(it.next()));
    io::println(Integer.toString(it.next()));
    io::println(Integer.toString(it.count()));
    let rest = it.collect();
    io::println(rest.toString());
    io::println(Boolean.toString(it.hasNext()));
    it.reset();
    io::println(Boolean.toString(it.hasNext()));
}
"#,
    );
}

#[test]
fn iterator_take_skip() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    xs.add(10); xs.add(20); xs.add(30); xs.add(40);
    let it = xs.iterator();
    io::println(it.take(2).collect().toString());
    io::println(it.skip(2).collect().toString());
    io::println(it.take(0).collect().toString());
    it.next();
    io::println(it.take(2).collect().toString());
    io::println(it.skip(1).collect().toString());
}
"#,
    );
}

#[test]
fn iterator_chain() {
    assert_parity(
        r#"
public fn main(): void {
    let a = new ArrayList<int>();
    a.add(1); a.add(2); a.add(3);
    let b = new ArrayList<int>();
    b.add(4); b.add(5);
    let ia = a.iterator();
    ia.next();
    let ib = b.iterator();
    ib.next();
    io::println(ia.chain(ib).collect().toString());
}
"#,
    );
}

#[test]
fn iterator_find_position() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    xs.add(10); xs.add(20); xs.add(30); xs.add(40);
    let it = xs.iterator();
    io::println(it.find(fn(x: int): bool => x > 15));
    io::println(Integer.toString(it.position(fn(x: int): bool => x == 30)));
    io::println(it.find(fn(x: int): bool => x > 100));
    io::println(Json.stringify(it.find(fn(x: int): bool => x > 100)));
}
"#,
    );
}

#[test]
fn iterator_aggregates() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    xs.add(3); xs.add(1); xs.add(4); xs.add(2);
    let it = xs.iterator();
    io::println(Integer.toString(it.count()));
    io::println(Double.toString(it.sum()));
    io::println(Double.toString(it.product()));
    io::println(Integer.toString(it.max()));
    io::println(Integer.toString(it.min()));
    io::println(Integer.toString(it.nth(1)));
    io::println(Integer.toString(it.count()));
    io::println(Integer.toString(it.last()));
    io::println(it.collect().toString());
}
"#,
    );
}

#[test]
fn iterator_sum_product_doubles() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<double>();
    xs.add(1.5); xs.add(2.0); xs.add(4.0);
    let it = xs.iterator();
    io::println(Double.toString(it.sum()));
    io::println(Double.toString(it.product()));
}
"#,
    );
}

#[test]
fn iterator_empty_aggregates() {
    assert_parity(
        r#"
public fn main(): void {
    let xs = new ArrayList<int>();
    let it = xs.iterator();
    io::println(Double.toString(it.sum()));
    io::println(Double.toString(it.product()));
    io::println(it.take(3).collect().toString());
    io::println(it.skip(3).collect().toString());
}
"#,
    );
}
