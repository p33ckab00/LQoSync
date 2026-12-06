//! Render `libreqos_network.json` (LibreQoS v3 topology source `libreqos_network`, schema 2)
//! from the build output.

use crate::build::Row;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// The file name in the LibreQoS directory.
pub const LQNET_FILE: &str = "libreqos_network.json";

/// The LibreQoS topology source: `[topology] source` in `lqos.conf`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Source {
    /// `shaped_devices`: LibreQoS reads `network.json` and `ShapedDevices.csv`.
    Classic,
    /// `libreqos_network`: LibreQoS reads `libreqos_network.json`.
    Network,
    /// Another source (a CRM integration): LibreQoS reads no lqosync file.
    Other(String),
    /// The source is not known; the text tells why.
    Unknown(String),
}

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Source::Classic => f.write_str("shaped_devices"),
            Source::Network => f.write_str("libreqos_network"),
            Source::Other(s) => write!(f, "other: {s}"),
            Source::Unknown(why) => write!(f, "unknown: {why}"),
        }
    }
}

/// Read the source from `lqos.conf`. Never an error: a problem gives `Unknown`.
pub fn read_source(lqos_conf: &Path) -> Source {
    let p = lqos_conf.display();
    let text = match std::fs::read_to_string(lqos_conf) {
        Ok(t) => t,
        Err(e) => return Source::Unknown(format!("cannot read {p}: {e}")),
    };
    let table: toml::Table = match toml::from_str(&text) {
        Ok(t) => t,
        Err(e) => return Source::Unknown(format!("{p} is not TOML: {}", e.message())),
    };
    match table
        .get("topology")
        .and_then(|t| t.get("source"))
        .and_then(|s| s.as_str())
    {
        Some("shaped_devices") => Source::Classic,
        Some("libreqos_network") => Source::Network,
        Some(other) => Source::Other(other.into()),
        None => Source::Unknown(format!("{p} has no [topology] source")),
    }
}

/// The document text (pretty JSON, final newline) and the warnings for circuits left out.
/// The form and the key order are the ones `lqos_setup migrate-classic-topology` makes
/// from the same pair. Serialized from borrowed structs: no JSON value tree.
pub fn render_libreqos_network(network: &Value, rows: &[Row]) -> (String, Vec<String>) {
    let mut warnings = Vec::new();
    let topology: Vec<Site> = network
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, n)| {
            let (down, up) = (&n["downloadBandwidthMbps"], &n["uploadBandwidthMbps"]);
            Site {
                id: &n["id"],
                kind: "site",
                name,
                latitude: n.get("latitude"),
                longitude: n.get("longitude"),
                rate: RatePlan {
                    commit_down_mbps: down,
                    commit_up_mbps: up,
                    ceil_down_mbps: down,
                    ceil_up_mbps: up,
                },
            }
        })
        .collect();

    let mut sorted: Vec<&Row> = rows.iter().collect();
    sorted.sort_unstable_by(|a, b| a.circuit_id.cmp(&b.circuit_id));
    // shortcut: one row is one circuit with one device (lqosync makes one device per circuit);
    // group the rows by circuit ID if that changes.
    let valid: Vec<(&Row, Vec<String>, RatePlan<f64>)> = sorted
        .into_iter()
        .filter_map(|r| {
            let parts = prefixes(r).zip(plan(r)).map(|(p, plan)| (r, p, plan));
            if parts.is_none() {
                warnings.push(format!(
                    "circuit {} ({}) has no IPv4 or a bad rate; it is not in {LQNET_FILE}",
                    r.circuit_name, r.circuit_id
                ));
            }
            parts
        })
        .collect();
    let circuits: Vec<Circuit> = valid
        .iter()
        .map(|(r, prefixes, plan)| Circuit {
            id: &r.circuit_id,
            parent: &r.parent_node_id,
            display_name: &r.circuit_name,
            plan: *plan,
            devices: [Device {
                id: &r.device_id,
                name: &r.device_name,
                mac: &r.mac,
                ipv4: prefixes,
                ipv6: [],
                comment: &r.comment,
            }],
            matching: Match {
                prefixes,
                vni: (),
                vlan: (),
                label: (),
            },
        })
        .collect();

    let doc = Doc {
        schema_version: 2,
        matching: TopMatch {
            mode: "ip",
            steering_vlans: [],
        },
        topology,
        circuits,
    };
    // About 640 bytes for each circuit in the pretty form.
    let mut buf = Vec::with_capacity(512 + rows.len() * 640);
    serde_json::to_writer_pretty(&mut buf, &doc).expect("document serializes");
    buf.push(b'\n');
    (String::from_utf8(buf).expect("json is utf-8"), warnings)
}

