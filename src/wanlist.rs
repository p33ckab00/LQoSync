//! Minimal write plan between owned and wanted address-list entries.

use crate::corerouter::{self, Owned};
use crate::routeros::{ReadError, RouterSession};
use crate::settings::Writer;
use std::collections::BTreeMap;
use std::net::Ipv4Addr;

/// Id, new list, new address, enable, new circuit.
pub type SetOp = (
    String,
    Option<String>,
    Option<Ipv4Addr>,
    bool,
    Option<String>,
);

#[derive(Debug, Default, PartialEq)]
pub struct ListPlan {
    /// Address, list, circuit.
    pub add: Vec<(Ipv4Addr, String, String)>,
    pub set: Vec<SetOp>,
    pub remove: Vec<(String, Ipv4Addr)>,
    /// Old id, new address, list, circuit: a set whose target another entry still holds.
    pub replace: Vec<(String, Ipv4Addr, String, String)>,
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
        // An entry matched by address can belong to another circuit.
        let c = (o.circuit != *circuit).then(|| circuit.clone());
        if l.is_none() && a.is_none() && c.is_none() && !o.disabled {
            continue;
        }
        // RouterOS refuses a second entry with the same list and address.
        let taken = owned
            .iter()
            .any(|x| x.id != o.id && x.list == *list && x.address == *addr);
        if taken {
            p.replace
                .push((o.id.clone(), *addr, list.clone(), circuit.clone()));
        } else {
            p.set.push((o.id.clone(), l, a, o.disabled, c));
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

/// Order set, remove (with replace olds), add (with replace news). A RouterOS refusal of one
/// entry (`!trap`, e.g. a manual entry with the same address) does not stop the other writes;
/// any other error stops them. Error: `N of M writes failed; first: <error>` (N counts the
/// writes not done).
pub async fn apply<S: RouterSession>(s: &mut S, p: &ListPlan) -> Result<usize, String> {
    let total = p.set.len() + p.add.len() + p.remove.len() + 2 * p.replace.len();
    let (mut done, mut first) = (0, None);
    // True: stop.
    let mut note = |r: Result<(), ReadError>| match r {
        Ok(()) => {
            done += 1;
            false
        }
        Err(e) => {
            let stop = !matches!(e, ReadError::Trap(_));
            first.get_or_insert(e);
            stop
        }
    };
    'writes: {
        for (id, list, addr, en, circuit) in &p.set {
            let comment = circuit.as_ref().map(|c| format!("lqosync: {c}"));
            let r = corerouter::set(s, id, list.as_deref(), *addr, *en, comment.as_deref());
            if note(r.await) {
                break 'writes;
            }
        }
        let olds = (p.remove.iter().map(|r| &r.0)).chain(p.replace.iter().map(|r| &r.0));
        for id in olds {
            if note(corerouter::remove(s, id).await) {
                break 'writes;
            }
        }
        let news = (p.add.iter().map(|(a, l, c)| (a, l, c)))
            .chain(p.replace.iter().map(|(_, a, l, c)| (a, l, c)));
        for (addr, list, circuit) in news {
            let comment = format!("lqosync: {circuit}");
            if note(corerouter::add(s, list, *addr, &comment).await) {
                break 'writes;
            }
        }
    }
    match first {
        None => Ok(done),
        Some(e) => Err(format!(
            "{} of {total} writes failed; first: {e}",
            total - done
        )),
    }
}

/// `owned` supplies the address and circuit of each `set` id.
pub fn describe(p: &ListPlan, owned: &[Owned]) -> Vec<String> {
    let mut v = Vec::new();
    for (addr, list, c) in &p.add {
        v.push(format!("add {addr} {list} ({c})"));
    }
    for (id, list, addr, en, new) in &p.set {
        let Some(o) = owned.iter().find(|o| o.id == *id) else {
            v.push(format!("set {id}"));
            continue;
        };
        let (ip, old) = (o.address, &o.circuit);
        let c = new.as_ref().unwrap_or(old);
        let tail = if *en { " and enable" } else { "" };
        v.push(match (list, addr) {
            (_, Some(a)) => format!("address {ip} -> {a} ({c}){tail}"),
            (Some(l), None) => format!("move {ip} to {l} ({c}){tail}"),
            (None, None) if *en => format!("enable {ip} ({c})"),
            (None, None) => format!("circuit {ip} {old} -> {c}"),
        });
    }
    for (id, addr, list, c) in &p.replace {
        v.push(match owned.iter().find(|o| o.id == *id) {
            Some(o) => format!("replace {} -> {addr} in {list} ({c})", o.address),
            None => format!("replace {id} -> {addr} in {list} ({c})"),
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
            vec![("*1".into(), Some("via-WAN2".into()), None, false, None)]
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
            vec![("*1".into(), None, Some(ip("10.0.0.2")), false, None)]
        );
        assert_eq!(describe(&p, &o), ["address 10.0.0.1 -> 10.0.0.2 (C1)"]);
    }

    #[tokio::test]
    async fn address_match_sets_the_new_circuit() {
        let o = [
            own("*1", "via-WAN1", "10.0.0.1", "OLD", false),
            own("*2", "via-WAN1", "10.0.0.2", "OLD2", false),
        ];
        let p = list_plan(
            &o,
            &want(&[
                ("10.0.0.1", "via-WAN1", "NEW"),
                ("10.0.0.2", "via-WAN2", "NEW2"),
            ]),
        );
        assert_eq!(
            p.set,
            vec![
                ("*1".into(), None, None, false, Some("NEW".into())),
                (
                    "*2".into(),
                    Some("via-WAN2".into()),
                    None,
                    false,
                    Some("NEW2".into())
                ),
            ]
        );
        assert_eq!(
            describe(&p, &o),
            [
                "circuit 10.0.0.1 OLD -> NEW",
                "move 10.0.0.2 to via-WAN2 (NEW2)"
            ]
        );
        let mut f = Fake::default();
        assert_eq!(apply(&mut f, &p).await, Ok(2));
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
        assert_eq!(p.set[0], ("*1".into(), None, None, true, None));
        assert_eq!(
            p.set[1],
            ("*2".into(), Some("via-WAN2".into()), None, true, None)
        );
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
                .map(|i| (format!("*{i}"), None, None, false, None))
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
        /// This write gets a RouterOS refusal (`!trap`).
        trap_at: Option<usize>,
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
            let at = self.calls.len();
            self.calls.push(path.rsplit('/').next().unwrap().into());
            if self.trap_at == Some(at) {
                return Err(ReadError::Trap("failure: already have such entry".into()));
            }
            Ok(vec![])
        }
    }

    fn mixed() -> ListPlan {
        ListPlan {
            add: vec![(ip("10.0.0.1"), "via-WAN1".into(), "C1".into())],
            set: vec![("*1".into(), Some("via-WAN2".into()), None, false, None)],
            remove: vec![("*2".into(), ip("10.0.0.2"))],
            ..ListPlan::default()
        }
    }

    #[tokio::test]
    async fn address_swap_becomes_replace() {
        let o = [
            own("*1", "via-WAN1", "10.0.0.5", "A", false),
            own("*2", "via-WAN1", "10.0.0.6", "B", false),
        ];
        let p = list_plan(
            &o,
            &want(&[("10.0.0.6", "via-WAN1", "A"), ("10.0.0.5", "via-WAN1", "B")]),
        );
        assert!(p.set.is_empty() && p.add.is_empty() && p.remove.is_empty());
        assert_eq!(p.replace.len(), 2);
        let d = describe(&p, &o);
        assert!(d.contains(&"replace 10.0.0.5 -> 10.0.0.6 in via-WAN1 (A)".to_string()));
        let mut f = Fake::default();
        assert_eq!(apply(&mut f, &p).await, Ok(4));
        assert_eq!(f.calls, ["remove", "remove", "add", "add"]);
    }

    #[test]
    fn move_onto_stale_address_becomes_replace() {
        let o = [
            own("*1", "via-WAN1", "10.0.0.5", "A", false),
            own("*2", "via-WAN2", "10.0.0.6", "STALE", false),
        ];
        let p = list_plan(&o, &want(&[("10.0.0.6", "via-WAN2", "A")]));
        assert!(p.set.is_empty());
        assert_eq!(p.replace.len(), 1);
        assert_eq!(p.remove, vec![("*2".into(), ip("10.0.0.6"))]);
    }

    #[tokio::test]
    async fn chain_keeps_non_colliding_set() {
        let o = [
            own("*1", "via-WAN1", "10.0.0.5", "A", false),
            own("*2", "via-WAN1", "10.0.0.6", "B", false),
        ];
        let p = list_plan(
            &o,
            &want(&[("10.0.0.6", "via-WAN1", "A"), ("10.0.0.7", "via-WAN1", "B")]),
        );
        assert_eq!(p.set.len(), 1);
        assert_eq!(p.set[0].0, "*2");
        assert_eq!(p.replace.len(), 1);
        assert_eq!(p.replace[0].0, "*1");
        let mut f = Fake::default();
        assert_eq!(apply(&mut f, &p).await, Ok(3));
        assert_eq!(f.calls, ["set", "remove", "add"]);
    }

    #[test]
    fn replace_not_counted_in_hold() {
        let p = ListPlan {
            replace: (0..60)
                .map(|i| (format!("*{i}"), ip("10.0.0.1"), "l".into(), "c".into()))
                .collect(),
            ..ListPlan::default()
        };
        assert!(!held(&p, 100, &Writer::default()));
    }

    #[test]
    fn unknown_set_id_is_described() {
        let p = ListPlan {
            set: vec![("*7".into(), None, None, true, None)],
            ..ListPlan::default()
        };
        assert_eq!(describe(&p, &[]), ["set *7"]);
    }

    #[tokio::test]
    async fn apply_order_set_remove_add() {
        let mut f = Fake::default();
        assert_eq!(apply(&mut f, &mixed()).await, Ok(3));
        assert_eq!(f.calls, ["set", "remove", "add"]);
    }

    #[tokio::test]
    async fn apply_stops_at_first_error() {
        let mut f = Fake {
            fail_at: Some(1),
            ..Fake::default()
        };
        let e = apply(&mut f, &mixed()).await.unwrap_err();
        assert_eq!(e, "2 of 3 writes failed; first: timeout: x");
        assert_eq!(f.calls, ["set"]);
    }

    #[tokio::test]
    async fn apply_continues_after_a_refusal() {
        let mut p = mixed();
        p.add.push((ip("10.0.0.3"), "via-WAN2".into(), "C3".into()));
        let mut f = Fake {
            trap_at: Some(2),
            ..Fake::default()
        };
        let e = apply(&mut f, &p).await.unwrap_err();
        assert_eq!(
            e,
            "1 of 4 writes failed; first: router error: failure: already have such entry"
        );
        assert_eq!(f.calls, ["set", "remove", "add", "add"]);
    }
}
