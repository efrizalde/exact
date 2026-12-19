package exact.android

import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.RenderNode
import android.text.StaticLayout
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import java.nio.charset.StandardCharsets

const val KIND_BOX = 0
const val KIND_TEXT = 1
const val KIND_PRESSABLE = 2
const val KIND_BUTTON = 3
const val KIND_FIELD = 4
const val KIND_SCROLL = 5
const val KIND_IMAGE = 6
const val KIND_VIDEO = 7
const val KIND_SVG = 8
const val KIND_NATIVE_VIEW = 9
const val VECTOR_TAIL_MAGIC = 0x45585643

const val FLAG_PRESSABLE = 1 shl 0
const val FLAG_EDITABLE = 1 shl 1
const val FLAG_FOCUSABLE = 1 shl 2
const val FLAG_SCROLLS = 1 shl 3
const val FLAG_DISABLED = 1 shl 4
const val FLAG_FIELD_POLICY = 1 shl 5
const val FLAG_FIELD_READONLY = 1 shl 9
const val FLAG_FIELD_INPUT = 1 shl 10
const val FLAG_FIELD_CHANGE = 1 shl 11
const val FLAG_FIELD_FOCUS = 1 shl 12
const val FLAG_FIELD_BLUR = 1 shl 13
const val FLAG_FIELD_SUBMIT = 1 shl 16
const val FLAG_FIELD_BARE = 1 shl 17
const val FLAG_FIELD_MULTILINE = 1 shl 19
const val FLAG_AX_SELECTED = 1 shl 20
const val FLAG_AX_CHECKED = 1 shl 21
const val FLAG_AX_PRESSED = 1 shl 22
const val FLAG_AX_EXPANDED = 1 shl 23
const val FLAG_AX_HIDDEN = 1 shl 24
const val FLAG_COVERED = 1 shl 25
const val FLAG_DIALOG_ROOT = 1 shl 26
const val FLAG_AX_LIVE_POLITE = 1 shl 27
const val FLAG_AX_LIVE_ASSERTIVE = 1 shl 28
const val FLAG_AX_LIVE_OFF = FLAG_AX_LIVE_POLITE or FLAG_AX_LIVE_ASSERTIVE
const val FLAG_AX_INVALID = 1 shl 29
const val FLAG_AX_VALUED = 1 shl 30
const val FLAG_AX_COLLAPSED = 1 shl 31

// Optional `AXVL` range-value tail magic (`"AXVL"`), range bound, and sheet presentation ordinal.
const val AX_VALUE_TAIL_MAGIC = 0x4C565841
const val AX_VALUE_MAX = 1_000_000
const val PRESENTATION_SHEET = 1

// Flags that affect HWUI canvas drawing so pure ARIA state flips do not dirty RenderNodes (P1).
private const val VISUAL_FLAGS_MASK = FLAG_SCROLLS or FLAG_COVERED or FLAG_DIALOG_ROOT

// Bitmask flags recorded in `SceneState.axStateChanged` for targeted virtual accessibility
// state-change events when accessibility services are active.
const val AX_CHANGE_EXPANDED = 1 shl 0
const val AX_CHANGE_INVALID = 1 shl 1
const val AX_CHANGE_CHECKED = 1 shl 2
const val AX_CHANGE_STATE = 1 shl 3
const val AX_CHANGE_VALUE = 1 shl 4

// Opacity and alpha thresholds used consistently across occlusion and accessibility invalidation (P11).
const val OPAQUE_ALPHA_THRESHOLD = 0xF0
const val OPAQUE_OPACITY_THRESHOLD = 0.99f

// Maximum scene depth supported across Android traversals and ancestor walks,
// matching the Contract parser's 256-level nesting ceiling.
const val MAX_SCENE_DEPTH = 256

// Canonical `exact_scene::Role` wire ordinals (`scene/tables/scene.json`).
const val ROLE_NONE = 0
const val ROLE_TEXT = 1
const val ROLE_HEADING = 2
const val ROLE_BUTTON = 3
const val ROLE_TEXTBOX = 4
const val ROLE_LIST = 5
const val ROLE_IMAGE = 6
const val ROLE_ALERT = 7
const val ROLE_CHECKBOX = 15
const val ROLE_COMBOBOX = 18
const val ROLE_LINK = 39
const val ROLE_LISTBOX = 40
const val ROLE_LOG = 42
const val ROLE_MENU = 47
const val ROLE_MENUITEM = 49
const val ROLE_MENUITEM_CHECKBOX = 50
const val ROLE_MENUITEM_RADIO = 51
const val ROLE_OPTION = 55
const val ROLE_PROGRESSBAR = 57
const val ROLE_RADIO = 58
const val ROLE_SEARCHBOX = 66
const val ROLE_SLIDER = 70
const val ROLE_SPINBUTTON = 71
const val ROLE_STATUS = 72
const val ROLE_SWITCH = 77
const val ROLE_TAB = 78
const val ROLE_TABLIST = 80

const val FIT_FILL = 0
const val FIT_CONTAIN = 1
const val FIT_COVER = 2
const val FIT_NONE = 3
const val FIT_SCALE_DOWN = 4

const val MASK_GEOM = 1 shl 0
const val MASK_PAINT = 1 shl 1
const val MASK_TEXT_STYLE = 1 shl 2
const val MASK_CLIP = 1 shl 3
const val MASK_SCROLL = 1 shl 4
const val MASK_CHILDREN = 1 shl 5
const val MASK_TEXT_STR = 1 shl 6
const val MASK_META_STR = 1 shl 7

const val ENTRIES_TAIL_MAGIC = 0x454E5452

class SceneNode(var id: Int) {
    var generation: Int = 0
    var kind: Int = KIND_BOX
    var role: Int = 0
    var flags: Int = 0
    var parentId: Int = 0
    var x: Float = 0f
    var y: Float = 0f
    internal var layoutSample: DoubleArray? = null
    var width: Float = 0f
    var height: Float = 0f

    var bgColor: Int = 0
    var borderTop: Float = 0f
    var borderRight: Float = 0f
    var borderBottom: Float = 0f
    var borderLeft: Float = 0f
    var borderColorTop: Int = 0
    var borderColorRight: Int = 0
    var borderColorBottom: Int = 0
    var borderColorLeft: Int = 0
    var radiusTL: Float = 0f
    var radiusTR: Float = 0f
    var radiusBR: Float = 0f
    var radiusBL: Float = 0f

    var textColor: Int = 0
    val hasTextColor: Boolean get() = (textFlags and 16) != 0
    var fontSize: Float = 0f
    var fontWeight: Int = 400
    var fontFamily: Int = 0
    var textFlags: Int = 0
    var maxLines: Int = 0
    val isPointerNone: Boolean get() = (textFlags and 32) != 0
    val italic: Boolean get() = (textFlags and 2) != 0
    val singleLine: Boolean get() = (textFlags and 64) != 0
    val ellipsize: Boolean get() = (textFlags and 128) != 0

    fun layoutText(source: String): String =
        if (singleLine) source.replace('\n', ' ').replace('\r', ' ') else source

    var lineHeight: Float = 0f
    var textAlign: Int = 0
    val tabularNums: Boolean get() = (textFlags and 1) != 0
    var opacity: Float = 1f
    var objectFit: Int = FIT_FILL

    var clipEnabled: Boolean = false
    var clipX: Float = 0f
    var clipY: Float = 0f
    var clipW: Float = 0f
    var clipH: Float = 0f

    var contentWidth: Float = 0f
    var contentHeight: Float = 0f
    var reportsScrollX: Boolean = false
    val reportOffset: Float get() = if (reportsScrollX) scrollX else scrollY
    var quietLo: Float = Float.POSITIVE_INFINITY
    var quietHi: Float = Float.NEGATIVE_INFINITY
    var inert: Boolean = false
    var axValue: Int = 0
    internal var lastApplyStamp: Long = 0

