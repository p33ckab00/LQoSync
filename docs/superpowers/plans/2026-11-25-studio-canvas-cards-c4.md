# WAN card settings: C4 plan

Goal: a pinned WAN becomes a WAN node from its own card. Unpin of a saved WAN asks first.
Codex stopped after C3. Claude Code does C4 in the same worktree and branch.

- [x] Add native tests (written with the model functions) for the `wan.create` edit, the last-read check, and the child count.
- [x] Add a failing browser check: draft WAN save, capacity edit, and unpin confirmation.
- [x] Open a draft WAN or old candidate tile as an inline WAN card: name, capacity, factor.
- [x] Save: read WANs of that router when the interface is not in the last read, then send `wan.create`.
- [x] Tray: unpin of a saved WAN with children shows the child count and asks first.
- [x] Run native and browser checks. Capture evidence, update handoff, and commit C4 with explicit paths.

Saved WAN cards keep the current node editor for name, capacity, and location.
`wan.create` has no location. Set the location on the solid card after the save.
Unpin clears only the classification. The service keeps the WAN node and its children.
No backend, contract, fixture source, production service, or router change forms part of C4.
