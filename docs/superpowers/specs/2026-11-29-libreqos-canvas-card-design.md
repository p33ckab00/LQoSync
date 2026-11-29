# LibreQoS card on the Topology canvas — design

Status: design, approved direction (owner, 2026-11-29). No code exists.
Mockups: <https://claude.ai/artifact/Sx7DMCSfxehUzVFfhN2uHt> (private, sample data). Option A is the target.

## 1. Intent

The Topology canvas becomes the main view of the network.
The LibreQoS card on the canvas shows the LibreQoS server.
The card shows the physical NIC ports of the server, with the NIC port SVG that the Dashboard has now.
A click on the card opens a full-screen view with the LibreQoS dashboard of that server.

The owner likes the current NIC port SVG and its UX. Thus, the design moves it as it is. The design does not draw new art.

## 2. Goals

1. Put the current `NicPorts` component into the LibreQoS card of the Sankey canvas.
2. Keep the NIC port SVG, the port tiles, the LEDs, and the "x / y UP" line as they are today.
3. Open a full-screen LibreQoS view from the card. The view shows the current DPDK dashboard parts.
4. Use one instance ID for the LibreQoS server, also with one server. The first ID is `local`.

## 3. Non-goals

- Support for more than one LibreQoS server. This design only prepares for it (section 8).
- A remote agent on other LibreQoS hosts.
- New NIC art, new port shapes, or a new faceplate style.
- A change to the `web-contract` types.
- A change to the backend, the writers, or the LibreQoS files.

## 4. Anti-goals

The work fails if one of these occurs, also when the code operates:

- The NIC ports on the card look different from the NIC ports on the Dashboard.
- The LibreQoS setup step is no longer available from the canvas.
- The card has a click area that contains other buttons (nested controls).
- The wider card makes the other Sankey columns hard to read.

## 5. Current state (evidence)

| Item | Location | Fact |
|------|----------|------|
| NIC component | `crates/web-ui/src/nic_ports.rs:240` | `NicPorts(snapshot: Memo<Option<Dpdk>>, clock: Memo<u64>)`. It has no other inputs. |
| NIC art | `crates/web-ui/src/nic_art.svg` | `NicPorts` puts the SVG `<defs>` into the page with `include_str!`. |
| Port tiles | `nic_ports.rs:21` `PortTile` | One tile for each item in `Dpdk.ports`. The connector (`rj45`, `sfp`, `qsfp`) selects the art. |
| No-data text | `nic_ports.rs` | If `Dpdk.ports` is empty or absent, the component shows "NIC telemetry unavailable." |
| Dashboard use | `crates/web-ui/src/worker_ring.rs:256` | `WorkerRing` contains `NicPorts` in `section.nic-summary`. |
| Shared data | `crates/web-ui/src/dpdk.rs:9` | `monitoring(data)` gives `(snapshot, server_clock)` from the `Overview` signal. |
| Live data | `crates/web-ui/src/app.rs:119` | The app keeps one `Overview` signal (`data`) from SSE for all pages. |
| Topology page | `app.rs` route `Page::Topology` | `TopologyPage` gets `session`, `tab`, and `subscriber`. It does not get `data`. |
| LibreQoS card | `crates/web-ui/src/sankey.rs:424` | `LQOS = "lqos"`. It is column 3 of 6: Core → WAN → LibreQoS → Distro → Profile → Service. |
| Card size | `sankey.rs:83` | `CARD_W = 176.0`, `COL_GAP = 56.0`. All columns use the same width. |
| Card action | `topology_canvas.rs:1265` | A click on the LibreQoS card opens its setup step. |
| Card value | `sankey.rs:314` | The card shows the bridge total when the LibreQoS rates are fresh. |

## 6. Approaches

| Approach | Gains | Losses | Decision |
|----------|-------|--------|----------|
| A. Card header (name, health, throughput) plus the NIC faceplate | Shows which server and its health at a glance. Works with no port data. | A larger card. | **Selected by the owner.** |
| B. The NIC faceplate is the full card | Very compact. Looks like the hardware. | Small name. Health only from LED colour. No face without DPDK data. | Not selected. |
| Reuse the current `NicPorts` component | Same look and same UX as the Dashboard. Less code. | The card must fit the faceplate width. | **Selected by the owner.** |
| Draw a new small faceplate for the card | Fits the 176 px card. | Two faceplates to keep the same. New art. | Not selected. |

## 7. Design

### 7.1 The LibreQoS card (Option A)

The card has three parts, from top to bottom:

1. Header: the name, the health, and the throughput.
   - Name: "LibreQoS" (the current `name_of` text).
   - Health: from the `Overview` data that the Dashboard uses now.
   - Throughput: the bridge total that the card shows now (`sankey.rs:314`).
2. Faceplate: `<crate::nic_ports::NicPorts snapshot clock/>`, with no change to the component.
3. Footer: an "Open dashboard" button and a "Settings" button.

Use only data that the web UI has now. Do not add contract fields for the header.
If a header value is not available, do not show that value.

### 7.2 Data to the canvas