    var children: IntArray = EMPTY_INTS
    var text: String = ""
    var label: String = ""
    var testId: String = ""
    var imageUrl: String = ""
    var placeholder: String = ""
    internal var fieldHints: FieldHints? = null
    internal var mountedAt = 0L
    internal var motion: CanvasMotion? = null
    var gestureSpec: String = ""
    var gestureStyleMask: Int = 0
    var gestureAuthoredTx: Float = 0f
    var gestureAuthoredTy: Float = 0f
    var gestureAuthoredScale: Float = 1f
    var gestureAuthoredRot: Float = 0f
    var gestureAuthoredOpacity: Float = 1f
    var gestureAuthoredHeight: Float = 0f
    var isReorderHandle: Boolean = false
    var reorderHandleDisabled: Boolean = false
    var reorderRowNode: Int = 0
    var reorderListNode: Int = 0

    // Platform-owned scroll state for scrollable containers.
    var scrollX: Float = 0f
    var scrollY: Float = 0f

    // Cached HWUI display list for list rows and static panels.
    var renderNode: RenderNode? = null
    var renderDirty: Boolean = true

    // Cached StaticLayout & single-line fast-path metrics for text nodes.
    var cachedLayout: StaticLayout? = null
    var cachedLayoutWidthPx: Int = -1
    var singleLineState: Int = 0 // 0=unknown, 1=single-line drawText, 2=needs StaticLayout
    var singleLineWidthPx: Float = 0f

    // Cached BitmapShader for rounded image nodes.
    var cachedShader: BitmapShader? = null
    var cachedShaderBmp: Bitmap? = null
    var cachedShaderW: Float = -1f
    var cachedShaderH: Float = -1f
    var cachedShaderFit: Int = -1

    val isScrollable: Boolean get() = (flags and FLAG_SCROLLS) != 0
    val isPressable: Boolean get() = (flags and FLAG_PRESSABLE) != 0
    val isEditable: Boolean get() = (flags and FLAG_EDITABLE) != 0 || kind == KIND_FIELD
    val isDisabled: Boolean get() = (flags and FLAG_DISABLED) != 0
    val isFieldReadonly: Boolean get() = (flags and FLAG_FIELD_READONLY) != 0
    val isReadonlyField: Boolean get() = isFieldReadonly
    val hasFieldPolicy: Boolean get() = (flags and FLAG_FIELD_POLICY) != 0
    val listensFieldFocus: Boolean get() = (flags and FLAG_FIELD_FOCUS) != 0
    val listensFieldBlur: Boolean get() = (flags and FLAG_FIELD_BLUR) != 0
    val acceptsSubmit: Boolean get() = (flags and FLAG_FIELD_SUBMIT) != 0
    val isFieldBare: Boolean get() = (flags and FLAG_FIELD_BARE) != 0
    val isFieldMultiline: Boolean get() = (flags and FLAG_FIELD_MULTILINE) != 0
    val isAxSelected: Boolean get() = (flags and FLAG_AX_SELECTED) != 0
    val isAxChecked: Boolean get() = (flags and FLAG_AX_CHECKED) != 0
    val isAxPressed: Boolean get() = (flags and FLAG_AX_PRESSED) != 0
    val isAxExpanded: Boolean get() = (flags and FLAG_AX_EXPANDED) != 0
    val isAxHidden: Boolean get() = (flags and FLAG_AX_HIDDEN) != 0
    val isCovered: Boolean get() = (flags and FLAG_COVERED) != 0
    val isDialogRoot: Boolean get() = (flags and FLAG_DIALOG_ROOT) != 0
    val isAxLiveOff: Boolean get() = (flags and FLAG_AX_LIVE_OFF) == FLAG_AX_LIVE_OFF
    val isAxLivePolite: Boolean get() = (flags and FLAG_AX_LIVE_OFF) == FLAG_AX_LIVE_POLITE
    val isAxLiveAssertive: Boolean get() = (flags and FLAG_AX_LIVE_OFF) == FLAG_AX_LIVE_ASSERTIVE
    val isAxLive: Boolean get() = LiveRegionTracker.liveRegionModeOf(this) != 0
    val isAxInvalid: Boolean get() = (flags and FLAG_AX_INVALID) != 0
    val isAxValued: Boolean get() = (flags and FLAG_AX_VALUED) != 0
    val isAxCollapsed: Boolean get() = (flags and FLAG_AX_COLLAPSED) != 0 && !isAxExpanded
    val maxScrollX: Float get() = (contentWidth - width).coerceAtLeast(0f)
    val maxScrollY: Float get() = (contentHeight - height).coerceAtLeast(0f)
    val canScrollX: Boolean get() = isScrollable && maxScrollX > 0.5f
    val canScrollY: Boolean get() = isScrollable && maxScrollY > 0.5f

    fun reset(newId: Int) {
        layoutSample = null
        id = newId
        generation = 0; kind = KIND_BOX; role = 0; flags = 0; parentId = 0
        x = 0f; y = 0f; width = 0f; height = 0f
        bgColor = 0; borderTop = 0f; borderRight = 0f; borderBottom = 0f; borderLeft = 0f
        borderColorTop = 0; borderColorRight = 0; borderColorBottom = 0; borderColorLeft = 0
        radiusTL = 0f; radiusTR = 0f; radiusBR = 0f; radiusBL = 0f
        textColor = 0; fontSize = 0f; fontWeight = 400; fontFamily = 0; textFlags = 0; maxLines = 0; lineHeight = 0f
        textAlign = 0; opacity = 1f; objectFit = FIT_FILL
        clipEnabled = false; clipX = 0f; clipY = 0f; clipW = 0f; clipH = 0f
        contentWidth = 0f; contentHeight = 0f
        reportsScrollX = false
        quietLo = Float.POSITIVE_INFINITY; quietHi = Float.NEGATIVE_INFINITY
        inert = false; axValue = 0; lastApplyStamp = 0; children = EMPTY_INTS
        text = ""; label = ""; testId = ""; imageUrl = ""; placeholder = ""
        fieldHints = null
        motion = null
        gestureSpec = ""
        gestureStyleMask = 0; gestureAuthoredTx = 0f; gestureAuthoredTy = 0f
        gestureAuthoredScale = 1f; gestureAuthoredRot = 0f; gestureAuthoredOpacity = 1f; gestureAuthoredHeight = 0f
        isReorderHandle = false; reorderHandleDisabled = false; reorderRowNode = 0; reorderListNode = 0
        scrollX = 0f; scrollY = 0f; renderDirty = true
        cachedLayout = null; cachedLayoutWidthPx = -1; singleLineState = 0; singleLineWidthPx = 0f
        cachedShader = null; cachedShaderBmp = null; cachedShaderW = -1f; cachedShaderH = -1f; cachedShaderFit = -1
    }

    companion object {
        val EMPTY_INTS = IntArray(0)
    }
}

class SceneState : PlacementOwner() {
    internal val layoutMotion = LayoutMotion(this)
    internal val transforms = ExactTransforms()
    internal val gradients = ExactGradients()
    var revision: Long = 0L
    var generation: Int = 0
    var roots: IntArray = SceneNode.EMPTY_INTS
    val nodes = HashMap<Int, SceneNode>(512)
    val imageNodesByUrl = HashMap<String, MutableSet<Int>>(128)
    val editableIds = HashSet<Int>(8)
    internal var autofocusRequests: ArrayList<Int>? = null
    private var _liveRegionIds: HashSet<Int>? = null
    private var _axTouchedIds: HashSet<Int>? = null
    private var _axStateChanged: HashMap<Int, Int>? = null
    /** Node IDs with an active live-region mode (`isAxLive == true`), allocated lazily when accessibility is active (P9). */
    val liveRegionIds: Set<Int> get() = _liveRegionIds ?: emptySet()
    /** Node IDs touched in the latest delta; populated only when [trackAccessibilityChanges] is enabled. */
    val axTouchedIds: Set<Int> get() = _axTouchedIds ?: emptySet()
    /** Per-node `AX_CHANGE_*` bitmask for incremental state transitions; populated only when accessibility is enabled. */
    val axStateChanged: Map<Int, Int> get() = _axStateChanged ?: emptyMap()
    /** Whether structural, visibility, opacity-cover, or live-membership topology changed in the latest delta. */
    var axTopologyChanged: Boolean = true
    /** Monotonic counter incremented on every tracked [applyDelta] / [resetOnDecodeFailure] to fence state-change events. */
    var axDeltaSeq: Long = 0L
    /** Enabled lazily while Android accessibility services are active so disabled sessions skip delta bookkeeping. */
    var trackAccessibilityChanges: Boolean = false
    var trackNativeViews: Boolean = false
    var nativeViewIds: HashSet<Int>? = null
    val scrollableIds = HashSet<Int>(8)
    internal var scrollRequests: HashMap<Int, ScrollRequest>? = null
    val scrollAncestors = HashSet<Int>(32)
    internal val motionIds = HashSet<Int>()
    val gestureNodeIds = HashSet<Int>(8)
    val gestureAncestors = HashSet<Int>(32)
    internal var overflowState: Any? = null
    val reorderLists = ArrayList<ReorderListMeta>(4)
    val reorderHandles = ArrayList<ReorderHandleMeta>(32)
    val entries = ArrayList<SceneEntry>(8)
    val entryByNode = HashMap<Int, SceneEntry>(8)
    internal val tier2 = Tier2Host()
    var editableChanged: Boolean = true
    var gesturesChanged: Boolean = true
    var gesturesVersion: Int = 0
    var entriesChanged: Boolean = true
    internal var videoControls: ((Int) -> VideoTouch?)? = null
    var videoTailHook: ((ByteBuffer) -> Unit)? = null
    var videoClearHook: ((Boolean) -> Unit)? = null
    var dialogTailHook: ((ByteBuffer) -> Unit)? = null
    var dialogClearHook: (() -> Unit)? = null
    var vectorTailHook: ((ByteBuffer, (Int) -> Unit) -> Unit)? = null
    var vectorClearHook: (() -> Unit)? = null
    var vectorRemoveHook: ((Int) -> Unit)? = null
    var nativeViewTailHook: ((ByteBuffer, Boolean) -> Unit)? = null
    var nativeViewClearHook: ((Boolean) -> Unit)? = null
    var nativeViewLayoutSeq: Int = 0
    var nativeViewTopologySeq: Int = 0
    private var cachedRootUnderlayZ: Map<Int, Float>? = null
    private var cachedRootUnderlayZSeq: Int = 0

