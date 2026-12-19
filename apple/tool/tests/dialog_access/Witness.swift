import UIKit

func dialogAccessAudit(_ phase: String, _ labels: [String]) {
  guard let witness = argument("--dialog-access-witness") else { return }
  let documents = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
  let destination = documents.appendingPathComponent("dialog-access-\(witness).json")
  do {
    try FileManager.default.createDirectory(at: documents, withIntermediateDirectories: true)
    let old =
      FileManager.default.fileExists(atPath: destination.path)
      ? try JSONDecoder().decode([[String]].self, from: Data(contentsOf: destination))
      : []
    try JSONEncoder().encode(old + [[phase] + labels]).write(to: destination, options: .atomic)
  } catch { preconditionFailure("write dialog accessibility witness: \(error)") }
}

extension DialogHost {
  func auditDialogDetached(_ host: SessionView) {
    auditDialogTree("detached", host)
  }

  func auditDialogInnerCover(_ content: SceneContent) {
    auditDialogTree("inner-cover", content)
  }

  func auditDialogFocus(_ phase: String, _ labels: [String]) {
    var fields = labels
    if phase.hasPrefix("close"), let presenter = hostController() {
      fields.append(presenter.presentedViewController == nil ? "dismissed" : "presented")
    }
    dialogAccessAudit(phase, fields)
  }
}

func auditDialogTree(_ phase: String, _ view: UIView) {
  dialogAccessAudit(
    phase,
    (view.accessibilityElements ?? []).compactMap {
      ($0 as? NSObject)?.accessibilityLabel
    })
}

func presentUnrelatedAccessory(_ presenter: UIViewController, _ session: SessionView) {
  guard argument("--dialog-access-witness")?.hasPrefix("unrelated") == true else { return }
  let accessory = UIViewController()
  let content = UIView()
  content.backgroundColor = .clear
  content.accessibilityViewIsModal = false
  let label = UILabel(frame: CGRect(x: 20, y: 180, width: 240, height: 44))
  label.text = "UIKit accessory"
  label.isAccessibilityElement = true
  content.addSubview(label)
  accessory.view = content
  accessory.modalPresentationStyle = .overCurrentContext
  presenter.definesPresentationContext = true
  presenter.present(accessory, animated: false) { [weak session] in
    if let session { auditDialogTree("unrelated", session) }
  }
}
