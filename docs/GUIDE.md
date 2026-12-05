# lqosync user guide

This guide tells you how to install, operate and change `lqosync`.
For problems, read [TROUBLESHOOTING.md](TROUBLESHOOTING.md).

## 1. What lqosync does

`lqosync` is a service that runs on the LibreQoS shaper. Each cycle, it does these steps:

1. It reads the PPPoE, DHCP and Hotspot clients from each MikroTik router.
2. It calculates the speed of each client and the rate of each group node.
3. It writes `network.json` and `ShapedDevices.csv` in `/opt/libreqos/src`.
4. It asks the LibreQoS scheduler to import the two files.
5. It checks that LibreQoS imported the files (control plane).
6. It checks that the DPDK bridge applied the circuits (dataplane).

```
MikroTik routers --read--> lqosync --write--> network.json + ShapedDevices.csv
                                     |
                                     +--request--> LibreQoS scheduler --> lqosd --> DPDK bridge
                                     |
                                     +--check----> import file (control plane), bridge (dataplane)
```

`lqosync` only reads from the routers in Phase 1. It does not change the router configuration.

A cycle with changes starts the next cycle after `scan_interval_active` seconds (20).
A cycle without changes starts the next cycle after `scan_interval_idle` seconds (120).

### Files

| File | Use |
|---|---|
| `/usr/local/bin/lqosync` | The program |
| `/opt/lqosync/settings.toml` | All settings. Owner `root`, mode `0600`. |
| `/etc/systemd/system/lqosync.service` | The systemd unit |
| `/var/lib/lqosync/ids.json` | Circuit IDs and device IDs of each client |
| `/var/lib/lqosync/pending.json` | The import that waits for its checks |
| `/var/lib/lqosync/status.json` | The result of the last cycle |
| `/var/lib/lqosync/backups/` | Copies of the two files before each change |

## 2. Install for the first time

Do these steps as the user `pi` in `/opt/lqosync`.

1. Build the program:

   ```
   cargo build --release
   ```

2. Install the program and the unit:

   ```
   sudo deploy/install.sh
   ```

   The script does not start the service.
3. Copy the CA certificate of the core router:

   ```
   sudo install -m 0644 -o root -g root /etc/lqosync3/secrets/FSE-CORE-ca.pem /opt/lqosync/FSE-CORE-ca.pem
   ```

4. Edit the settings. Write the router passwords and the Telegram values:

   ```
   sudo nano /opt/lqosync/settings.toml
   ```

5. Check the settings and the router logins:

   ```
   sudo lqosync validate
   ```

   Each router must show `ok`.
6. Do one dry cycle:

   ```
   sudo lqosync check
   ```

   This command writes nothing. Read section 3 to understand the output.

## 3. Read the output of `lqosync check`

The output has these parts:

- **Router table.** `State` is `online`, `offline` or `not read`. A `core` router shows `not read` in Phase 1.
- **`changed: yes` or `changed: no`.** `yes` means that a cycle of the service will write new files.
- **Nodes.** Each group node with its ID, rates and client count.
- **Added, Updated, Removed.** The circuits that change. An `Updated` line shows the changed columns.

Compare the output with the live files before you start the service:

```
sudo lqosync nodes
sudo lqosync devices
```

The node names, the node IDs and the rates must agree with your plan.

NOTE: `lqosync` does not write the `latitude` and `longitude` keys in `network.json`. Thus the first write after `lqosync3` shows `changed: yes` with zero changed circuits. This is correct.

## 4. Change from lqosync3 to lqosync (cutover)

CAUTION: DO NOT RUN TWO SERVICES THAT WRITE THE SAME FILES. THE FILES CHANGE IN EACH CYCLE AND LIBREQOS IMPORTS THEM AGAIN AND AGAIN.

`lqosync run` stops if `lqosync3.service` is active.

1. Make sure that `sudo lqosync check` shows no unexpected `Updated` or `Removed` lines.
2. Make sure that all routers are online. The first run stops if a router is offline.
3. Stop the old services:

   ```
   sudo systemctl disable --now lqosync3.service lqosync3-web.service lqosync3-web-broker.service
   ```

4. Start the new service:

   ```
   sudo lqosync enable
   ```

5. Show the status:

   ```
   sudo lqosync status
   ```

   Do this step again after one minute. `Control plane` and `cycle check` in `Dataplane` must show `ok`.

### Rollback

If the new service does not work, do these steps:

1. Stop the new service:

   ```
   sudo lqosync disable
   ```

2. Start the old services:

   ```
   sudo systemctl enable --now lqosync3.service lqosync3-web.service lqosync3-web-broker.service
   ```

## 5. Daily use

| Task | Command |
|---|---|
| Show the health of the service, the routers, the files and the dataplane | `sudo lqosync status` |
| Show the group nodes | `sudo lqosync nodes` |
| Show all devices | `sudo lqosync devices` |
| Find a client by part of its name, IP or MAC | `sudo lqosync devices juan` |
| Show only the DHCP clients | `sudo lqosync devices --type dhcp` |
| Show the clients of one node | `sudo lqosync devices --node DHCP-LAN-FSEHub-Distro` |
| Show what the next cycle will change | `sudo lqosync check` |
| Show the log | `journalctl -u lqosync -n 100` |
| Follow the log | `journalctl -u lqosync -f` |

### Read the output of `lqosync status`

The output has these sections:

- **WARNINGS.** This section shows only when there is a warning. Read it first.
- **Service.** The systemd state, the time of the last cycle and the time of the next cycle.
- **Routers.** The state of each router and its client counts.
- **Exclusions.** The number of clients that each `[exclude]` rule removed.
- **Control plane.** `ok` means that LibreQoS imported the files that `lqosync` wrote.
- **Last error.** The error of the last cycle, if there is one.
- **Dataplane.** `cycle check` is the result of the dataplane check. `runtime` shows if LibreQoS is ready. `bridge` shows the generation that the DPDK bridge applied. The `DPDK` line shows the engine, the queue mode and the hugepages. One line shows each NIC and its driver.
- **Files.** The node count, the device count and the time of the last change.

A check shows one of these values: `ok`, `waiting since ...`, `failed: ...` or `not needed`. `not needed` means that no import waits for a check.

## 6. Common changes

The service reads `settings.toml` only when it starts. After you change `settings.toml`, do these steps:

1. Run `sudo lqosync validate`.
2. Run `sudo lqosync check`.
3. Run `sudo lqosync restart`.

### Give a client a different speed

Do not change `lqosync`. Change the router. `lqosync` reads the speed from the first source that has a speed:

| Client | Order of the speed sources |
|---|---|
| PPPoE | secret comment, active comment, profile comment, profile `rate-limit`, profile name, `pppoe_default` |
| DHCP | lease comment, DHCP server comment, `dhcp_default` |
| Hotspot | user comment, user profile `rate-limit`, `hotspot_default` |

A comment can have one of these forms. The first number is the download speed:

| Comment | Result |
|---|---|
| `Juan \|15M/5M` | 15 Mbps down, 5 Mbps up |
| `20M/10M` | 20 Mbps down, 10 Mbps up |
| `25M` | 25 Mbps down and up |

The units are `k`, `M` and `G`.

NOTE: A RouterOS `rate-limit` value is `rx/tx` for the router. Thus `5M/15M` gives 15 Mbps download and 5 Mbps upload. A `rate-limit` value without a unit is in bits per second.

CAUTION: A free-text comment with a number and `m` (for example `Room 5m`) sets a speed of 5 Mbps. Do not write such text in a lease comment.

Example: set the speed of all DHCP clients of the server `Wifi5Soft` that have no lease comment:

```
/ip dhcp-server set Wifi5Soft comment="100M/100M"
```

### Change the rate of a group node

The rate of a node is the sum of the maximum speeds of its clients, times the factor. The cap is the upper limit.
Change these keys in `[capacity]`: `pppoe_factor`, `dhcp_factor`, `hotspot_factor`, `pppoe_cap`, `dhcp_cap`, `hotspot_cap`.

Example: 23 PPPoE clients at 50 Mbps, factor `0.215`: 23 × 50 × 0.215 = 247.25 Mbps.

### Remove a client from the shaper

Add a rule to `[exclude]`:

```
[exclude]
dhcp_servers     = ["Test-VLAN"]
ppp_profiles     = ["disabled"]
names            = ["printer-*"]
ips              = ["10.0.5.0/24"]
macs             = ["AA:BB:CC:*"]
```

The `*` character matches any text. An IP rule is one IPv4 address or one IPv4 subnet.

### Add a router

Add one `[[router]]` block. Each router name must be unique.

```
[[router]]
name     = "Tower2"
role     = "access_concentrator"
address  = "10.200.2.1"
port     = 8728
tls      = false
username = "libreqos"
password = "..."
```

| Role | PPPoE | DHCP | Hotspot |
|---|---|---|---|
| `distribution` | on | on | on |
| `access_concentrator` | on | off | on |
| `core` | off | off | off |

To change a source, add `pppoe = false`, `dhcp = false` or `hotspot = false` to the block.

CAUTION: A NEW ROUTER MUST BE ONLINE WHEN YOU RESTART. IF A ROUTER IS OFFLINE AT THE FIRST RUN, THE FIRST RUN STOPS.

Give the router a user with the `read` and `api` policies only:

```
/user group add name=lqosync-read policy=read,api
/user add name=libreqos group=lqosync-read password="..."
```

### Turn on Telegram messages

1. Write `bot_token` and `chat_id` in `[telegram]`.
2. Set `enabled = true`.
3. Keep the events that you want in `notify`: `start`, `changes`, `errors`, `apply_failed`.
4. Run `sudo lqosync restart`.

## 7. Install a new version

1. Get the new source code in `/opt/lqosync`.
2. Build the program:

   ```
   cargo build --release
   ```

3. Install the program:

   ```
   sudo deploy/install.sh
   ```

   The script does not change `settings.toml`.
4. Restart the service:

   ```
   sudo lqosync restart
   ```

5. Run `sudo lqosync status`.

## 8. Restore the LibreQoS files from a backup

Each folder in `/var/lib/lqosync/backups/` has the name of a Unix time. It has the files before that change.

1. Stop the service:

   ```
   sudo lqosync stop
   ```

2. Find the backup:

   ```
   sudo ls /var/lib/lqosync/backups/
   ```

3. Copy the two files:

   ```
   sudo cp /var/lib/lqosync/backups/<folder>/network.json /opt/libreqos/src/network.json
   sudo cp /var/lib/lqosync/backups/<folder>/ShapedDevices.csv /opt/libreqos/src/ShapedDevices.csv
   ```

4. Reload LibreQoS from the LibreQoS web UI.

NOTE: When the service starts again, it writes new files from the routers.
