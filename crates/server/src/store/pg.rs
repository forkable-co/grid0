//! Postgres-backed [`WorkbookStore`]: the `workbooks` `bytea` rows, tenant-scoped
//! by RLS through `zero_tenant::begin_tenant` (so the store enforces tenant
//! isolation exactly as the inline queries would).

use async_trait::async_trait;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use super::{
    HistoryFlags, HistoryMove, StoredWorkbook, UndoSnapshot, Written, WorkbookBody, WorkbookStore,
    WorkbookSummary, HISTORY_CAP,
};
use crate::error::Result;

/// Workbooks stored as `bytea` rows in Postgres.
pub struct PgStore {
    pool: PgPool,
}

impl PgStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn to_summary(r: &sqlx::postgres::PgRow) -> WorkbookSummary {
    WorkbookSummary {
        id: r.get("id"),
        title: r.get("title"),
        format: r.get("format"),
        byte_len: r.get("byte_len"),
        sheet_count: r.get("sheet_count"),
        created_at: r.get("created_at"),
        version: r.get("version"),
        can_undo: r.get("can_undo"),
        can_redo: r.get("can_redo"),
        file0_id: r.get("file0_id"),
    }
}


#[async_trait]
impl WorkbookStore for PgStore {
    async fn read(&self, tenant: Uuid, id: Uuid) -> Result<Option<StoredWorkbook>> {
        let mut tx = zero_tenant::begin_tenant(&self.pool, tenant).await?;
        let row = sqlx::query("select title, format, bytes, version, file0_id from workbooks where id = $1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(row.map(|r| StoredWorkbook {
            title: r.get("title"),
            format: r.get("format"),
            bytes: r.get("bytes"),
            version: r.get("version"),
            file0_id: r.get("file0_id"),
        }))
    }

    async fn head(&self, tenant: Uuid, id: Uuid) -> Result<Option<WorkbookSummary>> {
        let mut tx = zero_tenant::begin_tenant(&self.pool, tenant).await?;
        let row = sqlx::query(
            "select id, title, format, byte_len, sheet_count, created_at::text as created_at, version, file0_id, \
             exists(select 1 from workbook_history h where h.workbook_id = workbooks.id and h.redo = false) as can_undo, \
             exists(select 1 from workbook_history h where h.workbook_id = workbooks.id and h.redo = true)  as can_redo \
             from workbooks where id = $1",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(row.as_ref().map(to_summary))
    }

    async fn list(&self, tenant: Uuid) -> Result<Vec<WorkbookSummary>> {
        let mut tx = zero_tenant::begin_tenant(&self.pool, tenant).await?;
        let rows = sqlx::query(
            "select id, title, format, byte_len, sheet_count, created_at::text as created_at, version, file0_id, \
             exists(select 1 from workbook_history h where h.workbook_id = workbooks.id and h.redo = false) as can_undo, \
             exists(select 1 from workbook_history h where h.workbook_id = workbooks.id and h.redo = true)  as can_redo \
             from workbooks order by created_at desc",
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows.iter().map(to_summary).collect())
    }

    async fn write_edit(
        &self,
        tenant: Uuid,
        id: Uuid,
        body: WorkbookBody<'_>,
        expected: i64,
        undo: UndoSnapshot<'_>,
    ) -> Result<Written> {
        let mut tx = zero_tenant::begin_tenant(&self.pool, tenant).await?;
        // Same optimistic guard as `write`; if it fails nothing below runs and the
        // transaction rolls back, so history never records an edit that didn't land.
        let new_version: Option<i64> = sqlx::query_scalar(
            "update workbooks set bytes = $1, byte_len = $2, sheet_count = $3, \
             version = $4, updated_at = now() where id = $5 and version = $6 returning version",
        )
        .bind(body.bytes)
        .bind(body.bytes.len() as i32)
        .bind(body.sheet_count)
        .bind(body.version)
        .bind(id)
        .bind(expected)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(v) = new_version else {
            tx.commit().await?;
            return Ok(Written::Conflict);
        };
        // Push the pre-edit snapshot onto the undo stack (top = next seq).
        sqlx::query(
            "insert into workbook_history (tenant_id, workbook_id, redo, seq, bytes, sheet_count, label) \
             values ($1, $2, false, \
                coalesce((select max(seq) from workbook_history where workbook_id = $2 and redo = false), 0) + 1, \
                $3, $4, $5)",
        )
        .bind(tenant)
        .bind(id)
        .bind(undo.bytes)
        .bind(undo.sheet_count)
        .bind(undo.label)
        .execute(&mut *tx)
        .await?;
        // A fresh edit invalidates any redo, and the undo stack is capped.
        sqlx::query("delete from workbook_history where workbook_id = $1 and redo = true")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "delete from workbook_history where workbook_id = $1 and redo = false and seq <= \
             (select max(seq) from workbook_history where workbook_id = $1 and redo = false) - $2",
        )
        .bind(id)
        .bind(HISTORY_CAP)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Written::Ok(v))
    }

    async fn undo(&self, tenant: Uuid, id: Uuid, expected: Option<i64>) -> Result<HistoryMove> {
        self.history_move(tenant, id, expected, false).await
    }

    async fn redo(&self, tenant: Uuid, id: Uuid, expected: Option<i64>) -> Result<HistoryMove> {
        self.history_move(tenant, id, expected, true).await
    }
}

