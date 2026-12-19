import { describe, expect, test } from "bun:test";
import {
  createBackgroundSession,
  DECLARED_REFUSAL_REASON,
  DeclaredRefusalError,
  implementation,
  queryAvailability,
} from "./background.mjs";

describe("@exact/background web declared refusal (LLP 1209.003 D1 row 7)", () => {
  test("reports schema-declared refusal via queryAvailability()", () => {
    const state = queryAvailability();
    expect(state.supported).toBe(false);
    expect(state.status).toBe("declared-refusal");
    expect(state.lifetime).toBe("none");
    expect(state.minRecurringIntervalMs).toBeNull();
    expect(state.reason).toBe(DECLARED_REFUSAL_REASON);
  });

  test("refuses every operation with DeclaredRefusalError and supports destroy()", () => {
    const a = createBackgroundSession({ sessionId: 1 });
    const b = createBackgroundSession({ sessionId: 2 });

    for (const op of ["requestSync", "registerSync", "unregisterSync", "enqueueTransfer"]) {
      let caught = null;
      try {
        a[op]();
      } catch (err) {
        caught = err;
      }
      expect(caught).toBeInstanceOf(DeclaredRefusalError);
      expect(caught.code).toBe("declared.refusal");
      expect(caught.target).toBe("web");
      expect(caught.reason).toBe(DECLARED_REFUSAL_REASON);
    }

    a.destroy();
    expect(a.isDestroyed()).toBe(true);
    expect(b.isDestroyed()).toBe(false);
    expect(() => a.registerSync()).toThrow(/destroyed/);
    expect(() => b.registerSync()).toThrow(DeclaredRefusalError);
    b.destroy();
  });

  test("exports host/web-js implementation entry with zero *ForTest methods", () => {
    const impl = implementation({ config: { sessionId: 7 } });
    expect(Object.keys(impl).some((k) => k.endsWith("ForTest"))).toBe(false);
    expect(impl.queryAvailability().supported).toBe(false);
    expect(() => impl.registerSync()).toThrow(DeclaredRefusalError);
    impl.destroy();
  });
});
