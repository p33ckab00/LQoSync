# Studio UX Phase 5: rebalance and WAN failover (design)

Status: approved by the owner on 2026-11-29.
Parent design: `2026-11-25-topology-studio-ux-consolidation-design.md`, section 7.6 and
section 9 step 5. This document replaces section 7.6 where they differ.

## 1. Intent

The owner leaves the system in automatic operation. Nobody operates the canvas every day.
The canvas is a viewport: it shows the state of the WANs and of the subscribers.

When a WAN goes down, its subscribers must not lose the internet. The service moves them to
the WANs that are up, at once, without a click. Shaping and routing move together: the
parent in `network.json` and `ShapedDevices.csv`, and the `via-` address list entry.

A manual Rebalance is one icon with one function. It only moves subscribers between the
WANs that are up.

## 2. Goals

1. Automatic failover: when a WAN is down, each of its subscribers moves to a WAN that is
   up, by the allocation setting (count, capacity, or quality). No click.
2. Shaping and routing always agree, also for a card that has only one WAN link.
3. A down WAN stays on the canvas as a disabled card. Its flows go to zero, and the flows
   from the WANs that are up show the moved subscribers.
4. The status and the history show what happened, with the time.
5. One Rebalance icon on the canvas replaces the two Rebalance buttons in the settings.
6. The overlay fixes and the open minors of Phases 1 and 2 (section 9).

## 3. Non-goals

- No change to the group, profile, or service of a subscriber. The service reads them again
  from the active subscriber (for example the PPP profile of the active session) on each
  cycle. Rebalance and failover change only the WAN above the group.
- No preview for a rebalance (parent design, section 10).
- No routing-table adapter. The `via-` lists stay the routing mechanism.
- No cutover from the legacy writer to the topology writer.

## 4. Anti-goals

- A subscriber stays on a down WAN while another WAN is up.
- Shaping under one WAN and routing through another WAN.
- A WAN that goes down and up again and again rewrites the outputs on each change.
- Each failover makes a registry revision. A failover is runtime state, not policy.
- A down WAN disappears from the canvas (owner change of 2026-11-29: it stays, disabled).

## 5. Constraints

- The failover and the failback move outputs only when the topology writer publishes
  (`writer = "topology"`, `mode = "apply"`). With the legacy writer, the status shows
  "Not publishing (legacy writer)", and nothing moves.
- The current WAN monitor rules stay: the failover window, the move delay, the failback
  hold time (`failback_secs`, 10 minutes today), automatic failback on or off, and
  "Return subscribers to recovered WANs" (`failback.release`).
- The "nobody moves" rule becomes global: nobody moves only when no WAN is up. Today the
  resolver applies it to each subscriber (if none of its own targets is up, it stays), and
  that is why a card with one WAN link stays on a down WAN.
- The writer safety limit (`max_removed_percent`) and the WAN list hold stay as they are.
- The registry keeps each WAN node and each group instance. The temporary branch of
  section 7.2 is never in the registry.
- Leptos 0.8 and Wasm stack, dark and light tokens, the browser gate
  (`tools/frontend/check-all.sh`).

## 6. Approaches

| Approach | What it does | Trade-off |
| --- | --- | --- |
| A. One decision for each subscriber, the other part follows | The service decides the WAN of a subscriber once. The shaping parent and the `via-` list both come from that decision. A temporary branch gives a card with one WAN link a parent under the WAN that is up. | One decision, so the two parts always agree. No registry revision on a failover. It changes how the export finds the parent of a subscriber. |
| B. Registry revision for each move | The resolver saves a new assignment on each failover and failback. The routing follows the saved assignment. | Each failover writes the registry and its history. The routing balance still decides the cards without a WAN link, so two parts decide. |
| C. Two decisions, matched afterwards | The shaping and the routing decide alone. A later step corrects the differences. | Rejected: this is the cause of the disagreement today. |

The owner picked approach A (2026-11-29).

Builder call (owner can check): the decision for a subscriber whose card has a WAN link is
made in the placement step (the resolver). The resolver already removes the targets below a
WAN that is not available and keeps the saved assignment as the home
(`a_failover_keeps_the_home_assignment`). The routing follows the WAN above the placement,
as today (`routing_balance::demands`, the linked WAN). The routing balance stays the
decision only for a card without a WAN link, which has no WAN in its shaping. So each
subscriber has exactly one decision. This gives the behavior the owner picked with a
smaller change than a move of the routing balance before the resolver.

