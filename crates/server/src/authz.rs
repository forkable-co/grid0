//! grid0's ReBAC schema + the Postgres-backed tuple store.
//!
//! The schema (object types, which relations grant which permission, how
//! permissions inherit) is app policy, so it lives here, not in `0-libs`
//! (0-contrib core rules 8–9). The generic walk is `zero_authz::Engine`.
//!
//! Evaluation strategy: load the tenant's tuples (RLS-scoped by the transaction)
//! into an in-memory `MemStore`, then evaluate synchronously — the `TupleStore`
//! trait is synchronous, and a tenant's grant set is small. Build the engine once
//! per request and reuse it for every check in that request.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;
use zero_authz::{AttrLookup, Engine, MemStore, ObjectRef, Policy, Rule, Tuple};

use crate::error::Result;

/// The fully-built permission engine for one tenant: its tuple set plus grid0's
/// policy, ready for synchronous `check`s.
pub type GridEngine = Engine<MemStore, GridPolicy>;

/// Object types in grid0's authz graph.
pub const WORKBOOK: &str = "workbook";
pub const FOLDER: &str = "folder";

/// Permissions.
pub const VIEW: &str = "view";
pub const EDIT: &str = "edit";
pub const MANAGE: &str = "manage";

/// The inheritance edge: a workbook/folder `parent@folder`.
pub const PARENT: &str = "parent";

/// Relations that may be granted directly to a user.
pub const GRANTABLE: [&str; 3] = ["viewer", "editor", "owner"];

/// grid0's permission schema. A viewer can view; an editor can view+edit; an
/// owner can additionally manage (share). Workbooks and folders inherit from a
/// parent folder. Unknown `(type, perm)` pairs deny (fail-closed).
pub struct GridPolicy;

impl Policy for GridPolicy {
    fn rule(&self, typ: &str, perm: &str, _attrs: &dyn AttrLookup) -> Rule {
        match (typ, perm) {
            (WORKBOOK, VIEW) | (FOLDER, VIEW) => {
                Rule::new(&["owner", "editor", "viewer"], &[(PARENT, VIEW)])
            }
            (WORKBOOK, EDIT) | (FOLDER, EDIT) => Rule::new(&["owner", "editor"], &[(PARENT, EDIT)]),
            (WORKBOOK, MANAGE) | (FOLDER, MANAGE) => Rule::new(&["owner"], &[(PARENT, MANAGE)]),
            _ => Rule::deny(),
        }
    }
}

/// Load the tenant's relationship tuples (RLS-scoped by `tx`) into an engine for
/// synchronous permission checks.
pub async fn load_engine(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
) -> Result<Engine<MemStore, GridPolicy>> {
    let rows = sqlx::query(
        "select object_type, object_id, relation, subject_type, subject_id from relationships",
    )
    .fetch_all(&mut **tx)
    .await?;

    let mut tuples = Vec::with_capacity(rows.len());
    for r in &rows {
        let object = ObjectRef::new(
            r.get::<String, _>("object_type"),
            r.get::<Uuid, _>("object_id"),
        );
        let relation: String = r.get("relation");
        let subject_type: String = r.get("subject_type");
        let subject_id: Uuid = r.get("subject_id");
        if subject_type == "user" {
            tuples.push(Tuple::user(tenant, object, &relation, subject_id));
        } else {
            tuples.push(Tuple::object(
                tenant,
                object,
                &relation,
                ObjectRef::new(subject_type, subject_id),
            ));
        }
    }
    Ok(Engine::new(MemStore::with(tuples), GridPolicy))
}

/// A short-lived, per-tenant cache of built permission engines.
///
/// `load_engine` reads a tenant's whole relationship set from Postgres on every
/// call. This cache keeps the built engine for a short TTL so repeated checks for
/// the same tenant are in-memory. It is invalidated explicitly when a grant
/// changes (so a share takes effect at once), with the TTL as a backstop.
///
/// Keyed strictly by `tenant_id`, and only ever populated from a tuple set loaded
/// inside that tenant's RLS-scoped transaction, so it never crosses tenants.
#[derive(Clone)]
pub struct AuthzCache {
    inner: Arc<Mutex<HashMap<Uuid, Cached>>>,
    ttl: Duration,
}

struct Cached {
    engine: Arc<GridEngine>,
    at: Instant,
}

