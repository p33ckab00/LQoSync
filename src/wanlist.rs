//! Minimal write plan between owned and wanted address-list entries.

use crate::corerouter::{self, Owned};
use crate::routeros::RouterSession;
use crate::settings::Writer;
use std::collections::BTreeMap;
use std::net::Ipv4Addr;

#[derive(Debug, Default, PartialEq)]
pub struct ListPlan {
    /// Address, list, circuit.
    pub add: Vec<(Ipv4Addr, String, String)>,
    /// Id, new list, new address, enable.
    pub set: Vec<(String, Option<String>, Option<Ipv4Addr>, bool)>,
    pub remove: Vec<(String, Ipv4Addr)>,
}

pub fn list_plan(owned: &[Owned], wanted: &BTreeMap<Ipv4Addr, (String, String)>) -> ListPlan {
    let mut p = ListPlan::default();
    let mut used = vec![false; owned.len()];
    let mut matched: Vec<Option<usize>> = vec![None; wanted.len()];
    // By circuit first (an exact entry wins), then by address.
    for by_circuit in [true, false] {
        for (k, (addr, (list, circuit))) in wanted.iter().enumerate() {
            if matched[k].is_some() {
                continue;
            }
            let free = |i: &usize| {
                let o = &owned[*i];
                !used[*i]
                    && if by_circuit {
                        o.circuit == *circuit
                    } else {
                        o.address == *addr
                    }
            };
            let exact = |i: &usize| owned[*i].address == *addr && owned[*i].list == *list;
            let found = (0..owned.len())
                .filter(free)
                .find(exact)
                .or_else(|| (0..owned.len()).find(free));
            if let Some(i) = found {
                used[i] = true;
                matched[k] = Some(i);
            }
        }
    }
    for (k, (addr, (list, circuit))) in wanted.iter().enumerate() {
        let Some(i) = matched[k] else {
            p.add.push((*addr, list.clone(), circuit.clone()));
            continue;
        };
        let o = &owned[i];
        let l = (o.list != *list).then(|| list.clone());
        let a = (o.address != *addr).then_some(*addr);
        if l.is_some() || a.is_some() || o.disabled {
            p.set.push((o.id.clone(), l, a, o.disabled));
        }
    }
    for (o, u) in owned.iter().zip(&used) {
        if !u {
            p.remove.push((o.id.clone(), o.address));
        }
    }
    p
}

/// Only removals count; a list change is never held.
pub fn held(p: &ListPlan, owned: usize, w: &Writer) -> bool {
    owned > 0
        && (p.remove.len() > w.max_removed
            || p.remove.len() as f64 * 100.0 > owned as f64 * w.max_removed_percent)
}

/// Order set, add, remove: a moved client never has zero entries.
pub async fn apply<S: RouterSession>(s: &mut S, p: &ListPlan) -> Result<usize, String> {
    let total = p.set.len() + p.add.len() + p.remove.len();
    let mut done = 0;
    let fail =
        |done: usize, e: crate::routeros::ReadError| format!("after {done} of {total} writes: {e}");
    for (id, list, addr, en) in &p.set {
        corerouter::set(s, id, list.as_deref(), *addr, *en)
            .await
            .map_err(|e| fail(done, e))?;
        done += 1;
    }
    for (addr, list, circuit) in &p.add {
        corerouter::add(s, list, *addr, &format!("lqosync: {circuit}"))
            .await
            .map_err(|e| fail(done, e))?;
        done += 1;
    }
    for (id, _) in &p.remove {
        corerouter::remove(s, id).await.map_err(|e| fail(done, e))?;
        done += 1;
    }
    Ok(done)
}

