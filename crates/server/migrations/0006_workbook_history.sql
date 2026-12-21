-- Undo/redo history for workbooks.
--
-- v0 is stateful-per-request: every edit builds a fresh engine Session from the
-- stored bytes, runs one command, and saves the result. The engine's own undo
-- stack lives on that Session and is discarded with it, so undo cannot work
-- engine-side. Instead the server keeps its own history here: a stack of
-- workbook *snapshots* (the same opaque bytes the workbook is stored as).
--
-- Two logical stacks per workbook, distinguished by `redo`:
--   * redo = false — the undo stack: pre-edit snapshots, newest (`seq` highest)
--     on top. Undo pops the top and restores it.
--   * redo = true  — the redo stack: states undone, replayable by redo.
-- A normal edit pushes the pre-edit snapshot onto the undo stack and clears the
-- redo stack (a new edit invalidates any redo). Undo/redo move one snapshot
-- between the stacks and swap it with the live workbook. Depth is capped in the
-- store so history can't grow without bound; snapshots are full bytes (simple and
-- correct for v0 — a delta/command-log is a later optimisation).
--
-- `label` is the command that produced the edit (e.g. `cell.set`), carried so the
-- UI can show "Undo cell.set". Same RLS pattern as every tenant table.

create table workbook_history (
    id          bigserial primary key,
    tenant_id   uuid not null references tenants (id) on delete cascade,
    workbook_id uuid not null references workbooks (id) on delete cascade,
    -- false = undo stack, true = redo stack.
    redo        boolean not null,
    -- Position within its stack; the highest `seq` of a stack is its top.
    seq         bigint not null,
    bytes       bytea not null,
    sheet_count integer not null,
    label       text not null default '',
    created_at  timestamptz not null default now()
);

-- Pop/peek a stack's top and count its depth, all keyed on (workbook, stack, seq).
create index workbook_history_stack_idx
    on workbook_history (workbook_id, redo, seq);

alter table workbook_history enable row level security;
alter table workbook_history force row level security;

-- USING with no WITH CHECK applies to inserts/updates too, so a row is only ever
-- written under the active tenant (fail-closed), matching the workbooks table.
create policy workbook_history_tenant_isolation on workbook_history
    using (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
