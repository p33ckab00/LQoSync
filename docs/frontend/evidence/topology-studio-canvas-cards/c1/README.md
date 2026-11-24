# Topology Studio C1 evidence

Timestamp: 2026-11-25T00:14:31+08:00 (Asia/Manila).
Base: `a9897c0`. Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`.
Scope: C1, inline router registration. C2–C7 remain unfinished.

The browser uses the Leptos/Wasm application and an isolated synthetic fixture.
Browser overrides supply an empty catalog. The real fixture handles registration and its loaded inventory.
These checks do not prove real service integration or production application.

## Result

The empty canvas shows an Add router card. It opens in the canvas world.
The form reuses the connection fields, validation, draft test, and registration transport.
Test and save stay separate. Registration creates a disabled router.
The loaded inventory supplies its saved card and current Connection controls.
The standalone wizard keeps its current workflow.

Fields do not render below 60 percent zoom. The form and test result stay.
Pending registration blocks close and Escape. Close and save remove registration secret input.
The saved card remains after reload. No source policy or enable request forms part of registration.

## Images

- `add-card-empty.png`: the primary action on an empty canvas.
- `add-card-test.png`: the completed draft test and its stages.
- `add-card-saved.png`: the disabled router and loaded connection configuration.
- `add-card-{1440,768,390}.png`: the form at three widths.
- `add-card-{1440,390}-dark.png`: desktop and phone with the dark theme.
- `SHA256SUMS`: the hashes of all eight PNG files.

## Verification

- `cargo test --locked -p web-ui`: PASS, 110 passed, zero failed.
- `cargo clippy --locked -p web-ui --all-targets -- -D warnings`: PASS.
- `cargo clippy --locked -p web-ui --target wasm32-unknown-unknown -- -D warnings`: PASS.
- `cargo fmt --all --check` and `git diff --check`: PASS.

Final browser command, with the documented fixture environment:

```bash
CHECKS='studio-add-card-check studio-card-host-check topology-canvas-check studio-shell-check studio-shell-edge-check studio-router-check routers-check topology-initialization-check' \
STAGES=browser tools/frontend/check-all.sh
```

Both builds and all eight browser checks passed. Logs: `/tmp/lqosync-checks.XoCxlb/`.
The gate covers C1, C0, the standalone wizard, Studio registration, and legacy initialization.
The explicit legacy initialization action remains in Topology settings.
The selected checks do not include `pulse-check`.

Native and Clippy logs: `/tmp/lqosync-c1-{native,clippy,wasm}-final.log`.
The full workspace suite and the optional design inspector did not run.
The inspector is unavailable. Playwright supplied rendered checks.
No backend, contract, fixture source, router, or production service changed.
No push or deploy occurred.
