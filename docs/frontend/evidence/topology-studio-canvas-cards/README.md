# Topology Studio C0 evidence

Timestamp: 2026-11-24T23:11:01+08:00 (Asia/Manila).
Base: `fcc6ab5`. Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`.
Scope: C0, the card host. C1–C7 remain unfinished.

The Leptos/Wasm application uses the isolated synthetic browser fixture.
These checks do not prove real service integration or production application.

## Images

- `card-host-{1440,768,390}-{light,dark}.png`: the editor at three widths and two themes.
- `card-host-landscape.png`: the editor on a short screen, with clear input targets.
- `SHA256SUMS`: the hashes of all seven PNG files.

The editor stays in the canvas world. Opening it sets zoom to 100 percent.
Closing it restores the prior camera and the opening control.
Fields do not render below 60 percent zoom. Form state survives that change.
A resize keeps the card in view. List view returns after close.
The body supports wheel and touch scroll. Form input does not pan the canvas.
Responsive rules hide fixed tools that would cover a card or its fields.

## Verification

- `cargo test --locked -p web-ui`: PASS, 108 passed, zero failed.
- `cargo clippy --locked -p web-ui --all-targets -- -D warnings`: PASS.
- `cargo clippy --locked -p web-ui --target wasm32-unknown-unknown -- -D warnings`: PASS.
- `cargo fmt --all --check` and `git diff --check`: PASS.

Final browser command, with the documented fixture environment:

```bash
CHECKS='studio-card-host-check topology-canvas-check studio-shell-edge-check studio-shell-check' \
STAGES=browser tools/frontend/check-all.sh
```

Both builds and all four browser checks passed.
Logs: `/tmp/lqosync-checks.S8mWdV/`.
The selected checks do not include `pulse-check`.

The new check covers pointer input, keyboard input, zoom, focus, resize, and touch scroll.
The canvas check also covers validation, router binding, source exclusion, list editing,
pointer capture, keyboard navigation, and background wheel zoom.
The existing controllers and service validation stay in use.

Native and Clippy logs: `/tmp/lqosync-c0-{native,clippy,wasm}-final.log`.
The full workspace suite and the optional design inspector did not run.
The inspector is unavailable. Playwright supplied the rendered checks.
No backend, fixture source, router, or production service changed.
No push or deploy occurred.

C1 evidence: [inline router registration](c1/README.md).

C2 router settings evidence: [C2 results and screenshots](c2/README.md).

C3 evidence: [discovery, WAN classification, and recovery](c3/README.md).
C4 evidence: [WAN card settings and unpin confirmation](c4/README.md).
C5 evidence: [source group cards](c5/README.md).
