use super::{exercise_window, fs, workspace_root};

#[test]
#[ignore = "builds a signed macOS reader and exercises WebKit and Core layout"]
fn bundled_reader_resizes_and_blocks_scripts() {
    exercise_reader(false);
}

#[test]
#[ignore = "builds an AppKit mailbox and measures bundled and changing WebKit bodies"]
fn list_reader_resizes_and_blocks_scripts_on_worker() {
    exercise_reader(true);
}

fn exercise_reader(worker: bool) {
    let out = workspace_root().join(if worker {
        "target/macos-worker-reader-window"
    } else {
        "target/macos-reader-window"
    });
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"Reader","id":"org.example.reader"},"host":{"macos":{"prewarmReader":true}}}"#,
    )
    .unwrap();
    let mut source = r#"component App:
  state loads = 0
  state showing = true
  state active = false
  state answer = ""
  state finished = 0
  state letter = "<script>parent.postMessage('first ✓','*')</script>"
  action start:
    active = true
  action reply:
    letter = "<script>parent.postMessage('second','*')</script>"
  action heard(data: string):
    answer = answer + data
  action finishedLoad:
    finished = finished + 1
  action closed:
    active = false
  state body = "data:text/html,%3Cstyle%3Ebody{margin:0;height:90px}%3C/style%3EShort"
  action reveal:
    loads = loads + 1
  action next:
    body = "data:text/html;charset=utf-8,%3Cstyle%3Ebody{margin:0;height:218px}%3C/style%3EReply%20%E2%9C%93%3Cscript%3Edocument.body.innerText='ran'%3C/script%3E"
  action invalid:
    body = "https://example.invalid/remote"
  action reset:
    body = "data:text/html;base64,PHN0eWxlPmJvZHl7bWFyZ2luOjA7aGVpZ2h0OjYycHh9PC9zdHlsZT5SZXNldA=="
  action toggle:
    showing = !showing
  view:
    column width="100%":
      button press=toggle testId="toggle":
        text "Toggle"
      button press=next testId="next":
        text "Next"
      button press=invalid testId="invalid":
        text "Unsupported"
      button press=reset testId="reset":
        text "Reset"
      text `${loads}` testId="loads"
      iframe src=body sandbox="" width="100%" testId="inline" load=reveal
      if showing:
        iframe "/message.html" sandbox="" width="100%" testId="message"
      button press=start testId="start":
        text "Start"
      button press=reply testId="reply":
        text "Reply"
      text answer testId="answer"
      text `${finished}` testId="finished"
      if active:
        iframe `data:text/html;charset=utf-8,${encodeURIComponent(letter)}` sandbox="allow-scripts" message=heard close=closed load=finishedLoad testId="guest" width=320 height=64
"#.to_owned();
    if worker {
        source = source.replace(
            "  state showing",
            "  state rows = range(200)\n  state showing",
        );
        source.push_str(
            r#"      list virtualized=true width="100%" height=128 testId="rows":
        for i in rows key=`row-${i}`:
          row width="100%" height=32 testId=`row-${i}`:
            text `Message ${i}`
"#,
        );
    }
    fs::write(app.path().join("app.contract"), source).unwrap();
    fs::write(app.path().join("message.html"), r#"<style>
body { margin: 0 } p { margin: 0; height: 312px }
@media (max-width: 440px) {
  body { height: 80px; border: 6px solid }
  p { height: 100px }
}
@media (min-width: 441px) and (max-width: 500px) { p { height: 486px } }
@media (min-width: 501px) and (max-width: 550px) {
  p { position: absolute; top: 50px; height: 140px }
}
@media (min-width: 551px) and (max-width: 625px) { p { float: left; height: 150px } }
@media (min-width: 626px) and (max-width: 675px) { p { margin: 23px 0 37px; height: 100px } }
@media (min-width: 676px) and (max-width: 725px) {
  html { padding: 7px 0 31px; border: 3px solid }
  p { height: 100.25px }
}
@media (min-width: 726px) and (max-width: 775px) { html { height: 100% } }
</style><p><a href="about:blank#jump">Local message</a></p><script>document.body.innerHTML = 'Script ran'</script>"#).unwrap();
    let _home = exercise_window(
        app.path(),
        &out,
        "Reader",
        &include_str!("../ReaderWindow.swift").replace("expectWorker", &worker.to_string()),
        false,
    );
}

#[test]
#[ignore = "checks WebKit's fixed content and CSS viewports inside a mounted AppKit reader"]
fn webkit_viewport_tracks_the_readers_own_safe_area() {
    let app = tempfile::tempdir().unwrap();
    fs::write(
        app.path().join("app.json"),
        r#"{"app":{"name":"ReaderEdges","id":"org.example.readeredges"}}"#,
    )
    .unwrap();
    fs::write(app.path().join("app.contract"), r#"component App:
  view:
    column width="100%" height="100%":
      iframe "/message.html" sandbox="" width="100%" height=130 position="absolute" bottom=10 testId="message"
"#).unwrap();
    fs::write(
        app.path().join("message.html"),
        r#"<style>
body { margin: 0 }
footer { position: fixed; inset: auto 0 0; height: 10px }
</style>
<footer></footer><div style="height:100lvh"></div><div style="height:100svh"></div>"#,
    )
    .unwrap();
    exercise_window(
        app.path(),
        &workspace_root().join("target/macos-reader-edges"),
        "ReaderEdges",
        include_str!("Edges.swift"),
        false,
    );
}
