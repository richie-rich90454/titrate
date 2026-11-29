use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

// shortcut: alias table is duplicated from scripts/gen-collection-coverage.ps1, keep both in sync
const ALIASES: &[(&str, &str, &str)] = &[
    ("java", "List", "List"),
    ("java", "ArrayList", "ArrayList"),
    ("java", "LinkedList", "LinkedList"),
    ("java", "Deque", "Deque"),
    ("java", "ArrayDeque", "ArrayDeque"),
    ("java", "Queue", "Queue"),
    ("java", "PriorityQueue", "PriorityQueue"),
    ("java", "Set", "Set"),
    ("java", "HashSet", "HashSet"),
    ("java", "LinkedHashSet", "LinkedHashSet"),
    ("java", "TreeSet", "TreeSet"),
    ("java", "Map", "Map"),
    ("java", "HashMap", "HashMap"),
    ("java", "LinkedHashMap", "LinkedHashMap"),
    ("java", "TreeMap", "TreeMap"),
    ("java", "BitSet", "BitSet"),
    ("java", "EnumMap", "EnumMap"),
    ("java", "EnumSet", "EnumSet"),
    ("java", "WeakHashMap", "WeakHashMap"),
    ("java", "IdentityHashMap", "IdentityHashMap"),
    ("java", "LinkedBlockingQueue", "LinkedBlockingQueue"),
    ("java", "ArrayBlockingQueue", "ArrayBlockingQueue"),
    ("java", "PriorityBlockingQueue", "PriorityBlockingQueue"),
    ("java", "DelayQueue", "DelayQueue"),
    ("java", "LinkedTransferQueue", "LinkedTransferQueue"),
    ("java", "SynchronousQueue", "SynchronousQueue"),
    ("java", "Properties", "Properties"),
    ("java", "Vector", "Vector"),
    ("java", "Stack", "Stack"),
    ("java", "Hashtable", "Hashtable"),
    ("java", "Iterator", "ArrayListIterator"),
    ("java", "Comparator", "CmpKey"),
    ("cpp", "vector", "Vector"),
    ("cpp", "deque", "Deque"),
    ("cpp", "list", "List"),
    ("cpp", "forward_list", "ForwardList"),
    ("cpp", "array", "Array"),
    ("cpp", "set", "Set"),
    ("cpp", "multiset", "MultiSet"),
    ("cpp", "unordered_set", "HashSet"),
    ("cpp", "unordered_multiset", "UnorderedMultiSet"),
    ("cpp", "map", "Map"),
    ("cpp", "multimap", "MultiMap"),
    ("cpp", "unordered_map", "HashMap"),
    ("cpp", "unordered_multimap", "UnorderedMultiMap"),
    ("cpp", "bitset", "BitSet"),
    ("cpp", "queue", "Queue"),
    ("cpp", "priority_queue", "PriorityQueue"),
    ("cpp", "stack", "Stack"),
    ("cpp", "tuple", "Tuple2"),
    ("python", "list", "List"),
    ("python", "dict", "Map"),
    ("python", "set", "Set"),
    ("python", "frozenset", "FrozenSet"),
    ("python", "tuple", "Tuple2"),
    ("python", "deque", "Deque"),
    ("python", "defaultdict", "defaultdict"),
    ("python", "OrderedDict", "OrderedDict"),
    ("python", "Counter", "Counter"),
    ("python", "ChainMap", "ChainMap"),
    ("python", "namedtuple", "namedTuple"),
    ("python", "UserDict", "UserDict"),
    ("python", "UserList", "UserList"),
    ("python", "UserString", "UserString"),
    ("python", "heapq", "PriorityQueue"),
    ("python", "bisect", "SortedList"),
    ("python", "array", "PythonArray"),
    ("python", "weakref", "WeakRef"),
    ("python", "itertools", "LazySeq"),
    ("python", "functools", "Partial"),
];

const LISTS: &[(&str, &str)] = &[
    ("java", "docs/collections-java.json"),
    ("cpp", "docs/collections-cpp.json"),
    ("python", "docs/collections-python.json"),
];

/// Minimal JSON reader: pull out every `"name": "..."` string. The reference
/// lists contain no other `name` keys and no escaped quotes in names.
fn extract_names(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut names = Vec::new();
    let mut cursor = 0usize;
    while let Some(offset) = text[cursor..].find("\"name\"") {
        let after_key = cursor + offset + "\"name\"".len();
        let colon = match text[after_key..].find(':') {
            Some(c) => after_key + c + 1,
            None => break,
        };
        let mut start = colon;
        while start < bytes.len() && bytes[start].is_ascii_whitespace() {
            start += 1;
        }
        if start >= bytes.len() || bytes[start] != b'"' {
            cursor = colon;
            continue;
        }
        start += 1;
        let mut end = start;
        while end < bytes.len() && bytes[end] != b'"' {
            end += 1;
        }
        if end >= bytes.len() {
            break;
        }
        names.push(text[start..end].to_string());
        cursor = end + 1;
    }
    names
}

fn collect_tr_files(dir: &Path, files: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_tr_files(&path, files);
        } else if path.extension().and_then(|s| s.to_str()) == Some("tr") {
            files.push(path);
        }
    }
}

fn declared_classes(root: &Path) -> BTreeSet<String> {
    let mut files = Vec::new();
    collect_tr_files(&root.join("lib/tt"), &mut files);
    let mut classes = BTreeSet::new();
    for file in files {
        let source = fs::read_to_string(&file)
            .unwrap_or_else(|e| panic!("cannot read {}: {}", file.display(), e));
        for line in source.lines() {
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix("public class ") {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                if !name.is_empty() {
                    classes.insert(name);
                }
            }
        }
    }
    classes
}

#[test]
fn every_reference_entry_maps_to_a_declared_class() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("trc has a parent directory")
        .to_path_buf();
    let classes = declared_classes(&root);
    let mut failures = Vec::new();
    let mut total = 0usize;

    for &(family, relative) in LISTS {
        let path = root.join(relative);
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {}", path.display(), e));
        let names = extract_names(&text);
        assert!(!names.is_empty(), "no reference entries found in {}", relative);
        let mut resolved = 0usize;
        for name in &names {
            let target = ALIASES
                .iter()
                .find(|entry| entry.0 == family && entry.1 == name.as_str())
                .map(|entry| entry.2);
            match target {
                None => failures.push(format!(
                    "{}: reference entry '{}' has no alias-table mapping",
                    family, name
                )),
                Some(class) if !classes.contains(class) => failures.push(format!(
                    "{}: reference entry '{}' maps to '{}', which has no public class declaration",
                    family, name, class
                )),
                Some(_) => resolved += 1,
            }
        }
        println!("{}: {}/{} reference entries resolved to declared classes", family, resolved, names.len());
        total += names.len();
    }

    assert!(
        failures.is_empty(),
        "collection coverage failures:\n{}",
        failures.join("\n")
    );
    println!("collection coverage: {} reference entries, {} declared classes", total, classes.len());
}
