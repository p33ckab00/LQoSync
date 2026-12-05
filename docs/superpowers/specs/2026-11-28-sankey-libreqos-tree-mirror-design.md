# Sankey live rates: mirror the LibreQoS Tree page

Date: 2026-11-28. Branch: `lqosync3`. Status: approved by the owner on 2026-11-28. Next: implementation plan.

## Intent

The Topology Studio Sankey shows live traffic. Today the live rates come from the DPDK host
sample (`subscriber-telemetry.json`): one sample each 10 s, at most 512 hosts. Those rates do
not always agree with the LibreQoS Tree page.

The owner wants the Sankey to show the same numbers as the LibreQoS Tree page for subscribers,
sites, and services. The WAN and Core cards show the MikroTik interface counters. The owner
knows that the Core value is larger than the sum of the nodes below it, because the core
router also carries traffic that does not go through LibreQoS. The Sankey shows the traffic as
it is. It does not try to make the two sides agree.

## Goals

1. Each circuit rate in LQoSync is the rate that the LibreQoS Tree page shows for that circuit.
2. Each group, distro, and service-tier card rate is the sum of the circuit rates below it.
   When a card has the same circuits as a `network.json` site, the card rate is the site rate
   on the Tree page.
3. Each WAN card shows the rate of its MikroTik WAN interface. The source is the interface
   byte counters: `rx` is download and `tx` is upload.
4. The Core (router) card shows the sum of the WAN interface rates of that router.
5. Each value has a freshness state. A stale or unavailable source shows a label, not 0.

## Non-goals

- Do not remove the DPDK host sample. The TUI and other screens continue to use it.
- Do not show drops, marks, retransmits, RTT, or QoO on the Sankey in this change. The bus has
  these values; a later change can add them.
- Do not use the lqosd web websocket.
- Do not change the `"rateSource": "integration_default"` marker handling in `network.json`
  (LibreQoS lqos-74t.209). That is a separate owner decision.
- Do not change the capacity calculation (online or offline members). That is an open item
  from an earlier discussion.
- Do not change the TUI.

## Anti-goals

- A circuit or site rate that is different from the Tree page at the same moment, except for
  the difference between two sample times.
- A rate of 0 when the source has no data.
- Any write to a router or to lqosd. All reads are read-only.
- A new runtime dependency or a stored lqosd web password.

## Constraints

- The web gateway reads service caches only. It does not call the bridge, lqosd, or a router
  (`crates/web-gateway/src/throughput.rs`). The `lqosync3` service does the reads and writes
  the caches.
- The lqosd bus is an internal LibreQoS interface. LibreQoS publishes builds almost each day.
  The bus format can change without notice. Verified on LibreQoS 3.0.7.202611272107.
- `ciborium` 0.2.2 is already a dependency of LQoSync.
- `wan_monitor` already reads `/interface/print` for each WAN each `interval_secs`
  (default 10 s).
- The active `network.json` is flat today: 4 site nodes and 28 circuits below the root. The
  legacy writer is active, so a canvas card is not always the same as a `network.json` site.

## Verified facts (live probe, 2026-11-28)

### lqosd bus framing

- Socket: `/run/lqos/bus`, mode 777, no authentication.
- Handshake: the client sends `LREQ` (4 bytes). The server replies `LREP` (4 bytes).
- Request frame: u64 LE `0`, u64 LE total body length, u32 LE first-chunk length, then the
  CBOR body. The probe sent bodies smaller than one chunk.
- Reply frame: the same header. A body larger than 8192 bytes comes in chunks. The first chunk
  has the length in the header. Each next chunk has a u32 LE length prefix. Read chunks until
  the total body length is reached.
- Request body: `{"requests": [<request>, ...]}`. There is no `persist` field.
- Reply body: `{"responses": [<response>, ...]}`.
- Floats in replies are CBOR half-precision (f16).

### Requests

