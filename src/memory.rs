//! Stable IDs: what the service remembers between cycles.

use crate::build::Row;
use crate::collect::{Client, Kind};
use crate::speed::Rate;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Entry {
    pub circuit_id: String,
    pub device_id: String,
    pub last_seen: u64,
    pub row: Option<Row>,
    pub max: Rate,
    pub node: String,
    pub node_id: String,
    pub kind: Kind,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Debug)]
pub struct Memory {
    pub entries: BTreeMap<String, Entry>,
}

/// Map key of a client in memory.
pub fn mem_key(c: &Client) -> String {
    let k = match c.kind {
        Kind::Ppp => "ppp",
        Kind::Dhcp => "dhcp",
        Kind::Hotspot => "hotspot",
    };
    format!("{k}|{}|{}", c.router, c.key)
}

impl Memory {
    /// A missing file gives an empty memory.
    pub fn load(path: &Path) -> Result<Memory> {
        match std::fs::read_to_string(path) {
            Ok(t) => serde_json::from_str(&t).with_context(|| format!("read {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Memory::default()),
            Err(e) => Err(e).with_context(|| format!("read {}", path.display())),
        }
    }

    /// Write a temp file in the same directory, then rename it.
    pub fn save(&self, path: &Path) -> Result<()> {
        let tmp = path.with_extension("tmp");
        let write = || -> std::io::Result<()> {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(&serde_json::to_vec(self)?)?;
            f.sync_all() // data on disk before the rename
        };
        write().with_context(|| format!("write {}", tmp.display()))?;
        std::fs::rename(&tmp, path).with_context(|| format!("rename to {}", path.display()))
    }

    fn id_in_use(&self, id: &str) -> bool {
        self.entries
            .values()
            .any(|e| e.circuit_id == id || e.device_id == id)
    }

    /// A new 8 character ID that no entry uses.
    pub fn new_id(&self) -> Result<String> {
        loop {
            let id = random_id()?;
            if !self.id_in_use(&id) {
                return Ok(id);
            }
        }
    }
}

fn random_id() -> Result<String> {
    let mut b = [0u8; 8];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .context("read /dev/urandom")?;
    // shortcut: byte % 36 is slightly biased; fine for IDs, upgrade if they must be uniform.
    Ok(b.iter()
        .map(|x| b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"[(*x % 36) as usize] as char)
        .collect())
}

type Pass<'a> = &'a dyn Fn(&Row, &Client) -> bool;

/// Take IDs from an old ShapedDevices.csv. Only when memory is empty.
/// Match order: circuit name, then MAC, then IPv4, each over all clients.
/// Returns the number of unreadable rows (a wrong header makes all of them).
pub fn seed_from_csv(mem: &mut Memory, csv_text: &str, clients: &[Client]) -> usize {
    if !mem.entries.is_empty() {
        return 0;
    }
    let mut bad = 0;
    let mut rows: Vec<Row> = Vec::new();
    for r in csv::Reader::from_reader(csv_text.as_bytes()).deserialize() {
        match r {
            Ok(r) => rows.push(r),
            Err(_) => bad += 1,
        }
    }
    let mut used = vec![false; rows.len()];
    let passes: [Pass; 3] = [
        &|r, c| r.circuit_name == c.circuit_name,
        &|r, c| !c.mac.is_empty() && r.mac.eq_ignore_ascii_case(&c.mac),
        &|r, c| !c.ipv4.is_empty() && r.ipv4 == c.ipv4,
    ];
    for matches in passes {
        for c in clients {
            let key = mem_key(c);
            if mem.entries.contains_key(&key) {
                continue;
            }
            let Some(i) = (0..rows.len()).find(|&i| !used[i] && matches(&rows[i], c)) else {
                continue;
            };
            used[i] = true;
            mem.entries.insert(
                key,
                Entry {
                    circuit_id: rows[i].circuit_id.clone(),
                    device_id: rows[i].device_id.clone(),
                    last_seen: 0,
                    row: None,
                    max: c.max,
                    node: c.node.clone(),
                    node_id: c.node_id.clone(),
                    kind: c.kind,
                },
            );
        }
    }
    bad
}
