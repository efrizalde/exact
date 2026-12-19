// Opt-in signed OTA delivery link unit (LLP 1172.014). Every handle owns one session;
// a crash-marker handle is independent of it and outlives it until released.
#ifndef EXACT_DELIVERY_H
#define EXACT_DELIVERY_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

void *exact_delivery_open(const uint8_t *, size_t);
void *exact_delivery_open_with_prior(const uint8_t *, size_t, uint64_t);
void *exact_delivery_open_bootstrap(const uint8_t *, size_t, const uint8_t *, size_t, const uint8_t *, size_t, const uint8_t *, size_t, uint64_t);
bool exact_delivery_status(void *, const uint8_t **, size_t *);
bool exact_delivery_open_asset(void *, const uint8_t *, size_t, const uint8_t **, size_t *);
// On macOS this ends the borrow of the last launch reply.
bool exact_delivery_mark_first_pixel(void *, uint64_t);
bool exact_delivery_mark_healthy(void *, uint64_t);
bool exact_delivery_mark_abnormal_exit(void *, uint64_t);
bool exact_delivery_mark_clean_exit(void *);
void *exact_delivery_crash_marker_retain(void *);
bool exact_delivery_crash_marker_mark(const void *, uint64_t);
void exact_delivery_crash_marker_release(void *);
bool exact_delivery_suspend(void *);
bool exact_delivery_resume(void *);
bool exact_delivery_abandon(void *);
bool exact_delivery_reject_launch(void *);
uint64_t exact_delivery_launch_sequence(const void *);
bool exact_delivery_is_staged(const void *);
bool exact_delivery_has_boot_attempt(const void *);
bool exact_delivery_report_unhealthy(void *, const uint8_t *, size_t, uint64_t, const uint8_t **, size_t *);
bool exact_delivery_stage_metadata(void *, const uint8_t *, size_t, uint64_t, const uint8_t **, size_t *);
bool exact_delivery_stage_blob_file(void *, uint64_t, const uint8_t *, size_t, const uint8_t *, size_t, const uint8_t *, size_t);
bool exact_delivery_activate(void *, uint64_t, const uint8_t *, size_t);
bool exact_delivery_apply_update(void *, const uint8_t *, size_t, uint64_t);
const uint8_t *exact_delivery_error(void *, size_t *);
void exact_delivery_close(void *);

#endif
