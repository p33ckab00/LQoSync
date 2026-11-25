# Topology Studio UX consolidation — design

Status: draft for owner review. No code exists for this design.
Written by: Claude Code, 2026-11-25 (Asia/Manila). Base: `lqosync3` `b74f97d`.
Inputs: the owner discussion of 2026-11-25, a source audit of `crates/web-ui`, and an
external review (LibreQoS documents, NN/g, and an earlier ChatGPT draft that the owner gave).

## 1. Intent

The Topology Studio is the source of the LibreQoS outputs (`ShapedDevices.csv` and
`network.json`) after the cutover from the legacy writer. An operator configures it one
time. After that, the orchestrator applies the configuration automatically.

The Studio is not compact today. It has 4 tabs, 9 side tools, 6 dialog types, and
5 inline card types. Many of them do the same job. The owner wants one compact workspace
before the legacy-writer cutover.

## 2. Goals

1. One canvas. Each setting has one canonical place to edit it.
2. The canvas shows the last good topology after a service restart. It is never blank.
3. One status summary that shows what is saved, what is applied, and what is live.
4. The operator can find one subscriber and see its full path in the Sankey.
5. Each subscriber speed and each WAN assignment has a visible reason.
6. Shaping (LibreQoS outputs) and routing (`via-` address lists) always agree.

## 3. Non-goals

- A new MikroTik routing adapter (routing tables or rules). The `via-` list writer is the
  routing mechanism (owner, 2026-11-25). See `docs/operations/WAN_ROUTING_LISTS.md`.
- A risk scale with more than three save types.
- Sliders for rebalance or speed.
- A separate setup page or wizard page.
- Plan binding (Phase 2 gap 4). The PPP speed settings plan stays on hold until the week
  of 2026-11-30 (`docs/superpowers/plans/2026-11-25-ppp-router-speed-settings.md`).

## 4. Anti-goals

The design fails if one of these occurs:

- The canvas is blank after a restart until an operator clicks a refresh button.
- The status shows "Applied" while the legacy writer is active and the Studio publishes nothing.
- The shaping WAN of a subscriber and its `via-` list are different after a rebalance.
- A feature disappears before its new place exists and has a test.
- The status shows success when one part (for example, the list write) failed.

## 5. Constraints

- Keep the current controllers, contracts, and edit queue. Move views, not logic.
- Keep the current Leptos/Wasm stack, the dark and light tokens, and the canvas camera.
- Keep the owner decisions of `2026-11-24-topology-sankey-canvas-design.md` section 12:
  the ribbon width is the configured capacity, and live download is the bright inner band.
- Show no value that the service did not send.
- A removal needs a feature-parity check and a browser test first.
- Use Mbps and Gbps in the UI. The contract can keep bps.

## 6. Approaches

| Approach | Trade-off | Result |
| --- | --- | --- |
| A. Consolidate the current canvas step by step | Low risk. Keeps 11,500 lines that work. Slower clean-up. | **Owner picked A.** |
| B. New Studio shell from the start | Cleaner result. Long, and old bugs come back. | Not picked. |
| C. Separate setup wizard page and operate canvas | Easy first setup. Two places for one configuration again. | Not picked. |

## 7. Design

### 7.1 One canvas, two states

The canvas has a setup state and an operational state. They are not tabs.

- **Setup state.** A short checklist shows the open steps: Routers, Sources and speed
  settings, WANs, Groups, Review and apply. Each step opens the card that holds it.
- **Operational state.** When all steps are complete, the checklist collapses to "Setup ✓".
  The Sankey fills the canvas. The checklist opens again when a router, a source, or a
  setting changes.

### 7.2 Where each current feature goes

| Current feature | New place |
| --- | --- |
| Router source configuration dialog | Router card (Connection, Access, Sources) |
| Router inventory dialog (Find WAN interfaces, Discover sources, Refresh observations) | Discover on the router card |
| Card settings for WAN and group cards | WAN card and group card |
| Policies tab → Source factors | Group card (the only place for the capacity factor) |
| Policies tab → Speed rules (minimum and maximum per subscriber) | Speed settings of the source |
| Policies tab → Fallback | Speed settings of the source (the last step of the speed read) |
| Policies tab → Local plans | Speed settings (catalog) and the subscriber card (apply a plan) |
| Assignments tab | Subscriber search and the subscriber card |
| Changes tab | History, from the status summary |
| Preview and evidence tool | Review and apply step |
| Topology settings, Subscriber allocation, Excluded sources tools | Setup checklist steps (Groups, Sources) |
| Sankey, minimap, List view, zoom controls | Stay |

