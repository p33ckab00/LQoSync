//! Pure geometry and form rules of the Topology canvas, so native tests cover them.
use crate::canvas_layout::Tier;
use web_contract::topology::{BuilderEdit, Direction, DiscoveredRouter, Flow, Location, Node};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CanvasEditor {
    Node(String),
    AddRouter,
    Router(String),
    /// A WAN card that is not a node yet: router ID and interface.
    Wan(String, String),
    /// The source rules of a group card: router ID, source kind, and card title.
    Group(String, web_contract::source_studio::SourceKind, String),
}

impl CanvasEditor {
    pub(crate) fn node_id(&self) -> Option<&str> {
        match self {
            Self::Node(id) => Some(id),
            _ => None,
        }
    }
}

/// Form controls and editable ancestors consume their own camera gestures.
pub(crate) fn canvas_control(tag: &str, editable: bool) -> bool {
    editable
        || matches!(
            tag,
            "INPUT" | "SELECT" | "TEXTAREA" | "BUTTON" | "A" | "DIALOG"
        )
}

/// Place an editor at 100 percent zoom inside the free part of the viewport.
pub(crate) fn editor_camera(at: [f64; 2], viewport: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    let free_border = (viewport[1] - 120.0).max(0.0);
    let top = free_border.min(130.0);
    let bottom = (free_border - top).min(84.0);
    let size = [
        (viewport[0] - 32.0).clamp(1.0, 520.0),
        (viewport[1] - top - bottom).clamp(1.0, 720.0),
    ];
    ([(viewport[0] - size[0]) / 2.0 - at[0], top - at[1]], size)
}

/// The card width: the same as `sankey::CARD_W`.
pub(crate) const CARD_W: f64 = crate::sankey::CARD_W;
pub(crate) const CARD_H: f64 = 84.0;
pub(crate) const MARGIN: f64 = 48.0;
// Wasm-only modules (canvas, Studio preview) use these items; native tests do not.
/// The free border that "Fit view" keeps for the floating controls: top, right, bottom, left.
#[cfg_attr(test, allow(dead_code))]
pub(crate) const FIT_PAD: [f64; 4] = [130.0, 100.0, 120.0, 16.0];
/// The room above the Sankey for the column headers.
#[cfg_attr(test, allow(dead_code))]
pub(crate) const SANKEY_TOP: f64 = 56.0;
/// The canvas is never smaller than this, so there is room to drag a card outward.
const MIN_SURFACE: (f64, f64) = (1600.0, 1000.0);
// Wasm-only modules (canvas, Studio preview) use this item; native tests do not.
#[cfg_attr(test, allow(dead_code))]
pub(crate) const SIZE: [f64; 2] = [CARD_W, CARD_H];

/// The card ID of a default-route WAN interface that has no WAN node yet.
pub(crate) fn candidate_id(router_id: &str, interface: &str) -> String {
    format!("candidate:{router_id}:{interface}")
}

/// The nodes that the canvas shows. An inactive group is hidden; its settings stay.
pub(crate) fn visible(nodes: &[Node]) -> Vec<Node> {
    nodes.iter().filter(|n| n.active).cloned().collect()
}

/// The card of a node: the service merge key, else the node ID (a view without card IDs).
pub(crate) fn card_of(n: &Node) -> &str {
    if n.card_id.is_empty() {
        &n.id
    } else {
        &n.card_id
    }
}

/// One canvas card: the nodes (instances) that share one card ID, in view order. The canvas
/// never shows the instances; `node` is the first one, with the members of all of them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Card {
    pub id: String,
    pub nodes: Vec<String>,
    pub kind: &'static str,
    pub name: String,
    pub members: Option<u64>,
    pub node: Node,
}

/// One card for each card ID, in the order of the first instance.
pub(crate) fn cards(nodes: &[Node]) -> Vec<Card> {
    let mut out: Vec<Card> = Vec::new();
    for n in nodes {
        match out.iter_mut().find(|c| c.id == card_of(n)) {
            Some(c) => {
                c.nodes.push(n.id.clone());
                c.members = match (c.members, n.members) {
                    (Some(a), Some(b)) => Some(a + b),
                    (a, b) => a.or(b),
                };
                c.node.members = c.members;
                for (total, part) in [
                    (&mut c.node.exported_mbps, n.exported_mbps),
                    (&mut c.node.calculated_mbps, n.calculated_mbps),
                ] {
                    *total = match (*total, part) {
                        (Some(a), Some(b)) => Some([a[0] + b[0], a[1] + b[1]]),
                        (a, b) => a.or(b),
                    };
                }
            }
            None => out.push(Card {
                id: card_of(n).to_string(),
                nodes: vec![n.id.clone()],
                kind: card_kind(n),
                name: n.name.clone(),
                members: n.members,
                node: n.clone(),
            }),
        }
    }
    out
}

// Wasm-only modules (canvas, Studio preview) use this item; native tests do not.
#[cfg_attr(test, allow(dead_code))]
/// The shared tier of a saved or candidate card.
pub(crate) fn node_tier(n: &Node) -> Tier {
    match (n.kind.as_str(), n.router_id.is_some()) {
        ("wan", _) => Tier::Wan,
        (_, true) => Tier::Router,
        ("group", _) => Tier::Group,
        _ => Tier::Other,
    }
}

/// The edits of a card form for every node of the card. With one node the edits stay. With
/// several, a capacity is the card total (`card.capacity`), and a name, a location, a router, or
/// the tree exclusion goes to each node.
pub(crate) fn card_edits(card: &Card, edits: Vec<BuilderEdit>) -> Vec<BuilderEdit> {
    if card.nodes.len() < 2 {
        return edits;
    }
    let mut out = Vec::new();
    for edit in edits {
        match edit {
            BuilderEdit::NodeUpdate { name, capacity, .. } => {
                if let Some(capacity) = capacity {
                    out.push(BuilderEdit::CardCapacity {
                        card_id: card.id.clone(),
                        capacity,
                    });
                }
                if name.is_some() {
                    out.extend(card.nodes.iter().map(|id| BuilderEdit::NodeUpdate {
                        node_id: id.clone(),
                        name: name.clone(),
                        capacity: None,
                    }));
                }
            }
            BuilderEdit::NodeLocation {
                geo_type, location, ..
            } => out.extend(card.nodes.iter().map(|id| BuilderEdit::NodeLocation {
                node_id: id.clone(),
                geo_type,
                location: location.clone(),
            })),
            BuilderEdit::NodeRouter { router_id, .. } => {
                out.extend(card.nodes.iter().map(|id| BuilderEdit::NodeRouter {
                    node_id: id.clone(),
                    router_id: router_id.clone(),
                }))
            }
            BuilderEdit::NodeTreeExclude { excluded, .. } => {
                out.extend(card.nodes.iter().map(|id| BuilderEdit::NodeTreeExclude {
                    node_id: id.clone(),
                    excluded,
                }))
            }
            other => out.push(other),
        }
    }
    out
}

// Wasm-only modules (canvas, Studio preview) use this item; native tests do not.
#[cfg_attr(test, allow(dead_code))]
/// The out port (`out`) or the in port of a card at `p` in a direction.
pub(crate) fn port(p: [f64; 2], direction: Direction, out: bool) -> [f64; 2] {
    let side = match (direction, out) {
        (Direction::TopDown, true) | (Direction::BottomUp, false) => [CARD_W / 2.0, CARD_H],
        (Direction::TopDown, false) | (Direction::BottomUp, true) => [CARD_W / 2.0, 0.0],
        (Direction::LeftRight, true) | (Direction::RightLeft, false) => [CARD_W, CARD_H / 2.0],
        (Direction::LeftRight, false) | (Direction::RightLeft, true) => [0.0, CARD_H / 2.0],
    };
    [p[0] + side[0], p[1] + side[1]]
}

/// One line for each pair of cards with a parent link, in node order. The count comes from the
/// view flows; a flow that the reply limit cut counts 0, but its line stays.
pub(crate) fn lines(nodes: &[Node], flows: &[Flow]) -> Vec<Flow> {
    let mut out: Vec<Flow> = Vec::new();
    for n in nodes {
        let Some(p) = nodes
            .iter()
            .find(|p| Some(p.id.as_str()) == n.parent.as_deref())
        else {
            continue;
        };
        let (from, to) = (card_of(p), card_of(n));
        if out.iter().any(|f| f.from == from && f.to == to) {
            continue;
        }
        let subscribers = flows
            .iter()
            .find(|f| f.from == from && f.to == to)
            .map_or(0, |f| f.subscribers);
        out.push(Flow {
            from: from.into(),
            to: to.into(),
            subscribers,
        });
    }
    out
}

