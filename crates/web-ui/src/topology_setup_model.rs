//! The Studio setup steps and the read-only group node rows (UX Phase 2). Pure: no Leptos.
use web_contract::routers::RouterSummary;
use web_contract::topology::TopologySummary;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Core,
    Wans,
    Libreqos,
    Distro,
    Services,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SetupStep {
    pub step: Step,
    pub label: &'static str,
    pub done: bool,
    /// The hint of the first open step only.
    pub hint: Option<String>,
}

const SUBSCRIBER_ROLES: [&str; 3] = ["ppp", "dhcp", "hotspot"];

fn by_name(mut v: Vec<&RouterSummary>) -> Vec<&RouterSummary> {
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// Enabled routers with the WAN role, by name.
pub(crate) fn core_routers(routers: &[RouterSummary]) -> Vec<&RouterSummary> {
    by_name(
        routers
            .iter()
            .filter(|r| r.enabled && r.roles.iter().any(|x| x == "wan"))
            .collect(),
    )
}

/// Enabled routers that serve subscribers (PPP, DHCP, or Hotspot), by name.
pub(crate) fn distro_routers(routers: &[RouterSummary]) -> Vec<&RouterSummary> {
    by_name(
        routers
            .iter()
            .filter(|r| {
                r.enabled
                    && r.roles
                        .iter()
                        .any(|x| SUBSCRIBER_ROLES.contains(&x.as_str()))
            })
            .collect(),
    )
}

/// The five setup steps, in order. Only the first open step has a hint.
pub(crate) fn setup_steps(s: &TopologySummary, routers: &[RouterSummary]) -> Vec<SetupStep> {
    let core = core_routers(routers);
    let distro = distro_routers(routers);
    let read = s.sources.iter().any(|src| {
        src.kind == "subscribers"
            && !src.excluded
            && src
                .router_id
                .as_deref()
                .is_some_and(|id| distro.iter().any(|r| r.id == id))
    });
    let first = |v: &[&RouterSummary]| v.first().map(|r| r.name.clone()).unwrap_or_default();
    let rows = [
        (
            Step::Core,
            "Core router",
            !core.is_empty(),
            "Add the core router: the router with the WAN links.".to_string(),
        ),
        (
            Step::Wans,
            "WANs",
            s.nodes.iter().any(|n| n.kind == "wan"),
            format!(
                "Open the cog on {}, then Find WAN interfaces and add each WAN.",
                first(&core)
            ),
        ),
        (
            Step::Libreqos,
            "LibreQoS",
            s.output_target.is_some(),
            "LibreQoS is not detected. Check libreqos.target in the LQoSync configuration."
                .to_string(),
        ),
        (
            Step::Distro,
            "Distro routers",
            !distro.is_empty(),
            "Add a distro router: a router that serves subscribers with PPP, DHCP, or Hotspot."
                .to_string(),
        ),
        (
            Step::Services,
            "Services read",
            read,
            format!(
                "Open the cog on {} and discover its subscriber sources.",
                first(&distro)
            ),
        ),
    ];
    let open = rows.iter().position(|r| !r.2);
    rows.into_iter()
        .enumerate()
        .map(|(i, (step, label, done, hint))| SetupStep {
            step,
            label,
            done,
            hint: (Some(i) == open).then_some(hint),
        })
        .collect()
}

/// One read-only row of the distro card's group node table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GroupRow {
    pub node_id: String,
    pub name: String,
    pub source: String,
    /// `PPPoE`, `DHCP`, or `Hotspot`.
    pub access: String,
    /// `<down> / <up>`, or `Topology default`.
    pub factor: String,
    /// The allocation mode of the source, or `Topology default`.
    pub allocation: String,
    pub members: Option<u64>,
}

fn access_name(access: Option<&str>) -> String {
    match access {
        Some("ppp") => "PPPoE",
        Some("dhcp") => "DHCP",
        Some("hotspot") => "Hotspot",
        _ => "—",
    }
    .into()
}

/// The group nodes of the subscriber sources of one router, by name.
pub(crate) fn group_rows(s: &TopologySummary, router_id: &str) -> Vec<GroupRow> {
    let mut rows: Vec<GroupRow> = s
        .nodes
        .iter()
        .filter(|n| n.kind == "group")
        .filter_map(|n| {
            let src = s
                .sources
                .iter()
                .find(|x| Some(&x.id) == n.source_id.as_ref())
                .filter(|x| x.router_id.as_deref() == Some(router_id))?;
            let f = s.factors.iter().find(|f| f.source_id == src.id);
            let factor = f
                .filter(|f| !f.down.is_empty() || !f.up.is_empty())
                .map_or("Topology default".into(), |f| {
                    format!("{} / {}", f.down, f.up)
                });
            let allocation = f
                .map(|f| f.allocation.clone())
                .filter(|a| !a.is_empty())
                .unwrap_or_else(|| "Topology default".into());
            Some(GroupRow {
                node_id: n.id.clone(),
                name: n.name.clone(),
                source: src.name.clone(),
                access: access_name(src.access.as_deref()),
                factor,
                allocation,
                members: n.members,
            })
        })
        .collect();
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    rows
}

