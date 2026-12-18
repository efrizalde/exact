import UIKit

/// Keep an empty field distinct from the month the calendar opens on.
final class SceneDatePicker: ScenePickerButton, UICalendarSelectionSingleDateDelegate,
  UIPopoverPresentationControllerDelegate
{
  private weak var sheet: UINavigationController?
  private weak var selection: UICalendarSelectionSingleDate?
  private var target: NativeTarget?
  private var value: PickerValue?

  func apply(_ view: SessionView, _ id: UInt32) {
    guard let snapshot = view.snapshot else { return }
    if host == nil {
      configuration = .gray()
      addTarget(self, action: #selector(openCalendar), for: .primaryActionTriggered)
    }
    let day = PickerValue(
      isTime: false, text: snapshot.text(id), bounds: snapshot.row(id, .formcontrol))
    if let input = target?.target,
      input.node != id || host !== view || !snapshot.acceptsTarget(id, generation: input.generation)
        || snapshot.inert(id) || day != value
    {
      close()
    }
    host = view
    value = day
    let title =
      day.valid
      ? day.chosen.formatted(
        Date.FormatStyle(date: .abbreviated, time: .omitted, calendar: day.calendar)) : nil
    configuration?.title = title
    configuration?.image = day.valid ? nil : UIImage(systemName: "calendar")
    accessibilityLabel = snapshot.name(id)
    accessibilityValue = title
  }

  override func didMoveToWindow() {
    super.didMoveToWindow()
    if window == nil { close() }
  }

  @objc private func openCalendar() {
    guard sheet == nil, let value, let range = value.availableDays,
      let (owner, input) = presentation()
    else { return }
    let days = UICalendarView()
    days.calendar = value.calendar
    days.timeZone = value.calendar.timeZone
    days.backgroundColor = .systemBackground
    days.availableDateRange = range
    let components = value.calendar.dateComponents([.year, .month, .day], from: value.chosen)
    days.visibleDateComponents = components
    let choice = UICalendarSelectionSingleDate(delegate: self)
    days.selectionBehavior = choice
    choice.selectedDate = value.valid ? components : nil
    let page = UIViewController()
    page.view = days
    page.title = accessibilityLabel
    page.edgesForExtendedLayout = []
    page.navigationItem.rightBarButtonItem = UIBarButtonItem(
      barButtonSystemItem: .cancel, target: self, action: #selector(close))
    let panel = UINavigationController(rootViewController: page)
    panel.modalPresentationStyle = .popover
    panel.preferredContentSize = days.intrinsicContentSize
    panel.presentationController?.delegate = self
    sheet = panel
    selection = choice
    target = input
    present(panel, from: owner)
  }

  func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
    if presentationController.presentedViewController === sheet { close() }
  }

  @objc private func close() {
    let panel = sheet
    sheet = nil
    target = nil
    selection = nil
    if panel?.presentingViewController != nil { panel?.dismiss(animated: true) }
  }

  func dateSelection(_ selection: UICalendarSelectionSingleDate, didSelectDate day: DateComponents?)
  {
    guard self.selection === selection, let sheet, sheet.presentingViewController != nil,
      !sheet.isBeingDismissed, let target
    else { return }
    close()
    if let day, let text = value?.selectedDay(day) { deliver(target, text) }
  }
}