/// The parent node and child node of the line from card `from` to card `to`.
pub(crate) fn link_of(nodes: &[Node], from: &str, to: &str) -> Option<(String, String)> {
    nodes.iter().filter(|n| card_of(n) == to).find_map(|n| {
        let p = nodes
            .iter()
            .find(|p| Some(p.id.as_str()) == n.parent.as_deref())?;
        (card_of(p) == from).then(|| (p.id.clone(), n.id.clone()))
    })
}

/// False for the line between a group and its own router card: the router branch keeps its
/// groups.
pub(crate) fn removable(nodes: &[Node], parent: &str, child: &str) -> bool {
    let find = |id: &str| nodes.iter().find(|n| n.id == id);
    match (find(parent), find(child)) {
        (Some(p), Some(c)) => !(c.kind == "group" && p.kind != "wan" && p.router_id.is_some()),
        _ => false,
    }
}

/// The text of a card with a WAN above it while the routing list writer is off.
pub(crate) const ROUTING_WARNING: &str = "MikroTik routing does not follow yet (writer off)";

/// One card for each default-route WAN interface without a WAN node:
/// card ID, router ID, router name, and interface.
pub(crate) fn candidate_cards(
    routers: &[DiscoveredRouter],
) -> Vec<(String, String, String, String)> {
    routers
        .iter()
        .flat_map(|r| {
            r.candidates.iter().map(|c| {
                (
                    candidate_id(&r.router_id, &c.name),
                    r.router_id.clone(),
                    r.name.clone(),
                    c.name.clone(),
                )
            })
        })
        .collect()
}

/// The kind of a card in one short word.
pub(crate) fn card_kind(n: &Node) -> &'static str {
    match (n.kind.as_str(), n.router_id.is_some()) {
        ("wan", _) => "WAN",
        ("group", _) => "Group",
        (_, true) => "Router",
        _ => "Node",
    }
}

/// A card that can be a parent: a WAN, a router card, or a Site/AP card. A subscriber group
/// has no child cards.
pub(crate) fn can_parent(n: &Node) -> bool {
    n.kind == "wan" || n.kind == "intermediate"
}

/// The edit for a connector that the operator drags from `from` and drops on `target`: `from`
/// becomes the parent of `target`. A WAN gives a second parent through an instance. A group
/// below a router card takes its WANs from the card, so a WAN drop goes on the card.
pub(crate) fn drop_edit(
    nodes: &[Node],
    from: &str,
    target: &str,
) -> Result<BuilderEdit, &'static str> {
    let find = |id: &str| nodes.iter().find(|n| n.id == id);
    // `from` and `target` are card IDs: the edit goes on the first instance of each card.
    let first = |card: &str| {
        nodes
            .iter()
            .find(|n| card_of(n) == card)
            .or_else(|| find(card))
    };
    let t = first(target).ok_or("The card is not on the canvas.")?;
    let f = first(from).ok_or("The card is not on the canvas.")?;
    let instances: Vec<&Node> = nodes.iter().filter(|n| card_of(n) == card_of(t)).collect();
    let from = f.id.as_str();
    if !can_parent(f) {
        return Err("A subscriber group has no child cards.");
    }
    if t.kind == "wan" {
        return Err("A WAN card is always on top. Connect it to a router, Site, or group card.");
    }
    if t.id == f.id {
        return Err("A card cannot be its own parent.");
    }
    if f.kind != "wan" {
        // The target must not be above the parent card: that would make a loop.
        let mut up = f.parent.as_deref();
        while let Some(id) = up {
            if id == t.id {
                return Err("This would make a loop.");
            }
            up = find(id).and_then(|n| n.parent.as_deref());
        }
        if t.parent.as_deref() == Some(from) {
            return Err("This card is already a child of that card.");
        }
        if instances.len() > 1 {
            return Err("This card has several WAN links. Remove all but one first.");
        }
        return Ok(BuilderEdit::NodeMove {
            node_id: t.id.clone(),
            parent: Some(from.to_string()),
        });
    }
    let wan = from;
    if instances.iter().any(|i| i.parent.as_deref() == Some(wan)) {
        return Err("This WAN is already a parent of the card.");
    }
    if t.parent
        .as_deref()
        .and_then(find)
        .is_some_and(|p| p.router_id.is_some())
    {
        return Err("Connect the WAN to the router card.");
    }
    let wan = Some(wan.to_string());
    match (&t.parent, &t.source_id) {
        (None, _) => Ok(BuilderEdit::NodeMove {
            node_id: t.id.clone(),
            parent: wan,
        }),
        (Some(_), _) if t.router_id.is_some() => Ok(BuilderEdit::NodeInstanceAdd {
            node_id: t.id.clone(),
            parent: wan,
        }),
        (Some(_), Some(source)) => Ok(BuilderEdit::InstanceAdd {
            source_id: source.clone(),
            parent: wan,
            name: None,
        }),
        (Some(_), None) => Err("This card has one parent. Change it in its settings."),
    }
}

/// True when a WAN is above `id` and the routing list writer is off: shaping follows the canvas,
/// but MikroTik routing does not.
pub(crate) fn routing_warning(nodes: &[Node], id: &str, writer_off: bool) -> bool {
    writer_off
        && nodes
            .iter()
            .any(|w| w.kind == "wan" && w.id != id && is_below(nodes, id, &w.id))
}

/// The unscaled canvas size: every card plus a margin, never below the minimum.
pub(crate) fn surface(points: &[(String, [f64; 2])]) -> (f64, f64) {
    points.iter().fold(MIN_SURFACE, |(w, h), (_, p)| {
        (
            w.max(p[0] + CARD_W + 4.0 * MARGIN),
            h.max(p[1] + CARD_H + 4.0 * MARGIN),
        )
    })
}

/// The location of the Location form. Both fields empty: no location.
/// A paste fills both fields; otherwise both fields must be present.
pub(crate) fn location_draft(latitude: &str, longitude: &str) -> Result<Option<Location>, String> {
    let (lat, lon) = (latitude.trim(), longitude.trim());
    match (lat.is_empty(), lon.is_empty()) {
        (true, true) => Ok(None),
        (false, false) => {
            let location = Location {
                latitude: lat.into(),
                longitude: lon.into(),
            };
            location.validate()?;
            Ok(Some(location))
        }
        _ => Err("Enter both latitude and longitude, or clear both.".into()),
    }
}

/// True when `candidate` sits below `ancestor`. A parent cycle cannot loop.
pub(crate) fn is_below(nodes: &[Node], candidate: &str, ancestor: &str) -> bool {
    let parent = |id: &str| nodes.iter().find(|n| n.id == id)?.parent.clone();
    let mut at = parent(candidate);
    for _ in 0..nodes.len() {
        match at {
            Some(p) if p == ancestor => return true,
            Some(p) => at = parent(&p),
            None => return false,
        }
    }
    false
}

/// A Google Maps paste into either field: `latitude, longitude`. `None` when it is one value.
pub(crate) fn split_paste(text: &str) -> Option<Result<Location, String>> {
    text.contains(',').then(|| Location::parse_pair(text))
}

/// The color tone of a WAN stream: its index in the WAN list (five tones), or `unknown`.
pub(crate) fn wan_tone(wans: &[String], wan: Option<&str>) -> String {
    match wan.and_then(|w| wans.iter().position(|x| x == w)) {
        Some(i) => (i % 5).to_string(),
        None => "unknown".to_string(),
    }
}

/// The Sankey value of a card or stream as text: its configured capacity, or its subscribers.
pub(crate) fn value_text(value: Option<f64>, metric: crate::sankey::Metric) -> String {
    use crate::sankey::Metric;
    match (value, metric) {
        (None, _) => "No data".into(),
        (Some(v), Metric::Capacity) if v <= 0.0 => "No capacity".into(),
        (Some(v), Metric::Capacity) if v < 10.0 => format!("{v:.1} Mbps"),
        (Some(v), Metric::Capacity) => format!("{v:.0} Mbps"),
        (Some(v), Metric::Subscribers) => format!("{v:.0} sub{}", if v == 1.0 { "" } else { "s" }),
    }
}

/// The lines of a WAN card, most important first: the configured capacity of the WAN, the
/// capacity that its children get (the ribbon width), that share in percent, and the live
/// download. The rest of the configured capacity is configuration headroom, not free bandwidth,
/// so the card does not show it.
pub(crate) fn wan_card_lines(
    configured: Option<f64>,
    allocated: f64,
    live: Option<f64>,
) -> (String, String, Option<String>, Option<String>) {
    let primary = match configured {
        Some(c) if c > 0.0 => format!("{c:.0} Mbps"),
        _ => "No capacity".to_string(),
    };
    let percent = configured
        .filter(|c| *c > 0.0)
        .map(|c| format!("{:.0}% allocated", allocated / c * 100.0));
    (
        primary,
        format!("{allocated:.0} Mbps allocated"),
        percent,
        live_text(live, None),
    )
}