    internal fun rootUnderlayStackZ(): Map<Int, Float> {
        if (!EXACT_NATIVE_VIEWS_ENABLED) return emptyMap()
        val cur = cachedRootUnderlayZ
        if (cur != null && cachedRootUnderlayZSeq == nativeViewTopologySeq) return cur
        val computed = computeUnderlayStackZ(this, rootOverride = 0)
        cachedRootUnderlayZ = computed
        cachedRootUnderlayZSeq = nativeViewTopologySeq
        return computed
    }

    private val dirtyVisual = ArrayList<Int>(64)
    private val dirtyPos = ArrayList<Int>(64)
    private val nodePool = ArrayList<SceneNode>(256)
    // Command-only deltas can share a revision. Each publication gets its own stamp.
    internal var applyStamp: Long = 0
        private set
    private val utf8Decoder = StandardCharsets.UTF_8.newDecoder()
        .onMalformedInput(CodingErrorAction.REPORT)
        .onUnmappableCharacter(CodingErrorAction.REPORT)

    private fun obtainNode(id: Int): SceneNode {
        val last = nodePool.size - 1
        return if (last >= 0) nodePool.removeAt(last).also { it.id = id } else SceneNode(id)
    }

    private fun recycleNode(node: SceneNode) {
        if (nodePool.size < 512) {
            node.reset(0)
            node.renderNode = null
            nodePool.add(node)
        }
    }

    /** Clear a partially mutated scene after a decode failure before requesting a whole snapshot (`LLP 1247.000` D2). */
    fun resetOnDecodeFailure() {
        if (LIST_PLACEMENT) placements.resetOnDecodeFailure()
        revision = 0L
        generation = 0
        roots = SceneNode.EMPTY_INTS
        entries.clear()
        entryByNode.clear()
        dirtyVisual.clear()
        dirtyPos.clear()
        _axTouchedIds?.clear()
        _axStateChanged?.clear()
        axTopologyChanged = true
        if (trackAccessibilityChanges) axDeltaSeq++
        clearNodes(hardReset = true)
        scrollRequests = null
        editableChanged = true
        gesturesChanged = true
        gesturesVersion++
        entriesChanged = true
    }

    private fun clearNodes(hardReset: Boolean) {
        autofocusRequests = null
        for (old in nodes.values) recycleNode(old)
        nodes.clear()
        if (SCROLL_SNAP) clearSnap()
        if (DATE_PICKERS) {
            if (hardReset) dismissPicker()
            clearPickers()
        }
        imageNodesByUrl.clear()
        editableIds.clear()
        _liveRegionIds?.clear()
        if (EXACT_NATIVE_VIEWS_ENABLED && trackNativeViews) {
            nativeViewIds?.clear()
            nativeViewLayoutSeq++
            nativeViewTopologySeq++
            cachedRootUnderlayZ = null
        }
        scrollableIds.clear()
        scrollAncestors.clear()
        motionIds.clear()
        gestureNodeIds.clear()
        gestureAncestors.clear()
        if (EXACT_NATIVE_VIEWS_ENABLED) sceneOverflowClear(this)
        reorderLists.clear()
        reorderHandles.clear()
        tier2.clear()
        videoClearHook?.invoke(hardReset)
        dialogClearHook?.invoke()
        vectorClearHook?.invoke()
        transforms.clear()
        if (EXACT_GRADIENTS_ENABLED && hardReset) gradients.clear()
        if (EXACT_NATIVE_VIEWS_ENABLED) nativeViewClearHook?.invoke(hardReset)
        if (hardReset) layoutMotion.clear()
    }

