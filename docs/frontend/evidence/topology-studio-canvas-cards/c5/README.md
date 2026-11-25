# Topology Studio C5 evidence

Timestamp: 2026-11-25T09:17:12+08:00 (Asia/Manila).
Base: `54dbe1b`. Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`.
Scope: C5, source group cards inside the service v1 limits. C6 and C7 remain unfinished.
Builder: Claude Code. Owner decision: stay inside the v1 limits.

The browser uses the Leptos/Wasm application and an isolated synthetic fixture.
A route adds the collected snapshot to `source-config`, as the service does.
This evidence does not prove real service integration or router I/O.

## Behavior

- The editor of a PPP or DHCP group card has a "Source rules" button. It opens the group card.
- The group card shows the source policy, the rate order (read-only), parent, and capacity.
- The rules apply to every group of the policy. The card says this.
- DHCP only: "Own rules for this server" copies the policy with `lease.server = <name>`
  and a priority number one lower. The operator types the exact server name.
- The card shows the policy count against the limit (32). It refuses a split at the limit,
  a duplicate server, an empty name, and a priority below 0.
- Preview and Save use the same Studio controllers as the router card.
- Not shown: PPP rules for one profile, plan binding, and rate-order edits. Service v1 refuses them.

## Checks

- PASS: `cargo test --locked -p web-ui`: 126 passed, zero failed.
- PASS: `cargo clippy --locked -p web-ui --all-targets -- -D warnings`.
- PASS: `cargo clippy --locked -p web-ui --target wasm32-unknown-unknown -- -D warnings`.
- PASS: `cargo fmt --all --check` and `git diff --check`.
- PASS: both builds and 16 browser checks in `/tmp/lqosync-checks.ZIve6s/`:
  `CHECKS='studio-group-card-check studio-wan-card-check studio-discovery-card-check studio-router-card-check studio-preview-check studio-add-card-check studio-card-host-check topology-canvas-check studio-shell-check studio-shell-edge-check studio-router-check routers-check topology-initialization-check studio-apply-check studio-apply-edge-check studio-apply-review-check' STAGES=browser tools/frontend/check-all.sh`

The first runs failed on test setup: the group card ID, the fixture snapshot list,
and the fixed DHCP capacity of the fixture. The product code did not change for these.

## Screenshots

- `group-card-ppp.png`: the PPP group card with the read-only rate order (1440 px).
- `group-card-ppp-390-dark.png`: the same card at 390 px, dark theme.
- `group-card-preview.png`: the preview candidate on the canvas.
- `group-card-dhcp-own-rules.png`: the DHCP split and the policy count.
