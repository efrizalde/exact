//! Development faults used by renderer acceptance checks.

/// A behaviour broken on purpose, for a check to refuse (LLP 1177.010 W1). A fault
/// can be injected in a development build only.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderFault {
    /// Only the producer of the last pixel write is visited.
    ArrivalOwnProducerOnly,
    /// An empty arrival list scans every registered producer.
    ArrivalIdleScan,
    /// Arrival replays the already consumed world presentation.
    ArrivalReadsWorld,
    /// A ready wait survives its pending-frame visit.
    ArrivalWaitRetained,
    /// Counted planning repeatedly scans its count index.
    CountPlanningScan,
    /// Equal-pose breaks notify ordinary subscribers.
    BreakNotifiesEveryPose,
    /// A declined counted pipeline validates the pass reads.
    ValidateDeclinedCount,
    /// A sync writes every pose, changed or not.
    UploadWhole,
    /// A slot that did not change keeps the pose it had two syncs ago.
    StalePose,
    /// A look instance is given an entity's pose slot.
    InstanceTakesEntitySlot,
    /// A frame draws every view's overlay.
    OverlayOfEveryView,
    /// A frame holds the renderer's address.
    AddressInFrame,
    /// Records are drawn in the order they were made.
    Unsorted,
    /// A rebuild keeps the handles of the generation that ended.
    RebuildKeepsHandles,
    /// A pose that is removed stays in its slot.
    KeepsRemovedPose,
    /// The generations turn at every present, whatever its tick.
    CountsPresents,
    /// An advance does not read a simulation that started over before it steps.
    AdvanceUnread,
    /// Every view is taken for view zero.
    AllViewsOne,
    /// A retired target keeps what was made for it.
    RetireKeeps,
    /// A change to the draw order rewrites it from the changed place to its end.
    OrderToItsEnd,
    /// A view's overlay is read whole at every sync.
    OverlayReadWhole,
    /// Every pass is drawn from the view's camera.
    PassFromViewCamera,
    /// A depth-only pipeline writes no depth.
    DepthOnlyDry,
    /// Nothing is tested against depth: what is drawn later covers.
    DepthUntested,
    /// Break membership scans the sorted list instead of searching it.
    LinearBreakSearch,
    /// An alpha-blended pipeline replaces what is there.
    BlendIgnored,
    /// A producer's own pose is written into both generations.
    OwnPosesSnap,
    /// An advance runs each view once, after its last present.
    ViewsRunOnce,
    /// A forgotten view keeps its records.
    ForgetKeeps,
    /// A view is drawn and reported upside down.
    ViewMirrored,
    SharedDepth,
    ReadsTwoMatrices,
    PassNamesIgnored,
    ReportFixedSchedule,
    UncheckedAllocation,
    SharedAsleep,
    RemovedSpans,
    PayloadNotUploaded,
    FrameWhole,
    PrepareBeforeCheck,
    TargetAliases,
    OverlayWakesAll,
    TieBySlot,
    PoseScan,
    AddAlphaChanges,
    PhysicalPoseComparison,
    SharedPoseList,
    ProbeEveryMover,
    AllocatingPoseSets,
    EvaluatePoseBeforeLook,
    DensePoseSets,
    ScanFreeRuns,
    AllocateSort,
    PoseRunSlotBySlot,
    OmitMapWriteLookups,
    ExtraPoseLookup,
    PoseRunRepeatsFirst,
    /// A changed look's value is searched for by its key.
    SearchChangedLook,
    /// A world record of an entity is found through the ordered key index.
    RecordKeySearch,
    /// A record that names the payload it named counts that use again.
    RenameUnchanged,
    PixelOptionsAsleep,
    /// A scope's keys are listed from the ordered map alone.
    KeysFromMap,
    /// A frame's byte arena starts empty, whatever the last frame wrote.
    ArenaUnreserved,
    /// A view's frame reserves what the last frame of any view wrote.
    ArenaShared,
    /// A composed schedule omits every effect.
    PostSkipped,
    /// A composed schedule runs effects in reverse declaration order.
    PostReversed,
    /// A composed schedule discards its targets before every frame.
    PostTargetsEveryFrame,
    /// A view with effects asks for a frame while nothing changed.
    PostAlwaysWantsFrame,
    /// An effect-free frame scans and sweeps every retained post target.
    PostSweepEveryFrame,
    /// Sampling pipelines allocate their retained view list before comparing it.
    PostInputsAllocateBeforeCompare,
    /// A producer reads an unsubscribed owner's retained logical pose.
    CachedOwnerPose,
    /// Pose upload ranges are split into individual poses.
    PoseUploadPerRow,
    /// Run encoding probes each row's presence.
    PosePresencePerRow,
    /// Dense sync asks the allocator about each row.
    PoseAllocatorPerRow,
    /// A y-only order rule is evaluated for changes to other pose fields.
    PoseOrderEveryMove,
    /// Dense absence visits are not counted.
    UncountedPoseAbsences,
    /// Latest-generation pending membership reads are not counted.
    UncountedPoseReads,
    /// A dense marked page copies unmarked present rows too.
    PoseDenseAllPresent,
    /// A cached entity owner resolves without checking its generation.
    StaleOwnerGeneration,
    /// A layer write is sent whole in one frame, whatever the bound.
    LayerWriteWhole,
    /// A rebuild asks no producer to write its layers again.
    RebuildAsksNobody,
    /// A frame that writes layer bytes leaves the epoch, so other views do not redraw.
    LayerEpochStill,
    /// Every row of a layer write is taken from the rectangle's first row.
    LayerRowFirst,
    /// The queue of layer writes gives back its room as it drains.
    LayerQueueShrinks,
    /// A rebuild writes each layer in whole rows, whatever the bound.
    RebuildWholeRows,
    /// A blended phase draws its records in the order their batches gave them.
    BlendedUnsorted,
    /// A blended phase orders its records again at every frame.
    BlendedEachFrame,
    /// A blended phase clones each deferred batch's spans to find whether its
    /// order holds.
    BlendedSpansCloned,
    /// A blended phase keeps its orders when a producer's revision wraps.
    BlendedKeptAcrossWrap,
    /// A blended phase visits every view's orders at each frame to drop those
    /// under a wrapped revision.
    BlendedWrapEachFrame,
    /// A record moved in its list by its pose leaves the revision.
    RekeyUnrevised,
    /// Not a fault: each producer's revision is set two short of its limit.
    RevisionNearItsLimit,
    /// Breaks without pose marks are skipped.
    BreakMarksOnly,
    /// Unmarked breaks discover changed pages a second time.
    BreakSecondTraversal,
    /// Restored overlay instances keep their previous pose.
    OverlayKeepsHistory,
    /// Reused or rebuilt buffers upload retired mirror tails.
    RetainedMirrorTails,
    /// Every view writes the first view's storage.
    FrameBufferShared,
    /// Frame pose pairs contain only the current pose.
    FramePoseNowOnly,
    /// Frame readers use the uploaded rotations without admission.
    FramePoseRaw,
    /// Producer motion does not keep the view awake.
    FrameMotionIgnored,
    /// A lit view's statement the renderer cannot keep is dropped, not refused.
    UnlitDropped,
    /// A view asked lit on a renderer with no lit post producer is not refused,
    /// and its frame is.
    LitPostUnchecked,
    /// A session with shader keys installed still sends a module's text.
    TextForKeys,
    /// Shadow passes reject chunks against the eye instead of the fitted sun matrix.
    CameraCullsShadows,
    /// Stable storage order breaks equal-depth pane ties.
    BlendedStorageTie,
    /// A crossing record covers its destination cell alone.
    CullCurrentCellOnly,
    /// Frame geometry cleanup visits every retained scope.
    ScanGeometryScopes,
    /// A renderer that has drawn one view tracks its geometry users, as it
    /// would a second view's.
    GeometryUserSet,
    /// Each frame removes and inserts its view in every geometry it draws.
    GeometryUsersRebuilt,
    /// A set of a geometry's world users left with one user is kept.
    GeometryUserSetKept,
    /// Forgetting a view walks every scope's records and every view's orders.
    ForgetWalksPeers,
    /// A multisampled attachment stays until no target of its size is left.
    MsaaKeptBySize,
    /// A multisampled depth attachment stays after the last view that acquired
    /// it retires.
    MsaaDepthKept,
    /// A view's multisampled acquisitions are found among every view's.
    MsaaScansViews,
    /// A batch on a lazy pipeline examines every waiting pipeline in order.
    LazyPipelineScan,
    /// A renderer drawing schedules for two views tracks no geometry users
    /// until its host asks.
    TrackingLeftToHost,
    /// Tracking started counts each seated view as drawing every geometry,
    /// whatever its recorded last frame drew.
    TrackingFromEveryGeometry,
    /// A rebuild for another target format keeps the generation the renderer holds.
    RetargetInPlace,
    /// The encoded pass's drawability is found again at every frame.
    EncodedPassRescanned,
    /// `frame_lit_scheduled` omits producer-declared depth passes.
    ScheduledSkipsDepthMerge,
    /// Tiled passes omit `SetViewport` and `SetScissor` commands.
    TileViewportSkipped,
    /// Tiled depth targets clear their attachment on every tile instead of only the first.
    AtlasClearsEveryTile,
    /// `PassCamera::Screen` uses the view camera matrix instead of screen-space projection.
    HudUsesViewCamera,
    /// `post.hud` binds and tests against scene depth instead of drawing depth-free.
    HudTestsDepth,
    /// Clip-aware batches ignore record clip rectangles and skip `SetScissor`.
    HudIgnoresClip,
}
