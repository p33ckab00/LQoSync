# Studio UX Phase 2 (consolidation) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The Topology Studio has a five-step setup strip and a cog on each router and WAN card. The six dock tools whose content now has a new place are removed: Router inventory, Topology settings, Subscriber allocation, Excluded sources, Router source configuration, and Card settings.

**Architecture:** UI only. The service, the contracts, and the edit queue do not change ("move views, not logic"). Pure model functions in a new `topology_setup_model.rs` derive the setup steps and the read-only group node rows from the `TopologySummary` and the cached `RouterInventory`. Each step opens one step panel that holds the existing panel bodies. The router inline card (the existing `Studio` component) gets the per-router discovery actions of the old inventory dialog and, for a router with subscriber roles, a read-only "Group nodes" table. After a parity check, the six dock tools are removed and the browser checks move to the new paths.

**Tech Stack:** Leptos 0.8 (CSR, Wasm), Rust, Playwright browser checks (`tools/frontend/*-check.cjs`).

**Spec:** `docs/superpowers/specs/2026-11-25-topology-studio-ux-consolidation-design.md` (approved 2026-11-28), sections 7.1, 7.2, 7.3 (card kinds), and 9 step 2. Mockup: design canvas "Topology Studio UX mockup", artboards 4 and 5.

## Scope (owner, 2026-11-28)

