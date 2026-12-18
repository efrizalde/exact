import MapKit
import UIKit

let exactModule: ExactModule.Type = MapModule.self

final class MapModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    [
      "landmark-map": ExactNativeFactory(for: MapModule.self) { _, props, events in
        let coordinates = (props["region"] ?? "").split(separator: "|").compactMap { Double($0) }
        precondition(coordinates.count == 3)
        let region = MKCoordinateRegion(
          center: CLLocationCoordinate2D(latitude: coordinates[0], longitude: coordinates[1]),
          span: MKCoordinateSpan(latitudeDelta: coordinates[2], longitudeDelta: coordinates[2]))
        return MapSurface(region, props, events)
      }
    ]
  }
}

final class MapSurface: ExactNativeInstance {
  private let map = TestMap()
  override var view: UIView { map }

  init(_ region: MKCoordinateRegion, _ props: [String: String], _ events: ExactNativeEvents) {
    super.init(events: events)
    map.initial = region
    map.events = events
    map.delegate = map
    setProps(props)
  }

  override func setProps(_ props: [String: String]) {
    map.badge = props["badge"]
    map.setNeedsLayout()
  }
}

final class TestMap: MKMapView, MKMapViewDelegate {
  weak var events: ExactNativeEvents?
  var initial: MKCoordinateRegion?
  private var obstruction: UIEdgeInsets {
    badge == "covered" ? UIEdgeInsets(top: 0, left: 0, bottom: 31, right: 23) : .zero
  }

  var badge: String? {
    didSet {
      guard (oldValue == "covered") != (badge == "covered") else { return }
      // Vary only the page's safe area. The window must stay put.
      let page =
        sequence(first: self as UIResponder, next: { $0.next }).first {
          $0 is UIViewController
        } as? UIViewController
      page?.additionalSafeAreaInsets = obstruction
    }
  }
  private var moving = false
  private var last = ""

  override func layoutSubviews() {
    super.layoutSubviews()
    guard let window, !bounds.isEmpty else { return }
    if let initial {
      self.initial = nil
      verifySurfaceOrder(in: window)
      setRegion(initial, animated: false)
    }
    report()
  }

  func mapView(_ mapView: MKMapView, regionWillChangeAnimated animated: Bool) { moving = true }

  func mapView(_ mapView: MKMapView, regionDidChangeAnimated animated: Bool) {
    moving = false
    report()
  }

  // The lower buttons overlap only the front surface. Moving that surface
  // behind the back one would obscure the upper button in automation.
  private func verifySurfaceOrder(in window: UIWindow) {
    let stage = UIView(frame: window.bounds)
    window.addSubview(stage)
    defer { stage.removeFromSuperview() }
    let back = SceneNativeViewContainer(
      frame: stage.bounds.divided(
        atDistance: stage.bounds.midY, from: .minYEdge
      ).slice)
    let front = SceneNativeViewContainer(frame: stage.bounds)
    let upper = UIButton(frame: CGRect(x: 40, y: 100, width: 44, height: 44))
    let lower = UIButton(frame: CGRect(x: 40, y: stage.bounds.midY + 20, width: 44, height: 44))
    let second = UIButton(frame: lower.frame.offsetBy(dx: 60, dy: 0))
    let covered = UIButton(frame: lower.frame)
    stage.addSubview(covered)
    stage.addSubview(back)
    stage.addSubview(front)
    front.addSubview(upper)
    stage.addSubview(lower)
    stage.addSubview(second)
    for button in [upper, lower, second] {
      let point = button.convert(CGPoint(x: 22, y: 22), to: window)
      precondition(window.hitTest(point, with: nil) === button)
    }
    let entries = [stage, front, back, covered, lower, second]
    let list = nativeViewAutomation(stage, entries, candidates: entries)
    let expected = [lower, second, stage, front, back, covered]
    precondition(list.elementsEqual(expected) { $0 as? UIView === $1 })

    if #available(iOS 17.0, *) {
      let mapGroup = UIView(frame: stage.bounds)
      mapGroup.accessibilityIdentifier = "maps"
      stage.insertSubview(mapGroup, aboveSubview: covered)
      mapGroup.addSubview(back)
      mapGroup.addSubview(front)
      let badges = UIView(frame: lower.frame)
      badges.accessibilityIdentifier = "badges"
      stage.addSubview(badges)
      lower.frame = badges.bounds
      badges.addSubview(lower)
      let grouped = stage.rootAutomationList([
        mapGroup, front, back, covered, badges, lower, second,
      ])
      let order = [badges, second, mapGroup, covered]
      precondition(grouped.elementsEqual(order) { $0 as? UIView === $1 })
    }
  }

  private func report() {
    guard let window, initial == nil, !moving, let badge else { return }
    let safe = convert(safeAreaLayoutGuide.layoutFrame, to: window)
    let expected = window.safeAreaLayoutGuide.layoutFrame.inset(by: obstruction)
    let valid = convert(bounds, to: window) == window.bounds && safe == expected
    let reading =
      valid
      ? String(
        format: "%@ %.5f %.5f %.1f %.1f", badge,
        centerCoordinate.latitude, centerCoordinate.longitude, safe.maxX, safe.maxY)
      : "Map guide \(safe), expected \(expected)"
    guard last != reading else { return }
    last = reading
    DispatchQueue.main.async { [weak self] in
      guard let self, last == reading else { return }
      events?.message(reading)
    }
  }
}
