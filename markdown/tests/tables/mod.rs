//! A pipe table's cells are separate inline runs within one source paragraph.

use super::*;

#[test]
fn links_in_table_cells_keep_their_targets_and_source_ranges() {
    let source = "| 🌲 | [**map**](https://example.org/m) |\r\n\
                  | :- | -: |\r\n\
                  | a \\| b | https://example.org/x|";
    let runs = pieces(source);
    assert_eq!(
        spoken(&runs),
        "| 🌲 | map |\r\n| :- | -: |\r\n| a | b | https://example.org/x|"
    );
    let links: Vec<_> = runs.iter().filter(|p| p.role == Role::Link).collect();
    assert_eq!(links.len(), 2);
    let map = links[0];
    assert_eq!(map.text, "map");
    assert_eq!(map.weight, 700);
    assert_eq!(map.href, "https://example.org/m");
    let range = map.source.unwrap();
    assert_eq!(utf16(source, range), "map");
    assert_eq!(selection(source, range).link, map.href);
    assert_eq!(links[1].href, "https://example.org/x");
    assert_eq!(utf16(source, links[1].source.unwrap()), links[1].text);
    assert!(style(source, Some(range)).hidden.is_empty());
}

#[test]
fn a_link_cannot_span_table_cells_or_rows() {
    let source = "| [a | b](x) |\n| - | - |\n| c | [d |\n| e](y) | `[f](z)` |";
    assert!(style(source, None).links.is_empty());
    assert_eq!(spoken(&pieces(source)), source.replace('`', ""));
}

#[test]
fn footnotes_in_table_cells_keep_document_order() {
    let source = "a | b\n- | -\n[^y] | [^x]\n\nRef[^y]\n\n[^x]: X\n[^y]: Y";
    let refs = style(source, None).footnotes;
    assert_eq!(refs.len(), 2);
    assert_eq!(refs[0].label, "y");
    assert_eq!(refs[0].references.len(), 2);
    assert_eq!(refs[1].label, "x");
}