    fun applyDelta(bytes: ByteArray): ByteBuffer? {
        val buf = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        revision = buf.long
        val incomingGeneration = buf.int
        if (generation != incomingGeneration) {
            layoutMotion.clear()
            scrollRequests = null
        }
        generation = incomingGeneration
        val whole = buf.get().toInt() != 0

        val rootCount = buf.int
        check(rootCount >= 0 && rootCount <= buf.remaining() / 4) {
            "invalid root count $rootCount (remaining=${buf.remaining()})"
        }
        val oldRoots = roots
        roots = IntArray(rootCount) { buf.int }

        val removedCount = buf.int
        check(removedCount >= 0 && removedCount <= buf.remaining() / 4) {
            "invalid removed count $removedCount (remaining=${buf.remaining()})"
        }
        val removedIds = IntArray(removedCount) { buf.int }

        val renewedCount = buf.int
        check(renewedCount >= 0 && renewedCount <= buf.remaining() / 4) {
            "invalid renewed count $renewedCount (remaining=${buf.remaining()})"
        }
        val renewedIds = IntArray(renewedCount) { buf.int }

        editableChanged = whole
        gesturesChanged = whole
        var scrollableTopologyChanged = whole
        var parentsChanged = removedCount != 0
        var nvLayoutTouched = false
        var nvTopologyTouched = false
        if (EXACT_NATIVE_VIEWS_ENABLED && trackNativeViews) {
            if (whole || removedCount != 0 || !oldRoots.contentEquals(roots)) {
                nvLayoutTouched = true
                nvTopologyTouched = true
            }
        }
        val trackAx = trackAccessibilityChanges
        val touchedIds = if (trackAx) (_axTouchedIds ?: HashSet<Int>(16).also { _axTouchedIds = it }) else null
        val stateChanged = if (trackAx) (_axStateChanged ?: HashMap<Int, Int>(8).also { _axStateChanged = it }) else null
        if (trackAx) axDeltaSeq++
        if (touchedIds != null && touchedIds.isNotEmpty()) touchedIds.clear()
        if (stateChanged != null && stateChanged.isNotEmpty()) stateChanged.clear()
        axTopologyChanged = !trackAx || whole || removedCount != 0 || !oldRoots.contentEquals(roots)

        var savedScrolls: HashMap<Int, SavedScroll>? = null
        val priorFields = beginFieldMounts(whole)
        if (whole) {
            if (scrollableIds.isNotEmpty()) {
                val renewedSet = if (renewedIds.isNotEmpty()) renewedIds.toHashSet() else null
                for (sid in scrollableIds) {
                    if (renewedSet != null && renewedSet.contains(sid)) continue
                    val prev = nodes[sid] ?: continue
                    if (prev.scrollX != 0f || prev.scrollY != 0f) {
                        val map = savedScrolls ?: HashMap<Int, SavedScroll>(scrollableIds.size).also { savedScrolls = it }
                        map[sid] = SavedScroll(prev.generation, prev.scrollX, prev.scrollY)
                    }
                }
            }
            clearNodes(hardReset = false)
        } else {
            for (id in removedIds) {
                scrollRequests?.remove(id)
                val old = nodes.remove(id)
                if (DATE_PICKERS) removePicker(id)
                if (SCROLL_SNAP) removeSnap(id)
                vectorRemoveHook?.invoke(id)
                layoutMotion.remove(id)
                if (transforms.removeNode(id)) gesturesChanged = true
                if (EXACT_GRADIENTS_ENABLED) gradients.removeNode(id)
                tier2.removeNode(id)
                if (editableIds.remove(id)) editableChanged = true
                if (trackAx) _liveRegionIds?.remove(id)
                if (EXACT_NATIVE_VIEWS_ENABLED) {
                    if (trackNativeViews) nativeViewIds?.remove(id)
                    sceneOverflowOnRemove(this, id)
                }
                if (scrollableIds.remove(id)) scrollableTopologyChanged = true
                if (motionIds.remove(id)) gesturesChanged = true
                if (gestureNodeIds.remove(id)) gesturesChanged = true
                if (old != null) {
                    if (touchedIds != null && old.parentId != 0) touchedIds.add(old.parentId)
                    if (old.imageUrl.isNotEmpty()) {
                        val set = imageNodesByUrl[old.imageUrl]
                        if (set != null) {
                            set.remove(id)
                            if (set.isEmpty()) imageNodesByUrl.remove(old.imageUrl)
                        }
                    }
                    recycleNode(old)
                }
            }
        }

        dirtyVisual.clear()
        dirtyPos.clear()

        for (id in renewedIds) {
            scrollRequests?.remove(id)
            val node = nodes[id]
            if (node != null) {
                if (node.isScrollable) {
                    if (node.scrollX != 0f || node.scrollY != 0f) {
                        if (trackAx) axTopologyChanged = true
                        if (EXACT_NATIVE_VIEWS_ENABLED && trackNativeViews) nvLayoutTouched = true
                    }
                    node.scrollX = 0f
                    node.scrollY = 0f
                }
                node.renderDirty = true
                dirtyVisual.add(id)
            }
        }

        val nodeCount = buf.int
        check(nodeCount >= 0 && nodeCount <= buf.remaining() / 5) {
            "invalid node count $nodeCount (remaining=${buf.remaining()})"
        }
        var expectedValuedIds: HashSet<Int>? = null
        var valuedPrev: HashMap<Int, Int>? = null
        var ovChildTouched: ArrayList<Int>? = null
        var ovParentTouched: ArrayList<Int>? = null
        if (EXACT_NATIVE_VIEWS_ENABLED) sceneOverflowBeginDelta(this)
        val stamp = Math.incrementExact(applyStamp)
        applyStamp = stamp
        for (i in 0 until nodeCount) {
            val id = buf.int
            val mask = buf.get().toInt() and 0xFF
            val existing = nodes[id]
            val isNew = existing == null
            check(existing?.lastApplyStamp != stamp) { "duplicate node record $id in delta" }
            check(!isNew || (mask and MASK_GEOM) != 0) {
                "unknown partial node $id arrived without MASK_GEOM (mask=$mask)"
            }
            val node = existing ?: obtainNode(id).also { nodes[id] = it }
            node.lastApplyStamp = stamp

            var request: ScrollRequest? = null
            val oldGen = node.generation
            val oldExposable = if (touchedIds != null && !isNew) CanvasAccessibility.isExposableNode(node) else false
            val oldExpandedState = if (stateChanged != null && !isNew) CanvasAccessibility.expandedStateOf(node) else 0
            val oldKind = node.kind
            val oldRole = node.role
            val oldFlags = node.flags
            val oldParent = node.parentId
            val oldAxValue = node.axValue
            val oldX = node.x
            val oldY = node.y
            val oldW = node.width
            val oldH = node.height
            val oldBg = node.bgColor
            val oldBT = node.borderTop
            val oldBR = node.borderRight
            val oldBB = node.borderBottom
            val oldBL = node.borderLeft
            val oldBCT = node.borderColorTop
            val oldBCR = node.borderColorRight
            val oldBCB = node.borderColorBottom
            val oldBCL = node.borderColorLeft
            val oldRTL = node.radiusTL
            val oldRTR = node.radiusTR
            val oldRBR = node.radiusBR
            val oldRBL = node.radiusBL
            val oldTextColor = node.textColor
            val oldFontSize = node.fontSize
            val oldFontWeight = node.fontWeight
            val oldFontFamily = node.fontFamily
            val oldTextFlags = node.textFlags
            val oldMaxLines = node.maxLines
            val oldLineHeight = node.lineHeight
            val oldTextAlign = node.textAlign
            val oldOpacity = node.opacity
            val oldObjectFit = node.objectFit
            val oldClipEnabled = node.clipEnabled
            val oldClipX = node.clipX
            val oldClipY = node.clipY
            val oldClipW = node.clipW
            val oldClipH = node.clipH
            val oldInert = node.inert
            val oldChildren = node.children
            val oldText = node.text
            val oldUrl = node.imageUrl

            if ((mask and MASK_GEOM) != 0) {
                val nextGeneration = buf.int
                if (isNew || node.generation != nextGeneration) node.mountedAt = revision
                if (node.generation != nextGeneration && id in gestureNodeIds) gesturesChanged = true
                if (LIST_PLACEMENT && node.generation != nextGeneration && placements.owns(node)) node.scrollY = 0f
                node.generation = nextGeneration
                node.kind = buf.get().toInt() and 0xFF
                node.role = buf.get().toInt() and 0xFF
                node.flags = buf.int
                check((node.flags and (FLAG_AX_EXPANDED or FLAG_AX_COLLAPSED)) != (FLAG_AX_EXPANDED or FLAG_AX_COLLAPSED)) {
                    "contradictory FLAG_AX_EXPANDED and FLAG_AX_COLLAPSED for node $id"
                }
                node.parentId = buf.int
                node.x = buf.float
                node.y = buf.float
                node.width = buf.float
                node.height = buf.float
                val geometry = buf.get().toInt()
                node.inert = geometry and 1 != 0
                node.reportsScrollX = geometry and 2 != 0
                if (geometry and 16 != 0 && node.kind == KIND_FIELD) {
                    val previous = if (isNew) priorFields?.get(id) else oldGen.takeIf { oldKind == KIND_FIELD }
                    if (previous != nextGeneration) {
                        (autofocusRequests ?: ArrayList<Int>(1).also { autofocusRequests = it }).add(id)
                    }
                }
                request = readScrollRequest(node, geometry, buf)
                if (SCROLL_SNAP) readSnap(id, geometry, buf)
                if ((node.flags and FLAG_AX_VALUED) != 0) {
                    (expectedValuedIds ?: HashSet<Int>(4).also { expectedValuedIds = it }).add(id)
                    if (trackAx && !isNew && oldGen == node.generation) {
                        (valuedPrev ?: HashMap<Int, Int>(4).also { valuedPrev = it })[id] = oldAxValue
                    }
                } else {
                    node.axValue = 0
                }
                if (trackAx) {
                    val liveMembershipChanged = if (node.isAxLive) {
                        (_liveRegionIds ?: HashSet<Int>(4).also { _liveRegionIds = it }).add(id)
                    } else if (_liveRegionIds?.isNotEmpty() == true) {
                        _liveRegionIds!!.remove(id)
                    } else {
                        false
                    }
                    if (liveMembershipChanged) {
                        axTopologyChanged = true
                    }
                }
                if (stateChanged != null && !isNew && oldGen == node.generation) {
                    var axBits = 0
                    if (oldExpandedState != CanvasAccessibility.expandedStateOf(node)) {
                        axBits = axBits or AX_CHANGE_EXPANDED
                    }
                    if (((oldFlags and FLAG_AX_INVALID) != 0) != node.isAxInvalid) {
                        axBits = axBits or AX_CHANGE_INVALID
                    }
                    if (((oldFlags and FLAG_AX_CHECKED) != 0) != node.isAxChecked) {
                        axBits = axBits or AX_CHANGE_CHECKED
                    }
                    if (((oldFlags and FLAG_AX_SELECTED) != 0) != node.isAxSelected ||
                        ((oldFlags and FLAG_AX_PRESSED) != 0) != node.isAxPressed
                    ) {
                        axBits = axBits or AX_CHANGE_STATE
                    }
                    val oldValued = (oldFlags and FLAG_AX_VALUED) != 0
                    if (oldValued != node.isAxValued ||
                        (!node.isAxValued && oldAxValue != 0) ||
                        (!(oldValued && node.isAxValued) && (oldRole == ROLE_PROGRESSBAR) != (node.role == ROLE_PROGRESSBAR))
                    ) {
                        axBits = axBits or AX_CHANGE_VALUE
                    }
                    if (axBits != 0) stateChanged[id] = axBits
                }
            }

            if ((mask and MASK_PAINT) != 0) {
                node.bgColor = buf.int
                node.borderTop = buf.float
                node.borderRight = buf.float
                node.borderBottom = buf.float
                node.borderLeft = buf.float
                node.borderColorTop = buf.int
                node.borderColorRight = buf.int
                node.borderColorBottom = buf.int
                node.borderColorLeft = buf.int
                node.radiusTL = buf.float
                node.radiusTR = buf.float
                node.radiusBR = buf.float
                node.radiusBL = buf.float
            }

            if ((mask and MASK_TEXT_STYLE) != 0) {
                node.textColor = buf.int
                node.fontSize = buf.float
                node.fontWeight = buf.short.toInt() and 0xFFFF
                node.lineHeight = buf.float
                node.textAlign = buf.get().toInt() and 0xFF
                node.textFlags = buf.get().toInt() and 0xFF
                node.opacity = buf.float
                node.objectFit = buf.get().toInt() and 0xFF
                node.fontFamily = buf.short.toInt() and 0xFFFF
                node.maxLines = when {
                    node.singleLine -> 1
                    node.ellipsize -> buf.int.also { require(it > 1) }
                    else -> 0
                }
            }

            if ((mask and MASK_CLIP) != 0) {
                node.clipEnabled = buf.get().toInt() != 0
                node.clipX = buf.float
                node.clipY = buf.float
                node.clipW = buf.float
                node.clipH = buf.float
            }

            if ((mask and MASK_SCROLL) != 0) {
                node.contentWidth = buf.float
                node.contentHeight = buf.float
                node.quietLo = buf.float
                node.quietHi = buf.float
            }

            var childrenChanged = isNew
            if ((mask and MASK_CHILDREN) != 0) {
                val childCount = buf.int
                check(childCount >= 0 && childCount <= buf.remaining() / 4) {
                    "invalid child count $childCount for node $id (remaining=${buf.remaining()})"
                }
                val newChildren = if (childCount == 0) {
                    SceneNode.EMPTY_INTS
                } else {
                    IntArray(childCount) { buf.int }
                }
                childrenChanged = isNew || !oldChildren.contentEquals(newChildren)
                if (childrenChanged) {
                    node.children = newChildren
                }
            }

            if ((mask and MASK_TEXT_STR) != 0) {
                node.text = readUtf8(buf)
            }
            if ((mask and MASK_META_STR) != 0) {
                node.label = readUtf8(buf)
                node.testId = readUtf8(buf)
                node.imageUrl = readUtf8(buf)
                node.placeholder = readUtf8(buf)
                if (DATE_PICKERS) removePicker(id)
                node.fieldHints = when (val tag = buf.get().toInt() and 0xFF) {
                    0 -> null
                    1 -> FieldHints(buf.int, buf.int)
                    2 -> {
                        check(DATE_PICKERS && mask and MASK_TEXT_STR != 0)
                        readPicker(node, buf)
                        null
                    }
                    3 -> FieldHints(buf.int, buf.int, buf.float, buf.float, buf.float, buf.float)
                    else -> error("unexpected field_hints tag $tag")
                }
            }

            if (node.isEditable) {
                editableIds.add(id)
                editableChanged = true
            } else if (editableIds.remove(id)) {
                editableChanged = true
            }
            if (touchedIds != null) {
                val opacityChanged = oldOpacity != node.opacity
                if ((mask and (MASK_GEOM or MASK_CHILDREN or MASK_TEXT_STR or MASK_META_STR or MASK_CLIP or MASK_SCROLL)) != 0 ||
                    opacityChanged
                ) {
                    touchedIds.add(id)
                }
                if (!axTopologyChanged && (
                    isNew ||
                        oldGen != node.generation ||
                        oldExposable != CanvasAccessibility.isExposableNode(node) ||
                        oldParent != node.parentId ||
                        oldInert != node.inert ||
                        ((oldFlags xor node.flags) and (FLAG_COVERED or FLAG_DIALOG_ROOT or FLAG_AX_HIDDEN or FLAG_SCROLLS)) != 0 ||
                        opacityChanged ||
                        ((oldBg ushr 24) >= OPAQUE_ALPHA_THRESHOLD) != ((node.bgColor ushr 24) >= OPAQUE_ALPHA_THRESHOLD) ||
                        (EXACT_NATIVE_VIEWS_ENABLED && (oldRTL != node.radiusTL || oldRTR != node.radiusTR || oldRBR != node.radiusBR || oldRBL != node.radiusBL)) ||
                        oldX != node.x ||
                        oldY != node.y ||
                        oldW != node.width ||
                        oldH != node.height ||
                        oldClipEnabled != node.clipEnabled ||
                        oldClipX != node.clipX ||
                        oldClipY != node.clipY ||
                        oldClipW != node.clipW ||
                        oldClipH != node.clipH ||
                        childrenChanged
                    )
                ) {
                    axTopologyChanged = true
                }
            }
            if (EXACT_NATIVE_VIEWS_ENABLED) {
                val ovChildChanged = isNew || oldParent != node.parentId ||
                    oldX != node.x || oldY != node.y || oldW != node.width || oldH != node.height
                val scrollOrClipChanged = oldClipEnabled != node.clipEnabled ||
                    ((oldFlags xor node.flags) and FLAG_SCROLLS) != 0
                val ovParentChanged = oldW != node.width || oldH != node.height || scrollOrClipChanged || childrenChanged
                if (ovChildChanged) {
                    (ovChildTouched ?: ArrayList<Int>(4).also { ovChildTouched = it }).add(id)
                }
                if (ovParentChanged) {
                    (ovParentTouched ?: ArrayList<Int>(4).also { ovParentTouched = it }).add(id)
                }
                val parentChanged = oldParent != node.parentId
                if (parentChanged || scrollOrClipChanged) {
                    sceneOverflowMarkDirtyOnTopology(this, id, parentChanged, scrollOrClipChanged)
                }
            }
            if (EXACT_NATIVE_VIEWS_ENABLED && trackNativeViews) {
                val isNative = node.kind == KIND_NATIVE_VIEW
                if (isNative) nativeViewIds?.add(id) else nativeViewIds?.remove(id)
                if (!nvTopologyTouched) {
                    val topoChanged = isNew ||
                        oldKind != node.kind ||
                        oldParent != node.parentId ||
                        childrenChanged ||
                        ((oldFlags xor node.flags) and (FLAG_COVERED or FLAG_DIALOG_ROOT)) != 0
                    if (topoChanged) nvTopologyTouched = true
                }
                if (!nvLayoutTouched) {
                    val radiiChanged = oldRTL != node.radiusTL ||
                        oldRTR != node.radiusTR ||
                        oldRBR != node.radiusBR ||
                        oldRBL != node.radiusBL
                    val geomOrClip = isNew ||
                        oldGen != node.generation ||
                        oldKind != node.kind ||
                        oldParent != node.parentId ||
                        oldInert != node.inert ||
                        oldFlags != node.flags ||
                        oldOpacity != node.opacity ||
                        oldX != node.x ||
                        oldY != node.y ||
                        oldW != node.width ||
                        oldH != node.height ||
                        oldClipEnabled != node.clipEnabled ||
                        oldClipX != node.clipX ||
                        oldClipY != node.clipY ||
                        oldClipW != node.clipW ||
                        oldClipH != node.clipH ||
                        (mask and MASK_SCROLL) != 0 ||
                        childrenChanged ||
                        oldBg != node.bgColor ||
                        radiiChanged ||
                        (((oldTextFlags xor node.textFlags) and 32) != 0) ||
                        (isNative && (mask and (MASK_PAINT or MASK_META_STR)) != 0)
                    if (geomOrClip) nvLayoutTouched = true
                }
            }
            if (mask and MASK_GEOM != 0 && !isNew) layoutMotion.geometry(node, oldGen, oldParent, oldX, oldY, oldW, oldH)
            if (oldParent != node.parentId) parentsChanged = true
            val scrolled = node.isScrollable && node.applyScrollBounds(
                savedScrolls?.get(id), request, LIST_PLACEMENT && placements.owns(node),
            )
            if (node.isScrollable) {
                if (scrollableIds.add(id) || oldParent != node.parentId) scrollableTopologyChanged = true
                if (scrolled) {
                    if (trackAx) axTopologyChanged = true
                    if (EXACT_NATIVE_VIEWS_ENABLED && trackNativeViews) nvLayoutTouched = true
                }
            } else if (scrollableIds.remove(id) || (oldParent != node.parentId && id in scrollAncestors)) {
                scrollableTopologyChanged = true
            }

            val textStyleChanged =
                oldFontSize != node.fontSize ||
                oldFontWeight != node.fontWeight ||
                oldFontFamily != node.fontFamily ||
                oldTextFlags != node.textFlags ||
                oldMaxLines != node.maxLines ||
                oldLineHeight != node.lineHeight ||
                oldTextAlign != node.textAlign
            if (isNew ||
                (INLINE_PARAGRAPHS && childrenChanged && node.kind == KIND_TEXT) ||
                oldText != node.text ||
                textStyleChanged ||
                oldTextColor != node.textColor ||
                oldW != node.width
            ) {
                node.cachedLayout = null
                node.singleLineState = 0
            }

            if (oldUrl != node.imageUrl || oldW != node.width || oldH != node.height || oldObjectFit != node.objectFit) {
                node.cachedShader = null
                node.cachedShaderBmp = null
            }

            if (oldUrl != node.imageUrl) {
                if (oldUrl.isNotEmpty()) {
                    val set = imageNodesByUrl[oldUrl]
                    if (set != null) {
                        set.remove(id)
                        if (set.isEmpty()) imageNodesByUrl.remove(oldUrl)
                    }
                }
                if (node.imageUrl.isNotEmpty()) {
                    imageNodesByUrl.getOrPut(node.imageUrl) { HashSet() }.add(id)
                }
            }

            val visualChanged = isNew || scrolled ||
                oldKind != node.kind ||
                ((oldFlags xor node.flags) and VISUAL_FLAGS_MASK) != 0 ||
                oldW != node.width ||
                oldH != node.height ||
                oldBg != node.bgColor ||
                oldBT != node.borderTop ||
                oldBR != node.borderRight ||
                oldBB != node.borderBottom ||
                oldBL != node.borderLeft ||
                oldBCT != node.borderColorTop ||
                oldBCR != node.borderColorRight ||
                oldBCB != node.borderColorBottom ||
                oldBCL != node.borderColorLeft ||
                oldRTL != node.radiusTL ||
                oldRTR != node.radiusTR ||
                oldRBR != node.radiusBR ||
                oldRBL != node.radiusBL ||
                oldTextColor != node.textColor ||
                textStyleChanged ||
                oldOpacity != node.opacity ||
                oldObjectFit != node.objectFit ||
                oldClipEnabled != node.clipEnabled ||
                oldClipX != node.clipX ||
                oldClipY != node.clipY ||
                oldClipW != node.clipW ||
                oldClipH != node.clipH ||
                oldInert != node.inert ||
                (childrenChanged && !node.isScrollable) ||
                oldText != node.text ||
                oldUrl != node.imageUrl

            if (visualChanged) {
                node.renderDirty = true
                dirtyVisual.add(id)
            } else if (oldX != node.x || oldY != node.y) {
                dirtyPos.add(id)
            }
        }

        if (whole) scrollRequests?.keys?.retainAll(scrollableIds)
        // Maintain the tiny set of ancestors above any scrollable node only when scroll topology changes.
        if (scrollableTopologyChanged) {
            scrollAncestors.clear()
            for (sid in scrollableIds) markAncestors(sid, scrollAncestors)
        }

        for (i in 0 until dirtyVisual.size) {
            markEnclosingRowDirty(dirtyVisual[i])
        }
        for (i in 0 until dirtyPos.size) {
            val node = nodes[dirtyPos[i]] ?: continue
            val pid = node.parentId
            if (pid != 0) {
                val parent = nodes[pid]
                if (parent != null && !parent.isScrollable) {
                    markEnclosingRowDirty(pid)
                }
            }
        }

        readMotion(buf)
        if (motionIds.isNotEmpty() && (nodeCount > 0 || removedCount > 0)) gesturesChanged = true
        check(buf.remaining() >= 4) { "truncated gesture count" }
        val gestureCount = buf.int
        check(gestureCount >= 0 && gestureCount <= buf.remaining() / 8) {
            "invalid gesture count $gestureCount (remaining=${buf.remaining()})"
        }
        for (i in 0 until gestureCount) {
            val gid = buf.int
            val spec = readUtf8(buf)
            val node = nodes[gid] ?: continue
            val changed = if (spec.isEmpty()) gestureNodeIds.remove(gid) else gestureNodeIds.add(gid)
            if (changed || node.gestureSpec != spec) {
                node.gestureSpec = spec
                gesturesChanged = true
            }
        }
        check(buf.remaining() >= 4) { "truncated removed gesture count" }
        val removedGestureCount = buf.int
        check(removedGestureCount >= 0 && removedGestureCount <= buf.remaining() / 4) {
            "invalid removed gesture count $removedGestureCount (remaining=${buf.remaining()})"
        }
        for (i in 0 until removedGestureCount) {
            val gid = buf.int
            nodes[gid]?.gestureSpec = ""
            if (gestureNodeIds.remove(gid)) gesturesChanged = true
        }
        readGestureStyles(buf)
        check(buf.remaining() >= 4) { "truncated reorder count" }
        val hadReorder = reorderLists.isNotEmpty() || reorderHandles.isNotEmpty()
        val prevHandleIds: IntArray? = if (trackAx && !axTopologyChanged && reorderHandles.isNotEmpty()) {
            IntArray(reorderHandles.size) { reorderHandles[it].handleNode }
        } else {
            null
        }
        for (h in reorderHandles) {
            nodes[h.handleNode]?.let {
                it.isReorderHandle = false
                it.reorderHandleDisabled = false
                it.reorderRowNode = 0
                it.reorderListNode = 0
            }
        }
        reorderLists.clear()
        reorderHandles.clear()
        val reorderCount = buf.int
        check(reorderCount >= 0 && reorderCount <= buf.remaining() / 26) {
            "invalid reorder count $reorderCount (remaining=${buf.remaining()})"
        }
        val listsByNode = HashMap<Int, ReorderListMeta>(4)
        val pendingSlots = ArrayList<Pair<Int, ReorderSlotMeta>>(32)
        for (i in 0 until reorderCount) {
            val nodeId = buf.int
            val role = buf.get().toInt() and 0xFF
            val flags = buf.get().toInt() and 0xFF
            val parentList = buf.int
            val rowNode = buf.int
            val index = buf.int
            val idLen = buf.int
            when (role) {
                0 -> {
                    val rawLen = buf.int
                    check(rawLen >= 0 && rawLen <= buf.remaining()) {
                        "invalid reorder UTF-8 length $rawLen (remaining=${buf.remaining()})"
                    }
                    check(idLen in 0..rawLen) {
                        "invalid reorder idLen $idLen for payload length $rawLen"
                    }
                    val start = buf.position()
                    buf.position(start + rawLen)
                    val arr = buf.array()
                    val base = buf.arrayOffset() + start
                    val lid = decodeStrictUtf8(arr, base, idLen)
                    val grp = decodeStrictUtf8(arr, base + idLen, rawLen - idLen)
                    val meta = ReorderListMeta(nodeId, lid, grp, index)
                    reorderLists.add(meta)
                    listsByNode[nodeId] = meta
                }
                1 -> {
                    val text = readUtf8(buf)
                    pendingSlots.add(parentList to ReorderSlotMeta(rowNode, index, text))
                }
                2 -> {
                    readUtf8(buf)
                    val disabled = flags != 0
                    reorderHandles.add(ReorderHandleMeta(nodeId, rowNode, parentList, disabled))
                    nodes[nodeId]?.let {
                        it.isReorderHandle = true
                        it.reorderHandleDisabled = disabled
                        it.reorderRowNode = rowNode
                        it.reorderListNode = parentList
                    }
                }
                else -> throw IllegalStateException("unexpected reorder role $role")
            }
        }
        for ((parentList, slot) in pendingSlots) {
            listsByNode[parentList]?.slots?.add(slot)
        }
        for (list in reorderLists) {
            list.slots.sortBy { it.logicalIndex }
        }
        if (hadReorder || reorderLists.isNotEmpty() || reorderHandles.isNotEmpty()) {
            gesturesChanged = true
        }
        if (trackAx && !axTopologyChanged) {
            if (prevHandleIds == null) {
                if (reorderHandles.isNotEmpty()) axTopologyChanged = true
            } else if (prevHandleIds.size != reorderHandles.size) {
                axTopologyChanged = true
            } else {
                for (i in prevHandleIds.indices) {
                    if (prevHandleIds[i] != reorderHandles[i].handleNode) {
                        axTopologyChanged = true
                        break
                    }
                }
            }
        }
        if (gesturesChanged) gesturesVersion++
        if (gesturesChanged || parentsChanged) rebuildGestureAncestors()
        val needEntryDiff = (trackAx && !axTopologyChanged) || (EXACT_NATIVE_VIEWS_ENABLED && (trackNativeViews || entries.isNotEmpty()))
        val oldEntries: ArrayList<SceneEntry>? = if (needEntryDiff && entries.isNotEmpty()) {
            ArrayList(entries)
        } else {
            null
        }
        entries.clear()
        entryByNode.clear()
        if (buf.remaining() >= 4) {
            val pos = buf.position()
            val magic = buf.int
            if (magic == ENTRIES_TAIL_MAGIC) {
                check(buf.remaining() >= 4) { "truncated ENTR entries tail count" }
                val count = buf.int
                check(count >= 0 && count <= buf.remaining() / 36) {
                    "truncated ENTR entries tail: count=$count remaining=${buf.remaining()}"
                }
                for (i in 0 until count) {
                    val visit = buf.long
                    val nodeId = buf.int
                    val outlet = buf.int
                    val colX = buf.float
                    val colW = buf.float
                    val order = buf.int
                    val modalGroup = buf.int
                    val column = buf.get().toInt() and 0xFF
                    val presentation = buf.get().toInt() and 0xFF
                    val flags = buf.get().toInt() and 0xFF
                    buf.get() // pad
                    val entry = SceneEntry(
                        visit = visit,
                        nodeId = nodeId,
                        outlet = outlet,
                        colX = colX,
                        colW = colW,
                        order = order,
                        modalGroup = modalGroup,
                        column = column,
                        presentation = presentation,
                        selected = (flags and 1) != 0,
                        backGuarded = (flags and 2) != 0,
                        isPlaceholder = (flags and 4) != 0,
                        isBackTop = (flags and 8) != 0,
                        isBackIncoming = (flags and 16) != 0,
                    )
                    entries.add(entry)
                    if (nodeId != 0) entryByNode[nodeId] = entry
                }
            } else {
                buf.position(pos)
            }
        }
        entriesChanged = true
        if (needEntryDiff) {
            val entriesDiff = if (oldEntries == null) entries.isNotEmpty() else oldEntries != entries
            if (entriesDiff) {
                if (trackAx) axTopologyChanged = true
                if (EXACT_NATIVE_VIEWS_ENABLED && trackNativeViews) nvLayoutTouched = true
            }
        }
        var decodedValuedCount = 0
        if (buf.remaining() >= 4) {
            val pos = buf.position()
            val magic = buf.int
            if (magic == AX_VALUE_TAIL_MAGIC) {
                check(buf.remaining() >= 4) { "truncated AXVL tail count" }
                val count = buf.int
                check(count > 0 && count <= buf.remaining() / 8) {
                    "invalid AXVL count $count (remaining=${buf.remaining()})"
                }
                val expected = expectedValuedIds
                check(expected != null && count == expected.size) {
                    "AXVL count $count does not match valued nodes ${expected?.size ?: 0}"
                }
                val seen = HashSet<Int>(count)
                for (i in 0 until count) {
                    val vid = buf.int
                    val value = buf.int
                    check(value in 0..AX_VALUE_MAX) { "invalid axValue $value for node $vid" }
                    check(expected.contains(vid) && seen.add(vid)) {
                        "unexpected or duplicate AXVL node $vid"
                    }
                    val vnode = nodes[vid]
                    check(vnode != null) { "missing node $vid for AXVL entry" }
                    vnode.axValue = value
                    val prevVal = valuedPrev?.get(vid)
                    if (prevVal != null && prevVal != value && stateChanged != null) {
                        stateChanged[vid] = (stateChanged[vid] ?: 0) or AX_CHANGE_VALUE
                    }
                }
                decodedValuedCount = count
            } else {
                buf.position(pos)
            }
        }
        check(decodedValuedCount == (expectedValuedIds?.size ?: 0)) {
            "missing AXVL tail for ${expectedValuedIds?.size ?: 0} valued nodes"
        }
        tier2.applyTail(buf, this) { nid -> markEnclosingRowDirty(nid) }
        videoTailHook?.invoke(buf)
        vectorTailHook?.invoke(buf) { nid -> markEnclosingRowDirty(nid) }
        val prevTransformVer = if (EXACT_NATIVE_VIEWS_ENABLED && (trackNativeViews || trackAx)) transforms.version else 0
        if (transforms.applyTail(buf, this)) {
            rebuildGestureAncestors()
        }
        if (EXACT_NATIVE_VIEWS_ENABLED && transforms.version != prevTransformVer) {
            if (trackNativeViews) nvLayoutTouched = true
            if (trackAx) axTopologyChanged = true
        }
        if (EXACT_GRADIENTS_ENABLED && gradients.applyTail(buf, this, whole)) {
            if (EXACT_NATIVE_VIEWS_ENABLED && trackNativeViews) nvLayoutTouched = true
        }
        dialogTailHook?.invoke(buf)
        val commands = if (LIST_REVEALS || FIELD_COMMANDS) readSceneCommands(buf) else null
        if (LIST_PLACEMENT) placements.read(this, buf, renewedIds)
        if (EXACT_NATIVE_VIEWS_ENABLED) {
            nativeViewTailHook?.invoke(buf, whole)
            if (trackNativeViews) {
                if (nvTopologyTouched) {
                    nativeViewTopologySeq++
                    cachedRootUnderlayZ = null
                }
                if (nvLayoutTouched || nvTopologyTouched || gesturesChanged) {
                    nativeViewLayoutSeq++
                }
            }
        }
        if (EXACT_NATIVE_VIEWS_ENABLED) {
            sceneOverflowFinishDelta(this, ovChildTouched, ovParentTouched, oldEntries)
        }
        if (layoutMotion.commit(whole)) rebuildGestureAncestors()
        check(buf.remaining() == 0) { "trailing ${buf.remaining()} unconsumed delta bytes" }
        if (DATE_PICKERS) reconcilePicker()
        return commands
    }