/// The live download of a card or stream as text, with the name of its source when known.
pub(crate) fn live_text(live: Option<f64>, source: Option<&str>) -> Option<String> {
    live.map(|v| match source {
        Some(s) => format!("{v:.0} Mbps live · {}", source_text(s)),
        None => format!("{v:.0} Mbps live"),
    })
}

/// The name of a live rate source for the operator.
pub(crate) fn source_text(source: &str) -> &'static str {
    if source == web_contract::topology::SOURCE_MIKROTIK {
        "MikroTik interface counter"
    } else {
        "LibreQoS"
    }
}

/// The live chip: text, state (`ok`, `warn`, `muted`), and the reason in its tooltip.
pub(crate) fn live_chip(
    t: Option<&web_contract::topology::TopologyThroughput>,
    now: u64,
) -> (String, &'static str, String) {
    match t {
        Some(t) if !t.stale && t.complete => (
            format!("Live · {}s ago", now.saturating_sub(t.updated)),
            "ok",
            if t.wan_stale {
                "Inner band: live download from LibreQoS. The MikroTik WAN rates are stale: WAN and Core cards show LibreQoS sums."
            } else {
                "Inner band: live download from LibreQoS. WAN and Core cards: MikroTik interface counters."
            }
            .into(),
        ),
        Some(t) if t.stale && !t.wan_stale => (
            "WAN live only".into(),
            "warn",
            format!(
                "LibreQoS rates are stale: {}",
                t.reason.as_deref().unwrap_or("no LibreQoS sample")
            ),
        ),
        Some(t) if !t.stale => (
            "Partial".into(),
            "warn",
            if t.unmapped_hosts > 0 {
                format!(
                    "{} hosts have no subscriber. Their rates are in no ribbon.",
                    t.unmapped_hosts
                )
            } else {
                "The host sample or the placement is incomplete.".into()
            },
        ),
        _ => (
            "No live traffic".into(),
            "muted",
            t.and_then(|t| t.reason.clone())
                .unwrap_or_else(|| "No host sample. The inner live band is off.".into()),
        ),
    }
}

/// The name of a stream without a WAN. Subscriber counts carry no WAN split.
pub(crate) fn unknown_stream(metric: crate::sankey::Metric) -> &'static str {
    match metric {
        crate::sankey::Metric::Subscribers => "All WANs",
        crate::sankey::Metric::Capacity => "WAN unknown",
    }
}

/// The name of a service tier card (`tier:<access>`), else `None`.
pub(crate) fn tier_name(id: &str) -> Option<&'static str> {
    match id {
        "tier:ppp" => Some("PPPoE"),
        "tier:dhcp" => Some("IPoE / DHCP"),
        "tier:hotspot" => Some("Hotspot"),
        _ => None,
    }
}

/// The configuration part that only the canvas knows: its edit queue and open editors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfigState {
    Clean,
    Draft,
    Saving,
    Invalid,
}

/// What happened to the canvas edits, for `config_after`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfigEvent {
    /// A new edit joins the queue.
    Queued,
    /// The queue sends an edit.
    Saving,
    Saved,
    /// The service refused the edit, or the request failed.
    Refused,
    /// The view has no policy revision yet: nothing was sent.
    NoPolicy,
    EditorClosed,
}

/// The next configuration state. A refusal lasts until the next edit or until its editor closes.
pub(crate) fn config_after(state: ConfigState, event: ConfigEvent) -> ConfigState {
    match (state, event) {
        (_, ConfigEvent::Saving) => ConfigState::Saving,
        (_, ConfigEvent::Saved) => ConfigState::Clean,
        (_, ConfigEvent::Refused | ConfigEvent::NoPolicy) => ConfigState::Invalid,
        (ConfigState::Invalid, ConfigEvent::Queued | ConfigEvent::EditorClosed) => {
            ConfigState::Clean
        }
        (s, _) => s,
    }
}

/// The three independent status parts (UX design 7.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StatusParts {
    /// `Clean`, `Draft`, `Saving`, `Invalid`, or `Committed`.
    pub configuration: &'static str,
    pub output: String,
    /// `Healthy`, `Degraded`, `Stale`, or `Unknown`.
    pub runtime: &'static str,
    pub runtime_warning: Option<String>,
}

const FAILED_PHASES: [&str; 4] = [
    "write_failed",
    "apply_failed",
    "verify_timeout",
    "interrupted",
];
const RUNNING_PHASES: [&str; 3] = ["intent", "pending", "import_confirmed"];

fn phase(s: &web_contract::topology::TopologySummary) -> Option<&str> {
    s.publication.as_ref().map(|p| p.phase.as_str())
}

fn applied_revision(s: &web_contract::topology::TopologySummary) -> Option<&str> {
    s.publication
        .as_ref()
        .filter(|p| p.phase == "applied")
        .and_then(|p| p.policy_revision.as_deref())
}

/// (shaping write failed, routing list write failed).
fn failures(s: &web_contract::topology::TopologySummary) -> (bool, bool) {
    let shaping = s
        .publication
        .as_ref()
        .is_some_and(|p| p.failed || FAILED_PHASES.contains(&p.phase.as_str()));
    let lists = s.wan_lists.as_ref().is_some_and(|l| l.state == "failed");
    (shaping, lists)
}

/// "12s ago", "4 min ago", or "3 h ago".
pub(crate) fn age_text(seconds: u64) -> String {
    match seconds {
        s if s < 60 => format!("{s}s ago"),
        s if s < 3600 => format!("{} min ago", s / 60),
        s => format!("{} h ago", s / 3600),
    }
}

/// The bottom padding of a fit with a panel of `below` px over the bottom of a `view` px view.
/// Without 120 px left for the cards, the fit ignores the panel: a tiny fit helps nobody.
pub(crate) fn fit_room(view: f64, top: f64, bottom: f64, below: f64) -> f64 {
    if view - top - below >= 120.0 {
        bottom.max(below)
    } else {
        bottom
    }
}

/// One group of exceptions in the status details (UX Phase 4A).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Exception {
    /// WAN names with the health state `unavailable`.
    WanDown(Vec<String>),
    /// Routers whose last read failed or did not reach them.
    ReadFailed(Vec<String>),
    /// Subscribers in the fallback node.
    Fallback(u64),
}

pub(crate) fn exceptions(s: &web_contract::topology::TopologySummary) -> Vec<Exception> {
    let down: Vec<String> = s
        .nodes
        .iter()
        .filter(|n| n.kind == "wan")
        .filter(|n| {
            n.wan_health
                .as_ref()
                .is_some_and(|h| h.state == "unavailable")
        })
        .map(|n| n.name.clone())
        .collect();
    let failed: Vec<String> = s
        .collection
        .iter()
        .filter(|r| matches!(r.state.as_str(), "failed" | "unreachable"))
        .map(|r| r.name.clone())
        .collect();
    let mut out = Vec::new();
    if !down.is_empty() {
        out.push(Exception::WanDown(down));
    }
    if !failed.is_empty() {
        out.push(Exception::ReadFailed(failed));
    }
    if s.subscribers_fallback > 0 {
        out.push(Exception::Fallback(s.subscribers_fallback));
    }
    out
}

pub(crate) fn status_parts(
    s: &web_contract::topology::TopologySummary,
    config: ConfigState,
    now: u64,
) -> StatusParts {
    let publishing = s.writer == "topology" && s.mode == "apply";
    let waiting = publishing
        && s.registry_revision.is_some()
        && s.registry_revision.as_deref() != applied_revision(s);
    let configuration = match config {
        ConfigState::Invalid => "Invalid",
        ConfigState::Saving => "Saving",
        ConfigState::Draft => "Draft",
        ConfigState::Clean if waiting => "Committed",
        ConfigState::Clean => "Clean",
    };
    let (shaping_failed, lists_failed) = failures(s);
    let output = if shaping_failed || lists_failed {
        "Failed".to_string()
    } else if s.writer == "legacy" {
        "Not publishing (legacy writer)".into()
    } else if s.writer != "topology" {
        "Not publishing (writer unknown)".into()
    } else if s.mode != "apply" {
        format!("Not publishing ({} mode)", s.mode)
    } else if phase(s).is_some_and(|p| RUNNING_PHASES.contains(&p)) {
        "Applying".into()
    } else if s.publication.is_some() && waiting {
        "Queued".into()
    } else if applied_revision(s).is_some() {
        "Applied".into()
    } else {
        "No write yet".into()
    };
    let stale = now > s.updated.saturating_add(s.fresh_for);
    let wan_state = |state: &str| -> Vec<&str> {
        s.nodes
            .iter()
            .filter(|n| n.kind == "wan")
            .filter(|n| n.wan_health.as_ref().is_some_and(|h| h.state == state))
            .map(|n| n.name.as_str())
            .collect()
    };
    let down = wan_state("unavailable");
    let degraded = wan_state("degraded");
    let router_failed = s
        .collection
        .iter()
        .any(|r| matches!(r.state.as_str(), "failed" | "unreachable"));
    let runtime = if stale {
        "Stale"
    } else if !down.is_empty() || !degraded.is_empty() || router_failed {
        "Degraded"
    } else if s.observed.is_none() {
        "Unknown"
    } else {
        "Healthy"
    };
    let runtime_warning = match (down.as_slice(), degraded.first()) {
        ([one], _) => Some(format!("{one} down")),
        ([_, _, ..], _) => Some(format!("{} WANs down", down.len())),
        ([], Some(name)) => Some(format!("{name} degraded")),
        ([], None) if router_failed => Some("router read failed".into()),
        ([], None) if stale => Some("view stale".into()),
        _ => None,
    };
    StatusParts {
        configuration,
        output,
        runtime,
        runtime_warning,
    }
}