/// The rows of a `libreqos_network.json` text: the reverse of `render_libreqos_network`.
/// It gives the IDs when lqosync has no other copy. Text that is not a document gives no rows.
pub fn rows_from_libreqos_network(text: &str) -> Vec<Row> {
    let Ok(doc) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let num = |v: &Value| v.as_f64().map(crate::speed::fmt_rate).unwrap_or_default();
    let names: std::collections::HashMap<&str, &str> = (doc["topology"].as_array().into_iter())
        .flatten()
        .filter_map(|n| Some((n["id"].as_str()?, n["name"].as_str()?)))
        .collect();
    (doc["circuits"].as_array().into_iter())
        .flatten()
        .filter_map(|c| {
            let d = c["devices"].get(0)?;
            let parent = c["parent"].as_str().unwrap_or_default();
            let ipv4: Vec<&str> = (d["ipv4"].as_array().into_iter())
                .flatten()
                .filter_map(|p| p.as_str())
                .map(|p| p.strip_suffix("/32").unwrap_or(p))
                .collect();
            let plan = &c["plan"];
            Some(Row {
                circuit_id: s(&c["id"]),
                circuit_name: s(&c["display_name"]),
                device_id: s(&d["id"]),
                device_name: s(&d["name"]),
                parent_node: names.get(parent).copied().unwrap_or_default().to_string(),
                parent_node_id: parent.to_string(),
                anchor_node_id: String::new(),
                mac: s(&d["mac"]),
                ipv4: ipv4.join(", "),
                ipv6: String::new(),
                down_min: num(&plan["commit_down_mbps"]),
                up_min: num(&plan["commit_up_mbps"]),
                down_max: num(&plan["ceil_down_mbps"]),
                up_max: num(&plan["ceil_up_mbps"]),
                comment: s(&d["comment"]),
                kind: None,
            })
        })
        .collect()
}

/// The IPv4 prefixes of a row (`/32` added to a bare address). None when there is none:
/// LibreQoS rejects a device without IPs, and with it the whole file.
fn prefixes(r: &Row) -> Option<Vec<String>> {
    let p: Vec<String> = r
        .ipv4
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.contains('/') {
                s.to_string()
            } else {
                format!("{s}/32")
            }
        })
        .collect();
    (!p.is_empty()).then_some(p)
}

/// Min is commit, Max is ceil. None when a rate is not a number.
fn plan(r: &Row) -> Option<RatePlan<f64>> {
    // "NaN" and "inf" parse as f64; LibreQoS would reject all of the file for them.
    let rate = |s: &str| s.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    Some(RatePlan {
        commit_down_mbps: rate(&r.down_min)?,
        commit_up_mbps: rate(&r.up_min)?,
        ceil_down_mbps: rate(&r.down_max)?,
        ceil_up_mbps: rate(&r.up_max)?,
    })
}

// The schema 2 document. Field order is the key order in the file.

#[derive(Serialize)]
struct Doc<'a> {
    schema_version: u8,
    #[serde(rename = "match")]
    matching: TopMatch,
    topology: Vec<Site<'a>>,
    circuits: Vec<Circuit<'a>>,
}

#[derive(Serialize)]
struct TopMatch {
    mode: &'static str,
    steering_vlans: [u16; 0],
}

#[derive(Serialize, Clone, Copy)]
struct RatePlan<T> {
    commit_down_mbps: T,
    commit_up_mbps: T,
    ceil_down_mbps: T,
    ceil_up_mbps: T,
}

#[derive(Serialize)]
struct Site<'a> {
    id: &'a Value,
    #[serde(rename = "type")]
    kind: &'static str,
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    latitude: Option<&'a Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    longitude: Option<&'a Value>,
    rate: RatePlan<&'a Value>,
}

