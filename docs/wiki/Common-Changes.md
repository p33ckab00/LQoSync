# Common changes

The service reads `settings.toml` only when it starts. After you change `settings.toml`, do these steps:

1. Run `sudo lqosync validate`.
2. Run `sudo lqosync check`.
3. Run `sudo lqosync restart`.

## Give a client a different speed

Do not change `lqosync`. Change the router. `lqosync` uses the first source that has a speed:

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

NOTE: A RouterOS `rate-limit` is `rx/tx` for the router. Thus `5M/15M` gives 15 Mbps download and 5 Mbps upload. A `rate-limit` without a unit is in bits per second.

CAUTION: A free-text comment with a number and `m` (for example `Room 5m`) sets a speed of 5 Mbps. Do not write such text in a lease comment.

Example: set the speed of all DHCP clients of the server `Wifi5Soft` that have no lease comment:

```
/ip dhcp-server set Wifi5Soft comment="100M/100M"
```

## Change the rate of a group node

Change these keys in `[capacity]`: `pppoe_factor`, `dhcp_factor`, `hotspot_factor`, `pppoe_cap`, `dhcp_cap`, `hotspot_cap`.

Example: 23 PPPoE clients at 50 Mbps with factor `0.215` give 23 × 50 × 0.215 = 247.25 Mbps.

## Remove a client from the shaper and from the WAN lists

Add a rule to `[exclude]`. Read [Settings reference](Settings-Reference.md) for all rules.

```
[exclude]
names = ["printer-*"]
ips   = ["10.0.5.0/24"]
```

An excluded client is not shaped and gets no `via-` entry. On the core router it then follows the range lists.

Recommended: exclude the management address of the LibreQoS host. Then `lqosync` does not control the route of its own management traffic:

```
[exclude]
ips = ["192.168.88.254"]
```

## Add a router

Add one `[[router]]` block. Each router name must be unique. Read [Settings reference](Settings-Reference.md) for all keys.

```
[[router]]
name      = "Tower2"
role      = "access_concentrator"
address   = "10.200.2.1"
port      = 8728
tls       = false
username  = "libreqos"
password  = "..."
latitude  = 12.2362
longitude = 122.0242
```

Give the router a user with the `read` and `api` policies only:

```
/user group add name=lqosync-read policy=read,api
/user add name=libreqos group=lqosync-read address=192.168.88.254/32 password="..."
```

CAUTION: The new router must be online when you restart. A router that is offline at the first run stops the first run.

## Change the site map position

Set `latitude` and `longitude` in the `[[router]]` block. All nodes of the router get this position. Write both values or no value.

## Turn on Telegram messages

1. Write `bot_token` and `chat_id` in `[telegram]`.
2. Set `enabled = true`.
3. Keep the events that you want in `notify`: `start`, `changes`, `errors`, `apply_failed`, `wan`.
4. Run `sudo lqosync restart`.

Each message shows the time of the event in the time zone of the host. To see the time zone, run `timedatectl`.
