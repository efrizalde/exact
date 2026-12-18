import UIKit

final class WalkKeyboard {
  private var observers = [NSObjectProtocol]()
  private(set) var shows = 0, hides = 0
  init() {
    let center = NotificationCenter.default
    observers = [
      center.addObserver(
        forName: UIResponder.keyboardDidShowNotification, object: nil, queue: .main
      ) { [weak self] _ in self?.shows += 1 },
      center.addObserver(
        forName: UIResponder.keyboardWillHideNotification, object: nil, queue: .main
      ) { [weak self] _ in self?.hides += 1 },
    ]
  }
  deinit { observers.forEach(NotificationCenter.default.removeObserver) }
}

#if FIELD
  extension FrameObserver {
    func editField(_ host: SessionView, named label: String = "Edit") -> UITextField? {
      host.views.values.first { $0.accessibilityLabel == label } as? UITextField
    }
    func selection(_ field: UITextField) -> [Int] {
      guard let range = field.selectedTextRange else { return [] }
      return [
        field.offset(from: field.beginningOfDocument, to: range.start),
        field.offset(from: field.beginningOfDocument, to: range.end),
      ]
    }

    func completeField(_ field: UITextField, _ host: SessionView, seed: String?) {
      if seed == "omit" {
        field.removeTarget(host, action: nil, for: .editingDidEnd)
      }
      #if FIELD_CHANGE && (CAPTURED_SHOWN || CANVAS_FIELD_EVENTS)
        if seed == "capture" {
          let id = UInt32(clamping: field.tag)
          let hadCapture = host.changeDrafts[id]?.capture.isSecure == true
          walk[walk.count - 1]["completionCaptureSeed"] = hadCapture && !field.isSecureTextEntry
          host.changeDrafts[id]?.capture = FieldCapture()
        }
      #endif
      field.resignFirstResponder()
    }

    func walkFieldReturn(_ name: String, _ step: [String: String], _ h: SessionView) throws {
      guard
        let field = h.views.values.compactMap({ $0 as? UITextField })
          .first(where: { $0.accessibilityLabel == name })
      else {
        throw NSError(domain: "Return needs a mounted editor named \(name)", code: 1)
      }
      let id = UInt32(clamping: field.tag)
      #if CAPTURED_SHOWN
        let current = step["older-return-generation"] == nil ? nil : h.snapshot
        defer { if let current { h.snapshot = current } }
        if let fixture = step["older-return-generation"] {
          guard let current, let node = current.node(id), node.generation > 0 else {
            throw NSError(domain: "the older Return needs a mounted field generation", code: 1)
          }
          let older = try olderFieldSnapshot(current, node, fixture)
          h.snapshot = older
          walk[walk.count - 1]["returnGeneration"] = older.node(id)?.generation
        }
      #endif
      #if FIELD_CHANGE && (CAPTURED_SHOWN || CANVAS_FIELD_EVENTS)
        if step["expire-field-draft"] != nil {
          guard let draft = h.changeDrafts[id], var owner = draft.owner,
            owner.target.generation == h.snapshot?.node(id)?.generation
          else { throw NSError(domain: "stale draft needs a current owner first", code: 1) }
          owner.target.generation &+= 1
          h.changeDrafts[id] = FieldChangeDraft(
            original: draft.original, owner: owner, capture: draft.capture)
          walk[walk.count - 1]["staleDraftGeneration"] = owner.target.generation
        }
      #endif
      let baseline = h.fieldValues[id]
      let omitSettlement = step["omit-return-settlement"] != nil
      if omitSettlement {
        guard let baseline, let value = field.text, value != baseline else {
          throw NSError(domain: "the Return seed needs an undispatched draft", code: 1)
        }
        h.fieldValues[id] = value
      }
      if let seed = step["unposted-capture-seed"] {
        guard h.unpostedFieldCapture(field, matching: field.text ?? "")?.isSecure == true else {
          throw NSError(domain: "the Return seed needs the held buffer", code: 1)
        }
        if seed == "drop" { h.clearUnpostedFieldCapture(field) }
      }
      let keepsUIKitReturn = field.delegate?.textFieldShouldReturn?(field) ?? true
      walk[walk.count - 1]["keepsUIKitReturn"] = keepsUIKitReturn
      if step["commit-default-return"] != nil, keepsUIKitReturn {
        guard field.markedTextRange != nil else {
          throw NSError(domain: "the keyboard needs a marked candidate to confirm", code: 1)
        }
        field.unmarkText()
        field.delegate?.textFieldDidChangeSelection?(field)
        walk[walk.count - 1]["committedBuffer"] = field.text
        field.sendActions(for: .editingChanged)
      }
      if step["repeat-return"] != nil { _ = field.delegate?.textFieldShouldReturn?(field) }
      if let name = step["return-other-field"] {
        guard
          let other = h.views.values.compactMap({ $0 as? UITextField }).first(where: {
            $0.accessibilityLabel == name
          }), let text = field.text, h.fieldValues[id] == text,
          h.acknowledgement == nil, h.postedRuns == 0, h.dirtyFields[id] == nil
        else { throw NSError(domain: "the two Returns need acknowledged edits", code: 1) }
        if step["hold-first-field"] == "yes" { h.dirtyFields[id] = text }
        walk[walk.count - 1]["heldFirstFieldEdit"] = h.dirtyFields[id] != nil
        if let later = step["second-return-buffer"] {
          field.text = later
          field.sendActions(for: .editingChanged)
          _ = field.delegate?.textFieldShouldReturn?(field)
        }
        _ = other.delegate?.textFieldShouldReturn?(other)
      }
      #if CLOCK && CAPTURED_CLOCK
        if step["wake-after-return"] != nil {
          let checkpoint = walk.count - 1
          DispatchQueue.main.async {
            guard let arm = h.wake.arm else { return }
            self.walk[checkpoint]["wakeHadPostedCompletion"] = h.postedRuns == 1
            h.wake.fire(h, arm, now: hostNow() + 60_000)
            self.walk[checkpoint]["wakeAppliedChange"] = h.views.values.contains {
              ($0 as? UILabel)?.text == "Change: Typed (1)"
            }
          }
        }
      #endif
      if let value = step["inspect-unposted-capture"] {
        walk[walk.count - 1]["unpostedCapture"] =
          h.unpostedFieldCapture(field, matching: value) != nil
        walk[walk.count - 1]["returnRefusal"] = h.failure?.text
      }
      if omitSettlement { h.fieldValues[id] = baseline }
    }

    #if CAPTURED_SHOWN
      private func olderFieldSnapshot(
        _ current: Snapshot, _ node: ExactSceneNode, _ source: String
      ) throws -> Snapshot {
        guard
          var fixture = try JSONSerialization.jsonObject(with: Data(source.utf8))
            as? [String: Any]
        else { throw NSError(domain: "the older field revision must be an object", code: 1) }
        let header = current.header
        fixture["header"] = [
          "session": header.session, "revision": header.revision, "base": 0,
          "schema": header.schema, "generation": header.generation, "whole": 1,
          "tables": header.tables, "roots": 1,
        ]
        fixture["nodes"] = [
          [
            "node": node.node, "generation": node.generation - 1, "kind": node.kind,
            "flags": node.flags, "x": node.x, "y": node.y, "width": node.width,
            "height": node.height, "children_offset": 1, "children_count": 0,
          ]
        ]
        fixture["children"] = [node.node]
        let data = try JSONSerialization.data(withJSONObject: fixture)
        guard
          let raw = data.withUnsafeBytes({ bytes in
            exact_revision_fixture(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count)
          })
        else { throw NSError(domain: "the older field revision did not decode", code: 1) }
        let older = Snapshot()
        try older.apply(Revision(raw))
        older.authority = current.authority
        return older
      }
    #endif
  }
#endif
