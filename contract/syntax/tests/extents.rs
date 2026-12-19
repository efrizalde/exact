//! Declaration extents retain their starting diagnostic and identifier positions.
use contract_syntax::{parser, Node};
#[test]
fn an_assignment_keeps_its_identifier_span_and_whole_extent() {
    let file = parser::parse(
        "component App\n  action change\n    missing = 123\n  view\n    text \"ok\"\n",
    )
    .unwrap();
    let contract_syntax::Stmt::Assign { span, .. } = file.components[0].actions[0].body[0] else {
        panic!()
    };
    assert_eq!((span.line, span.col, span.end_col), (3, 5, 12));
    assert_eq!(file.names.extents[&span].end_col, 18);
}
#[test]
fn node_extents_cross_lines_without_consuming_a_sibling_or_trailing_comment() {
    let text = "component App\r\n  view\r\n    column\r\n      text \"é\"\r\n        color=\"red\" // trailing\r\n      text \"next\"\r\n";
    let file = parser::parse(text).unwrap();
    let Node::Element { children, span, .. } = &file.components[0].view[0] else {
        panic!()
    };
    let end = &file.names.extents[span];
    assert_eq!((span.line, span.col, end.line, end.end_col), (3, 5, 6, 18));
    let token = children[0].span();
    let span = token;
    let end = file.names.extents[&token];
    assert_eq!((span.line, span.col, end.line, end.end_col), (4, 7, 5, 20));
    assert_eq!(span.to_string(), "4:7");
    let name = file.names.name(token);
    assert_eq!(
        (name.line, name.col, name.line, name.end_col),
        (4, 7, 4, 11)
    );
}

#[test]
fn declaration_ranges_fit_the_existing_parse_stack() {
    let mut text = String::from("component App\n  view\n");
    for depth in 0..256 {
        text.push_str(&format!("{}column\n", " ".repeat(4 + depth * 2)));
    }
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            parser::parse(&text).unwrap();
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn declaration_ranges_fit_the_existing_match_stack() {
    let mut text = String::from("component App\n  view\n    column\n");
    for depth in 0..254 {
        let indent = " ".repeat(6 + depth * 4);
        text.push_str(&format!("{indent}match some(1)\n{indent}  case some(x)\n"));
    }
    text.push_str(&format!("{}text \"leaf\"\n", " ".repeat(6 + 254 * 4)));
    for depth in (0..254).rev() {
        let indent = " ".repeat(6 + depth * 4);
        text.push_str(&format!(
            "{indent}  case none\n{indent}    text \"other\"\n"
        ));
    }
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            parser::parse(&text).unwrap();
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn if_and_elif_ranges_reach_the_last_else_at_the_view_depth_limit() {
    let mut text = String::from(
        "component App:\n  view:\n    column:\n      if false:\n        text \"a\"\n      elif false:\n        text \"b\"\n      else:\n",
    );
    // The column, if and elif take three sites. The leaf takes the last.
    let mut indent = " ".repeat(8);
    for _ in 0..252 {
        text.push_str(&format!(
            "{indent}if false:\n{indent}  text \"x\"\n{indent}else:\n"
        ));
        indent.push_str("  ");
    }
    text.push_str(&format!("{indent}column\n"));
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            let file = parser::parse(&text).unwrap();
            let Node::Element { children, .. } = &file.components[0].view[0] else {
                panic!()
            };
            let Node::When {
                otherwise, span, ..
            } = &children[0]
            else {
                panic!()
            };
            let end = file.names.extents[span];
            assert_eq!(end.line as usize, text.lines().count());
            assert_eq!(file.names.extents[&otherwise[0].span()], end);

            text.push_str(&format!("{indent}  text \"too deep\"\n"));
            assert_eq!(parser::parse(&text).unwrap_err().id, "syntax-view-depth");
        })
        .unwrap()
        .join()
        .unwrap();
}
