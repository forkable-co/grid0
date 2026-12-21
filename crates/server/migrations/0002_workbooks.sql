-- Workbooks: a tenant-scoped resource holding a GridCraft workbook as its
-- original bytes (e.g. .xlsx) plus engine-derived metadata. Follows the exact
-- RLS pattern every tenant table uses.
--
-- The workbook *body* is stored as opaque bytes here (round-tripped through the
-- GridCraft engine). Per-workbook sharing/privacy is modelled by the ReBAC
-- authorizer over object tuples (src/authz.rs), not by columns on this table;
-- the Postgres-backed tuple store + grant routes land in the authz slice.

create table workbooks (
    id          uuid primary key default gen_random_uuid(),
    tenant_id   uuid not null references tenants (id) on delete cascade,
    title       text not null,
    format      text not null default 'xlsx',
    byte_len    integer not null,
    sheet_count integer not null,
    bytes       bytea not null,
    created_at  timestamptz not null default now(),
    updated_at  timestamptz not null default now()
);

create index workbooks_tenant_idx on workbooks (tenant_id);

alter table workbooks enable row level security;
alter table workbooks force row level security;

-- A policy with USING and no WITH CHECK applies USING as the insert/update check
-- too, so a row can only be written with the active tenant's id (fail-closed).
create policy workbooks_tenant_isolation on workbooks
    using (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
