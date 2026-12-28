-- The content-plane origin of a workbook: when a grid0 workbook was opened from
-- a file0 library document (the suite document service), this is that file0
-- document's id. NULL for workbooks created or imported directly in grid0.
--
-- It lets grid0's save path target the originating file0 document — "edit in
-- place": serialise the current workbook and write it back as a rendition onto
-- that file0 document (as pdf0 writes a `pdf` rendition). file0 still owns the
-- document and enforces `edit`; grid0 is an editor over the content plane.
alter table workbooks add column file0_id uuid;
