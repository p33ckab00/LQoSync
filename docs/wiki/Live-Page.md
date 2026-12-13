# Live page

`lqosync-web` shows the work of lqosync at `https://lqosync.fsehub.qzz.io`. It only shows. It has no login, no settings and no edits.

## What it reads

| Source | Use |
|---|---|
| `/var/lib/lqosync/status.json` | The state now |
| The journal of `lqosync.service` | The last 24 hours |

The program does not run as root, and it cannot read `settings.toml`. It does not connect to a router.

NOTE: The page is public. It shows counts, router names and WAN names. It drops subscriber names, addresses, MACs and circuit IDs on the box, before it sends data.

NOTE: Keep `log_every_cycle = true` in `[runtime]`. The chart and the count of the checks use the `cycle:` lines.

## States

| Text | Meaning |
|---|---|
| All in step | The last check was good, and the bridge confirmed the files. |
| Waiting for proof | New files were written. The next check asks the bridge. |
| Written, not confirmed | The bridge did not confirm the files for more than 3 minutes. |
| WAN1 is down | The clients run on the other WAN. |
| *Router* is silent | The router does not answer. The devices keep their plan. |
| lqosync stopped | The next check is more than 2 minutes late. |
| No connection to the box | The browser lost the stream. It tries again by itself. |

## Build and install

The build needs `trunk` and the Rust target `wasm32-unknown-unknown`.

```bash
(cd web/ui && trunk build)
cargo build --release --manifest-path web/Cargo.toml -p lqosync-web
sudo deploy/install-web.sh
```

Build the page first, because the program contains the files of the page.

## Route

Cloudflare tunnel → Traefik → `http://172.18.0.1:9581`. The route is in `/opt/docker/libreqos-mgmt/traefik/dynamic.yml`.

To use a different address or file: `lqosync-web <address:port> <status file>`.

## Faults

| Sign | Do this |
|---|---|
| 502 on the domain | `systemctl status lqosync-web`. The program starts again each 5 s until the Docker network is up. |
| The page has a state but no history | Make sure that the service has the group `systemd-journal`. |

To remove the page: `sudo systemctl disable --now lqosync-web`.