Builder call: the temporary nodes live in an evaluation catalog: a copy of the candidate
catalog with the temporary nodes added, used by the aggregate evaluation, the export, the
preview, and `routing_balance::demands`. The candidate catalog (the registry) never gets
them. Today each of these steps looks a node up in `candidate.catalog` and fails on an
unknown node, and `demands` would give a temporary node no linked WAN.

## 7. Design

### 7.1 Automatic failover

1. A WAN becomes not available (WAN monitor state `unavailable`, or `recovering` and
   `waiting_for_rebalance` until the failback rules let it return).
2. On the next cycle, the resolver places each subscriber below that WAN on another
   instance of its group below a WAN that is up, by the allocation setting of its source
   (else the topology default). The saved assignment stays as the home.
3. If the group has no instance below a WAN that is up, the resolver gives the subscriber a
   temporary branch (section 7.2).
4. This applies to every placement below the down WAN: a group instance, an automatic
   router set (a router node and its children), and a fallback node. Builder call, from the
   owner rule "no subscriber without internet while a WAN is up".
5. The routing balance takes the WAN above the new placement. The `via-` entry moves in the
   same cycle. The WAN reason is "Failover from WAN1" (Phase 4B).
6. A pinned subscriber also moves (owner, 2026-11-29: a pinned subscriber never stays
   without internet while another WAN is up). The pin stays in the registry and is
   detached only for the time of the failover. The failback returns the subscriber to its
   pinned node.
7. Many subscribers move together. They are divided over the WANs that are up by the
   allocation setting (count, capacity, or quality). Builder call: the division is the
   allocation setting, not random, so the same input always gives the same result and no
   subscriber moves twice. When only one WAN is up, all subscribers go to it.
8. Minimum commitments do not stop a failover (owner, 2026-11-29: LibreQoS keeps each
   subscriber at its speed cap, so all of them on one WAN is acceptable). During a
   failover, the minimums below the WAN that is up are scaled down so that their sum fits
   its ceiling. They return to their values with the failback. A minimum conflict on a WAN
   without a failover stays a conflict, as today.

### 7.2 Temporary branch

- It is a copy of the nodes between the down WAN and the placement target (for a group
  directly below the WAN, one group node; for a router set, the router node and the nodes
  down to the target): the same source, name, profile binding, and capacity policy. Its
  top node has the WAN that is up as its parent.
- The WAN that is up is chosen by the allocation setting among the WANs that are up and
  that the routing can use: with the WAN writer on, only WANs that have a `via-` list. With
  the WAN writer off, the service does not manage the routing, so every WAN that is up is a
  candidate (builder call).
- Each copied node has a stable ID made from the original node ID and the WAN ID, so the
  export, the history, and the next cycle see the same node.
- It exists only in the evaluation and the export of that cycle. It is not in the
  candidate registry, not in a registry revision, and not a card on the canvas.
- Its label in `network.json` keeps the group name with the WAN name, so the LibreQoS Tree
  page shows where it is (exact text is a builder call, and it must stay unique).
- Capacity: the same rule as the instance it copies. An automatic capacity uses its members.
  A fixed capacity is split as `split_minimum` does today (builder call).
- When the WAN is back and the failback rules let the subscribers return, the temporary
  branch has no members and the export does not write it.

### 7.3 Failback

No change to the rules. After the hold time, with automatic failback on, the subscribers
return to their home. With automatic failback off, the WAN waits in
`waiting_for_rebalance`, and the Rebalance icon (or "Return subscribers to recovered WANs")
returns them. The WAN reason is "Failback from WAN2".

### 7.4 One Rebalance icon

- One icon in the canvas toolbar. One function: move subscribers between the WANs that are
  up, by the allocation setting.
- It does in one action what three controls do today:
  `rebalance` with `source_id: None` (the group instances), `routing.rebalance` with
  `apply: true` (the cards without a WAN link), and `failback.release` (WANs that wait).
  It is one new action, not the three reused as they are: today the group rebalance does
  not apply the WAN availability (it can move subscribers onto a down WAN), and
  `failback.release` can clear a WAN that is still down when automatic failback is on.
  The new action uses only WANs that are up, and releases only WANs that wait and are up.
