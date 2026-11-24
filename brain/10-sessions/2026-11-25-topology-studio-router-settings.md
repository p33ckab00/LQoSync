---
type: session
created: 2026-11-25
tags: [topology, frontend, studio, c2]
status: complete
related: ["[[2026-11-25-topology-studio-add-router]]", "[[HANDOFF]]"]
---

# Topology Studio C2: inline router settings

Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`. Base: `7d99ae7`.

Each registered router has a canvas settings card.
The card reuses Studio views, draft memory, and preview/save controllers.
Its tabs show Connection, Access, and Sources.
The standalone Studio entry stays until C6.

Read-source switches keep complete policy rows and their draft values.
Table chips name the tables for each source. They do not report collection status.
Version 1 reads use the default router credential.
An explicit profile can store the WAN address-list write scope.
Policy writes stay disabled. The request builder rejects unsupported reads and enabled writes.

The connection form and test controller stay mounted across the zoom threshold.
Their fields do not render below 60 percent zoom.
Pending connection, preview, and save work blocks card close.
Closing the card clears credential input. Durable draft memory does not contain secrets.

Preview hides the card and keeps its controllers alive.
A Portal places preview controls in the canvas frame, outside the hidden world card.
Edit returns to the draft. Load saved topology closes the card.

The first browser run found errors in the new test fixture adapter and its locator.
The adapter now reads `reply.reply.digest`. The table-chip locator has a specific scope.
The preview regression check had an old node-dialog entry. It now uses the router card.

Timestamp: 2026-11-25T00:58:39+08:00 (Asia/Manila).
Final native UI checks: 113 passed, zero failed. Native and Wasm Clippy passed.
Format and whitespace checks passed. Both browser builds passed.
All 13 selected browser checks have passing results across the gate and focused reruns.
Logs: `/tmp/lqosync-checks.2sODUu/`, `/tmp/lqosync-checks.74fqE8/`, and `/tmp/lqosync-checks.nG0hKQ/`.
The inline preview test collects explicitly for the new controller's snapshot.
Rendered review corrected the inherited vertical source rail and stacked Access icons.
Evidence: `docs/frontend/evidence/topology-studio-canvas-cards/c2/`.
C2 is complete in the commit that contains this note. Next: C3, Discover and tray.
No backend, contract, fixture source, router, or production service changed.
No push or deploy occurred. C3–C7 and real service integration remain unfinished.
