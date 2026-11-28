# Studio UX Phase 4B: Speed Source and WAN Reason of a Subscriber

Status: draft, for owner approval. Date: 2026-11-29.
Parent design: `2026-11-25-topology-studio-ux-consolidation-design.md`, section 7.7.
Follows: Phase 4A (`docs/superpowers/plans/2026-11-28-studio-ux-phase4a-subscriber-table.md`).

## 1. Intent

The subscriber card must explain a subscriber. The operator must see two things:

- **Why this speed.** The source of the rate, and each source that the service tried before it, with the text it read and the reason it did not use it.
- **Why this WAN.** The reason for the current routing WAN (allocation, pin, failover, failback, rebalance, or placement), the previous WAN, and the time of the change.

The service supplies these values. The browser does not calculate them (parent design 7.7).

## 2. Goals

1. Each active subscriber has a speed explanation: the speed steps in the configured speed order, and the winning source.
2. Each subscriber with a routing WAN has a WAN reason: kind, previous WAN, and time.
3. The subscriber table shows a **Speed source** column (the winning source).
4. The subscriber card shows the speed steps and the WAN reason.

## 3. Non-goals

- A move history (all WAN moves of one subscriber). Possible later, as a separate feature.
- Per-router PPP speed order and per-profile capacity. These are the PPP speed plan (`2026-11-25-ppp-router-speed-settings.md`, on hold until the week of 2026-11-30). This design uses the current global speed order. The PPP plan adds the per-router order to the same record later.
- A WAN reason column in the table (card only).

## 4. Anti-goals

- A value that the service did not send. A missing value shows "—".
- A WAN reason that the browser guesses from two snapshots.
- Raw source text of unlimited length in the view.

## 5. Constraints

- Keep the current speed order, parser, and preflight parity with the legacy writer. The explanation only records what the speed read already does; it never changes a rate.
- Old files stay readable: a new gateway reads an old `topology.json` (no explanation: "—"); an old gateway reads a new one (it ignores the new fields). New fields use `#[serde(default)]` and are left out when empty.
- The routing state file (`topology-manager/routing-balance.json`) keeps its current `assigned` field. An old file without reasons loads.
- **The routing balance is saved only in the topology publish path, with the WAN writer on.** The view WAN (`active.wan`) comes from an unsaved "sticky" balance that `publish_web_view` runs in every mode, so in legacy mode the view already shows a predicted WAN. The WAN reason comes from the saved state only (section 7.2), so it stays "—" on the live legacy host until the cutover. The speed explanation comes from the preview, so it works in legacy mode after a preview (Refresh, or the saved last good preview).

## 6. Approaches

| Approach | Trade-off | Result |
| --- | --- | --- |
| A. New fields in `topology.json`, per subscriber | One file, no snapshot match. About 250 bytes per subscriber in a file that the gateway reads for each summary (about 7 KB now, about 12 MB at 50k subscribers). | **Owner picked A** (2026-11-29). The data can move to a separate file later without a UI change. |
| B. A separate `subscriber-explain.json` | The summary stays light. One more file, a snapshot match, and "—" when it is old. | Not picked. |

The owner asked whether B helps when WANs change often (for example a rebalance from WAN1 to WAN3). It does not: A and B both keep the current state only. The routing state file keeps the WAN reason in both.

## 7. Design

### 7.1 Speed explanation (engine)

The speed read (`CompiledPriority::read`, `src/topology_manager/legacy_rate.rs`) records one step for each source in the speed order until a source gives a valid rate:

| Field | Values |
| --- | --- |
| `source` | The legacy chain: `account_comment`, `active_comment`, `profile_comment`, `profile_rate_limit`, `profile_name`, `server_comment`, `settings`, `system_fallback` (the configured PPP or DHCP fallback). Other rate authorities (see below): `local_plan`, `dhcp_override`, `profile_binding_rate`, `router_rate_limit`, `default_plan`. After the winner: `speed_rules`. |
| `text` | The text that the source read, at most 64 characters; longer text ends with "…". Empty for `settings` and `fallback`. |
| `result` | `used`, `empty` (no text), `no_valid_rate` (text without a rate in the configured format), `not_read` (the source has no input, for example no active session or no profile), `changed` (only for `speed_rules`) |
| `mbps` | For `used` and `changed` only: the rate, down and up, in Mbps. |

