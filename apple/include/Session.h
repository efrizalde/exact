#pragma once
#include <stddef.h>
#include <stdbool.h>
#include "Scene.h"

typedef void (*ExactMeasure)(const uint8_t *, size_t, float, float, ExactSceneMetrics *);
void *exact_session_create(const uint8_t *, size_t, uint64_t, float, float, float, ExactMeasure, void *);
bool exact_session_open(void *, const uint8_t *, size_t);
bool exact_session_resize(void *, float, float, float);
const uint8_t *exact_session_error(void *, size_t *);
void *exact_session_take(void *);
void exact_session_free(void *);
const ExactSceneHeader *exact_revision_header(const void *);
const void *exact_revision_rows(const void *, uint32_t, size_t *);
void exact_revision_release(void *);
bool exact_session_press(void *, const ExactSceneTarget *);
bool exact_session_text(void *, const ExactSceneTarget *, const uint8_t *, size_t);
bool exact_session_back(void *);
bool exact_session_dismiss_modal(void *, uint64_t, uint32_t);
void *exact_app_create(const uint8_t *, size_t);
void exact_app_destroy(void *);
uint64_t exact_app_find_window_by_target(void *, const uint8_t *, size_t);
uint64_t exact_app_auth_epoch(void *);
uint8_t exact_app_scheme(void *);
void *exact_session_create_in_app(void *, uint64_t, bool, bool, float, float, float, ExactMeasure, void *, const uint8_t *, size_t, void *, void (*)(void *), void (*)(void *));
void exact_session_set_webpage_origin(void *, const uint8_t *, size_t);
void exact_session_set_dual_screen(void *, bool);
void exact_session_set_fold_geometry(void *, bool, uint32_t, uint32_t);
int32_t exact_session_set_modal_bounds(void *, uint32_t, float, float);
const uint8_t *exact_session_target_id(void *, size_t *);
bool exact_session_sync_auth_fence(void *);
uint32_t exact_session_take_window_intent(void *, const uint8_t **, size_t *, const uint8_t **, size_t *, bool *, uint64_t *);
uint32_t exact_session_take_host_commands(void *, void *, void (*)(void *, uint32_t, uint32_t));
uint32_t exact_session_acknowledge_host_commands(void *, const ExactSceneAcknowledgement *, void *, void (*)(void *, uint32_t, uint32_t));
uint8_t exact_session_app_scheme(void *);
const uint8_t *exact_session_export_nav(void *, size_t *);
bool exact_session_restore_nav(void *, const uint8_t *, size_t);
bool exact_session_run(void *);
bool exact_session_acknowledge(void *, const ExactSceneAcknowledgement *);
void exact_session_keep_turns(void *);
const uint8_t *exact_session_drive(void *, const uint8_t *, size_t, size_t *);
void *exact_snapshot_create(void);
bool exact_snapshot_admits_canvas(void);
bool exact_snapshot_apply(void *, const void *);
const ExactSceneHeader *exact_snapshot_header(const void *);
const ExactSceneNode *exact_snapshot_node(const void *, uint32_t);
int64_t exact_snapshot_parent(const void *, uint32_t);
typedef struct { double x, y, width, height; } ExactPixelRect;
const uint32_t *exact_snapshot_grid_update(void *, const void *, double, const uint32_t *, size_t, size_t *);
ExactPixelRect exact_snapshot_pixel_rect(const void *, int64_t, ExactPixelRect);
const ExactSceneFont *exact_snapshot_font(const void *, uint32_t);
const uint8_t *exact_snapshot_text(const void *, uint32_t, size_t *);
const uint8_t *exact_snapshot_name(void *, uint32_t, size_t *);
uint32_t exact_snapshot_role(const void *, uint32_t);
bool exact_snapshot_inert(const void *, uint32_t);
const uint32_t *exact_snapshot_order(const void *, size_t *);
bool exact_snapshot_has_modal(const void *);
void exact_snapshot_scroll_extent(const void *, uint32_t, float *, float *);
const ExactSceneEntry *exact_snapshot_entries(const void *, size_t *);
const uint8_t *exact_snapshot_error(const void *, size_t *);
void exact_snapshot_free(void *);
const uint8_t *exact_session_url(void *, size_t *);
bool exact_snapshot_seed_base(void *, const void *);
void *exact_revision_wrong_base(const void *);
bool exact_session_fixtures(void *, const uint8_t *, size_t);
bool exact_session_refuse(void *, const ExactSceneAcknowledgement *);
void *exact_snapshot_whole(const void *);
void *exact_revision_fixture(const uint8_t *, size_t);
const uint32_t *exact_snapshot_all(const void *, size_t *);
int64_t exact_snapshot_place(const void *, uint32_t);

