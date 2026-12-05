# lqosync

lqosync reads subscribers from MikroTik routers. It writes `network.json` and `ShapedDevices.csv` for LibreQoS.
It runs as one systemd service.
It has one CLI. It replaces `lqosync3`.

Guides:

- [docs/GUIDE.md](docs/GUIDE.md): install, cutover, daily use and common changes. Phase 2 (WAN lists) is in section 10.
- [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md): messages, symptoms, causes and fixes.

## Build

Run as the normal user:

    cargo build --release

## Install

1. Build the program (see above).
2. Run `sudo deploy/install.sh`.
3. Edit `/opt/lqosync/settings.toml`.
4. Run `sudo lqosync validate`.
5. Run `sudo lqosync check`.

The script installs `/usr/local/bin/lqosync` and `/etc/systemd/system/lqosync.service`.
It creates `settings.toml` from `settings.example.toml` only when the file does not exist.
It does not enable or start the service.

## Settings

`settings.toml` must have owner `root` and mode `0600`. `lqosync` stops if `settings.toml` has an unknown key.
`settings.example.toml` has all keys. The sections are:

- `[runtime]`: scan intervals, grace time, backup count.
- `[libreqos]`: paths of the LibreQoS files.
- `[speed]`: default speeds and speed sources.
- `[capacity]`: the node rate is the sum of the client maximum speeds times a factor.
- `[exclude]`: rules that remove clients.
- `[telegram]`: alert messages.
- `[[router]]`: one block for each MikroTik router.
- `[[wan]]`, `[balance]`, `[failover]`: Phase 2 settings.
- `[writer]`: Phase 2 writer switch and removal limits.

## Commands

All commands need root. Use `sudo`.

| Command | Action |
|---|---|
| `lqosync run` | Service loop. systemd runs it. |
| `lqosync enable` / `disable` | `systemctl enable --now` / `disable --now` |
| `lqosync start` / `stop` / `restart` | Control the service |
| `lqosync status` | Show service, routers, files, warnings, dataplane |
| `lqosync check` | Read and render once. Show `changed`, the node table and the changed columns. Write nothing. |
| `lqosync validate` | Check `settings.toml`, its mode, the router logins and one read (`/system/identity`) |
| `lqosync nodes` | Table of `network.json` |
| `lqosync devices [TEXT] [--type ppp\|dhcp\|hotspot] [--node NAME]` | Table of `ShapedDevices.csv` |

State files are in `/var/lib/lqosync/`. Backups are in `/var/lib/lqosync/backups/`.

### IDs

`ids.json` keeps the circuit IDs and the device IDs.
At the first run, lqosync takes the IDs from the live `ShapedDevices.csv`.
A client that is offline at the first run gets new IDs when it comes back.

If `ids.json` is corrupt, do these steps:

1. Run `sudo lqosync stop`.
2. Run `sudo mv /var/lib/lqosync/ids.json /var/lib/lqosync/ids.json.bad`.
3. Make sure that all routers are online. The first run stops when a router is offline.
4. Run `sudo lqosync start`.
   The first run takes the IDs from the live `ShapedDevices.csv` again.

## Cutover from lqosync3

Do these steps in order.

0. On `FSEHub-Distro`, put the speed of each DHCP server in its comment.
   The current speeds are: LAN 50M, Wifi5Soft 100M, LibreQoEMgt 25M, ipoevlan10 50M.
   Example: `/ip dhcp-server set Wifi5Soft comment="100M/100M"`.
   The `server_comment` source reads these comments.
   If you skip this step, DHCP clients without a lease comment get `dhcp_default`.
1. Run `sudo lqosync check` while `lqosync3` is still running.
   Compare the output with the current files.
   The node names, node IDs and circuit IDs must be the same.
   Make sure that the DHCP rates are the same as today.
   The live CSV has 35M for `LibreQoEMgt`, but the `lqosync3` settings have 25M.
   If the owner confirms 35M, use 35M in step 0.
   lqosync reads the lease comment first (`lease_comment`).
   A free-text lease comment with a number and `m` (for example `Room 5m`) now sets the speed.
   Look for these clients in the `Updated` list.
2. Get the go from the owner.
   Run `sudo systemctl disable --now lqosync3.service lqosync3-web.service lqosync3-web-broker.service`.
3. Run `sudo lqosync enable`.
   `lqosync run` stops when `lqosync3.service` is active. Do step 2 first.
   Run `sudo lqosync status` until the control plane and dataplane checks pass.

## Rollback

1. Run `sudo lqosync disable`.
2. Run `sudo systemctl enable --now lqosync3.service lqosync3-web.service lqosync3-web-broker.service`.

The backups are in `/var/lib/lqosync/backups/`. Use them if a file is wrong.