- `"GetAllCircuits"` replies `{"CircuitData": [...]}`, with one entry for each circuit
  address. Fields: `ip` (for example `{"V4": [10,0,100,248]}`), `bytes_per_second`
  `{down, up}`, `actual_bytes_per_second`, `circuit_id`, `device_id`, `parent_node`,
  `circuit_name`, `device_name`, `plan`, `qoo`, `rtt_current_p50_nanos`,
  `rtt_current_p95_nanos`, `median_latency`, `tcp_retransmit_sample`, `last_seen_nanos`.
- `{"GetNetworkMap": {"parent": 0}}` replies `{"NetworkMap": [[index, node], ...]}` with the
  root and its children. Node fields include `current_throughput` (bytes/s, `[down, up]`),
  `current_drops`, `current_marks`, `current_retransmits`, `rtts`, `qoo`,
  `effective_max_throughput`, `immediate_parent`, and `type`. The values change about each
  1 s.
- When a child is the `parent` of the request, that node shows 0. Only the parent-0 view has
  data. A deeper `network.json` tree was not tested.
- `"GetCurrentThroughput"` gives the bridge total, with `bits_per_second` and
  `shaped_bits_per_second`. It is not used in this design, because the Core value comes from
  MikroTik.
- In one sample, the sum of the circuits of `Tier-15M-WAN1-FSEHub-Distro` was about
  29 Mbps. The site value was in the same range. The site value changed from 6 to 62 Mbps in
  30 s.

## Approaches

| Approach | Result | Trade-off |
|---|---|---|
| **A. The service reads the lqosd bus (selected)** | Exact Tree page numbers, about 1 s fresh | Internal protocol. A format change makes the source "unavailable" until LQoSync is updated. |
| B. lqosd web websocket with a service account | Same data | Needs a stored password, a session, and `auth_epoch` handling. The API is also internal. |
| C. Keep the DPDK host sample | No new code | Does not agree with the Tree page. It does not meet the main goal. |

The owner selected A. For WAN and Core, the owner accepted a 10 s rate from the
`/interface/print` byte counters. `/interface/monitor-traffic` is faster, but it puts more
load on the router.

## Design (decided parts)

### 1. Service: LibreQoS circuit reader

- A new service task opens the bus, sends `"GetAllCircuits"`, decodes the reply, and closes
  the connection. It does this each 2 s.
- It writes a new cache file, `libreqos-circuits.json`. The file uses the same shape as
  `Telemetry` in `throughput.rs` (`version`, `updated`, `stale`, `reason`,
  `hosts: {source: {ip: {down_mbps, up_mbps, rtt_ms}}}`). The source key is `libreqos`. Then
  the gateway join code stays the same. The join key is the circuit address. The placed
  subscribers already carry their addresses (`Active.ips`).
- Conversion: `bytes_per_second × 8 / 1e6` gives Mbps. `rtt_current_p50_nanos / 1e6` gives
  ms. A `None` stays `None`.
- When a request fails (connection, framing, or decode), the cache keeps the last rates. It
  sets `stale: true` and `reason` to a short safe text, for example
  `"LibreQoS bus format not recognized"`. The task continues to retry each 2 s.
- The cache also records the installed LibreQoS package version, so that a reader can see
  which build gave the data. The reader reads the version again only when the modification
  time of the dpkg status file changes. An lqosd restart can be shorter than the poll gap,
  so an outage does not show each upgrade.

### 2. Gateway: use the new source

- `/api/v1/topology/throughput` reads `libreqos-circuits.json` instead of
  `subscriber-telemetry.json`.
- The 512-row limit does not apply to this source. Remove it from `complete` for this source.
- `MAX_AGE` for this source is 10 s (five missed polls).
- The node sums and the WAN streams (`flows`) stay as they are: a node sum includes its
  subtree, and the WAN of a subscriber is the nearest WAN node, else its routing WAN.

### 3. Service: WAN interface rates

- `wan_monitor` adds `rx-byte` and `tx-byte` to its `/interface/print` property list. It
  makes no new API call.
- Rate = counter delta × 8 ÷ time between the two reads. `rx` is download, `tx` is upload.
- When a counter decreases (router reboot or counter reset), or when the interface name
  changes, do not show a rate for that interval. Use the next delta.
