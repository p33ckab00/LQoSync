# Topology Studio Phase 2: service v1 gaps

Status: gap 1 done. Gaps 2 to 4 need an owner decision.
Written by: Claude Code, 2026-11-25 (Asia/Manila). Base: `lqosync3` `8d4f16c`.

## Context

C5 stays inside the service v1 limits (owner decision, 2026-11-25).
The v1 evaluator is `src/topology_manager/source_studio/evaluate.rs`.
It translates a source policy into the current engine configuration and refuses other values.

## Gap 1: DHCP server names (done)

`RouterSourceConfig.dhcp_servers` lists the server names of the newest snapshot that read
the `dhcp_servers` table. The group card shows them as suggestions. Free text stays,
because a partial read can miss a name. The field is optional and is omitted when empty.

## Gap 2: rate-order edits

Fact: `preflight.rs` requires `legacy_priority` of each selection to equal the order that
the service builds from the configuration. PPP uses the global `[speed]` section.
DHCP uses the global section and the server settings. A policy cannot have its own order.

Options:

- A. The policy edits the global `[speed]` order. Every router changes. Small engine change,
  large operator effect.
- B. Each router or policy has its own order. Change the engine, preflight, and the legacy
  writer. Large change.
- C. Keep the order read-only (current state).

## Gap 3: PPP rules for one profile

Fact: the translation makes one PPP source for each router. Profile groups are nodes of that
source (`GroupKey::PppPlan`). Parent and capacity come from the one PPP policy.

Option: allow more than one PPP policy when each extra policy filters only on
`account.profile` (`eq` or `in`). The translation applies the parent and capacity of the
matching policy to the node of that profile group. Members, identity, and rate order stay
the same for all PPP policies. Medium change in `evaluate.rs` and its tests.

## Gap 4: plan binding

Fact: the engine has no rate source for "profile to saved plan". `ProfileBinding.rate` is
`Disabled` or `RateLimit`. Plans are local subscriber profiles (`plan-` prefix).

Option: add a profile-to-plan binding to the selection policy. The rate resolver uses the plan
rate for a subscriber of the bound profile, at the position of the binding in the order.
Large change: engine, preflight, legacy writer parity, and migration tests. It depends on gap 2.

## Recommendation

Do gap 3 next. It needs no change to the rate engine.
Decide gap 2 (A, B, or C) before gap 4.
