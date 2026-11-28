//! The text of the subscriber table cells (UX Phase 4A). The service sends the values; this
//! file only formats them. A missing value shows "—".
use web_contract::topology::SubscriberRow;

/// What the subscriber table shows. `None`: the panel is closed.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TableQuery {
    /// `ppp`, `dhcp`, or `hotspot`. `None`: all services (the search).
    pub kind: Option<String>,
    pub q: String,
    /// `online`, `offline`, or `fallback`; passed to the read as `state`.
    pub state: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cells {
    pub name: String,
    pub ip: String,
    pub profile: String,
    pub distro: String,
    pub wan: String,
    pub speed: String,
    pub live: String,
    pub state: String,
    pub schedule: String,
}

const NONE: &str = "—";

/// Download and upload in Mbps, or in Gbps when both are 1000 Mbps or more.
pub(crate) fn speed(v: Option<[f64; 2]>) -> String {
    match v {
        Some([d, u]) if d >= 1000.0 && u >= 1000.0 => format!(
            "{} / {} Gbps",
            crate::topology_model::trim(d / 1000.0),
            crate::topology_model::trim(u / 1000.0)
        ),
        _ => crate::topology_model::mbps(v),
    }
}

/// The live download in Mbps (Gbps from 1000 Mbps).
fn live(bps: Option<[u64; 2]>) -> String {
    match bps.map(|[d, _]| d as f64 / 1_000_000.0) {
        None => NONE.into(),
        Some(m) if m >= 1000.0 => format!("{} Gbps", crate::topology_model::trim(m / 1000.0)),
        Some(m) => format!("{} Mbps", crate::topology_model::trim(m)),
    }
}

/// The text of an empty table: no match for the filter, or no rows at all.
pub(crate) fn empty_text(q: &TableQuery, filter: &str) -> String {
    if !filter.is_empty() {
        format!("No subscriber matches \"{filter}\".")
    } else if q.state.as_deref() == Some("fallback") {
        "No subscribers in the fallback node.".into()
    } else {
        "No subscribers for this service.".into()
    }
}

pub(crate) fn cells(
    row: &SubscriberRow,
    node_name: &dyn Fn(&str) -> Option<String>,
    router_name: &dyn Fn(&str) -> Option<String>,
) -> Cells {
    let named = |id: Option<&String>, name: &dyn Fn(&str) -> Option<String>| {
        id.map_or(NONE.to_string(), |id| {
            name(id).unwrap_or_else(|| id.clone())
        })
    };
    let wan = named(row.wan.as_ref(), node_name);
    Cells {
        name: row.name.clone(),
        ip: if row.ips.is_empty() {
            NONE.into()
        } else {
            row.ips.join(", ")
        },
        profile: named(row.node.as_ref(), node_name),
        distro: named(row.router_id.as_ref(), router_name),
        wan: if row.wan.is_some() && row.pin == row.wan {
            format!("{wan} · pinned")
        } else {
            wan
        },
        speed: speed(row.max_mbps),
        live: live(row.live_bps),
        state: if row.state == "online" {
            "Online"
        } else {
            "Offline"
        }
        .into(),
        schedule: NONE.into(),
    }
}

/// One rate in Mbps, or in Gbps from 1000 Mbps.
fn one(mbps: f64) -> String {
    if mbps >= 1000.0 {
        format!("{} Gbps", crate::topology_model::trim(mbps / 1000.0))
    } else {
        format!("{} Mbps", crate::topology_model::trim(mbps))
    }
}