- The WAN rate goes into the WAN snapshot. The topology view gives it to the gateway with the
  other WAN health data (`WanHealthView`), with the read time.

### 4. Gateway and Sankey: WAN and Core values

- A WAN card shows its interface rate, not the sum of its subscribers.
- The ribbon from the Core card to a WAN card uses the WAN interface rate.
- The Core (router) card shows the sum of the WAN interface rates of that router.
- The ribbons below the WAN cards use the LibreQoS circuit sums. A WAN card value is usually
  larger than the ribbons that leave it. This is correct and expected.
- Each card and ribbon tooltip names its source: "MikroTik interface counter" or "LibreQoS".
- Each source has its own freshness. A stale WAN rate does not hide the LibreQoS ribbons. A
  stale LibreQoS source does not hide the WAN rates.

## Left to the builder

- The module name and the task structure of the bus reader.
- The exact field names in `WanHealthView` for the WAN rate and its read time.
- How the gateway joins two caches with different freshness in one response.
- The tooltip text, if it agrees with the source names above.
- Unit tests: bus framing (one chunk and several chunks), f16 decoding, counter reset, a
  stale source, and the Core sum.

## Verification

1. Unit tests for the items above.
2. Live check, read-only: in one sample time, the sum of the LQoSync circuit rates of each
   `network.json` site agrees with `GetNetworkMap{parent:0}` for that site. Allow for the
   1–2 s difference between the two reads.
3. Live check: the WAN rate agrees with the router (`/interface/monitor-traffic` once, or
   WinBox) to within the normal 10 s average difference.
4. Stop the bus reader (or point it at a missing socket in a test). The Sankey shows "stale"
   for LibreQoS values, not 0, and the WAN values stay live.

### Live results, 2026-12-05

Installed: LQoSync 3.0.639+g56d54b6, LibreQoS 3.0.10.202612042016 (installed at 08:29:07,
lqosd restarted at 08:29:16). All checks were read-only.

- Bus reader: the ignored test `reads_the_live_bus` passed on LibreQoS 3.0.10. It read 30
  circuit addresses, with 0 unparsed rows.
- Check 2 passed. Three samples at 2 s intervals (09:28:28 to 09:28:32). In each sample, each
  of the 4 sites agreed exactly with the sum of its circuits from the same bus reply. All 30
  circuits had a site. Sample at 09:28:32, Mbps down/up:

  | Site | `GetNetworkMap` | Sum of circuits | Circuits |
  |---|---|---|---|
  | Tier-15M-WAN1-FSEHub-Distro | 24.19 / 2.18 | 24.19 / 2.18 | 23 |
  | DHCP-LAN-FSEHub-Distro | 8.83 / 0.91 | 8.83 / 0.91 | 5 |
  | DHCP-Wifi5Soft-FSEHub-Distro | 0.42 / 0.06 | 0.42 / 0.06 | 1 |
  | DHCP-LibreQoEMgt-FSEHub-Distro | 0.03 / 0.36 | 0.03 / 0.36 | 1 |

- Cache `libreqos-circuits.json` at 09:29:04: `stale: false`, no reason, 30 addresses.
- Cache `wan-rates.json`: two WANs, each read at 09:28:58 (6 s old at 09:29:04). Rates, Mbps
  down/up: `tm-node-…1f` 25.6 / 1.6, `tm-node-…21` 23.0 / 1.2. FSE-CORE
  `/interface/monitor-traffic … once`, read some minutes later: `pppoe-out1` 27.3 / 2.9,
  `pppoe-out2` 15.0 / 1.3. The values have the same magnitude. Check 3 is not complete: the
  router samples were not read at the same time, and the WAN-to-interface map was not read.
- Defect found and fixed: the cache showed `libreqos_version` 3.0.10.202612040427, which is
  the version before the upgrade. The lqosd restart was shorter than the poll gap, so the
  outage rule did not read the version again. The reader now reads the version when the dpkg
  status file changes (test
  `the_package_version_is_read_again_only_when_the_dpkg_status_changes`).
- Not done: the side-by-side visual check of the Studio Sankey and the LibreQoS Tree page, and
  check 4 on the live host (the unit tests cover it).
