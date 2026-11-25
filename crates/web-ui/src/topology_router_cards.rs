//! Cached router metadata and the shared connection editor for canvas cards.
use crate::router_form::Ctx;
use leptos::prelude::*;
use web_contract::{Principal, routers::RouterInventory, source_studio::StudioCapabilities};

#[derive(Clone, Copy)]
pub(crate) struct RouterWorkspace {
    pub ctx: Ctx,
    pub caps: RwSignal<Option<StudioCapabilities>>,
    pub error: RwSignal<String>,
    pub evidence: RwSignal<
        std::collections::BTreeMap<String, web_contract::source_studio::RouterSourceConfig>,
    >,
}

pub(crate) fn workspace(session: RwSignal<Option<Principal>>) -> RouterWorkspace {
    let ctx = Ctx {
        inventory: RwSignal::new(None),
        refresh: RwSignal::new(0),
        saved: RwSignal::new(None),
        session,
    };
    let caps = RwSignal::new(None);
    let error = RwSignal::new(String::new());
    let evidence = RwSignal::new(std::collections::BTreeMap::new());
    let generation = StoredValue::new(0_u64);
    let previous_actor = StoredValue::new(None::<(String, String)>);
    let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let end = alive.clone();
    on_cleanup(move || end.store(false, std::sync::atomic::Ordering::Relaxed));
    Effect::new(move |_| {
        let actor = session.get().map(|p| (p.username, p.csrf));
        ctx.refresh.track();
        if previous_actor.get_value() != actor {
            ctx.inventory.set(None);
            ctx.saved.set(None);
            caps.set(None);
            evidence.update(|m| m.clear());
            previous_actor.set_value(actor.clone());
        }
        generation.update_value(|n| *n = n.wrapping_add(1));
        let seq = generation.get_value();
        let alive = alive.clone();
        leptos::task::spawn_local(async move {
            let inventory =
                crate::topology_studio_api::get::<RouterInventory>(session, "/api/v1/routers")
                    .await;
            let capabilities = crate::topology_studio_api::get::<StudioCapabilities>(
                session,
                "/api/v1/topology/source-capabilities",
            )
            .await;
            if !alive.load(std::sync::atomic::Ordering::Relaxed)
                || generation.get_value() != seq
                || actor != session.get_untracked().map(|p| (p.username, p.csrf))
            {
                return;
            }
            caps.set(
                capabilities
                    .ok()
                    .filter(|c| c.version == web_contract::source_studio::VERSION),
            );
            match inventory {
                Ok(value) => {
                    let ids = value
                        .routers
                        .iter()
                        .map(|r| r.id.clone())
                        .collect::<Vec<_>>();
                    ctx.inventory.set(Some(value));
                    error.set(String::new());
                    if caps.get_untracked().is_some() {
                        for id in ids {
                            let answer = crate::topology_studio_api::get::<
                                web_contract::source_studio::RouterSourceConfig,
                            >(
                                session,
                                &format!(
                                    "/api/v1/routers/{}/source-config",
                                    crate::topology_studio_api::encoded(&id)
                                ),
                            )
                            .await;
                            if !alive.load(std::sync::atomic::Ordering::Relaxed)
                                || generation.get_value() != seq
                                || actor != session.get_untracked().map(|p| (p.username, p.csrf))
                            {
                                return;
                            }
                            if let Ok(c) = answer
                                && c.version == web_contract::source_studio::VERSION
                                && c.router_id == id
                            {
                                evidence.update(
                                    |m: &mut std::collections::BTreeMap<
                                        String,
                                        web_contract::source_studio::RouterSourceConfig,
                                    >| {
                                        let newer = m
                                            .get(&id)
                                            .and_then(|old| old.policy_revision.as_deref())
                                            .and_then(|r| r.parse::<u64>().ok())
                                            > c.policy_revision
                                                .as_deref()
                                                .and_then(|r| r.parse::<u64>().ok());
                                        if !newer {
                                            m.insert(id.clone(), c);
                                        }
                                    },
                                );
                            }
                        }
                    }
                }
                Err(e) => error.set(e.message),
            }
        });
    });
    RouterWorkspace {
        ctx,
        caps,
        error,
        evidence,
    }
}

#[component]
pub(crate) fn ConnectionCard(
    state: RouterWorkspace,
    router_id: String,
    visible: Signal<bool>,
    data: RwSignal<Option<web_contract::topology::TopologySummary>>,
    projection: RwSignal<Option<web_contract::source_studio::CandidateSummary>>,
    busy: RwSignal<bool>,
    load_saved: Callback<()>,
    on_closed: Callback<()>,
    reload_canvas: Callback<()>,
) -> impl IntoView {
    let open = RwSignal::new(true);
    let router_id = RwSignal::new(Some(router_id));
    view! {<crate::topology_studio::Studio inline=true open router_id
    session=state.ctx.session data projection load_saved fields_visible=visible
    shared_context=state.ctx busy_state=busy on_closed reload_canvas on_evidence=Callback::new(move|c:web_contract::source_studio::RouterSourceConfig|state.evidence.update(|m|{m.insert(c.router_id.clone(),c);}))/>}
}

/// A source group card: the rules of the policy that makes the group, with the Studio
/// preview and save controllers of its router.
#[component]
pub(crate) fn GroupCard(
    state: RouterWorkspace,
    router_id: String,
    kind: web_contract::source_studio::SourceKind,
    visible: Signal<bool>,
    data: RwSignal<Option<web_contract::topology::TopologySummary>>,
    projection: RwSignal<Option<web_contract::source_studio::CandidateSummary>>,
    busy: RwSignal<bool>,
    load_saved: Callback<()>,
    on_closed: Callback<()>,
) -> impl IntoView {
    let open = RwSignal::new(true);
    let router_id = RwSignal::new(Some(router_id));
    view! {<crate::topology_studio::Studio inline=true open router_id group=kind
    session=state.ctx.session data projection load_saved fields_visible=visible
    shared_context=state.ctx busy_state=busy on_closed/>}
}