impl PgStore {
    /// One undo (`pop_redo = false`) or redo (`pop_redo = true`): pop the top of the
    /// named stack, push the current workbook onto the opposite stack, and restore
    /// the popped snapshot as the live workbook — all in one transaction, guarded on
    /// `expected`. The moved snapshot's `label` names the action, and travels with
    /// it so a later redo/undo reports the same one.
    async fn history_move(
        &self,
        tenant: Uuid,
        id: Uuid,
        expected: Option<i64>,
        pop_redo: bool,
    ) -> Result<HistoryMove> {
        let mut tx = zero_tenant::begin_tenant(&self.pool, tenant).await?;
        let cur = sqlx::query("select bytes, sheet_count, version from workbooks where id = $1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        let Some(cur) = cur else {
            tx.commit().await?;
            return Err(crate::error::AppError::NotFound);
        };
        let cur_bytes: Vec<u8> = cur.get("bytes");
        let cur_sheets: i32 = cur.get("sheet_count");
        let cur_version: i64 = cur.get("version");
        if matches!(expected, Some(e) if e != cur_version) {
            tx.commit().await?;
            return Ok(HistoryMove::Conflict);
        }
        let top = sqlx::query(
            "select id, bytes, sheet_count, label from workbook_history \
             where workbook_id = $1 and redo = $2 order by seq desc limit 1",
        )
        .bind(id)
        .bind(pop_redo)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(top) = top else {
            let flags = history_flags_in(&mut tx, id).await?;
            tx.commit().await?;
            return Ok(HistoryMove::Empty { version: cur_version, flags });
        };
        let top_id: i64 = top.get("id");
        let top_bytes: Vec<u8> = top.get("bytes");
        let top_sheets: i32 = top.get("sheet_count");
        let label: String = top.get("label");
        // Push the current state onto the opposite stack, under the same label.
        let push_redo = !pop_redo;
        sqlx::query(
            "insert into workbook_history (tenant_id, workbook_id, redo, seq, bytes, sheet_count, label) \
             values ($1, $2, $3, \
                coalesce((select max(seq) from workbook_history where workbook_id = $2 and redo = $3), 0) + 1, \
                $4, $5, $6)",
        )
        .bind(tenant)
        .bind(id)
        .bind(push_redo)
        .bind(&cur_bytes)
        .bind(cur_sheets)
        .bind(&label)
        .execute(&mut *tx)
        .await?;
        let new_version: i64 = sqlx::query_scalar(
            "update workbooks set bytes = $1, byte_len = $2, sheet_count = $3, \
             version = version + 1, updated_at = now() where id = $4 returning version",
        )
        .bind(&top_bytes)
        .bind(top_bytes.len() as i32)
        .bind(top_sheets)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query("delete from workbook_history where id = $1")
            .bind(top_id)
            .execute(&mut *tx)
            .await?;
        let flags = history_flags_in(&mut tx, id).await?;
        tx.commit().await?;
        Ok(HistoryMove::Ok { version: new_version, label, flags })
    }
}

