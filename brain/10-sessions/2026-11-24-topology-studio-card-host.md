---
type: session
created: 2026-11-24
tags: [topology, frontend, studio, c0]
status: complete
related: ["[[HANDOFF]]", "[[topology-studio-save-recovery]]"]
---

# Topology Studio C0: canvas card host

Timestamp: 2026-11-24T23:05:20+08:00 (Asia/Manila).
Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`. Base: `fcc6ab5`.

The editor uses a card in the canvas world. The current controllers stay.

Form controls reject camera gestures. It restores focus and the camera.
It keeps the card in view after a resize.
List view returns when the editor closes. Wheel and touch scroll work in the card body.
Responsive rules keep the fixed tools clear of the editor.

Native UI tests: 108 passed, zero failed. Native and Wasm Clippy passed.
Format and whitespace checks passed. Both builds and all four affected browser checks passed.
Logs: `/tmp/lqosync-checks.S8mWdV/`.

The new background allowed a native drag of selected whitespace.
A pointer trace showed `dragstart`, then `pointercancel`, after the first move.
The background prevents text selection. The full pan distance then passed.
The form fields keep their normal text selection.

Return packet: `docs/handoffs/2026-11-24-codex-studio-canvas-cards.md`.
Evidence: `docs/frontend/evidence/topology-studio-canvas-cards/`.
Next: C1. C1–C7 and real service integration remain unfinished.
No backend, fixture, router, or production service changed. No push or deploy occurred.
