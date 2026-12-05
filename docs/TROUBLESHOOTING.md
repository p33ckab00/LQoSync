# lqosync troubleshooting

Find the message or the symptom in this file. Each entry gives the cause and the fix.
For normal operation, read [GUIDE.md](GUIDE.md).

## Before you start

Collect this information first:

```
sudo lqosync status
sudo lqosync check
journalctl -u lqosync -n 100 --no-pager
```

The log has one line for each error. Each line starts with `lqosync:`.

## 1. Messages from any command

### `lqosync: run with sudo`

Cause: you did not run the command as root.
Fix: put `sudo` before the command.

### `<path>: mode is 0644, it must be 0600 or narrower`

Cause: other users can read `settings.toml`. The file has passwords.
Fix:

```
sudo chmod 0600 /opt/lqosync/settings.toml
```

### `<path>: owner must be root (uid is 1000)`

Cause: the owner of `settings.toml` is not `root`.
Fix:

```
sudo chown root:root /opt/lqosync/settings.toml
```

### `cannot parse <path> at line L, column C: ...`

Cause: `settings.toml` has a syntax error at that line.
Fix: open the file at that line. Make sure that each quote and each `]` has its pair. Make sure that no key occurs two times.

NOTE: The message does not show the text of the line, because the line can have a password.

### `settings: ...`

Cause: a value in `settings.toml` is not correct. The message names the key.

| Message | Fix |
|---|---|
| `settings: at least one [[router]] is needed` | Add a `[[router]]` block. |
| `settings: a router has an empty name` | Give each router a `name`. |
| `settings: router name ...` | Make each router name unique. |
| `settings: only one router can have the role core` | Set `role = "core"` on one router only. |
| `settings: router "<name>" needs latitude (-90 to 90) and longitude (-180 to 180) together` | Write both `latitude` and `longitude`, or remove both. Check the ranges. |
| `settings: speed.<name> has the unknown source ...` | Use only the source names in [GUIDE.md](GUIDE.md), section 6. |
| `settings: the last entry of speed.<name> must be ...` | Put `"default"` at the end of the list. |
| `settings: telegram.notify has the unknown event ...` | Use only `start`, `changes`, `errors`, `apply_failed`, `wan`. |
| `settings: exclude.ips ...` | Write one IPv4 address or one IPv4 subnet, for example `10.0.5.0/24`. |
| `speed.profile_name_regex needs a capture group for the number` | Put the number in parentheses, for example `'(\d+)M'`. |

An unknown key also stops `lqosync`. Compare your file with `settings.example.toml`.

## 2. Messages from `lqosync validate`

`validate` logs in to each router and reads `/system/identity` one time.

### `<router>: unreachable: ...`

Cause: `lqosync` cannot open a TCP connection to the router.
Fix:

1. Make sure that `address` and `port` in `settings.toml` are correct.
2. On the router, make sure that the API service is on:

   ```
   /ip service print
   ```

   Port `8728` is `api`. Port `8729` is `api-ssl`.
3. Make sure that the router firewall accepts the LibreQoS host on that port.

### `<router>: login refused: ...`

Cause: the user name or the password is not correct.
Fix: make sure that `username` and `password` agree with the router user. Make sure that the user group has the `api` policy.

### `<router>: TLS error: tls_ca_file /opt/lqosync/FSE-CORE-ca.pem: No such file or directory (os error 2)`

Cause: the CA certificate file is not in `/opt/lqosync`.
Fix:

```
sudo install -m 0644 -o root -g root /etc/lqosync3/secrets/FSE-CORE-ca.pem /opt/lqosync/FSE-CORE-ca.pem
```

### `<router>: TLS error: ...` (other text)

Cause: the TLS connection failed. These causes are possible:

- The router certificate is not signed by the CA in `tls_ca_file`.
- The router certificate does not have the router IP address as a subject alternative name. `lqosync` connects by IP address.
- `tls = true` is set on port `8728`. Port `8728` does not use TLS.

Fix: correct the certificate or the settings. Then run `sudo lqosync validate` again.

### `<router>: timeout: ...`

Cause: the router did not answer in 10 seconds.
Fix: make sure that the router is not overloaded. Make sure that no firewall rule drops the packets.

### `<router>: router error: ...`

Cause: the router refused the command.
Fix: give the router user the `read` and `api` policies.

### `no routers to check`

Cause: no router in `settings.toml` has a source on, and no router has the role `core`.
Fix: make sure that each `[[router]]` block has the correct `role`.

## 3. The service does not start or does not write

Read the log first:

```
journalctl -u lqosync -n 50 --no-pager
```

### `lqosync3.service is active: stop it first (README step 2)`

Cause: the old service still runs. Two services must not write the same files.
Fix: do the cutover steps in [GUIDE.md](GUIDE.md), section 4.

### `another lqosync run is active`

Cause: an `lqosync run` process already has the lock.
Fix: do not start `lqosync run` by hand. Use `sudo lqosync start` or `sudo lqosync restart`.

### `first run needs every router online: <names>`

Cause: `ids.json` is empty or does not exist. The first run must read every router. Otherwise the clients of the offline router get new IDs.
Fix:

1. Make the router online. Run `sudo lqosync validate`.
2. Run `sudo lqosync restart`.

If the router does not exist anymore, remove its `[[router]]` block. Then run `sudo lqosync restart`.

### `node name collision: <name>`

Cause: two groups have the same node name. For example, a PPP profile has the name `DHCP-LAN`.
Fix: give the PPP profile a different name on the router. The cycle writes nothing until you fix it. The old files stay.

### `cannot read /var/lib/lqosync/ids.json` or a parse error for `ids.json`

Cause: `ids.json` is corrupt. The service stops each cycle, so that it does not change all the circuit IDs.
Fix:

1. Run `sudo lqosync stop`.
2. Run `sudo mv /var/lib/lqosync/ids.json /var/lib/lqosync/ids.json.bad`.
3. Make sure that all routers are online.
4. Run `sudo lqosync start`.

The first run takes the IDs from the live `ShapedDevices.csv` again.

### `/var/lib/lqosync/pending.json is not readable (...); it is ignored`

Cause: `pending.json` was corrupt. The service removed it.
Fix: no action is necessary. The next change starts a new check.

### The service restarts again and again

Cause: `lqosync run` stops with an error. systemd starts it again after 10 seconds.
Fix: read the first error in the log. Find the message in this file.

## 4. Warnings in `lqosync status`

### `BRIDGE IN OBSERVE MODE: NO SHAPING`

Cause: `LIBREQOS_DPDK_QUEUE_MODE=observe` is in `/etc/libreqos/bridge.env` or in a file in `/etc/libreqos/bridge.env.d/`. The bridge counts the traffic, but it does not shape it.
Fix: set the value to `shape`. Then restart the bridge with the LibreQoS procedure.

CAUTION: A RESTART OF THE BRIDGE STOPS THE TRAFFIC FOR A SHORT TIME. DO IT IN A MAINTENANCE WINDOW.

### `NO FREE HUGEPAGES`

Cause: the bridge uses all the hugepages, or the bridge did not release them.
Fix: run `grep -i huge /proc/meminfo`. Read the LibreQoS documentation for the hugepage settings.

### `NIC <bdf> HAS NO DRIVER`

Cause: the PCI device of the WAN or LAN port has no driver.
Fix: run `systemctl status libreqos-bridge-bind.service`. Read the log of that service.

### `STATUS IS STALE: THE NEXT CYCLE WAS DUE ...`

Cause: the service did not finish a cycle for a long time. The service stopped, or a cycle hangs.
Fix:

1. Examine the `Service` section. If the service is not `active`, run `sudo lqosync start`.
2. If the service is `active`, read the log. Then run `sudo lqosync restart`.

### `N clients use the default speed`

Cause: these clients have no speed in any source. They get `pppoe_default`, `dhcp_default` or `hotspot_default`.
Fix: give them a speed on the router. Read [GUIDE.md](GUIDE.md), section 6.

### `duplicate IPv4 <ip>: row <A> dropped, <B> owns it`

Cause: two clients have the same IP address. `lqosync` keeps the client that it saw most recently. If both clients are online, it keeps the client of the router that is first in `settings.toml`.
Fix: find the two clients on the router. Remove the old lease or correct the static address.

### `router <name>: ...: comment "..." has a zero speed; the next speed source is used`

Cause: a comment has a speed of zero, for example `0M/0M`.
Fix: correct the comment on the router.

### `the service has not run a cycle yet (no status.json)`

Cause: the service did not finish its first cycle.
Fix: wait for one cycle. If the message stays, read section 3.

## 5. The checks do not pass

### `Control plane: waiting since ...` for more than one minute

Cause: LibreQoS did not import the files. These causes are possible:

- The LibreQoS scheduler does not run.
- The scheduler did not read the request file.

Fix:

1. Run `systemctl status libreqos-scheduler.service`.
2. If it does not run, start it: `sudo systemctl start libreqos-scheduler.service`.
3. Examine `/opt/libreqos/state/scheduler/reload_request.json`. It must show `"requested_by":"lqosync"`.

After three cycles that wait, `lqosync` sends one `apply_failed` message and one new request. Then it waits at the idle interval.

### `runtime: ready no, ...` in `Dataplane`

Cause: LibreQoS did not finish its own work after the import.
Fix: wait for one minute. If the value stays, run `systemctl status libreqos-lqosd.service` and read its log.

### `bridge: no report yet`

Cause: the bridge started a short time ago. It has no applied state yet.
Fix: wait for one minute.

### `bridge: bridge read failed: ...`

Cause: `lqosync` cannot read the bridge socket.
Fix:

1. Run `systemctl status libreqos-bridge.service`.
2. Make sure that `/dev/shm/libreqos-analytics.sock` exists.
3. Make sure that `analytics_socket` in `settings.toml` is the same as `LIBREQOS_ANALYTICS_SOCKET` in `/etc/libreqos/bridge.env`.

### `cycle check: waiting since ...` and `runtime` is ready