- It never changes the group, profile, or service of a subscriber.
- The count: the first click asks the service for a dry run against the last observation
  and shows the result. No dry run on each cycle (builder call).
- Two clicks, no preview: the first click shows "Move 12 subscribers?" (open connections of
  these subscribers break), the second click runs it. With no move, the icon is disabled and
  its tooltip says "Balanced".
- The old buttons leave the settings panels: "Rebalance all sources", "Rebalance <group>",
  "Rebalance routing", and "Return subscribers to recovered WANs" (owner: one Rebalance).

### 7.5 Down WAN on the canvas

- The WAN card stays, because it is a configured WAN.
- Look: a dotted, hollow border and lower opacity, as a disabled card. It keeps its name
  and adds "Down since 10:42". A `recovering` or `waiting_for_rebalance` WAN uses the same
  look with its state text ("Recovering", "Waiting for Rebalance").
- It has no outgoing flows. The flows from the WANs that are up include the moved
  subscribers, also those in a temporary branch (the flow goes to the one card of that
  group).
- The text equivalent of the card says the state and the number of moved subscribers.
- A selected subscriber that moved has its path from the WAN that is up.

### 7.6 Status and history

- Status warning: "WAN1 down since 10:42 · 37 subscribers moved". With two or more WANs
  down: "2 WANs down · 52 subscribers moved". This replaces the "WAN1 down" text of the
  runtime warning.
- The moved count: the subscribers whose WAN reason (Phase 4B) is "Failover from" that
  WAN. This includes the subscribers of cards without a WAN link (routing only).
- After a manual Rebalance: "Rebalanced · 12 subscribers WAN1 → WAN2" (one line for each
  WAN pair, at most three, then "and N more").
- History: the service adds automatic events, with the actor "service": failover
  ("WAN1 down · 37 subscribers to WAN2"), failback ("WAN1 back · 37 subscribers returned"),
  and the manual Rebalance result. Builder call: a bounded event file in the state
  directory (for example the last 100 events), because a failover is not a registry change.
- The view needs the time when the WAN became not available. The WAN monitor does not
  keep it today (`bad_since` is the first bad sample and is cleared on the first good
  sample), so `WanHealth` gets a new field for it.

### 7.7 WAN probe in legacy mode

- Owner, 2026-11-29: try the WAN probe now, also with the legacy writer.
- Today the service gives the WAN monitor its WAN list only in the topology cycle. With
  the legacy writer, the service gives it the WAN nodes of the registry on each cycle too.
- Display only: with the legacy writer, nothing moves. The canvas shows the WAN state, the
  disabled down WAN card, and the status line. The status line says "WAN1 down since 10:42
  · not moved (legacy writer)".
- The probe needs the `test` policy for the API user on the core router (a missing policy
  shows as the probe error on the WAN settings). The owner adds the policy on the router.

### 7.8 Restart

- Today the WAN monitor state is in memory only. After a restart every WAN is `unknown`,
  which counts as available, so the moved subscribers go back to a down WAN for some
  minutes and then fail over again (a flap on each restart).
- Builder call: the WAN monitor saves its state (state, down since, waiting) in the state
  directory and loads it at start. A WAN that was down stays down until the probes say it
  is up and the hold time passes.

## 8. Backend changes

| Change | Where (today) |
| --- | --- |
| Temporary branch when no target of the subscriber is below a WAN that is up; global "nobody moves" rule | `resolver.rs` (failover set), `aggregate.rs`, `publication.rs`, `preview.rs` |
| One edit for the Rebalance icon (or one call that runs the three) and its move count | `edits.rs`, `runner.rs` |
| `routing_balance::demands` reads the evaluation catalog, so the routing follows a temporary branch | `routing_balance.rs`, `runner.rs` |
| A "down since" field, a saved WAN monitor state, and the moved count in the view | `wan_health.rs`, `wan_monitor`, `web_view.rs`, web contract |
| Automatic events in the history | new event file, `web_view.rs` history |

## 9. UX and UI fix pass (with this phase)