    internal fun isOverflowAncestor(id: Int): Boolean =
        if (EXACT_NATIVE_VIEWS_ENABLED) sceneOverflowIsAncestor(this, id) else false

    private fun markAncestors(id: Int, into: MutableSet<Int> = gestureAncestors) {
        var parent = nodes[id]?.parentId ?: 0
        repeat(MAX_SCENE_DEPTH) {
            if (parent == 0 || !into.add(parent)) return
            parent = nodes[parent]?.parentId ?: 0
        }
    }

    private fun rebuildGestureAncestors() {
        gestureAncestors.clear()
        for (gid in gestureNodeIds) markAncestors(gid)
        transforms.forEachNodeId { markAncestors(it) }
        layoutMotion.forEachNode { markAncestors(it) }
        for (id in motionIds) {
            val m = nodes[id]?.motion ?: continue
            if (m.hasTransform || m.kind != 0) markAncestors(id)
        }
        for (list in reorderLists) {
            markAncestors(list.node)
            for (slot in list.slots) markAncestors(slot.rowNode)
        }
        for (h in reorderHandles) markAncestors(h.handleNode)
    }

    /**
     * Activate accessibility delta bookkeeping lazily when accessibility services turn on (P1/P9),
     * populating [liveRegionIds] once from the current snapshot.
     */
    fun enableAccessibilityTracking() {
        if (trackAccessibilityChanges) return
        trackAccessibilityChanges = true
        _liveRegionIds?.clear()
        for (node in nodes.values) {
            if (node.isAxLive) {
                (_liveRegionIds ?: HashSet<Int>(4).also { _liveRegionIds = it }).add(node.id)
            }
        }
    }

