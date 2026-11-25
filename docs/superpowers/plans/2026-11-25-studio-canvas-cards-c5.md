# Source group cards: C5 plan

Goal: a group card shows and edits the rules of the source policy that makes the group.
Owner decision (2026-11-25): stay inside the service v1 limits.

Service v1 limits (from `src/topology_manager/source_studio/evaluate.rs`):

- PPP: one enabled policy for each router, no filter, rate order equal to the configured order.
- DHCP: filter on `lease.server` only, group by server, rate order equal to the configured order.
- Plan bindings (`ProfileMap`, `Fallback`) are not in the configured order. The service refuses them.

Tasks:

- [x] Native tests: group card to router and source kind, policy selection, server split, 32-policy limit.
- [x] Browser check: rules view, read-only rate order, preview candidate on the canvas, DHCP split saved.
- [x] Move the parent and capacity fields into shared components. The source editor uses them too.
- [x] Studio group mode: no section tabs, group rules, the same preview and save controllers.
- [x] Canvas: "Source rules" on the editor of a PPP or DHCP group card opens the group card.
- [x] Run native and browser checks. Capture evidence, update handoff, and commit C5 with explicit paths.

Not shown (Phase 2 backend gaps): PPP rules for one profile, plan binding, rate-order edits.
