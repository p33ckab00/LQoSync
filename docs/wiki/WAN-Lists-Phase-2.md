# WAN lists (Phase 2)

`lqosync` writes one `/32` address-list entry for each online client on the core router. The list of the entry sets the WAN of the client. Two mangle rules use these lists. Read [How it works](How-It-Works.md) for the rules of the home WAN, the balance and the failover.

Status on 2026-12-06: live. The writer is on, and the two `via-` rules carry the client traffic.

## Core router before Phase 2

| Item | Value |
|---|---|
| Routing tables | `wan1-rt`, `wan2-rt`. Each has its own PPPoE at `distance=1` and the other PPPoE at `distance=2`. |
| Range rules | `PBR: WAN2-CUSTOMERS -> wan2-rt` (first), then `PBR: WAN1-CUSTOMERS -> wan1-rt`. Both `passthrough=no`. |
| Probes | Netwatch `lqosync wan1 a/b` and `lqosync wan2 a/b`. A `/32` route pins each probe host to its WAN. |

## Configure

Do the steps in this order.

1. Install the Phase 2 build with `enabled = false` in `[writer]`. Read [Install and upgrade](Install-and-Upgrade.md).
2. Make the write group and the write user on the core router. Find the address that the core router sees for the LibreQoS host:

   ```
   /log print where message~"lqosync"
   ```

   The lines show `logged in from <address> via api`. For FSE, the address is `192.168.88.254`.

   ```
   /user group add name=lqosync-write policy=read,write,api
   /user add name=lqosync-writer group=lqosync-write address=192.168.88.254/32 password="<new password>"
   ```

   NOTE: `/user active print` does not always show API sessions. Use the log.
3. Put `username = "lqosync-writer"` and its password in the `[[router]]` block of `FSE-CORE`. Never use an admin user there. Read [Security](Security.md).
4. Add the `[[wan]]`, `[balance]`, `[failover]` and `[writer]` sections from `settings.example.toml`.
5. Run `sudo lqosync validate`, then `sudo lqosync check`. Read the `WAN list changes`, `balance moves:` and `writer:` lines. `check` writes nothing.
6. Add the two mangle rules on the core router:

   ```
   /ip firewall mangle add chain=prerouting action=mark-routing new-routing-mark=wan1-rt passthrough=no \
       src-address-list=via-WAN1 dst-address-list=!LOCAL-NETS dst-address-type=!local \
       in-interface-list=DOWNSTREAM comment="PBR: via-WAN1 -> wan1-rt (lqosync)"
   /ip firewall mangle add chain=prerouting action=mark-routing new-routing-mark=wan2-rt passthrough=no \
       src-address-list=via-WAN2 dst-address-list=!LOCAL-NETS dst-address-type=!local \
       in-interface-list=DOWNSTREAM comment="PBR: via-WAN2 -> wan2-rt (lqosync)"
   ```

7. Move the two rules before the `WAN2-CUSTOMERS` rule:

   ```
   /ip firewall mangle move [find comment="PBR: via-WAN1 -> wan1-rt (lqosync)"] destination=[find comment="PBR: WAN2-CUSTOMERS -> wan2-rt"]
   /ip firewall mangle move [find comment="PBR: via-WAN2 -> wan2-rt (lqosync)"] destination=[find comment="PBR: WAN2-CUSTOMERS -> wan2-rt"]
   ```

   CAUTION: Do not use `place-before=<number>` without a `print` in the same terminal session. The number can refer to an old list, and the rules then go to the end. At the end, the range rules match first and the `via-` lists have no effect.
8. Examine the order. The list order is the real order. The numbers can be old.

   ```
   /ip firewall mangle print where action=mark-routing chain=prerouting
   ```

   The two `via-WAN` rules must come before `WAN2-CUSTOMERS` and `WAN1-CUSTOMERS`.
9. Run `sudo lqosync check` and read `balance moves:`. These clients move when `lqosync` writes the lists for the first time (not more than `max_moves_per_cycle`). Each of them loses its open connections.
10. Set `enabled = true` in `[writer]`. Run `sudo lqosync restart`.

## Check the result

1. `sudo lqosync status` shows `writer: written N` (not `error`).
2. The number of entries is the sum of the `Clients` column in the `WANs` section:

   ```
   :put [/ip firewall address-list print count-only where comment~"^lqosync: "]
   ```

3. The traffic goes through the `via-` rules. Reset the counters of the range rules and look again after one minute:

   ```
   /ip firewall mangle reset-counters [find comment~"CUSTOMERS"]
   /ip firewall mangle print stats where comment~"via-WAN|CUSTOMERS"
   ```

   The `via-WAN` packet counters increase. The `CUSTOMERS` counters stay near zero. Only new clients before the next cycle use them.
4. The log of the core router shows who writes the entries. The writer must be `lqosync-writer`:

   ```
   /log print where message~"address list entry"
   ```

## Failover in operation

- A WAN goes down: `lqosync` moves its clients to the other WAN in the same cycle. Telegram: `WAN1 down: N clients moved to WAN2`.
- The WAN comes back: after `up_after_seconds` (120 s) of continuous up, the clients move back. Telegram: `WAN1 up: N clients moved back`.
- Both WANs go down (for example an upstream ISP failure): no client moves. Telegram: `all WANs down: no client moved`.
- The `distance=2` routes move the traffic in seconds when a PPPoE goes down, before `lqosync` acts.

## Rollback

1. Set `enabled = false` in `[writer]`. Run `sudo lqosync restart`.
2. On the core router, disable the two rules:

   ```
   /ip firewall mangle disable [find comment~"^PBR: via-WAN"]
   ```

   The range rules route all clients again.
3. Optional: remove the entries:

   ```
   /ip firewall address-list remove [find comment~"^lqosync: "]
   ```
