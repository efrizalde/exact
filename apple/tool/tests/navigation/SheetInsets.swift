import UIKit

private final class SheetPresenter: UIViewController {
  var presented: UIViewController?
  override var presentedViewController: UIViewController? { presented }
}

private final class SheetNavigation: UINavigationController {
  weak var presenter: UIViewController?
  override var presentingViewController: UIViewController? { presenter }
}

extension FoldHostProbeMain {
  // The medium sheet observed in LLP 1263 R9 has a smaller frame than its
  // allocation. The keyboard stays in the window as the sheet changes size.
  static func sheetInsets() {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
    let host = SessionView(frame: window.bounds)
    window.addSubview(host)
    let controller = UIViewController()
    let page = SceneContent(frame: .zero)
    page.tag = 7
    controller.view = page
    host.controllers[42] = controller
    host.addSubview(page)
    page.host = host
    host.top = 0
    let dock: CGFloat = 328
    host.observed = CGRect(x: 0, y: 874 - dock, width: 402, height: dock)

    func sample() {
      let before = probe_owner_calls()
      page.layoutSubviews()
      let deadline = Date(timeIntervalSinceNow: 1)
      while probe_owner_calls() == before && Date() < deadline {
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.005))
      }
      check(probe_owner_calls() > before, "missing sheet report")
    }

    func place(height: CGFloat, gap: CGFloat) {
      let scale = (402 - 2 * gap) / 402
      page.bounds = CGRect(x: 0, y: 0, width: 402, height: height)
      page.center = CGPoint(x: 201, y: 874 - gap - height * scale / 2)
      page.transform = CGAffineTransform(scaleX: scale, y: scale)
      sample()
      let report = probe_owner()
      check(report.width == 402 && report.height == Float(height), "sheet used screen size")
      check(report.safe_area.bottom == 34, "sheet changed local clearance")
      let overlap = Float((dock - gap) / scale)
      print("sheet width \(report.width), gap \(gap), keyboard \(probe_owner_keyboard())")
      check(
        abs(probe_owner_keyboard() - overlap) < 0.01, "keyboard depth outside sheet coordinates")
    }

    let medium: CGFloat = 469 + 2.0 / 3
    place(height: medium, gap: 8)
    place(height: 812, gap: 0)
    place(height: medium, gap: 8)
    host.observed = .zero
    sample()
    check(probe_owner_keyboard() == 0, "scaled sheet kept the dismissed keyboard")

    probe_cover()
    defer { probe_contain() }
    let nav = SheetNavigation(rootViewController: controller)
    nav.modalPresentationStyle = .pageSheet
    check(nav.sheetPresentationController != nil, "missing sheet configuration")
    sample()
    check(probe_owner().cover == 1, "unpresented navigation cleared the covering route")
    let presenter = SheetPresenter()
    nav.presenter = presenter
    presenter.presented = UIViewController()
    sample()
    check(probe_owner().cover == 1, "embedded stack inherited a parent presentation")
    presenter.presented = nav
    sample()
    check(probe_owner().cover == 0, "presented sheet lost its own clearance")
  }
}