impl AuthzCache {
    pub fn new(ttl: Duration) -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            ttl,
        }
    }

    /// The cached engine for `tenant`, if one was loaded within the TTL.
    pub fn get(&self, tenant: Uuid) -> Option<Arc<GridEngine>> {
        let map = self.lock();
        map.get(&tenant)
            .filter(|c| c.at.elapsed() < self.ttl)
            .map(|c| c.engine.clone())
    }

    fn put(&self, tenant: Uuid, engine: Arc<GridEngine>) {
        self.lock().insert(
            tenant,
            Cached {
                engine,
                at: Instant::now(),
            },
        );
    }

    /// Drop a tenant's cached engine, so the next check reloads it. Called when a
    /// grant is added or revoked so sharing takes effect immediately.
    pub fn invalidate(&self, tenant: Uuid) {
        self.lock().remove(&tenant);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Cached>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The tenant's permission engine, from the cache if fresh, otherwise loaded
/// (RLS-scoped by `tx`) and cached.
pub async fn engine_for(
    cache: &AuthzCache,
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
) -> Result<Arc<GridEngine>> {
    if let Some(engine) = cache.get(tenant) {
        return Ok(engine);
    }
    let engine = Arc::new(load_engine(tx, tenant).await?);
    cache.put(tenant, engine.clone());
    Ok(engine)
}

/// Grant a direct user relation on an object (idempotent).
pub async fn grant_user(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    object_type: &str,
    object_id: Uuid,
    relation: &str,
    user: Uuid,
) -> Result<()> {
    sqlx::query(
        "insert into relationships \
         (tenant_id, object_type, object_id, relation, subject_type, subject_id) \
         values ($1, $2, $3, $4, 'user', $5) on conflict do nothing",
    )
    .bind(tenant)
    .bind(object_type)
    .bind(object_id)
    .bind(relation)
    .bind(user)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Revoke a direct user relation from an object.
pub async fn revoke_user(
    tx: &mut Transaction<'_, Postgres>,
    object_type: &str,
    object_id: Uuid,
    relation: &str,
    user: Uuid,
) -> Result<()> {
    sqlx::query(
        "delete from relationships where object_type = $1 and object_id = $2 \
         and relation = $3 and subject_type = 'user' and subject_id = $4",
    )
    .bind(object_type)
    .bind(object_id)
    .bind(relation)
    .bind(user)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zero_authz::{Engine, MemStore, ObjectRef, Tuple};

    // A workbook inherits `view` from the folder it hangs under: granting a user
    // `viewer` on the folder lets them view the workbook, but not edit it, and a
    // stranger gets nothing. Exercises the `via` inheritance edge, not a constant.
    #[test]
    fn viewer_on_folder_can_view_child_workbook_only() {
        let tenant = Uuid::new_v4();
        let alice = Uuid::new_v4();
        let stranger = Uuid::new_v4();
        let folder = ObjectRef::new(FOLDER, Uuid::new_v4());
        let wb = ObjectRef::new(WORKBOOK, Uuid::new_v4());

        let store = MemStore::with(vec![
            Tuple::object(tenant, wb.clone(), PARENT, folder.clone()),
            Tuple::user(tenant, folder, "viewer", alice),
        ]);
        let engine = Engine::new(store, GridPolicy);

        assert!(
            engine.check(tenant, alice, VIEW, &wb),
            "viewer inherits view"
        );
        assert!(
            !engine.check(tenant, alice, EDIT, &wb),
            "viewer cannot edit"
        );
        assert!(
            !engine.check(tenant, stranger, VIEW, &wb),
            "stranger sees nothing"
        );
    }

    // An owner can manage (share); an editor cannot.
    #[test]
    fn only_owner_manages() {
        let tenant = Uuid::new_v4();
        let owner = Uuid::new_v4();
        let editor = Uuid::new_v4();
        let wb = ObjectRef::new(WORKBOOK, Uuid::new_v4());
        let store = MemStore::with(vec![
            Tuple::user(tenant, wb.clone(), "owner", owner),
            Tuple::user(tenant, wb.clone(), "editor", editor),
        ]);
        let engine = Engine::new(store, GridPolicy);

        assert!(engine.check(tenant, owner, MANAGE, &wb));
        assert!(engine.check(tenant, editor, EDIT, &wb));
        assert!(
            !engine.check(tenant, editor, MANAGE, &wb),
            "editor cannot share"
        );
    }

    fn empty_engine() -> Arc<GridEngine> {
        Arc::new(Engine::new(MemStore::with(Vec::new()), GridPolicy))
    }

    #[test]
    fn authz_cache_returns_a_put_engine_within_ttl() {
        let cache = AuthzCache::new(Duration::from_secs(60));
        let tenant = Uuid::new_v4();
        assert!(cache.get(tenant).is_none(), "nothing cached yet");
        let e = empty_engine();
        cache.put(tenant, e.clone());
        let got = cache.get(tenant).expect("cached within ttl");
        assert!(Arc::ptr_eq(&got, &e), "same engine returned");
    }

    #[test]
    fn authz_cache_invalidate_drops_the_entry() {
        let cache = AuthzCache::new(Duration::from_secs(60));
        let tenant = Uuid::new_v4();
        cache.put(tenant, empty_engine());
        cache.invalidate(tenant);
        assert!(cache.get(tenant).is_none(), "invalidated entry is gone");
    }

    #[test]
    fn authz_cache_expires_past_ttl() {
        let cache = AuthzCache::new(Duration::ZERO);
        let tenant = Uuid::new_v4();
        cache.put(tenant, empty_engine());
        assert!(cache.get(tenant).is_none(), "a zero-TTL entry never hits");
    }

    #[test]
    fn authz_cache_keys_strictly_by_tenant() {
        let cache = AuthzCache::new(Duration::from_secs(60));
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        cache.put(a, empty_engine());
        assert!(cache.get(a).is_some());
        assert!(cache.get(b).is_none(), "a different tenant does not hit");
    }
}