    /** Disable accessibility delta bookkeeping when accessibility services turn off (P1/P9). */
    fun disableAccessibilityTracking() {
        if (!trackAccessibilityChanges) return
        trackAccessibilityChanges = false
        _liveRegionIds = null
        _axTouchedIds = null
        _axStateChanged = null
    }

    /**
     * True when `nodeId` or any logical ancestor up to the scene root carries `aria-hidden="true"`
     * or `opacity <= 0`, independent of any `renderRootOverride` used for dialog/sheet geometry.
     */
    fun isEffectivelyAxHidden(nodeId: Int): Boolean {
        var cur = nodes[nodeId]
        var depth = 0
        val maxSteps = nodes.size
        while (cur != null) {
            if (cur.isAxHidden || cur.opacity <= 0f) return true
            val pid = cur.parentId
            if (pid == 0) return false
            if (pid == cur.id || depth >= maxSteps) return true
            cur = nodes[pid]
            depth++
        }
        return false
    }

    /** True when any active route entry is a modal or sheet that may escape an inert ancestor. */
    fun hasActiveModalEntry(): Boolean {
        for (i in 0 until entries.size) {
            val e = entries[i]
            if (e.modalGroup != 0 || e.presentation == PRESENTATION_SHEET) return true
        }
        return false
    }

