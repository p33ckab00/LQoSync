---
type: session
created: 2026-11-25
tags: [topology, frontend, studio, c1]
status: complete
related: ["[[2026-11-24-topology-studio-card-host]]", "[[HANDOFF]]"]
---

# Topology Studio C1: inline router registration

Timestamp: 2026-11-25T00:02:23+08:00 (Asia/Manila).
Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`. Base: `a9897c0`.

The canvas reuses the shared registration form and draft connection test.
The inline mode shows one connection form. The standalone wizard stays.
A save creates a disabled router.

The saved card uses cached service metadata.
It opens the current Connection section. Source policy remains part of C2.

The form and test controllers stay mounted below the zoom threshold.
Their fields do not render there. Close and save clear registration secrets.
The card cannot close during a test or save. A late reply cannot update a closed form.

The new form first used the old Studio context. Its digest was empty.
The new forms use a scoped `Provider` with their router `Ctx`.
At minimum zoom, `Fit view` keeps the first row below the fixed navigation.

Final native UI checks: 110 passed, zero failed. Native and Wasm Clippy passed.
Both builds and all eight selected browser checks passed.
Browser logs: `/tmp/lqosync-checks.XoCxlb/`.
The first browser check failed before the launcher existed.
The first run found an empty digest and an overlap on short screens.

No backend, fixture source, router, or production service changed.
C1 is complete in the commit that contains this note. No push or deploy occurred.
Evidence: `docs/frontend/evidence/topology-studio-canvas-cards/c1/`.
Next: C2, the router card Connection, Access, and Sources sections.
C2–C7 and real service integration remain unfinished.
