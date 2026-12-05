//! Build network.json and ShapedDevices.csv rows from the collected clients.

use crate::collect::{Client, Kind};
use crate::memory::{Entry, Memory, mem_key};
use crate::settings::Settings;
use crate::speed::{Rate, circuit_rates, fmt_rate, parse_rate, round3};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Row {
    #[serde(rename = "Circuit ID")]
    pub circuit_id: String,
    #[serde(rename = "Circuit Name")]
    pub circuit_name: String,
    #[serde(rename = "Device ID")]
    pub device_id: String,
    #[serde(rename = "Device Name")]
    pub device_name: String,
    #[serde(rename = "Parent Node")]
    pub parent_node: String,
    #[serde(rename = "Parent Node ID")]
    pub parent_node_id: String,
    #[serde(rename = "Anchor Node ID")]
    pub anchor_node_id: String,
    #[serde(rename = "MAC")]
    pub mac: String,
    #[serde(rename = "IPv4")]
    pub ipv4: String,
    #[serde(rename = "IPv6")]
    pub ipv6: String,
    #[serde(rename = "Download Min Mbps")]
    pub down_min: String,
    #[serde(rename = "Upload Min Mbps")]
    pub up_min: String,
    #[serde(rename = "Download Max Mbps")]
    pub down_max: String,
    #[serde(rename = "Upload Max Mbps")]
    pub up_max: String,
    #[serde(rename = "Comment")]
    pub comment: String,
    #[serde(skip)]
    pub kind: Option<Kind>,
}

pub struct Output {
    pub network: Value,
    pub rows: Vec<Row>,
    pub warnings: Vec<String>,
}

const NODE_FLOOR: f64 = 0.2;

fn client_row(c: &Client, min_pct: f64, circuit_id: &str, device_id: &str) -> Row {
    let r = circuit_rates(c.max, min_pct);
    Row {
        circuit_id: circuit_id.into(),
        circuit_name: c.circuit_name.clone(),
        device_id: device_id.into(),
        device_name: c.device_name.clone(),
        parent_node: c.node.clone(),
        parent_node_id: c.node_id.clone(),
        anchor_node_id: String::new(),
        mac: c.mac.clone(),
        ipv4: c.ipv4.clone(),
        ipv6: String::new(),
        down_min: fmt_rate(r.down_min),
        up_min: fmt_rate(r.up_min),
        down_max: fmt_rate(r.down_max),
        up_max: fmt_rate(r.up_max),
        comment: c.comment.clone(),
        kind: Some(c.kind),
    }
}

/// Memory changes only when this returns Ok.
pub fn build(s: &Settings, clients: &[Client], mem: &mut Memory, now: u64) -> Result<Output> {
    let mut work = mem.clone();
    let out = build_on(s, clients, &mut work, now)?;
    *mem = work;
    Ok(out)
}

