# Canvas card host: C0 implementation plan

**Goal:** Open the current node editor in a card in the canvas world.

**Architecture:** Keep the node form, edit queue, and validation. Place the editor in
`canvas-layer`. Keep other editors in their current dialogs until their assigned task.

**Stack:** Leptos, Rust/Wasm, current CSS tokens, Playwright.

**Spec:** `docs/superpowers/specs/2026-11-24-topology-studio-canvas-cards-design.md`.

## Steps

- [x] Add failing native tests for form event guards and camera placement.
- [x] Add a failing browser check for the card host and input gestures.
- [x] Add the guard, camera placement, inline host, zoom rule, Escape, and focus return.
- [x] Update existing browser checks for the node editor location.
- [x] Run native tests, native/Wasm Clippy, format, and affected browser checks.
- [x] Record evidence and remaining work in the return packet and brain vault.
- [x] Commit C0 with explicit paths.

## Limits

This task does not change controllers, contracts, fixtures, or production services.
C1–C7 remain separate tasks. Non-default read profiles and enabled policy writes
remain unsupported. Clearing a WAN decision does not delete a WAN node.