- The winner is the step with `used`. When no legacy source gives a rate, the configured fallback is the winner, as a step with `source: "system_fallback"`.
- *Builder call (2026-11-29):* a subscriber whose rate comes from another authority has the step of that authority as its only step, so the card never shows an empty list for an active subscriber: `local_plan` (`BaseRateAuthority::Local`), `dhcp_override` (`dhcp_overrides`), `profile_binding_rate` (a `ProfileBinding` or `unprofiled_rate` rate-limit read), `router_rate_limit` (an unbound profile router rate-limit, `CompiledPolicy::unknown`, where the legacy chain does not run), and `default_plan` (the catalog default plan of a fallback-node subscriber). `default_plan` and `system_fallback` are different words on purpose.
- *Builder call:* the `used` step shows the rate that the source gave. When the speed rules (minimum and maximum per subscriber) change it, one more step `speed_rules` with `changed` shows the final rate, so the last line always matches the Speed line of the card.
- *Builder call:* with several active sessions, the steps are those of the first session (the read already requires all sessions to agree). With several accounts (identities), the steps are those of the first account in identity order (the resolver already requires them to agree).

### 7.2 WAN reason (engine)

The routing state keeps, for each subscriber with a routing WAN, a reason:

| Field | Values |
| --- | --- |
| `kind` | `allocation` (new subscriber, or no previous WAN), `pin` (the subscriber is pinned to this WAN), `failover` (the previous WAN is down), `failback` (back to the WAN it left by its last failover, after that WAN recovered, by auto-failback or by "release"), `rebalance` (moved by the routing rebalance), `placement` (moved because its placement changed: a node or group edit, the placement Rebalance, an assignment change, or a removed WAN) |
| `from` | The previous WAN node ID. Absent for `allocation`. |
| `at` | Unix seconds of the change. |

- A subscriber that keeps its WAN keeps its reason and time.
- Subscribers that have a WAN when this version starts, with no saved reason, get `allocation` at the time of the first balance after the update.
- `pin` wins over the other kinds when the new WAN is the pinned WAN.
- The routing rebalance (`routing.rebalance` with `apply: true`) sets `rebalance` for the subscribers that it moves.
- *Builder call:* `failback` needs no WAN health history: a move is `failback` when the saved reason is `failover` and the new WAN is its `from`. A move away from a WAN that is down is `failover`. Every other move is `placement`. (Owner decision 2026-11-29: `placement` is its own kind.)
- *Builder call:* the card shows the saved reason only when the saved WAN of the subscriber is the view WAN (`active.wan`); else "—". The view WAN can run ahead of the saved state (for example a preview after a WAN went down, before the next cycle); a reason next to the wrong WAN would mislead.

### 7.3 The view (`topology.json`)

Two optional fields in `active` of each subscriber (example):

```json
"speed": {"source": "profile_name", "steps": [
  {"source": "active_comment", "text": "", "result": "empty"},
  {"source": "profile_comment", "text": "VIP gold", "result": "no_valid_rate"},
  {"source": "profile_name", "text": "PPP-50M", "result": "used"}]},
"wan_reason": {"kind": "pin", "from": "tm-node-wan-north", "at": 1795859943}
```

The gateway adds `speed_source: Option<String>`, `speed_steps`, and `wan_reason` to `SubscriberRow` (Phase 4A read).

### 7.4 The UI

- Table: a **Speed source** column after **Speed**: the winner in words ("profile name", "fallback", "local plan"), else "—".
- Card, below the speed line, one line for each step, for example:
  - `Active comment: empty`
  - `Profile comment "VIP gold": no valid rate`
  - `Profile name "PPP-50M": used · 50 / 25 Mbps`
- Card, below the speed steps, the final step when the speed rules changed the rate: `Speed rules: changed · 40 / 20 Mbps`.
- Card, the WAN line: `WAN North · Failover from WAN South · since 10:42`, or `WAN North · Placement from WAN South · since 13:10`. The time is in the browser local time; older than one day adds the date (`since Nov 27 10:42`). With no reason: the WAN name only.

## 8. Left to the builder

- The exact Rust types and names, and where the steps pass from the speed read to the preview row.
- How the routing rebalance and the failback paths tell `balance()` the kind (an argument, or a post-pass that compares states).
- The words of each source in the UI, in ASD-STE100 style.
- Test fixtures (the browser fixture gets one subscriber of each WAN reason kind and one with three steps).
