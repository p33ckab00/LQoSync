//! DPDK facts for the status: bridge.env, hugepages and the dataplane NICs.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Dpdk {
    pub engine: String,
    pub queue_mode: String,
    pub huge_total: u64,
    pub huge_free: u64,
    pub huge_size_kb: u64,
    /// (role WAN or LAN, PCI address, driver). An empty driver: no driver bound.
    pub nics: Vec<(String, String, String)>,
}

/// `bridge.env`, then `env_d/*.conf` sorted by name; a later value wins. Missing files give nothing.
fn read_env(bridge_env: &Path, env_d: &Path) -> BTreeMap<String, String> {
    let mut conf: Vec<PathBuf> = std::fs::read_dir(env_d)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "conf"))
        .collect();
    conf.sort();
    let mut env = BTreeMap::new();
    for f in std::iter::once(bridge_env.to_path_buf()).chain(conf) {
        for line in std::fs::read_to_string(f).unwrap_or_default().lines() {
            let line = line.trim();
            let Some((k, v)) = line.split_once('=').filter(|_| !line.starts_with('#')) else {
                continue;
            };
            let v = v.trim();
            let unquoted = ['"', '\'']
                .iter()
                .find_map(|q| v.strip_prefix(*q)?.strip_suffix(*q));
            env.insert(k.trim().to_string(), unquoted.unwrap_or(v).to_string());
        }
    }
    env
}

pub fn read_dpdk(bridge_env: &Path, env_d: &Path, meminfo: &Path, pci_root: &Path) -> Dpdk {
    let env = read_env(bridge_env, env_d);
    let get = |k: &str| env.get(k).cloned().unwrap_or_default();
    let mut d = Dpdk {
        engine: env
            .get("LIBREQOS_DPDK_ENGINE")
            .cloned()
            .unwrap_or_else(|| get("LQOS_DPDK_NET_DRIVER")),
        queue_mode: get("LIBREQOS_DPDK_QUEUE_MODE"),
        ..Default::default()
    };
    for line in std::fs::read_to_string(meminfo).unwrap_or_default().lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let n = v
            .split_whitespace()
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        match k {
            "HugePages_Total" => d.huge_total = n,
            "HugePages_Free" => d.huge_free = n,
            "Hugepagesize" => d.huge_size_kb = n,
            _ => {}
        }
    }
    for (role, key) in [("WAN", "LQOS_DPDK_WAN_BDF"), ("LAN", "LQOS_DPDK_LAN_BDF")] {
        let bdf = get(key);
        if bdf.is_empty() {
            continue;
        }
        let driver = std::fs::read_link(pci_root.join(&bdf).join("driver"))
            .ok()
            .and_then(|l| Some(l.file_name()?.to_string_lossy().into_owned()))
            .unwrap_or_default();
        d.nics.push((role.into(), bdf, driver));
    }
    d
}

pub fn dpdk_warnings(d: &Dpdk) -> Vec<String> {
    let mut w = Vec::new();
    if d.queue_mode == "observe" {
        w.push("BRIDGE IN OBSERVE MODE: NO SHAPING".into());
    }
    if d.huge_total > 0 && d.huge_free == 0 {
        w.push("NO FREE HUGEPAGES".into());
    }
    for (_, bdf, driver) in &d.nics {
        if driver.is_empty() {
            w.push(format!("NIC {bdf} HAS NO DRIVER"));
        }
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dpdk(mode: &str) -> Dpdk {
        Dpdk {
            queue_mode: mode.into(),
            ..Default::default()
        }
    }

    #[test]
    fn env_d_overrides_bridge_env() {
        let d = tempfile::tempdir().unwrap();
        let env = d.path().join("bridge.env");
        let env_d = d.path().join("bridge.env.d");
        std::fs::create_dir(&env_d).unwrap();
        std::fs::write(
            &env,
            "# comment\nLQOS_DPDK_NET_DRIVER=pci\nLIBREQOS_DPDK_QUEUE_MODE=shape\n#LQOS_DPDK_WAN_BDF=0000:00:10.0\n",
        )
        .unwrap();
        std::fs::write(
            env_d.join("50-ports.conf"),
            "LQOS_DPDK_WAN_BDF=0000:01:00.0\nLQOS_DPDK_LAN_BDF=\"0000:01:00.1\"\nLIBREQOS_DPDK_QUEUE_MODE=shape\n",
        )
        .unwrap();
        std::fs::write(
            env_d.join("90-x.conf"),
            "LIBREQOS_DPDK_QUEUE_MODE='observe'\n",
        )
        .unwrap();
        std::fs::write(
            env_d.join(".50-ports.lock"),
            "LIBREQOS_DPDK_QUEUE_MODE=lock\n",
        )
        .unwrap();
        let pci = d.path().join("pci");
        std::fs::create_dir_all(pci.join("0000:01:00.0")).unwrap();
        std::fs::create_dir_all(pci.join("0000:01:00.1")).unwrap();
        std::os::unix::fs::symlink(
            "../../../../bus/pci/drivers/mlx5_core",
            pci.join("0000:01:00.0/driver"),
        )
        .unwrap();
        let got = read_dpdk(&env, &env_d, &d.path().join("no-meminfo"), &pci);
        assert_eq!(got.engine, "pci");
        assert_eq!(got.queue_mode, "observe");
        assert_eq!(
            got.nics,
            [
                ("WAN".into(), "0000:01:00.0".into(), "mlx5_core".into()),
                ("LAN".into(), "0000:01:00.1".into(), String::new()),
            ]
        );
        assert!(dpdk_warnings(&got).contains(&"NIC 0000:01:00.1 HAS NO DRIVER".to_string()));
        // LIBREQOS_DPDK_ENGINE wins over the old key.
        std::fs::write(env_d.join("60-e.conf"), "LIBREQOS_DPDK_ENGINE=af_packet\n").unwrap();
        let got = read_dpdk(&env, &env_d, &d.path().join("no-meminfo"), &pci);
        assert_eq!(got.engine, "af_packet");
    }

    #[test]
    fn observe_mode_is_a_warning() {
        assert!(dpdk_warnings(&dpdk("observe"))[0].contains("NO SHAPING"));
        assert!(dpdk_warnings(&dpdk("shape")).is_empty());
    }

    #[test]
    fn hugepages_from_meminfo() {
        let d = tempfile::tempdir().unwrap();
        let m = d.path().join("meminfo");
        std::fs::write(
            &m,
            "AnonHugePages:         0 kB\nHugePages_Total:    3072\nHugePages_Free:     1733\nHugepagesize:       2048 kB\n",
        )
        .unwrap();
        let none = d.path().join("none");
        let got = read_dpdk(&none, &none, &m, &none);
        assert_eq!(
            (got.huge_total, got.huge_free, got.huge_size_kb),
            (3072, 1733, 2048)
        );
        assert!(dpdk_warnings(&got).is_empty());
        let full = Dpdk {
            huge_free: 0,
            ..got
        };
        assert_eq!(dpdk_warnings(&full), ["NO FREE HUGEPAGES"]);
    }
}
