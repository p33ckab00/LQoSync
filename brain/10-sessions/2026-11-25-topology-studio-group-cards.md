---
type: session
created: 2026-11-25
tags: [topology, frontend, studio, c5]
status: complete
related: ["[[2026-11-25-topology-studio-wan-cards]]", "[[HANDOFF]]"]
---

# Topology Studio C5: source group cards

Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`. Base: `54dbe1b`.
Owner decision: stay inside the service v1 limits.

The v1 evaluator refuses a PPP filter, a second enabled PPP policy, plan bindings,
and any rate order other than the configured order.
A PPP or DHCP group card opens "Source rules": policy, read-only rate order, parent, and capacity.
DHCP has "Own rules for this server". It copies the policy with a `lease.server` filter
and a priority number one lower. The card keeps the 32-policy limit.
Preview and Save use the Studio controllers of the router.

Checks: 126 UI tests, Clippy, format, both builds, and 16 browser checks passed.
Evidence: `docs/frontend/evidence/topology-studio-canvas-cards/c5/`.
Timestamp: 2026-11-25T09:17:12+08:00 (Asia/Manila).
Next: C6. No push or deploy occurred.
