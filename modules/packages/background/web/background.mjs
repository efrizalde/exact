// `@exact/background` Web ES module (LLP 1209.003 D1 table row 7, LLP 1266.003).
// Explicit schema-declared Web refusal: browsers do not provide universal OS-scheduled
// headless background sync wakes across platforms; ordinary foreground visibilitychange
// refresh works independently.

export const PACKAGE_ID = "@exact/background";
export const TARGET = "web";
export const DECLARED_REFUSAL_REASON =
  "Web does not provide OS-scheduled headless background sync wakes (LLP 1209.003 D1)";

export class DeclaredRefusalError extends Error {
  constructor(operation) {
    super(
      `${PACKAGE_ID}.${operation} refused on ${TARGET}: ${DECLARED_REFUSAL_REASON} Fix: guard background wake calls with queryAvailability() or refresh on foreground visibilitychange.`,
    );
    this.name = "DeclaredRefusalError";
    this.code = "declared.refusal";
    this.packageId = PACKAGE_ID;
    this.target = TARGET;
    this.operation = operation;
    this.reason = DECLARED_REFUSAL_REASON;
  }
}

export function queryAvailability() {
  return {
    packageId: PACKAGE_ID,
    target: TARGET,
    supported: false,
    status: "declared-refusal",
    lifetime: "none",
    minRecurringIntervalMs: null,
    reason: DECLARED_REFUSAL_REASON,
  };
}

export function createBackgroundSession({ sessionId = 0 } = {}) {
  let destroyed = false;
  const refuse = (op) => {
    if (destroyed) {
      throw new Error(`${PACKAGE_ID} session ${sessionId} is destroyed`);
    }
    throw new DeclaredRefusalError(op);
  };
  return {
    packageId: PACKAGE_ID,
    target: TARGET,
    sessionId,
    queryAvailability,
    requestSync: () => refuse("requestSync"),
    registerSync: () => refuse("registerSync"),
    unregisterSync: () => refuse("unregisterSync"),
    enqueueTransfer: () => refuse("enqueueTransfer"),
    isDestroyed: () => destroyed,
    destroy: () => {
      destroyed = true;
    },
  };
}

/**
 * Web host extension entry point loaded by `host/web-js/build.mjs` (`ext-<name>.js`).
 * Every wake operation surfaces the explicit schema-declared Web refusal (LLP 1209.003 D1).
 */
export function implementation(context = {}) {
  const cfg = context.config ?? {};
  const session = createBackgroundSession({
    sessionId: Number.isInteger(cfg.sessionId) ? cfg.sessionId : 0,
  });
  return {
    queryAvailability: () => session.queryAvailability(),
    requestSync: () => session.requestSync(),
    registerSync: () => session.registerSync(),
    unregisterSync: () => session.unregisterSync(),
    enqueueTransfer: () => session.enqueueTransfer(),
    destroy: () => session.destroy(),
  };
}
