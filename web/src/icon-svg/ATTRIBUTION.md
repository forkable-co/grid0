# Icons

GridCraft's own icon set — original artwork drawn on a 16×16 grid in
`storytold/gridcraft` (`crates/ui-egui/src/icons.rs`). These SVGs are **generated**
from that exact artwork: the drawing was extracted into an egui-free crate
(`gridcraft-icon-art`) in the `forkable-co/gridcraft` fork — shared by the desktop
egui UI and an `export-svg` tool — so grid0's web UI uses the same icons as the
GridCraft engine it is built on, not a look-alike set.

Licensed MIT/Apache-2.0 with the engine. Regenerate with the fork's
`cargo run -p gridcraft-icon-art --bin export-svg`.
