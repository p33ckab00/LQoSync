# lqosync Live: design

Date: 2026-12-12. Status: the owner approved the v4 "Live" artboard as the look and asked for the build.

## Intent

A status page that shows the work of lqosync as it happens. It has no edits, no settings and no login.
Address: `https://lqosync.fsehub.qzz.io`, through the Cloudflare tunnel and Traefik.

## Decisions of the owner

- The page follows the v4 artboard, with the chart.
- The data is live.
- The frontend is Rust.
- There is no login.

## Approaches

1. **A separate program `lqosync-web` (selected).** One binary serves the page and one event stream. It runs without root. The core service does not change.
2. An HTTP server in `lqosync run`. Rejected: this process is root and holds the router passwords.
3. The old LQoSync3 web gateway. Rejected: it has logins, a broker and a database that this page does not need.

## Parts

| Part | Work |
|---|---|
| `web/live` | Pure code: the journal parser, the day builder, the sentences and the chart paths. Tests are here. |
| `web/server` | `lqosync-web`: follows the journal, reads `status.json`, serves the page and `/live`. |
| `web/ui` | The Leptos page (WebAssembly). |

Each event on `/live` is the full state. A browser that connects again needs no history protocol.

## Privacy rule

The page is public. The parser changes each journal line into a type that holds only counts, router names and WAN names.
All text on the page comes from these types. A line that the parser does not know is dropped.
Thus a subscriber name, an address, a MAC or a circuit ID cannot go to the browser.

## States that the page must not hide

- The browser lost the stream: the page says so and does not show "All in step".
- lqosync stopped: the next check is more than 2 minutes late.
- The bridge did not confirm the files for more than 3 minutes.

## Route

Traefik already sends `lqosync.fsehub.qzz.io` to `http://172.18.0.1:9581`. The program listens there. Traefik and Cloudflare do not change.

## Not included

Throughput, subscriber search, history of more than 24 hours, and a live signal for each step inside a check.
