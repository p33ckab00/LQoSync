# Topology Studio C4 evidence

Timestamp: 2026-11-25T08:51:19+08:00 (Asia/Manila).
Base: `ab943f1`. Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`.
Scope: C4, WAN card settings and unpin confirmation. C5–C7 remain unfinished.
Builder: Claude Code. Codex stopped after C3.

The browser uses the Leptos/Wasm application and an isolated synthetic fixture.
Browser routes model the WAN read, `wan.create`, node edits, and WAN decisions with the current HTTP shapes.
This evidence does not prove real service integration or router I/O.

## Behavior

- A draft WAN card has a settings icon. The icon opens an inline WAN card, not a dialog.
- An old candidate tile opens the same inline WAN card. The Router inventory dialog does not open.
- Fields: name, download and upload Mbps, download and upload factor percent.
- Empty factors inherit the topology default. One empty factor is an error.
- The service accepts `wan.create` only for an interface of its last WAN read.
  If the interface is not in that read, the card reads the WANs of its router first.
- The solid WAN card replaces the draft card. The current node editor edits its capacity.
- Unpin of a saved WAN with cards below it shows the count and asks first.
  Unpin clears only the classification. The WAN card and the cards below it stay.
- A pin without a WAN node unpins at once.
- Typing keeps focus. Only another interface rebuilds the card.

## Checks

- PASS: `cargo test --locked -p web-ui`: 123 passed, zero failed.
- PASS: `cargo clippy --locked -p web-ui --all-targets -- -D warnings`.
- PASS: `cargo clippy --locked -p web-ui --target wasm32-unknown-unknown -- -D warnings`.
- PASS: `cargo fmt --all --check` and `git diff --check`.
- PASS: both builds and 15 browser checks in `/tmp/lqosync-checks.9k6iSA/`:
  `CHECKS='studio-wan-card-check studio-discovery-card-check studio-router-card-check studio-preview-check studio-add-card-check studio-card-host-check topology-canvas-check studio-shell-check studio-shell-edge-check studio-router-check routers-check topology-initialization-check studio-apply-check studio-apply-edge-check studio-apply-review-check' STAGES=browser tools/frontend/check-all.sh`

The new browser check failed first: the draft card had no settings icon.
`topology-canvas-check` failed after the change: it expected the Router inventory dialog.
The check now expects the inline WAN card.
The first rendered review found three faults: the confirmation sat beside the row,
an old error stayed after a correction, and each keystroke rebuilt the form.
The check now types with key presses and asserts focus and error clearing.

## Screenshots

- `wan-card-draft.png`: the inline WAN card with valid values (1440 px).
- `wan-card-draft-390-dark.png`: the same card at 390 px, dark theme.
- `wan-card-solid.png`: the solid WAN card "Fiber 1" after the save.
- `wan-card-unpin-confirm.png`: the unpin confirmation with the card count.