fn build_on(s: &Settings, clients: &[Client], mem: &mut Memory, now: u64) -> Result<Output> {
    let mut warnings = Vec::new();

    // Duplicate IPv4: the first router in settings wins, then the first client.
    let rank = |c: &Client| {
        s.router
            .iter()
            .position(|r| r.name == c.router)
            .unwrap_or(usize::MAX)
    };
    let mut order: Vec<&Client> = clients.iter().collect();
    order.sort_by_key(|c| rank(c)); // stable
    let mut ips: BTreeMap<&str, &Client> = BTreeMap::new();
    let mut kept: Vec<&Client> = Vec::new();
    for c in order {
        if !c.ipv4.is_empty() {
            if let Some(w) = ips.get(c.ipv4.as_str()) {
                warnings.push(format!(
                    "duplicate IPv4 {}: {} ({}) kept, {} ({}) dropped",
                    c.ipv4, w.circuit_name, w.router, c.circuit_name, c.router
                ));
                continue;
            }
            ips.insert(&c.ipv4, c);
        }
        kept.push(c);
    }

    // Refresh memory: seen clients get a new row, old unseen ones expire.
    let mut seen = HashSet::new();
    for c in kept {
        let key = mem_key(c);
        let (cid, did) = match mem.entries.get(&key) {
            Some(e) => (e.circuit_id.clone(), e.device_id.clone()),
            None => {
                let cid = mem.new_id()?;
                let mut did = mem.new_id()?;
                while did == cid {
                    did = mem.new_id()?;
                }
                (cid, did)
            }
        };
        let row = client_row(c, s.speed.min_pct, &cid, &did);
        mem.entries.insert(
            key.clone(),
            Entry {
                circuit_id: cid,
                device_id: did,
                last_seen: now,
                row: Some(row),
                max: c.max,
                node: c.node.clone(),
                node_id: c.node_id.clone(),
                kind: c.kind,
            },
        );
        seen.insert(key);
    }
    let grace = s.runtime.grace_seconds;
    mem.entries
        .retain(|k, e| seen.contains(k) || now.saturating_sub(e.last_seen) <= grace);

    // Rows and node sums from every entry that has a row.
    let mut rows = Vec::new();
    let mut nodes: BTreeMap<String, (String, Kind, Rate, &str)> = BTreeMap::new();
    // One owner per address: the newest last_seen (a live client has `now`),
    // then the first router in settings, then key order.
    let router_rank = |k: &str| {
        let name = k.split('|').nth(1).unwrap_or("");
        s.router
            .iter()
            .position(|r| r.name == name)
            .unwrap_or(usize::MAX)
    };
    let mut owner: BTreeMap<&str, &String> = BTreeMap::new();
    for (k, e) in &mem.entries {
        let Some(r) = &e.row else { continue };
        if r.ipv4.is_empty() {
            continue;
        }
        let prio =
            |k: &String, e: &Entry| (std::cmp::Reverse(e.last_seen), router_rank(k), k.clone());
        let better = owner
            .get(r.ipv4.as_str())
            .is_none_or(|o| prio(k, e) < prio(o, &mem.entries[*o]));
        if better {
            owner.insert(&r.ipv4, k);
        }
    }
    for (k, e) in &mem.entries {
        let Some(row) = &e.row else { continue };
        if let Some(owner) = owner.get(row.ipv4.as_str()).filter(|o| **o != k) {
            warnings.push(format!(
                "duplicate IPv4 {}: row {} dropped, {} owns it",
                row.ipv4, row.circuit_name, owner
            ));
            continue;
        }
        let n = nodes.entry(e.node.clone()).or_insert((
            e.node_id.clone(),
            e.kind,
            Rate { down: 0.0, up: 0.0 },
            k.split('|').nth(1).unwrap_or(""),
        ));
        if n.0 != e.node_id {
            bail!("node name collision: {}", e.node);
        }
        n.2.down += e.max.down;
        n.2.up += e.max.up;
        rows.push(row.clone());
    }
    rows.sort_by(|a, b| (&a.parent_node, &a.circuit_name).cmp(&(&b.parent_node, &b.circuit_name)));

    let mut network = serde_json::Map::new();
    for (name, (id, kind, sum, router)) in nodes {
        let (factor, cap) = match kind {
            Kind::Ppp => (s.capacity.pppoe_factor, &s.capacity.pppoe_cap),
            Kind::Dhcp => (s.capacity.dhcp_factor, &s.capacity.dhcp_cap),
            Kind::Hotspot => (s.capacity.hotspot_factor, &s.capacity.hotspot_cap),
        };
        let cap = parse_rate(cap);
        let rate = |v: f64, c: Option<f64>| {
            let v = v * factor;
            round3(c.map_or(v, |c| v.min(c))).max(NODE_FLOOR)
        };
        let mut node = json!({
            "children": {},
            "downloadBandwidthMbps": rate(sum.down, cap.map(|c| c.down)),
            "id": id,
            "type": "site",
            "uploadBandwidthMbps": rate(sum.up, cap.map(|c| c.up)),
        });
        if let Some(r) = s.router.iter().find(|r| r.name == router)
            && let (Some(lat), Some(lon)) = (r.latitude, r.longitude)
        {
            node["latitude"] = json!(lat);
            node["longitude"] = json!(lon);
        }
        network.insert(name, node);
    }
    Ok(Output {
        network: Value::Object(network),
        rows,
        warnings,
    })
}

