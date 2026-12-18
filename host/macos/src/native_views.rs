//! Link the AppKit module hooks only for selected app capabilities.
use crate::select::SelectedPlan;

pub(crate) fn emit(selected: &SelectedPlan, header: &mut String, swift: &mut String) {
    if !selected.archive_plan.app_modules {
        swift.push_str("@inline(__always) func activateNativeModules(_ view: SessionView) {}\n");
    }
    if selected.archive_plan.app_modules {
        use exact_apple_tool::build::native_views::calls::HEADER;
        if selected.worker_engine {
            header.push_str(&HEADER.replace("exact_app_modules_", "exact_worker_app_modules_"));
            for entry in ["take", "live", "publish", "reply"] {
                swift.push_str(&format!(
                    "let exact_app_modules_{entry} = exact_worker_app_modules_{entry}\n"
                ));
            }
        } else {
            header.push_str(HEADER);
        }
    } else if selected.native_views {
        swift.push_str(exact_apple_tool::build::native_views::calls::VIEW_ONLY_ACK);
    } else {
        swift.push_str("@inline(__always) func completeModuleCommands(_ view: SessionView, _ accepted: Bool) {}\n");
    }
    if selected.native_views {
        swift.push_str(include_str!("../swift/NativeViews.swift"));
    } else {
        swift.push_str(if selected.archive_plan.app_modules {
            "extension SessionView { func disposeAllNativeViews() { AppModuleHost.detach(from: self) } }\n"
        } else {
            "extension SessionView { @inline(__always) func disposeAllNativeViews() {} }\n"
        });
        swift.push_str(
            r#"
@inline(__always) func macNativeView(_ kind: UInt32, _ old: NSView?) -> NSView? { nil }
@inline(__always) func placeNewMacNativeView(_ view: NSView, _ frame: CGRect, _ id: UInt32, _ snapshot: Snapshot) -> Bool { false }
@inline(__always) func configureMacNativeView(_ view: NSView, _ host: SessionView, _ node: ExactSceneNode, _ blocked: Bool) throws -> Bool { false }
@inline(__always) func retireMacNativeView(_ view: NSView) {}
extension SessionView { @inline(__always) var nativeViewWorkPending: Bool { false } }
"#,
        );
    }
}
