---
version: 1
slug: "crates-content-src-theme-presets-rs"
primary_target: "crates/content/src/theme/presets.rs"
related_targets: []
---

# Surface brief: bundled Lenz themes (Strata, Slate)

Scope: four bundled palettes in `crates/content/src/theme/presets.rs`, shared by Lenz Code, Diff GUI and TUI. Mode: Operate.
Audience and job: developers reading and reconciling changes for long sessions. Constraints: palette fields only; no layout,
type or control changes; not loud, not washed out, diff colours must not fight syntax; bundled choices, the default stays.
Unresolved: whether either pair later becomes the default.

## Direction contract

THESIS: Change is read in the ground and code in the ink. Refuses the category default of pastel syntax on navy with
diff fills as strong as the text.

OWN-WORLD: Strata: warm shale page (#191714) or green-grey chalk (#F7F7F3); mineral inks, sienna keywords, azurite
functions, malachite strings, ochre numbers, mauve constants; one ochre accent for caret and focus. Slate: cool slate
page, the familiar six syntax hues, played straight.

STORY: The user sees which lines changed and how before reading a token, then reads the code in colour on the fill.

FIRST VIEWPORT: Lenz Diff comparison: file list, two code panes, connector edges. Edges are the strongest diff mark,
fills a quiet wash, changed words one step stronger. Signature: chrome steps down in beds (sidebar, gutter, page,
header, popup) and blame shades fade from warm ochre with commit age.

FORM: Strata was candidate 5 of 7 (geological survey sheets); seed:c2d1c1ccb94e33a0. Slate is the standing exit, chosen
by the user alongside it.

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance
