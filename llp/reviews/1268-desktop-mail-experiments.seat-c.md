Seat c · 2026-12-17 · independent review · reviewer identity and numbered cross-reference omitted

LLP 1268.000, LLP 1269.000 and LLP 1270.000

## Round 1 · 2026-12-17

Packet SHA-256 `4d36debee6c9d2395cc515780c3561e84fd4b92c76cf92d40bcc26d10e0c1e4e`

Direction uses +1 for run as proposed, 0 for revise first, and −1 for withdraw. Confidence is on a 0–1 scale.

| RFC | Direction | Confidence |
|---|---:|---:|
| 1268.000 | +1 | 0.85 |
| 1269.000 | 0 | 0.92 |
| 1270.000 | 0 | 0.89 |

### Fundamental issues, most serious first

1. **1269.000 — Silent execution failures can pass both controls.** An unsupported capability rejected during admission never exercises the runner. A wrong expectation only verifies assertion handling. A runner that silently skips an admitted interaction it cannot perform could therefore pass the experiment. Add a fixture requiring such an interaction followed by an assertion already true at startup. Require explicit failure at the interaction.

2. **1270.000 — The acceptance rule permits worse coverage.** Two existing gaps of 36 points could become 35 and 144 points respectively, satisfying the requirement to shrink one gap without introducing another. Measure cumulative uncovered area over time and maximum uncovered height at matched motion timestamps. Require aggregate improvement without worsening the maximum.

3. **1270.000 — The retained direction check may suppress the intended reversal signal.** Consider an interval of 900–1,100, a last report at 930, and movement from 1,050 to 960. The projection reaches 870 while net movement since the report remains positive. A gate based on net direction could suppress the warning. Exercise this asymmetric case with no pending report. If the gate suppresses it, use the latest movement to determine the threatened edge.

**1268.000 has no fundamental concern.** The separate ceilings preserve a bounded expansion, and the proposed withdrawal criterion directly tests whether generated bindings explain the observed failure.

## Round 2 · 2026-12-17

Packet SHA-256 `4e89a193d9a21703abb794c7fa0d91cbdfe93371b44eaac7205748f3a7809941`

**No fundamental design concerns.** The scrolling experiment has already met its withdrawal condition for the measured workload.

Direction ranges from −1 (withdraw) to +1 (proceed). Confidence ranges from 0 to 1.

### RFC 1270.000 — Projected scroll exits
**Direction −1 · Confidence 0.99**

Zero gaps in 3,162 hidden samples leave no measurable coverage gain available on that workload. Keep the existing policy. Reopen the experiment if a foreground control reproduces a coverage gap attributable to a missed projected exit. Require the proposed paired improvement before adoption.

### RFC 1268.000 — Separate argument bindings
**Direction +1 · Confidence 0.95**

The measured failure supports the proposed distinction. The shared handler exceeds the combined limit by 14 while retaining 109 authored slots. Independent ceilings address that specific pressure while preserving the executable-body limit. The proposed accounting and downstream cost checks are appropriate adoption gates.

### RFC 1269.000 — Desktop test admission
**Direction +1 · Confidence 0.96**

Explicit plan selection resolves the ambiguity around platform admission. Preserving named-host requirements and failing executed presenter-only effects makes the hostless contract defensible. The separate accounting of admission, execution and verdicts appropriately limits what the experiment can establish.