- In: the setup strip, the card cogs, the distro configuration (services read and a **read-only** group node table with today's factor for each source), and the removal of the six dock tools above, after a parity check.
- Out, waits for the PPP speed settings plan (`docs/superpowers/plans/2026-11-25-ppp-router-speed-settings.md`, on hold to the week of 2026-11-30): speed settings in the distro panel, the speed calculation and factor for each profile, and an editable group node table.
- Out, later phases: the Policies, Assignments, and Changes tabs (their content has no new place yet), the LibreQoS card in the Sankey and the six columns (Phase 3), and the subscriber table (Phase 4).
- Kept: the "Preview and evidence", "Configuration information", and "List view" tools, and the Profile (group) card editor with its "Source rules" button. The Profile card becomes read-only only when the group node table becomes editable.

## Global Constraints

- No service, gateway, or contract change. Use only `TopologySummary` (`/api/v1/topology`) and the cached `RouterInventory` (`router_workspace.ctx.inventory`).
- Show no value that the service did not send. The group node table shows members, not online/offline counts: the summary has no per-node online count.
- Keep the edit queue, `locked()`, `router_busy`, and the projection (preview overlay) rules exactly as the old tools used them.
- A removal needs its parity row (below) satisfied and a passing browser check first.
- Accessibility: every new control is a real `<button>` or link with an accessible name; step panels use the existing `canvas-dialog` (modal `<dialog>`) pattern with focus return; the strip is reachable with Tab.
- Shared worktree: stage explicit paths only.

## Router roles (from `RouterSummary.roles`)

- **Core router:** an enabled router with the role `wan`.
- **Distro router:** an enabled router with a role `ppp`, `dhcp`, or `hotspot`. One router can be both.
- **Services read:** a source with `kind == "subscribers"`, `excluded == false`, and `router_id` of a distro router.

## Setup steps (exact rules and copy)

| Step | Label | Done when | Hint when it is the first open step |
|---|---|---|---|
| Core | `Core router` | a Core router exists | `Add the core router: the router with the WAN links.` |
| Wans | `WANs` | a node with `kind == "wan"` exists | `Open the cog on <core name>, then Find WAN interfaces and add each WAN.` |
| Libreqos | `LibreQoS` | `output_target` is `Some` | `LibreQoS is not detected. Check libreqos.target in the LQoSync configuration.` |
| Distro | `Distro routers` | a Distro router exists | `Add a distro router: a router that serves subscribers with PPP, DHCP, or Hotspot.` |
| Services | `Services read` | a read service exists | `Open the cog on <distro name> and discover its subscriber sources.` |

`<core name>` / `<distro name>`: the first such router by name. All five done → the strip collapses to one button `Setup ✓` that expands it again. While the router inventory has not loaded, the strip shows `Loading routers…` and no step state.

## Parity table (each old tool → its new place)

| Old tool | Function | New place |
|---|---|---|
| Router inventory | Find WAN interfaces, WAN table, Add WAN | Router cog (Discover section) and the WANs step panel |
| Router inventory | Discover sources, sources table, Add to canvas | Router cog (Discover section) and the Services step panel |
| Router inventory | Refresh observations | Services step panel |
| Router inventory | Add empty group | Distro step panel |
| Topology settings | Start empty topology | LibreQoS step panel (same visibility rule) |
| Topology settings | WAN failover (automatic failback) | WANs step panel |
| Topology settings | Routing lists (Adopt current routing, Rebalance routing) | WANs step panel |
| Topology settings | Speed defaults and "Open Policies" | Distro step panel (the same read-only lines and the "Open Policies" link) |
| Subscriber allocation | Topology default, mode for each group, Rebalance all sources | Distro step panel |
| Excluded sources | Excluded list, Read again | Services step panel |
| Router source configuration | Studio dialog with a router selector | Router cog (the inline `Studio`); a router without a card: Core or Distro step panel lists each router with a `Configure <name>` button |
| Card settings | Node editor of the selected card | Cog on the card (WAN, router); Enter on a selected card (kept) |

---

### Task 1: Setup and group-row models

**Files:**
- Create: `crates/web-ui/src/topology_setup_model.rs`
- Modify: `crates/web-ui/src/main.rs` (add `mod topology_setup_model;` with the other `topology_*` modules)

**Interfaces:**
- Produces:

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step { Core, Wans, Libreqos, Distro, Services }

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SetupStep {
    pub step: Step,
    pub label: &'static str,
    pub done: bool,
    /// The hint of the first open step only.
    pub hint: Option<String>,
}

pub(crate) fn core_routers(routers: &[RouterSummary]) -> Vec<&RouterSummary>;   // enabled, role "wan", by name
pub(crate) fn distro_routers(routers: &[RouterSummary]) -> Vec<&RouterSummary>; // enabled, ppp|dhcp|hotspot, by name
pub(crate) fn setup_steps(s: &TopologySummary, routers: &[RouterSummary]) -> Vec<SetupStep>; // always 5, in order

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GroupRow {
    pub node_id: String,
    pub name: String,          // Node.name
    pub source: String,        // Source.name
    pub access: String,        // "PPPoE" | "DHCP" | "Hotspot" (from Source.access ppp|dhcp|hotspot)
    pub factor: String,        // "<down> / <up>" from SourceFactor, else "Topology default"
    pub allocation: String,    // SourceFactor.allocation, empty → "Topology default"
    pub members: Option<u64>,  // Node.members
}
pub(crate) fn group_rows(s: &TopologySummary, router_id: &str) -> Vec<GroupRow>; // group nodes of this router's subscriber sources, by name
pub(crate) fn services_line(router: &RouterSummary) -> String; // "Reads PPP · DHCP" from roles, else "Reads no subscriber service"
```

- [ ] **Step 1: Write the failing tests** (same file, `#[cfg(test)] mod tests`, fixtures built with `serde_json::from_value`):

```rust
#[test] fn an_empty_install_starts_at_the_core_router() {
    let steps = setup_steps(&summary(), &[]);
    assert_eq!(steps.iter().map(|s| s.label).collect::<Vec<_>>(),
        ["Core router", "WANs", "LibreQoS", "Distro routers", "Services read"]);
    assert!(steps.iter().all(|s| !s.done));
    assert_eq!(steps[0].hint.as_deref(), Some("Add the core router: the router with the WAN links."));
    assert!(steps[1..].iter().all(|s| s.hint.is_none()));
}
#[test] fn the_wan_hint_names_the_core_router() { /* router "FSE-CORE" roles ["wan"]: steps[1].hint == "Open the cog on FSE-CORE, then Find WAN interfaces and add each WAN." */ }
#[test] fn a_disabled_router_does_not_count() { /* enabled false, roles ["wan"] → steps[0].done == false */ }
#[test] fn one_router_can_be_core_and_distro() { /* roles ["wan","ppp"] → core_routers and distro_routers both contain it */ }
#[test] fn libreqos_is_done_when_the_output_target_is_known() { /* output_target Some("v3_pair") → steps[2].done */ }
#[test] fn an_excluded_source_is_not_a_read_service() { /* only source excluded → steps[4].done == false */ }
#[test] fn a_complete_setup_has_no_hint() { /* all five done → every hint None */ }
#[test] fn group_rows_list_the_groups_of_one_router() {
    // two group nodes of source "src-ppp" (router r1, access ppp, factor 0.5/0.5), one of router r2:
    // group_rows(&s, "r1") → 2 rows, access "PPPoE", factor "0.5 / 0.5", members Some(84) and None
}
#[test] fn a_source_without_its_own_factor_uses_the_topology_default() { /* factor "Topology default", allocation "Topology default" */ }
#[test] fn services_line_names_the_roles() {
    // roles ["wan","ppp","dhcp"] → "Reads PPP · DHCP"; roles ["wan"] → "Reads no subscriber service"
}
```

- [ ] **Step 2: Run to verify they fail** — `cargo test -p web-ui -- topology_setup_model` → FAIL (module empty).
- [ ] **Step 3: Implement** the functions by the tables above. A group node belongs to a router when `node.kind == "group"` and its `source_id` names a source with that `router_id`.
- [ ] **Step 4: Run to verify they pass** — same command → all passed.
- [ ] **Step 5: Commit** — `git add crates/web-ui/src/topology_setup_model.rs crates/web-ui/src/main.rs && git commit -m "feat(web): derive the Studio setup steps and group rows"`

---

### Task 2: Setup strip and step panels

**Files:**
- Modify: `crates/web-ui/src/topology_canvas.rs` (the `Panel` enum at :16, `open`, the dialog title match near :1745 and body match near :1763-1935, the canvas frame markup)
- Modify: `crates/web-ui/style.css` (strip styles)
- Test: `tools/frontend/topology-canvas-check.cjs`

**Interfaces:**
- Consumes: Task 1.
- Produces: `Panel::Step(Step)` variant; dialog title = the step label; one `<nav class="canvas-setup" aria-label="Setup">` strip.

- [ ] **Step 1: Write the failing browser assertions** in `topology-canvas-check.cjs`, after the status chip checks:

```js
const setup=page.getByRole('navigation',{name:'Setup'});
await setup.waitFor();
// The fixture is a complete install: the strip is collapsed to one button.
const expand=setup.getByRole('button',{name:'Setup ✓'});
await expand.click();
assert.deepEqual(await setup.getByRole('listitem').allInnerTexts().then(t=>t.map(x=>x.replace(/\s+/g,' ').trim())),
  ['✓ Core router','✓ WANs','✓ LibreQoS','✓ Distro routers','✓ Services read']);
// Keyboard: a step opens its panel; Escape closes it and returns focus to the step.
const wansStep=setup.getByRole('button',{name:/WANs/});
await wansStep.focus();await page.keyboard.press('Enter');
const wansPanel=page.getByRole('dialog',{name:'WANs'});await wansPanel.waitFor();
await page.keyboard.press('Escape');await wansPanel.waitFor({state:'hidden'});
assert.ok(await wansStep.evaluate(b=>document.activeElement===b),'focus returns to the step');
```

If the fixture is not complete, assert the steps it has; do not change the fixture to fit the check.

- [ ] **Step 2: Run to verify it fails** — `CHECKS=topology-canvas-check STAGES=browser tools/frontend/check-all.sh` (with the browser environment of Phase 1) → FAIL (no Setup navigation).
- [ ] **Step 3: Implement the strip.** Each step is an `<li>` with a `<button>` (`✓` or its number, then the label; `aria-current="step"` on the first open step). The hint shows next to the strip as `Next step: <hint>`. A `+ Add router` button opens `CanvasEditor::AddRouter` as the canvas does today. Collapsed state: one `Setup ✓` button (`aria-expanded`).
- [ ] **Step 4: Implement the step panels** by the parity table, moving the existing bodies, not copying them:
  - `Step::Core`: the Core routers, each with `Configure <name>` (opens its router cog), and `Add router`.
  - `Step::Wans`: the WAN part of the inventory (Task 3 adds `part`), the WAN failover block, and the Routing lists block (both moved from `Panel::Settings`).
  - `Step::Libreqos`: read-only lines `Output target: <target or Not detected>`, `Writer: <writer>`, `Mode: <mode>`, and the moved `Start empty topology` block with its visibility rule.
  - `Step::Distro`: the Distro routers with `Configure <name>`, `Add router`, `Add empty group`, the moved Subscriber allocation body, and the moved speed defaults lines with "Open Policies".
  - `Step::Services`: the sources part of the inventory, `Refresh observations`, and the moved Excluded sources body.
- [ ] **Step 5: Run to verify it passes** — the same browser command → PASS; `cargo test -p web-ui` → all passed.
- [ ] **Step 6: Commit** — `git add crates/web-ui/src/topology_canvas.rs crates/web-ui/style.css tools/frontend/topology-canvas-check.cjs && git commit -m "feat(web): add the Studio setup strip and step panels"`

---

### Task 3: Inventory parts and the router cog

**Files:**
- Modify: `crates/web-ui/src/topology_inventory.rs` (the `Inventory` component)
- Modify: `crates/web-ui/src/topology_canvas.rs` (router cards near :1586, WAN cards, the `CanvasEditor::Router` body near :1655)
- Test: `tools/frontend/topology-canvas-check.cjs`

**Interfaces:**
- Produces: `#[derive(Clone, Copy, PartialEq)] pub(crate) enum InventoryPart { All, Wans, Sources }`; `Inventory` gets props `part: InventoryPart` and `router: Option<String>` (`None`: every router). Its reads, tables, and callbacks stay the same.

- [ ] **Step 1: Write the failing browser assertions:**

```js
// The cog on a router card opens its card with the router's discovery actions.
const coreCog=canvas.getByRole('button',{name:'Configure Core-01',exact:true});
await coreCog.click();
const coreCard=page.getByRole('group',{name:'Core-01',exact:true});await coreCard.waitFor();
await coreCard.getByRole('button',{name:'Find WAN interfaces'}).waitFor();
assert.equal(await coreCard.getByRole('region').filter({hasText:'Access-02'}).count(),0,'only this router');
await page.keyboard.press('Escape');await coreCard.waitFor({state:'hidden'});
// A WAN card has a cog that opens its settings.
await canvas.getByRole('button',{name:'Configure WAN North',exact:true}).click();
await page.getByRole('group',{name:'WAN North',exact:true}).waitFor();
await page.keyboard.press('Escape');
```

Use the fixture's real router and WAN names (read them from `crates/web-gateway/examples/browser_fixture.rs`).

- [ ] **Step 2: Run to verify it fails** → FAIL (no cog).
- [ ] **Step 3: Implement** the `part`/`router` filter in `Inventory`; a cog button (`aria-label="Configure <name>"`, the gear icon of the mockup) on router and WAN cards that calls `open_editor` with the same editor that Enter opens today; in the `CanvasEditor::Router` body, under the `Studio` card, a `Discover` section with `<Inventory part=All router=Some(id) …/>`.
- [ ] **Step 4: Run to verify it passes** → PASS.
- [ ] **Step 5: Commit** — `git add crates/web-ui/src/topology_inventory.rs crates/web-ui/src/topology_canvas.rs tools/frontend/topology-canvas-check.cjs && git commit -m "feat(web): open router and WAN settings from a card cog"`

---

### Task 4: Distro configuration (services read and group nodes)

**Files:**
- Modify: `crates/web-ui/src/topology_canvas.rs` (the `CanvasEditor::Router` body)
- Modify: `crates/web-ui/style.css`
- Test: `tools/frontend/topology-canvas-check.cjs`

**Interfaces:**
- Consumes: `services_line`, `group_rows`, `distro_routers` (Task 1).

- [ ] **Step 1: Write the failing browser assertions:** open the cog of the fixture's distro router; its card shows `Reads PPP` (the fixture's roles) and a table named `Group nodes` with the columns `Group`, `Source`, `Service`, `Factor`, `Allocation`, `Members`, one row per group node of that router, and no input in the table (`table.locator('input,select').count() === 0`). The core-only router's card has no `Group nodes` table.
- [ ] **Step 2: Run to verify it fails** → FAIL.
- [ ] **Step 3: Implement** for a router in `distro_routers`: the services line, then `<table aria-label="Group nodes">` from `group_rows`, with a service badge (the service colors of the mockup, also told apart by lightness) and `—` for `members: None`. Under it: `Speed calculation and factors for each profile come with the PPP speed settings.` (one line; no control).
- [ ] **Step 4: Run to verify it passes** → PASS.
- [ ] **Step 5: Commit** — `git add crates/web-ui/src/topology_canvas.rs crates/web-ui/style.css tools/frontend/topology-canvas-check.cjs && git commit -m "feat(web): show services and group nodes in the distro card"`