Cause: the bridge did not apply the same generation as LibreQoS, or a written circuit is not in the bridge. Extra bridge circuits are normal: `dynamic_circuits` adds circuits for unknown IPs.
Fix: wait for two cycles. If the value stays, restart `lqosd` with the LibreQoS procedure.

## 6. A client or a speed is not correct

### A client is not in `ShapedDevices.csv`

Find the cause in this order:

1. Run `sudo lqosync status`. Examine `Exclusions`. A rule in `[exclude]` can remove the client.
2. For DHCP: the lease must have the status `bound`. A lease of a disabled DHCP server is not used.
3. For PPPoE: the secret must not be disabled or inactive. The client must be in `/ppp active`.
4. Examine the router line in `Routers`. If the router is `offline`, its clients stay for `grace_seconds`. After that time, they go away.

### A client has the wrong speed

1. Find the client:

   ```
   sudo lqosync devices <name>
   ```

2. Find the first source in the order of [GUIDE.md](GUIDE.md), section 6, that has a speed. That source sets the speed.
3. A RouterOS `rate-limit` is `rx/tx` for the router. Thus `5M/15M` gives 15 Mbps download.
4. A `rate-limit` value without a unit is in bits per second.
5. A free-text comment with a number and `m` sets a speed. For example, `Room 5m` gives 5 Mbps.

### A node has the wrong rate

Cause: the rate is the sum of the maximum speeds of the clients, times the factor. The cap is the upper limit.
Fix: change the factor or the cap in `[capacity]`. Then run `sudo lqosync check` and `sudo lqosync restart`.

### A client has a new circuit ID

Cause: one of these:

- The client was offline for more than `grace_seconds` (600 seconds).
- The client was offline at the first run.

Fix: no fix is possible for that client. LibreQoS starts a new history for the new circuit ID. To keep IDs during long outages, increase `grace_seconds`.

## 7. Telegram messages do not arrive

1. Make sure that `enabled = true` in `[telegram]`.
2. Make sure that `bot_token` and `chat_id` are correct.
3. Make sure that the event is in `notify`.
4. Read the log:

   ```
   journalctl -u lqosync | grep telegram
   ```

| Log text | Cause |
|---|---|
| `HTTP 401: ...` | The bot token is not correct. |
| `HTTP 400: ... chat not found` | The chat ID is not correct, or the bot is not in the chat. |
| `cannot connect to Telegram: ...` | The host has no internet access or no DNS. |
| `Telegram TLS failed: ...` | The TLS connection failed. Make sure that the host clock is correct. |

NOTE: A Telegram error does not stop a cycle.

## 8. Go back to lqosync3

If you cannot correct a problem, go back to the old service:

```
sudo lqosync disable
sudo systemctl enable --now lqosync3.service lqosync3-web.service lqosync3-web-broker.service
```

## 9. Phase 2: WAN lists

### ``settings: ... unknown field `check_target` ``

Cause: `settings.toml` has an old Phase 1 `[[wan]]` block or old `[failover]` keys.
Fix: remove the `[[wan]]` blocks with `check_target` or `ether1-WAN1`. Remove `down_after` and `up_after` from `[failover]`. Add the new `[[wan]]` blocks from `settings.example.toml`. See [GUIDE.md](GUIDE.md), section 10.

### `writer: held: N removals (other changes written)`

Cause: one write would remove more entries than `max_removed` or `max_removed_percent` allow. `lqosync` does not remove the entries. It writes the other changes (new entries and WAN moves).
Fix: run `sudo lqosync check` and read the `WAN list changes`. If the removals are correct, increase the limits in `[writer]` and run `sudo lqosync restart`. The next cycle tries again.

### `writer: error: N of M writes not done; first error: router error: failure: already have such entry`

Cause: a `via-` list has a manual entry with the address of a client. The router refuses the `lqosync` entry. `lqosync` writes the other entries.
Fix: on the core router, find the manual entry: `/ip firewall address-list print where list~"^via-" and !(comment~"^lqosync: ")`. Remove it. The next cycle writes the entry.

### `writer: error: ...`

Cause: the write user cannot log in or cannot write. If the text says that the router refuses the login, the user or its policy is wrong.
Fix: make sure that the user is in group `lqosync-write` (`read,write,api`) and that its address is the LibreQoS host. Make sure that the `[[router]]` block of the core router has this user and its password. Run `sudo lqosync validate`.

### `WAN <name> unknown: netwatch "<comment>" not found`

Cause: the core router has no netwatch entry with this comment.
Fix: add the netwatch entry, or correct `netwatch` in the `[[wan]]` block. While the state is unknown, the stored health of the WAN does not change.

### `WAN1 down` in the events

Cause: a WAN interface or its probes are down. `lqosync` moves its clients to the other WAN in the same cycle. It moves them back after `up_after_seconds` of continuous up.
Fix: find the reason on the core router: `/interface print` and `/tool netwatch print`.

### A client uses the wrong WAN

Cause: the client has no `via-` entry, or a mangle rule is in the wrong place.
Fix: on the core router, run `/ip firewall address-list print where address=<client address>`. Then run `/ip firewall mangle print`. The two `(lqosync)` rules must come before the `WAN2-CUSTOMERS` rule. If the client has no entry, wait one cycle.
