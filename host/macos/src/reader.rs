//! Local documents (LLP 1253.002). The resource key is the same
//! one-based declaration number returned by Core for a live frame.
use exact_pkg_webview::artifact_jail::{ARTIFACT_SANDBOX_CSP, IOS_WK_BLOCK_ALL_RULE_LIST_JSON};
use exact_plan::{EventKind, Plan};
use std::{fs, path::Path};

pub(crate) use exact_core_link::reader::selected;
use exact_schema::NodeType;

/// One-based declaration numbers, shared by all instances of a frame.
pub(crate) fn listeners(plan: &Plan, event: EventKind) -> Vec<usize> {
    plan.nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| {
            node.node_type == NodeType::WebView as u8
                && node
                    .handlers
                    .iter()
                    .any(|id| plan.handler(id).event == event)
        })
        .map(|(index, _)| index + 1)
        .collect()
}

pub(crate) fn documents(
    plan: &Plan,
    app: &Path,
    origin: bool,
) -> Result<Vec<(usize, String)>, String> {
    exact_core_link::reader::documents(plan, app, origin, "macOS", true)
}

pub(crate) fn bundle(docs: &[(usize, String)], resources: &Path) -> Result<(), String> {
    let root = resources.join("WebViews");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    for (key, body) in docs {
        fs::write(root.join(format!("{key}.html")), body).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(crate) fn emit(selected: &crate::build::SelectedPlan, header: &mut String, swift: &mut String) {
    if selected.prewarm_reader {
        swift.push_str(include_str!("../swift/ReaderPreparation.swift"));
        swift.push_str(&format!(
            r#"
@MainActor struct AppReaderPreparation {{
  let next = ExactWebViewPreparation(scripts: {}, rules: {IOS_WK_BLOCK_ALL_RULE_LIST_JSON:?})
  func start() {{ next.start() }}
  func close() {{ next.close() }}
}}
"#,
            !selected.reader_messages.is_empty()
        ));
    } else {
        swift.push_str(
            r#"
struct AppReaderPreparation {
  @inline(__always) func start() {}
  @inline(__always) func close() {}
}
"#,
        );
    }
    if !selected.webview {
        swift.push_str(
            r#"
@inline(__always) func macReaderView(_ kind: UInt32, _ old: NSView?) -> NSView? { nil }
@inline(__always) func closeMacReaders(_ host: SessionView) {}
@inline(__always) func configureMacReader(
  _ view: NSView, _ id: UInt32, _ node: ExactSceneNode, _ snapshot: Snapshot, _ host: SessionView,
  _ testId: String?
) -> Bool { false }
"#,
        );
        return;
    }
    let (owner, result, post) = if selected.worker_engine {
        ("exact_worker", "int32_t", "return exact_worker_webview_sizes(current, sessionID, &target, doc, width, height) >= 0")
    } else {
        (
            "exact_session",
            "bool",
            r#"if exact_session_webview_sizes(current, sessionID, &target, doc, width, height) {
        host.take()
      }
      return true"#,
        )
    };
    header.push_str(&format!(
        "uint32_t {owner}_webview_policy(void *, uint64_t, const ExactSceneTarget *);\n\
         {result} {owner}_webview_sizes(void *, uint64_t, const ExactSceneTarget *, uint32_t, float, float);\n"
    ));
    swift.push_str(&format!("let macReaderPolicy = {owner}_webview_policy\n"));
    swift.push_str(r#"
@MainActor func macReaderView(_ kind: UInt32, _ old: NSView?) -> NSView? {
  guard kind == SceneKind.webview.rawValue else { return nil }
  return old as? ExactWebViewReader ?? ExactWebViewReader(frame: .zero)
}
@MainActor func closeMacReaders(_ host: SessionView) {
  host.readerPreparation.close()
  for case let reader as ExactWebViewReader in host.views.values { reader.detach() }
}
@MainActor func configureMacReader(
  _ view: NSView, _ id: UInt32, _ node: ExactSceneNode, _ snapshot: Snapshot, _ host: SessionView,
  _ testId: String?
) -> Bool {
  guard let reader = view as? ExactWebViewReader else { return false }
  guard let session = host.session, !host.retired else { reader.detach(); return true }
  let sessionID = snapshot.header.session
  var target = ExactSceneTarget(revision: snapshot.header.revision, node: id, generation: node.generation)
  let doc = macReaderPolicy(session, sessionID, &target)
  reader.setAccessibilityIdentifier(testId ?? "")
  reader.setAccessibilityLabel(snapshot.name(id))
  guard doc != 0 else { reader.detach(); return true }
  let source = stringBytes {
    exact_snapshot_side_text(snapshot.raw, SceneTable.webviewsource.rawValue, UInt64(id), $0)
  }
"#);
    if !selected.reader_loads.is_empty() || !selected.reader_messages.is_empty() {
        swift.push_str(r#"  let send: @MainActor (SceneNativeEvent, [UInt32]?, String) -> Bool = { [weak host, weak reader] kind, listeners, value in
    guard let host, let reader, listeners?.contains(doc) != false,
      let current = host.session, !host.retired, host.views[id] === reader,
      let shown = host.snapshot, shown.header.session == sessionID,
      shown.node(id)?.generation == target.generation,
      macReaderPolicy(current, sessionID, &target) == doc else { return true }
    let event = ExactSceneTarget(revision: shown.header.revision, node: id, generation: target.generation)
    guard postAppNativeEvent(current, event, kind.rawValue, value, shown) else {
      return !macCoreOffMain
    }
    host.take()
    return true
  }
"#);
    }
    let scripted = !selected.reader_messages.is_empty();
    if scripted {
        swift.push_str(&format!(
            r#"  let scripted = [UInt32]({:?}).contains(doc)
  let receive: (@MainActor (String?) -> Bool)?
  if scripted {{
    receive = {{ value in
"#,
            selected.reader_messages
        ));
        if selected.reader_closes.is_empty() {
            swift.push_str("      guard let value else { return true }\n");
        } else {
            swift.push_str(&format!(
                "      guard let value else {{ return send(SceneNativeEvent.close, {:?}, \"\") }}\n",
                selected.reader_closes
            ));
        }
        swift.push_str(
            r#"      return send(SceneNativeEvent.message, nil, value)
    }
  } else {
    receive = nil
  }
"#,
        );
    }
    swift.push_str(
        r#"  reader.present(
    session: sessionID, node: id, generation: node.generation, document: doc,
    source: source, width: node.width,
    policy: { [weak host, weak reader] in
      guard let host, !host.retired, let reader, host.views[id] === reader,
        let current = host.session else { return false }
      return macReaderPolicy(current, sessionID, &target) == doc
    },
    resized: { [weak host, weak reader] width, height in
      guard let host, !host.retired, let reader, host.views[id] === reader,
        let current = host.session else { return true }
      "#,
    );
    swift.push_str(post);
    swift.push_str(
        r#"
    },
"#,
    );
    if !selected.reader_loads.is_empty() || scripted {
        swift.push_str(r#"    loaded: "#);
        if selected.reader_loads.is_empty() {
            swift.push_str("nil,\n");
        } else {
            swift.push_str(&format!(
                "{{ send(SceneNativeEvent.load, {:?}, \"\") }},\n",
                selected.reader_loads
            ));
        }
        if scripted {
            swift.push_str("    receive: receive,\n");
        }
    }
    if selected.prewarm_reader {
        swift.push_str("    prepared: host.readerPreparation.next.take,\n");
    }
    let csp = ARTIFACT_SANDBOX_CSP.replace("script-src 'unsafe-inline'", "script-src 'none'");
    let policy = if scripted {
        format!("scripted ? {ARTIFACT_SANDBOX_CSP:?} : {csp:?}")
    } else {
        format!("{csp:?}")
    };
    swift.push_str(&format!(
        "    csp: {policy}, rules: {IOS_WK_BLOCK_ALL_RULE_LIST_JSON:?})\n  return true\n}}\n"
    ));
}
