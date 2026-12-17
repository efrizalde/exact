import UIKit

final class SettingsModule: ExactModule {
  override class var views: [String: ExactNativeFactory] {
    [
      "settings-rows": ExactNativeFactory(for: Self.self) { _, _, events in
        SettingsInstance(events: events)
      },
      "settings-scope": ExactNativeFactory(for: Self.self) { _, props, events in
        ScopeInstance(props, events)
      },
    ]
  }
}

let exactModule: ExactModule.Type = SettingsModule.self

private final class ScopeInstance: ExactNativeInstance {
  private let control = UISegmentedControl(items: [])
  override var view: ExactNativeView { control }

  init(_ props: [String: String], _ events: ExactNativeEvents) {
    super.init(events: events)
    control.accessibilityLabel = "Scope"
    for (index, key) in ["all", "local"].enumerated() {
      let action = UIAction(title: key.capitalized) { [weak self] _ in self?.events.change(key) }
      action.accessibilityIdentifier = "scope-" + key
      control.insertSegment(action: action, at: index, animated: false)
    }
    apply(props)
  }

  override func setProps(_ props: [String: String]) throws { apply(props) }

  private func apply(_ props: [String: String]) {
    let index = props["mode"] == "local" ? 1 : 0
    if control.selectedSegmentIndex != index { control.selectedSegmentIndex = index }
  }
}

private final class SettingsInstance: ExactNativeInstance {
  let table = Rows(frame: .zero, style: .insetGrouped)
  override var view: ExactNativeView { table }

  override init(events: ExactNativeEvents) {
    super.init(events: events)
    table.didPick = { [weak self] key in self?.events.message(key) }
    table.dataSource = table
    table.delegate = table
  }

  override func destroy() {
    table.didPick = nil
    table.delegate = nil
    table.dataSource = nil
  }
}

private final class Rows: UITableView, UITableViewDataSource, UITableViewDelegate {
  private let rows = [("Profile", "profile"), ("Alerts", "alerts"), ("Unavailable", "unknown")]
  var didPick: ((String) -> Void)?

  func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
    rows.count
  }

  func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
    let cell =
      tableView.dequeueReusableCell(withIdentifier: "row")
      ?? UITableViewCell(style: .default, reuseIdentifier: "row")
    var content = cell.defaultContentConfiguration()
    content.text = rows[indexPath.row].0
    cell.contentConfiguration = content
    cell.accessoryType = .disclosureIndicator
    return cell
  }

  func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
    tableView.deselectRow(at: indexPath, animated: true)
    didPick?(rows[indexPath.row].1)
  }
}
