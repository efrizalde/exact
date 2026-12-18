import UIKit
import UniformTypeIdentifiers

final class DocumentRequest {
  private(set) weak var picker: UIDocumentPickerViewController?
  let input: NativeTarget
  private var importing = false
  var active: Bool { picker != nil || importing }

  init(_ picker: UIDocumentPickerViewController, _ input: NativeTarget) {
    self.picker = picker
    self.input = input
  }

  func beginImport(_ controller: UIDocumentPickerViewController) -> Bool {
    guard picker === controller else { return false }
    picker = nil
    importing = true
    return true
  }
}

final class SceneFilePicker: ScenePickerButton, UIDocumentPickerDelegate {
  private var request: DocumentRequest?
  private var types: [UTType] = []
  private var multiple = false

  func apply(_ host: SessionView, _ id: UInt32) {
    guard let snapshot = host.snapshot, let node = snapshot.node(id) else { return }
    if self.host == nil {
      addTarget(self, action: #selector(choose), for: .touchUpInside)
      setTitleColor(.link, for: .normal)
    }
    if let target = request?.input.target,
      target.node != id || target.generation != node.generation || self.host !== host
    {
      request?.picker?.dismiss(animated: false)
      request = nil
    }
    self.host = host
    let label = snapshot.name(id)
    setTitle(label.isEmpty ? "Choose File" : label, for: .normal)
    accessibilityLabel = currentTitle
    isEnabled = node.flags & SceneFlag.disabled == 0 && !snapshot.inert(id)
    let form: ExactSceneFormControl? = snapshot.row(id, .formcontrol)
    multiple = (form?.flags ?? 0) & 32 != 0
    types = PickedFiles.types(snapshot.text(id))
  }

  @objc private func choose() {
    guard request?.active != true, let (owner, target) = presentation() else { return }
    let picker = UIDocumentPickerViewController(forOpeningContentTypes: types, asCopy: true)
    picker.allowsMultipleSelection = multiple
    picker.delegate = self
    request = DocumentRequest(picker, target)
    present(picker, from: owner)
  }

  func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
    guard request?.picker === controller else { return }
    request = nil
  }

  func documentPicker(
    _ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]
  ) {
    guard let request, request.beginImport(controller) else { return }
    guard !urls.isEmpty, multiple || urls.count == 1 else {
      self.request = nil
      return
    }
    Task { [weak self] in
      let result = await Task.detached(priority: .userInitiated) {
        try PickedFiles.copy(urls, under: FileManager.default.temporaryDirectory)
      }.result
      defer {
        if self?.request === request { self?.request = nil }
      }
      switch result {
      case .failure(let error):
        guard let self, self.request === request, self.window != nil else { return }
        self.setTitle(error.localizedDescription, for: .normal)
        UIAccessibility.post(notification: .announcement, argument: error.localizedDescription)
      case .success(let files):
        guard self?.request === request, self?.deliver(request.input, files.payload) == true else {
          let directory = files.directory
          Task.detached { try? FileManager.default.removeItem(at: directory) }
          return
        }
      }
    }
  }
}