bool exact_session_development_sites(void *, const uint8_t *, size_t);
bool exact_session_scrolled(void *, uint64_t, uint32_t, const ExactSceneTarget *, double, double, bool);
bool exact_session_scroll_quiet(void *, uint32_t, double *, double *);
void exact_session_scroll_interactive(void *, bool);
void exact_session_take_renewed(void *, void *, void (*)(void *, uint32_t));
typedef double (*ExactNow)(void);
typedef struct ExactArmedDeadline ExactArmedDeadline;
typedef struct ExactShownIdentity ExactShownIdentity;
bool exact_armed_deadline_same(const ExactArmedDeadline *, const ExactArmedDeadline *);
void exact_armed_deadline_release(ExactArmedDeadline *);
bool exact_shown_identity_same(const ExactShownIdentity *, const ExactShownIdentity *);
void exact_shown_identity_release(ExactShownIdentity *);
bool exact_session_live_clock(void *, ExactNow);
bool exact_session_deadline(void *, double, double *, double *);
bool exact_session_wake(void *, double);
const uint32_t *exact_snapshot_children(const void *, uint32_t, size_t *);

size_t exact_snapshot_observe(const void *, const uint8_t *, size_t, uint8_t *, size_t);

const void *exact_snapshot_row(const void *, uint32_t, uint64_t);
uint64_t exact_snapshot_node_table_mask(const void *, uint32_t);
bool exact_snapshot_accepts_target(const void *, uint32_t, uint32_t);

// Max-content passes +infinity. Min-content passes negative zero for a
// wrapping label. A definite zero stays positive.
typedef void (*ExactStyledMeasure)(const ExactSceneMeasureRun *, size_t, const ExactSceneMeasureParagraph *, const uint8_t *, size_t, float, ExactSceneMetrics *);
void *exact_session_create_styled(const uint8_t *, size_t, uint64_t, float, float, float, ExactStyledMeasure, void *);
void *exact_session_create_styled_in_app(void *, uint64_t, bool, bool, float, float, float, ExactStyledMeasure, void *, const uint8_t *, size_t, void *, void (*)(void *), void (*)(void *));

#if defined(IMAGES)
bool exact_images_sizes(void *, const ExactSceneNaturalImageSize *, size_t, const uint8_t *, size_t);
void exact_images_ahead(void *, uint32_t, const ExactSceneTarget *, bool, void *, void (*)(void *, const uint8_t *, size_t));
const uint8_t *exact_images_snapshot_source(const void *, uint32_t, size_t *);
#endif

typedef struct ExactIdentifierCursor ExactIdentifierCursor;
typedef void (*ExactIdentifierReceive)(void *, uint32_t, uint32_t, const uint8_t *, size_t);
ExactIdentifierCursor *exact_session_identifiers(void *, ExactIdentifierCursor *, void *, ExactIdentifierReceive);
void exact_identifier_cursor_free(ExactIdentifierCursor *);
const uint8_t *exact_snapshot_side_text(const void *, uint32_t, uint64_t, size_t *);

typedef struct {
    uint32_t node, role, parent_list, row_node, flags, index, id_len;
    float row_y, row_height;
} ExactReorderRow;
typedef void (*ExactReorderRowEmit)(void *, const ExactReorderRow *, const uint8_t *, size_t);
void exact_snapshot_visit_reorders(const void *, void *, ExactReorderRowEmit);

typedef struct { float top, right, bottom, left; } ExactSafeAreaInsets;
typedef struct { uint32_t node, generation; } ExactContentOwnerId;
int32_t exact_session_attach_inspector(void *, uint64_t, ExactContentOwnerId, bool);
typedef struct {
    float width, height;
    ExactSafeAreaInsets safe_area;
    uint32_t cover;
} ExactOwnerSample;
// Use the route's mounted generation and net controller bounds. Set cover to 1
// to observe the band without clearing it, 0 to clear once. NULL withdraws.
// Returns 1 for a new layout, 0 when idle and -1 on refusal.
int32_t exact_session_update_owner(void *, ExactContentOwnerId, const ExactOwnerSample *);
// Docked overlap in controller points, including the bottom band. Zero means hidden.
int32_t exact_session_update_owner_with_keyboard(void *, ExactContentOwnerId, const ExactOwnerSample *, float);
// A mounted controller's physical left/right minimum margins. NULL keyboard inherits.
int32_t exact_session_update_controller(void *, ExactContentOwnerId, const ExactOwnerSample *, float, float, const float *);

