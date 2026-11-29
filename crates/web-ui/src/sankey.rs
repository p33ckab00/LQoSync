//! Sankey geometry for the Topology canvas. Pure Rust: no Leptos, no browser.
//! Columns come from the graph (longest path), card height follows the card value, and each WAN
//! is a separate stream that stacks on the card edges.

use std::collections::HashMap;
use web_contract::topology::{TopologySummary, TopologyThroughput};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    /// Ribbon width: the configured (calculated) download capacity in Mbps.
    Capacity,
    /// No capacity data: ribbon width is the subscriber count.
    Subscribers,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub from: String,
    pub to: String,
    /// The WAN node ID of the stream. `None`: "WAN unknown".
    pub wan: Option<String>,
    pub value: f64,
    /// The live download in Mbps on this stream, from a fresh host sample.
    pub live: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Input {
    pub cards: Vec<String>,
    pub segments: Vec<Segment>,
    /// The structure: parent → child card pairs. They set the columns and the order, so a card
    /// keeps its column when its hosts are not in the live sample. They draw no ribbon.
    pub edges: Vec<(String, String)>,
    /// The WAN node IDs in stream order.
    pub wans: Vec<String>,
    pub metric: Metric,
    /// Card ID and live Mbps from the MikroTik WAN rates (WAN and Core cards), when fresh.
    pub card_live: Vec<(String, f64)>,
    /// Card ID and its lowest column: a card without the cards before it keeps its column.
    pub floor: Vec<(String, usize)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CardBox {
    pub id: String,
    pub column: usize,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub value: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ribbon {
    pub from: String,
    pub to: String,
    pub wan: Option<String>,
    pub value: f64,
    pub live: Option<f64>,
    pub d: String,
    /// The live band inside the ribbon: its height (live ÷ capacity, at most the full band)
    /// and its path, centered in the ribbon.
    pub live_h: f64,
    pub d_live: Option<String>,
    /// The lanes of a ribbon that skips columns: column, top, and height. A lane holds space
    /// in the column stack, so the ribbon never passes under a card.
    pub lanes: Vec<(usize, f64, f64)>,
    /// The access type (`ppp`, `dhcp`, `hotspot`) of a stream into a service card or into a
    /// group card that feeds one. Other streams keep their WAN tone.
    pub service: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sankey {
    pub cards: Vec<CardBox>,
    pub ribbons: Vec<Ribbon>,
    pub columns: usize,
    pub cycle: bool,
    pub bounds: [f64; 4],
}

pub const CARD_W: f64 = 176.0;
/// The ribbon length between two card columns.
pub const COL_GAP: f64 = 104.0;
/// The space between two cards of one column.
pub const GAP: f64 = 24.0;
pub const MIN_H: f64 = 112.0;
/// The band height of the column with the largest total value.
pub const MAX_BAND: f64 = 280.0;

/// The card of a node: the instances of one source, or the copies of one router, share one card.
pub(crate) fn card_of(n: &web_contract::topology::Node) -> &str {
    if n.card_id.is_empty() {
        &n.id
    } else {
        &n.card_id
    }
}

/// The capacity that a node instance passes on: its calculated rate, or, for a display-only node
/// or a node without a rate, the sum of what its children get. A parent cycle counts as zero.
fn rolled(
    id: &str,
    nodes: &[web_contract::topology::Node],
    capacity: &dyn Fn(&web_contract::topology::Node) -> Option<f64>,
    memo: &mut std::collections::HashMap<String, f64>,
    depth: usize,
) -> f64 {
    if let Some(v) = memo.get(id) {
        return *v;
    }
    let Some(n) = nodes
        .iter()
        .find(|x| x.id == id)
        .filter(|_| depth <= nodes.len())
    else {
        return 0.0;
    };
    let value = match capacity(n) {
        Some(c) if !n.tree_excluded => c,
        _ => nodes
            .iter()
            .filter(|c| c.parent.as_deref() == Some(id))
            .map(|c| rolled(&c.id, nodes, capacity, memo, depth + 1))
            .sum(),
    };
    memo.insert(id.to_string(), value);
    value
}

/// Live flows when `t` is fresh, else subscriber flows with `wan: None`. Adds the service tier
/// cards `tier:ppp`, `tier:dhcp`, `tier:hotspot` (from `Source.access` of each group node).
pub fn input(summary: &TopologySummary, t: Option<&TopologyThroughput>) -> Input {
    let mut cards: Vec<String> = Vec::new();
    for n in &summary.nodes {
        if !cards.iter().any(|c| c == card_of(n)) {
            cards.push(card_of(n).to_string());
        }
    }
    let wans: Vec<String> = summary
        .nodes
        .iter()
        .filter(|n| n.kind == "wan")
        .map(|n| n.id.clone())
        .collect();
    let capacity = |n: &web_contract::topology::Node| {
        n.calculated_mbps
            .or(n.exported_mbps)
            .map(|m| m[0])
            .filter(|v| v.is_finite())
            .map(|v| v.max(0.0))
    };
    // Each flow follows the freshness of its own source.
    let live_flows: Vec<&web_contract::topology::FlowThroughput> = t.map_or(Vec::new(), |t| {
        t.flows
            .iter()
            .filter(|f| {
                if f.source == web_contract::topology::SOURCE_MIKROTIK {
                    !t.wan_stale
                } else {
                    !t.stale
                }
            })
            .collect()
    });
    let (metric, mut segments) = if summary.nodes.iter().any(|n| capacity(n).is_some()) {
        let find = |id: &str| summary.nodes.iter().find(|x| x.id == id);
        // The WAN of a node: the node itself or its nearest WAN ancestor.
        let tree_wan = |n: &web_contract::topology::Node| {
            let mut at = Some(n);
            for _ in 0..=summary.nodes.len() {
                let x = at?;
                if x.kind == "wan" {
                    return Some(x.id.clone());
                }
                at = x.parent.as_deref().and_then(find);
            }
            None
        };
        let mut segments: Vec<Segment> = Vec::new();
        let mut memo = std::collections::HashMap::new();
        for n in &summary.nodes {
            let Some(p) = n.parent.as_deref().and_then(find) else {
                continue;
            };
            let (from, to, wan) = (card_of(p), card_of(n), tree_wan(n));
            if from == to {
                continue;
            }
            let value = rolled(&n.id, &summary.nodes, &capacity, &mut memo, 0);
            match segments
                .iter_mut()
                .find(|s| s.from == from && s.to == to && s.wan == wan)
            {
                Some(s) => s.value += value,
                None => segments.push(Segment {
                    from: from.to_string(),
                    to: to.to_string(),
                    wan,
                    value,
                    live: None,
                }),
            }
        }
        for s in &mut segments {
            s.live = live_flows
                .iter()
                .find(|f| f.from == s.from && f.to == s.to && f.wan == s.wan)
                .map(|f| f.down_bps as f64 / 1_000_000.0);
        }
        (Metric::Capacity, segments)
    } else {
        (
            Metric::Subscribers,
            summary
                .flows
                .iter()
                .map(|f| Segment {
                    from: f.from.clone(),
                    to: f.to.clone(),
                    wan: None,
                    value: f.subscribers as f64,
                    live: None,
                })
                .collect(),
        )
    };
    // Each group card feeds the tier of its access type with everything that enters it.
    let mut tiers: Vec<(String, String)> = Vec::new();
    for n in summary.nodes.iter().filter(|n| n.kind == "group") {
        let access = n
            .source_id
            .as_deref()
            .and_then(|id| summary.sources.iter().find(|s| s.id == id))
            .and_then(|s| s.access.as_deref());
        if let Some(access) = access.filter(|a| matches!(*a, "ppp" | "dhcp" | "hotspot")) {
            let pair = (card_of(n).to_string(), format!("tier:{access}"));
            if !tiers.contains(&pair) {
                tiers.push(pair);
            }
        }
    }
    let mut extra: Vec<Segment> = Vec::new();
    for (group, tier) in &tiers {
        for s in segments.iter().filter(|s| &s.to == group) {
            match extra
                .iter_mut()
                .find(|e| &e.from == group && e.wan == s.wan)
            {
                Some(e) => {
                    e.value += s.value;
                    e.live = match (e.live, s.live) {
                        (None, None) => None,
                        (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
                    };
                }
                None => extra.push(Segment {
                    from: group.clone(),
                    to: tier.clone(),
                    wan: s.wan.clone(),
                    value: s.value,
                    live: s.live,
                }),
            }
        }
    }
    for tier in ["tier:ppp", "tier:dhcp", "tier:hotspot"] {
        if tiers.iter().any(|(_, t)| t == tier) {
            cards.push(tier.to_string());
        }
    }
    segments.extend(extra);
    let mut edges: Vec<(String, String)> = Vec::new();
    let mut add = |a: &str, b: &str| {
        let pair = (a.to_string(), b.to_string());
        if a != b && !edges.contains(&pair) {
            edges.push(pair);
        }
    };
    for n in &summary.nodes {
        match n
            .parent
            .as_deref()
            .and_then(|p| summary.nodes.iter().find(|x| x.id == p))
        {
            Some(p) => add(card_of(p), card_of(n)),
            // The routing WANs feed a top card of a tree without WAN nodes.
            None if n.kind != "wan" => {
                for w in summary.nodes.iter().filter(|w| w.kind == "wan") {
                    add(card_of(w), card_of(n));
                }
            }
            None => {}
        }
    }
    for (group, tier) in &tiers {
        add(group, tier);
    }
    let mut card_live: Vec<(String, f64)> = Vec::new();
    for n in t.filter(|t| !t.wan_stale).map_or(&[][..], |t| &t.nodes[..]) {
        if n.source != web_contract::topology::SOURCE_MIKROTIK {
            continue;
        }
        let card = summary
            .nodes
            .iter()
            .find(|x| x.id == n.node_id)
            .map_or(n.node_id.as_str(), card_of);
        let mbps = n.down_bps as f64 / 1_000_000.0;
        match card_live.iter_mut().find(|(c, _)| c == card) {
            Some((_, v)) => *v += mbps,
            None => card_live.push((card.to_string(), mbps)),
        }
    }
    // The LibreQoS card shows the bridge total while the LibreQoS rates are fresh.
    if let Some(b) = t.filter(|t| !t.stale).and_then(|t| t.bridge_bps) {
        card_live.push((LQOS.to_string(), b[0] as f64 / 1_000_000.0));
    }
    layered(
        Input {
            cards,
            segments,
            edges,
            wans,
            metric,
            card_live,
            floor: Vec::new(),
        },
        summary,
    )
}

/// Adds a Distro card for each router in `routers` that is not in the flow yet: no Core or
/// Distro card and no router node (a new or disabled router, or one with no sources read). The
/// card has no stream; it waits in the Distro column (the first column when there is no flow).
pub fn with_pending(mut i: Input, s: &TopologySummary, routers: &[String]) -> Input {
    let column = if i.cards.iter().any(|c| c == LQOS) {
        usize::from(i.cards.iter().any(|c| c.starts_with("core:"))) + 2
    } else {
        0
    };
    for r in routers {
        let (core, distro) = (core_id(r), distro_id(r));
        let in_flow = i.cards.iter().any(|c| *c == core || *c == distro)
            || s.nodes
                .iter()
                .any(|n| n.kind != "wan" && n.kind != "group" && n.router_id.as_deref() == Some(r));
        if !in_flow {
            i.cards.push(distro.clone());
            i.floor.push((distro, column));
        }
    }
    i
}

/// The card IDs from `from` to `to` along the structure and the streams, both ends included.
/// `None` when no such path exists. The shortest path wins; ties keep the input order.
pub fn route(i: &Input, from: &str, to: &str) -> Option<Vec<String>> {
    let pairs: Vec<(&str, &str)> = i
        .edges
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .chain(i.segments.iter().map(|s| (s.from.as_str(), s.to.as_str())))
        .collect();
    let mut back: HashMap<&str, &str> = HashMap::new();
    let mut queue = std::collections::VecDeque::from([from]);
    while let Some(at) = queue.pop_front() {
        if at == to {
            let mut path = vec![to.to_string()];
            let mut cur = to;
            while cur != from {
                cur = back[cur];
                path.push(cur.to_string());
            }
            path.reverse();
            return Some(path);
        }
        for &(a, b) in &pairs {
            if a == at && b != from && !back.contains_key(b) {
                back.insert(b, a);
                queue.push_back(b);
            }
        }
    }
    None
}

/// The Service card that a profile card feeds: the target of its stream or structure edge.
pub fn tier_of(i: &Input, card: &str) -> Option<String> {
    i.segments
        .iter()
        .map(|s| (&s.from, &s.to))
        .chain(i.edges.iter().map(|(a, b)| (a, b)))
        .find(|(a, b)| *a == card && b.starts_with("tier:"))
        .map(|(_, b)| b.clone())
}

/// One SVG path through the cards: from the right middle of each card to the left middle of the
/// next, and across each card in between. Layout coordinates, as the ribbons.
pub fn thread(s: &Sankey, ids: &[String]) -> Option<String> {
    let boxes: Vec<&CardBox> = ids
        .iter()
        .map(|id| s.cards.iter().find(|c| c.id == *id))
        .collect::<Option<_>>()?;
    let (first, rest) = boxes.split_first()?;
    if rest.is_empty() {
        return None;
    }
    let mid = |c: &CardBox| c.y + c.h / 2.0;
    let mut d = format!("M{},{}", first.x + first.w, mid(first));
    let mut prev = *first;
    for (n, c) in rest.iter().enumerate() {
        let (x0, y0, x1, y1) = (prev.x + prev.w, mid(prev), c.x, mid(c));
        let m = (x0 + x1) / 2.0;
        d += &format!(" C{m},{y0} {m},{y1} {x1},{y1}");
        if n + 1 < rest.len() {
            d += &format!(" L{},{y1}", c.x + c.w);
        }
        prev = c;
    }
    Some(d)
}

/// The LibreQoS card: every stream from a WAN passes through it.
pub const LQOS: &str = "lqos";

/// The Core card of a router: the router of the WAN sources.
/// The ribbons that a selected card lights (UX Phase 5): every ribbon on a path through `card`,
/// up to the first column and down to the last, of the WAN streams that enter or leave it.
pub fn lit(s: &Sankey, card: &str) -> std::collections::HashSet<usize> {
    let wans: std::collections::HashSet<&Option<String>> = s
        .ribbons
        .iter()
        .filter(|r| r.from == card || r.to == card)
        .map(|r| &r.wan)
        .collect();
    let mut out = std::collections::HashSet::new();
    // Up (`true`: follow `to` → `from`) and down, from the selected card.
    for up in [true, false] {
        let mut frontier = vec![card.to_string()];
        while let Some(c) = frontier.pop() {
            for (i, r) in s.ribbons.iter().enumerate() {
                let (near, far) = if up {
                    (&r.to, &r.from)
                } else {
                    (&r.from, &r.to)
                };
                if *near == c && wans.contains(&r.wan) && out.insert(i) {
                    frontier.push(far.clone());
                }
            }
        }
    }
    out
}

pub fn core_id(router: &str) -> String {
    format!("core:{router}")
}

/// The Distro card of a router: the router of the subscriber sources.
pub fn distro_id(router: &str) -> String {
    format!("distro:{router}")
}

/// The six columns of the Studio (UX Phase 3): Core → WAN → LibreQoS → Distro → Profile → Service.
/// Adds display cards for the core routers, LibreQoS, and the distro routers that have no router
/// card of their own, and routes the existing streams through them. Each stream keeps its WAN;
/// values and live values add up.
pub fn layered(mut i: Input, s: &TopologySummary) -> Input {
    let source = |id: Option<&str>| id.and_then(|id| s.sources.iter().find(|x| x.id == id));
    // (WAN card, WAN node, source router, capacity)
    let wans: Vec<(String, String, Option<String>, f64)> = s
        .nodes
        .iter()
        .filter(|n| n.kind == "wan")
        .map(|n| {
            let router = source(n.source_id.as_deref())
                .filter(|x| x.kind == "wan")
                .and_then(|x| x.router_id.clone());
            let cap = n
                .calculated_mbps
                .or(n.exported_mbps)
                .map(|m| m[0])
                .filter(|v| v.is_finite())
                .unwrap_or(0.0);
            (card_of(n).to_string(), n.id.clone(), router, cap)
        })
        .collect();
    let wan_cards: Vec<&str> = wans.iter().map(|w| w.0.as_str()).collect();
    if wan_cards.is_empty() {
        return i;
    }
    let router_cards: Vec<&str> = s
        .nodes
        .iter()
        .filter(|n| n.kind != "wan" && n.kind != "group" && n.router_id.is_some())
        .map(card_of)
        .collect();
    let group_router: HashMap<&str, String> = s
        .nodes
        .iter()
        .filter(|n| n.kind == "group")
        .filter_map(|n| {
            let r = source(n.source_id.as_deref())?.router_id.clone()?;
            Some((card_of(n), r))
        })
        .collect();
    // The Distro card before a card that hangs directly below LibreQoS.
    let via = |to: &str| -> Option<String> {
        if router_cards.contains(&to) {
            None
        } else {
            group_router.get(to).map(|r| distro_id(r))
        }
    };
    let mut out: Vec<Segment> = Vec::new();
    let push = |out: &mut Vec<Segment>,
                from: &str,
                to: &str,
                wan: &Option<String>,
                value: f64,
                live: Option<f64>| {
        match out
            .iter_mut()
            .find(|x| x.from == from && x.to == to && &x.wan == wan)
        {
            Some(x) => {
                x.value += value;
                x.live = match (x.live, live) {
                    (None, None) => None,
                    (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
                };
            }
            None => out.push(Segment {
                from: from.to_string(),
                to: to.to_string(),
                wan: wan.clone(),
                value,
                live,
            }),
        }
    };
    for seg in std::mem::take(&mut i.segments) {
        if wan_cards.contains(&seg.from.as_str()) && !wan_cards.contains(&seg.to.as_str()) {
            push(&mut out, &seg.from, LQOS, &seg.wan, seg.value, seg.live);
            match via(&seg.to) {
                Some(d) => {
                    push(&mut out, LQOS, &d, &seg.wan, seg.value, seg.live);
                    push(&mut out, &d, &seg.to, &seg.wan, seg.value, seg.live);
                }
                None => push(&mut out, LQOS, &seg.to, &seg.wan, seg.value, seg.live),
            }
        } else {
            push(&mut out, &seg.from, &seg.to, &seg.wan, seg.value, seg.live);
        }
    }
    let mut edges: Vec<(String, String)> = Vec::new();
    fn edge(edges: &mut Vec<(String, String)>, a: &str, b: &str) {
        let pair = (a.to_string(), b.to_string());
        if a != b && !edges.contains(&pair) {
            edges.push(pair);
        }
    }
    for (a, b) in std::mem::take(&mut i.edges) {
        if wan_cards.contains(&a.as_str()) && !wan_cards.contains(&b.as_str()) {
            edge(&mut edges, &a, LQOS);
            match via(&b) {
                Some(d) => {
                    edge(&mut edges, LQOS, &d);
                    edge(&mut edges, &d, &b);
                }
                None => edge(&mut edges, LQOS, &b),
            }
        } else {
            edge(&mut edges, &a, &b);
        }
    }
    // A WAN with a source router and no card above it gets its Core card.
    let mut cores: Vec<String> = Vec::new();
    // Core card → MikroTik sum, or None when one of its WANs has no MikroTik rate.
    let mut core_live: Vec<(String, Option<f64>)> = Vec::new();
    for (card, node, router, _) in &wans {
        let Some(r) = router else { continue };
        if out.iter().any(|x| &x.to == card) || edges.iter().any(|(_, b)| b == card) {
            continue;
        }
        let core = core_id(r);
        let leaving = || out.iter().filter(|x| &x.from == card);
        // What the WAN passes on, so the WAN card keeps "<allocated> of <capacity>".
        let value: f64 = leaving().map(|x| x.value).sum();
        // MikroTik rate of the WAN when fresh, else the LibreQoS sum that leaves it.
        let mikrotik = i.card_live.iter().find(|(c, _)| c == card).map(|(_, v)| *v);
        let live = mikrotik.or_else(|| leaving().filter_map(|x| x.live).reduce(|a, b| a + b));
        match core_live.iter_mut().find(|(c, _)| *c == core) {
            Some((_, v)) => *v = v.zip(mikrotik).map(|(a, b)| a + b),
            None => core_live.push((core.clone(), mikrotik)),
        }
        let wan = Some(node.clone());
        push(&mut out, &core, card, &wan, value, live);
        edge(&mut edges, &core, card);
        if !cores.contains(&core) {
            cores.push(core);
        }
    }
    let distros: Vec<String> = {
        let mut d: Vec<String> = out
            .iter()
            .filter(|x| x.from.starts_with("distro:"))
            .map(|x| x.from.clone())
            .collect();
        d.dedup();
        d.sort();
        d.dedup();
        d
    };
    let last_wan = i
        .cards
        .iter()
        .rposition(|c| wan_cards.contains(&c.as_str()))
        .map_or(0, |p| p + 1);
    let mut cards = cores;
    cards.extend(i.cards[..last_wan].iter().cloned());
    cards.push(LQOS.to_string());
    cards.extend(distros);
    cards.extend(i.cards[last_wan..].iter().cloned());
    i.cards = cards;
    i.segments = out;
    i.edges = edges;
    // A Core card shows a MikroTik value only when every WAN below it has one.
    i.card_live
        .extend(core_live.into_iter().filter_map(|(c, v)| v.map(|v| (c, v))));
    // Fixed columns for WANs and groups, also without a Core or Distro card before them.
    let wan_col = usize::from(i.cards.iter().any(|c| c.starts_with("core:")));
    let distro = i.cards.iter().any(|c| c.starts_with("distro:")) || !router_cards.is_empty();
    i.floor = wan_cards.iter().map(|c| (c.to_string(), wan_col)).collect();
    i.floor.extend(
        s.nodes
            .iter()
            .filter(|n| n.kind == "group")
            .map(|n| (card_of(n).to_string(), wan_col + 2 + usize::from(distro))),
    );
    i
}

/// `order`: the card order of the last layout, for stable columns.
pub fn layout(input: &Input, order: &[String]) -> Sankey {
    let service_of = |to: &str| -> Option<String> {
        to.strip_prefix("tier:")
            .or_else(|| {
                input
                    .segments
                    .iter()
                    .map(|s| (&s.from, &s.to))
                    .chain(input.edges.iter().map(|(a, b)| (a, b)))
                    .filter(|(a, _)| *a == to)
                    .find_map(|(_, b)| b.strip_prefix("tier:"))
            })
            .map(str::to_string)
    };
    use std::collections::{BTreeMap, HashMap};
    let n = input.cards.len();
    let index: HashMap<&str, usize> = input
        .cards
        .iter()
        .enumerate()
        .map(|(i, c)| (c.as_str(), i))
        .collect();
    let edge = |s: &Segment| Some((*index.get(s.from.as_str())?, *index.get(s.to.as_str())?));
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    let structure = input
        .edges
        .iter()
        .filter_map(|(a, b)| Some((*index.get(a.as_str())?, *index.get(b.as_str())?)));
    for (a, b) in input.segments.iter().filter_map(edge).chain(structure) {
        if a != b && !succ[a].contains(&b) {
            succ[a].push(b);
        }
    }
    // Remove back edges (depth-first, in card order). 0 = new, 1 = on the stack, 2 = done.
    let mut state = vec![0u8; n];
    let mut back: Vec<(usize, usize)> = Vec::new();
    for root in 0..n {
        if state[root] != 0 {
            continue;
        }
        let mut stack = vec![(root, 0usize)];
        state[root] = 1;
        while let Some((v, i)) = stack.pop() {
            if let Some(&w) = succ[v].get(i) {
                stack.push((v, i + 1));
                match state[w] {
                    0 => {
                        state[w] = 1;
                        stack.push((w, 0));
                    }
                    1 => back.push((v, w)),
                    _ => {}
                }
            } else {
                state[v] = 2;
            }
        }
    }
    let cycle = !back.is_empty();
    let forward = |a: usize, b: usize| a != b && !back.contains(&(a, b));
    // Longest path from each card's floor: relax the acyclic edges at most n times.
    let mut column: Vec<usize> = input
        .cards
        .iter()
        .map(|c| {
            input
                .floor
                .iter()
                .find(|(f, _)| f == c)
                .map_or(0, |(_, col)| *col)
        })
        .collect();
    for _ in 0..n {
        let mut changed = false;
        for a in 0..n {
            for &b in &succ[a] {
                if forward(a, b) && column[b] < column[a] + 1 {
                    column[b] = column[a] + 1;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let segments: Vec<(usize, usize, &Segment)> = input
        .segments
        .iter()
        .filter_map(|s| edge(s).map(|(a, b)| (a, b, s)))
        .filter(|(a, b, _)| forward(*a, *b))
        .collect();
    let (mut inflow, mut outflow) = (vec![0.0f64; n], vec![0.0f64; n]);
    for (a, b, s) in &segments {
        outflow[*a] += s.value.max(0.0);
        inflow[*b] += s.value.max(0.0);
    }
    let value: Vec<f64> = (0..n).map(|i| inflow[i].max(outflow[i])).collect();
    let columns = column.iter().max().map_or(0, |m| m + 1);
    let mut totals = vec![0.0f64; columns];
    for i in 0..n {
        totals[column[i]] += value[i];
    }
    let top = totals.iter().copied().fold(0.0, f64::max);
    let scale = if top > 0.0 { MAX_BAND / top } else { 0.0 };
    let height: Vec<f64> = value.iter().map(|v| (v * scale).max(MIN_H)).collect();
    // Order and stack each column, left to right.
    let rank: HashMap<&str, usize> = order
        .iter()
        .enumerate()
        .map(|(i, c)| (c.as_str(), i))
        .collect();
    let band = |v: f64| v.max(0.0) * scale;
    // A lane for each column that a ribbon skips: (segment, column) → top.
    let mut lane_y: HashMap<(usize, usize), f64> = HashMap::new();
    let mut y = vec![0.0f64; n];
    for c in 0..columns {
        let mut members: Vec<(usize, f64)> = (0..n)
            .filter(|i| column[*i] == c)
            .map(|i| {
                let (mut sum, mut weight) = (0.0, 0.0);
                for (a, b, s) in &segments {
                    if *b == i && column[*a] < c {
                        let w = s.value.max(0.0) + 1e-9;
                        sum += (y[*a] + height[*a] / 2.0) * w;
                        weight += w;
                    }
                }
                (i, if weight > 0.0 { sum / weight } else { 0.0 })
            })
            .collect();
        members.sort_by(|(a, ya), (b, yb)| {
            let ra = rank
                .get(input.cards[*a].as_str())
                .copied()
                .unwrap_or(usize::MAX);
            let rb = rank
                .get(input.cards[*b].as_str())
                .copied()
                .unwrap_or(usize::MAX);
            ra.cmp(&rb)
                .then(ya.total_cmp(yb))
                .then(input.cards[*a].cmp(&input.cards[*b]))
        });
        let mut at = 0.0;
        for (i, _) in members {
            y[i] = at;
            at += height[i] + GAP;
        }
        // Lanes go below the cards of the column, in the order of their source height.
        let mut lanes: Vec<(usize, f64)> = segments
            .iter()
            .enumerate()
            .filter(|(_, (a, b, _))| column[*a] < c && c < column[*b])
            .map(|(k, (a, _, _))| (k, y[*a]))
            .collect();
        lanes.sort_by(|p, q| p.1.total_cmp(&q.1).then(p.0.cmp(&q.0)));
        for (k, _) in lanes {
            lane_y.insert((k, c), at);
            at += band(segments[k].2.value) + GAP;
        }
    }
    let x = |i: usize| column[i] as f64 * (CARD_W + COL_GAP);
    // Stack the stream ends on each card edge: WAN order (None last), then the far card height.
    let wan_rank = |w: &Option<String>| match w {
        Some(w) => input
            .wans
            .iter()
            .position(|x| x == w)
            .unwrap_or(input.wans.len()),
        None => usize::MAX,
    };
    let mut out_order: Vec<usize> = (0..segments.len()).collect();
    out_order.sort_by(|p, q| {
        let (a, b, s) = segments[*p];
        let (a2, b2, s2) = segments[*q];
        a.cmp(&a2)
            .then(wan_rank(&s.wan).cmp(&wan_rank(&s2.wan)))
            .then(y[b].total_cmp(&y[b2]))
    });
    let mut in_order: Vec<usize> = (0..segments.len()).collect();
    in_order.sort_by(|p, q| {
        let (a, b, s) = segments[*p];
        let (a2, b2, s2) = segments[*q];
        b.cmp(&b2)
            .then(wan_rank(&s.wan).cmp(&wan_rank(&s2.wan)))
            .then(y[a].total_cmp(&y[a2]))
    });
    let band = |i: usize| band(segments[i].2.value);
    let mut start = vec![0.0f64; segments.len()];
    let mut end = vec![0.0f64; segments.len()];
    let mut cursor: BTreeMap<usize, f64> = BTreeMap::new();
    for &i in &out_order {
        let a = segments[i].0;
        let c = cursor
            .entry(a)
            .or_insert(y[a] + (height[a] - outflow[a] * scale) / 2.0);
        start[i] = *c;
        *c += band(i);
    }
    cursor.clear();
    for &i in &in_order {
        let b = segments[i].1;
        let c = cursor
            .entry(b)
            .or_insert(y[b] + (height[b] - inflow[b] * scale) / 2.0);
        end[i] = *c;
        *c += band(i);
    }
    let mut ribbons: Vec<Ribbon> = segments
        .iter()
        .enumerate()
        .map(|(i, (a, b, s))| {
            let (x0, x1) = (x(*a) + CARD_W, x(*b));
            let (y0a, y1a, h) = (start[i], end[i], band(i));
            let lanes: Vec<(usize, f64, f64)> = (column[*a] + 1..column[*b])
                .map(|c| (c, lane_y[&(i, c)], h))
                .collect();
            let lane_x = |c: usize| c as f64 * (CARD_W + COL_GAP);
            // A band of height `h`, top-aligned in the ribbon: top edge forward through each
            // lane, bottom edge back.
            // `o`: the offset of the band from the top edge of the ribbon.
            let shape = |o: f64, h: f64| {
                let (y0a, y1a) = (y0a + o, y1a + o);
                let (mut d, mut cx, mut cy) = (format!("M{x0},{y0a}"), x0, y0a);
                for &(c, ly, _) in &lanes {
                    let ly = ly + o;
                    let (lx, mid) = (lane_x(c), (cx + lane_x(c)) / 2.0);
                    d += &format!(" C{mid},{cy} {mid},{ly} {lx},{ly} L{},{ly}", lx + CARD_W);
                    (cx, cy) = (lx + CARD_W, ly);
                }
                let mid = (cx + x1) / 2.0;
                d += &format!(" C{mid},{cy} {mid},{y1a} {x1},{y1a} L{x1},{}", y1a + h);
                (cx, cy) = (x1, y1a + h);
                for &(c, ly, _) in lanes.iter().rev() {
                    let ly = ly + o;
                    let (rx, mid) = (lane_x(c) + CARD_W, (cx + lane_x(c) + CARD_W) / 2.0);
                    d += &format!(
                        " C{mid},{cy} {mid},{} {rx},{} L{},{}",
                        ly + h,
                        ly + h,
                        rx - CARD_W,
                        ly + h
                    );
                    (cx, cy) = (rx - CARD_W, ly + h);
                }
                let mid = (cx + x0) / 2.0;
                d += &format!(" C{mid},{cy} {mid},{} {x0},{} Z", y0a + h, y0a + h);
                d
            };
            let live_h = match s.live {
                Some(l) if s.value > 0.0 && l.is_finite() => h * (l.max(0.0) / s.value).min(1.0),
                _ => 0.0,
            };
            Ribbon {
                from: s.from.clone(),
                to: s.to.clone(),
                wan: s.wan.clone(),
                value: s.value,
                live: s.live,
                d: shape(0.0, h),
                live_h,
                // The live band is centered in its ribbon, where the eye follows the flow.
                d_live: (live_h > 0.0).then(|| shape((h - live_h) / 2.0, live_h)),
                lanes,
                service: service_of(&s.to),
            }
        })
        .collect();
    ribbons.sort_by_key(|r| wan_rank(&r.wan));
    let cards: Vec<CardBox> = (0..n)
        .map(|i| CardBox {
            id: input.cards[i].clone(),
            column: column[i],
            x: x(i),
            y: y[i],
            w: CARD_W,
            h: height[i],
            value: value[i],
        })
        .collect();
    let lanes_bottom = lane_y
        .iter()
        .map(|(&(k, _), &top)| top + band(k))
        .fold(0.0, f64::max);
    let bounds = cards.iter().fold([0.0, 0.0, 0.0, lanes_bottom], |b, c| {
        [b[0], b[1], b[2].max(c.x + c.w), b[3].max(c.y + c.h)]
    });
    Sankey {
        cards,
        ribbons,
        columns,
        cycle,
        bounds,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use web_contract::topology::{Flow, FlowThroughput, Node, Source};

    fn seg(from: &str, to: &str, wan: Option<&str>, value: f64) -> Segment {
        Segment {
            from: from.into(),
            to: to.into(),
            wan: wan.map(str::to_string),
            value,
            live: None,
        }
    }

    fn live(cards: &[&str], segments: Vec<Segment>, wans: &[&str]) -> Input {
        Input {
            cards: cards.iter().map(|c| c.to_string()).collect(),
            segments,
            edges: Vec::new(),
            wans: wans.iter().map(|w| w.to_string()).collect(),
            metric: Metric::Capacity,
            card_live: Vec::new(),
            floor: Vec::new(),
        }
    }

    fn card<'a>(s: &'a Sankey, id: &str) -> &'a CardBox {
        s.cards.iter().find(|c| c.id == id).unwrap()
    }

    /// The card IDs of one column, top to bottom.
    fn column(s: &Sankey, n: usize) -> Vec<String> {
        let mut c: Vec<&CardBox> = s.cards.iter().filter(|c| c.column == n).collect();
        c.sort_by(|a, b| a.y.total_cmp(&b.y));
        c.into_iter().map(|c| c.id.clone()).collect()
    }

    /// The `(top, bottom)` of each ribbon end on one card edge: `right` for outgoing ribbons.
    fn ends(s: &Sankey, id: &str, right: bool) -> Vec<(f64, f64, Option<String>)> {
        let numbers = |d: &str| -> Vec<f64> {
            d.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
                .filter_map(|t| t.parse().ok())
                .collect()
        };
        let mut out: Vec<(f64, f64, Option<String>)> = s
            .ribbons
            .iter()
            .filter(|r| if right { r.from == id } else { r.to == id })
            .map(|r| {
                // M x0 y0a C .. .. .. .. x1 y1a L x1 y1b C .. .. .. .. x0 y0b Z
                let n = numbers(&r.d);
                if right {
                    (n[1], n[15], r.wan.clone())
                } else {
                    (n[7], n[9], r.wan.clone())
                }
            })
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out
    }

    fn chain() -> Input {
        live(
            &["core", "wan-1", "lqos", "distro", "grp", "grp-b"],
            vec![
                seg("core", "wan-1", Some("wan-1"), 30.0),
                seg("wan-1", "lqos", Some("wan-1"), 30.0),
                seg("lqos", "distro", Some("wan-1"), 30.0),
                seg("distro", "grp", Some("wan-1"), 20.0),
                seg("distro", "grp-b", Some("wan-1"), 0.0),
                seg("wan-1", "grp-b", Some("wan-1"), 0.0),
            ],
            &["wan-1"],
        )
    }

    #[test]
    fn columns_follow_the_longest_path() {
        let s = layout(&chain(), &[]);
        let cols: Vec<usize> = ["core", "wan-1", "lqos", "distro", "grp", "grp-b"]
            .iter()
            .map(|id| card(&s, id).column)
            .collect();
        assert_eq!(cols, [0, 1, 2, 3, 4, 4], "grp-b takes its longest path");
        assert_eq!(s.columns, 5);
        assert!(!s.cycle);
        assert_eq!(card(&s, "lqos").x, 2.0 * (CARD_W + COL_GAP));
    }

    #[test]
    fn bands_fill_card_edges_without_overlap() {
        let input = live(
            &["wan-1", "wan-2", "distro", "a", "b"],
            vec![
                seg("wan-1", "distro", Some("wan-1"), 40.0),
                seg("wan-2", "distro", Some("wan-2"), 20.0),
                seg("distro", "a", Some("wan-1"), 30.0),
                seg("distro", "a", Some("wan-2"), 15.0),
                seg("distro", "b", Some("wan-1"), 10.0),
                seg("distro", "b", Some("wan-2"), 5.0),
            ],
            &["wan-1", "wan-2"],
        );
        let s = layout(&input, &[]);
        let d = card(&s, "distro");
        assert_eq!(d.value, 60.0);
        let scale = MAX_BAND / 60.0;
        for right in [false, true] {
            let e = ends(&s, "distro", right);
            let total: f64 = e.iter().map(|(t, b, _)| b - t).sum();
            assert!((total - 60.0 * scale).abs() < 1e-6, "{right}: {e:?}");
            for w in e.windows(2) {
                assert!(w[0].1 <= w[1].0 + 1e-9, "overlap {w:?}");
            }
            assert!(e[0].0 >= d.y - 1e-9 && e.last().unwrap().1 <= d.y + d.h + 1e-9);
        }
    }

    #[test]
    fn streams_stack_in_wan_order_with_none_last() {
        let input = live(
            &["src", "dst"],
            vec![
                seg("src", "dst", None, 5.0),
                seg("src", "dst", Some("wan-2"), 5.0),
                seg("src", "dst", Some("wan-1"), 5.0),
            ],
            &["wan-1", "wan-2"],
        );
        let s = layout(&input, &[]);
        let wans: Vec<Option<String>> = ends(&s, "src", true).into_iter().map(|e| e.2).collect();
        assert_eq!(wans, [Some("wan-1".into()), Some("wan-2".into()), None]);
    }

    #[test]
    fn a_cycle_stops_and_sets_the_flag() {
        let input = live(
            &["a", "b"],
            vec![seg("a", "b", None, 1.0), seg("b", "a", None, 1.0)],
            &[],
        );
        let s = layout(&input, &[]);
        assert!(s.cycle);
        assert_eq!(s.cards.len(), 2);
        assert_eq!((card(&s, "a").column, card(&s, "b").column), (0, 1));
    }

    #[test]
    fn order_is_stable_between_refreshes() {
        // Without an order, barycenters put y (child of the top WAN) above x.
        let input = live(
            &["w1", "w2", "x", "y"],
            vec![seg("w1", "y", None, 10.0), seg("w2", "x", None, 10.0)],
            &[],
        );
        assert_eq!(column(&layout(&input, &[]), 1), ["y", "x"]);
        // The order of the last layout wins, so a refresh does not move cards.
        let order: Vec<String> = ["w1", "w2", "x", "y"].map(String::from).to_vec();
        assert_eq!(column(&layout(&input, &order), 1), ["x", "y"]);
        // A new card goes after the known ones.
        let mut more = input.clone();
        more.cards.push("z".into());
        more.segments.push(seg("w1", "z", None, 1.0));
        assert_eq!(column(&layout(&more, &order), 1), ["x", "y", "z"]);
    }

    #[test]
    fn a_zero_value_card_keeps_the_minimum_height() {
        let s = layout(&chain(), &[]);
        assert_eq!(card(&s, "grp-b").h, MIN_H);
        let lonely = layout(&live(&["alone"], vec![], &[]), &[]);
        assert_eq!(card(&lonely, "alone").h, MIN_H);
    }

    fn summary() -> TopologySummary {
        let node = |id: &str,
                    parent: Option<&str>,
                    kind: &str,
                    source: Option<&str>,
                    card: &str|
         -> Node {
            serde_json::from_value(json!({"id": id, "name": id, "parent": parent, "kind": kind,
                "source_id": source, "capacity": {"mode": "automatic"}, "alias": false,
                "calculated_mbps": null, "exported_mbps": null, "members": null, "card_id": card}))
            .unwrap()
        };
        let source = |id: &str, access: &str| -> Source {
            serde_json::from_value(
                json!({"id": id, "name": id, "kind": "subscribers", "access": access}),
            )
            .unwrap()
        };
        TopologySummary {
            nodes: vec![
                node("wan-1", None, "wan", None, ""),
                node(
                    "ppp-1",
                    Some("wan-1"),
                    "group",
                    Some("src-ppp"),
                    "source:src-ppp",
                ),
                node(
                    "dhcp-1",
                    Some("wan-1"),
                    "group",
                    Some("src-dhcp"),
                    "source:src-dhcp",
                ),
            ],
            flows: vec![
                Flow {
                    from: "wan-1".into(),
                    to: "source:src-ppp".into(),
                    subscribers: 7,
                },
                Flow {
                    from: "wan-1".into(),
                    to: "source:src-dhcp".into(),
                    subscribers: 3,
                },
            ],
            sources: vec![source("src-ppp", "ppp"), source("src-dhcp", "dhcp")],
            ..Default::default()
        }
    }

    fn throughput(stale: bool) -> TopologyThroughput {
        let f = |from: &str, to: &str, mbps: u64| FlowThroughput {
            from: from.into(),
            to: to.into(),
            wan: Some("wan-1".into()),
            down_bps: mbps * 1_000_000,
            up_bps: 0,
            source: web_contract::topology::SOURCE_LIBREQOS.into(),
        };
        TopologyThroughput {
            updated: 1,
            stale,
            complete: !stale,
            flows: vec![
                f("wan-1", "source:src-ppp", 40),
                f("wan-1", "source:src-dhcp", 12),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn without_capacity_the_ribbons_count_subscribers() {
        // `summary()` has no calculated or exported rates.
        for t in [None, Some(throughput(false)), Some(throughput(true))] {
            let i = input(&summary(), t.as_ref());
            assert_eq!(i.metric, Metric::Subscribers);
            assert!(
                i.segments
                    .iter()
                    .all(|s| s.wan.is_none() && s.live.is_none())
            );
            assert!(
                // One stream for each WAN into LibreQoS: 7 PPPoE + 3 DHCP subscribers.
                i.segments.contains(&seg("wan-1", LQOS, None, 10.0))
                    && i.segments.contains(&seg(LQOS, "source:src-ppp", None, 7.0))
            );
            assert!(
                i.segments
                    .contains(&seg("source:src-ppp", "tier:ppp", None, 7.0))
            );
        }
    }

    /// WAN 1 (1000 Mbps) and WAN 2 (500 Mbps) above two copies of router R (400 and 100 Mbps),
    /// each above one instance of the PPP group G (300 and 100 Mbps).
    fn capacity_summary() -> TopologySummary {
        let node = |id: &str,
                    parent: Option<&str>,
                    kind: &str,
                    source: Option<&str>,
                    card: &str,
                    mbps: f64|
         -> Node {
            serde_json::from_value(json!({"id": id, "name": id, "parent": parent, "kind": kind,
                "source_id": source, "capacity": {"mode": "automatic"}, "alias": false,
                "calculated_mbps": [mbps, mbps / 2.0], "exported_mbps": null, "members": null, "card_id": card}))
            .unwrap()
        };
        let source: Source = serde_json::from_value(
            json!({"id": "src-ppp", "name": "src-ppp", "kind": "subscribers", "access": "ppp"}),
        )
        .unwrap();
        TopologySummary {
            nodes: vec![
                node("wan-1", None, "wan", None, "", 1000.0),
                node("wan-2", None, "wan", None, "", 500.0),
                node("r1", Some("wan-1"), "intermediate", None, "router:r", 400.0),
                node("r2", Some("wan-2"), "intermediate", None, "router:r", 100.0),
                node(
                    "g1",
                    Some("r1"),
                    "group",
                    Some("src-ppp"),
                    "source:g",
                    300.0,
                ),
                node(
                    "g2",
                    Some("r2"),
                    "group",
                    Some("src-ppp"),
                    "source:g",
                    100.0,
                ),
            ],
            sources: vec![source],
            ..Default::default()
        }
    }

    /// From, to, WAN, capacity, live.
    type Stream<'a> = (&'a str, &'a str, Option<&'a str>, f64, Option<f64>);

    fn flows(i: &Input) -> Vec<Stream<'_>> {
        i.segments
            .iter()
            .map(|s| {
                (
                    s.from.as_str(),
                    s.to.as_str(),
                    s.wan.as_deref(),
                    s.value,
                    s.live,
                )
            })
            .collect()
    }

    #[test]
    fn ribbons_carry_the_configured_capacity_of_each_wan() {
        let i = input(&capacity_summary(), None);
        assert_eq!(i.metric, Metric::Capacity);
        let got = flows(&i);
        for want in [
            ("wan-1", LQOS, Some("wan-1"), 400.0, None),
            (LQOS, "router:r", Some("wan-1"), 400.0, None),
            ("wan-2", LQOS, Some("wan-2"), 100.0, None),
            (LQOS, "router:r", Some("wan-2"), 100.0, None),
            ("router:r", "source:g", Some("wan-1"), 300.0, None),
            ("router:r", "source:g", Some("wan-2"), 100.0, None),
            ("source:g", "tier:ppp", Some("wan-1"), 300.0, None),
            ("source:g", "tier:ppp", Some("wan-2"), 100.0, None),
        ] {
            assert!(got.contains(&want), "{want:?} in {got:?}");
        }
        // Each WAN → router stream now passes LibreQoS: two more segments.
        assert_eq!(got.len(), 8);
    }

    #[test]
    fn live_traffic_attaches_to_its_capacity_ribbon() {
        let f = |from: &str, to: &str, mbps: u64| FlowThroughput {
            from: from.into(),
            to: to.into(),
            wan: Some("wan-1".into()),
            down_bps: mbps * 1_000_000,
            up_bps: 0,
            source: web_contract::topology::SOURCE_LIBREQOS.into(),
        };
        let mut t = TopologyThroughput {
            updated: 1,
            complete: true,
            flows: vec![f("wan-1", "router:r", 120), f("router:r", "source:g", 90)],
            ..Default::default()
        };
        let with_live = input(&capacity_summary(), Some(&t));
        let got = flows(&with_live);
        assert!(got.contains(&("wan-1", LQOS, Some("wan-1"), 400.0, Some(120.0))));
        assert!(got.contains(&(LQOS, "router:r", Some("wan-1"), 400.0, Some(120.0))));
        assert!(got.contains(&("source:g", "tier:ppp", Some("wan-1"), 300.0, Some(90.0))));
        assert!(got.contains(&(LQOS, "router:r", Some("wan-2"), 100.0, None)));
        t.stale = true;
        let i = input(&capacity_summary(), Some(&t));
        assert_eq!(
            i.metric,
            Metric::Capacity,
            "a stale sample keeps the capacity"
        );
        assert!(i.segments.iter().all(|s| s.live.is_none()));
    }

    /// `capacity_summary()` with a `core` card above `wan-1`.
    fn core_summary() -> TopologySummary {
        let mut s = capacity_summary();
        s.nodes.push(
            serde_json::from_value(json!({"id": "core", "name": "core", "parent": null,
                "kind": "intermediate", "source_id": null, "capacity": {"mode": "automatic"},
                "alias": false, "calculated_mbps": null, "exported_mbps": null, "members": null,
                "card_id": "core"}))
            .unwrap(),
        );
        s.nodes[0].parent = Some("core".into());
        s
    }

    fn sourced(from: &str, to: &str, mbps: u64, source: &str) -> FlowThroughput {
        FlowThroughput {
            from: from.into(),
            to: to.into(),
            wan: Some("wan-1".into()),
            down_bps: mbps * 1_000_000,
            up_bps: 0,
            source: source.into(),
        }
    }

    #[test]
    fn live_flows_follow_their_own_source_freshness() {
        use web_contract::topology::{SOURCE_LIBREQOS, SOURCE_MIKROTIK};
        let mut t = TopologyThroughput {
            updated: 1,
            stale: true,
            wan_stale: false,
            flows: vec![
                sourced("core", "wan-1", 50, SOURCE_MIKROTIK),
                sourced("wan-1", "router:r", 30, SOURCE_LIBREQOS),
            ],
            ..Default::default()
        };
        let i = input(&core_summary(), Some(&t));
        let got = flows(&i);
        assert!(
            got.contains(&("core", "wan-1", Some("wan-1"), 1000.0, Some(50.0))),
            "{got:?}"
        );
        assert!(
            got.contains(&(LQOS, "router:r", Some("wan-1"), 400.0, None)),
            "{got:?}"
        );
        t.wan_stale = true;
        let i = input(&core_summary(), Some(&t));
        let got = flows(&i);
        assert!(got.iter().all(|s| s.4.is_none()), "{got:?}");
    }

    #[test]
    fn a_wan_card_takes_its_mikrotik_rate() {
        use web_contract::topology::{NodeThroughput, SOURCE_LIBREQOS, SOURCE_MIKROTIK};
        let n = |id: &str, mbps: u64, source: &str| NodeThroughput {
            node_id: id.into(),
            down_bps: mbps * 1_000_000,
            up_bps: 0,
            hosts: 0,
            rtt_ms: None,
            source: source.into(),
        };
        let mut t = TopologyThroughput {
            updated: 1,
            nodes: vec![n("wan-2", 40, SOURCE_MIKROTIK), n("g1", 9, SOURCE_LIBREQOS)],
            ..Default::default()
        };
        let i = input(&capacity_summary(), Some(&t));
        assert_eq!(i.card_live, vec![("wan-2".to_string(), 40.0)]);
        t.wan_stale = true;
        assert!(input(&capacity_summary(), Some(&t)).card_live.is_empty());
    }

    /// The y of the first point of a path: "M x,y ...".
    fn first_y(d: &str) -> f64 {
        d.trim_start_matches('M')
            .split([',', ' '])
            .nth(1)
            .unwrap()
            .parse()
            .unwrap()
    }

    #[test]
    fn live_band_is_centered_in_its_ribbon() {
        let mut input = live(&["a", "b"], vec![seg("a", "b", None, 400.0)], &[]);
        input.metric = Metric::Capacity;
        input.segments[0].live = Some(100.0);
        let s = layout(&input, &[]);
        let r = &s.ribbons[0];
        let h = MAX_BAND;
        assert!((r.live_h - h / 4.0).abs() < 1e-9);
        let expected = first_y(&r.d) + (h - r.live_h) / 2.0;
        assert!(
            (first_y(r.d_live.as_deref().unwrap()) - expected).abs() < 1e-9,
            "the live band sits in the middle of its ribbon"
        );
    }

    fn lit_of(s: &Sankey, card: &str) -> Vec<(String, String)> {
        let mut v: Vec<_> = lit(s, card)
            .into_iter()
            .map(|i| (s.ribbons[i].from.clone(), s.ribbons[i].to.clone()))
            .collect();
        v.sort();
        v
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.to_string(), b.to_string())
    }

    fn streams() -> Sankey {
        layout(
            &live(
                &["w1", "w2", "l", "d1", "d2", "p"],
                vec![
                    seg("w1", "l", Some("w1"), 10.0),
                    seg("w2", "l", Some("w2"), 10.0),
                    seg("l", "d1", Some("w1"), 10.0),
                    seg("l", "d2", Some("w2"), 10.0),
                    seg("d1", "p", Some("w1"), 10.0),
                ],
                &["w1", "w2"],
            ),
            &[],
        )
    }

    #[test]
    fn a_selected_middle_card_lights_up_and_down() {
        let s = streams();
        assert_eq!(
            lit_of(&s, "d1"),
            vec![pair("d1", "p"), pair("l", "d1"), pair("w1", "l")]
        );
        assert_eq!(
            lit_of(&s, "l").len(),
            5,
            "a shared card lights every stream through it"
        );
    }

    #[test]
    fn a_selected_wan_lights_only_its_streams() {
        let s = streams();
        assert_eq!(lit_of(&s, "w2"), vec![pair("l", "d2"), pair("w2", "l")]);
    }

    #[test]
    fn the_live_band_fills_its_share_of_the_ribbon() {
        let mut input = live(
            &["a", "b", "c"],
            vec![seg("a", "b", None, 400.0), seg("a", "c", None, 50.0)],
            &[],
        );
        input.metric = Metric::Capacity;
        input.segments[0].live = Some(100.0);
        input.segments[1].live = Some(80.0);
        let s = layout(&input, &[]);
        let scale = MAX_BAND / 450.0;
        let r = |to: &str| s.ribbons.iter().find(|r| r.to == to).unwrap();
        assert!(
            (r("b").live_h - 400.0 * scale / 4.0).abs() < 1e-9,
            "a quarter of the ribbon"
        );
        assert!(
            (r("c").live_h - 50.0 * scale).abs() < 1e-9,
            "more live than capacity fills it once"
        );
        assert!(r("b").d_live.as_deref().is_some_and(|d| d.ends_with('Z')));
        let none = layout(
            &live(&["a", "b"], vec![seg("a", "b", None, 10.0)], &[]),
            &[],
        );
        assert_eq!(
            (none.ribbons[0].live_h, none.ribbons[0].d_live.is_none()),
            (0.0, true)
        );
    }

    /// WAN → distro → PPP group, and a DHCP group right below the WAN. The live sample has only
    /// the PPP hosts.
    fn mixed() -> (TopologySummary, TopologyThroughput) {
        let node = |id: &str, parent: Option<&str>, kind: &str, source: Option<&str>| -> Node {
            serde_json::from_value(json!({"id": id, "name": id, "parent": parent, "kind": kind,
                "source_id": source, "capacity": {"mode": "automatic"}, "alias": false,
                "calculated_mbps": null, "exported_mbps": null, "members": null, "card_id": ""}))
            .unwrap()
        };
        let source = |id: &str, access: &str| -> Source {
            serde_json::from_value(
                json!({"id": id, "name": id, "kind": "subscribers", "access": access}),
            )
            .unwrap()
        };
        let summary = TopologySummary {
            nodes: vec![
                node("wan-1", None, "wan", None),
                node("distro", Some("wan-1"), "intermediate", None),
                node("ppp-1", Some("distro"), "group", Some("src-ppp")),
                node("dhcp-1", Some("wan-1"), "group", Some("src-dhcp")),
            ],
            flows: vec![
                Flow {
                    from: "wan-1".into(),
                    to: "distro".into(),
                    subscribers: 4,
                },
                Flow {
                    from: "distro".into(),
                    to: "ppp-1".into(),
                    subscribers: 4,
                },
                Flow {
                    from: "wan-1".into(),
                    to: "dhcp-1".into(),
                    subscribers: 2,
                },
            ],
            sources: vec![source("src-ppp", "ppp"), source("src-dhcp", "dhcp")],
            ..Default::default()
        };
        let f = |from: &str, to: &str| FlowThroughput {
            from: from.into(),
            to: to.into(),
            wan: Some("wan-1".into()),
            down_bps: 30_000_000,
            up_bps: 0,
            source: web_contract::topology::SOURCE_LIBREQOS.into(),
        };
        let live = TopologyThroughput {
            updated: 1,
            complete: true,
            flows: vec![f("wan-1", "distro"), f("distro", "ppp-1")],
            ..Default::default()
        };
        (summary, live)
    }

    fn columns(s: &Sankey) -> Vec<(String, usize)> {
        let mut c: Vec<(String, usize)> =
            s.cards.iter().map(|c| (c.id.clone(), c.column)).collect();
        c.sort();
        c
    }

    #[test]
    fn columns_do_not_depend_on_the_live_sample() {
        let (summary, live) = mixed();
        let with_hosts = layout(&input(&summary, Some(&live)), &[]);
        let stale = TopologyThroughput {
            stale: true,
            ..live.clone()
        };
        let without = layout(&input(&summary, Some(&stale)), &[]);
        assert_eq!(columns(&with_hosts), columns(&without));
        assert_eq!(
            card(&with_hosts, "dhcp-1").column,
            2,
            "an idle group keeps its column (after the LibreQoS column)"
        );
        assert!(
            with_hosts.cards.iter().any(|c| c.id == "tier:dhcp"),
            "an idle tier keeps its card"
        );
    }

    #[test]
    fn ribbons_into_profile_and_service_cards_carry_their_service() {
        let (summary, live) = mixed();
        let s = layout(&input(&summary, Some(&live)), &[]);
        let service = |from: &str, to: &str| {
            s.ribbons
                .iter()
                .find(|r| r.from == from && r.to == to)
                .unwrap_or_else(|| panic!("no ribbon {from} -> {to}"))
                .service
                .clone()
        };
        assert_eq!(service("distro", "ppp-1").as_deref(), Some("ppp"));
        assert_eq!(service("ppp-1", "tier:ppp").as_deref(), Some("ppp"));
        assert_eq!(service("dhcp-1", "tier:dhcp").as_deref(), Some("dhcp"));
        assert_eq!(service("wan-1", LQOS), None, "a WAN stream has no service");
    }

    #[test]
    fn ribbons_that_skip_a_column_pass_beside_its_cards() {
        let input = live(
            &["w", "r", "g", "t"],
            vec![
                seg("w", "r", None, 10.0),
                seg("r", "g", None, 10.0),
                seg("g", "t", None, 10.0),
                seg("w", "t", None, 5.0),
            ],
            &[],
        );
        let s = layout(&input, &[]);
        let long = s
            .ribbons
            .iter()
            .find(|r| r.from == "w" && r.to == "t")
            .unwrap();
        assert_eq!(long.lanes.iter().map(|l| l.0).collect::<Vec<_>>(), [1, 2]);
        for (column, top, height) in &long.lanes {
            for c in s.cards.iter().filter(|c| c.column == *column) {
                assert!(
                    top + height <= c.y + 1e-9 || c.y + c.h <= *top + 1e-9,
                    "lane {column} crosses {}",
                    c.id
                );
            }
        }
        assert!(s.bounds[3] >= long.lanes.iter().map(|l| l.1 + l.2).fold(0.0, f64::max));
    }

    /// Production shape (2026-11-24): each WAN has one copy of a display-only router (fixed
    /// 100000 Mbps, no calculated rate), and groups below it with calculated rates.
    #[test]
    fn a_display_only_router_carries_what_its_children_get() {
        let node = |id: &str,
                    parent: Option<&str>,
                    kind: &str,
                    card: &str,
                    calc: Option<f64>,
                    excluded: bool|
         -> Node {
            serde_json::from_value(json!({"id": id, "name": id, "parent": parent, "kind": kind,
                "source_id": null, "capacity": {"mode": "fixed", "down_mbps": 100000, "up_mbps": 100000, "factor_percent": null},
                "alias": false, "calculated_mbps": calc.map(|c| [c, c]), "exported_mbps": null,
                "members": null, "card_id": card, "tree_excluded": excluded}))
            .unwrap()
        };
        let summary = TopologySummary {
            nodes: vec![
                node("wan-1", None, "wan", "wan-1", Some(320.0), false),
                node("wan-2", None, "wan", "wan-2", Some(320.0), false),
                node("r1", Some("wan-1"), "intermediate", "router:d", None, true),
                node("r2", Some("wan-2"), "intermediate", "router:d", None, true),
                node("g1", Some("r1"), "group", "source:a", Some(100.0), false),
                node("g2", Some("r1"), "group", "source:b", None, false),
                node("g3", Some("r1"), "group", "source:c", Some(107.5), false),
                node("g4", Some("r2"), "group", "source:a", Some(35.0), false),
            ],
            ..Default::default()
        };
        let i = input(&summary, None);
        let got = flows(&i);
        assert!(
            got.contains(&(LQOS, "router:d", Some("wan-1"), 207.5, None)),
            "{got:?}"
        );
        assert!(
            got.contains(&(LQOS, "router:d", Some("wan-2"), 35.0, None)),
            "{got:?}"
        );
        assert!(got.contains(&("router:d", "source:a", Some("wan-1"), 100.0, None)));
        assert!(got.contains(&("router:d", "source:a", Some("wan-2"), 35.0, None)));
        // A shaped node keeps its own calculated rate, even when its children get less.
        let mut shaped = summary.clone();
        shaped.nodes[2] = node(
            "r1",
            Some("wan-1"),
            "intermediate",
            "router:d",
            Some(250.0),
            false,
        );
        let shaped_input = input(&shaped, None);
        let got = flows(&shaped_input)
            .into_iter()
            .map(|f| (f.0, f.1, f.2, f.3))
            .collect::<Vec<_>>();
        assert!(
            got.contains(&(LQOS, "router:d", Some("wan-1"), 250.0)),
            "{got:?}"
        );
    }

    // --- Phase 3: the layered columns ---

    /// WAN nodes with WAN sources on routers, groups with subscriber sources on routers.
    /// `wans`: (node, card, source router, capacity). `groups`: (node, parent, card, source
    /// router, capacity).
    fn layered_summary(
        wans: &[(&str, &str, Option<&str>, f64)],
        groups: &[(&str, &str, &str, Option<&str>, f64)],
    ) -> TopologySummary {
        let mut nodes: Vec<Node> = Vec::new();
        let mut sources: Vec<Source> = Vec::new();
        for (id, card, router, mbps) in wans {
            let src = format!("src-{id}");
            nodes.push(serde_json::from_value(json!({"id": id, "name": id, "parent": null, "kind": "wan",
                "source_id": src, "capacity": {"mode": "automatic"}, "alias": false,
                "calculated_mbps": [mbps, mbps / 2.0], "exported_mbps": null, "members": null, "card_id": card})).unwrap());
            sources.push(
                serde_json::from_value(
                    json!({"id": src, "name": src, "kind": "wan", "router_id": router}),
                )
                .unwrap(),
            );
        }
        for (id, parent, card, router, mbps) in groups {
            let src = format!("src-{card}");
            nodes.push(serde_json::from_value(json!({"id": id, "name": id, "parent": parent, "kind": "group",
                "source_id": src, "capacity": {"mode": "automatic"}, "alias": false,
                "calculated_mbps": [mbps, mbps / 2.0], "exported_mbps": null, "members": null, "card_id": card})).unwrap());
            if !sources.iter().any(|s| s.id == src) {
                sources.push(
                    serde_json::from_value(json!({"id": src, "name": src, "kind": "subscribers",
                    "router_id": router, "access": "ppp"}))
                    .unwrap(),
                );
            }
        }
        TopologySummary {
            nodes,
            sources,
            ..Default::default()
        }
    }

    #[test]
    fn six_columns_in_order() {
        let s = layered_summary(
            &[("wan-1", "wan-1", Some("r0"), 1000.0)],
            &[("g1", "wan-1", "source:g", Some("r1"), 300.0)],
        );
        let k = layout(&input(&s, None), &[]);
        let cols: Vec<usize> = [
            core_id("r0").as_str(),
            "wan-1",
            LQOS,
            distro_id("r1").as_str(),
            "source:g",
            "tier:ppp",
        ]
        .iter()
        .map(|id| card(&k, id).column)
        .collect();
        assert_eq!(cols, [0, 1, 2, 3, 4, 5]);
    }

    #[test]
    fn streams_keep_their_wan_through_the_new_cards() {
        let s = layered_summary(
            &[
                ("wan-1", "wan-1", Some("r0"), 1000.0),
                ("wan-2", "wan-2", Some("r0"), 500.0),
            ],
            &[
                ("g1", "wan-1", "source:g", Some("r1"), 300.0),
                ("g2", "wan-2", "source:g", Some("r1"), 100.0),
            ],
        );
        let t = TopologyThroughput {
            updated: 1,
            flows: vec![FlowThroughput {
                from: "wan-1".into(),
                to: "source:g".into(),
                wan: Some("wan-1".into()),
                down_bps: 90_000_000,
                up_bps: 0,
                source: web_contract::topology::SOURCE_LIBREQOS.into(),
            }],
            ..Default::default()
        };
        let i = input(&s, Some(&t));
        let got = flows(&i);
        let d = distro_id("r1");
        assert!(
            got.contains(&("wan-1", LQOS, Some("wan-1"), 300.0, Some(90.0))),
            "{got:?}"
        );
        assert!(
            got.contains(&(LQOS, d.as_str(), Some("wan-1"), 300.0, Some(90.0))),
            "{got:?}"
        );
        assert!(
            got.contains(&(LQOS, d.as_str(), Some("wan-2"), 100.0, None)),
            "{got:?}"
        );
        assert!(
            got.contains(&(d.as_str(), "source:g", Some("wan-1"), 300.0, Some(90.0))),
            "{got:?}"
        );
        // The MikroTik WAN rate is not fresh here: the core stream carries the LibreQoS sum.
        assert!(
            got.contains(&(
                core_id("r0").as_str(),
                "wan-1",
                Some("wan-1"),
                300.0,
                Some(90.0)
            )),
            "{got:?}"
        );
    }

    #[test]
    fn two_core_routers_get_one_core_card_each() {
        let s = layered_summary(
            &[
                ("wan-1", "wan-1", Some("r0"), 1000.0),
                ("wan-2", "wan-2", Some("r9"), 500.0),
            ],
            &[
                ("g1", "wan-1", "source:g", Some("r1"), 300.0),
                ("g2", "wan-2", "source:g", Some("r1"), 100.0),
            ],
        );
        let got = flows(&input(&s, None))
            .into_iter()
            .map(|f| (f.0.to_string(), f.1.to_string()))
            .collect::<Vec<_>>();
        assert!(got.contains(&(core_id("r0"), "wan-1".into())));
        assert!(got.contains(&(core_id("r9"), "wan-2".into())));
        assert!(!got.contains(&(core_id("r0"), "wan-2".into())));
    }

    #[test]
    fn an_existing_router_card_is_the_distro_column() {
        let i = input(&capacity_summary(), None);
        assert!(
            i.cards.iter().all(|c| !c.starts_with("distro:")),
            "{:?}",
            i.cards
        );
        assert!(flows(&i).iter().any(|f| f.0 == LQOS && f.1 == "router:r"));
    }

    #[test]
    fn a_wan_without_a_source_router_has_no_core_card() {
        let s = layered_summary(
            &[("wan-1", "wan-1", None, 1000.0)],
            &[("g1", "wan-1", "source:g", Some("r1"), 300.0)],
        );
        assert!(
            input(&s, None)
                .cards
                .iter()
                .all(|c| !c.starts_with("core:"))
        );
    }

    #[test]
    fn a_group_without_a_source_router_goes_straight_from_libreqos() {
        let s = layered_summary(
            &[("wan-1", "wan-1", Some("r0"), 1000.0)],
            &[("g1", "wan-1", "source:g", None, 300.0)],
        );
        let i = input(&s, None);
        assert!(i.cards.iter().all(|c| !c.starts_with("distro:")));
        assert!(flows(&i).iter().any(|f| f.0 == LQOS && f.1 == "source:g"));
    }

    #[test]
    fn without_wan_cards_there_is_no_libreqos_card() {
        let s = layered_summary(&[], &[("g1", "", "source:g", Some("r1"), 300.0)]);
        assert!(!input(&s, None).cards.iter().any(|c| c == LQOS));
    }

    #[test]
    fn in_equals_out_for_libreqos_and_distro() {
        let s = layered_summary(
            &[
                ("wan-1", "wan-1", Some("r0"), 1000.0),
                ("wan-2", "wan-2", Some("r0"), 500.0),
            ],
            &[
                ("g1", "wan-1", "source:g", Some("r1"), 300.0),
                ("g2", "wan-2", "source:h", Some("r1"), 100.0),
            ],
        );
        let i = input(&s, None);
        for id in [
            LQOS.to_string(),
            distro_id("r1"),
            "wan-1".to_string(),
            "wan-2".to_string(),
        ] {
            let inflow: f64 = i
                .segments
                .iter()
                .filter(|x| x.to == id)
                .map(|x| x.value)
                .sum();
            let outflow: f64 = i
                .segments
                .iter()
                .filter(|x| x.from == id)
                .map(|x| x.value)
                .sum();
            assert_eq!(inflow, outflow, "{id}");
        }
    }

    #[test]
    fn without_capacity_the_six_columns_count_subscribers() {
        let mut s = layered_summary(
            &[("wan-1", "wan-1", Some("r0"), 1000.0)],
            &[("g1", "wan-1", "source:g", Some("r1"), 300.0)],
        );
        for n in &mut s.nodes {
            n.calculated_mbps = None;
        }
        s.flows = vec![Flow {
            from: "wan-1".into(),
            to: "source:g".into(),
            subscribers: 7,
        }];
        let i = input(&s, None);
        assert_eq!(i.metric, Metric::Subscribers);
        let k = layout(&i, &[]);
        assert_eq!(card(&k, LQOS).column, 2);
        assert_eq!(card(&k, &distro_id("r1")).column, 3);
        assert!(flows(&i).contains(&(LQOS, distro_id("r1").as_str(), None, 7.0, None)));
    }

    #[test]
    fn a_core_card_takes_the_mikrotik_rate_only_when_all_its_wans_have_one() {
        use web_contract::topology::{NodeThroughput, SOURCE_MIKROTIK};
        let n = |id: &str, mbps: u64| NodeThroughput {
            node_id: id.into(),
            down_bps: mbps * 1_000_000,
            up_bps: 0,
            hosts: 0,
            rtt_ms: None,
            source: SOURCE_MIKROTIK.into(),
        };
        let s = layered_summary(
            &[
                ("wan-1", "wan-1", Some("r0"), 1000.0),
                ("wan-2", "wan-2", Some("r0"), 500.0),
            ],
            &[("g1", "wan-1", "source:g", Some("r1"), 300.0)],
        );
        let mut t = TopologyThroughput {
            updated: 1,
            nodes: vec![n("wan-1", 40), n("wan-2", 10)],
            ..Default::default()
        };
        let core = |t: &TopologyThroughput| {
            input(&s, Some(t))
                .card_live
                .into_iter()
                .find(|(c, _)| *c == core_id("r0"))
                .map(|(_, v)| v)
        };
        assert_eq!(core(&t), Some(50.0), "the sum of the WAN MikroTik rates");
        t.nodes.pop();
        assert_eq!(
            core(&t),
            None,
            "one WAN without a MikroTik rate: not a MikroTik value"
        );
    }

    #[test]
    fn wan_and_group_cards_keep_their_columns_without_a_router() {
        let s = layered_summary(
            &[
                ("wan-1", "wan-1", Some("r0"), 1000.0),
                ("wan-2", "wan-2", None, 500.0),
            ],
            &[
                ("g1", "wan-1", "source:a", Some("r1"), 300.0),
                ("g2", "wan-2", "source:b", None, 100.0),
            ],
        );
        let k = layout(&input(&s, None), &[]);
        assert_eq!(
            card(&k, "wan-2").column,
            1,
            "a WAN without a router in the WAN column"
        );
        assert_eq!(
            card(&k, "source:b").column,
            4,
            "a group without a router in the group column"
        );
        assert_eq!(card(&k, "source:a").column, 4);
        assert_eq!(card(&k, "tier:ppp").column, 5);
    }

    #[test]
    fn a_router_without_sources_waits_in_the_distro_column() {
        let s = layered_summary(
            &[("wan-1", "wan-1", Some("r0"), 1000.0)],
            &[("g1", "wan-1", "source:g", Some("r1"), 300.0)],
        );
        let routers = ["r0", "r1", "r2"].map(String::from);
        let i = with_pending(input(&s, None), &s, &routers);
        let pending: Vec<&String> = i
            .cards
            .iter()
            .filter(|c| c.starts_with("distro:"))
            .collect();
        assert_eq!(
            pending,
            [&distro_id("r1"), &distro_id("r2")],
            "r0 is Core, r1 is Distro"
        );
        let k = layout(&i, &[]);
        assert_eq!(card(&k, &distro_id("r2")).column, 3);
        assert_eq!(card(&k, &distro_id("r2")).h, MIN_H);
        assert!(
            k.ribbons
                .iter()
                .all(|r| r.from != distro_id("r2") && r.to != distro_id("r2"))
        );
        // Without a flow the router waits in the first column.
        let empty = with_pending(input(&TopologySummary::default(), None), &s, &routers);
        assert_eq!(card(&layout(&empty, &[]), &distro_id("r2")).column, 0);
    }

    #[test]
    fn a_subscriber_route_passes_libreqos_and_its_distro() {
        let s = layered_summary(
            &[("wan-1", "wan-1", Some("r0"), 1000.0)],
            &[("g1", "wan-1", "source:g", Some("r1"), 300.0)],
        );
        let i = input(&s, None);
        let want: Vec<String> = vec![
            "wan-1".into(),
            LQOS.into(),
            distro_id("r1"),
            "source:g".into(),
        ];
        assert_eq!(route(&i, "wan-1", "source:g"), Some(want));
    }

    #[test]
    fn no_route_without_a_path() {
        let s = layered_summary(
            &[("wan-1", "wan-1", Some("r0"), 1000.0)],
            &[("g1", "wan-1", "source:g", Some("r1"), 300.0)],
        );
        let i = input(&s, None);
        assert_eq!(
            route(&i, "source:g", "wan-1"),
            None,
            "streams have a direction"
        );
        assert_eq!(route(&i, "wan-1", "missing"), None);
    }

    #[test]
    fn the_thread_is_one_path_through_the_cards() {
        let s = layered_summary(
            &[("wan-1", "wan-1", Some("r0"), 1000.0)],
            &[("g1", "wan-1", "source:g", Some("r1"), 300.0)],
        );
        let i = input(&s, None);
        let k = layout(&i, &[]);
        let ids = route(&i, "wan-1", "source:g").unwrap();
        let d = thread(&k, &ids).unwrap();
        let w = card(&k, "wan-1");
        assert!(
            d.starts_with(&format!("M{},{}", w.x + w.w, w.y + w.h / 2.0)),
            "{d}"
        );
        assert_eq!(d.matches('C').count(), 3, "one curve for each card pair");
        let missing = [ids[0].clone(), "missing".to_string()];
        assert_eq!(thread(&k, &missing), None);
    }

    #[test]
    fn the_service_of_a_profile_comes_from_its_stream() {
        let mut i = input(&mixed().0, None);
        assert_eq!(tier_of(&i, "dhcp-1").as_deref(), Some("tier:dhcp"));
        assert_eq!(tier_of(&i, "ppp-1").as_deref(), Some("tier:ppp"));
        i.segments.retain(|s| s.from != "ppp-1");
        i.edges.retain(|(a, _)| a != "ppp-1");
        assert_eq!(tier_of(&i, "ppp-1"), None, "no stream to a service card");
    }

    #[test]
    fn the_libreqos_card_takes_the_fresh_bridge_total() {
        let s = layered_summary(
            &[("wan-1", "wan-1", Some("r0"), 1000.0)],
            &[("g1", "wan-1", "source:g", Some("r1"), 300.0)],
        );
        let mut t = TopologyThroughput {
            updated: 1,
            bridge_bps: Some([66_565_320, 5_494_696]),
            ..Default::default()
        };
        let i = input(&s, Some(&t));
        assert!(
            i.card_live.contains(&(LQOS.to_string(), 66.56532)),
            "{:?}",
            i.card_live
        );
        t.bridge_bps = None;
        assert!(!input(&s, Some(&t)).card_live.iter().any(|(c, _)| c == LQOS));
    }
}