1. Send the `data` signal from `app.rs` to `TopologyPage`, then to the canvas.
2. In the canvas, call `crate::dpdk::monitoring(data)` one time.
3. Give the `snapshot` and the `server_clock` to `NicPorts` in the LibreQoS card.

This is the same data path as on the Dashboard (`dashboard.rs:217`).

### 7.3 Card size in the Sankey

The faceplate is wider than `CARD_W` (176 px).
Give the LibreQoS column its own width. The other columns keep `CARD_W`.
Do not scale the faceplate down with CSS `transform`. The port text and the LEDs must stay readable.

The column positions in `sankey.rs` must use the new width.
Update the layout tests (for example `sankey.rs:1032`) to match.

### 7.4 Controls on the card

The card body is not a button. This prevents nested controls, because `PortTile` already has its own controls.

- "Open dashboard" button: opens the full-screen view.
- "Settings" button: opens the current LibreQoS setup step (the current click action).
- Port tiles: keep their current behavior.

### 7.5 Full-screen LibreQoS view

1. The view covers the full window.
2. The view has its own route with the instance ID, for example `/topology/libreqos/local`. Use the route form that `route_model.rs` uses.
3. The view shows the current `WorkerRing` component as it is. `WorkerRing` already contains the DPDK ring, the health bands, and `NicPorts`.
4. The header has a "Canvas" back button, the server name, the health, and a close button.
5. The `Esc` key closes the view. The focus then goes back to the "Open dashboard" button of the card.
6. The browser Back button closes the view.

The view also shows the logs of the LibreQoS units only: `lqosd.service` and `lqos_scheduler.service`.
The logs of the LQoSync units (`lqosync3.service`, `lqosync3-web.service`, `lqosync3-web-broker.service`) are not part of the LibreQoS view.
The `UNITS` list in `crates/web-contract/src/journal.rs` contains all five units.

### 7.6 SVG definitions

`NicPorts` puts the `nic_art.svg` `<defs>` into the page each time it renders.
When the full-screen view opens over the canvas, two `NicPorts` exist on one page. Thus, the `<defs>` IDs occur two times.
Prevent this. For example, do not render the canvas card while the full-screen view is open, or render the `<defs>` one time for the page.
Do not change the art in `nic_art.svg`.

### 7.7 The Dashboard page

In this step, the Dashboard page does not change.
The Dashboard and the canvas use the same components. Thus, they always look the same.
The owner decides later if the Dashboard page keeps these parts.

### 7.8 Phone layout

The NOC uses the phone mostly to monitor. Settings changes on the phone are rare (owner, 2026-11-29).

1. On a phone, the canvas shows only the LibreQoS card.
2. The card shows the full NIC port SVG. Do not fold the faceplate into one "x / y UP" line.
3. A tap on the card opens the full-screen view. The view shows all the information of the LibreQoS card.
4. The phone layout has no subscriber search.

The current CSS already supports the faceplate on a phone. At `max-width: 480px`, `.nic-faceplate` wraps the ports into more rows (`style.css:326`). The art does not become smaller.

## 8. Preparation for more than one LibreQoS server

These rules cost little now and prevent a later rewrite:

1. Each LibreQoS card and view has an instance ID. Today the only ID is `local`.
2. The browser never sees local paths such as `/run/lqos/bus` or the NIC socket path.
3. Each server can have different hardware. The faceplate follows `Dpdk.ports`, so each card shows its own ports.
4. A server without DPDK shows the card header and the current "NIC telemetry unavailable." text.

A second server needs more work later:

- A config for more than one `[libreqos]` section.
- A remote agent on each LibreQoS host.
- A rule that splits the subscribers between the servers.

## 9. Acceptance checks

1. The NIC ports on the card and on the Dashboard use the same component, the same CSS classes, and the same SVG art.
2. The port LEDs, the "x / y UP" line, and the "Link unknown · stale" text operate as on the Dashboard.
3. With no DPDK data, the card shows its header and "NIC telemetry unavailable.".
4. The keyboard can reach "Open dashboard", "Settings", and each port tile with Tab.
5. `Esc` and the browser Back button close the full-screen view. The focus goes back to the card.
6. The LibreQoS setup step opens from the "Settings" button.
7. The page has no duplicate SVG `<defs>` IDs.
8. The Sankey layout tests pass with the new LibreQoS column width.
9. A browser check at desktop width and at a narrow width shows a readable canvas.
10. At 390 px width, the canvas shows only the LibreQoS card, with the full NIC port SVG. A tap opens the full-screen view.
11. The full-screen view shows the logs of `lqosd.service` and `lqos_scheduler.service` only.

## 10. Calls made by Claude (owner can change them)

- The full-screen view shows `WorkerRing` as it is, and not other Dashboard parts (WAN distribution, metrics).
- The click action of the card (the setup step) moves to a "Settings" button.
- The Dashboard page keeps its NIC and DPDK parts in this step.
- The LibreQoS column gets its own width. The faceplate is not scaled.

## 11. Left to the builder

- The exact route string and the dialog element for the full-screen view.
- The exact width of the LibreQoS column.
- The method that prevents duplicate SVG `<defs>` IDs.
- The source of the health value in the header, from the current `Overview` fields.
