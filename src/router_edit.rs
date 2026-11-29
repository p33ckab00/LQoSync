//! Local router registration and edits for the web (`lqosync3 router-edit`). No router I/O.
//! It uses the TUI Settings path: the draft, the validation, and the apply with its backup and
//! secret rollback. Then it signals a reload and appends one audit line without secret values.
use crate::cli::config_digest;
use crate::config::{Config, DEFAULT_PROFILE};
use crate::topology_manager::policy_draft::router_id;
use crate::tui::settings::apply::{ApplyError, apply};
use crate::tui::settings::draft::{Draft, Seg, valid_router_name};
use crate::tui::settings::secrets::{Pending, Secret};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use toml_edit::Value;
use web_contract::routers::{
    MAX_CA_PEM, MAX_CLIENTS, MAX_LIST, MAX_PASSWORD, MAX_SERVERS, RouterEditOutcome,
    RouterEditReply, RouterEditRequest, RouterEvent,
};
use web_contract::source_studio::{AccessProfileEdit, MAX_ACCESS_PROFILES};

pub const AUDIT: &str = "router-audit.jsonl";
const AUDIT_MAX: u64 = 1024 * 1024;

type Fail = (&'static str, String);

fn invalid(m: impl Into<String>) -> Fail {
    ("invalid", m.into())
}

/// A host name or an IP address: no spaces, no control characters, no URL syntax.
pub(crate) fn valid_address(a: &str) -> bool {
    (1..=253).contains(&a.len())
        && a.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
}
pub(crate) fn valid_user(u: &str) -> bool {
    (1..=64).contains(&u.len()) && !u.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn key(i: usize, parts: &[&str]) -> Vec<Seg> {
    let mut p = vec![Seg::Key("routers".into()), Seg::Index(i)];
    p.extend(parts.iter().map(|k| Seg::Key((*k).into())));
    p
}

/// The audit log is append-only. At 1 MiB the file moves to `.1`, so it stays bounded.
pub(crate) fn audit(state_dir: &Path, event: &RouterEvent) -> anyhow::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let path = state_dir.join(AUDIT);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() >= AUDIT_MAX) {
        std::fs::rename(&path, state_dir.join(format!("{AUDIT}.1")))?;
    }
    let mut line = serde_json::to_vec(event)?;
    line.push(b'\n');
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(&path)?
        .write_all(&line)?;
    Ok(())
}

/// Send SIGHUP to the service, as the TUI does after an apply. The answer is `sent` or the reason.
pub fn signal_reload(cfg: &Config) -> String {
    signal_service(cfg, libc::SIGHUP)
}

/// `lqosync3 sync-now`: SIGUSR1 starts a cycle now for all routers, as the TUI Sync now does.
/// The service reads only the enabled routers. The answer is JSON: `ok` with `sent`, or the reason.
pub fn sync_now(config_path: &Path) -> RouterEditOutcome {
    let out = |code: &str, message: String| RouterEditOutcome {
        code: code.into(),
        message,
        reply: None,
    };
    match crate::cli::read_config(config_path) {
        Err(e) => out("internal", format!("{e:#}")),
        Ok((cfg, _)) => match signal_service(&cfg, libc::SIGUSR1) {
            m if m == "sent" => out("ok", m),
            m => out("internal", m),
        },
    }
}

fn signal_service(cfg: &Config, signal: libc::c_int) -> String {
    let Some(unit) =
        crate::tui::data::systemctl_show("systemctl", &cfg.tui.service_unit, &["MainPID"])
    else {
        return "cannot read the service process from systemd".into();
    };
    let target = crate::tui::dashboard::signal_target(unit.main_pid, std::process::id(), |p| {
        std::fs::read_to_string(format!("/proc/{p}/comm")).ok()
    });
    match target {
        // SAFETY: kill has no memory preconditions; signal_target checked the PID.
        Ok(pid) if unsafe { libc::kill(pid as libc::pid_t, signal) } == 0 => "sent".into(),
        Ok(pid) => format!("cannot signal PID {pid}"),
        Err(e) => e,
    }
}

/// Set one router key and record its change label.
fn put(
    draft: &mut Draft,
    changes: &mut Vec<String>,
    i: usize,
    parts: &[&str],
    v: Value,
    label: &str,
) -> Result<(), Fail> {
    draft
        .set(&key(i, parts), v)
        .map_err(|err| ("internal", format!("{err:#}")))?;
    changes.push(label.to_string());
    Ok(())
}

struct Profiles<'a> {
    i: usize,
    list: &'a [AccessProfileEdit],
    saved: &'a [crate::config::AccessProfileCfg],
    edit: &'a web_contract::routers::RouterEdit,
    name: &'a str,
    dir: &'a Path,
    password_file: &'a Path,
    /// The router has no `password_file` key yet.
    first_password: bool,
}

fn valid_secret(p: &str) -> bool {
    !p.is_empty() && p.chars().count() <= MAX_PASSWORD && !p.chars().any(char::is_control)
}

/// A present list replaces all access profiles. `default` is the router credential; the other
/// profiles keep their secret when the password is absent. The config rules check the rest.
fn profiles(
    draft: &mut Draft,
    changes: &mut Vec<String>,
    pending: &mut Vec<Pending>,
    p: Profiles,
) -> Result<(), Fail> {
    let internal = |m: String| ("internal", m);
    if p.list.len() > MAX_ACCESS_PROFILES {
        return Err(invalid(format!(
            "Use at most {MAX_ACCESS_PROFILES} access profiles."
        )));
    }
    if p.list
        .iter()
        .any(|x| x.password.as_ref().is_some_and(|s| !valid_secret(&s.0)))
    {
        return Err(invalid(
            "Use a credential of 1 to 256 characters, without line breaks.",
        ));
    }
    let (defaults, extra): (Vec<_>, Vec<_>) = p.list.iter().partition(|x| x.id == DEFAULT_PROFILE);
    if let [d] = defaults.as_slice() {
        if p.edit.username.is_some() || p.edit.password.is_some() {
            return Err(invalid(
                "Change the router credential in the default profile or in the connection, not both.",
            ));
        }
        if !d.supported_writes.is_empty() {
            return Err(invalid(
                "The default profile is for reads. The WAN writer keeps its own credential.",
            ));
        }
        if !valid_user(&d.username) {
            return Err(invalid("Check the username of the default profile."));
        }
        put(
            draft,
            changes,
            p.i,
            &["username"],
            Value::from(d.username.as_str()),
            "username",
        )?;
        if let Some(secret) = &d.password {
            if p.first_password {
                put(
                    draft,
                    changes,
                    p.i,
                    &["password_file"],
                    Value::from(p.password_file.to_string_lossy().as_ref()),
                    "password_file",
                )?;
            }
            pending.push(Pending {
                path: p.password_file.to_path_buf(),
                value: Secret::new(secret.0.clone()),
            });
            changes.push("credential".into());
        }
    } else if defaults.len() > 1 {
        return Err(invalid("The default profile is in the list twice."));
    }
    let mut array = toml_edit::Array::new();
    for x in &extra {
        let file = match (&x.password, p.saved.iter().find(|s| s.id == x.id)) {
            (Some(secret), _) => {
                // The ID is checked here as well: it becomes part of a file name.
                let safe = (1..=32).contains(&x.id.len())
                    && x.id
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
                if !safe {
                    return Err(invalid(format!(
                        "Profile \"{}\": use 1 to 32 of a-z, 0-9, or - for the ID.",
                        x.id
                    )));
                }
                let file = p
                    .dir
                    .join("secrets")
                    .join(format!("{}.{}.password", p.name, x.id));
                pending.push(Pending {
                    path: file.clone(),
                    value: Secret::new(secret.0.clone()),
                });
                file.to_string_lossy().into_owned()
            }
            (None, Some(saved)) => saved.password_file.clone(),
            (None, None) => {
                return Err(invalid(format!(
                    "Profile \"{}\" is new: it needs a credential.",
                    x.id
                )));
            }
        };
        let mut writes = toml_edit::Array::new();
        for w in &x.supported_writes {
            let name = serde_json::to_value(w).map_err(|err| internal(err.to_string()))?;
            writes.push(name.as_str().unwrap_or_default());
        }
        let mut t = toml_edit::InlineTable::new();
        t.insert("id", x.id.as_str().into());
        t.insert("label", x.label.as_str().into());
        t.insert("username", x.username.as_str().into());
        t.insert("password_file", file.into());
        t.insert("supported_writes", Value::Array(writes));
        array.push(Value::InlineTable(t));
    }
    if array.is_empty() {
        draft
            .reset(&key(p.i, &["access_profiles"]))
            .map_err(|err| internal(format!("{err:#}")))?;
        changes.push("access_profiles".into());
    } else {
        put(
            draft,
            changes,
            p.i,
            &["access_profiles"],
            Value::Array(array),
            "access_profiles",
        )?;
    }
    if extra.iter().any(|x| x.password.is_some()) {
        changes.push("profile_credential".into());
    }
    Ok(())
}

