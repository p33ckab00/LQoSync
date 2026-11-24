# Topology Studio C2 evidence

Timestamp: 2026-11-25T00:58:39+08:00 (Asia/Manila).
Base: `7d99ae7`. Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`.
Scope: C2, inline router settings. C3–C7 remain unfinished.

The browser uses the Leptos/Wasm application and an isolated synthetic fixture.
Browser routes model loaded access metadata and policy receipts with the current HTTP shapes.
These checks do not prove real service integration or production application.

## Result

All registered routers have a settings card.
Connection, Access, and Sources share the current Studio draft and controllers.
Read-source switches retain complete policy rows. Table chips identify the source tables.
Version 1 reads use the default router credential. Policy writes stay disabled.
An explicit profile can store the WAN address-list write scope.

The browser saved different read and write usernames.
It saved access profiles before the complete policy set, without implicit collection or preview.
The check verifies disabled DHCP retention, v1 guards, pending-save close protection,
connection drafts across zoom, and credential cleanup on close.

Preview hides the card while its controllers stay mounted.
Preview controls render in the canvas frame. Edit returns to the draft.
Load saved topology closes the card. Existing recovery checks also pass.

## Images

- `router-card-connection.png`: loaded connection controls.
- `router-card-access.png`: the explicit WAN writer profile.
- `router-card-sources-{1440,768,390}.png`: source selection at three widths.
- `router-card-sources-{1440,390}-dark.png`: desktop and phone with the dark theme.
- `SHA256SUMS`: hashes for all seven PNG files.

Rendered review covered light/dark themes and desktop/phone layouts.
The settings body has no horizontal overflow at the three checked widths.
The optional design inspector is unavailable. Playwright supplied rendered checks.

## Verification

- PASS: `cargo test --locked -p web-ui`: 113 passed, zero failed.
- PASS: `cargo clippy --locked -p web-ui --all-targets -- -D warnings`.
- PASS: `cargo clippy --locked -p web-ui --target wasm32-unknown-unknown -- -D warnings`.
- PASS: `cargo fmt --all --check` and `git diff --check`.

Browser selection, with the documented fixture environment:

```bash
CHECKS='studio-router-card-check studio-preview-check studio-add-card-check studio-card-host-check topology-canvas-check studio-shell-check studio-shell-edge-check studio-router-check routers-check topology-initialization-check studio-apply-check studio-apply-edge-check studio-apply-review-check' \
STAGES=browser tools/frontend/check-all.sh
```

All 13 selected checks have passing results across the gate and focused reruns.
Both builds passed. The gate in `/tmp/lqosync-checks.2sODUu/` passed 12 checks.
Its preview check used the original cached snapshot with a new controller.
The check now collects explicitly before inline preview.
`CHECKS=studio-preview-check STAGES=browser tools/frontend/check-all.sh` passed in `/tmp/lqosync-checks.74fqE8/`.
After the CSS review, `CHECKS=studio-router-card-check STAGES=browser tools/frontend/check-all.sh`
passed in `/tmp/lqosync-checks.nG0hKQ/`. That run supplied these images.

Earlier runs found a wrong test reply field, a duplicate table locator, and a stale node-dialog entry.
The native tests first failed before the source-toggle method existed.
The first C2 browser test failed before mapped routers had settings cards.

Native logs: `/tmp/lqosync-c2-native-final.log`, `/tmp/lqosync-c2-clippy-native.log`,
`/tmp/lqosync-c2-wasm-final.log`, and `/tmp/lqosync-c2-format.log`.
The full workspace suite and `pulse-check` did not run.
No backend, contract, fixture source, router, or production service changed.
No push or deploy occurred.
