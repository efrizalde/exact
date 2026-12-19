use super::*;

/// Expected orders from Bun: a stable `toSorted` on the decorated key,
/// `(a, b) => (ka < kb ? -1: kb < ka ? 1: 0)` with NaN read as 0.
#[test]
fn sort_by_is_a_stable_key_sort() {
    let n = |v: f64| Value::Number(v);
    let s = |v: &str| Value::str(v);
    let items: Vec<Value> = (0..7).map(|i| n(i as f64)).collect();
    let keys = [
        n(3.0),
        n(f64::NAN),
        n(-0.0),
        n(1.0),
        n(0.0),
        n(-1.0),
        n(3.0),
    ];
    let order = |desc| {
        sort_by(&items, &keys, desc)
            .unwrap()
            .iter()
            .map(|v| v.as_number().unwrap() as usize)
            .collect::<Vec<_>>()
    };
    // NaN, -0 and +0 tie, in input order, both ways.
    assert_eq!(order(false), [5, 1, 2, 4, 3, 0, 6]);
    assert_eq!(order(true), [0, 6, 3, 1, 2, 4, 5]);
    // Code units: U+FF5E (one unit, 0xFF5E) after "😀" (0xD83D 0xDE00),
    // where code-point order puts it first; a prefix first.
    let words = [s("～"), s("😀"), s("a"), s("ab"), s(""), s("a")];
    let sorted = sort_by(&words, &words, false).unwrap();
    let texts: Vec<&str> = sorted.iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(texts, ["", "a", "a", "ab", "😀", "～"]);
    assert_eq!(sort_by(&[], &[], true), Some(vec![]));
    assert_eq!(sort_by(&items[..2], &[n(1.0), s("a")], false), None);
    assert_eq!(sort_by(&items[..1], &[Value::Bool(true)], false), None);
    assert_eq!(sort_by(&items[..2], &[n(1.0)], false), None);
    // Every length to 40 against a reference stable sort.
    for len in 0..40usize {
        let xs: Vec<Value> = (0..len).map(|i| n(i as f64)).collect();
        let ks: Vec<Value> = (0..len).map(|i| n(((i * 7) % 5) as f64)).collect();
        for desc in [false, true] {
            let mut want: Vec<usize> = (0..len).collect();
            want.sort_by_key(|&i| {
                let k = ((i * 7) % 5) as i64;
                if desc {
                    -k
                } else {
                    k
                }
            });
            let got: Vec<usize> = sort_by(&xs, &ks, desc)
                .unwrap()
                .iter()
                .map(|v| v.as_number().unwrap() as usize)
                .collect();
            assert_eq!(got, want, "len {len} desc {desc}");
        }
    }
}

fn numbers(ns: &[f64]) -> Vec<Value> {
    ns.iter().map(|n| Value::Number(*n)).collect()
}

/// Expected values from `bun -e`: `[1,2,3].slice(…)`, `.includes(…)`.
#[test]
fn slice_clamps_as_the_web_does() {
    let xs = numbers(&[1.0, 2.0, 3.0]);
    for (a, b, want) in [
        (0.0, f64::MAX, vec![1.0, 2.0, 3.0]),
        (1.0, f64::MAX, vec![2.0, 3.0]),
        (0.0, -1.0, vec![1.0, 2.0]),
        (-2.0, f64::MAX, vec![2.0, 3.0]),
        (1.9, -1.2, vec![2.0]),
        (f64::NAN, 2.0, vec![1.0, 2.0]),
        (2.0, 1.0, vec![]),
        (10.0, f64::MAX, vec![]),
        (f64::NEG_INFINITY, f64::INFINITY, vec![1.0, 2.0, 3.0]),
    ] {
        assert_eq!(
            slice(&xs, a, b),
            numbers(&want).as_slice(),
            "slice({a}, {b})"
        );
    }
}

#[test]
fn includes_is_same_value_zero() {
    let xs = numbers(&[1.0, f64::NAN, -0.0]);
    assert_eq!(position(&xs, &Value::Number(f64::NAN)), Some(1));
    assert_eq!(position(&xs, &Value::Number(0.0)), Some(2));
    assert_eq!(position(&xs, &Value::Number(2.0)), None);
    let words = vec![Value::str("a"), Value::str("b")];
    assert_eq!(position(&words, &Value::str("b")), Some(1));
    assert_eq!(position(&words, &Value::str("B")), None);
    assert_eq!(
        position(&[Value::Bool(false)], &Value::Bool(false)),
        Some(0)
    );
    assert_eq!(concat(&words, &xs).len(), 5);
}

/// `[1, NaN, -0].indexOf(…)` in `bun -e`: NaN is not found.
#[test]
fn index_of_is_strict_equality() {
    let xs = numbers(&[1.0, f64::NAN, -0.0]);
    assert_eq!(index_of(&xs, &Value::Number(f64::NAN)), None);
    assert_eq!(index_of(&xs, &Value::Number(0.0)), Some(2));
    assert_eq!(index_of(&xs, &Value::Number(1.0)), Some(0));
    let words = vec![Value::str("a"), Value::str("b"), Value::str("b")];
    assert_eq!(index_of(&words, &Value::str("b")), Some(1));
    assert_eq!(index_of(&words, &Value::Number(1.0)), None);
}