/// The header chip: text and `data-state`. First match wins (UX design 7.4).
pub(crate) fn status_chip(
    s: &web_contract::topology::TopologySummary,
    parts: &StatusParts,
    now: u64,
) -> (String, &'static str) {
    match failures(s) {
        (true, true) => return ("Failed · shaping write and routing lists".into(), "bad"),
        (true, false) => return ("Failed · shaping write".into(), "bad"),
        (false, true) => return ("Failed · routing lists".into(), "bad"),
        (false, false) => {}
    }
    if s.writer == "legacy" {
        return ("Not publishing · legacy writer".into(), "warn");
    }
    if s.writer != "topology" {
        return ("Not publishing · writer unknown".into(), "warn");
    }
    if s.mode != "apply" {
        return (format!("Not publishing · {} mode", s.mode), "warn");
    }
    if phase(s).is_some_and(|p| RUNNING_PHASES.contains(&p)) {
        let revision = s
            .publication
            .as_ref()
            .and_then(|p| p.policy_revision.as_deref());
        return (
            revision.map_or("Applying".into(), |r| format!("Applying · rev {r}")),
            "warn",
        );
    }
    match parts.configuration {
        "Draft" => return ("Draft changes".into(), "warn"),
        "Saving" => return ("Saving…".into(), "warn"),
        "Invalid" => return ("Not saved".into(), "bad"),
        _ => {}
    }
    let Some(revision) = applied_revision(s) else {
        return ("No write yet".into(), "muted");
    };
    let updated = s.publication.as_ref().map_or(now, |p| p.updated);
    let mut text = format!("Applied · rev {revision}");
    if let Some(target) = &s.output_target {
        text.push_str(&format!(" · {target}"));
    }
    text.push_str(&format!(" · {}", age_text(now.saturating_sub(updated))));
    match &parts.runtime_warning {
        Some(w) => (format!("{text} · {w}"), "warn"),
        None => (text, "ok"),
    }
}