pub fn edit(
    config_path: &Path,
    req: &RouterEditRequest,
    now: u64,
    owner_uid: u32,
    reload: &dyn Fn(&Config) -> String,
) -> Result<RouterEditReply, Fail> {
    let internal = |m: String| ("internal", m);
    let e = &req.edit;
    if !valid_user(&req.actor) {
        return Err(invalid("The request has no valid account."));
    }
    let text = std::fs::read_to_string(config_path)
        .map_err(|err| internal(format!("cannot read the config: {err}")))?;
    let digest = config_digest(text.as_bytes());
    if e.expected_digest != digest {
        return Err((
            "conflict",
            "The configuration changed after this page loaded. Load the page again, then repeat the change."
                .into(),
        ));
    }
    let cfg = Config::from_toml_str(&text).map_err(|err| internal(format!("{err:#}")))?;
    let dir = config_path.parent().unwrap_or(Path::new("/"));
    let mut draft = Draft::new(&text).map_err(|err| internal(format!("{err:#}")))?;
    let mut changes: Vec<String> = Vec::new();
    let mut pending: Vec<Pending> = Vec::new();
    let (i, name, action, password_file) = match &req.router_id {
        None => {
            let name = e.name.clone().unwrap_or_default();
            if !valid_router_name(&name) {
                return Err(invalid(
                    "Use 1 to 64 characters for the name: letters, digits, dot, underscore, or hyphen.",
                ));
            }
            if cfg.routers.iter().any(|r| r.name == name) {
                return Err(invalid(format!("A router named {name} exists already.")));
            }
            let (Some(address), Some(username)) = (&e.address, &e.username) else {
                return Err(invalid("A new router needs an address and a username."));
            };
            if e.password.as_deref().is_none_or(str::is_empty) {
                return Err(invalid("A new router needs a credential."));
            }
            if e.enabled.is_some() {
                return Err(invalid(
                    "A new router starts disabled. Enable it after the save.",
                ));
            }
            if !valid_address(address) || !valid_user(username) {
                return Err(invalid("Check the address and the username."));
            }
            let file = dir.join("secrets").join(format!("{name}.password"));
            let i = draft
                .add_router(&name, address, username, &file.to_string_lossy())
                .map_err(|err| invalid(format!("{err:#}")))?;
            // A new router is disabled until an explicit enable. Creation makes no router I/O.
            put(
                &mut draft,
                &mut changes,
                i,
                &["enabled"],
                Value::from(false),
                "created",
            )?;
            (i, name, "create", file)
        }
        Some(id) => {
            let Some(i) = cfg.routers.iter().position(|r| router_id(&r.name) == *id) else {
                return Err((
                    "not_found",
                    "This router is not in the configuration.".into(),
                ));
            };
            let r = &cfg.routers[i];
            if e.name.as_ref().is_some_and(|n| *n != r.name) {
                return Err(invalid(
                    "A router name cannot change: it is the router identity.",
                ));
            }
            if let Some(a) = &e.address {
                if !valid_address(a) {
                    return Err(invalid("Check the address."));
                }
                put(
                    &mut draft,
                    &mut changes,
                    i,
                    &["address"],
                    Value::from(a.as_str()),
                    "address",
                )?;
            }
            if let Some(u) = &e.username {
                if !valid_user(u) {
                    return Err(invalid("Check the username."));
                }
                put(
                    &mut draft,
                    &mut changes,
                    i,
                    &["username"],
                    Value::from(u.as_str()),
                    "username",
                )?;
            }
            let file = if r.password_file.is_empty() {
                dir.join("secrets").join(format!("{}.password", r.name))
            } else {
                PathBuf::from(&r.password_file)
            };
            (i, r.name.clone(), "update", file)
        }
    };
    // Enable removes the key, so an enabled router has no `enabled` line (older binaries load the file).
    let mut action = action;
    match (e.enabled, action) {
        (Some(false), "update") => {
            put(
                &mut draft,
                &mut changes,
                i,
                &["enabled"],
                Value::from(false),
                "disabled",
            )?;
            action = "disable";
        }
        (Some(true), "update") => {
            draft
                .reset(&key(i, &["enabled"]))
                .map_err(|err| internal(format!("{err:#}")))?;
            changes.push("enabled".into());
            action = "enable";
        }
        _ => {}
    }
    if let Some(p) = e.port {
        if p == 0 {
            return Err(invalid("Use an API port from 1 to 65535."));
        }
        put(
            &mut draft,
            &mut changes,
            i,
            &["port"],
            Value::from(i64::from(p)),
            "port",
        )?;
    }
    for (value, parts, label) in [
        (e.tls, &["tls"][..], "tls"),
        (e.tls_verify, &["tls_verify"][..], "tls_verify"),
        (e.pppoe, &["pppoe", "enabled"][..], "pppoe"),
        (e.dhcp, &["dhcp", "enabled"][..], "dhcp"),
        (e.hotspot, &["hotspot", "enabled"][..], "hotspot"),
        (
            e.ppp_per_plan_node,
            &["pppoe", "per_plan_node"][..],
            "ppp_per_plan_node",
        ),
        (
            e.hotspot_include_mac,
            &["hotspot", "include_mac"][..],
            "hotspot_include_mac",
        ),
        (
            e.dhcp_require_bound,
            &["dhcp", "require_bound"][..],
            "dhcp_require_bound",
        ),
        (e.dhcp_discover, &["dhcp", "discover"][..], "dhcp_discover"),
        (
            e.dhcp_shape_unassigned,
            &["dhcp", "shape_unassigned"][..],
            "dhcp_shape_unassigned",
        ),
    ] {
        if let Some(v) = value {
            put(&mut draft, &mut changes, i, parts, Value::from(v), label)?;
        }
    }
    if let Some([lat, lon]) = e.location {
        if !((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)) {
            return Err(invalid(
                "Use a latitude from -90 to 90 and a longitude from -180 to 180.",
            ));
        }
        put(
            &mut draft,
            &mut changes,
            i,
            &["latitude"],
            Value::from(lat),
            "location",
        )?;
        draft
            .set(&key(i, &["longitude"]), Value::from(lon))
            .map_err(|err| internal(format!("{err:#}")))?;
    } else if e.clear_location {
        for k in ["latitude", "longitude"] {
            draft
                .reset(&key(i, &[k]))
                .map_err(|err| internal(format!("{err:#}")))?;
        }
        changes.push("location".into());
    }
    if let Some(p) = &e.password {
        if p.is_empty() || p.chars().count() > MAX_PASSWORD || p.chars().any(char::is_control) {
            return Err(invalid(
                "Use a credential of 1 to 256 characters, without line breaks.",
            ));
        }
        if action == "update" && cfg.routers[i].password_file.is_empty() {
            put(
                &mut draft,
                &mut changes,
                i,
                &["password_file"],
                Value::from(password_file.to_string_lossy().as_ref()),
                "password_file",
            )?;
        }
        pending.push(Pending {
            path: password_file.clone(),
            value: Secret::new(p.clone()),
        });
        changes.push("credential".into());
    }
    if let Some(list) = &e.access_profiles {
        profiles(
            &mut draft,
            &mut changes,
            &mut pending,
            Profiles {
                i,
                list,
                saved: if action == "create" {
                    &[]
                } else {
                    &cfg.routers[i].access_profiles
                },
                edit: e,
                name: &name,
                dir,
                password_file: &password_file,
                first_password: action == "update" && cfg.routers[i].password_file.is_empty(),
            },
        )?;
    }
    if let Some(pem) = &e.ca_pem {
        // The same parse as the TLS client of the service: each certificate must enter a root store.
        let mut roots = rustls::RootCertStore::empty();
        let certs = rustls_pemfile::certs(&mut pem.as_bytes()).collect::<Result<Vec<_>, _>>();
        let usable =
            certs.is_ok_and(|c| !c.is_empty() && c.into_iter().all(|c| roots.add(c).is_ok()));
        if pem.len() > MAX_CA_PEM || !usable {
            return Err(invalid(
                "The CA certificate must be PEM text with at least one certificate, up to 16 KiB.",
            ));
        }
        // The managed store never replaces a CA file that an operator placed somewhere else.
        let ca_dir = dir.join("ca");
        std::os::unix::fs::DirBuilderExt::mode(std::fs::DirBuilder::new().recursive(true), 0o700)
            .create(&ca_dir)
            .map_err(|err| internal(format!("cannot make {}: {err}", ca_dir.display())))?;
        let path = ca_dir.join(format!("{name}.pem"));
        put(
            &mut draft,
            &mut changes,
            i,
            &["tls_ca_file"],
            Value::from(path.to_string_lossy().as_ref()),
            "ca_certificate",
        )?;
        pending.push(Pending {
            path,
            value: Secret::new(pem.clone()),
        });
    } else if e.clear_ca {
        put(
            &mut draft,
            &mut changes,
            i,
            &["tls_ca_file"],
            Value::from(""),
            "ca_certificate",
        )?;
    }
    // Lists replace the whole list. The config rules check the IP networks and the patterns.
    for (list, field, label) in [
        (
            &e.exclude_dhcp_servers,
            "dhcp_servers",
            "exclude_dhcp_servers",
        ),
        (
            &e.exclude_ppp_profiles,
            "ppp_profiles",
            "exclude_ppp_profiles",
        ),
        (&e.exclude_ips, "ips", "exclude_ips"),
    ] {
        let Some(list) = list else { continue };
        if list.len() > MAX_LIST
            || list
                .iter()
                .any(|x| x.trim().is_empty() || x.len() > 128 || x.chars().any(char::is_control))
        {
            return Err(invalid(format!(
                "Use at most {MAX_LIST} entries of 1 to 128 characters, one for each line."
            )));
        }
        let path = key(i, &["exclude", field]);
        if list.is_empty() {
            draft
                .reset(&path)
                .map_err(|err| internal(format!("{err:#}")))?;
            changes.push(label.into());
        } else {
            let mut a = toml_edit::Array::new();
            for x in list {
                a.push(x.trim());
            }
            put(
                &mut draft,
                &mut changes,
                i,
                &["exclude", field],
                Value::Array(a),
                label,
            )?;
        }
    }
    if let Some(clients) = &e.dhcp_clients {
        if clients.len() > MAX_CLIENTS {
            return Err(invalid(format!(
                "Use at most {MAX_CLIENTS} client overrides."
            )));
        }
        let mut seen = HashSet::new();
        for c in clients {
            let Some(mac) = crate::config::normalize_mac(&c.mac) else {
                return Err(invalid(format!("\"{}\" is not a MAC address.", c.mac)));
            };
            if !seen.insert(mac) {
                return Err(invalid(format!(
                    "The MAC address {} is in the list twice.",
                    c.mac
                )));
            }
            let rate = |r: f64| r.is_finite() && r > 0.0 && r <= 100_000.0;
            if !rate(c.download_mbps) || !rate(c.upload_mbps) {
                return Err(invalid("Use rates above 0 and up to 100000 Mbps."));
            }
            if c.name
                .as_ref()
                .is_some_and(|n| n.len() > 64 || n.chars().any(char::is_control))
            {
                return Err(invalid("Use a client name of up to 64 characters."));
            }
        }
        if action == "create" {
            return Err(invalid("Add client overrides after the router is saved."));
        }
        for old in &cfg.routers[i].dhcp.clients {
            draft
                .remove_client(i, &old.mac)
                .map_err(|err| internal(format!("{err:#}")))?;
        }
        for c in clients {
            draft
                .set_client(i, &c.mac, c.download_mbps, c.upload_mbps, c.name.as_deref())
                .map_err(|err| invalid(format!("{err:#}")))?;
        }
        changes.push("dhcp_clients".into());
    }
    let modes = ["per_site", "per_plan"];
    if let Some(m) = &e.dhcp_server_mode {
        if !modes.contains(&m.as_str()) {
            return Err(invalid("Use the mode per_site or per_plan."));
        }
        put(
            &mut draft,
            &mut changes,
            i,
            &["dhcp", "server_mode"],
            Value::from(m.as_str()),
            "dhcp_server_mode",
        )?;
    }
    if let Some(servers) = &e.dhcp_servers {
        if action == "create" {
            return Err(invalid(
                "Add DHCP server settings after the router is saved.",
            ));
        }
        if servers.len() > MAX_SERVERS {
            return Err(invalid(format!(
                "Use at most {MAX_SERVERS} DHCP server settings."
            )));
        }
        let sources = ["server_comment", "lease_comment", "settings"];
        for s in servers {
            if s.name.trim().is_empty() || s.name.len() > 64 || s.name.chars().any(char::is_control)
            {
                return Err(invalid("Use a DHCP server name of 1 to 64 characters."));
            }
            if !modes.contains(&s.mode.as_str()) {
                return Err(invalid(format!(
                    "Server {}: use the mode per_site or per_plan.",
                    s.name
                )));
            }
            if s.speed_sources.as_ref().is_some_and(|v| {
                v.iter().any(|x| !sources.contains(&x.as_str()))
                    || (1..v.len()).any(|j| v[..j].contains(&v[j]))
            }) {
                return Err(invalid(format!(
                    "Server {}: each speed source can be in the list once.",
                    s.name
                )));
            }
            let finite = |v: Option<f64>| v.is_none_or(|v| v.is_finite() && v <= 100_000.0);
            if ![
                s.default_plan_down_mbps,
                s.default_plan_up_mbps,
                s.download_factor,
                s.upload_factor,
            ]
            .into_iter()
            .all(finite)
            {
                return Err(invalid(format!("Server {}: check the numbers.", s.name)));
            }
        }
        // Remove the old entries from the end, then write each entry in the given order.
        for j in (0..cfg.routers[i].dhcp.servers.len()).rev() {
            draft
                .remove_server(i, j)
                .map_err(|err| internal(format!("{err:#}")))?;
        }
        for s in servers {
            let j = draft
                .add_server(i, s.name.trim())
                .map_err(|err| invalid(format!("{err:#}")))?;
            let at = |k: &str| {
                vec![
                    Seg::Key("routers".into()),
                    Seg::Index(i),
                    Seg::Key("dhcp".into()),
                    Seg::Key("servers".into()),
                    Seg::Index(j),
                    Seg::Key(k.into()),
                ]
            };
            let set = |draft: &mut Draft, k: &str, v: Value| {
                draft
                    .set(&at(k), v)
                    .map_err(|err| internal(format!("{err:#}")))
            };
            set(&mut draft, "mode", Value::from(s.mode.as_str()))?;
            if let Some(list) = &s.speed_sources {
                let mut a = toml_edit::Array::new();
                for x in list {
                    a.push(x.as_str());
                }
                set(&mut draft, "speed_sources", Value::Array(a))?;
            }
            for (k, v) in [
                ("default_plan_down_mbps", s.default_plan_down_mbps),
                ("default_plan_up_mbps", s.default_plan_up_mbps),
                ("download_factor", s.download_factor),
                ("upload_factor", s.upload_factor),
            ] {
                if let Some(v) = v {
                    set(&mut draft, k, Value::from(v))?;
                }
            }
        }
        changes.push("dhcp_servers".into());
    }
    if let Some(p) = &e.ppp_speed {
        if action == "create" {
            return Err(invalid("Add PPP speed settings after the router is saved."));
        }
        let names = [
            "secret_comment",
            "active_comment",
            "profile_comment",
            "profile_rate_limit",
            "profile_name",
            "default",
        ];
        for list in p.speed_sources.iter().chain([&p.speed_sources_off]) {
            if list.iter().any(|x| !names.contains(&x.as_str()))
                || (1..list.len()).any(|j| list[..j].contains(&list[j]))
            {
                return Err(invalid("Each PPP speed source can be in the list once."));
            }
        }
        let good = |v: f64| v.is_finite() && v > 0.0 && v <= 100_000.0;
        if ![p.download_factor, p.upload_factor]
            .into_iter()
            .all(|v| v.is_none_or(good))
            || p.profiles
                .iter()
                .any(|x| !good(x.download_factor) || !good(x.upload_factor))
        {
            return Err(invalid("PPP speed settings: check the numbers."));
        }
        // A profile name must match the router exactly: no trim, which would hide a mismatch.
        if p.profiles
            .iter()
            .any(|x| x.name.trim().is_empty() || x.name.trim() != x.name)
        {
            return Err(invalid(
                "Use a PPP profile name without spaces at its start or end.",
            ));
        }
        if p.profiles.len() > MAX_SERVERS {
            return Err(invalid(format!(
                "Use at most {MAX_SERVERS} PPP profile settings."
            )));
        }
        let at = |k: &str| {
            vec![
                Seg::Key("routers".into()),
                Seg::Index(i),
                Seg::Key("pppoe".into()),
                Seg::Key(k.into()),
            ]
        };
        let list = |v: &[String]| {
            let mut a = toml_edit::Array::new();
            for x in v {
                a.push(x.as_str());
            }
            Value::Array(a)
        };
        let fail = |err: anyhow::Error| internal(format!("{err:#}"));
        match &p.speed_sources {
            Some(v) => draft.set(&at("speed_sources"), list(v)).map_err(fail)?,
            None => draft.reset(&at("speed_sources")).map_err(fail)?,
        }
        if p.speed_sources_off.is_empty() {
            draft.reset(&at("speed_sources_off")).map_err(fail)?;
        } else {
            draft
                .set(&at("speed_sources_off"), list(&p.speed_sources_off))
                .map_err(fail)?;
        }
        for (k, v) in [
            ("download_factor", p.download_factor),
            ("upload_factor", p.upload_factor),
        ] {
            match v {
                Some(v) => draft.set(&at(k), Value::from(v)).map_err(fail)?,
                None => draft.reset(&at(k)).map_err(fail)?,
            }
        }
        draft.reset(&at("profiles")).map_err(fail)?;
        for x in &p.profiles {
            draft
                .add_ppp_profile(i, &x.name, x.download_factor, x.upload_factor)
                .map_err(|err| invalid(format!("{err:#}")))?;
        }
        changes.push("ppp_speed".into());
    }
    if changes.is_empty() {
        return Err(invalid("There is no change to save."));
    }
    let new_text = draft.text();
    let typed: HashSet<PathBuf> = pending.iter().map(|p| p.path.clone()).collect();
    // The config rules, then the `lqosync3 check` rules, as the TUI preview runs them.
    let new_cfg = Config::from_toml_str(&new_text).map_err(|err| invalid(format!("{err:#}")))?;
    let lines = crate::cli::check_with(&new_cfg, owner_uid, &typed);
    let errors: Vec<&str> = lines
        .iter()
        .filter(|l| l.level == crate::cli::Level::Error)
        .map(|l| l.text.as_str())
        .collect();
    if !errors.is_empty() {
        return Err(invalid(errors.join("\n")));
    }
    let warnings: Vec<String> = lines
        .into_iter()
        .filter(|l| l.level == crate::cli::Level::Warn)
        .map(|l| l.text)
        .collect();
    let state_dir = Path::new(&cfg.runtime.state_dir);
    let saved = apply(
        config_path,
        &digest,
        &new_text,
        &pending,
        state_dir,
        cfg.runtime.keep_backups,
        now,
    )
    .map_err(|err| match err {
        ApplyError::Changed { .. } => (
            "conflict",
            "The configuration changed during the save. Load the page again.".to_string(),
        ),
        ApplyError::Io(m) => internal(m),
    })?;
    let id = router_id(&name);
    let mut warnings = warnings;
    let event = RouterEvent {
        at: now,
        actor: req.actor.clone(),
        router_id: id.clone(),
        router: name,
        action: action.into(),
        changes,
        digest: saved.clone(),
    };
    if let Err(err) = audit(state_dir, &event) {
        warnings.push(format!(
            "The change is saved, but the audit log failed: {err:#}"
        ));
    }
    Ok(RouterEditReply {
        router_id: id,
        digest: saved,
        reload: reload(&new_cfg),
        warnings,
    })
}