/// The lines of the subscriber card: label and text. A line without a value is left out.
pub(crate) fn card_lines(
    row: &SubscriberRow,
    node_name: &dyn Fn(&str) -> Option<String>,
    router_name: &dyn Fn(&str) -> Option<String>,
    plan_name: &dyn Fn(&str) -> Option<String>,
) -> Vec<(&'static str, String)> {
    let c = cells(row, node_name, router_name);
    let name = |id: &String| node_name(id).unwrap_or_else(|| id.clone());
    let mut lines = Vec::new();
    if let Some([d, u]) = row.max_mbps {
        lines.push(("Speed", format!("Download {} · Upload {}", one(d), one(u))));
    }
    if row.live_bps.is_some() {
        lines.push(("Live", c.live));
    }
    if let Some(w) = &row.wan {
        lines.push(("WAN", name(w)));
    }
    if let Some(p) = &row.pin {
        lines.push(("Pin", format!("Pinned to {}", name(p))));
    }
    if row.node.is_some() {
        lines.push(("Profile", c.profile));
    }
    if row.router_id.is_some() {
        lines.push(("Distro", c.distro));
    }
    lines.push((
        "Local plan",
        row.plan_id
            .as_ref()
            .map(|p| plan_name(p).unwrap_or_else(|| p.clone()))
            .unwrap_or_else(|| "Source rate (no local plan)".into()),
    ));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> SubscriberRow {
        SubscriberRow {
            id: "tm-sub-02".into(),
            name: "account-02".into(),
            kind: "ppp".into(),
            router_id: Some("r-a1".into()),
            ips: vec!["192.0.2.12".into()],
            macs: Vec::new(),
            node: Some("tm-node-ppp-north".into()),
            wan: Some("tm-node-wan-north".into()),
            pin: None,
            plan_id: Some("plan-100".into()),
            max_mbps: Some([100.0, 50.0]),
            state: "online".into(),
            fallback: false,
            live_bps: Some([12_300_000, 1_000_000]),
            speed: None,
            wan_reason: None,
        }
    }

    fn names(id: &str) -> Option<String> {
        match id {
            "tm-node-ppp-north" => Some("PPPoE access".into()),
            "tm-node-wan-north" => Some("WAN North".into()),
            "tm-node-wan-south" => Some("WAN South".into()),
            "r-a1" => Some("Access-01".into()),
            _ => None,
        }
    }

    #[test]
    fn cells_of_an_online_subscriber() {
        let c = cells(&row(), &names, &names);
        assert_eq!(c.name, "account-02");
        assert_eq!(c.ip, "192.0.2.12");
        assert_eq!(c.speed, "100 / 50 Mbps");
        assert_eq!(c.live, "12.3 Mbps");
        assert_eq!(c.state, "Online");
        assert_eq!(c.profile, "PPPoE access");
        assert_eq!(c.distro, "Access-01");
        assert_eq!(c.wan, "WAN North");
        assert_eq!(c.schedule, "—");
    }

    #[test]
    fn cells_of_an_offline_subscriber() {
        let r = SubscriberRow {
            ips: Vec::new(),
            node: None,
            wan: None,
            max_mbps: None,
            live_bps: None,
            state: "offline".into(),
            ..row()
        };
        let c = cells(&r, &names, &names);
        for (cell, text) in [
            ("ip", &c.ip),
            ("profile", &c.profile),
            ("wan", &c.wan),
            ("live", &c.live),
            ("speed", &c.speed),
        ] {
            assert_eq!(text, "—", "{cell}");
        }
        assert_eq!(c.state, "Offline");
    }

    #[test]
    fn a_pinned_wan_says_so() {
        let r = SubscriberRow {
            wan: Some("tm-node-wan-south".into()),
            pin: Some("tm-node-wan-south".into()),
            ..row()
        };
        assert_eq!(cells(&r, &names, &names).wan, "WAN South · pinned");
    }

    #[test]
    fn card_lines_of_a_pinned_subscriber() {
        let r = SubscriberRow {
            pin: Some("tm-node-wan-south".into()),
            ..row()
        };
        let plan = |id: &str| (id == "plan-100").then(|| "Access 100".to_string());
        let lines = card_lines(&r, &names, &names, &plan);
        let want: Vec<(&str, &str)> = vec![
            ("Speed", "Download 100 Mbps · Upload 50 Mbps"),
            ("Live", "12.3 Mbps"),
            ("WAN", "WAN North"),
            ("Pin", "Pinned to WAN South"),
            ("Profile", "PPPoE access"),
            ("Distro", "Access-01"),
            ("Local plan", "Access 100"),
        ];
        assert_eq!(
            lines
                .iter()
                .map(|(a, b)| (*a, b.as_str()))
                .collect::<Vec<_>>(),
            want
        );
    }

    #[test]
    fn card_lines_of_an_offline_subscriber_without_a_plan() {
        let r = SubscriberRow {
            ips: Vec::new(),
            node: None,
            wan: None,
            max_mbps: None,
            live_bps: None,
            plan_id: None,
            state: "offline".into(),
            ..row()
        };
        let lines = card_lines(&r, &names, &names, &|_| None);
        assert_eq!(
            lines
                .iter()
                .map(|(a, b)| (*a, b.as_str()))
                .collect::<Vec<_>>(),
            vec![
                ("Distro", "Access-01"),
                ("Local plan", "Source rate (no local plan)")
            ]
        );
    }

    #[test]
    fn the_empty_table_says_why() {
        let service = TableQuery {
            kind: Some("ppp".into()),
            ..Default::default()
        };
        assert_eq!(empty_text(&service, ""), "No subscribers for this service.");
        assert_eq!(
            empty_text(&service, "abc"),
            "No subscriber matches \"abc\"."
        );
        let fallback = TableQuery {
            state: Some("fallback".into()),
            ..Default::default()
        };
        assert_eq!(
            empty_text(&fallback, ""),
            "No subscribers in the fallback node."
        );
    }

    #[test]
    fn speeds_above_1000_mbps_use_gbps() {
        assert_eq!(speed(Some([2500.0, 1000.0])), "2.5 / 1 Gbps");
        assert_eq!(speed(Some([1000.0, 500.0])), "1000 / 500 Mbps");
    }
}
