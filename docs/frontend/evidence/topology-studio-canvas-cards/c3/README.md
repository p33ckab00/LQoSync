# Topology Studio C3 evidence

Timestamp: 2026-11-25T06:37:33+08:00 (Asia/Manila).
Base: `46f8718`. Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`.
Scope: C3, discovery and WAN classification. C4–C7 remain unfinished.

The browser uses the Leptos/Wasm application and an isolated synthetic fixture.
Browser routes model WAN decisions, saved receipts, and cached evidence with the current HTTP shapes.
This evidence does not prove real service integration or router I/O.

## Result

Discover collects the enabled, distinct source types from the router card.
Opening the card reads cached metadata only. Collection refreshes the cached WAN evidence.
The tray shows table states, record counts, interface state, routes, and saved WAN decisions.
Failed and unrequested tables do not show zero records. Partial counts show observed records.
Expired complete evidence shows stale. The service supplies WAN read states.

The browser pins two interfaces independently, clears and pins one again, and ignores a third.
Each uncreated pin has a dashed WAN card in the world. Cards identify their router.
Draft cards start below existing cards in the WAN column.
Pinning sends `wan.candidate_set`. It creates no WAN node and changes no router settings.
Both `wan_evidence` and `policy_save` capabilities are required for the pin/ignore controls.
C4 supplies capacity, WAN creation, and confirmation for saved WAN unpin.

Unknown WAN decisions and collect/evaluate requests retain their original keys in the draft vault.
The browser closes and reopens each recovery case, then queries the saved operation without another POST.
Pending WAN decisions block other configuration saves. An actor change clears recovery entries.
Draft-test credentials never enter this recovery path.

Collection status stays inside an open inline card. Preview status stays in the canvas frame.
The existing preview, access-save, policy-save, and recovery flows still pass.

## Images

- `discovery-table-states.png`: partial evidence and its observed count.
- `discovery-wan-recovery.png`: an unknown WAN decision with its recovery action.
- `discovery-read-recovery.png`: recovery after a lost collect reply.
- `discovery-tray-{1440,768,390}.png`: two pinned rows at three widths.
- `discovery-tray-{1440,390}-dark.png`: desktop and phone with the dark theme.
- `discovery-draft-wans.png`: two separate WAN drafts, each with a router label.
- `SHA256SUMS`: hashes for all nine PNG files.

Rendered review covers light/dark themes and desktop/phone layouts.
The browser checks horizontal overflow, card collisions, and the inline status-banner rule.
The optional design inspector is unavailable. Playwright supplied rendered checks.
Owner screenshot review remains C7 work.

## Verification

- PASS: `cargo test --locked -p web-ui`: 119 passed, zero failed.
- PASS: `cargo clippy --locked -p web-ui --all-targets -- -D warnings`.
- PASS: `cargo clippy --locked -p web-ui --target wasm32-unknown-unknown -- -D warnings`.
- PASS: `cargo fmt --all --check` and `git diff --check`.
- PASS: JavaScript syntax checks for the two affected browser scripts.

Main browser command, with the documented fixture environment:

```bash
CHECKS='studio-discovery-card-check studio-router-card-check studio-preview-check studio-add-card-check studio-card-host-check topology-canvas-check studio-shell-check studio-shell-edge-check studio-router-check routers-check topology-initialization-check studio-apply-check studio-apply-edge-check studio-apply-review-check' \
STAGES=browser tools/frontend/check-all.sh
```

Both builds and all 14 checks passed in `/tmp/lqosync-checks.7in8rT/`.
Rendered review then found a phone banner overlap and a collision with an existing first-column candidate.
The two interfaces had the same name on different routers. Both entries stay.
The placement fix adds a gap and a router label. A native regression test covers the placement rule.

Final focused command after those fixes:

```bash
CHECKS='studio-discovery-card-check studio-preview-check studio-router-card-check topology-canvas-check' \
STAGES=browser tools/frontend/check-all.sh
```

Both builds and all four checks passed in `/tmp/lqosync-checks.igTKal/`.
That run supplied these images. The first model tests failed before the tray rules existed.
The read-recovery test failed before its vault fields existed.
The first browser test failed before Discover existed.

Native logs: `/tmp/lqosync-c3-{native,clippy,wasm,format}.log`.
The full workspace suite and `pulse-check` did not run.
No backend, contract, fixture source, router, or production service changed.
No push or deploy occurred.
