/// Seed: an address or a count written any other way than the formatter writes it
/// names another frame.
#[test]
fn an_address_is_written_as_the_formatter_writes_it() {
    for (path, key) in [
        ("", ""),
        ("/0", "n:1"),
        ("/0:3:n:7/1", "s:a key of more than nine bytes"),
    ] {
        let formatted = format!("{path}:{}:{key}", key.len());
        assert_eq!(super::address(path, key), formatted);
    }
    for n in [0, 9, 10, 99, 100, 12_345, usize::MAX] {
        let mut written = String::new();
        super::push_decimal(&mut written, n);
        assert_eq!(written, n.to_string());
    }
}
