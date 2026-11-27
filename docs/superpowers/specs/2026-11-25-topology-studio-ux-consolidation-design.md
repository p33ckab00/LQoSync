# Topology Studio UX consolidation — design

Status: approved by the owner on 2026-11-28. No code exists for this design yet.
Written by: Claude Code, 2026-11-25 (Asia/Manila). Base: `lqosync3` `b74f97d`.
Revised: 2026-11-28. The revision adds the layered Sankey and the distro configuration of the
mockup (artboards 4 and 5, 2026-11-27), the subscriber table, and the live-rate sources of
`2026-11-28-sankey-libreqos-tree-mirror-design.md`.
Inputs: the owner discussion of 2026-11-25 and 2026-11-28, a source audit of `crates/web-ui`,
an external review (LibreQoS documents, NN/g, and an earlier ChatGPT draft that the owner
gave), and the design canvas "Topology Studio UX mockup" (sample data only).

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
- Speed schedules. This design keeps a place for them (section 7.7), but the schedule
  behavior is a separate design that comes after this one.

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

- **Setup state.** A setup strip at the bottom of the canvas shows five steps in this order:
  1. Core router
  2. WANs
  3. LibreQoS
  4. Distro routers
  5. Services read

  Each step has a mark: done (✓), current, or not started. Next to the current column, a
  "Next step" hint says what to do, for example "Open the cog on FSE-CORE, then Discover WANs
  and select WAN1 and WAN2". The strip also has the buttons "+ Add router" and
  "+ Add LibreQoS". The cards appear on the canvas one column at a time, as the steps are
  done (mockup artboard 4).
- **Operational state.** When all steps are complete, the strip collapses to "Setup ✓".
  The Sankey fills the canvas. The strip opens again when a router, a source, or a
  setting changes.

### 7.2 Where each current feature goes

| Current feature | New place |
| --- | --- |
| Router source configuration dialog | Cog of the Core, LibreQoS, or Distro card (Connection, Access, Sources) |
| Router inventory dialog (Find WAN interfaces, Discover sources, Refresh observations) | Discover in the cog of the Core or Distro card |
| Card settings for WAN and group cards | Cog of the WAN card. Group settings: the group node table of the distro configuration |
| Policies tab → Source factors | Group node table of the distro configuration (the only place for the capacity factor) |
| Policies tab → Speed rules (minimum and maximum per subscriber) | Speed settings of the distro configuration |
| Policies tab → Fallback | Speed settings of the distro configuration (the last step of the speed read) |
| Policies tab → Local plans | Speed settings of the distro configuration (catalog) and the subscriber card (apply a plan) |
| Assignments tab | Subscriber table, search, and the subscriber card |
| Changes tab | History, from the status summary |
| Preview and evidence tool | Review and apply step |
| Topology settings, Subscriber allocation, Excluded sources tools | Setup strip steps (Distro routers, Services read) |
| Sankey, minimap, List view, zoom controls | Stay |

The capacity factor has three places today: Policies → Source factors, the group card
capacity (C5), and Card settings capacity. After this design it has one place: the group
node table of the distro configuration.

**Distro configuration** opens from the cog of a Distro card as a side panel (mockup
artboard 5). The status chip shows "Draft · <distro> · not saved" while it has changes. It
holds, in this order:

1. **Services to read.** One checkbox for each of PPP, DHCP, IPoE, and Hotspot. Each one
   shows what it reads on the router, for example `/ppp/secret · active · profile`.
2. **Speed settings**, in this order:
   1. The speed read order, with up and down buttons. Example for PPP: active comment,
      profile comment, profile name, system fallback. The first source with a valid rate
      wins. Formats: 50K, 5M, 5G, 5T. The order is configuration (`[speed] pppoe_sources`).
   2. The speed rules (minimum and maximum per subscriber).
   3. The system fallback rate, for example `10M/10M`.
   4. The plan catalog.
3. **Group nodes found.** One row for each profile or server that the router has. Each row
   is one group node on the canvas. Columns: profile or server (with a service badge),
   display name (optional), speed calculation (Automatic: plans × factor, or Fixed rate),
   factor or rate (with the result, for example "90 plans 2.25 Gbps × 0.5 = 1.13 Gbps"), and
   online / offline counts. This table is the only place for the capacity factor.

The footer has "Discard" and "Save configuration". After Save, new and changed group nodes
show on the canvas at once. The group (Profile) cards on the canvas stay read-only.

### 7.3 Sankey layers

The Sankey has six columns, from left to right (mockup artboard 4):

| Column | Card | Card text | Live rate source |
| --- | --- | --- | --- |
| Core | The core router, with a cog | Router kind, selected WAN count | Sum of the WAN interface rates of the router (MikroTik) |
| WAN | One card for each WAN | Interface and capacity, online count | WAN interface byte counters (MikroTik) |
| LibreQoS | The LibreQoS server, with a cog | Mode (for example bridge), connection state | Bridge total from the lqosd bus |
| Distro | One card for each distro router, with a cog | Services read, online count | Sum of the circuit rates below it (LibreQoS) |
| Profile | One card for each group node, read-only | Display name, profile or server ID, service badge, online / offline | Sum of the circuit rates below it (LibreQoS) |
| Service | PPPoE, DHCP / IPoE, Hotspot | Profile count, distro count, online / offline, "Open subscribers" | Sum of the circuit rates below it (LibreQoS) |

- Remove the column headers. Each card has its kind label.
- Ribbons into a Profile or Service card have the color of the service: PPPoE, DHCP, and
  Hotspot each have one color. The colors also differ in lightness.
- The ribbon width is the configured capacity. The live rate is the bright inner band
  (owner decision of 2026-11-24).