---

### Task 5: Remove the six dock tools

**Files:**
- Modify: `crates/web-ui/src/topology_canvas.rs` (the dock near :1676-1690, `Panel` variants and bodies that are now only in step panels, the `studio_open` Studio dialog)
- Modify: every browser check that uses a removed tool: find them with `grep -ln "Router inventory\|Topology settings\|Subscriber allocation\|Excluded sources\|Router source configuration\|Card settings" tools/frontend/*.cjs`
- Test: the whole browser gate

- [ ] **Step 1: Prove parity first.** For each row of the parity table, the new path must already work in a browser check (Tasks 2–4). Add a check for any row without one (for example `Refresh observations` from the Services step, `Read again` from the Services step, `Rebalance routing` from the WANs step).
- [ ] **Step 2: Move each check** that opens a removed tool to the new path (setup step or cog). Keep its assertions; change only how it gets there.
- [ ] **Step 3: Remove** the six dock buttons, the `Panel::Inventory`, `Panel::Settings`, `Panel::Allocation`, and `Panel::Excluded` variants once no caller is left, and the Router source configuration dialog (`studio_open` and its `<dialog>`). Keep `Panel::Node`, `Panel::Preview`, the help dialog, and List view.
- [ ] **Step 4: Assert the dock** in `topology-canvas-check.cjs`: the `Topology tools` toolbar has exactly `Preview and evidence`, `Configuration information`, and `List view`.
- [ ] **Step 5: Run** `cargo test -p web-ui`, the frontend build, and the whole browser gate (`STAGES=browser tools/frontend/check-all.sh`) → all PASS except the known `pulse-check` SKIP.
- [ ] **Step 6: Commit** — `git add crates/web-ui/src/topology_canvas.rs <moved checks> && git commit -m "feat(web): remove the dock tools that have a new place"`

---

### Task 6: Workspace checks and owner stop

- [ ] **Step 1:** `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` → no diff, no warning, all passed.
- [ ] **Step 2:** Stop for the owner: a deploy window, then the owner's screenshot review of the strip, the cogs, and the distro card (canvas-cards C7).

## Review Focus

1. The router inventory is still loading or failed: the strip shows `Loading routers…` (or the inventory error), never "not done" steps that tell the operator to add routers that exist. Test in Task 1 (`setup_steps` is only called with a loaded inventory; the UI test asserts the loading text when the inventory reply is delayed with `page.route`).
2. A projection (the read-only preview overlay) is active: step-panel actions that edit stay disabled exactly as the old tools were (`locked()`). Test in Task 2: with a projection, `Adopt current routing` and `Add empty group` are disabled.
3. Two routers both have the role `wan`: the WANs hint names the first by name, and both appear in the Core step panel. Test in Task 1.
4. A router has no card on the canvas (no node yet): its `Configure <name>` button in the Core or Distro step panel still opens its router card. Test in Task 3.
5. Escape inside a step panel that has an open inline editor behind it closes only the panel (the Phase 1 Escape bug class). Test in Task 2: open the WAN cog, then the WANs step, press Escape; the editor stays and no edit is sent.