fn plural(n: u64, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// True for a WAN that placement does not use: the card has the disabled look (UX Phase 5).
pub(crate) fn wan_is_down(h: &web_contract::topology::WanHealthView) -> bool {
    matches!(
        h.state.as_str(),
        "unavailable" | "recovering" | "waiting_for_rebalance"
    )
}

/// The WAN state on its card. `clock` gives the local time of a Unix time.
pub(crate) fn wan_state_text(
    h: &web_contract::topology::WanHealthView,
    clock: &dyn Fn(u64) -> String,
) -> String {
    match h.state.as_str() {
        "up" => h
            .quality_percent
            .map_or("Up".into(), |q| format!("Up, {q}%")),
        "degraded" => "Degraded".into(),
        "unavailable" => h
            .down_since
            .map_or("Down".into(), |t| format!("Down since {}", clock(t))),
        "recovering" => "Recovering".into(),
        "waiting_for_rebalance" => "Waiting for Rebalance".into(),
        _ => "No probe data".into(),
    }
}

/// The status line of the WANs that are down, with the moved subscribers.
pub(crate) fn down_line(
    s: &web_contract::topology::TopologySummary,
    clock: &dyn Fn(u64) -> String,
) -> Option<String> {
    let down: Vec<(&str, &web_contract::topology::WanHealthView)> = s
        .nodes
        .iter()
        .filter(|n| n.kind == "wan")
        .filter_map(|n| Some((n.name.as_str(), n.wan_health.as_ref()?)))
        // Recovering and waiting WANs are still not used: their subscribers stay moved.
        .filter(|(_, h)| wan_is_down(h))
        .collect();
    let moved: u64 = down.iter().map(|(_, h)| h.moved).sum();
    let tail = if s.writer == "legacy" {
        " · not moved (legacy writer)".to_string()
    } else {
        format!(" · {} moved", plural(moved, "subscriber"))
    };
    match down.as_slice() {
        [] => None,
        [(name, h)] => Some(format!(
            "{name} {}{}{tail}",
            match h.state.as_str() {
                "recovering" => "recovering",
                "waiting_for_rebalance" => "waiting for Rebalance",
                _ => "down",
            },
            h.down_since
                .map(|t| format!(" since {}", clock(t)))
                .unwrap_or_default()
        )),
        many => Some(format!("{} WANs down{tail}", many.len())),
    }
}

/// The confirm text of the Rebalance icon.
pub(crate) fn rebalance_prompt(c: &web_contract::topology::RebalanceCheck) -> String {
    if c.moves == 0 && c.waiting {
        return "Return subscribers to the recovered WANs?".into();
    }
    format!("Move {}?", plural(c.moves, "subscriber"))
}

/// True when the second click of the icon has something to do: a move, or a WAN that waits.
pub(crate) fn rebalance_runs(c: &web_contract::topology::RebalanceCheck) -> bool {
    c.moves > 0 || c.waiting
}

/// The status line after a Rebalance: at most three WAN pairs, then the count of the others.
pub(crate) fn rebalance_result(c: &web_contract::topology::RebalanceCheck) -> String {
    if c.pairs.is_empty() {
        return "Balanced".into();
    }
    let shown: Vec<String> = c
        .pairs
        .iter()
        .take(3)
        .map(|(from, to, n)| format!("{} {from} → {to}", plural(*n, "subscriber")))
        .collect();
    let rest = c.pairs.len().saturating_sub(3);
    let more = if rest > 0 {
        format!(" and {rest} more")
    } else {
        String::new()
    };
    format!("Rebalanced · {}{more}", shown.join(", "))
}

/// A notice when the canvas shows a snapshot from before a restart or of an older revision.
pub(crate) fn observed_notice(
    s: &web_contract::topology::TopologySummary,
    now: u64,
) -> Option<String> {
    let o = s.observed.as_ref()?;
    let mut parts = Vec::new();
    if o.restored {
        parts.push(format!(
            "Last observed {}, before the service restart. Refresh observations for current data.",
            age_text(now.saturating_sub(o.collected_at))
        ));
    }
    if o.stale {
        parts.push(
            "The saved configuration is newer than this snapshot. Refresh observations to see it."
                .to_string(),
        );
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use web_contract::topology::{Capacity, Flow, WanCandidate};

    fn node(id: &str, parent: Option<&str>, position: Option<[f64; 2]>) -> Node {
        Node {
            id: id.into(),
            name: id.into(),
            parent: parent.map(str::to_owned),
            kind: "group".into(),
            source_id: None,
            capacity: Capacity::Automatic,
            alias: false,
            calculated_mbps: None,
            exported_mbps: None,
            members: None,
            geo: None,
            position,
            router_id: None,
            auto_members: None,
            wan_health: None,
            address_list: None,
            routed: None,
            active: true,
            card_id: String::new(),
            tree_excluded: false,
        }
    }

    fn kind(mut n: Node, kind: &str) -> Node {
        n.kind = kind.into();
        n
    }

    fn router(mut n: Node) -> Node {
        n.kind = "intermediate".into();
        n.router_id = Some("hub-1".into());
        n
    }

    fn sourced(mut n: Node) -> Node {
        n.source_id = Some(format!("src-{}", n.id));
        n
    }

    fn candidates() -> Vec<DiscoveredRouter> {
        vec![DiscoveredRouter {
            router_id: "core".into(),
            name: "Core".into(),
            state: "ok".into(),
            error: None,
            candidates: vec![WanCandidate {
                name: "pppoe-out2".into(),
                kind: "pppoe-out".into(),
                running: true,
                disabled: false,
                suggested: true,
                used_by: vec![],
                default_route: true,
            }],
        }]
    }

    #[test]
    fn inactive_nodes_are_hidden() {
        let mut gone = node("g2", None, None);
        gone.active = false;
        let shown = visible(&[node("g1", None, None), gone]);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].id, "g1");
    }

    #[test]
    fn each_candidate_interface_is_one_card_and_wires_join_cards() {
        let cards = candidate_cards(&candidates());
        assert_eq!(
            cards,
            [(
                candidate_id("core", "pppoe-out2"),
                "core".to_string(),
                "Core".to_string(),
                "pppoe-out2".to_string()
            )]
        );
        assert!(ROUTING_WARNING.contains("writer off"));
    }

    #[test]
    fn the_drop_on_a_group_below_a_router_is_disabled() {
        let nodes = [
            kind(node("wan1", None, None), "wan"),
            kind(node("wan2", None, None), "wan"),
            router(node("r1", Some("wan1"), None)),
            sourced(node("g1", Some("r1"), None)),
            sourced(node("g2", Some("wan1"), None)),
            node("g3", None, None),
        ];
        assert_eq!(
            drop_edit(&nodes, "wan2", "g1"),
            Err("Connect the WAN to the router card.")
        );
        assert_eq!(
            drop_edit(&nodes, "wan2", "r1"),
            Ok(BuilderEdit::NodeInstanceAdd {
                node_id: "r1".into(),
                parent: Some("wan2".into())
            })
        );
        assert_eq!(
            drop_edit(&nodes, "wan2", "g2"),
            Ok(BuilderEdit::InstanceAdd {
                source_id: "src-g2".into(),
                parent: Some("wan2".into()),
                name: None
            })
        );
        assert_eq!(
            drop_edit(&nodes, "wan2", "g3"),
            Ok(BuilderEdit::NodeMove {
                node_id: "g3".into(),
                parent: Some("wan2".into())
            })
        );
        assert!(drop_edit(&nodes, "wan1", "g2").is_err());
        assert!(drop_edit(&nodes, "wan1", "wan2").is_err());
    }

    /// WAN1 and WAN2 above copies r1 and r2 of router hub-1, with one group instance below each.
    fn merged() -> Vec<Node> {
        let card = |mut n: Node, c: &str| {
            n.card_id = c.into();
            n
        };
        let group = |id: &str, parent: &str, members: u64| {
            let mut n = card(node(id, Some(parent), None), "source:S");
            n.source_id = Some("S".into());
            n.members = Some(members);
            n.exported_mbps = Some(if members == 3 {
                [10.0, 5.0]
            } else {
                [20.0, 10.0]
            });
            n
        };
        vec![
            card(kind(node("wan1", None, None), "wan"), "wan1"),
            card(kind(node("wan2", None, None), "wan"), "wan2"),
            card(router(node("r1", Some("wan1"), None)), "router:hub-1"),
            card(router(node("r2", Some("wan2"), None)), "router:hub-1"),
            group("g1", "r1", 3),
            group("g2", "r2", 4),
        ]
    }

    #[test]
    fn one_card_for_each_card_id() {
        let nodes = merged();
        let c = cards(&nodes);
        let ids: Vec<&str> = c.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["wan1", "wan2", "router:hub-1", "source:S"]);
        assert_eq!(c[2].nodes, ["r1", "r2"]);
        assert_eq!((c[3].kind, c[3].members), ("Group", Some(7)));
        assert_eq!(
            c[3].node.exported_mbps,
            Some([30.0, 15.0]),
            "the rate of the card is the total"
        );
        // A drop goes on the card: WAN1 is already a parent of the router card.
        assert_eq!(
            drop_edit(&nodes, "wan1", "router:hub-1"),
            Err("This WAN is already a parent of the card.")
        );
        assert_eq!(
            drop_edit(&merged()[..5], "wan2", "source:S").unwrap_err(),
            "Connect the WAN to the router card."
        );
    }

    #[test]
    fn a_merged_card_sends_its_capacity_once_and_its_name_to_each_node() {
        let c = cards(&merged()).remove(3);
        let fixed = Capacity::Fixed {
            down_mbps: 90,
            up_mbps: 30,
            factor_percent: None,
        };
        let edits = card_edits(
            &c,
            vec![BuilderEdit::NodeUpdate {
                node_id: "g1".into(),
                name: Some("Tier".into()),
                capacity: Some(fixed.clone()),
            }],
        );
        let name = |id: &str| BuilderEdit::NodeUpdate {
            node_id: id.into(),
            name: Some("Tier".into()),
            capacity: None,
        };
        assert_eq!(
            edits,
            [
                BuilderEdit::CardCapacity {
                    card_id: "source:S".into(),
                    capacity: fixed
                },
                name("g1"),
                name("g2")
            ]
        );
        assert_eq!(
            card_edits(
                &c,
                vec![BuilderEdit::NodeRouter {
                    node_id: "g1".into(),
                    router_id: None
                }]
            )
            .len(),
            2
        );
        let router = cards(&merged()).remove(2);
        assert_eq!(
            card_edits(
                &router,
                vec![BuilderEdit::NodeTreeExclude {
                    node_id: "r1".into(),
                    excluded: true
                }]
            ),
            ["r1", "r2"].map(|id| BuilderEdit::NodeTreeExclude {
                node_id: id.into(),
                excluded: true
            })
        );
        let single = cards(&merged()).remove(0);
        let move_edit = vec![BuilderEdit::NodeRemove {
            node_id: "wan1".into(),
        }];
        assert_eq!(card_edits(&single, move_edit.clone()), move_edit);
    }

    #[test]
    fn every_parent_link_is_a_line_even_without_its_flow() {
        let nodes = merged();
        // The reply limit cut the flows: only one count arrived.
        let flows = [Flow {
            from: "wan1".into(),
            to: "router:hub-1".into(),
            subscribers: 3,
        }];
        let l = lines(&nodes, &flows);
        let pairs: Vec<(&str, &str, u64)> = l
            .iter()
            .map(|f| (f.from.as_str(), f.to.as_str(), f.subscribers))
            .collect();
        assert_eq!(
            pairs,
            [
                ("wan1", "router:hub-1", 3),
                ("wan2", "router:hub-1", 0),
                ("router:hub-1", "source:S", 0)
            ]
        );
    }

    #[test]
    fn the_router_branch_line_offers_no_removal() {
        let nodes = merged();
        assert_eq!(
            link_of(&nodes, "router:hub-1", "source:S"),
            Some(("r1".to_string(), "g1".to_string()))
        );
        assert!(!removable(&nodes, "r1", "g1"));
        assert_eq!(
            link_of(&nodes, "wan2", "router:hub-1"),
            Some(("wan2".to_string(), "r2".to_string()))
        );
        assert!(removable(&nodes, "wan2", "r2"));
        assert_eq!(link_of(&nodes, "wan1", "source:S"), None);
    }

    #[test]
    fn a_card_names_its_kind_in_one_short_word() {
        assert_eq!(card_kind(&kind(node("w", None, None), "wan")), "WAN");
        assert_eq!(card_kind(&router(node("r", None, None))), "Router");
        assert_eq!(
            card_kind(&kind(node("i", None, None), "intermediate")),
            "Node"
        );
        assert_eq!(card_kind(&node("g", None, None)), "Group");
        // A group with an access router is still a group.
        let mut g = node("g", None, None);
        g.router_id = Some("hub-1".into());
        assert_eq!(card_kind(&g), "Group");
    }

    #[test]
    fn a_connector_from_a_router_or_site_card_sets_the_parent() {
        let nodes = [
            kind(node("wan1", None, None), "wan"),
            router(node("r1", Some("wan1"), None)),
            kind(node("site", Some("r1"), None), "intermediate"),
            sourced(node("g1", Some("r1"), None)),
            sourced(node("g2", None, None)),
        ];
        assert_eq!(
            drop_edit(&nodes, "site", "g1"),
            Ok(BuilderEdit::NodeMove {
                node_id: "g1".into(),
                parent: Some("site".into())
            })
        );
        assert_eq!(
            drop_edit(&nodes, "r1", "g2"),
            Ok(BuilderEdit::NodeMove {
                node_id: "g2".into(),
                parent: Some("r1".into())
            })
        );
        assert!(drop_edit(&nodes, "site", "site").is_err());
        assert!(drop_edit(&nodes, "site", "r1").is_err(), "a loop");
        assert!(drop_edit(&nodes, "r1", "wan1").is_err());
        assert!(
            drop_edit(&nodes, "g2", "g1").is_err(),
            "a group has no children"
        );
        assert!(drop_edit(&nodes, "r1", "g1").is_err(), "already the parent");
        assert!(can_parent(&nodes[1]) && can_parent(&nodes[2]) && can_parent(&nodes[0]));
        assert!(!can_parent(&nodes[3]));
    }

    #[test]
    fn the_routing_warning_needs_a_wan_above_and_the_writer_off() {
        let nodes = [
            kind(node("wan1", None, None), "wan"),
            node("g1", Some("wan1"), None),
            node("g2", None, None),
        ];
        assert!(routing_warning(&nodes, "g1", true));
        assert!(!routing_warning(&nodes, "g1", false));
        assert!(!routing_warning(&nodes, "g2", true));
        assert!(!routing_warning(&nodes, "wan1", true));
    }

    #[test]
    fn the_surface_grows_past_the_last_card_and_keeps_a_minimum() {
        assert_eq!(surface(&[]), (1600.0, 1000.0));
        let far = vec![("n".to_string(), [3000.0, 2000.0])];
        assert_eq!(
            surface(&far),
            (3000.0 + CARD_W + 192.0, 2000.0 + 84.0 + 192.0)
        );
    }

    #[test]
    fn a_location_needs_both_values_and_keeps_the_text() {
        assert_eq!(location_draft(" ", ""), Ok(None));
        let l = location_draft("12.236199459585354", " 122.02419129509887 ")
            .unwrap()
            .unwrap();
        assert_eq!(l.longitude, "122.02419129509887");
        assert!(location_draft("12.5", "").unwrap_err().contains("both"));
        assert!(location_draft("95", "1").unwrap_err().contains("latitude"));
    }

    #[test]
    fn below_follows_parents_and_survives_a_cycle() {
        let nodes = [
            node("a", None, None),
            node("b", Some("a"), None),
            node("c", Some("b"), None),
            node("x", Some("y"), None),
            node("y", Some("x"), None),
        ];
        assert!(is_below(&nodes, "c", "a"));
        assert!(!is_below(&nodes, "a", "c"));
        assert!(!is_below(&nodes, "x", "a"));
    }

    #[test]
    fn a_paste_with_a_comma_fills_both_fields() {
        let l = split_paste("-12.5, 121.75").unwrap().unwrap();
        assert_eq!(
            (l.latitude.as_str(), l.longitude.as_str()),
            ("-12.5", "121.75")
        );
        assert!(split_paste("12.5").is_none());
        assert!(split_paste("12.5, 999").unwrap().is_err());
    }

    #[test]
    fn sankey_labels_name_tones_values_and_tiers() {
        use crate::sankey::Metric;
        let wans = ["wan1".to_string(), "wan2".to_string()];
        assert_eq!(wan_tone(&wans, Some("wan2")), "1");
        assert_eq!(wan_tone(&wans, Some("other")), "unknown");
        assert_eq!(wan_tone(&wans, None), "unknown");
        assert_eq!(value_text(Some(412.4), Metric::Capacity), "412 Mbps");
        assert_eq!(value_text(Some(2.25), Metric::Capacity), "2.2 Mbps");
        assert_eq!(value_text(Some(0.0), Metric::Capacity), "No capacity");
        assert_eq!(value_text(None, Metric::Subscribers), "No data");
        assert_eq!(live_text(Some(80.4), None).as_deref(), Some("80 Mbps live"));
        assert_eq!(live_text(None, None), None);
        assert_eq!(value_text(Some(1.0), Metric::Subscribers), "1 sub");
        assert_eq!(value_text(Some(21.0), Metric::Subscribers), "21 subs");
        assert_eq!(tier_name("tier:dhcp"), Some("IPoE / DHCP"));
        assert_eq!(tier_name("source:x"), None);
    }

    #[test]
    fn the_live_chip_names_live_partial_and_subscriber_states() {
        use web_contract::topology::TopologyThroughput;
        let live = TopologyThroughput {
            updated: 95,
            complete: true,
            ..Default::default()
        };
        assert_eq!(live_chip(Some(&live), 100).0, "Live · 5s ago");
        assert_eq!(
            live_chip(Some(&live), 100).2,
            "Inner band: live download from LibreQoS. WAN and Core cards: MikroTik interface counters."
        );
        let partial = TopologyThroughput {
            updated: 95,
            unmapped_hosts: 3,
            ..Default::default()
        };
        let (text, state, why) = live_chip(Some(&partial), 100);
        assert_eq!((text.as_str(), state), ("Partial", "warn"));
        assert!(why.starts_with("3 hosts have no subscriber"));
        let stale = TopologyThroughput {
            stale: true,
            wan_stale: true,
            reason: Some("the host sample is old".into()),
            ..Default::default()
        };
        assert_eq!(
            live_chip(Some(&stale), 100),
            (
                "No live traffic".into(),
                "muted",
                "the host sample is old".into()
            )
        );
        assert_eq!(live_chip(None, 100).1, "muted");
    }

    #[test]
    fn live_text_names_its_source() {
        assert_eq!(
            live_text(Some(50.4), Some("mikrotik")).unwrap(),
            "50 Mbps live · MikroTik interface counter"
        );
        assert_eq!(
            live_text(Some(12.0), Some("libreqos")).unwrap(),
            "12 Mbps live · LibreQoS"
        );
        assert_eq!(live_text(Some(12.0), None).unwrap(), "12 Mbps live");
        assert_eq!(live_text(None, Some("libreqos")), None);
        assert_eq!(source_text("mikrotik"), "MikroTik interface counter");
        assert_eq!(source_text("libreqos"), "LibreQoS");
    }

    #[test]
    fn the_live_chip_says_which_source_is_stale() {
        use web_contract::topology::TopologyThroughput;
        let t = TopologyThroughput {
            stale: true,
            wan_stale: false,
            reason: Some("LibreQoS bus unavailable".into()),
            ..Default::default()
        };
        let (text, state, why) = live_chip(Some(&t), 100);
        assert_eq!((text.as_str(), state), ("WAN live only", "warn"));
        assert_eq!(why, "LibreQoS rates are stale: LibreQoS bus unavailable");
    }

    #[test]
    fn the_live_chip_says_when_wan_rates_are_stale() {
        use web_contract::topology::TopologyThroughput;
        let t = TopologyThroughput {
            updated: 95,
            complete: true,
            wan_stale: true,
            ..Default::default()
        };
        let (text, state, why) = live_chip(Some(&t), 100);
        assert_eq!((text.as_str(), state), ("Live · 5s ago", "ok"));
        assert_eq!(
            why,
            "Inner band: live download from LibreQoS. The MikroTik WAN rates are stale: WAN and Core cards show LibreQoS sums."
        );
    }

    #[test]
    fn a_stream_without_wan_names_its_metric() {
        use crate::sankey::Metric;
        // Subscriber counts have no WAN split: the stream is every WAN, not an unknown one.
        assert_eq!(unknown_stream(Metric::Subscribers), "All WANs");
        assert_eq!(unknown_stream(Metric::Capacity), "WAN unknown");
    }

    #[test]
    fn a_wan_card_leads_with_its_configured_capacity() {
        let lines = wan_card_lines(Some(1000.0), 400.0, Some(275.4));
        assert_eq!(
            lines,
            (
                "1000 Mbps".to_string(),
                "400 Mbps allocated".to_string(),
                Some("40% allocated".to_string()),
                Some("275 Mbps live".to_string())
            )
        );
        // No configured capacity: the allocation stays, with no percent.
        assert_eq!(
            wan_card_lines(None, 400.0, None),
            (
                "No capacity".to_string(),
                "400 Mbps allocated".to_string(),
                None,
                None
            )
        );
        assert_eq!(
            wan_card_lines(Some(0.0), 0.0, None).2,
            None,
            "no percent of zero"
        );
    }
    #[test]
    fn form_targets_do_not_move_the_canvas() {
        for tag in ["INPUT", "SELECT", "TEXTAREA", "BUTTON", "A", "DIALOG"] {
            assert!(canvas_control(tag, false), "{tag}");
        }
        assert!(canvas_control("DIV", true));
        assert!(!canvas_control("DIV", false));
        assert!(!canvas_control("SVG", false));
    }

    #[test]
    fn editor_camera_keeps_a_card_inside_the_free_viewport() {
        for viewport in [[1440.0, 1000.0], [390.0, 667.0], [667.0, 375.0]] {
            let at = [900.0, 400.0];
            let (pan, size) = editor_camera(at, viewport);
            let x = at[0] + pan[0];
            let y = at[1] + pan[1];
            assert!(x >= 16.0 && x + size[0] <= viewport[0] - 16.0);
            assert!(y >= 130.0 && y + size[1] <= viewport[1] - 84.0);
            assert!(size[0] <= 520.0 && size[1] <= 720.0);
        }
    }
    #[test]
    fn short_canvas_keeps_space_for_the_editor_body() {
        let (pan, size) = editor_camera([900.0, 400.0], [667.0, 175.0]);
        assert!(size[1] >= 120.0);
        assert!(400.0 + pan[1] >= 0.0);
        assert!(400.0 + pan[1] + size[1] <= 175.0);
    }
    #[test]
    fn router_forms_cannot_flush_a_topology_node() {
        assert_eq!(CanvasEditor::Node("n1".into()).node_id(), Some("n1"));
        assert_eq!(CanvasEditor::AddRouter.node_id(), None);
        assert_eq!(CanvasEditor::Router("r1".into()).node_id(), None);
        assert_eq!(
            CanvasEditor::Wan("r1".into(), "ether1".into()).node_id(),
            None
        );
        let ppp = web_contract::source_studio::SourceKind::Ppp;
        assert_eq!(
            CanvasEditor::Group("r1".into(), ppp, "g".into()).node_id(),
            None
        );
    }

    #[test]
    fn exceptions_group_wan_down_read_failures_and_fallback() {
        let mut s = summary_with("topology", "apply", Some("applied"), Some("52"));
        assert!(
            exceptions(&s).is_empty(),
            "a clean summary has no exception"
        );
        let wan: web_contract::topology::Node = serde_json::from_value(serde_json::json!({
            "id": "wan-1", "name": "WAN North", "parent": null, "kind": "wan", "source_id": null,
            "capacity": {"mode": "automatic"}, "alias": false, "calculated_mbps": null,
            "exported_mbps": null, "members": null, "card_id": "",
            "wan_health": {"state": "unavailable", "quality_percent": null}}))
        .unwrap();
        s.nodes.push(wan);
        s.collection.push(
            serde_json::from_value(serde_json::json!({"router_id": "r1",
            "name": "Access-01", "state": "unreachable", "observed_at": 1, "sources": []}))
            .unwrap(),
        );
        s.subscribers_fallback = 3;
        assert_eq!(
            exceptions(&s),
            vec![
                Exception::WanDown(vec!["WAN North".into()]),
                Exception::ReadFailed(vec!["Access-01".into()]),
                Exception::Fallback(3),
            ]
        );
    }

    #[test]
    fn the_fit_keeps_room_above_the_panel_only_when_there_is_room() {
        // top 130, bottom 120: a 900 px view with a 400 px panel keeps 370 px for the cards.
        assert_eq!(fit_room(900.0, 130.0, 120.0, 400.0), 400.0);
        // A short view (390 px) has no 120 px left above the panel: fit as without the panel.
        assert_eq!(fit_room(390.0, 130.0, 120.0, 250.0), 120.0);
        assert_eq!(fit_room(900.0, 130.0, 120.0, 0.0), 120.0);
    }

    // --- Studio status (UX Phase 1) ---

    #[test]
    fn the_configuration_state_never_sticks() {
        use ConfigEvent::*;
        assert_eq!(
            config_after(ConfigState::Clean, Saving),
            ConfigState::Saving
        );
        assert_eq!(config_after(ConfigState::Saving, Saved), ConfigState::Clean);
        assert_eq!(
            config_after(ConfigState::Saving, Refused),
            ConfigState::Invalid
        );
        assert_eq!(
            config_after(ConfigState::Saving, NoPolicy),
            ConfigState::Invalid,
            "no Saving forever"
        );
        assert_eq!(
            config_after(ConfigState::Invalid, EditorClosed),
            ConfigState::Clean
        );
        assert_eq!(
            config_after(ConfigState::Invalid, Queued),
            ConfigState::Clean
        );
        assert_eq!(
            config_after(ConfigState::Saving, EditorClosed),
            ConfigState::Saving
        );
        assert_eq!(
            config_after(ConfigState::Clean, EditorClosed),
            ConfigState::Clean
        );
    }

    fn summary_with(
        writer: &str,
        mode: &str,
        phase: Option<&str>,
        policy_revision: Option<&str>,
    ) -> web_contract::topology::TopologySummary {
        web_contract::topology::TopologySummary {
            updated: 100,
            fresh_for: 600,
            registry_revision: policy_revision.map(Into::into),
            mode: mode.into(),
            writer: writer.into(),
            observed: Some(serde_json::from_value(serde_json::json!({"revision": "52",
                "collected_at": 90, "generation": 1, "state": "ok", "stale": false})).unwrap()),
            publication: phase.map(|p| {
                serde_json::from_value(serde_json::json!({"write_id": "w", "phase": p, "started": 0,
                    "updated": 100, "policy_revision": policy_revision, "files": [], "failed": false,
                    "accepted": p == "applied", "superseded_by": null}))
                .unwrap()
            }),
            ..Default::default()
        }
    }

    fn wan_lists(state: &str) -> web_contract::topology::WanListsView {
        serde_json::from_value(serde_json::json!({"state": state})).unwrap()
    }

    fn wan_node(name: &str, state: &str) -> Node {
        serde_json::from_value(serde_json::json!({"id": name, "name": name, "parent": null,
            "kind": "wan", "source_id": null, "capacity": {"mode": "automatic"}, "alias": false,
            "calculated_mbps": null, "exported_mbps": null, "members": null,
            "wan_health": {"state": state, "quality_percent": null}}))
        .unwrap()
    }

    fn chip(
        s: &web_contract::topology::TopologySummary,
        c: ConfigState,
        now: u64,
    ) -> (String, &'static str) {
        status_chip(s, &status_parts(s, c, now), now)
    }

    #[test]
    fn a_failure_wins_over_every_other_state() {
        let mut s = summary_with("topology", "apply", Some("write_failed"), Some("52"));
        s.wan_lists = Some(wan_lists("failed"));
        assert_eq!(
            chip(&s, ConfigState::Draft, 100),
            ("Failed · shaping write and routing lists".into(), "bad")
        );
        assert_eq!(status_parts(&s, ConfigState::Clean, 100).output, "Failed");
    }

    #[test]
    fn the_legacy_writer_never_shows_applied() {
        let s = summary_with("legacy", "apply", Some("applied"), None);
        let p = status_parts(&s, ConfigState::Clean, 100);
        assert_eq!(
            status_chip(&s, &p, 100),
            ("Not publishing · legacy writer".into(), "warn")
        );
        assert_eq!(p.output, "Not publishing (legacy writer)");
        let unknown = summary_with("unknown", "apply", None, None);
        assert_eq!(
            chip(&unknown, ConfigState::Clean, 100).0,
            "Not publishing · writer unknown"
        );
    }

    #[test]
    fn shadow_mode_is_not_publishing() {
        let s = summary_with("topology", "shadow", Some("applied"), Some("52"));
        assert_eq!(
            chip(&s, ConfigState::Clean, 100),
            ("Not publishing · shadow mode".into(), "warn")
        );
        assert_eq!(
            status_parts(&s, ConfigState::Clean, 100).output,
            "Not publishing (shadow mode)"
        );
    }

    #[test]
    fn a_running_write_is_applying() {
        let s = summary_with("topology", "apply", Some("pending"), Some("53"));
        assert_eq!(
            chip(&s, ConfigState::Clean, 100),
            ("Applying · rev 53".into(), "warn")
        );
        assert_eq!(status_parts(&s, ConfigState::Clean, 100).output, "Applying");
    }

    #[test]
    fn draft_saving_and_refused_edits_show_before_applied() {
        let s = summary_with("topology", "apply", Some("applied"), Some("52"));
        assert_eq!(
            chip(&s, ConfigState::Draft, 100),
            ("Draft changes".into(), "warn")
        );
        assert_eq!(
            chip(&s, ConfigState::Saving, 100),
            ("Saving…".into(), "warn")
        );
        assert_eq!(
            chip(&s, ConfigState::Invalid, 100),
            ("Not saved".into(), "bad")
        );
        assert_eq!(
            status_parts(&s, ConfigState::Invalid, 100).configuration,
            "Invalid"
        );
    }

    #[test]
    fn applied_names_revision_target_and_age() {
        let mut s = summary_with("topology", "apply", Some("applied"), Some("52"));
        s.output_target = Some("v3_pair".into());
        s.publication.as_mut().unwrap().updated = 0;
        let p = status_parts(&s, ConfigState::Clean, 100);
        assert_eq!(
            status_chip(&s, &p, 100),
            ("Applied · rev 52 · v3_pair · 1 min ago".into(), "ok")
        );
        assert_eq!(
            (p.configuration, p.output.as_str(), p.runtime),
            ("Clean", "Applied", "Healthy")
        );
        s.output_target = None;
        assert_eq!(
            chip(&s, ConfigState::Clean, 100).0,
            "Applied · rev 52 · 1 min ago"
        );
    }

    #[test]
    fn a_down_wan_adds_a_runtime_warning() {
        let mut s = summary_with("topology", "apply", Some("applied"), Some("52"));
        s.output_target = Some("v3_pair".into());
        s.publication.as_mut().unwrap().updated = 0;
        s.nodes = vec![wan_node("WAN1", "unavailable"), wan_node("WAN2", "up")];
        let p = status_parts(&s, ConfigState::Clean, 100);
        assert_eq!(p.runtime, "Degraded");
        assert_eq!(p.runtime_warning.as_deref(), Some("WAN1 down"));
        assert_eq!(
            status_chip(&s, &p, 100),
            (
                "Applied · rev 52 · v3_pair · 1 min ago · WAN1 down".into(),
                "warn"
            )
        );
        s.nodes = vec![
            wan_node("WAN1", "unavailable"),
            wan_node("WAN2", "unavailable"),
        ];
        assert_eq!(
            status_parts(&s, ConfigState::Clean, 100)
                .runtime_warning
                .as_deref(),
            Some("2 WANs down")
        );
    }

    #[test]
    fn a_stale_view_is_stale_runtime() {
        let mut s = summary_with("topology", "apply", Some("applied"), Some("52"));
        s.updated = 0;
        s.fresh_for = 60;
        let p = status_parts(&s, ConfigState::Clean, 100);
        assert_eq!(
            (p.runtime, p.runtime_warning.as_deref()),
            ("Stale", Some("view stale"))
        );
        s.updated = 100;
        s.observed = None;
        assert_eq!(status_parts(&s, ConfigState::Clean, 100).runtime, "Unknown");
    }

    #[test]
    fn a_saved_revision_waiting_for_the_writer_is_committed_and_queued() {
        let mut s = summary_with("topology", "apply", Some("applied"), Some("52"));
        s.registry_revision = Some("53".into());
        let p = status_parts(&s, ConfigState::Clean, 100);
        assert_eq!(
            (p.configuration, p.output.as_str()),
            ("Committed", "Queued")
        );
    }

    #[test]
    fn no_publication_is_no_write_yet() {
        let s = summary_with("topology", "apply", None, Some("52"));
        assert_eq!(
            chip(&s, ConfigState::Clean, 100),
            ("No write yet".into(), "muted")
        );
        assert_eq!(
            status_parts(&s, ConfigState::Clean, 100).output,
            "No write yet"
        );
    }

    #[test]
    fn a_failed_routing_list_write_is_not_applied() {
        let mut s = summary_with("topology", "apply", Some("applied"), Some("52"));
        s.wan_lists = Some(wan_lists("failed"));
        assert_eq!(
            chip(&s, ConfigState::Clean, 100),
            ("Failed · routing lists".into(), "bad")
        );
    }

    #[test]
    fn a_clock_that_goes_back_shows_zero_age() {
        let mut s = summary_with("topology", "apply", Some("applied"), Some("52"));
        s.publication.as_mut().unwrap().updated = 200;
        assert!(chip(&s, ConfigState::Clean, 100).0.ends_with("· 0s ago"));
    }

    #[test]
    fn age_text_uses_seconds_minutes_and_hours() {
        assert_eq!(
            (age_text(12), age_text(240), age_text(3 * 3600)),
            ("12s ago".into(), "4 min ago".into(), "3 h ago".into())
        );
    }

    #[test]
    fn the_observed_notice_explains_a_restored_or_older_snapshot() {
        let mut s = summary_with("topology", "apply", Some("applied"), Some("52"));
        assert_eq!(observed_notice(&s, 100), None);
        let o = s.observed.as_mut().unwrap();
        o.restored = true;
        o.collected_at = 0;
        assert_eq!(
            observed_notice(&s, 100).as_deref(),
            Some(
                "Last observed 1 min ago, before the service restart. Refresh observations for current data."
            )
        );
        let o = s.observed.as_mut().unwrap();
        o.restored = false;
        o.stale = true;
        assert_eq!(
            observed_notice(&s, 100).as_deref(),
            Some(
                "The saved configuration is newer than this snapshot. Refresh observations to see it."
            )
        );
        s.observed.as_mut().unwrap().restored = true;
        assert_eq!(
            observed_notice(&s, 100).as_deref(),
            Some(
                "Last observed 1 min ago, before the service restart. Refresh observations for current data. The saved configuration is newer than this snapshot. Refresh observations to see it."
            )
        );
    }

    // UX Phase 5: the down WAN lines and the one Rebalance.

    fn down_wan(name: &str, state: &str, since: Option<u64>, moved: u64) -> Node {
        let mut n = wan_node(name, state);
        let h = n.wan_health.as_mut().unwrap();
        h.down_since = since;
        h.moved = moved;
        n
    }

    fn at(t: u64) -> String {
        format!("t{t}")
    }

    #[test]
    fn down_line_one_wan() {
        let mut s = summary_with("topology", "apply", Some("applied"), Some("52"));
        s.nodes = vec![
            down_wan("WAN1", "unavailable", Some(5), 37),
            wan_node("WAN2", "up"),
        ];
        assert_eq!(
            down_line(&s, &at).as_deref(),
            Some("WAN1 down since t5 · 37 subscribers moved")
        );
        s.nodes = vec![wan_node("WAN2", "up")];
        assert_eq!(down_line(&s, &at), None);
    }

    #[test]
    fn down_line_recovering_and_waiting_wans() {
        let mut s = summary_with("topology", "apply", Some("applied"), Some("52"));
        s.nodes = vec![
            down_wan("WAN1", "recovering", Some(5), 37),
            wan_node("WAN2", "up"),
        ];
        assert_eq!(
            down_line(&s, &at).as_deref(),
            Some("WAN1 recovering since t5 · 37 subscribers moved")
        );
        s.nodes = vec![down_wan("WAN1", "waiting_for_rebalance", Some(5), 37)];
        assert_eq!(
            down_line(&s, &at).as_deref(),
            Some("WAN1 waiting for Rebalance since t5 · 37 subscribers moved")
        );
    }

    #[test]
    fn down_line_two_wans() {
        let mut s = summary_with("topology", "apply", Some("applied"), Some("52"));
        s.nodes = vec![
            down_wan("WAN1", "unavailable", Some(5), 30),
            down_wan("WAN2", "unavailable", Some(6), 22),
            wan_node("WAN3", "up"),
        ];
        assert_eq!(
            down_line(&s, &at).as_deref(),
            Some("2 WANs down · 52 subscribers moved")
        );
    }

    #[test]
    fn down_line_legacy_writer() {
        let mut s = summary_with("legacy", "apply", Some("applied"), Some("52"));
        s.nodes = vec![
            down_wan("WAN1", "unavailable", Some(5), 0),
            wan_node("WAN2", "up"),
        ];
        assert_eq!(
            down_line(&s, &at).as_deref(),
            Some("WAN1 down since t5 · not moved (legacy writer)")
        );
    }

    #[test]
    fn wan_state_text_and_the_disabled_look() {
        let h = |state: &str, since: Option<u64>| web_contract::topology::WanHealthView {
            state: state.into(),
            quality_percent: Some(87),
            error: None,
            down_since: since,
            moved: 0,
        };
        assert_eq!(
            wan_state_text(&h("unavailable", Some(5)), &at),
            "Down since t5"
        );
        assert_eq!(wan_state_text(&h("unavailable", None), &at), "Down");
        assert_eq!(wan_state_text(&h("recovering", Some(5)), &at), "Recovering");
        assert_eq!(
            wan_state_text(&h("waiting_for_rebalance", Some(5)), &at),
            "Waiting for Rebalance"
        );
        assert_eq!(wan_state_text(&h("up", None), &at), "Up, 87%");
        assert!(wan_is_down(&h("unavailable", None)));
        assert!(wan_is_down(&h("recovering", None)));
        assert!(wan_is_down(&h("waiting_for_rebalance", None)));
        assert!(!wan_is_down(&h("degraded", None)));
    }

    #[test]
    fn rebalance_lines() {
        let check = |pairs: Vec<(&str, &str, u64)>| web_contract::topology::RebalanceCheck {
            at: 1,
            revision: "3".into(),
            applied: true,
            moves: pairs.iter().map(|p| p.2).sum(),
            pairs: pairs
                .into_iter()
                .map(|(a, b, n)| (a.to_string(), b.to_string(), n))
                .collect(),
            waiting: false,
        };
        let one = check(vec![("WAN1", "WAN2", 12)]);
        assert_eq!(rebalance_prompt(&one), "Move 12 subscribers?");
        let waiting = web_contract::topology::RebalanceCheck {
            waiting: true,
            ..check(vec![])
        };
        assert_eq!(
            rebalance_prompt(&waiting),
            "Return subscribers to the recovered WANs?"
        );
        assert!(rebalance_runs(&waiting));
        assert!(!rebalance_runs(&check(vec![])));
        assert!(rebalance_runs(&one));
        assert_eq!(
            rebalance_result(&one),
            "Rebalanced · 12 subscribers WAN1 → WAN2"
        );
        let many = check(vec![
            ("A", "B", 1),
            ("B", "C", 2),
            ("C", "D", 3),
            ("D", "A", 4),
        ]);
        assert_eq!(
            rebalance_result(&many),
            "Rebalanced · 1 subscriber A → B, 2 subscribers B → C, 3 subscribers C → D and 1 more"
        );
        assert_eq!(rebalance_result(&check(vec![])), "Balanced");
    }
}