/// Excluded sources whose router is not in the router list: no router section shows them, so
/// the Services step lists them with their own "Read again". By name.
pub(crate) fn orphan_excluded<'a>(
    s: &'a TopologySummary,
    routers: &[RouterSummary],
) -> Vec<&'a web_contract::topology::Source> {
    let mut v: Vec<_> = s
        .sources
        .iter()
        .filter(|x| x.excluded)
        .filter(|x| {
            x.router_id
                .as_deref()
                .is_none_or(|id| !routers.iter().any(|r| r.id == id))
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// The services that a router reads, for its card: `Reads PPP · DHCP`.
pub(crate) fn services_line(router: &RouterSummary) -> String {
    let names: Vec<&str> = [("ppp", "PPP"), ("dhcp", "DHCP"), ("hotspot", "Hotspot")]
        .iter()
        .filter(|(role, _)| router.roles.iter().any(|r| r == role))
        .map(|(_, name)| *name)
        .collect();
    if names.is_empty() {
        "Reads no subscriber service".into()
    } else {
        format!("Reads {}", names.join(" · "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use web_contract::topology::{Node, Source, SourceFactor};

    fn router(name: &str, enabled: bool, roles: &[&str]) -> RouterSummary {
        RouterSummary {
            id: format!("id-{name}"),
            name: name.into(),
            enabled,
            roles: roles.iter().map(|r| r.to_string()).collect(),
            ..Default::default()
        }
    }
    fn node(id: &str, kind: &str, source: Option<&str>, members: Option<u64>) -> Node {
        serde_json::from_value(json!({"id": id, "name": id, "parent": null, "kind": kind,
            "source_id": source, "capacity": {"mode": "automatic"}, "alias": false,
            "calculated_mbps": null, "exported_mbps": null, "members": members}))
        .unwrap()
    }
    fn source(id: &str, router: &str, access: &str, excluded: bool) -> Source {
        serde_json::from_value(json!({"id": id, "name": format!("{access} {router}"),
            "kind": "subscribers", "router_id": router, "access": access, "excluded": excluded}))
        .unwrap()
    }
    fn factor(source: &str, down: &str, up: &str, allocation: &str) -> SourceFactor {
        serde_json::from_value(json!({"source_id": source, "name": source, "down": down,
            "up": up, "allocation": allocation}))
        .unwrap()
    }
    fn summary() -> TopologySummary {
        TopologySummary::default()
    }
    /// A complete install: core and distro routers, one WAN, a detected target, a read source.
    fn complete() -> (TopologySummary, Vec<RouterSummary>) {
        let mut s = summary();
        s.output_target = Some("v3_pair".into());
        s.nodes = vec![node("wan-1", "wan", None, None)];
        s.sources = vec![source("src-ppp", "id-Access-01", "ppp", false)];
        (
            s,
            vec![
                router("FSE-CORE", true, &["wan"]),
                router("Access-01", true, &["ppp"]),
            ],
        )
    }

    #[test]
    fn an_empty_install_starts_at_the_core_router() {
        let steps = setup_steps(&summary(), &[]);
        assert_eq!(
            steps.iter().map(|s| s.label).collect::<Vec<_>>(),
            [
                "Core router",
                "WANs",
                "LibreQoS",
                "Distro routers",
                "Services read"
            ]
        );
        assert!(steps.iter().all(|s| !s.done));
        assert_eq!(
            steps[0].hint.as_deref(),
            Some("Add the core router: the router with the WAN links.")
        );
        assert!(steps[1..].iter().all(|s| s.hint.is_none()));
    }

    #[test]
    fn the_wan_hint_names_the_core_router() {
        let steps = setup_steps(&summary(), &[router("FSE-CORE", true, &["wan"])]);
        assert!(steps[0].done);
        assert_eq!(
            steps[1].hint.as_deref(),
            Some("Open the cog on FSE-CORE, then Find WAN interfaces and add each WAN.")
        );
    }

    #[test]
    fn two_core_routers_name_the_first_by_name() {
        let routers = [
            router("Zeta", true, &["wan"]),
            router("Alpha", true, &["wan"]),
        ];
        let names: Vec<&str> = core_routers(&routers)
            .iter()
            .map(|r| r.name.as_str())
            .collect();
        assert_eq!(names, ["Alpha", "Zeta"]);
        assert!(
            setup_steps(&summary(), &routers)[1]
                .hint
                .as_deref()
                .unwrap()
                .contains("Alpha")
        );
    }

    #[test]
    fn a_disabled_router_does_not_count() {
        let steps = setup_steps(&summary(), &[router("Core", false, &["wan"])]);
        assert!(!steps[0].done);
    }

    #[test]
    fn one_router_can_be_core_and_distro() {
        let routers = [router("Edge", true, &["wan", "ppp"])];
        assert_eq!(core_routers(&routers).len(), 1);
        assert_eq!(distro_routers(&routers).len(), 1);
    }

    #[test]
    fn libreqos_is_done_when_the_output_target_is_known() {
        let mut s = summary();
        assert!(!setup_steps(&s, &[])[2].done);
        s.output_target = Some("v3_pair".into());
        assert!(setup_steps(&s, &[])[2].done);
    }

    #[test]
    fn the_libreqos_and_distro_hints_follow_the_first_open_step() {
        let mut s = summary();
        s.nodes = vec![node("wan-1", "wan", None, None)];
        let routers = [router("FSE-CORE", true, &["wan"])];
        assert_eq!(
            setup_steps(&s, &routers)[2].hint.as_deref(),
            Some("LibreQoS is not detected. Check libreqos.target in the LQoSync configuration.")
        );
        s.output_target = Some("v3_pair".into());
        assert_eq!(
            setup_steps(&s, &routers)[3].hint.as_deref(),
            Some(
                "Add a distro router: a router that serves subscribers with PPP, DHCP, or Hotspot."
            )
        );
        let routers = [
            router("FSE-CORE", true, &["wan"]),
            router("Access-01", true, &["dhcp"]),
        ];
        assert_eq!(
            setup_steps(&s, &routers)[4].hint.as_deref(),
            Some("Open the cog on Access-01 and discover its subscriber sources.")
        );
    }

    #[test]
    fn an_excluded_source_is_not_a_read_service() {
        let (mut s, routers) = complete();
        s.sources[0].excluded = true;
        assert!(!setup_steps(&s, &routers)[4].done);
    }

    #[test]
    fn a_complete_setup_has_no_hint() {
        let (s, routers) = complete();
        let steps = setup_steps(&s, &routers);
        assert!(
            steps.iter().all(|s| s.done && s.hint.is_none()),
            "{steps:?}"
        );
    }

    #[test]
    fn group_rows_list_the_groups_of_one_router() {
        let mut s = summary();
        s.sources = vec![
            source("src-ppp", "r1", "ppp", false),
            source("src-dhcp", "r2", "dhcp", false),
        ];
        s.factors = vec![factor("src-ppp", "0.5", "0.5", "capacity")];
        s.nodes = vec![
            node("Tier-50M", "group", Some("src-ppp"), None),
            node("Tier-25M", "group", Some("src-ppp"), Some(84)),
            node("Site-A", "group", Some("src-dhcp"), Some(3)),
            node("wan-1", "wan", None, None),
        ];
        let rows = group_rows(&s, "r1");
        assert_eq!(
            rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["Tier-25M", "Tier-50M"]
        );
        assert_eq!(rows[0].access, "PPPoE");
        assert_eq!(rows[0].source, "ppp r1");
        assert_eq!(rows[0].factor, "0.5 / 0.5");
        assert_eq!(rows[0].allocation, "capacity");
        assert_eq!((rows[0].members, rows[1].members), (Some(84), None));
    }

    #[test]
    fn a_source_without_its_own_factor_uses_the_topology_default() {
        let mut s = summary();
        s.sources = vec![source("src-hs", "r1", "hotspot", false)];
        s.factors = vec![factor("src-hs", "", "", "")];
        s.nodes = vec![node("hs-default", "group", Some("src-hs"), None)];
        let row = &group_rows(&s, "r1")[0];
        assert_eq!(
            (
                row.access.as_str(),
                row.factor.as_str(),
                row.allocation.as_str()
            ),
            ("Hotspot", "Topology default", "Topology default")
        );
        s.factors.clear();
        assert_eq!(group_rows(&s, "r1")[0].factor, "Topology default");
    }

    #[test]
    fn services_line_names_the_roles() {
        assert_eq!(
            services_line(&router("E", true, &["wan", "ppp", "dhcp"])),
            "Reads PPP · DHCP"
        );
        assert_eq!(
            services_line(&router("H", true, &["hotspot"])),
            "Reads Hotspot"
        );
        assert_eq!(
            services_line(&router("C", true, &["wan"])),
            "Reads no subscriber service"
        );
    }

    #[test]
    fn an_excluded_source_without_a_known_router_keeps_its_read_again() {
        let mut s = summary();
        let mut orphan = source("src-old", "gone", "ppp", true);
        orphan.router_id = None;
        s.sources = vec![
            orphan,
            source("src-lost", "id-Removed", "dhcp", true),
            source("src-ok", "id-Access-01", "ppp", true),
            source("src-read", "id-Access-01", "ppp", false),
        ];
        let routers = [router("Access-01", true, &["ppp"])];
        let ids: Vec<&str> = orphan_excluded(&s, &routers)
            .iter()
            .map(|x| x.id.as_str())
            .collect();
        assert_eq!(
            ids,
            ["src-lost", "src-old"],
            "by name; a known router's source is in its section"
        );
    }
}