- The Core and WAN values come from MikroTik. They are usually larger than the ribbons that
  leave them, because the routers also carry traffic that does not go through LibreQoS. The
  owner accepts this (2026-11-28). The tooltip of each value names its source: "MikroTik
  interface counter" or "LibreQoS".
- Each source has its own freshness. A stale source shows "stale", never 0, and does not
  hide the other sources.
- The Profile card explains its capacity, for example
  "120 subscribers · plans 2.4 Gbps × factor 0.5 = 1.2 Gbps".
- "Open subscribers" on a Service card opens the subscriber table (section 7.7) for that
  service.
- Select a subscriber (a table row or the search): draw one thin, continuous ribbon from its
  WAN, through LibreQoS, its distro, and its profile, to its service card. Dim the other
  ribbons.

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

### 7.7 Subscriber table, search, and card

The subscriber table replaces the subscriber columns of the first draft (owner, 2026-11-28).

- "Open subscribers" on a Service card opens a side panel with a table of the subscribers of
  that service.
- Columns: name, IP address, profile, distro, WAN, speed (download / upload), speed source,
  live rate (LibreQoS), state (online or offline), and schedule.
- The table has a filter field and pages. The service sends one page at a time.
- The **Schedule** column is a place for a shared Schedule Profile, for example
  "Night boost · 50M → 100M at 22:00". In this design, the column shows "—" and does nothing.
  The scheduler design (after this one) fills it. The header of the column has the link
  "Manage profiles" that opens the "Schedule profiles" side panel. The canvas header has the
  same entry, next to Rebalance. Version 1 of the scheduler applies to subscribers only. An
  Automatic group follows the scheduled subscriber rates by recalculation.
- A click on a row selects the subscriber in the Sankey (section 7.3) and opens the
  subscriber card.
- One search field in the canvas header. It finds a subscriber by name, IP address, or MAC
  address, and opens the same table and card.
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
| Subscriber table rows (name, IP, profile, distro, WAN, speed, speed source, state), one page at a time, with a filter | Section 7.7. |
| Live rates: circuit rates from the lqosd bus and WAN rates from MikroTik byte counters | Section 7.3. See `2026-11-28-sankey-libreqos-tree-mirror-design.md`. |
| The bridge total for the LibreQoS card (`GetCurrentThroughput` on the same bus reader) | Section 7.3. |

## 9. Order of work

1. **Reliability.** Durable snapshot, a populated canvas after restart, the status summary
   with the legacy-writer state.
2. **Consolidation.** Core, WAN, LibreQoS, Distro, and Profile cards. The distro
   configuration panel. The setup strip.
   A feature-parity checklist and browser tests, then the removal of the old tabs and dialogs.
3. **Sankey.** The six columns, Service cards, live rates from their sources, no column
   headers.
4. **Explainability.** Subscriber table (with the empty Schedule column), search and card,
   the continuous path of a selected subscriber, grouped exceptions.
5. **Rebalance and failover.** Shaping and routing move together, the canvas icon, the hold
   time, and the result in history.

## 10. Decided by the owner (2026-11-25)

- Approach A: consolidate the current canvas.
- The `via-` list writer is the routing mechanism. No routing-table adapter.
- Three save types.
- Rebalance: automatic, one canvas icon, no preview, subscribers and WANs only.
- Shaping and routing always agree, also on WAN failover.
- A failed WAN disappears from the canvas, and the Sankey shows the moved subscribers.
- ~~Subscriber columns of at most 100 rows replace the Service tier column.~~ Replaced on
  2026-11-28: Service cards stay, and "Open subscribers" opens a subscriber table.
- A selected subscriber has one continuous ribbon to its row.
- The Policies tab content moves into the source and group configuration.

### Decided by the owner (2026-11-28)

- The Sankey shows the LibreQoS Tree page numbers for circuits, profiles, distros, and
  services. The Core and WAN values come from MikroTik. A difference between the two is
  correct and expected.
- "Open subscribers" opens a table of the subscribers of that service.
- Each subscriber row selects one shared Schedule Profile. The profiles have their own side
  panel. Version 1 of the scheduler is for subscribers only.
- Order of work: this UX design first, then a separate scheduler design.

## 11. Builder calls (owner can change)

- The status chip precedence in section 7.4.
- The "WAN down" notice in the status, and the result line after a rebalance.
- The hold time before failback (value left to the builder, configurable).
- A group stays in one subscriber column when it fits.
- Hide the empty group instances of a WAN that is down.
- The badge for the access type on the Profile card.
- The columns of the subscriber table, and one page at a time (size left to the builder).
- The bridge total from `GetCurrentThroughput` as the live value of the LibreQoS card.
- The "Manage profiles" entries: the Schedule column header and the canvas header.
- The order of sections in the distro configuration panel (from artboard 5).
- A cog on the WAN card for its settings (artboard 4 shows no cog on WAN cards).

## 12. Open items

- The default PPP speed read order. The owner example (active comment, profile comment,
  profile name, fallback) differs from the configuration default, which also has
  `secret_comment` and `profile_rate_limit`. The order is configuration, not code.
- The source that IPoE reads on the router (artboard 5 shows `[IPoE SOURCE: OPEN]`).
- The CPU value on the LibreQoS card. The mockup shows "CPU 18%", but no source for it is
  decided. Until then, the card does not show it.
- Online or offline members in the group capacity (an open item from an earlier discussion).
- A visual mockup of the subscriber table and the "Schedule profiles" panel.

## 13. Left to the builder

- Component split, file names, and the order of the browser checks.
- The layout of the setup strip and the "Next step" hint.
- The row height of the subscriber columns, and their look at low zoom.
- The exact text of help lines, if the meaning stays.
