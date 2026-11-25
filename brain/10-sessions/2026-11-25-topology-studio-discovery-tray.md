---
type: session
created: 2026-11-25
tags: [topology, frontend, studio, c3]
status: complete
related: ["[[2026-11-25-topology-studio-router-settings]]", "[[topology-studio-save-recovery]]", "[[HANDOFF]]"]
---

# Topology Studio C3: discovery and WAN tray

Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`. Base: `46f8718`.

The Sources card reuses the collect and recovery controller.
Discover reads enabled, distinct source types. Opening a card only reads cached metadata.
After collection, the controller refreshes the cached source configuration for WAN evidence.
Table rows retain their read state. Failed and unrequested reads do not show zero records.
Expired complete evidence shows stale. Partial counts show observed records.

The tray shows interface state, read state, route facts, and saved classification.
Pin, ignore, and clear use the typed edit API with the current digest and registry revision.
WAN actions require both `wan_evidence` and `policy_save` capabilities.
Unknown decisions retain their request key in actor-bound draft memory.
Pending WAN decisions block configuration saves. Confirmed receipts update the draft revision.
Saved WAN nodes keep their unpin actions disabled until C4 adds confirmation.

Collect/evaluate recovery requests also stay in draft memory across card close.
The vault clears them when the actor changes. Draft-test credentials never enter this path.
The browser check covers both read and WAN decision recovery after close and reopen.

Cached pinned interfaces without WAN nodes appear as dashed world cards.
Pin does not create a WAN node, set capacity, or write router settings.
C4 supplies the WAN settings and `wan.create` workflow.

The native tests first failed before the tray rules and read-recovery fields existed.
The first browser test failed before Discover existed.
Native verification: 119 UI tests passed. Native and Wasm Clippy passed.
The main browser gate passed both builds and all 14 selected checks.
Rendered review found a read banner over the phone card and a first-column layout collision.
Collection status now stays inside an open inline card. Preview status remains in the canvas frame.
Draft WAN cards start below existing first-column cards and show their router name.
Both builds and the final four affected browser checks passed.
Main gate: `/tmp/lqosync-checks.7in8rT/`. Final gate: `/tmp/lqosync-checks.igTKal/`.
Format, whitespace, and JavaScript syntax checks passed.
Evidence: `docs/frontend/evidence/topology-studio-canvas-cards/c3/` (nine images and hashes).
Timestamp: 2026-11-25T06:37:33+08:00 (Asia/Manila).
C3 is complete in the commit that contains this note. Next: C4, WAN card settings.
No backend, contract, fixture source, router, or production service changed.
No push or deploy occurred. C4–C7 and real service integration remain unfinished.