    /**
     * Resolve the unique engine-authoritative poppable stack-top visit (`isBackTop`, from
     * `CoreEngine::back_top_visit`, `P12`), excluding depth-1 roots/rooted modals, inactive tabs,
     * `empty=` split placeholders, and `FLAG_DIALOG_ROOT` nodes. Returns `-1L` when none exists.
     */
    fun backTopVisit(): Long {
        var top: SceneEntry? = null
        for (i in 0 until entries.size) {
            val e = entries[i]
            if (!e.isBackTop) continue
            if (top != null) return -1L
            top = e
        }
        val entry = top ?: return -1L
        if (!entry.selected || entry.isPlaceholder) return -1L
        if (entry.nodeId != 0 && nodes[entry.nodeId]?.isDialogRoot == true) return -1L
        return entry.visit
    }

    /** Engine-authoritative API 33+ Predictive Back registration predicate (`LLP 1212.003` D3). */
    fun predictiveBackEnabled(): Boolean = backTopVisit() >= 0L

    fun markEnclosingRowDirty(startId: Int) {
        var cur = nodes[startId] ?: return
        var steps = 0
        while (steps < MAX_SCENE_DEPTH) {
            cur.renderDirty = true
            // The paragraph owns the layout even when only one leaf changed.
            if (INLINE_PARAGRAPHS && cur.kind == KIND_TEXT && cur.children.isNotEmpty()) cur.cachedLayout = null
            val pid = cur.parentId
            if (pid == 0) break
            val parent = nodes[pid] ?: break
            if (parent.isScrollable) break
            cur = parent
            steps++
        }
    }