typedef struct {
    ExactSafeAreaInsets reach, overlap, keyboard;
} ExactScrollTerms;
typedef struct { float x, y, width, height; } ExactSegmentRect;
typedef struct {
    ExactSafeAreaInsets adjusted;
    ExactSegmentRect frame, content;
} ExactScrollMeasurement;
// Start cursor at zero. Bits 0, 1 and 2 request adjustment, frame and content.
// Bits 3 and 4 select the moving frame origin (x, y). Zero ends the walk.
// Pass a null report on detachment.
uint8_t exact_session_next_scroll_geometry(void *, size_t *cursor, ExactContentOwnerId *);
int32_t exact_session_update_scroll_geometry(void *, uint64_t, ExactContentOwnerId, const ExactScrollMeasurement *);
// Returns false without writing for an obsolete revision or a non-scroll node.
bool exact_session_scroll_terms(void *, uint64_t, uint32_t, ExactScrollTerms *);
// Scroll padding supplied by a matching window, owner or keyboard inset.
// Same publication and output validity rules as exact_session_scroll_terms.
bool exact_session_scroll_padding(void *, uint64_t, uint32_t, ExactSafeAreaInsets *);
typedef struct {
  ExactSafeAreaInsets padding, credit;
} ExactScrollClearance;
bool exact_session_scroll_clearance(void *, uint64_t, uint32_t, ExactScrollClearance *);
// Matching padding reads, in top, right, bottom, left bit order.
typedef struct {
  ExactSafeAreaInsets padding, credit;
  uint8_t edges;
} ExactNavigationClearance;
bool exact_session_navigation_clearance(void *, uint64_t, uint32_t, ExactNavigationClearance *);

#ifdef NATIVE_HINTS
typedef struct {
    uint8_t posture;
    uint8_t cols;
    uint8_t rows;
    bool separating;
    float hinge_x;
    float hinge_w;
    float hinge_y;
    float hinge_h;
    uint8_t segment_count;
    ExactSegmentRect segments[4];
} ExactViewportFold;
typedef struct {
    bool present;
    float edges[5][4];
} ExactLayoutRegions;
uint8_t exact_session_next_view_geometry(void *, size_t *cursor, ExactContentOwnerId *);
int32_t exact_session_update_view_geometry(void *, uint64_t, ExactContentOwnerId, const ExactLayoutRegions *, const ExactSafeAreaInsets *);
typedef struct {
    uint32_t relation;
    uint16_t kinds;
    uint8_t vertical_bar_edge, sidebar_available;
    uint32_t available;
    ExactSegmentRect frame;
    ExactSafeAreaInsets insets;
    uint8_t keyboard_kind; // Unreported, resting, docked or floating on the first entry.
    uint8_t keyboard_tracking, keyboard_near, keyboard_away; // Presence and two masks in top, right, bottom, left order.
    ExactSegmentRect keyboard_frame; // Allocation coordinates, before clipping.
    uint32_t bar_side; // Unreported, clear, left or right on the first entry.
    float bar_width;
} ExactNativeBand;
int32_t exact_session_update_controller_chain(void *, ExactContentOwnerId, const ExactOwnerSample *, float, float, const float *, const ExactLayoutRegions *, const ExactNativeBand *, size_t);
// Submit a controller's regions in the same placement report as its safe area.
int32_t exact_session_update_controller_regions(void *, ExactContentOwnerId, const ExactOwnerSample *, float, float, const float *, const ExactLayoutRegions *);
typedef struct {
    float width;
    float height;
    float font;
    ExactSafeAreaInsets safe_area;
    ExactLayoutRegions regions;
    float keyboard_height;
    ExactViewportFold fold;
    uint32_t preferences;
} ExactViewportSample;
typedef struct {
    uint32_t column;
    uint32_t x_px;
    uint32_t width_px;
    bool visible;
} ExactColumnRect;
int32_t exact_session_resize_with_insets(void *, float, float, float, ExactSafeAreaInsets);
int32_t exact_session_resize_with_sample(void *, const ExactViewportSample *);
int32_t exact_session_keyboard_settled(void *, float);
int32_t exact_session_resize_placed(void *, const ExactViewportSample *, float);
int32_t exact_session_resize_placed_chain(void *, const ExactViewportSample *, float, const ExactNativeBand *, size_t);
size_t exact_session_column_rects(void *, ExactColumnRect *, size_t);
bool exact_session_viewport_cover(void *);
uint64_t exact_session_viewport_layout_pass(void *);
bool exact_session_native(void *, const ExactSceneTarget *, uint32_t, uint64_t, const uint8_t *, size_t);
bool exact_session_native_decision(void *, ExactSceneNativeDecision *);
#endif
#ifdef SCENE_ADMISSION
typedef void (*ExactVisitTitleEmit)(void *, uint64_t, const uint8_t *, size_t);
void exact_snapshot_visit_titles(const void *, void *, ExactVisitTitleEmit);
const uint8_t *exact_snapshot_title(const void *, size_t *);
bool exact_snapshot_apply_measured(void *, const void *, size_t *);
#endif
