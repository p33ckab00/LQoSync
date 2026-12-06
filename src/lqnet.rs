//! Render `libreqos_network.json` (LibreQoS v3 topology source `libreqos_network`, schema 2)
//! from the build output.

use crate::build::Row;
use serde_json::{Map, Value, json};

/// The file name in the LibreQoS directory.
pub const LQNET_FILE: &str = "libreqos_network.json";

/// The document text (pretty JSON, final newline) and the warnings for circuits left out.
/// The form is the one `lqos_setup migrate-classic-topology` makes from the same pair.
pub fn render_libreqos_network(network: &Value, rows: &[Row]) -> (String, Vec<String>) {
    let mut warnings = Vec::new();
    let topology: Vec<Value> = network
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, n)| {
            let (down, up) = (&n["downloadBandwidthMbps"], &n["uploadBandwidthMbps"]);
            let mut site = json!({
                "id": n["id"],
                "type": "site",
                "name": name,
                "rate": {"commit_down_mbps": down, "commit_up_mbps": up,
                         "ceil_down_mbps": down, "ceil_up_mbps": up},
            });
            for k in ["latitude", "longitude"] {
                if let Some(v) = n.get(k) {
                    site[k] = v.clone();
                }
            }
            site
        })
        .collect();

    let mut sorted: Vec<&Row> = rows.iter().collect();
    sorted.sort_unstable_by(|a, b| a.circuit_id.cmp(&b.circuit_id));
    // shortcut: one row is one circuit with one device (lqosync makes one device per circuit);
    // group the rows by circuit ID if that changes.
    let circuits: Vec<Value> = sorted
        .into_iter()
        .filter_map(|r| {
            let circuit = circuit(r);
            if circuit.is_none() {
                warnings.push(format!(
                    "circuit {} ({}) has no IPv4 or a bad rate; it is not in {LQNET_FILE}",
                    r.circuit_name, r.circuit_id
                ));
            }
            circuit
        })
        .collect();

    let doc = json!({
        "schema_version": 2,
        "match": {"mode": "ip", "steering_vlans": []},
        "topology": topology,
        "circuits": circuits,
    });
    let mut text = serde_json::to_string_pretty(&doc).expect("json value serializes");
    text.push('\n');
    (text, warnings)
}

/// None when LibreQoS would reject the circuit (and so the whole file): no IPv4 or a rate that is not a number.
fn circuit(r: &Row) -> Option<Value> {
    let ipv4: Vec<String> = r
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
    if ipv4.is_empty() {
        return None;
    }
    let rate = |s: &str| s.trim().parse::<f64>().ok();
    let mut device = Map::new();
    device.insert("id".into(), json!(r.device_id));
    device.insert("name".into(), json!(r.device_name));
    // LibreQoS leaves out an empty MAC and an empty comment.
    if !r.mac.is_empty() {
        device.insert("mac".into(), json!(r.mac));
    }
    device.insert("ipv4".into(), json!(ipv4));
    device.insert("ipv6".into(), json!([]));
    if !r.comment.is_empty() {
        device.insert("comment".into(), json!(r.comment));
    }
    Some(json!({
        "id": r.circuit_id,
        "parent": r.parent_node_id,
        "display_name": r.circuit_name,
        "plan": {
            "commit_down_mbps": rate(&r.down_min)?,
            "commit_up_mbps": rate(&r.up_min)?,
            "ceil_down_mbps": rate(&r.down_max)?,
            "ceil_up_mbps": rate(&r.up_max)?,
        },
        "devices": [device],
        "match": {"prefixes": ipv4, "vni": null, "vlan": null, "label": null},
    }))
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
    fn render_is_stable_for_row_order() {
        let (net, mut rows) = fixture();
        let (a, _) = render_libreqos_network(&net, &rows);
        rows.reverse();
        let (b, _) = render_libreqos_network(&net, &rows);
        assert_eq!(a, b);
        assert!(a.ends_with("}\n"));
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
