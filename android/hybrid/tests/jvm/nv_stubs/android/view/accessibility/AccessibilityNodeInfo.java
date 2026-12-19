package android.view.accessibility;

import android.graphics.Rect;
import android.view.View;
import java.util.ArrayList;
import java.util.List;

public class AccessibilityNodeInfo {
    public static final int ACTION_FOCUS = 1;
    public static final int ACTION_CLEAR_FOCUS = 2;
    public static final int ACTION_SELECT = 4;
    public static final int ACTION_CLICK = 16;
    public static final int ACTION_LONG_CLICK = 32;
    public static final int ACTION_ACCESSIBILITY_FOCUS = 64;
    public static final int ACTION_CLEAR_ACCESSIBILITY_FOCUS = 128;
    public static final int ACTION_NEXT_AT_MOVEMENT_GRANULARITY = 256;
    public static final int ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY = 512;
    public static final int ACTION_SCROLL_FORWARD = 4096;
    public static final int ACTION_SCROLL_BACKWARD = 8192;
    public static final int ACTION_SET_TEXT = 2097152;
    public static final int EXPANDED_STATE_UNDEFINED = 0;
    public static final int EXPANDED_STATE_COLLAPSED = 1;
    public static final int EXPANDED_STATE_FULL = 3;
    public static final int MOVEMENT_GRANULARITY_CHARACTER = 1;
    public static final int MOVEMENT_GRANULARITY_WORD = 2;
    public static final int MOVEMENT_GRANULARITY_LINE = 4;

    public static final class AccessibilityAction {
        public static final AccessibilityAction ACTION_CLICK = new AccessibilityAction(AccessibilityNodeInfo.ACTION_CLICK, null);
        public static final AccessibilityAction ACTION_LONG_CLICK = new AccessibilityAction(AccessibilityNodeInfo.ACTION_LONG_CLICK, null);
        public static final AccessibilityAction ACTION_ACCESSIBILITY_FOCUS = new AccessibilityAction(AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS, null);
        public static final AccessibilityAction ACTION_CLEAR_ACCESSIBILITY_FOCUS = new AccessibilityAction(AccessibilityNodeInfo.ACTION_CLEAR_ACCESSIBILITY_FOCUS, null);
        public static final AccessibilityAction ACTION_SCROLL_FORWARD = new AccessibilityAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD, null);
        public static final AccessibilityAction ACTION_SCROLL_BACKWARD = new AccessibilityAction(AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD, null);
        public static final AccessibilityAction ACTION_SCROLL_UP = new AccessibilityAction(16908344, null);
        public static final AccessibilityAction ACTION_SCROLL_DOWN = new AccessibilityAction(16908346, null);
        public static final AccessibilityAction ACTION_SCROLL_LEFT = new AccessibilityAction(16908345, null);
        public static final AccessibilityAction ACTION_SCROLL_RIGHT = new AccessibilityAction(16908347, null);

