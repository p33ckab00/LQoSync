# Live page

`lqosync-web` shows the work of lqosync at `https://lqosync.fsehub.qzz.io`. It only shows. It has no settings and no edits. Cloudflare Access controls the login.

## What it reads

| Source | Use |
|---|---|
| `/var/lib/lqosync/status.json` | The state now |
| The journal of `lqosync.service` | The last 24 hours |

The program does not run as root, and it cannot read `settings.toml`. It does not connect to a router.

NOTE: The page shows counts, router names and WAN names. Open a history row with added or removed devices to see a table of these clients: name, IPv4, MAC and WAN. The page drops all other subscriber data and the circuit IDs on the box, before it sends data. Because of the client table, keep the page behind Cloudflare Access.

## Login

Cloudflare Access asks for the login. Then `lqosync-web` examines the Access token (`Cf-Access-Jwt-Assertion`) of each request: the RS256 signature, the issuer, the audience and the expiry. A request without a good token gets 403. This also stops a request that does not go through Cloudflare, for example to Traefik on port 80 from the LAN or from ZeroTier.

The program gets the signing keys from `https://<team domain>/cdn-cgi/access/certs` at the start and each 5 minutes.

Put the two Access values in `/etc/default/lqosync-web`. Without this file, the service does not start.

```bash
printf '%s\n' \
  'LQOSYNC_WEB_ACCESS_TEAM=<team>.cloudflareaccess.com' \
  'LQOSYNC_WEB_ACCESS_AUD=<Application Audience (AUD) Tag>' \
  | sudo tee /etc/default/lqosync-web >/dev/null
sudo chmod 600 /etc/default/lqosync-web
```

Get the AUD tag from the Access application in the Zero Trust dashboard. The two values are not secrets, but do not put them in the repository.

To make the Access application: Zero Trust → Access controls → Applications → Add an application → Self-hosted. Use the hostname `lqosync.fsehub.qzz.io`, an Allow policy with your email, and the login method One-time PIN.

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
| No connection to the box | The browser lost the stream. It tries again by itself. If the Access login ended, reload the page. |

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
| 403 `Log in through Cloudflare Access.` | The request has no good token. Make sure that the Access application has the hostname, and that the AUD tag in `/etc/default/lqosync-web` is correct. After a start, the keys come in some seconds. |
| The service does not start: `is not set` | Make `/etc/default/lqosync-web` (see Login). |
| `certs` errors in `journalctl -u lqosync-web` | The program cannot get the Access keys. All requests get 403 until it can. Examine DNS and the internet connection of the box. |
| The page has a state but no history | Make sure that the service has the group `systemd-journal`. |

To remove the page: `sudo systemctl disable --now lqosync-web`.