#[derive(Serialize)]
struct Circuit<'a> {
    id: &'a str,
    parent: &'a str,
    display_name: &'a str,
    plan: RatePlan<f64>,
    devices: [Device<'a>; 1],
    #[serde(rename = "match")]
    matching: Match<'a>,
}

/// LibreQoS leaves out an empty MAC and an empty comment.
#[derive(Serialize)]
struct Device<'a> {
    id: &'a str,
    name: &'a str,
    #[serde(skip_serializing_if = "is_empty")]
    mac: &'a str,
    ipv4: &'a [String],
    ipv6: [u8; 0],
    #[serde(skip_serializing_if = "is_empty")]
    comment: &'a str,
}

/// `()` writes `null`.
#[derive(Serialize)]
struct Match<'a> {
    prefixes: &'a [String],
    vni: (),
    vlan: (),
    label: (),
}

fn is_empty(s: &&str) -> bool {
    s.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Row;
    use serde_json::{Value, json};

    const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/lqnet");

    fn fixture() -> (Value, Vec<Row>) {
        let net = std::fs::read_to_string(format!("{DIR}/network.json")).unwrap();
        let csv = std::fs::read_to_string(format!("{DIR}/ShapedDevices.csv")).unwrap();
        let rows = csv::Reader::from_reader(csv.as_bytes())
            .deserialize()
            .map(|r| r.unwrap())
            .collect();
        (serde_json::from_str(&net).unwrap(), rows)
    }

    /// JSON equality where numbers compare as f32: the LibreQoS migration holds rates and
    /// coordinates as f32 (0.2 prints as 0.20000000298023224), lqosync writes the exact value.
    fn same(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Object(x), Value::Object(y)) => {
                x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
            }
            (Value::Array(x), Value::Array(y)) => {
                x.len() == y.len() && x.iter().zip(y).all(|(v, w)| same(v, w))
            }
            (Value::Number(x), Value::Number(y)) => {
                x.as_f64().map(|v| v as f32) == y.as_f64().map(|v| v as f32)
            }
            _ => a == b,
        }
    }

    #[test]
    fn matches_libreqos_migration_output() {
        let (net, rows) = fixture();
        let (text, warnings) = render_libreqos_network(&net, &rows);
        let want: Value =
            serde_json::from_str(&std::fs::read_to_string(format!("{DIR}/expected.json")).unwrap())
                .unwrap();
        let got: Value = serde_json::from_str(&text).unwrap();
        assert!(same(&got, &want), "got:\n{text}");
        assert!(warnings.is_empty());
    }

    #[test]
    fn row_without_ipv4_is_skipped_with_warning() {
        let (net, mut rows) = fixture();
        rows.truncate(2);
        rows[1].ipv4.clear();
        let (text, warnings) = render_libreqos_network(&net, &rows);
        let got: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(got["circuits"].as_array().unwrap().len(), 1);
        assert_eq!(got["circuits"][0]["id"], "C0000001");
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("PPP-user2"));
    }

    #[test]
    fn row_with_a_rate_that_is_not_finite_is_skipped() {
        let (net, mut rows) = fixture();
        rows.truncate(2);
        rows[1].down_max = "NaN".into();
        rows[0].up_min = "inf".into();
        let (text, warnings) = render_libreqos_network(&net, &rows);
        let got: Value = serde_json::from_str(&text).unwrap();
        assert!(got["circuits"].as_array().unwrap().is_empty(), "{text}");
        assert_eq!(warnings.len(), 2);
    }

    #[test]
    fn rows_come_back_from_the_document() {
        let (net, rows) = fixture();
        let (text, _) = render_libreqos_network(&net, &rows);
        let mut back = rows_from_libreqos_network(&text);
        let mut want = rows.clone();
        back.sort_by(|a, b| a.circuit_id.cmp(&b.circuit_id));
        want.sort_by(|a, b| a.circuit_id.cmp(&b.circuit_id));
        assert_eq!(back.len(), want.len());
        for (b, w) in back.iter().zip(&want) {
            assert_eq!(
                (&b.circuit_id, &b.circuit_name, &b.device_id, &b.device_name),
                (&w.circuit_id, &w.circuit_name, &w.device_id, &w.device_name)
            );
            assert_eq!(
                (&b.parent_node, &b.parent_node_id),
                (&w.parent_node, &w.parent_node_id)
            );
            assert_eq!((&b.mac, &b.ipv4, &b.comment), (&w.mac, &w.ipv4, &w.comment));
            let num = |s: &str| s.parse::<f64>().unwrap();
            assert_eq!(num(&b.down_max), num(&w.down_max));
            assert_eq!(num(&b.up_min), num(&w.up_min));
        }
        assert!(rows_from_libreqos_network("not json").is_empty());
    }

    #[test]
    fn render_is_stable_for_row_order() {
        let (net, mut rows) = fixture();
        let (a, _) = render_libreqos_network(&net, &rows);
        rows.reverse();
        let (b, _) = render_libreqos_network(&net, &rows);
        assert_eq!(a, b);
        assert!(a.ends_with("}\n"));
    }

    fn conf(text: Option<&str>) -> (tempfile::TempDir, std::path::PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("lqos.conf");
        if let Some(t) = text {
            std::fs::write(&p, t).unwrap();
        }
        (d, p)
    }

    #[test]
    fn read_source_classic() {
        let (_d, p) = conf(Some(
            "lqos_directory = \"/x\"\n[topology]\nsource = \"shaped_devices\"\n",
        ));
        assert_eq!(read_source(&p), Source::Classic);
    }

    #[test]
    fn read_source_network() {
        let (_d, p) = conf(Some("[topology]\nsource = \"libreqos_network\"\n"));
        assert_eq!(read_source(&p), Source::Network);
    }

    #[test]
    fn read_source_other() {
        let (_d, p) = conf(Some("[topology]\nsource = \"uisp\"\n"));
        assert_eq!(read_source(&p), Source::Other("uisp".into()));
    }

    #[test]
    fn read_source_missing_file_is_unknown() {
        let (_d, p) = conf(None);
        let Source::Unknown(why) = read_source(&p) else {
            panic!("not unknown")
        };
        assert!(why.contains("lqos.conf"), "{why}");
    }

    #[test]
    fn read_source_bad_toml_is_unknown() {
        let (_d, p) = conf(Some("[topology\nsource ="));
        let Source::Unknown(why) = read_source(&p) else {
            panic!("not unknown")
        };
        assert!(why.contains("not TOML"), "{why}");
    }

    #[test]
    fn read_source_without_key_is_unknown() {
        let (_d, p) = conf(Some("[topology]\ncompile_mode = \"full\"\n"));
        let Source::Unknown(why) = read_source(&p) else {
            panic!("not unknown")
        };
        assert!(why.contains("no [topology] source"), "{why}");
    }

    #[test]
    fn source_text_is_the_lqos_conf_value() {
        assert_eq!(Source::Classic.to_string(), "shaped_devices");
        assert_eq!(Source::Network.to_string(), "libreqos_network");
        assert_eq!(Source::Other("uisp".into()).to_string(), "other: uisp");
        assert_eq!(Source::Unknown("x".into()).to_string(), "unknown: x");
    }

    #[test]
    fn keys_follow_libreqos_order() {
        let (net, rows) = fixture();
        let (text, _) = render_libreqos_network(&net, &rows);
        let keys: Vec<&str> = text
            .lines()
            .filter_map(|l| l.trim_start().strip_prefix('"'))
            .filter_map(|l| l.split_once("\":").map(|(k, _)| k))
            .take(12)
            .collect();
        assert_eq!(
            keys,
            [
                "schema_version",
                "match",
                "mode",
                "steering_vlans",
                "topology",
                "id",
                "type",
                "name",
                "latitude",
                "longitude",
                "rate",
                "commit_down_mbps"
            ]
        );
    }

    #[test]
    fn empty_world_is_a_valid_document() {
        let (text, warnings) = render_libreqos_network(&json!({}), &[]);
        let got: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            got,
            json!({"schema_version": 2, "match": {"mode": "ip", "steering_vlans": []},
                   "topology": [], "circuits": []})
        );
        assert!(warnings.is_empty());
    }
}
