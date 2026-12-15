// Launch, scheduling and observation are Swift host source, but are not revision application.
const NON_APPLIER: &[&str] = &[
    "App.swift",
    "AppliedTree.swift",
    "Observation.swift",
    "LaunchMark.swift",
    "OriginStartup.swift",
    "Reference.swift",
    "ImageView.swift",
    "ImageLoader.swift",
    // ImageLoad schedules events against the applied snapshot. ImageHost applies the image revision.
    "ImageLoad.swift",
    "Accessibility.swift",
    "TestIdentifiers.swift",
    "Reports.swift",
    "Wake.swift",
    "GestureBridge.swift",
    "LinkOffer.swift",
    // Selection commands post edits through UITextView. They never apply scene revisions.
    "MarkdownMenu.swift",
    "WindowHost.swift",
    "SplitHost.swift",
    "FoldHost.swift",
    "FoldHinge.swift",
    "FoldContinuous.swift",
    "KeyboardHost.swift",
    "GlyphTextView.swift",
    "IbexCarrier.swift",
];
