# CLI reference

All commands need root. Put `sudo` before each command.

| Command | Purpose and details | Example |
|---|---|---|
| `lqosync help` | Shows the list of commands. | `sudo lqosync help` |
| `lqosync run` | Runs the service loop. systemd starts this command. Do not run it by hand. It stops if `lqosync3.service` is active or if another `lqosync run` has the lock. | (systemd only) |
| `lqosync enable` | Enables the service at boot and starts it now (`systemctl enable --now lqosync.service`). | `sudo lqosync enable` |
| `lqosync disable` | Disables the service at boot and stops it now (`systemctl disable --now lqosync.service`). | `sudo lqosync disable` |
| `lqosync start` | Starts the service. Use it after `stop`. | `sudo lqosync start` |
| `lqosync stop` | Stops the service after the current cycle. The files and the lists stay as they are. | `sudo lqosync stop` |
| `lqosync restart` | Stops and starts the service. Use it after each change to `settings.toml` and after each install. | `sudo lqosync restart` |
| `lqosync status` | Shows the warnings, the service, the routers, the WANs, the files, the exclusions, the LibreQoS topology source, the control plane, the dataplane with DPDK, and the last error. It reads `status.json` and the live system. It changes nothing. | `sudo lqosync status` |
| `lqosync check` | Does one cycle without writes. Shows the routers, `changed`, the LibreQoS topology source, the node table, the circuits that change, and the WAN list changes with the `balance moves:` and `writer:` lines. | `sudo lqosync check` |
| `lqosync validate` | Reads `settings.toml` and checks its owner and mode. Logs in to each router and reads `/system/identity` one time. | `sudo lqosync validate` |
| `lqosync nodes` | Shows the group nodes in `network.json`: name, ID, type, rates and client count. | `sudo lqosync nodes` |
| `lqosync devices` | Shows all rows of `ShapedDevices.csv`. | `sudo lqosync devices` |
| `lqosync devices TEXT` | Shows the rows where the circuit name, the device name, the IPv4 address or the MAC has `TEXT`. Upper case and lower case are the same. | `sudo lqosync devices juan` <br> `sudo lqosync devices 10.17.0.` <br> `sudo lqosync devices CA:97` |
| `lqosync devices --type T` | Shows only one client type. `T` is `ppp`, `dhcp` or `hotspot`. | `sudo lqosync devices --type dhcp` |
| `lqosync devices --node NAME` | Shows only the clients of one node. Use the full node name. | `sudo lqosync devices --node Tier-15M-WAN1-FSEHub-Distro` |
| `lqosync devices TEXT --type T --node NAME` | Uses all the filters together. | `sudo lqosync devices oppo --type dhcp --node DHCP-LAN-FSEHub-Distro` |
| `lqosync journal` | Shows the last 100 lines of the service journal. | `sudo lqosync journal` |
| `lqosync journal -f` | Shows the new lines of the journal while they arrive. Press Ctrl+C to stop. | `sudo lqosync journal -f` |
| `lqosync journal -n N` | Shows the last `N` lines. | `sudo lqosync journal -n 500` |
| `lqosync journal --since TIME` | Shows all lines after `TIME`. `TIME` is a `journalctl` time, for example `"1 hour ago"`, `today` or `"2026-12-06 08:00"`. | `sudo lqosync journal --since "1 hour ago"` |
| `lqosync journal --errors` | Shows only the warnings and the errors. Use it with the other options. | `sudo lqosync journal --errors --since today` |

## Exit codes

| Code | Meaning |
|---|---|
| `0` | The command completed. |
| `1` | An error occurred. For `check`, the cycle had an error. For `validate`, one or more routers failed. |
| `2` | The command or an option is not correct. The usage text shows. |

For `enable`, `disable`, `start`, `stop` and `restart`, the exit code is the exit code of `systemctl`. For `journal`, it is the exit code of `journalctl`.

## Example: `lqosync validate`

```
$ sudo lqosync validate
FSEHub-Distro: ok
FSE-CORE: ok
```

## Example: `lqosync check`

```
$ sudo lqosync check
Router         Role          State     PPP  DHCP  Hotspot
FSEHub-Distro  distribution  online    23   9     0
FSE-CORE       core          not read  0    0     0

changed: no

Nodes
Node                            ID                    Type  Down    Up      Clients
DHCP-LAN-FSEHub-Distro          lq3-ad596f3fef4a18ec  site  250     250     7
DHCP-LibreQoEMgt-FSEHub-Distro  lq3-52bf0e54695489bc  site  35      35      1
DHCP-Wifi5Soft-FSEHub-Distro    lq3-baa503599b562627  site  100     100     1
Tier-15M-WAN1-FSEHub-Distro     lq3-f270781791bd2d0a  site  247.25  247.25  23

Added (0)

Updated (0)

Removed (0)

WAN list changes (0)
balance moves: 0
writer: planned (check)
```

## Example: `lqosync devices`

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