From the Phase 3 ledger (overlay fix pass):

1. The WAN card head: the badges and the cog cover the name ("W.").
2. At 1280×720 the toolbar covers the Revision pill.
3. The LibreQoS step panel has two close buttons (head and an empty foot).
4. The stream details popover covers the next group card.
5. The Core card editor moves the camera so that the Core card is out of view.

Open minors with an effect on the operator (owner rule 2026-11-29: fix them now):

6. Phase 1: Escape closes the status details only while the focus is inside the chips
   group; a click outside does not close them.
7. Phase 1: after a restart, the restored preview can show "stale" by mistake when the
   cycle publish raised the revision.
8. Phase 1: a re-created registry at the same revision number shows the old snapshot as
   current.
9. Phase 2: "Show" from the Discover section of a router card does not move to the card.
10. Phase 2: the empty text "Add a router on the Routers page" shows for a router that
    exists but is not collected yet.
11. Found in the builder check: `failback.release` clears a WAN that is still down when
    automatic failback is on; a cycle in that gap can move subscribers back to the dead
    WAN.

Sankey cosmetics (owner, 2026-11-29, with the approval):

12. The live band (throughput as a part of the capacity) is centered in its capacity
    ribbon. Today it starts at the top edge of the ribbon (`sankey.rs`, `shape(live_h)`
    uses the top edge), so it is easy to miss.
13. A selected card lights a continuous path: every ribbon upstream of the card, back to
    the Core and WAN cards, and every ribbon downstream, to the Service cards. Today only
    the ribbons that touch the selected card light (`topology_canvas.rs`, `active`), so the
    path stops at the next card. The traversal follows the WAN streams that pass through
    the selected card: with WAN1 selected, only the WAN1 streams below it light. The
    other ribbons dim as today.

Not fixed (no operator effect): the group table rows use `data-node-id` (test hook only);
`preview.json` is cloned twice per cycle (45 KB).

## 10. Verification

- Resolver tests: a card with one WAN link and that WAN down gets a temporary branch
  below a WAN that is up (also a router set and a fallback node); the home stays; the
  registry candidate has no temporary node; all WANs down moves nobody; failback removes
  the temporary branch.
- Restart test: a saved down WAN stays down after a restart.
- Pin test: a pinned subscriber on a down WAN moves; the registry pin stays; the failback
  returns it.
- Minimum test: a failover of many subscribers to one WAN scales the minimums and
  publishes; without a failover the same minimums are a conflict.
- Legacy test: with the legacy writer, the WAN monitor gets the WAN list and the view shows
  the down WAN; no placement moves.
- Export test: `network.json` has the temporary node below the up WAN with the moved
  subscribers; `ShapedDevices.csv` parents match.
- Routing test: the `via-` entry of each moved subscriber is the WAN above its placement.
- Rebalance test: one action moves group instances, unlinked routing, and waiting WANs, and
  never changes a group or profile.
- Browser checks: the disabled WAN card look and text, the status line, the history events,
  the Rebalance icon two-click confirm and its disabled state, and each fix of section 9.
- The browser fixture gets a down WAN with moved subscribers and a temporary node.
- Sankey tests: the live band is centered in its ribbon; a selected middle card lights the
  ribbons up to the WAN and down to the Service cards, and only of its WAN streams.

## 11. Decided by the owner (2026-11-29)

1. A down WAN stays on the canvas as a disabled card (dotted, hollow, lower opacity).
2. Failover is automatic, at once, with no click. The canvas is a viewport.
3. One Rebalance icon, one function: move subscribers between the WANs that are up. Groups,
   profiles, and services never change; the service reads them from the active subscriber.
4. Approach A. A temporary group node (branch) below the WAN that is up when the group has
   no instance there; the ribbon moves to it.
5. A pinned subscriber moves too, and returns with the failback.
6. All subscribers may go to the last WAN that is up; minimums do not stop a failover.
7. Try the WAN probe in legacy mode now.

## 12. Left to the builder

- The exact label of a temporary node in `network.json`.
- How the evaluation catalog is passed through the cycle.
- The fixed-capacity split of a temporary node.
- The event file name, its size, and the history line format.
- The icon glyph and its place in the toolbar.
- The exact disabled-card style values (within the dark and light tokens).
