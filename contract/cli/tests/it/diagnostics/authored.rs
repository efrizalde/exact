/// LLP 1088 D4, D7.1, D7.4: refusals that name the fix, each asserted whole.
#[test]
fn authored_refusals_name_the_fix() {
    let refused = |src: &str| {
        let e = contract::compile(src).unwrap_err();
        (e.id, e.message)
    };
    let says = |src: &str, id: &str, message: &str| {
        assert_eq!(refused(src), (id.to_string(), message.to_string()), "{src}");
    };
    // D4: an initializer's scope is said, not guessed at.
    let reads = "a state's initializer runs before any resource answers, and reads only props, injects and earlier states";
    says(
        "type Col = {\n  id: string,\n}\ntype Board = {\n  cols: Col[],\n}\ncomponent App:\n  resource board = loadBoard() as shape Board\n  resource boardX = loadBoard() as shape Board\n  state scrolls = board.cols.map(c => c.id)\n  view:\n    text \"a\"\n",
        "type-initializer-scope",
        &format!("`board` is a resource; {reads}. Derive it from `board`, or keep per-row state in a component used inside `for … in board.cols`"),
    );
    says(
        "component App\n  derive two = 2\n  state n = two\n  view\n    text \"a\"\n",
        "type-initializer-scope",
        &format!("`two` is a derive; {reads}. Make `n` a derive too, or start it from a value and write it in an action"),
    );
    says(
        "component App\n  state a = b\n  state b = 1\n  view\n    text \"a\"\n",
        "type-initializer-scope",
        &format!("`b` is declared after `a`; {reads}: declare `b` above `a`"),
    );
    // A row's state is held to the same scope in its component.
    says(
        "component App\n  view\n    Row(n=1)\ncomponent Row\n  props\n    n: number\n  derive twice = n * 2\n  state x = twice\n  view\n    text \"a\"\n",
        "type-initializer-scope",
        &format!("`twice` is a derive; {reads}. Make `x` a derive too, or start it from a value and write it in an action"),
    );
    // D7.1: the declaration that fits, payload named and typed.
    says(
        "type Task = {\n  id: string,\n  done: bool,\n}\ncomponent App:\n  resource tasks = loadTasks() as shape Task[]\n  action flipTask(id: string):\n    refresh tasks\n  view:\n    column:\n      for t in tasks key=t.id:\n        input type=\"checkbox\" checked=t.done change=flipTask(t.id)\n",
        "analyze-handler-arity",
        "`change=flipTask(t.id)` calls `flipTask` with `t.id` and then the checkbox's new `checked` (bool); declare `action flipTask(id: string, checked: bool)`, or `action flipTask(id: string, checked: bool, event: InputEvent)` for its `InputEvent`",
    );
    says(
        "component App\n  state q = \"\"\n  action setQ\n    q = \"\"\n  view\n    input value=q input=setQ\n",
        "analyze-handler-arity",
        "`input=setQ` calls `setQ` with the field's new `value` (string); declare `action setQ(value: string)`, or `action setQ(value: string, event: InputEvent)` for its `InputEvent`",
    );
    says(
        "component App\n  state n = 0\n  action save(id: string, extra: number)\n    n = 1\n  view\n    button \"s\" press=save(\"a\")\n",
        "analyze-handler-arity",
        "`press=save(\"a\")` calls `save` with `\"a\"` and nothing more; declare `action save(id: string)`, or `action save(id: string, event: MouseEvent)` for its `MouseEvent`",
    );
    // D7.4: the web's spellings, rewritten.
    says(
        "style Card\n  background-color: \"#fff\"\ncomponent App\n  view\n    text \"a\" class=Card\n",
        "syntax-expected-attr",
        "`background-color:` is CSS's declaration; a line of `style Card` is `attr=literal`: write `background-color=\"#fff\"`",
    );
    says(
        "component App\n  state s = \"ab\"\n  view\n    text len(s).toString()\n",
        "type-refused-idiom",
        "`len` is not in Contract: write `x.length`, of text or of a list",
    );
    // LLP 1259.000 §2.3 admits plain strings when a wildcard covers the remaining values.
    says(
        "fn label(f: string) -> string = match f { case \"unread\" => \"Unread\" }\ncomponent App:\n  view:\n    text (label(\"unread\"))\n",
        "type-match-nonexhaustive",
        "`match` on `string` requires a wildcard arm: `_`",
    );
    says(
        "component App:\n  state n = 1\n  view:\n    text (match n { case _ => \"All\" })\n",
        "type-match-subject",
        "exhaustive `match` needs a declared `enum`, string `enum<...>`, `string`, or `resource`/`mutation` outcome, given `number`",
    );
    let not_a_switch = |found: &str| {
        format!("a `match` case is `some(x)` or `none`, found {found}: `match` takes an option; to choose by a value, compare it: `if x == \"a\"` in a view or an action, `x == \"a\" ? a : b` in an expression")
    };
    says(
        "component App\n  state f = 1\n  view\n    match f\n      case 1\n        text \"one\"\n      case none\n        text \"none\"\n",
        "syntax-expected",
        &not_a_switch("number 1"),
    );
    says(
        "component App\n  state f = \"a\"\n  state n = 0\n  action go\n    match f\n      case some(x)\n        n = 1\n      case _\n        n = 2\n  view\n    button \"go\" press=go\n",
        "syntax-expected",
        &not_a_switch("`_`"),
    );
    let idiom = |call: &str| {
        refused(&format!("component App\n  state s = \"a\"\n  state xs = []\n  action go\n    xs = {call}\n  view\n    text s\n"))
    };
    for (call, says) in [
        ("push(xs, s)", "as in `xs = xs.concat([x])`"),
        (
            "replace(s, \"a\", \"b\")",
            "write `s.replaceAll(find, with)`",
        ),
        ("substring(s, 1)", "write `s.slice(start, end)`"),
        ("padStart(s, 2, \"0\")", "LLP 1088 D2 defers it"),
        ("parseInt(s)", "write `parseNumber(s)` for `parseInt`"),
        ("Number(s)", "`none` for anything else"),
        ("random()", "random-rolls.md"),
    ] {
        let (id, message) = idiom(call);
        assert_eq!(id, "type-refused-idiom", "{call}: {message}");
        assert!(message.contains(says), "{call}: {message}");
    }
}