/// `owned` supplies the address and circuit of each `set` id.
pub fn describe(p: &ListPlan, owned: &[Owned]) -> Vec<String> {
    let mut v = Vec::new();
    for (addr, list, c) in &p.add {
        v.push(format!("add {addr} {list} ({c})"));
    }
    for (id, list, addr, en) in &p.set {
        let Some(o) = owned.iter().find(|o| o.id == *id) else {
            continue;
        };
        let (ip, c) = (o.address, &o.circuit);
        let tail = if *en { " and enable" } else { "" };
        v.push(match (list, addr) {
            (_, Some(a)) => format!("address {ip} -> {a} ({c}){tail}"),
            (Some(l), None) => format!("move {ip} to {l} ({c}){tail}"),
            (None, None) => format!("enable {ip} ({c})"),
        });
    }
    for (_, addr) in &p.remove {
        v.push(format!("remove {addr}"));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routeros::{ReadError, RosRow};

    fn ip(s: &str) -> Ipv4Addr {
        s.parse().unwrap()
    }
    fn own(id: &str, list: &str, a: &str, c: &str, disabled: bool) -> Owned {
        Owned {
            id: id.into(),
            list: list.into(),
            address: ip(a),
            circuit: c.into(),
            disabled,
        }
    }
    fn want(v: &[(&str, &str, &str)]) -> BTreeMap<Ipv4Addr, (String, String)> {
        v.iter()
            .map(|(a, l, c)| (ip(a), (l.to_string(), c.to_string())))
            .collect()
    }

    #[test]
    fn wrong_list_is_set_not_replaced() {
        let o = [own("*1", "via-WAN1", "10.0.0.1", "C1", false)];
        let p = list_plan(&o, &want(&[("10.0.0.1", "via-WAN2", "C1")]));
        assert_eq!(
            p.set,
            vec![("*1".into(), Some("via-WAN2".into()), None, false)]
        );
        assert!(p.add.is_empty() && p.remove.is_empty());
        assert_eq!(describe(&p, &o), ["move 10.0.0.1 to via-WAN2 (C1)"]);
    }

    #[test]
    fn old_address_is_set() {
        let o = [own("*1", "via-WAN1", "10.0.0.1", "C1", false)];
        let p = list_plan(&o, &want(&[("10.0.0.2", "via-WAN1", "C1")]));
        assert_eq!(
            p.set,
            vec![("*1".into(), None, Some(ip("10.0.0.2")), false)]
        );
        assert_eq!(describe(&p, &o), ["address 10.0.0.1 -> 10.0.0.2 (C1)"]);
    }

    #[test]
    fn disabled_entry_is_enabled() {
        let o = [
            own("*1", "via-WAN1", "10.0.0.1", "C1", true),
            own("*2", "via-WAN1", "10.0.0.2", "C2", true),
        ];
        let p = list_plan(
            &o,
            &want(&[
                ("10.0.0.1", "via-WAN1", "C1"),
                ("10.0.0.2", "via-WAN2", "C2"),
            ]),
        );
        assert_eq!(p.set[0], ("*1".into(), None, None, true));
        assert_eq!(p.set[1], ("*2".into(), Some("via-WAN2".into()), None, true));
        assert_eq!(
            describe(&p, &o),
            [
                "enable 10.0.0.1 (C1)",
                "move 10.0.0.2 to via-WAN2 (C2) and enable"
            ]
        );
    }

    #[test]
    fn missing_is_added() {
        let p = list_plan(&[], &want(&[("10.0.0.1", "via-WAN1", "C1")]));
        assert_eq!(
            p.add,
            vec![(ip("10.0.0.1"), "via-WAN1".into(), "C1".into())]
        );
        assert_eq!(describe(&p, &[]), ["add 10.0.0.1 via-WAN1 (C1)"]);
    }

    #[test]
    fn gone_is_removed() {
        let o = [own("*9", "via-WAN1", "10.0.0.9", "C9", false)];
        let p = list_plan(&o, &want(&[]));
        assert_eq!(p.remove, vec![("*9".into(), ip("10.0.0.9"))]);
        assert_eq!(describe(&p, &o), ["remove 10.0.0.9"]);
    }

    #[test]
    fn duplicate_owned_is_removed() {
        let o = [
            own("*1", "via-WAN1", "10.0.0.5", "C1", false),
            own("*2", "via-WAN1", "10.0.0.1", "C1", false),
            own("*3", "via-WAN1", "10.0.0.1", "C7", false),
        ];
        let p = list_plan(&o, &want(&[("10.0.0.1", "via-WAN1", "C1")]));
        assert!(p.set.is_empty() && p.add.is_empty());
        assert_eq!(
            p.remove,
            vec![("*1".into(), ip("10.0.0.5")), ("*3".into(), ip("10.0.0.1"))]
        );
    }

    #[test]
    fn hold_counts_only_removals() {
        let w = Writer::default();
        let sets = ListPlan {
            set: (0..1000)
                .map(|i| (format!("*{i}"), None, None, false))
                .collect(),
            ..ListPlan::default()
        };
        assert!(!held(&sets, 1000, &w));
        let rm = ListPlan {
            remove: (0..60).map(|i| (format!("*{i}"), ip("10.0.0.1"))).collect(),
            ..ListPlan::default()
        };
        assert!(held(&rm, 1000, &w));
        assert!(!held(&rm, 0, &w));
    }

    #[derive(Default)]
    struct Fake {
        calls: Vec<String>,
        fail_at: Option<usize>,
    }
    impl RouterSession for Fake {
        async fn print(&mut self, _: &str, _: &str) -> Result<Vec<RosRow>, ReadError> {
            Ok(vec![])
        }
        async fn command(
            &mut self,
            path: &str,
            _: &[(&str, &str)],
        ) -> Result<Vec<RosRow>, ReadError> {
            if self.fail_at == Some(self.calls.len()) {
                return Err(ReadError::Timeout("x".into()));
            }
            self.calls.push(path.rsplit('/').next().unwrap().into());
            Ok(vec![])
        }
    }

    fn mixed() -> ListPlan {
        ListPlan {
            add: vec![(ip("10.0.0.1"), "via-WAN1".into(), "C1".into())],
            set: vec![("*1".into(), Some("via-WAN2".into()), None, false)],
            remove: vec![("*2".into(), ip("10.0.0.2"))],
        }
    }

    #[tokio::test]
    async fn apply_order_set_add_remove() {
        let mut f = Fake::default();
        assert_eq!(apply(&mut f, &mixed()).await, Ok(3));
        assert_eq!(f.calls, ["set", "add", "remove"]);
    }

    #[tokio::test]
    async fn apply_stops_at_first_error() {
        let mut f = Fake {
            fail_at: Some(1),
            ..Fake::default()
        };
        let e = apply(&mut f, &mixed()).await.unwrap_err();
        assert!(e.starts_with("after 1 of 3 writes: "), "{e}");
        assert_eq!(f.calls, ["set"]);
    }
}