/// Pretty JSON, 4 spaces, sorted keys, final newline.
pub fn render_network(v: &Value) -> String {
    use serde::Serialize;
    let mut buf = Vec::new();
    let f = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, f);
    v.serialize(&mut ser).expect("json value serializes");
    let mut s = String::from_utf8(buf).expect("json is utf-8");
    s.push('\n');
    s
}

/// The CSV header in column order.
pub const HEADER: [&str; 15] = [
    "Circuit ID",
    "Circuit Name",
    "Device ID",
    "Device Name",
    "Parent Node",
    "Parent Node ID",
    "Anchor Node ID",
    "MAC",
    "IPv4",
    "IPv6",
    "Download Min Mbps",
    "Upload Min Mbps",
    "Download Max Mbps",
    "Upload Max Mbps",
    "Comment",
];

/// CSV with the header first and `\n` line ends.
pub fn render_csv(rows: &[Row]) -> String {
    let mut w = csv::WriterBuilder::new()
        .terminator(csv::Terminator::Any(b'\n'))
        .from_writer(Vec::new());
    if rows.is_empty() {
        // serde writes the header only with a first record.
        w.write_record(HEADER).expect("write to memory");
    }
    for r in rows {
        w.serialize(r).expect("write to memory");
    }
    String::from_utf8(w.into_inner().expect("flush to memory")).expect("csv is utf-8")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::seed_from_csv;

    const EX: &str = include_str!("../settings.example.toml");

    fn settings() -> Settings {
        let mut s: Settings = toml::from_str(EX).unwrap();
        s.runtime.grace_seconds = 600;
        s.capacity.pppoe_factor = 0.215;
        s.capacity.pppoe_cap = "620M/620M".into();
        s.capacity.dhcp_factor = 1.0;
        s.capacity.dhcp_cap = String::new();
        s
    }
    fn client(router: &str, key: &str, kind: Kind, node: &str, ip: &str, mbps: f64) -> Client {
        Client {
            key: key.into(),
            kind,
            router: router.into(),
            circuit_name: key.into(),
            device_name: key.into(),
            mac: String::new(),
            ipv4: ip.into(),
            comment: String::new(),
            node: node.into(),
            node_id: format!("id-{node}"),
            max: Rate {
                down: mbps,
                up: mbps,
            },
            defaulted: false,
        }
    }

    #[test]
    fn nodes_get_the_coordinates_of_their_router() {
        let mut s = settings();
        s.router[0].latitude = Some(12.236199459585354);
        s.router[0].longitude = Some(122.02419129509887);
        s.router[1].latitude = None;
        s.router[1].longitude = None;
        let r0 = s.router[0].name.clone();
        let r1 = s.router[1].name.clone();
        let cs = vec![
            client(&r0, "a", Kind::Dhcp, "N0", "10.0.0.1", 5.0),
            client(&r1, "b", Kind::Dhcp, "N1", "10.0.0.2", 5.0),
        ];
        let o = build(&s, &cs, &mut Memory::default(), 100).unwrap();
        assert_eq!(o.network["N0"]["latitude"], 12.236199459585354);
        assert_eq!(o.network["N0"]["longitude"], 122.02419129509887);
        assert!(o.network["N1"].get("latitude").is_none());
        assert!(o.network["N1"].get("longitude").is_none());
    }

    #[test]
    fn node_rate_is_sum_times_factor_then_cap() {
        let s = settings();
        let cs: Vec<_> = (0..3)
            .map(|i| client("R", &format!("p{i}"), Kind::Ppp, "N", "", 15.0))
            .collect();
        let o = build(&s, &cs, &mut Memory::default(), 100).unwrap();
        assert_eq!(o.network["N"]["downloadBandwidthMbps"], 9.675);
        let big: Vec<_> = (0..3)
            .map(|i| client("R", &format!("p{i}"), Kind::Ppp, "N", "", 1500.0))
            .collect();
        let o = build(&s, &big, &mut Memory::default(), 100).unwrap();
        assert_eq!(o.network["N"]["uploadBandwidthMbps"], 620.0);
        assert_eq!(o.network["N"]["type"], "site");
    }

    #[test]
    fn ids_are_stable_across_cycles() {
        let s = settings();
        let cs = [client("R", "a", Kind::Dhcp, "N", "10.0.0.1", 5.0)];
        let mut m = Memory::default();
        let a = build(&s, &cs, &mut m, 100).unwrap().rows;
        let b = build(&s, &cs, &mut m, 130).unwrap().rows;
        assert_eq!(a[0].circuit_id, b[0].circuit_id);
        assert_eq!(a[0].device_id, b[0].device_id);
        assert_eq!(a[0].circuit_id.len(), 8);
        assert!(
            a[0].circuit_id
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        );
        assert_ne!(a[0].circuit_id, a[0].device_id);
    }

    #[test]
    fn seed_keeps_existing_csv_ids() {
        let s = settings();
        let csv = "Circuit ID,Circuit Name,Device ID,Device Name,Parent Node,Parent Node ID,Anchor Node ID,MAC,IPv4,IPv6,Download Min Mbps,Upload Min Mbps,Download Max Mbps,Upload Max Mbps,Comment\nHS28WN55,DHCP-CA9706C7885C,CX7DI63B,CA9706C7885C,N,id-N,,CA:97:06:C7:88:5C,10.17.0.11,,5,5,50,50,DHCP\n";
        let mut c = client("R", "x", Kind::Dhcp, "N", "10.17.0.11", 50.0);
        c.circuit_name = "DHCP-CA9706C7885C".into();
        let mut m = Memory::default();
        seed_from_csv(&mut m, csv, &[c.clone()]);
        let r = build(&s, &[c], &mut m, 100).unwrap().rows;
        assert_eq!(r[0].circuit_id, "HS28WN55");
        assert_eq!(r[0].device_id, "CX7DI63B");
    }

    #[test]
    fn seed_matches_by_mac_then_ip() {
        let csv = "Circuit ID,Circuit Name,Device ID,Device Name,Parent Node,Parent Node ID,Anchor Node ID,MAC,IPv4,IPv6,Download Min Mbps,Upload Min Mbps,Download Max Mbps,Upload Max Mbps,Comment\nA1,old,A2,d,N,i,,AA:BB,10.0.0.9,,1,1,2,2,\nB1,old2,B2,d,N,i,,CC:DD,10.0.0.8,,1,1,2,2,\n";
        let mut c1 = client("R", "n1", Kind::Dhcp, "N", "1.1.1.1", 5.0);
        c1.mac = "aa:bb".into();
        let c2 = client("R", "n2", Kind::Dhcp, "N", "10.0.0.8", 5.0);
        let mut m = Memory::default();
        seed_from_csv(&mut m, csv, &[c1.clone(), c2.clone()]);
        assert_eq!(m.entries[&mem_key(&c1)].circuit_id, "A1");
        assert_eq!(m.entries[&mem_key(&c2)].device_id, "B2");
    }

    #[test]
    fn offline_router_keeps_rows_within_grace() {
        let s = settings();
        let cs = [client("R", "a", Kind::Dhcp, "N", "10.0.0.1", 5.0)];
        let mut m = Memory::default();
        build(&s, &cs, &mut m, 1000).unwrap();
        let mut m2 = m.clone();
        let o = build(&s, &[], &mut m, 1599).unwrap();
        assert_eq!(o.rows.len(), 1);
        assert!(o.network.get("N").is_some());
        let o = build(&s, &[], &mut m2, 1601).unwrap();
        assert!(o.rows.is_empty());
        assert!(m2.entries.is_empty());
        assert!(o.network.as_object().unwrap().is_empty());
    }

    #[test]
    fn duplicate_ip_first_router_wins() {
        let mut s = settings();
        let first = s.router[0].name.clone();
        let mut two: Settings = toml::from_str(EX).unwrap();
        let mut r2 = two.router.remove(0);
        r2.name = "Second".into();
        s.router.push(r2);
        let cs = [
            client("Second", "late", Kind::Dhcp, "N", "10.0.0.1", 5.0),
            client(&first, "early", Kind::Dhcp, "N", "10.0.0.1", 5.0),
        ];
        let o = build(&s, &cs, &mut Memory::default(), 1).unwrap();
        assert_eq!(o.rows.len(), 1);
        assert_eq!(o.rows[0].circuit_name, "early");
        assert!(o.warnings[0].contains("late") && o.warnings[0].contains("10.0.0.1"));
    }

    #[test]
    fn live_client_beats_kept_row_with_same_ip() {
        let s = settings();
        let mut m = Memory::default();
        let old = client("R", "old", Kind::Dhcp, "N", "10.0.0.1", 5.0);
        build(&s, &[old], &mut m, 100).unwrap();
        let new = client("R", "new", Kind::Dhcp, "N", "10.0.0.1", 7.0);
        let o = build(&s, &[new], &mut m, 130).unwrap();
        assert_eq!(o.rows.len(), 1);
        assert_eq!(o.rows[0].circuit_name, "new");
        assert_eq!(o.network["N"]["downloadBandwidthMbps"], 7.0);
        assert!(o.warnings.iter().any(|w| w.contains("10.0.0.1")));
        assert_eq!(m.entries.len(), 2);
    }

    fn two_router_settings() -> Settings {
        let mut s = settings();
        let mut two: Settings = toml::from_str(EX).unwrap();
        let mut r2 = two.router.remove(0);
        r2.name = "Second".into();
        s.router.push(r2);
        s
    }

    #[test]
    fn dedupe_loser_in_grace_does_not_return() {
        let s = two_router_settings();
        let first = s.router[0].name.clone();
        let win = client(&first, "win", Kind::Dhcp, "N", "10.0.0.1", 5.0);
        let lose = client("Second", "lose", Kind::Dhcp, "N", "10.0.0.1", 5.0);
        let mut m = Memory::default();
        build(&s, std::slice::from_ref(&lose), &mut m, 100).unwrap();
        let ids = m.entries[&mem_key(&lose)].circuit_id.clone();
        let o = build(&s, &[win, lose.clone()], &mut m, 130).unwrap();
        assert_eq!(o.rows.len(), 1);
        assert_eq!(o.rows[0].circuit_name, "win");
        assert!(o.warnings.iter().any(|w| w.contains("10.0.0.1")));
        assert_eq!(m.entries[&mem_key(&lose)].circuit_id, ids);
    }

    #[test]
    fn two_kept_rows_same_ip_keep_newest() {
        let s = settings();
        let a = client("R", "a", Kind::Dhcp, "N", "10.0.0.1", 5.0);
        let b = client("R", "b", Kind::Dhcp, "N", "10.0.0.1", 5.0);
        let mut m = Memory::default();
        build(&s, std::slice::from_ref(&a), &mut m, 100).unwrap();
        // b takes the address later; a is not seen any more
        build(&s, std::slice::from_ref(&b), &mut m, 200).unwrap();
        m.entries.get_mut(&mem_key(&b)).unwrap().last_seen = 300;
        let o = build(&s, &[], &mut m, 400).unwrap();
        assert_eq!(o.rows.len(), 1);
        assert_eq!(o.rows[0].circuit_name, "b");
        assert!(!o.warnings.is_empty());
        assert!(m.entries.contains_key(&mem_key(&a)));
    }

    #[test]
    fn seed_name_pass_beats_earlier_mac_match() {
        let csv = "Circuit ID,Circuit Name,Device ID,Device Name,Parent Node,Parent Node ID,Anchor Node ID,MAC,IPv4,IPv6,Download Min Mbps,Upload Min Mbps,Download Max Mbps,Upload Max Mbps,Comment\nA1,second,A2,d,N,i,,AA:BB,10.0.0.9,,1,1,2,2,\n";
        let mut c1 = client("R", "first", Kind::Dhcp, "N", "", 5.0);
        c1.mac = "AA:BB".into();
        let c2 = client("R", "second", Kind::Dhcp, "N", "", 5.0);
        let mut m = Memory::default();
        let bad = seed_from_csv(&mut m, csv, &[c1.clone(), c2.clone()]);
        assert_eq!(bad, 0);
        assert_eq!(m.entries[&mem_key(&c2)].circuit_id, "A1");
        assert!(!m.entries.contains_key(&mem_key(&c1)));
    }

    #[test]
    fn seed_counts_unreadable_rows() {
        let mut m = Memory::default();
        let c = client("R", "a", Kind::Dhcp, "N", "", 5.0);
        let bad = seed_from_csv(&mut m, "Wrong,Header\n1,2\n3,4\n", &[c]);
        assert_eq!(bad, 2);
    }

    #[test]
    fn node_collision_is_an_error() {
        let s = settings();
        let a = client("R", "a", Kind::Dhcp, "N", "", 5.0);
        let mut b = client("R", "b", Kind::Dhcp, "N", "", 5.0);
        b.node_id = "other".into();
        let mut m = Memory::default();
        let e = build(&s, &[a, b], &mut m, 1).err().unwrap();
        assert!(e.to_string().contains("node name collision: N"));
        assert!(m.entries.is_empty());
    }

    #[test]
    fn empty_group_has_no_node() {
        let o = build(&settings(), &[], &mut Memory::default(), 1).unwrap();
        assert!(o.network.as_object().unwrap().is_empty());
    }

    #[test]
    fn small_node_is_floored() {
        let s = settings();
        let c = client("R", "a", Kind::Ppp, "N", "", 0.5);
        let o = build(&s, &[c], &mut Memory::default(), 1).unwrap();
        assert_eq!(o.network["N"]["downloadBandwidthMbps"], 0.2);
    }

    #[test]
    fn csv_quotes_names_with_commas_and_quotes() {
        let s = settings();
        let mut c = client("R", "a", Kind::Dhcp, "N", "10.0.0.1", 5.0);
        c.device_name = "Juan's, \"iPhone\"".into();
        let o = build(&s, &[c], &mut Memory::default(), 1).unwrap();
        let text = render_csv(&o.rows);
        let back: Vec<Row> = csv::Reader::from_reader(text.as_bytes())
            .deserialize()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(back[0].device_name, "Juan's, \"iPhone\"");
    }

    #[test]
    fn header_is_exact() {
        assert!(render_csv(&[]).starts_with("Circuit ID,Circuit Name,Device ID,Device Name,Parent Node,Parent Node ID,Anchor Node ID,MAC,IPv4,IPv6,Download Min Mbps,Upload Min Mbps,Download Max Mbps,Upload Max Mbps,Comment\n"));
        let s = settings();
        let c = client("R", "a", Kind::Dhcp, "N", "10.0.0.1", 5.0);
        let o = build(&s, &[c], &mut Memory::default(), 1).unwrap();
        assert!(render_csv(&o.rows).starts_with("Circuit ID,"));
    }

    #[test]
    fn network_renders_four_space_sorted() {
        let s = settings();
        let c = client("R", "a", Kind::Dhcp, "N", "", 200.0);
        let o = build(&s, &[c], &mut Memory::default(), 1).unwrap();
        let t = render_network(&o.network);
        assert!(t.starts_with(
            "{\n    \"N\": {\n        \"children\": {},\n        \"downloadBandwidthMbps\": 200.0,"
        ));
        assert!(t.ends_with("}\n"));
    }

    #[test]
    fn memory_save_load_round_trip() {
        let s = settings();
        let c = client("R", "a", Kind::Dhcp, "N", "10.0.0.1", 5.0);
        let mut m = Memory::default();
        build(&s, &[c], &mut m, 7).unwrap();
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("mem.json");
        assert!(Memory::load(&p).unwrap().entries.is_empty());
        m.save(&p).unwrap();
        // Row.kind is not saved; Entry.kind holds it.
        for e in m.entries.values_mut() {
            e.row.as_mut().unwrap().kind = None;
        }
        assert_eq!(Memory::load(&p).unwrap(), m);
    }
}
