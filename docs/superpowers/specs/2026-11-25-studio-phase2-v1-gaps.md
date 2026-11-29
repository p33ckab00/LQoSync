# Topology Studio Phase 2: service v1 gaps

Status: gap 1 done. Gaps 2 and 3 have a plan that is ON HOLD until next week (owner, 2026-11-25). Gap 4 has no plan.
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

Correction (2026-11-25, after reading `candidate()`):

- The translation keeps existing nodes with their place and settings. A policy parent
  applies only to a new group node.
- Capacity factors belong to the source (`group.factors`), not to a profile node.
  One PPP source has one set of factors for all profiles.

So rules for one profile can only set the parent of a profile group that does not exist yet.
A per-profile capacity needs an engine change. The card settings of each group already move
the group (`node.move`) and set its capacity (`card.capacity`).
The group card now says that the policy parent applies to new groups only.

## Gap 4: plan binding

Fact: the engine has no rate source for "profile to saved plan". `ProfileBinding.rate` is
`Disabled` or `RateLimit`. Plans are local subscriber profiles (`plan-` prefix).

Option: add a profile-to-plan binding to the selection policy. The rate resolver uses the plan
rate for a subscriber of the bound profile, at the position of the binding in the order.
Large change: engine, preflight, legacy writer parity, and migration tests. It depends on gap 2.

## Recommendation

Owner decisions (2026-11-25): gap 2 uses option B (an order for each router).
Gap 3 was approved on the first description. That description was wrong. It waits for a new decision.
Gap 2 needs its own plan before code: engine, preflight, legacy writer, and migration.

## Design for gaps 2 and 3 (2026-11-25)

Facts:

- The host runs the legacy writer. It reads the PPP order (`[speed] pppoe_sources`) and the
  PPP factor (`bandwidth_defaults.pppoe_aggregate_factor`) from the config.
- DHCP already has an order and factors for each server in the router config.
- Preflight parity compares the registry with the config. It gates the legacy adoption and the status.

Decision: the router config stays the single source of truth. New optional `[routers.pppoe]`
keys hold the router order, the router factors, and the factors of each profile.
The legacy writer, preflight, the policy draft, and the Studio evaluator read the same keys.
The Studio save writes them with its router edit, before `router.sources_set`.

Plan: `docs/superpowers/plans/2026-11-25-ppp-router-speed-settings.md`.

## Owner decisions (2026-11-29): resume gaps 2 and 3

- Resume the plan now (owner: "proceed sa PPP speed plan").
- Each rate source has an on/off switch. A source that is off keeps its place in the order;
  the service does not read it. At least one source stays on.
  - Config: `speed_sources` keeps the full order; `speed_sources_off` lists the sources that
    are off. `PppoeCfg::sources()` gives the order without the sources that are off.
  - Studio draft: `SourcePolicyDraft.rates_off` lists the kinds that are off; `rates` keeps
    the full order.
- The PPP order and the profile rules are edited in the Distro card settings (its cog, then
  Sources, then the source rules), as the approved UX design (artboard 5) places them. Only the
  cog opens card settings (`2026-11-29-studio-card-settings-cog-design.md`).
- The speed steps of UX Phase 4B follow the router order: a subscriber's "Speed source" and its
  steps name the sources of its router, and a source that is off is not a step.