The capacity factor has three places today: Policies → Source factors, the group card
capacity (C5), and Card settings capacity. After this design it has one place.

**Speed settings** is one section of the source configuration. It holds, in this order:

1. The speed read order. Example for PPP: active comment, profile comment, profile name,
   system fallback. The order is configuration (`[speed] pppoe_sources`).
2. The speed rules (minimum and maximum per subscriber).
3. The fallback rate.
4. The plan catalog.

### 7.3 Sankey layers

- The layers come from the depth of the tree (automatic, as today): WAN, router (if any), group.
- Remove the column headers ("WAN", "Group", "Service tier"). Each card has its kind label.
- Replace the "Service tier" column with **subscriber columns**:
  - One thin row for each subscriber: name and speed. No classification by access type.
  - At most 100 rows in one column. Subscriber 101 starts a new column to the right.
  - Rows follow the group order. A group stays in one column if it fits in the free rows.
    A group with more than 100 subscribers continues in the next columns.
  - The group ribbon ends at the first subscriber column as one band for each group.
  - At low zoom, each row is a short line or a dot.
- Select a subscriber (click or search): draw one thin, continuous ribbon from its WAN,
  through its router and group, to its row. Dim the other ribbons. Open the subscriber card.
- Select a group: highlight the rows of its subscribers.
- Router cards are setup cards, not flow cards. Put them in a setup strip outside the layers.
- The group card shows its access type (PPPoE, IPoE, Hotspot) as a badge.
- The group card explains its capacity, for example
  "120 subscribers · plans 2.4 Gbps × factor 0.5 = 1.2 Gbps".

### 7.4 Status summary

The status has three independent parts:

| Part | States |
| --- | --- |
| Configuration | Clean, Draft, Saving, Invalid, Committed |
| Output | Queued, Applying, Applied, Failed, Not publishing (legacy writer) |
| Runtime | Healthy, Degraded, Stale, Unknown |

One chip in the header shows the most important state, first match wins:

1. Failed (output or `via-` list write).
2. Not publishing: legacy writer active.
3. Applying.
4. Draft changes.
5. Applied · revision · output target (`v2_pair`, `v3_pair`, or `v3_network`) · age.
6. A runtime warning next to "Applied" (for example, "WAN1 down since 10:42").

A click on the chip opens the details and the history. The chip replaces the pills
"Revision", "Saved rev", "Not applied", and "Live". It never hides a partial failure.

### 7.5 Three save types

| Type | Examples | Behavior |
| --- | --- | --- |
| Layout | Card position, zoom, collapse | Automatic. No effect on the network. |
| Configuration and shaping | Router, sources, speed settings, capacity, groups | Save, then automatic publish. The current writer safety limit (`max_removed_percent`) stops a large removal. |
| Rebalance | Subscribers to WANs | Automatic by policy, and one icon on the canvas for a manual run. No preview. |

### 7.6 Rebalance and WAN failover

- Rebalance moves subscribers between WANs only. It does not change a node setting.
  The profile or server of a subscriber sets its group. Rebalance changes only the WAN
  above the group instance of the subscriber.
- The subscriber allocation setting (count, capacity, or quality) and the selected WANs
  decide the result.
- Shaping and routing move together: the parent in `ShapedDevices.csv` and `network.json`,
  and the `via-` list entry.
- After each run, the history and the status show the result, for example
  "Rebalanced · 12 subscribers WAN1 → WAN2".
- If a WAN goes down:
  1. Its subscribers move to the other WANs by the allocation setting.
  2. Shaping and routing move together.
  3. The WAN disappears from the canvas. The Sankey shows the new paths.
  4. The status shows "WAN1 down since <time> · <count> subscribers moved".
- If the WAN comes back, it appears on the canvas again. The subscribers return by the
  failback setting (automatic, or the Rebalance icon).
- A WAN must stay up for a hold time before the subscribers return. Without it, a WAN that
  goes down and up again and again causes a rewrite of the outputs on each change.

This is a behavior change. Today the WAN monitor moves only the routing (`via-` list) on a
failover. The shaping stays under the failed WAN (`src/topology_manager/routing_balance.rs`).

Notes for the builder:

- The Rebalance icon sends the current edit `rebalance` with `source_id: None` (all sources).
  The routing follows the new shaping WAN, as today.
- The failover move of the shaping applies only when the topology writer publishes
  (`writer = "topology"`, `mode = "apply"`). With the legacy writer, the status shows
  "Not publishing: legacy writer active".
- When a WAN disappears from the canvas, its group instances have no subscribers.
  Hide them too. The registry keeps the WAN node and its instances.

### 7.7 Subscriber search and card

- One search field on the canvas. It finds a subscriber by name, IP address, or MAC address.
- The subscriber card shows:
  - the download and upload speed,
  - the speed source and each rejected source with its reason (for example, "profile
    comment: no valid rate"),
  - the WAN and its reason (allocation, rebalance, failover, or pin),
  - the actions Pin and Release.
- The service supplies the speed source and the WAN reason. The browser does not calculate them.

### 7.8 Accessibility and text

- Each icon has a visible label or a tooltip and an accessible name.
- The card footer uses text buttons ("Preview", "Save configuration"), not icons only.
- Remove internal text from the UI: "Version 1 reads…", "Local draft. Preview is optional…".
- Keep List view as the keyboard and screen-reader alternative to the canvas.

## 8. Backend changes

| Change | Why |
| --- | --- |
| Save the last good topology preview to the state directory and load it at start, as `wan-discovery.json` does today | Goal 2. The preview is in memory only today. |
| Show "Last observed <age>" when the snapshot is old, and a notice when the saved configuration is newer than the snapshot | Never show an old topology as current. |
| Move shaping with routing on WAN failover and failback, with a hold time | Goal 6 and section 7.6. |
| Live speed source, rejected sources, and WAN reason for each subscriber | Section 7.7. |
| Exception counts in the summary (fallback speed, stale read, no speed read, WAN down) | Section 7.4. |
| Output target and legacy-writer state in the status | Section 7.4. |
| Accept the unit `T` (decimal terabit) in the profile-name speed, with a bounded pattern | The owner example "5T". Today the pattern accepts only k, m, and g. |
| Subscriber rows (name, speed, group, WAN) for the subscriber columns, with a page limit | Section 7.3. |

## 9. Order of work

1. **Reliability.** Durable snapshot, a populated canvas after restart, the status summary
   with the legacy-writer state.
2. **Consolidation.** Router, WAN, and group cards. Speed settings. The setup checklist.
   A feature-parity checklist and browser tests, then the removal of the old tabs and dialogs.
3. **Sankey.** Subscriber columns, the continuous path of a selected subscriber, no column
   headers, router cards in a setup strip.
4. **Explainability.** Subscriber search and card, grouped exceptions.
5. **Rebalance and failover.** Shaping and routing move together, the canvas icon, the hold
   time, and the result in history.

## 10. Decided by the owner (2026-11-25)

- Approach A: consolidate the current canvas.
- The `via-` list writer is the routing mechanism. No routing-table adapter.
- Three save types.
- Rebalance: automatic, one canvas icon, no preview, subscribers and WANs only.
- Shaping and routing always agree, also on WAN failover.
- A failed WAN disappears from the canvas, and the Sankey shows the moved subscribers.
- Subscriber columns of at most 100 rows replace the Service tier column.
- A selected subscriber has one continuous ribbon to its row.
- The Policies tab content moves into the source and group configuration.

## 11. Builder calls (owner can change)

- The status chip precedence in section 7.4.
- The "WAN down" notice in the status, and the result line after a rebalance.
- The hold time before failback (value left to the builder, configurable).
- A group stays in one subscriber column when it fits.
- Router cards in a setup strip outside the Sankey layers.
- Hide the empty group instances of a WAN that is down.
- The badge for the access type on the group card.

## 12. Open items

- The default PPP speed read order. The owner example (active comment, profile comment,
  profile name, fallback) differs from the configuration default, which also has
  `secret_comment` and `profile_rate_limit`. The order is configuration, not code.
- The largest subscriber count that the Studio must show. The subscriber columns need a
  page limit for the contract.
- Visual mockups of sections 7.1, 7.3, and 7.7 before the build.

## 13. Left to the builder

- Component split, file names, and the order of the browser checks.
- The layout of the setup checklist and the setup strip.
- The row height of the subscriber columns, and their look at low zoom.
- The exact text of help lines, if the meaning stays.