/// `can_undo` / `can_redo` for a workbook, read on an existing transaction (so an
/// undo/redo reports its own after-state without a second round-trip).
async fn history_flags_in(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    id: Uuid,
) -> Result<HistoryFlags> {
    let row = sqlx::query(
        "select exists(select 1 from workbook_history where workbook_id = $1 and redo = false) as can_undo, \
                exists(select 1 from workbook_history where workbook_id = $1 and redo = true)  as can_redo",
    )
    .bind(id)
    .fetch_one(&mut **tx)
    .await?;
    Ok(HistoryFlags {
        can_undo: row.get("can_undo"),
        can_redo: row.get("can_redo"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::postgres::PgPoolOptions;

    // These exercise the real history SQL against Postgres as the NOSUPERUSER app
    // role, so they are `#[ignore]` like the tenant-isolation integration tests:
    //
    //   docker compose up -d
    //   DATABASE_URL=postgres://grid0_app:grid0_app@localhost:5432/grid0 \
    //     cargo test -p grid0-server -- --ignored
    async fn setup() -> PgPool {
        let url = std::env::var("TEST_DATABASE_URL")
            .or_else(|_| std::env::var("DATABASE_URL"))
            .expect("set DATABASE_URL (NOSUPERUSER role) to run the store tests");
        let pool = PgPoolOptions::new().max_connections(5).connect(&url).await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        pool
    }

    async fn tenant(pool: &PgPool) -> Uuid {
        sqlx::query_scalar("insert into tenants (slug, name) values ($1, 't') returning id")
            .bind(format!("hist-{}", Uuid::new_v4()))
            .fetch_one(pool)
            .await
            .unwrap()
    }

    async fn workbook(pool: &PgPool, t: Uuid, bytes: &[u8]) -> Uuid {
        let mut tx = zero_tenant::begin_tenant(pool, t).await.unwrap();
        let id = sqlx::query_scalar(
            "insert into workbooks (tenant_id, title, format, byte_len, sheet_count, bytes) \
             values ($1, 'wb', 'xlsx', $2, 1, $3) returning id",
        )
        .bind(t)
        .bind(bytes.len() as i32)
        .bind(bytes)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
        id
    }

    async fn live_bytes(pool: &PgPool, t: Uuid, id: Uuid) -> Vec<u8> {
        let mut tx = zero_tenant::begin_tenant(pool, t).await.unwrap();
        let b: Vec<u8> = sqlx::query_scalar("select bytes from workbooks where id = $1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        b
    }

    fn snap<'a>(bytes: &'a [u8], label: &'a str) -> UndoSnapshot<'a> {
        UndoSnapshot { bytes, sheet_count: 1, label }
    }

    fn body(bytes: &[u8], version: i64) -> WorkbookBody<'_> {
        WorkbookBody { bytes, sheet_count: 1, version }
    }

    #[tokio::test]
    #[ignore = "needs Postgres as the NOSUPERUSER app role"]
    async fn edit_undo_redo_walks_the_snapshot_history() {
        let pool = setup().await;
        let store = PgStore::new(pool.clone());
        let t = tenant(&pool).await;
        let id = workbook(&pool, t, b"v0").await; // version 1

        // Two edits: v0 -> v1 -> v2, each recording the pre-edit bytes for undo.
        assert!(matches!(
            store.write_edit(t, id, body(b"v1", 2), 1, snap(b"v0", "cell.set")).await.unwrap(),
            Written::Ok(2)
        ));
        assert!(matches!(
            store.write_edit(t, id, body(b"v2", 3), 2, snap(b"v1", "home.bold")).await.unwrap(),
            Written::Ok(3)
        ));

        // Undo steps back to v1, then v0, bumping the version each time.
        match store.undo(t, id, Some(3)).await.unwrap() {
            HistoryMove::Ok { version, label, flags } => {
                assert_eq!(version, 4);
                assert_eq!(label, "home.bold", "the undone action is named");
                assert!(flags.can_undo && flags.can_redo);
            }
            _ => panic!("expected an undo"),
        }
        assert_eq!(live_bytes(&pool, t, id).await, b"v1");

        store.undo(t, id, None).await.unwrap();
        assert_eq!(live_bytes(&pool, t, id).await, b"v0");

        // Nothing left to undo: a no-op that reports the empty stack, bytes unchanged.
        match store.undo(t, id, None).await.unwrap() {
            HistoryMove::Empty { flags, .. } => {
                assert!(!flags.can_undo && flags.can_redo);
            }
            _ => panic!("expected an empty undo"),
        }
        assert_eq!(live_bytes(&pool, t, id).await, b"v0");

        // Redo walks forward again.
        store.redo(t, id, None).await.unwrap();
        assert_eq!(live_bytes(&pool, t, id).await, b"v1");

        // A fresh edit from here invalidates the redo stack.
        store.write_edit(t, id, body(b"w", 7), 6, snap(b"v1", "cell.set")).await.unwrap();
        match store.redo(t, id, None).await.unwrap() {
            HistoryMove::Empty { .. } => {}
            _ => panic!("a new edit must clear redo"),
        }
    }

    #[tokio::test]
    #[ignore = "needs Postgres as the NOSUPERUSER app role"]
    async fn a_stale_version_blocks_undo() {
        let pool = setup().await;
        let store = PgStore::new(pool.clone());
        let t = tenant(&pool).await;
        let id = workbook(&pool, t, b"v0").await;
        store.write_edit(t, id, body(b"v1", 2), 1, snap(b"v0", "cell.set")).await.unwrap();

        // The workbook is at version 2; an undo guarded on 1 is a clean conflict.
        assert!(matches!(store.undo(t, id, Some(1)).await.unwrap(), HistoryMove::Conflict));
        assert_eq!(live_bytes(&pool, t, id).await, b"v1", "a conflicted undo changes nothing");
    }
}
