# lqosync user guide

This guide tells you how to install, operate and change `lqosync`.
For problems, read [TROUBLESHOOTING.md](TROUBLESHOOTING.md). For all CLI commands, read section 9.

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

NOTE: Each node gets the `latitude` and `longitude` of its router. If a `[[router]]` block has no coordinates, its nodes have no coordinates. Then the first write after `lqosync3` shows `changed: yes` with zero changed circuits.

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
- **WANs.** One line for each WAN: state, capacity, target share, actual share and client count. The `balance moves:` line shows the number of clients that the last cycle moved to balance the WANs. In `check`, it shows the clients that the next written cycle moves. The `writer:` line shows `off`, `written N`, `held: N removals (other changes written)` or `error: ...`. Below it are the WAN events of the last cycle. If the writer did not write the change, an event ends with `(writer <state>)`. Section 10 tells how to set it up.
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
latitude  = 12.2362
longitude = 122.0242
```

`latitude` and `longitude` are optional. They set the position of the nodes of this router on the LibreQoS site map. Write both values or no value. The latitude must be from -90 to 90. The longitude must be from -180 to 180.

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

## 9. CLI command reference

All commands need root. Put `sudo` before each command.

| Command | Purpose and details | Example |
|---|---|---|
| `lqosync help` | Shows the list of commands. | `sudo lqosync help` |
| `lqosync run` | Runs the service loop. systemd starts this command. Do not run it by hand. It stops if `lqosync3.service` is active or if another `lqosync run` has the lock. | (systemd only) |
| `lqosync enable` | Enables the service at boot and starts it now (`systemctl enable --now lqosync.service`). | `sudo lqosync enable` |
| `lqosync disable` | Disables the service at boot and stops it now (`systemctl disable --now lqosync.service`). | `sudo lqosync disable` |
| `lqosync start` | Starts the service. Use it after `stop`. | `sudo lqosync start` |
| `lqosync stop` | Stops the service after the current cycle. The files stay as they are. | `sudo lqosync stop` |
| `lqosync restart` | Stops and starts the service. Use it after each change to `settings.toml`. | `sudo lqosync restart` |
| `lqosync status` | Shows the warnings, the service, the routers, the WANs (table and `writer:` line, or `WANs: not configured`), the exclusions, the control plane, the last error, the dataplane, DPDK and the files. It reads `status.json` and the live system. It changes nothing. | `sudo lqosync status` |
| `lqosync check` | Does one cycle without writes. Shows the routers, `changed`, the node table, the circuits that change and the `WAN list changes` with the `balance moves:` and `writer:` lines. Use it before a restart and before the cutover. | `sudo lqosync check` |
| `lqosync validate` | Reads `settings.toml` and checks its owner and mode. Logs in to each router and reads `/system/identity` one time. | `sudo lqosync validate` |
| `lqosync nodes` | Shows the group nodes in `network.json`: name, ID, type, rates and client count. | `sudo lqosync nodes` |
| `lqosync devices` | Shows all rows of `ShapedDevices.csv`. | `sudo lqosync devices` |
| `lqosync devices TEXT` | Shows the rows where the circuit name, the device name, the IPv4 address or the MAC has `TEXT`. Upper case and lower case are the same. | `sudo lqosync devices juan` <br> `sudo lqosync devices 10.17.0.` <br> `sudo lqosync devices CA:97` |
| `lqosync devices --type T` | Shows only one client type. `T` is `ppp`, `dhcp` or `hotspot`. | `sudo lqosync devices --type dhcp` |
| `lqosync devices --node NAME` | Shows only the clients of one node. Use the full node name. | `sudo lqosync devices --node Tier-15M-WAN1-FSEHub-Distro` |
| `lqosync devices TEXT --type T --node NAME` | Uses all the filters together. | `sudo lqosync devices oppo --type dhcp --node DHCP-LAN-FSEHub-Distro` |

### Exit codes

| Code | Meaning |
|---|---|
| `0` | The command completed. |
| `1` | An error occurred. For `check`, the cycle had an error. For `validate`, one or more routers failed. |
| `2` | The command or an option is not correct. The usage text shows. |

For `enable`, `disable`, `start`, `stop` and `restart`, the exit code is the exit code of `systemctl`.

### Example: `lqosync validate`

```
$ sudo lqosync validate
FSEHub-Distro: ok
FSE-CORE: ok
```

### Example: `lqosync check`

```
$ sudo lqosync check
Router         Role          State     PPP  DHCP  Hotspot
FSEHub-Distro  distribution  online    23   9     0
FSE-CORE       core          not read  0    0     0

changed: yes

