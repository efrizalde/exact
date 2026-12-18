#[test]
fn a_list_can_group_painted_radio_buttons() {
    let p = contract::compile(r##"component App
  state chosen = "A"
  action choose(value: string)
    chosen = value
  view
    list listStyle="none" role="radiogroup" aria-label="Options"
      for item in ["A", "B"] key=item
        button role="radio" aria-checked=(chosen == item) press=choose(item) background-color="#eeeeee"
          text item
"##).unwrap();
    exact_core_link::admit_ios(&p, false).unwrap();
}