        private final int id;
        private final CharSequence label;
        public AccessibilityAction(int id, CharSequence label) {
            this.id = id;
            this.label = label;
        }
        public int getId() { return id; }
        public CharSequence getLabel() { return label; }
        @Override public boolean equals(Object o) { return (o instanceof AccessibilityAction) && ((AccessibilityAction) o).id == id; }
        @Override public int hashCode() { return id; }
    }

    public static final class RangeInfo {
        public static final int RANGE_TYPE_PERCENT = 2;
        public static final RangeInfo INDETERMINATE = new RangeInfo(0, 0f, 0f, 0f);
        public final int type;
        public final float min, max, current;
        public RangeInfo(int type, float min, float max, float current) {
            this.type = type;
            this.min = min;
            this.max = max;
            this.current = current;
        }
        public static RangeInfo obtain(int type, float min, float max, float current) {
            return new RangeInfo(type, min, max, current);
        }
    }

    private final List<AccessibilityAction> actions = new ArrayList<>();
    private final List<Integer> children = new ArrayList<>();
    private CharSequence contentDescription;
    private CharSequence text;
    private CharSequence className;
    private CharSequence packageName;
    private String viewIdResourceName;
    private boolean enabled = true;
    private boolean clickable = false;
    private boolean longClickable = false;
    private boolean focusable = false;
    private boolean checkable = false;
    private boolean checked = false;
    private boolean selected = false;
    private boolean heading = false;
    private boolean scrollable = false;
    private boolean editable = false;
    private boolean visibleToUser = true;
    private boolean accessibilityFocused = false;
    private boolean contentInvalid = false;
    private int liveRegion = 0;
    private int expandedState = 0;
    private RangeInfo rangeInfo;
    private final Rect boundsInScreen = new Rect();
    public View traversalAfterView;
    public int traversalAfterVirtualId = View.NO_ID;
    public View traversalBeforeView;
    public int traversalBeforeVirtualId = View.NO_ID;

    public AccessibilityNodeInfo() {}
    public static AccessibilityNodeInfo obtain() { return new AccessibilityNodeInfo(); }
    public static AccessibilityNodeInfo obtain(View source) { return new AccessibilityNodeInfo(); }
    public static AccessibilityNodeInfo obtain(View source, int virtualDescendantId) { return new AccessibilityNodeInfo(); }

    public List<AccessibilityAction> getActionList() { return new ArrayList<>(actions); }
    public void addAction(AccessibilityAction action) { if (action != null && !actions.contains(action)) actions.add(action); }
    public void addAction(int action) { addAction(new AccessibilityAction(action, null)); }
    public boolean removeAction(AccessibilityAction action) { return actions.remove(action); }
    public void addChild(View root, int virtualDescendantId) { children.add(virtualDescendantId); }
    public List<Integer> getChildrenForTest() { return children; }
    public void setParent(View root) {}
    public void setParent(View root, int virtualDescendantId) {}
    public void setSource(View root) {}
    public void setSource(View root, int virtualDescendantId) {}
    public CharSequence getContentDescription() { return contentDescription; }
    public void setContentDescription(CharSequence s) { contentDescription = s; }
    public CharSequence getText() { return text; }
    public void setText(CharSequence s) { text = s; }
    public CharSequence getClassName() { return className; }
    public void setClassName(CharSequence s) { className = s; }
    public CharSequence getPackageName() { return packageName; }
    public void setPackageName(CharSequence s) { packageName = s; }
    public String getViewIdResourceName() { return viewIdResourceName; }
    public void setViewIdResourceName(String s) { viewIdResourceName = s; }
    public boolean isEnabled() { return enabled; }
    public void setEnabled(boolean b) { enabled = b; }
    public boolean isClickable() { return clickable; }
    public void setClickable(boolean b) { clickable = b; }
    public boolean isLongClickable() { return longClickable; }
    public void setLongClickable(boolean b) { longClickable = b; }
    public boolean isFocusable() { return focusable; }
    public void setFocusable(boolean b) { focusable = b; }
    public boolean isCheckable() { return checkable; }
    public void setCheckable(boolean b) { checkable = b; }
    public boolean isChecked() { return checked; }
    public void setChecked(boolean b) { checked = b; }
    public boolean isSelected() { return selected; }
    public void setSelected(boolean b) { selected = b; }
    public boolean isHeading() { return heading; }
    public void setHeading(boolean b) { heading = b; }
    public boolean isScrollable() { return scrollable; }
    public void setScrollable(boolean b) { scrollable = b; }
    public boolean isEditable() { return editable; }
    public void setEditable(boolean b) { editable = b; }
    public boolean isVisibleToUser() { return visibleToUser; }
    public void setVisibleToUser(boolean b) { visibleToUser = b; }
    public boolean isAccessibilityFocused() { return accessibilityFocused; }
    public void setAccessibilityFocused(boolean b) { accessibilityFocused = b; }
    public boolean isContentInvalid() { return contentInvalid; }
    public void setContentInvalid(boolean b) { contentInvalid = b; }
    public int getLiveRegion() { return liveRegion; }
    public void setLiveRegion(int m) { liveRegion = m; }
    public int getExpandedState() { return expandedState; }
    public void setExpandedState(int s) { expandedState = s; }
    public RangeInfo getRangeInfo() { return rangeInfo; }
    public void setRangeInfo(RangeInfo r) { rangeInfo = r; }
    public void setBoundsInScreen(Rect r) { boundsInScreen.set(r.left, r.top, r.right, r.bottom); }
    public void getBoundsInScreen(Rect out) { out.set(boundsInScreen.left, boundsInScreen.top, boundsInScreen.right, boundsInScreen.bottom); }
    public void setTraversalAfter(View view) {
        traversalAfterView = view;
        traversalAfterVirtualId = View.NO_ID;
    }

    public void setTraversalAfter(View root, int virtualDescendantId) {
        traversalAfterView = root;
        traversalAfterVirtualId = virtualDescendantId;
    }

    public void setTraversalBefore(View view) {
        traversalBeforeView = view;
        traversalBeforeVirtualId = View.NO_ID;
    }

    public void setTraversalBefore(View root, int virtualDescendantId) {
        traversalBeforeView = root;
        traversalBeforeVirtualId = virtualDescendantId;
    }
}
