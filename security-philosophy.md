<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->

# Security philosophy

Exact compiles declarative UI (Contract) and typed application logic into a shared Rust engine, a retained scene applied by native platform hosts, and minimal compiled DOM output on the web.

This page states the principles behind Exact's security design, defines its adversary model and trust boundaries, separates controls that run today from crates that no host links yet and from designs still on the roadmap, and describes how Exact combines formal verification with automated testing. For vulnerability disclosure instructions, see [Expo's security policy](https://expo.dev/.well-known/security.txt).

## Principles

1. **Shrink the attack surface.**
   The strongest control is code that is never linked ([`rules/RULES.md`](rules/RULES.md)). Every optional subsystem is its own link unit: native apps ship a Rust core over real platform views, with no embedded browser engine, no JavaScript JIT, no server-side scripting runtime, no JavaScript VM or update client when unused, and development hooks isolated in separate link units.

2. **Enforce capability security everywhere.**
   Authority is carried, never ambient. Views are pure, typed declarations with no I/O and no author-accessible raw HTML sinks, crossing schema-generated boundaries. External I/O is default-deny in `grants/`, enforced below JavaScript, scoped per session with zero process-wide mutable state, and gated on runner-minted async capabilities. Exact runs TypeScript on its own Rust JavaScript engine, `ibex3` (developed in [`expo/ibex3`](https://github.com/expo/ibex3)), inside a resource-bounded, locked-down VM, with per-package object-capability binding and revocation in bring-up.

3. **Prove everything we can.**
   Where a core semantic or verifier property can be stated mathematically, we prove it in Lean 4 rather than relying only on tests. Contract has a machine-checked Lean 4 formal semantics proving type soundness, transaction laws, lowering, and component expansion ([`semantics/README.md`](semantics/README.md)), and the expression VM copied from Exact 2 has a Charon/Aeneas extraction proof ([`semantics/vm-extract/README.md`](semantics/vm-extract/README.md)). In [`expo/ibex3`](https://github.com/expo/ibex3/tree/main/formal/aristotle), we also use Harmonic's **Aristotle** to run code-level release-binary verification audits alongside Lean 4 models.

4. **Use AI and automation aggressively on everything we can't prove.**
   Everything outside formal proofs is exercised continuously by deterministic automation and AI review: differential testing against the Lean 4 oracle (`engine/core-difftest/`, `semantics/`), an executable contract model and hostless schedule explorer ([`model/`](model/README.md), [`explore/`](explore/README.md)), 84 mutating seeded-defect patches in `delivery/` ([`delivery/tests/seeds/`](delivery/tests/seeds/README.md)), AI-authored and multi-family AI-reviewed code changes, and automated merge-queue verification gates.

---

## How Exact thinks about security

Application frameworks typically accumulate security debt through layering: an embedded browser engine plus a JIT compiler plus an OS scripting runtime on desktop, a DOM-wide scripting model plus manually maintained headers on the web, or scattered native manifests and third-party modules on mobile. Each layer widens the vulnerability surface and shifts security onto per-app checklists that drift over time.

Exact approaches security along two axes: **architecture** (shrink the surface and eliminate ambient authority) and **assurance** (prove core invariants mathematically and test everything else continuously).

- **Pay-for-what-you-use link units.** A static web page compiles to HTML with zero script. A native app without JavaScript logic links no JavaScript VM. An app without over-the-air delivery links no updater. Unused features add zero bytes and zero attack surface.
- **Typed boundaries and session isolation.** Cross-boundary records are generated from one schema, asynchronous completions enter through runner-minted capabilities identifying session, generation, owner, and class, and mutable state (filesystem roots, file locks, secret leases) is session-owned with zero process-wide globals.
- **One trust model across delivery and tooling (`trust/`, `delivery/`).** Release bundles and toolchain downloads share a `#![forbid(unsafe_code)]` TUF-derived root-chained verifier.
- **Explicit status honesty.** Exact is an early preview under active development ([README.md](README.md)). Security evaluation requires knowing what running hosts enforce today, what is built and unit-tested in-tree but not linked, and what remains on the roadmap.

---

## Adversary model and trust boundaries

### Adversaries in scope

1. **Accidental application bugs.** Unescaped view data, unsafe URL schemes, open redirects, path traversal, over-broad manifests, or forgotten production flags.
2. **Compromised pure-JS dependencies.** A malicious or hijacked package imported by application TypeScript attempting to read ungranted files, exfiltrate data to unlisted origins, evaluate dynamic code, or abuse ambient OS APIs.
3. **Malicious network peers and untrusted content.** Remote APIs issuing cross-origin `3xx` redirects to internal endpoints, malformed payloads crossing the data-to-UI seam, or untrusted Markdown and links (including model-generated text) rendered in the UI.
4. **Compromised update origin or online release signing key.** An attacker serving tampered, replayed, downgraded, or privilege-escalating bundles, or stealing an online targets signing key.
5. **Localhost and cross-origin attacks against development tooling.** Malicious web pages attempting DNS rebinding, CSRF, or symlink traversal against the local studio server.

### Out of scope (enforced by the OS or external review, not Exact)

1. **In-process C/C++ or `unsafe` FFI memory corruption.** Native hosts run in a **single OS process** linking platform SDKs, C/C++ libraries (such as SQLite and the JavaScript engine's native parts), and narrow `unsafe` Rust FFI boundaries (`filesystem/`, `fs/`, `secrets/`, `apple/auth/`, `js/ibex/`, native host shims). A memory-corruption exploit inside the process bypasses Rust grant checks; the OS sandbox is the fallback boundary.
2. **Hostile first-party native code.** Custom Rust crates, Swift/Kotlin modules, or native view escape hatches linked into an app run with full process privileges.
3. **Compromised host OS or privileged local attacker.** Exact cannot protect data or keys from a compromised kernel or root user.

### Trust boundaries

| Boundary | Intended protection | Enforcing mechanism |
|---|---|---|
| **View layer (Contract)** | View-layer XSS, raw HTML injection, untyped data reaching UI | Pure static Contract views, schema-generated boundaries, closed type conformance, pure Rust Markdown parser (`markdown/`) |
| **Application I/O (`grants/`)** | Ungranted network egress, redirect-laundered SSRF, path traversal, symlink/TOCTOU escapes | Default-deny `grants/` enforced in Rust across the data seam and module doors; dir-fd and Windows handle-relative file walks in `filesystem/` for build tools, and in `fs/` (not yet linked by app hosts) |
| **JavaScript execution** | Dynamic code evaluation, ambient OS/runtime access, cross-package capability leakage | Build-time static check (`js/admit/`, interim); `js/ibex/` bounds heap and execution time, freezes intrinsics, disables `eval` and `Function`, and exposes no raw file, network, or environment carriers in hosts today; capability-grant carriers in `js/ibex/` are tested in-tree awaiting host wiring, and per-package object-capability confinement in `ibex3` is on the roadmap |
| **Web document boundary** | Script injection, inline script execution, unauthorized workers | Minimal compiled DOM + per-document SHA-256 `script-src` and `worker-src` CSP (`web/src/chunk_policy.rs`); grant-derived `connect-src` planned |
| **Native OS process** | Compromised app code reaching user files, hardware, or other apps | Platform OS sandbox (iOS/Android app sandboxes, macOS App Sandbox when enabled); **no OS process sandbox on desktop Linux or Windows** |
| **Signed delivery and toolchain (`trust/`, `delivery/`)** | Tampered artifacts, rollbacks, freeze/replay, grant expansion | `#![forbid(unsafe_code)]` TUF-derived root-chained verification (active for `toolchain/`); `delivery/` with its binary grant envelope (`BinaryEnvelope`) is an optional link unit in Apple (iOS and macOS), Android, Linux, and web apps |

---

## Status of security controls at this commit

Because Exact is in active bring-up, security controls fall into three distinct tiers:

| Tier | Subsystems | Exact status |
|---|---|---|
| **1. Active in hosts or tools today** | `grants/`, `filesystem/`, `session/`, `markdown/`, `web/src/chunk_policy.rs` (`script-src`, `worker-src 'none'` / `'self'`), `trust/` + `toolchain/`, `studio/server/`, `js/admit/`, `js/ibex/` (VM bounds, frozen intrinsics, no `eval`/`Function`), `secrets/` (Linux, `apple/auth/`, auth/OAuth doors, `engine/js-carrier/`, `local-auth`), `delivery/` (optional on Apple, Android, Linux, and web) | Enforced in code that runs today. Note the scope limits below (for example, `js/admit/` is an interim static check, and an app links `delivery/` only when opted in). |
| **2. Implemented and tested in-tree, not linked by any host** | `fs/` (`exact-fs`), `js/ibex/` capability-grant carriers (`CapSecSession`), `BuildAuthority` (`plan/analysis/src/delivery.rs`), `secrets/` Windows Credential Manager backend and Android backup-exclusion XML checker, `web/src/chunk_policy.rs` `worker-src blob:` and `build_document_csp_with_connect`, `semantics/vm-extract/` | Built and tested inside their own crates, with zero production host callers today. `semantics/vm-extract/` covers the VM copied from Exact 2, which no host links; it does not cover `engine/core-eval/`. |
| **3. Planned or in bring-up** | Per-package object-capability confinement in `ibex3`, production-build refusal of development-only network grants, Android Keystore credential backend, grant-derived web `connect-src` / `default-src` / `Permissions-Policy`, coverage-guided fuzzing | `ibex3` is developed in [`expo/ibex3`](https://github.com/expo/ibex3) and is not yet verified against full Test262 and unmodified JavaScript SDK suites. |

---

## Core architecture and active controls

### Memory safety and minimal link units

- **Safe Rust core.** Core crates, including `plan/`, `kernel/schema/`, `kernel/style/`, `motion/`, `route/`, `markdown/`, `session/`, `trust/`, `delivery/`, and the compiler library crates, compile with `#![forbid(unsafe_code)]`. `unsafe` Rust is restricted to thin platform FFI boundaries (`filesystem/`, `fs/`, `secrets/`, `apple/auth/`, `js/ibex/`, native host adapters, GPU shims).
- **Single-process reality.** Native hosts execute in one OS process alongside platform frameworks and C/C++ libraries. Rust prevents memory corruption inside `#![forbid(unsafe_code)]` crates, not inside linked C/C++ dependencies or FFI shims.
- **Zero-HTML view layer and safe Markdown.** Contract views are pure, non-recursive declarations with no author-accessible raw HTML sinks. Untrusted Markdown (including model-generated responses) is parsed in pure `#![forbid(unsafe_code)]` Rust (`markdown/src/lib.rs`), where raw HTML is treated as inert text rather than parsed into DOM elements.

### Capability enforcement today (`grants/`, `session/`)

- **Default-deny grants ([`grants/`](grants/Cargo.toml)).** Used by the compiler (`contract/cli/`), `plan/kernel-helpers/`, the data seam (`data/seam/`), `secrets/`, `toolchain/`, package doors (`modules/door/`, `background`, `oauth`), and the unlinked capability carriers in `js/ibex/`. External I/O requires explicit grants. `grants/` parses `local-network` and optional `development` loopback permissions, though rejecting development-only network grants automatically in production builds is not wired yet.
- **Syntactic URL matching scope.** Network grants match parsed origin tuples (`scheme`, normalized `host`, `port`), explicit subdomain wildcards, or explicit schemes, and `local-network` excludes literal cloud metadata endpoints. Hostname matching is syntactic rather than resolved-IP pinning: it blocks redirect-laundered cross-origin SSRF when transports validate hops, but does not by itself eliminate DNS-rebinding TOCTOU windows without transport-level IP checks.
- **Confined filesystem walks.** The build tools (`cli/`, `contract/cli/`, `toolchain/`, `web/`) open paths through [`filesystem/`](filesystem/Cargo.toml), which validates paths component-by-component and opens owned directory file descriptors with `O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK` on Unix (`filesystem/src/directory.rs`) and handle-relative `NtCreateFile` checks rejecting reparse points on Windows (`filesystem/src/directory_windows.rs`). [`fs/`](fs/Cargo.toml) builds on the same Unix dir-fd and Windows handle-relative model (`fs/src/fs.rs`, `fs/src/app_fs_unix.rs`, `fs/src/app_fs_windows.rs`) to add virtual namespaces (`app:`, `doc:`, `home:`, `bundle:`), grant admission, chosen-document leases, and session-owned `FsRoots` and `LockTable`, but no host links it yet.
- **Development hook isolation.** Apple development listeners live in a separate link unit (`apple/development/`), and Apple release builds omit development hooks (`-D DEVELOPMENT`). `BuildAuthority::PRODUCTION` and `BuildAuthority::development_linked()` (`plan/analysis/src/delivery.rs`, gated on tests or the `dev-authority` feature) are implemented and unit-tested in-tree, awaiting host callers.
- **Hardened local studio server ([`studio/server/src/main.rs`](studio/server/src/main.rs)).** Enforces loopback `Origin` and `Sec-Fetch-Site` checks when present (rejecting duplicate headers and cross-site requests), requires a per-session random bearer token (`Authorization: Bearer <token>`) on every `POST`, and walks static files component-by-component with `O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC`.

### Web CSP today vs. planned (`web/src/chunk_policy.rs`)

- Both document builders in `web/src/chunk_policy.rs` name each inline script by SHA-256 hash and set `object-src 'none'`, `base-uri 'none'`, and `frame-ancestors 'self'`. Split publications emit `worker-src 'none'`; live Markdown reader builds emit `worker-src 'self'` (when a web source worker is declared) or `worker-src 'none'`, plus `'wasm-unsafe-eval'`.
- The `worker-src blob:` (`links_verified_workers`) branch and `build_document_csp_with_connect` (explicit connection origins) exist in `web/src/chunk_policy.rs` and are unit-tested, awaiting production wiring. Deriving `connect-src`, `default-src`, and `Permissions-Policy` from grants is planned.

---

## Signed delivery and credential storage

### Unified trust and signed delivery (`trust/`, `delivery/`)

- **Active in `toolchain/`, optional in app hosts.** [`trust/`](trust/src/lib.rs) (`#![forbid(unsafe_code)]`) verifies signed toolchain metadata in `toolchain/` today. [`delivery/`](delivery/src/lib.rs) (`#![forbid(unsafe_code)]`) builds on `trust/` for app updates. Hosts link it optionally: `apple/delivery/` on iOS and macOS, the Android session's `delivery` feature, the Linux host's `signed-updates` feature, and opt-in web builds (`web/src/delivery.rs` validates `delivery.json` at build time and attaches `web/src/delivery.js`, a WebCrypto Ed25519 TUF verifier with grant-envelope and rollback checks). Windows and terminal hosts do not link `delivery/`.
- **Design guarantees:**
  - TUF-derived root-chained verification (`verify_root_chain`, `verify_release`) with bounded metadata sizes (`ROOT_LIMIT`, `TARGETS_LIMIT`, `TIMESTAMP_LIMIT`), bounded freshness windows, monotonic sequence floors, and offline threshold root rotation.
  - Atomic dir-fd generation staging on Unix (path and symlink-metadata checks on non-Unix), crash-loop detection and rollback (`BootId`, `CrashMarker`), and an immutable binary grant envelope (`BinaryEnvelope`) refusing updates that widen grants beyond what the signed native binary permits.
- **Signing-key compromise model:** Compromise of an online targets signing key grants an attacker full execution within the binary's existing grant envelope (access to granted origins, secrets, and local user data). Offline threshold root keys isolate recovery: operators can rotate and revoke compromised targets keys without shipping a new binary. High-assurance apps that do not need over-the-air updates can omit the delivery link unit entirely.

### Platform credential storage (`secrets/`) and data at rest

- **[`secrets/`](secrets/src/lib.rs):** Defines typed credential traits (`TypedBackend` and `LeasedBackend`), with typed errors distinguishing `UnavailableBeforeFirstUnlock` from an absent secret (`Ok(None)`). Today, `secrets/` provides the Linux Secret Service store with an explicitly logged `0600` file fallback (linked optionally by `host/linux` under its `account` feature), and backs `apple/auth/`, `apple/account-origin/`, `engine/js-carrier/`, `auth/door/`, `auth/oauth/`, and `modules/packages/local-auth`. The Apple Keychain store, whose items open after the device's first unlock and are never copied to another device, is its own link unit, `apple/auth/`, linked only by an app that signs in. `WindowsCredentialBackend` (`TypedBackend` only, in `secrets/src/windows.rs`, not linked by `host/windows/`) and an Android backup-exclusion XML validator (`secrets/src/lib.rs`, not wired into `android/`) are tested in-tree only; no Android Keystore backend exists in `secrets/` or `android/` yet.
- **Local data at rest:** Application data stored in SQLite or `app:/data` is **not** application-layer encrypted; confidentiality at rest relies on OS full-disk encryption and platform file protection. Credentials and tokens should live in OS credential vaults (`secrets/`), not ordinary app files or logs.

---

## JavaScript confinement and `ibex3`

- **Interim static check (`js/admit/`):** `js/ts-build/` runs `js/admit/` at build time. It relies on static token bans that are slated for replacement by runtime confinement, so treat it as an interim check rather than a stand-alone security boundary.
- **The `ibex3` carrier today (`js/ibex/`):** Native hosts (Apple, Android, Linux, and terminal) run app TypeScript on `ibex3` through `js/ibex/` (`host/windows/` does not link `js/ibex/`). Today, `IbexAppCarrier` enforces VM containment: a heap cap (64 MiB default), a wall-clock timeout (2,000 ms default, with a 50M-instruction fuel backstop when set to 0), frozen intrinsics, and disabled `eval` and `Function`. Running hosts leave no capability resolver attached and do not expose raw file, network, environment, or native-module carriers directly to app JavaScript (only prelude `console`, `crypto`, Web Events, optional `Intl`, and declared `local/*` plan calls). Grant-checked capability carriers (`CapSecSession`, `ExactFsCarrier`, `ExactHttpCarrier`, `ExactEnvCarrier`, `ExactNativeModuleCarrier`) exist in `js/ibex/` and pass crate tests, awaiting host wiring.
- **Object-capability model in `ibex3`:** The [capability-security RFC](https://github.com/expo/ibex3/blob/main/llp/0006.005-capability-security-model.rfc.md) in [`expo/ibex3`](https://github.com/expo/ibex3) defines:
  - **Compile-time lexical capability binding per lockfile-pinned `PackageId`:** Packages receive capabilities only through explicit `exact:*` virtual imports (or opt-in `inject_globals`), with package-to-package import edge allow-lists and path confinement.
  - **Unforgeable, attenuated, revocable `HostCap` handles:** Every host effect crosses an explicit host-minted handle backed by a host-owned generational `CapTable` with synchronous `RevocationEpoch` checks before host commit.
  - **Hardened intrinsics and no runtime compiler:** `lockdown_intrinsics` freezes primordials, `Function.prototype.constructor` throws `ForbiddenGlobal`, legacy global `RegExp.$1–$9` channels are absent, and no JavaScript parser or compiler links into production runtime binaries.
- **Honest tradeoff: bespoke VM risk.** Replacing a battle-tested third-party JavaScript engine with a custom VM (`ibex3` has its own garbage collector, `mmap` memory cage, `.ibc` bytecode verifier, and C dispatch loop) trades an existing engine's CVE stream for **new custom-VM memory-safety risk**. Before `ibex3` runs untrusted or third-party JavaScript dependencies in production apps, retiring that risk requires full Test262 and SDK conformance, continuous coverage-guided fuzzing of the bytecode verifier, GC and builtins, sanitizer and GC-stress runs (`ASan`/`UBSan`), formal verification of critical verifier and value invariants, and external third-party security review.

---

## Formal verification (Lean 4, Charon/Aeneas, and Aristotle)

Exact distinguishes clearly between **language/VM correctness proofs** and **security-control proofs**:

### What is machine-checked in Lean 4 in this repository

- **Contract language semantics ([`semantics/README.md`](semantics/README.md)):** Machine-checked Lean 4 definitions and proofs of operational, big-step, and axiomatic semantics, type soundness (`StepSound.lean`, `BootSound.lean`), transaction laws, IEEE-754 binary64 rounding, compiler lowering, and component expansion. These prove **language and compiler correctness**. They do **not** prove `grants/`, `fs/`, `trust/`, `delivery/`, or web CSP.
- **Extracted expression VM (`semantics/vm-extract/`):** Extracts the Rust expression VM copied from Exact 2 (`semantics/vm-extract/src/machine.rs`, which no host links today) to Lean 4 via Charon and Aeneas and proves refinement against `Contract/Vm.lean`, with no `sorry` in the proof files and standard Lean axioms only. Two boundaries matter:
  1. The extraction instantiates `machine.rs` with modeled `Val`/`Host` types and does **not** prove absence of panics; in [`copied/semantics.toml`](copied/semantics.toml), `vm-extract` requires a pinned `CHARON` binary and reports unavailable (`exit 77`) when absent.
  2. Exact's own evaluator (`engine/core-eval/`) is separate from the copied `machine.rs` and is verified by differential testing (`engine/core-difftest/`), not by Charon/Aeneas extraction.

### Harmonic Aristotle audits in `expo/ibex3`

In the sibling [`expo/ibex3`](https://github.com/expo/ibex3) repository, Harmonic's **Aristotle** is used alongside `expo/ibex3`'s Lean 4 oracle (`formal/IbexFormal/`) to run x86-64 release-binary code-level verification audits archived under [`formal/aristotle/`](https://github.com/expo/ibex3/tree/main/formal/aristotle) (pinned to `expo/ibex3` commit `4aad5cc`):

- **`ibex3-value-encoding` (`crates/ibex-value`):** 6/7 properties proved; refuted 1 non-canonical immediate (`SmallValue(47)`) and surfaced 1 pointer-alignment issue (`HeapPtr32(1)`), both fixed and regression-tested on `main`.
- **`ibex3-aot-loop-fuel-v3` (`crates/ibex-aot`):** 3/3 concrete partial-correctness and zero-UB proofs plus 2M randomized differential cases; 2 findings fixed on `main`.
- **`ibex3-bc-verifier-v3` (`crates/ibex-bc`):** 6/6 core safety properties proved; refuted 3 concrete verifier boundary bugs (`code_within_code_section`, `exception_handler_try_end_boundary`, `name_str_in_bounds`), all 3 fixed and regression-tested on `main`.

These Aristotle runs are **archived point-in-time release-binary audits in `expo/ibex3`**, not continuous CI gates in this repository.

---

## AI and automation for everything we can't prove

### Deterministic verification and adversarial suites

- **Lean differential testing (`semantics/`, `engine/core-difftest/`):** Compares shipped Rust execution against the Lean 4 semantics oracle across scripted and randomized programs.
- **Executable model and hostless explorer ([`model/`](model/README.md), [`explore/`](explore/README.md)):** Explores schedules, cancellations, and asynchronous interactions deterministically without real clocks or UI sleeps.
- **84 mutating seeded-defect patches ([`delivery/tests/seeds/`](delivery/tests/seeds/README.md)):** Deliberately injects 84 concrete security regressions into `delivery/` (bypassing signature checks, opening symlinks or FIFOs, dropping monotonic or freshness floors, weakening grant envelopes) and verifies that the test suite catches every defect.
- **Standing gap: coverage-guided fuzzing.** Continuous `cargo-fuzz` / libFuzzer harnesses across binary decoders, Markdown/CSS parsers, filesystem path handling, and `ibex3`'s `.ibc` verifier and GC are a priority gap to close before production beta.

### Engineering workflow and supply-chain governance

Exact is developed with an **AI-authored, multi-family AI-reviewed** engineering model: AI agents write code changes and independent blind panels across multiple model families review architectural, security, and implementation changes. Exact intentionally does **not** use `CODEOWNERS` or require human approval on every commit. Instead, merge safety relies on automated local and merge-queue gates, deterministic verification suites, formal models, and seeded-defect checks.

Organizations evaluating or adopting Exact should account for this model directly:

- **Pin exact commits.** Exact has no versioned releases or LTS tags yet; pin a specific git revision and review diffs or re-run your own verification gates before advancing the pin.
- **Verify builds locally and enforce OS sandboxes.** Treat the framework checkout as a pinned source dependency, avoid sharing mutable build caches across trust boundaries, and enable platform OS sandboxes on every shipping target that provides one.

---

## Architectural comparison

| Dimension | Embedded browser desktop shell | DOM-first JS web stack | Bridged cross-platform runtime | Hand-built native platform app | **Exact** |
|---|---|---|---|---|---|
| **Rendering / JIT surface** | Bundled browser engine + JS JIT + OS scripting runtime | User's browser | Native views + JS engine/bridge | Native platform toolkit | **Retained Rust scene + native platform views (`#![forbid(unsafe_code)]` core)** + JIT-less `ibex3` for TypeScript; minimal DOM on web |
| **Process isolation** | Multi-process site isolation + OS sandbox | Browser site isolation | Single process (OS sandbox) | Single process (OS sandbox) | **Single native process** (OS sandbox on mobile and sandboxed macOS; no OS sandbox on Linux/Windows) |
| **Capability / ambient authority** | Modern defaults isolate renderer; preload/IPC bugs expose full OS runtime | Browser origin sandbox | Exposed via linked native modules | Full OS access (bounded by OS sandbox) | **Default-deny `grants/` enforced in Rust**; locked-down `ibex3` VM without raw host I/O carriers today; per-package object-capability confinement in `ibex3` (roadmap) |
| **View injection / XSS** | DOM + raw HTML escapes | DOM (escaped by default, raw HTML escape hatches) | Native views driven by JS | Native views | **Pure static Contract views**, schema-generated boundaries, no raw HTML sinks, safe Rust Markdown |
| **Web CSP hygiene** | Manual CSP | Manual CSP and feature headers | N/A | N/A | **Auto-generated per-document `script-src` + `worker-src` today**; grant-derived `connect-src` and `Permissions-Policy` planned |
| **Verification and adversarial testing** | Large-scale fuzzing + bug bounty + rapid security cadence | Unit / integration tests | Unit / integration tests | Compiler type safety + tests | **Lean 4 semantics** + `vm-extract` (copied VM) + `ibex3` **Aristotle** audits + Lean difftest + hostless explorer + **84 seeded-defect mutations** |
| **Dev tooling in production** | Must strip devtools / inspect flags | Must strip dev bundles | Must strip dev server / menus | Build-config conditionals | **Dev listeners in separate link units** (`apple/development/`, `-D DEVELOPMENT`); `BuildAuthority` implemented in-tree awaiting host wiring |
| **Updates and trust** | Full binary / archive updaters | Redeploy web origin | JS bundle updaters | Platform store or external updater | **`trust/` active in `toolchain/`; `delivery/` (TUF root rotation + grant envelope) optional in Apple, Android, Linux, and web apps** |
| **Maturity and audits** | Mature, high browser CVE volume, fast patching | Mature | Mature | Platform gold standard | **Early preview, pre-1.0, no external third-party audit yet, bespoke VM risk in `ibex3`** |

---

## Known boundaries and pre-1.0 caveats

1. **Unlinked and optional security crates.** `fs/`, `js/ibex/` capability-grant carriers (`CapSecSession`), `BuildAuthority`, and the Windows/Android pieces in `secrets/` are implemented and tested in-tree but not linked by app hosts yet. `delivery/` is optional on Apple, Android, Linux, and web: check that your app's build includes it before relying on signed over-the-air delivery.
2. **Incomplete web CSP.** Deployments should set `default-src`, `connect-src`, and `Permissions-Policy` to match their grants. Also configure framing rules for documents without a generated policy.
3. **Single-process native trusted computing base (TCB) and custom VM risk.** Native apps share one address space with linked C/C++ libraries and platform frameworks, and `ibex3` is a new bespoke VM that has not had an external audit. Desktop Linux and Windows hosts have no OS process sandbox.
4. **Native escape hatches.** Custom Rust, Swift, or Kotlin code runs with process privileges outside Exact's grant checker; review it at the same bar as a hand-built native app.
5. **Formal proof scope.** Lean 4 proofs cover Contract language/compiler correctness and the VM copied from Exact 2 (with modeled `Val`/`Host`, no panic-freedom proof); `engine/core-eval/` and the security-enforcing crates (`grants/`, `fs/`, `trust/`, `delivery/`, `secrets/`) are tested rather than formally proved. `expo/ibex3`'s Aristotle runs are archived point-in-time release-binary audits, not continuous CI gates.
6. **Pre-1.0 maturity and governance.** Exact is MIT-licensed and open source, moves rapidly on `main` via AI-authored and AI-reviewed changes without versioned releases or LTS security backports, and has **not yet undergone an external third-party security audit**.

---

## Reporting vulnerabilities

Do not open a public issue for a security vulnerability. Follow the disclosure instructions at [https://expo.dev/.well-known/security.txt](https://expo.dev/.well-known/security.txt) and note that the report concerns Exact.
