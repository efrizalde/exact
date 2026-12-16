use super::*;

#[test]
fn typescript_source_errors_preserve_bounded_codes_in_contract_failure() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(
        dir.0.join("app.contract"),
        r#"fn failureCode(f: Failure?) -> string = match f {
  case some(x) => x.code,
  case none => ""
}

component App:
  resource syncItem = getSync() as shape string else empty()
  resource asyncItem = getAsync() as shape string else empty()
  resource plainItem = getPlain() as shape string else empty()
  resource emptyItem = getEmpty() as shape string else empty()
  resource nonStringItem = getNonString() as shape string else empty()
  resource overlongItem = getOverlong() as shape string else empty()
  mutation saved as shape string
  action runSave:
    send saved = saveItem()
  view:
    column:
      text failureCode(failure(syncItem)) testId="sync"
      text failureCode(failure(asyncItem)) testId="async"
      text failureCode(failure(plainItem)) testId="plain"
      text failureCode(failure(emptyItem)) testId="empty"
      text failureCode(failure(nonStringItem)) testId="non-string"
      text failureCode(failure(overlongItem)) testId="overlong"
      text failureCode(failure(saved)) testId="mutation"
      button press=runSave testId="save":
        text "Save"
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.ts"),
        r#"function tagged(msg: string, code: unknown): Error {
  const err = new Error(msg) as Error & { code?: unknown; reason?: unknown };
  err.code = code;
  err.reason = code;
  return err;
}

export function getSync(): string {
  throw tagged("a test failure", "XX000");
}

export async function getAsync(): Promise<string> {
  await null;
  throw tagged("async test failure", "XX000");
}

export function getPlain(): string {
  throw new Error("plain");
}

export function getEmpty(): string {
  throw tagged("empty", "");
}

export function getNonString(): string {
  throw tagged("non-string", 123);
}

export function getOverlong(): string {
  throw tagged("overlong", "A".repeat(65));
}

export function saveItem(): string {
  throw tagged("mutation failure", "E_CONFLICT");
}
"#,
    )
    .unwrap();
    std::fs::write(
        dir.0.join("app.test.contract"),
        r#"test "failures preserve bounded source codes":
  clock data
  expect text "sync" == "XX000"
  expect text "async" == "XX000"
  expect text "plain" == "error"
  expect text "empty" == "error"
  expect text "non-string" == "error"
  expect text "overlong" == "error"
  tap "save"
  clock data
  expect text "mutation" == "E_CONFLICT"
"#,
    )
    .unwrap();

    let outcome = exact_test(&dir.0, "app.test.contract");
    assert!(
        outcome.findings.is_empty(),
        "source error code contract test must pass: {:?}",
        outcome.findings
    );
    assert_eq!(outcome.text, "1 tests, 0 failed");
}