/// The `router-edit` command: one JSON request in, one JSON outcome out.
pub fn run(config_path: &Path, input: &str, now: u64) -> RouterEditOutcome {
    let outcome = |code: &str, message: String, reply| RouterEditOutcome {
        code: code.into(),
        message,
        reply,
    };
    match serde_json::from_str::<RouterEditRequest>(input) {
        Err(_) => outcome("invalid", "The request is not valid.".into(), None),
        // Secret files belong to root, as for the service.
        Ok(req) => match edit(config_path, &req, now, 0, &signal_reload) {
            Ok(reply) => outcome("ok", String::new(), Some(reply)),
            Err((code, message)) => outcome(code, message, None),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use web_contract::routers::RouterEdit;
    use web_contract::source_studio::{AccessProfileEdit, SecretInput, WriteScope};

    // A self-signed test certificate, not a production CA.
    const PEM: &str = "-----BEGIN CERTIFICATE-----\nMIIBiDCCAS+gAwIBAgIUZf3VepY3yl6fqQAXCeWnrnJdMQAwCgYIKoZIzj0EAwIw\nGjEYMBYGA1UEAwwPbHFvc3luYy10ZXN0LWNhMB4XDTI2MTEyMTAxMTA1MFoXDTM2\nMTExODAxMTA1MFowGjEYMBYGA1UEAwwPbHFvc3luYy10ZXN0LWNhMFkwEwYHKoZI\nzj0CAQYIKoZIzj0DAQcDQgAEopy7BPMP9XGreg2+s3awmsQjv7+yOFyriXzeFREP\nHWWp9fCAugr5nkYVf2mIIzpoTKtRbVwt5TwDPSlYcdqAJaNTMFEwHQYDVR0OBBYE\nFLTiCxN+BFvd4hOLc39oYBeVPD13MB8GA1UdIwQYMBaAFLTiCxN+BFvd4hOLc39o\nYBeVPD13MA8GA1UdEwEB/wQFMAMBAf8wCgYIKoZIzj0EAwIDRwAwRAIgWub+R96Z\nb8bJ98ZcUIjLtVUaF7ubS4pZM1+s2d55bSkCIAGQqvndr+Plh3nV08g1QAIznnuf\npYwrUvqbP7BJuqTZ\n-----END CERTIFICATE-----\n";

    struct Env {
        dir: tempfile::TempDir,
        config: PathBuf,
    }
    fn env() -> Env {
        let dir = tempfile::tempdir().unwrap();
        let lqos = dir.path().join("lqos");
        std::fs::create_dir_all(&lqos).unwrap();
        std::fs::create_dir_all(dir.path().join("secrets")).unwrap();
        let pw = dir.path().join("secrets/R1.password");
        std::fs::write(&pw, "old").unwrap();
        std::fs::set_permissions(&pw, std::fs::Permissions::from_mode(0o600)).unwrap();
        let config = dir.path().join("lqosync3.toml");
        std::fs::write(
            &config,
            format!(
                "[runtime]\nstate_dir = \"{}\"\n[libreqos]\ntarget = \"v2_pair\"\ndirectory = \"{}\"\n\n\
                 [[routers]]\nname = \"R1\"\naddress = \"192.0.2.1\"\nusername = \"u\"\npassword_file = \"{}\"\n[routers.pppoe]\nenabled = true\n",
                dir.path().join("state").display(),
                lqos.display(),
                pw.display()
            ),
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("state")).unwrap();
        Env { dir, config }
    }
    fn digest(e: &Env) -> String {
        config_digest(&std::fs::read(&e.config).unwrap())
    }
    fn request(router_id: Option<&str>, edit: RouterEdit) -> RouterEditRequest {
        RouterEditRequest {
            actor: "operator-a".into(),
            router_id: router_id.map(Into::into),
            edit,
        }
    }
    fn me() -> u32 {
        // SAFETY: geteuid has no preconditions.
        unsafe { libc::geteuid() }
    }
    fn no_reload(_: &Config) -> String {
        "test".into()
    }

    #[test]
    fn a_new_router_is_saved_disabled_with_its_secret_and_an_audit_line() {
        let e = env();
        let edit = RouterEdit {
            expected_digest: digest(&e),
            name: Some("Core-01".into()),
            address: Some("192.0.2.9".into()),
            username: Some("api".into()),
            password: Some("new-secret-value".into()),
            port: Some(8729),
            tls: Some(true),
            ..Default::default()
        };
        let reply = edit_ok(&e, None, edit);
        assert_eq!(reply.router_id, router_id("Core-01"));
        assert_eq!(reply.reload, "test");
        let cfg = Config::from_toml_str(&std::fs::read_to_string(&e.config).unwrap()).unwrap();
        let core = cfg.routers.iter().find(|r| r.name == "Core-01").unwrap();
        assert!(!core.enabled, "a new router waits for an explicit enable");
        assert!(!core.reads_subscribers());
        let secret = e.dir.path().join("secrets/Core-01.password");
        // Secret files end with a newline; the service reads them trimmed.
        assert_eq!(
            std::fs::read_to_string(&secret).unwrap().trim_end(),
            "new-secret-value"
        );
        assert_eq!(
            std::fs::metadata(&secret).unwrap().permissions().mode() & 0o077,
            0
        );
        let log = std::fs::read_to_string(e.dir.path().join("state").join(AUDIT)).unwrap();
        assert!(log.contains("\"action\":\"create\"") && log.contains("operator-a"));
        assert!(!log.contains("new-secret-value"), "{log}");
        assert_eq!(reply.digest, digest(&e));
    }

    fn edit_ok(e: &Env, id: Option<&str>, change: RouterEdit) -> RouterEditReply {
        edit(&e.config, &request(id, change), 1_000, me(), &no_reload).unwrap()
    }

    fn profile(id: &str, username: &str, password: Option<&str>) -> AccessProfileEdit {
        AccessProfileEdit {
            id: id.into(),
            label: format!("Profile {id}"),
            username: username.into(),
            password: password.map(|p| SecretInput(p.into())),
            supported_writes: vec![],
        }
    }

    fn profiles_edit(e: &Env, list: Vec<AccessProfileEdit>) -> RouterEdit {
        RouterEdit {
            expected_digest: digest(e),
            access_profiles: Some(list),
            ..Default::default()
        }
    }

    #[test]
    fn access_profiles_save_their_secrets_and_keep_an_absent_password() {
        let e = env();
        let id = router_id("R1");
        let mut reader = profile("reader", "ro", Some("reader-secret"));
        reader.supported_writes = vec![WriteScope::WanAddressLists];
        edit_ok(
            &e,
            Some(&id),
            profiles_edit(&e, vec![profile("default", "api", None), reader]),
        );
        let load = || Config::from_toml_str(&std::fs::read_to_string(&e.config).unwrap()).unwrap();
        let cfg = load();
        let r1 = &cfg.routers[0];
        assert_eq!(r1.username, "api");
        assert_eq!(r1.access_profiles.len(), 1);
        let p = &r1.access_profiles[0];
        assert_eq!((p.id.as_str(), p.username.as_str()), ("reader", "ro"));
        assert_eq!(p.supported_writes, [WriteScope::WanAddressLists]);
        let file = e.dir.path().join("secrets/R1.reader.password");
        assert_eq!(Path::new(&p.password_file), file.as_path());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap().trim_end(),
            "reader-secret"
        );
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o077,
            0
        );
        assert_eq!(
            std::fs::read_to_string(e.dir.path().join("secrets/R1.password"))
                .unwrap()
                .trim_end(),
            "old",
            "the default credential stays"
        );
        assert!(!cfg.wan_writer.enabled);
        // An absent password keeps the saved secret of that profile.
        let mut renamed = profile("reader", "ro2", None);
        renamed.label = "Read only".into();
        edit_ok(&e, Some(&id), profiles_edit(&e, vec![renamed]));
        let cfg = load();
        assert_eq!(cfg.routers[0].access_profiles[0].label, "Read only");
        assert_eq!(
            cfg.routers[0].username, "api",
            "an absent default keeps the credential"
        );
        assert_eq!(
            std::fs::read_to_string(&file).unwrap().trim_end(),
            "reader-secret"
        );
        // An empty list removes every extra profile; the router credential stays.
        edit_ok(&e, Some(&id), profiles_edit(&e, vec![]));
        let cfg = load();
        assert!(cfg.routers[0].access_profiles.is_empty());
        assert_eq!(
            cfg.routers[0].profile_credential("default").map(|c| c.0),
            Some("api")
        );
        let log = std::fs::read_to_string(e.dir.path().join("state").join(AUDIT)).unwrap();
        assert!(log.contains("access_profiles"), "{log}");
        assert!(!log.contains("reader-secret"), "{log}");
    }

    #[test]
    fn a_default_profile_password_replaces_the_router_credential() {
        let e = env();
        let id = router_id("R1");
        edit_ok(
            &e,
            Some(&id),
            profiles_edit(&e, vec![profile("default", "u", Some("new-default"))]),
        );
        assert_eq!(
            std::fs::read_to_string(e.dir.path().join("secrets/R1.password"))
                .unwrap()
                .trim_end(),
            "new-default"
        );
    }

    #[test]
    fn access_profile_edits_refuse_unsafe_input_without_changes() {
        let e = env();
        let id = router_id("R1");
        let before = std::fs::read_to_string(&e.config).unwrap();
        let mut writes_default = profile("default", "u", None);
        writes_default.supported_writes = vec![WriteScope::WanAddressLists];
        let cases: Vec<(Vec<AccessProfileEdit>, Option<&str>)> = vec![
            (vec![profile("reader", "ro", None)], None),
            (
                vec![profile("default", "a", None), profile("default", "b", None)],
                None,
            ),
            (vec![writes_default], None),
            (vec![profile("default", "a", None)], Some("other-user")),
            (
                (0..8)
                    .map(|i| profile(&format!("p{i}"), "ro", Some("x")))
                    .collect(),
                None,
            ),
            (vec![profile("BAD id", "ro", Some("x"))], None),
            (vec![profile("reader", "ro", Some("two\nlines"))], None),
        ];
        for (list, username) in cases {
            let mut change = profiles_edit(&e, list.clone());
            change.username = username.map(Into::into);
            let r = edit(
                &e.config,
                &request(Some(&id), change),
                1_000,
                me(),
                &no_reload,
            );
            assert_eq!(r.as_ref().map_err(|f| f.0), Err("invalid"), "{list:?}");
            assert_eq!(std::fs::read_to_string(&e.config).unwrap(), before);
        }
        assert!(!e.dir.path().join("secrets/R1.p0.password").exists());
    }

    #[test]
    fn an_update_keeps_the_name_and_a_blank_credential_and_writes_a_managed_ca() {
        let e = env();
        let id = router_id("R1");
        let reply = edit_ok(
            &e,
            Some(&id),
            RouterEdit {
                expected_digest: digest(&e),
                address: Some("r1.example.net".into()),
                tls_verify: Some(true),
                ca_pem: Some(PEM.into()),
                dhcp: Some(true),
                location: Some([14.5, 121.0]),
                ..Default::default()
            },
        );
        assert_eq!(reply.router_id, id);
        let text = std::fs::read_to_string(&e.config).unwrap();
        let cfg = Config::from_toml_str(&text).unwrap();
        let r1 = &cfg.routers[0];
        assert_eq!(r1.address, "r1.example.net");
        assert!(r1.dhcp.enabled && r1.pppoe.enabled);
        assert_eq!(r1.latitude, Some(14.5));
        assert_eq!(
            Path::new(&r1.tls_ca_file),
            e.dir.path().join("ca/R1.pem").as_path()
        );
        assert_eq!(
            std::fs::read_to_string(&r1.tls_ca_file).unwrap().trim_end(),
            PEM.trim_end()
        );
        assert_eq!(
            std::fs::read_to_string(e.dir.path().join("secrets/R1.password"))
                .unwrap()
                .trim_end(),
            "old",
            "an absent credential keeps the current one"
        );
        // A rename is refused: the name is the identity.
        let err = edit(
            &e.config,
            &request(
                Some(&id),
                RouterEdit {
                    expected_digest: digest(&e),
                    name: Some("R2".into()),
                    port: Some(8728),
                    ..Default::default()
                },
            ),
            1_001,
            me(),
            &no_reload,
        )
        .unwrap_err();
        assert_eq!(err.0, "invalid");
    }

    #[test]
    fn a_stale_digest_bad_input_or_unknown_router_changes_nothing() {
        let e = env();
        let before = std::fs::read_to_string(&e.config).unwrap();
        let id = router_id("R1");
        let cases: Vec<(Option<String>, RouterEdit, &str)> = vec![
            (
                Some(id.clone()),
                RouterEdit {
                    expected_digest: "0000000000000000".into(),
                    port: Some(8728),
                    ..Default::default()
                },
                "conflict",
            ),
            (
                Some(id.clone()),
                RouterEdit {
                    expected_digest: digest(&e),
                    address: Some("192.0.2.1; reboot".into()),
                    ..Default::default()
                },
                "invalid",
            ),
            (
                Some(id.clone()),
                RouterEdit {
                    expected_digest: digest(&e),
                    ca_pem: Some("not a certificate".into()),
                    ..Default::default()
                },
                "invalid",
            ),
            (
                Some(id.clone()),
                RouterEdit {
                    expected_digest: digest(&e),
                    ca_pem: Some(
                        "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n".into(),
                    ),
                    ..Default::default()
                },
                "invalid",
            ),
            (
                Some(id.clone()),
                RouterEdit {
                    expected_digest: digest(&e),
                    ..Default::default()
                },
                "invalid",
            ),
            (
                Some("lq3-ffffffffffffffff".into()),
                RouterEdit {
                    expected_digest: digest(&e),
                    port: Some(8728),
                    ..Default::default()
                },
                "not_found",
            ),
            (
                None,
                RouterEdit {
                    expected_digest: digest(&e),
                    name: Some("R1".into()),
                    address: Some("192.0.2.2".into()),
                    username: Some("u".into()),
                    password: Some("x".into()),
                    ..Default::default()
                },
                "invalid",
            ),
            (
                None,
                RouterEdit {
                    expected_digest: digest(&e),
                    name: Some("R2".into()),
                    address: Some("192.0.2.2".into()),
                    username: Some("u".into()),
                    ..Default::default()
                },
                "invalid",
            ),
        ];
        for (id, edit_, code) in cases {
            let err = edit(
                &e.config,
                &request(id.as_deref(), edit_),
                1_000,
                me(),
                &no_reload,
            )
            .unwrap_err();
            assert_eq!(err.0, code, "{}", err.1);
        }
        assert_eq!(std::fs::read_to_string(&e.config).unwrap(), before);
        assert!(!e.dir.path().join("state").join(AUDIT).exists());
        // The command answers a malformed request without a panic or a write.
        let out = run(
            &e.config,
            "{\"actor\":\"a\",\"edit\":{\"command\":\"x\"}}",
            1_000,
        );
        assert_eq!(out.code, "invalid");
    }

    #[test]
    fn disable_writes_false_and_enable_removes_the_key() {
        let e = env();
        let id = router_id("R1");
        let off = RouterEdit {
            expected_digest: digest(&e),
            enabled: Some(false),
            ..Default::default()
        };
        edit_ok(&e, Some(&id), off);
        let text = std::fs::read_to_string(&e.config).unwrap();
        assert!(text.contains("enabled = false"), "{text}");
        assert!(!Config::from_toml_str(&text).unwrap().routers[0].enabled);
        let on = RouterEdit {
            expected_digest: digest(&e),
            enabled: Some(true),
            ..Default::default()
        };
        edit_ok(&e, Some(&id), on);
        let text = std::fs::read_to_string(&e.config).unwrap();
        assert!(!text.contains("enabled = false"), "{text}");
        let cfg = Config::from_toml_str(&text).unwrap();
        assert!(cfg.routers[0].enabled && cfg.routers[0].pppoe.enabled);
        let log = std::fs::read_to_string(e.dir.path().join("state").join(AUDIT)).unwrap();
        let actions: Vec<String> = log
            .lines()
            .map(|l| serde_json::from_str::<RouterEvent>(l).unwrap().action)
            .collect();
        assert_eq!(actions, ["disable", "enable"]);
        // A new router cannot start enabled.
        let err = edit(
            &e.config,
            &request(
                None,
                RouterEdit {
                    expected_digest: digest(&e),
                    name: Some("R9".into()),
                    address: Some("192.0.2.9".into()),
                    username: Some("u".into()),
                    password: Some("x".into()),
                    enabled: Some(true),
                    ..Default::default()
                },
            ),
            1_000,
            me(),
            &no_reload,
        )
        .unwrap_err();
        assert_eq!(err.0, "invalid");
    }

    #[test]
    fn lists_replace_the_whole_list_and_bad_entries_change_nothing() {
        use web_contract::routers::DhcpClientOverride;
        let e = env();
        let id = router_id("R1");
        let client = |mac: &str, down: f64| DhcpClientOverride {
            mac: mac.into(),
            download_mbps: down,
            upload_mbps: 5.0,
            name: Some("Office".into()),
        };
        edit_ok(
            &e,
            Some(&id),
            RouterEdit {
                expected_digest: digest(&e),
                exclude_ppp_profiles: Some(vec!["staff".into(), "test-*".into()]),
                exclude_ips: Some(vec!["100.64.9.0/24".into()]),
                dhcp_clients: Some(vec![
                    client("02-00-00-00-0a-01", 20.0),
                    client("02:00:00:00:0a:02", 30.0),
                ]),
                ..Default::default()
            },
        );
        let cfg = Config::from_toml_str(&std::fs::read_to_string(&e.config).unwrap()).unwrap();
        let r1 = &cfg.routers[0];
        assert_eq!(r1.exclude.ppp_profiles, ["staff", "test-*"]);
        assert_eq!(r1.exclude.ips, ["100.64.9.0/24"]);
        let macs: Vec<_> = r1.dhcp.clients.iter().map(|c| c.mac.as_str()).collect();
        assert_eq!(
            macs,
            ["02:00:00:00:0A:01", "02:00:00:00:0A:02"],
            "normalized, in order"
        );
        // A new list replaces the old one; an empty list removes the key.
        edit_ok(
            &e,
            Some(&id),
            RouterEdit {
                expected_digest: digest(&e),
                exclude_ppp_profiles: Some(vec![]),
                dhcp_clients: Some(vec![client("02:00:00:00:0a:02", 40.0)]),
                ..Default::default()
            },
        );
        let text = std::fs::read_to_string(&e.config).unwrap();
        let cfg = Config::from_toml_str(&text).unwrap();
        assert!(cfg.routers[0].exclude.ppp_profiles.is_empty());
        assert_eq!(cfg.routers[0].dhcp.clients.len(), 1);
        assert_eq!(cfg.routers[0].dhcp.clients[0].download_mbps, 40.0);
        let before = text;
        for bad in [
            RouterEdit {
                exclude_ips: Some(vec!["100.64.9.0/33".into()]),
                ..Default::default()
            },
            RouterEdit {
                dhcp_clients: Some(vec![client("not-a-mac", 1.0)]),
                ..Default::default()
            },
            RouterEdit {
                dhcp_clients: Some(vec![
                    client("02:00:00:00:0a:01", 1.0),
                    client("02-00-00-00-0A-01", 2.0),
                ]),
                ..Default::default()
            },
            RouterEdit {
                dhcp_clients: Some(vec![client("02:00:00:00:0a:01", 0.0)]),
                ..Default::default()
            },
            RouterEdit {
                exclude_dhcp_servers: Some(vec![" ".into()]),
                ..Default::default()
            },
        ] {
            let change = RouterEdit {
                expected_digest: digest(&e),
                ..bad
            };
            let err = edit(
                &e.config,
                &request(Some(&id), change),
                1_000,
                me(),
                &no_reload,
            )
            .unwrap_err();
            assert_eq!(err.0, "invalid", "{}", err.1);
        }
        assert_eq!(std::fs::read_to_string(&e.config).unwrap(), before);
    }

    #[test]
    fn dhcp_server_settings_replace_the_list_and_the_config_rules_check_them() {
        use web_contract::routers::DhcpServerSetting;
        let e = env();
        let id = router_id("R1");
        let server = |name: &str, mode: &str, sources: Option<Vec<&str>>| DhcpServerSetting {
            name: name.into(),
            mode: mode.into(),
            speed_sources: sources.map(|v| v.into_iter().map(Into::into).collect()),
            default_plan_down_mbps: Some(50.0),
            default_plan_up_mbps: Some(10.0),
            ..Default::default()
        };
        edit_ok(
            &e,
            Some(&id),
            RouterEdit {
                expected_digest: digest(&e),
                dhcp_server_mode: Some("per_plan".into()),
                dhcp_servers: Some(vec![
                    server("LAN", "per_site", None),
                    server("GUEST", "per_plan", Some(vec!["lease_comment", "settings"])),
                ]),
                ..Default::default()
            },
        );
        let cfg = Config::from_toml_str(&std::fs::read_to_string(&e.config).unwrap()).unwrap();
        let d = &cfg.routers[0].dhcp;
        assert_eq!(d.server_mode, crate::config::DhcpMode::PerPlan);
        let names: Vec<_> = d.servers.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["LAN", "GUEST"]);
        assert_eq!(d.servers[1].speed_sources.as_ref().map(Vec::len), Some(2));
        assert_eq!(d.servers[0].default_plan_down_mbps, Some(50.0));
        // A shorter list replaces the old one.
        edit_ok(
            &e,
            Some(&id),
            RouterEdit {
                expected_digest: digest(&e),
                dhcp_servers: Some(vec![server("GUEST", "per_site", None)]),
                ..Default::default()
            },
        );
        let before = std::fs::read_to_string(&e.config).unwrap();
        let cfg = Config::from_toml_str(&before).unwrap();
        assert_eq!(cfg.routers[0].dhcp.servers.len(), 1);
        for bad in [
            vec![server("LAN", "per_site", Some(vec!["lease_comment"]))],
            vec![
                server("LAN", "per_site", None),
                server("LAN", "per_plan", None),
            ],
            vec![server("LAN", "weekly", None)],
            vec![server(
                "LAN",
                "per_plan",
                Some(vec!["settings", "settings"]),
            )],
            vec![server("LAN", "per_plan", Some(vec![]))],
        ] {
            let change = RouterEdit {
                expected_digest: digest(&e),
                dhcp_servers: Some(bad),
                ..Default::default()
            };
            let err = edit(
                &e.config,
                &request(Some(&id), change),
                1_000,
                me(),
                &no_reload,
            )
            .unwrap_err();
            assert_eq!(err.0, "invalid", "{}", err.1);
        }
        assert_eq!(std::fs::read_to_string(&e.config).unwrap(), before);
    }

    fn ppp(
        order: Option<Vec<&str>>,
        off: Vec<&str>,
        down: Option<f64>,
        profiles: Vec<(&str, f64, f64)>,
    ) -> web_contract::routers::PppSpeedSetting {
        web_contract::routers::PppSpeedSetting {
            speed_sources: order.map(|v| v.into_iter().map(Into::into).collect()),
            speed_sources_off: off.into_iter().map(Into::into).collect(),
            download_factor: down,
            upload_factor: down,
            profiles: profiles
                .into_iter()
                .map(|(n, d, u)| web_contract::routers::PppProfileSetting {
                    name: n.into(),
                    download_factor: d,
                    upload_factor: u,
                })
                .collect(),
        }
    }

    fn ppp_edit(e: &Env, setting: web_contract::routers::PppSpeedSetting) -> RouterEdit {
        RouterEdit {
            expected_digest: digest(e),
            ppp_per_plan_node: Some(true),
            ppp_speed: Some(setting),
            ..Default::default()
        }
    }

    #[test]
    fn ppp_speed_edit_writes_router_keys() {
        use crate::config::PppSource as P;
        let e = env();
        let id = router_id("R1");
        let change = ppp_edit(
            &e,
            ppp(
                Some(vec!["profile_name", "secret_comment", "default"]),
                vec!["secret_comment"],
                Some(0.6),
                vec![("Gold", 0.5, 0.4)],
            ),
        );
        edit_ok(&e, Some(&id), change);
        let cfg = Config::from_toml_str(&std::fs::read_to_string(&e.config).unwrap()).unwrap();
        let p = &cfg.routers[0].pppoe;
        assert_eq!(p.sources(&cfg.speed), vec![P::ProfileName, P::Default]);
        assert_eq!(p.speed_sources_off, vec![P::SecretComment]);
        assert_eq!(p.factors(&cfg.bandwidth_defaults, None), (0.6, 0.6));
        assert_eq!(p.factors(&cfg.bandwidth_defaults, Some("Gold")), (0.5, 0.4));
    }

    #[test]
    fn ppp_speed_edit_clears_absent_keys() {
        let e = env();
        let id = router_id("R1");
        let change = ppp_edit(
            &e,
            ppp(
                Some(vec!["default"]),
                vec![],
                Some(0.6),
                vec![("Gold", 0.5, 0.5)],
            ),
        );
        edit_ok(&e, Some(&id), change);
        let change = ppp_edit(&e, ppp(None, vec![], None, vec![]));
        edit_ok(&e, Some(&id), change);
        let cfg = Config::from_toml_str(&std::fs::read_to_string(&e.config).unwrap()).unwrap();
        let p = &cfg.routers[0].pppoe;
        assert_eq!(p.speed_sources, None);
        assert_eq!((p.download_factor, p.upload_factor), (None, None));
        assert!(p.profiles.is_empty() && p.speed_sources_off.is_empty());
    }

    #[test]
    fn ppp_speed_edit_refuses_bad_values() {
        let e = env();
        let id = router_id("R1");
        let before = std::fs::read_to_string(&e.config).unwrap();
        for bad in [
            ppp(Some(vec!["weekly"]), vec![], None, vec![]),
            ppp(Some(vec!["default", "default"]), vec![], None, vec![]),
            ppp(None, vec![], Some(0.0), vec![]),
            ppp(None, vec![], Some(f64::NAN), vec![]),
            ppp(Some(vec!["default"]), vec!["default"], None, vec![]),
            ppp(
                None,
                vec![],
                None,
                vec![("Gold", 1.0, 1.0), ("Gold", 1.0, 1.0)],
            ),
            ppp(None, vec![], None, vec![(" Gold", 1.0, 1.0)]),
        ] {
            let err = edit(
                &e.config,
                &request(Some(&id), ppp_edit(&e, bad)),
                1_000,
                me(),
                &no_reload,
            )
            .unwrap_err();
            assert_eq!(err.0, "invalid", "{}", err.1);
        }
        assert_eq!(std::fs::read_to_string(&e.config).unwrap(), before);
    }

    #[test]
    fn ppp_speed_edit_on_create_is_refused() {
        let e = env();
        let change = RouterEdit {
            expected_digest: digest(&e),
            name: Some("R2".into()),
            address: Some("192.0.2.9".into()),
            username: Some("u".into()),
            password: Some("p".into()),
            ppp_speed: Some(ppp(None, vec![], None, vec![])),
            ..Default::default()
        };
        let err = edit(&e.config, &request(None, change), 1_000, me(), &no_reload).unwrap_err();
        assert_eq!(err.1, "Add PPP speed settings after the router is saved.");
    }

    #[test]
    fn the_audit_log_rotates_at_its_limit() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(AUDIT), vec![b'x'; AUDIT_MAX as usize]).unwrap();
        audit(dir.path(), &RouterEvent::default()).unwrap();
        assert!(dir.path().join(format!("{AUDIT}.1")).exists());
        assert!(std::fs::metadata(dir.path().join(AUDIT)).unwrap().len() < 1024);
    }
}