    /** Native buttons own text and a symbol without separate layout boxes. */
    class ButtonCaption {
        val title = StringBuilder()
        var face: SceneNode? = null
        var symbol: SceneNode? = null
        var leading = false
    }

    fun buttonCaption(node: SceneNode) = ButtonCaption().also {
        collectText(node, it.title, it)
    }

    fun descendantText(
        node: SceneNode,
        sb: StringBuilder,
        skipNestedLive: Boolean = false,
        transformFor: ((Int) -> GestureController.TransformState?)? = null,
    ) = collectText(node, sb, null, skipNestedLive, transformFor)

    private fun collectText(
        node: SceneNode, sb: StringBuilder, caption: ButtonCaption?,
        skipNestedLive: Boolean = false,
        transformFor: ((Int) -> GestureController.TransformState?)? = null,
    ) {
        if (node.kind == KIND_FIELD || node.isEditable) return
        // Inline runs share the paragraph start so they keep their authored spacing.
        val stack = ArrayList<Pair<SceneNode, Int>>(16)
        stack.add(node to sb.length)
        var remaining = nodes.size.coerceAtLeast(1)
        while (stack.isNotEmpty() && remaining-- > 0) {
            val (part, start) = stack.removeAt(stack.lastIndex)
            if (caption != null && caption.symbol == null && part.kind == KIND_IMAGE &&
                part.imageUrl.startsWith("exact-vec:")) {
                caption.symbol = part
                caption.leading = sb.isEmpty()
            }
            val text = if (caption == null) part.text else part.text.trim()
            val paragraphStart = if (start < 0) sb.length else start
            if (text.isNotEmpty()) {
                if (caption != null && caption.face == null) caption.face = part
                if (sb.isNotEmpty() && sb.length == paragraphStart) sb.append(' ')
                sb.append(text)
            }
            val children = part.children
            for (i in children.lastIndex downTo 0) {
                val child = nodes[children[i]] ?: continue
                if (child.isCovered || child.isDialogRoot || child.kind == KIND_FIELD || child.isEditable) continue
                if (caption != null) {
                    if (child.shownWidth != 0f || child.shownHeight != 0f || child.opacity <= 0f) continue
                } else {
                    if (child.inert || child.isAxHidden) continue
                    if (skipNestedLive && (child.isAxLive || child.isAxLiveOff)) continue
                    if (child.opacity * (transformFor?.invoke(child.id)?.opacity ?: 1f) <= 0f) continue
                }
                stack.add(child to if (caption == null && part.kind == KIND_TEXT) paragraphStart else -1)
            }
        }
    }

    /** The split column `id`'s entry is drawn in (its offset and width), or null. */
    fun columnOf(id: Int): SceneEntry? = entryByNode[id]?.takeIf { it.colW > 0f && it.modalGroup == 0 }

    /** The visit identifier of the nearest enclosing `SceneEntry` for `nodeId`, or `0L` if unrouted. */
    fun enclosingEntryVisit(nodeId: Int): Long {
        var cur = nodeId
        var depth = 0
        val maxSteps = nodes.size
        while (cur != 0) {
            entryByNode[cur]?.let { return it.visit }
            val pid = nodes[cur]?.parentId ?: 0
            if (pid == 0 || pid == cur || depth >= maxSteps) break
            cur = pid
            depth++
        }
        return 0L
    }

    fun hasEntryVisit(visit: Long): Boolean {
        if (visit == 0L) return false
        for (i in 0 until entries.size) {
            if (entries[i].visit == visit) return true
        }
        return false
    }

    fun isHiddenByCoverOrInert(nodeId: Int, rootOverride: Int = 0): Boolean {
        var cur = nodeId
        var depth = 0
        val maxSteps = nodes.size
        while (cur != 0) {
            val n = nodes[cur] ?: return false
            // Effective authored inertness (stopping at modal boundaries) is projected onto every
            // node by Rust (`node.inert`), while `FLAG_COVERED` is set on the covered route root.
            if (n.isCovered || (depth == 0 && n.inert)) return true
            if (rootOverride != 0 && cur == rootOverride) break
            val pid = n.parentId
            if (pid == 0) return false
            if (pid == cur || depth >= maxSteps) return true
            cur = pid
            depth++
        }
        return false
    }

    private fun decodeStrictUtf8(bytes: ByteArray, offset: Int, len: Int): String {
        if (len == 0) return ""
        utf8Decoder.reset()
        return try {
            utf8Decoder.decode(ByteBuffer.wrap(bytes, offset, len)).toString()
        } catch (e: CharacterCodingException) {
            throw IllegalStateException("malformed UTF-8 on wire (len=$len)", e)
        }
    }

    private fun readUtf8(buf: ByteBuffer): String {
        val len = buf.int
        check(len >= 0 && len <= buf.remaining()) {
            "invalid UTF-8 string length $len (remaining=${buf.remaining()})"
        }
        if (len == 0) return ""
        val start = buf.position()
        buf.position(start + len)
        return decodeStrictUtf8(buf.array(), buf.arrayOffset() + start, len)
    }
}
