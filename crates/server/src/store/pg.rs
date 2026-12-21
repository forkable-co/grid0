//! Postgres-backed [`WorkbookStore`]: the `workbooks` `bytea` rows, tenant-scoped
//! by RLS through `zero_tenant::begin_tenant` (so the store enforces tenant
//! isolation exactly as the inline queries would).

use async_trait::async_trait;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use super::{StoredWorkbook, Written, WorkbookBody, WorkbookStore, WorkbookSummary};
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
    }
}

#[async_trait]
impl WorkbookStore for PgStore {
    async fn read(&self, tenant: Uuid, id: Uuid) -> Result<Option<StoredWorkbook>> {
        let mut tx = zero_tenant::begin_tenant(&self.pool, tenant).await?;
        let row = sqlx::query("select title, format, bytes, version from workbooks where id = $1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(row.map(|r| StoredWorkbook {
            title: r.get("title"),
            format: r.get("format"),
            bytes: r.get("bytes"),
            version: r.get("version"),
        }))
    }

    async fn head(&self, tenant: Uuid, id: Uuid) -> Result<Option<WorkbookSummary>> {
        let mut tx = zero_tenant::begin_tenant(&self.pool, tenant).await?;
        let row = sqlx::query(
            "select id, title, format, byte_len, sheet_count, created_at::text as created_at, version \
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
            "select id, title, format, byte_len, sheet_count, created_at::text as created_at, version \
             from workbooks order by created_at desc",
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows.iter().map(to_summary).collect())
    }

    async fn write(
        &self,
        tenant: Uuid,
        id: Uuid,
        body: WorkbookBody<'_>,
        expected: i64,
    ) -> Result<Written> {
        let mut tx = zero_tenant::begin_tenant(&self.pool, tenant).await?;
        // The guard (`and version = expected`) makes the write optimistic: it
        // persists only if the stored version is still the one the caller based
        // this change on.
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
        tx.commit().await?;
        Ok(match new_version {
            Some(v) => Written::Ok(v),
            None => Written::Conflict,
        })
    }
}