Nodes
Node                            ID                    Type  Down    Up      Clients
DHCP-LAN-FSEHub-Distro          lq3-ad596f3fef4a18ec  site  250     250     7
DHCP-LibreQoEMgt-FSEHub-Distro  lq3-52bf0e54695489bc  site  35      35      1
DHCP-Wifi5Soft-FSEHub-Distro    lq3-baa503599b562627  site  100     100     1
Tier-15M-WAN1-FSEHub-Distro     lq3-f270781791bd2d0a  site  247.25  247.25  23

Added (0)

Updated (0)

Removed (0)
```

An `Updated` line names the changed columns. A rate column shows the old and the new value, for example `Download Max Mbps 15 -> 25`.

### Example: `lqosync devices`

The names and the addresses in this example are not real.

```
$ sudo lqosync devices --type dhcp
Circuit         Device     Parent                          IP          MAC                Down Max  Up Max
DHCP-laptop1    laptop1    DHCP-LAN-FSEHub-Distro          10.17.0.20  02:00:00:00:00:01  50        50
DHCP-phone2     phone2     DHCP-LAN-FSEHub-Distro          10.17.0.21  02:00:00:00:00:02  50        50
DHCP-mgmt       mgmt       DHCP-LibreQoEMgt-FSEHub-Distro  10.18.0.2   02:00:00:00:00:03  35        35
3 of 32 devices
```

The last line shows the number of rows that agree with the filters, and the number of all rows.

## 10. Phase 2: WAN lists

`lqosync` writes one address-list entry for each online client on the core router. The entry shows the WAN of the client. Two mangle rules that you add one time use these lists.

CAUTION: Old Phase 1 example keys in `/opt/lqosync/settings.toml` stop the Phase 2 service. Remove them before you install a Phase 2 build:

1. Remove the `[[wan]]` blocks that have `check_target` or `ether1-WAN1`.
2. Remove `down_after` and `up_after` from `[failover]`.

Procedure:

0. Install the Phase 2 build (section 7) with `enabled = false` in `[writer]`. Run `sudo lqosync restart`. Then monitor `sudo lqosync status` and `sudo lqosync check`. With the writer off, the service moves no client.
1. Make the write group and the write user on the core router:

   ```
   /user group add name=lqosync-write policy=read,write,api
   /user add name=<user> password=<password> group=lqosync-write address=<LibreQoS host>/32
   ```

2. Put this user and its password in the `[[router]]` block of the core router in `settings.toml`.
3. Add the `[[wan]]` blocks (`WAN1` and `WAN2`) from `settings.example.toml` to `settings.toml`.
4. Run `sudo lqosync validate`. Then run `sudo lqosync check`. Read the `WAN list changes`, the `balance moves:` line and the `writer:` line. `check` writes nothing.
5. Add the two mangle rules on the core router. Each rule goes before the `WAN2-CUSTOMERS` rule.
   1. Find the number of that rule:

      ```
      /ip firewall mangle print where comment~"WAN2-CUSTOMERS"
      ```

   2. Add the rules. Put this number in `place-before=`. In the example it is `5`.

      ```
      /ip firewall mangle add chain=prerouting action=mark-routing new-routing-mark=wan1-rt passthrough=no \
          src-address-list=via-WAN1 dst-address-list=!LOCAL-NETS dst-address-type=!local \
          in-interface-list=DOWNSTREAM comment="PBR: via-WAN1 -> wan1-rt (lqosync)" place-before=5
      /ip firewall mangle add chain=prerouting action=mark-routing new-routing-mark=wan2-rt passthrough=no \
          src-address-list=via-WAN2 dst-address-list=!LOCAL-NETS dst-address-type=!local \
          in-interface-list=DOWNSTREAM comment="PBR: via-WAN2 -> wan2-rt (lqosync)" place-before=5
      ```

6. Run `sudo lqosync check` and read the `balance moves:` line. `lqosync` moves these clients when it writes the lists for the first time (not more than `max_moves_per_cycle`). Each client that moves loses its open connections. Then set `enabled = true` in `[writer]` in `settings.toml` and run `sudo lqosync restart`.
7. On the core router, run:

   ```
   :put [/ip firewall address-list print count-only where comment~"^lqosync: "]
   ```

   The number must be equal to the sum of the `Clients` column in the `WANs` section of `sudo lqosync status`.

Rollback:

1. Set `enabled = false` in `[writer]`. Run `sudo lqosync restart`.
2. On the core router, run `/ip firewall mangle disable [find comment~"^PBR: via-WAN"]`.
3. Optional: remove the entries with `/ip firewall address-list remove [find comment~"^lqosync: "]`.
