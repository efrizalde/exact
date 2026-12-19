static ExactOwnerSample g_owner;
static int g_owner_calls;
static int g_second_calls;
int probe_second_calls(void) { return g_second_calls; }
static float g_owner_keyboard = -1;
float probe_owner_keyboard(void) { return g_owner_keyboard; }
static bool g_cover = true;
void probe_contain(void) { g_cover = false; }
void probe_cover(void) { g_cover = true; }
int probe_owner_calls(void) { return g_owner_calls; }
ExactOwnerSample probe_owner(void) { return g_owner; }
int32_t exact_session_update_owner(void *s, ExactContentOwnerId id, const ExactOwnerSample *sample) {
    if (!sample || id.generation != 2) return -1;
    if (id.node == 8 && sample->width == 220) {
        g_second_calls++;
        return 1;
    }
    if (id.node != 7) return -1;
    g_owner = *sample;
    g_owner_calls++;
    return sample->cover ? 0 : 1;
}
int32_t exact_session_update_owner_with_keyboard(void *s, ExactContentOwnerId id, const ExactOwnerSample *sample, float keyboard) {
    g_owner_keyboard = keyboard;
    return exact_session_update_owner(s, id, sample);
}
static float g_min_left = -1, g_min_right = -1;
float probe_min_left(void) { return g_min_left; }
float probe_min_right(void) { return g_min_right; }
int32_t exact_session_update_controller(void *s, ExactContentOwnerId id, const ExactOwnerSample *sample, float left, float right, const float *keyboard) {
    g_min_left = left;
    g_min_right = right;
    g_owner_keyboard = keyboard ? *keyboard : -1;
    return exact_session_update_owner(s, id, sample);
}
static ExactLayoutRegions g_regions;
ExactLayoutRegions probe_regions(void) { return g_regions; }
int32_t exact_session_update_controller_regions(void *s, ExactContentOwnerId id, const ExactOwnerSample *sample, float left, float right, const float *keyboard, const ExactLayoutRegions *regions) {
    if (!regions) return -1;
    g_regions = *regions;
    return exact_session_update_controller(s, id, sample, left, right, keyboard);
}

static ExactNativeBand g_chain[16];
static size_t g_count;
ExactNativeBand probe_band(size_t i) {
    return i < g_count ? g_chain[i] : (ExactNativeBand){0};
}
int32_t exact_session_update_controller_chain(void *s, ExactContentOwnerId id, const ExactOwnerSample *sample, float left, float right, const float *keyboard, const ExactLayoutRegions *regions, const ExactNativeBand *chain, size_t count) {
    if (count > 16 || !chain || !count) return -1;
    g_count = count;
    memcpy(g_chain, chain, count * sizeof(*chain));
    return exact_session_update_controller_regions(s, id, sample, left, right, keyboard, regions);
}

int32_t exact_session_resize_placed_chain(void *s, const ExactViewportSample *sample, float gap, const ExactNativeBand *chain, size_t count) {
    if (count > 16 || !chain || !count) return -1;
    g_count = count;
    memcpy(g_chain, chain, count * sizeof(*chain));
    return exact_session_resize_placed(s, sample, gap);
}

static ExactLayoutRegions view_regions;
static ExactSafeAreaInsets view_guide;
ExactLayoutRegions probe_view_regions(void) { return view_regions; }
ExactSafeAreaInsets probe_guide(void) { return view_guide; }
uint8_t exact_session_next_view_geometry(void *s, size_t *cursor, ExactContentOwnerId *out) {
    if (*cursor != 0) return 0;
    *cursor = 1;
    *out = (ExactContentOwnerId){.node = 93, .generation = 2};
    return 3;
}
int32_t exact_session_update_view_geometry(void *s, uint64_t revision, ExactContentOwnerId id, const ExactLayoutRegions *regions, const ExactSafeAreaInsets *guide) {
    if (id.node != 93 || id.generation != 2) return -1;
    bool changed = regions || guide || view_regions.present || view_guide.left != 0;
    view_regions = regions ? *regions : (ExactLayoutRegions){0};
    view_guide = guide ? *guide : (ExactSafeAreaInsets){0};
    return changed;
}

static ExactScrollMeasurement g_scroll;
static int g_scroll_calls;
static uint8_t g_scroll_fields;
void probe_scroll_fields(uint8_t fields) { g_scroll_fields = fields; }
ExactScrollMeasurement probe_scroll(void) { return g_scroll; }
int probe_scroll_calls(void) { return g_scroll_calls; }

uint8_t exact_session_next_scroll_geometry(void *s, size_t *cursor, ExactContentOwnerId *id) {
    if ((*cursor)++ != 0) return 0;
    *id = (ExactContentOwnerId){.node = 94, .generation = 2};
    return g_scroll_fields;
}

int32_t exact_session_update_scroll_geometry(void *s, uint64_t rev, ExactContentOwnerId id,
                                             const ExactScrollMeasurement *sample) {
    if (id.node != 94 || id.generation != 2) return -1;
    g_scroll_calls++;
    g_scroll = sample ? *sample : (ExactScrollMeasurement){0};
    return 1;
}
