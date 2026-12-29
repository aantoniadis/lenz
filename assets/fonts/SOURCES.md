# Embedded reading fonts

Unmodified upstream files, embedded by `crates/gpui/src/markdown.rs` for the Markdown reading views and licensed
under the SIL Open Font License 1.1 ([notices](../../LICENSE-FONTS)). Both licences reserve the font names, so
these files must stay byte-for-byte as published: no subsetting, renaming or instancing. To update one, replace
all four of its styles from the same upstream revision and update its checksums here.

Fetched 2026-11-29.

| File | Upstream | SHA-256 |
|---|---|---|
| `IBMPlexSans-Regular.ttf` | `IBM/plex`, `packages/plex-sans/fonts/complete/ttf/` | `b47ebd72b5ce53b60f909033ff84d6fc12358cc147e2981f8c321ad3f36246b6` |
| `IBMPlexSans-Italic.ttf` | same | `fbcfd6c96fb6188d3d65498e6f8e9719c2a3c0c2932e09255b01bd6d7c78ca12` |
| `IBMPlexSans-SemiBold.ttf` | same | `c51119b25f4a296da2b66edf3201b9aa1735091ed7efc1fca0313346f3851a4d` |
| `IBMPlexSans-SemiBoldItalic.ttf` | same | `db63c46fb25a428eabc11c3b0dcb7fc208898128fb8fb32a6bc888e2f22a8b5f` |
| `Literata-Regular.ttf` | `googlefonts/literata`, `fonts/ttf/` | `0390890de9bb9d5862a6ba4125b82c61792ccc3d66b63e73eee75c1a16fcd208` |
| `Literata-Italic.ttf` | same | `198f70cc9a17bab578553fa274b81984d58c440efe26bc06f1d841c194b6691a` |
| `Literata-SemiBold.ttf` | same | `ee8f9413ebc974e1c1cfc76f6bdb9d08ddaadc66eeddd7320a65f8c581284d6d` |
| `Literata-SemiBoldItalic.ttf` | same | `bf22f3e03804210abc5ee62362eb80fdd20829f69ef73fe1213347022b26963d` |

# Inter

The interface font of the desktop apps, embedded by `crates/gpui/src/ui.rs`: the version IntelliJ ships, unmodified, under the
SIL Open Font License 1.1 ([notice](../../LICENSE-FONTS)). Fetched 2026-12-22 from the `rsms/inter` release v3.19
(`Inter-3.19.zip`, `Inter Desktop/`).

| File | SHA-256 |
|---|---|
| `Inter-Regular.otf` | `a7e791e8f5a0fb02b65663f7fca73e1d1ca9543f772ad480cbd76f4e3fe3f8cc` |
| `Inter-SemiBold.otf` | `8c1990b6012254ea2b487161697d107357dd0ee55811cfd91c8c11227bbef457` |

# Lenz Icons

`LenzIcons.ttf` (SHA-256 `2d5bd8edb7943be377085d0c6cfa08068a473212cb1dd40d61f024c0fa11ac42`) is embedded by
`lenz_gpui::icon_font` for the windows of Lenz Diff, Lenz Code and Lenz SQL (`lenz_gpui::icons` names them), so their icons draw
whatever fonts are installed. It is a modified subset of
VS Code's codicons, licensed under CC BY 4.0 ([notice](../../LICENSE-FONTS)): only the glyphs Lenz draws are kept,
the family is renamed "Lenz Icons", seven chart glyphs drawn in codicons' style are added from U+E000, and a blank glyph
is mapped to space and `m`: GPUI's Linux text system takes a face as a primary font only when it maps `m`, and
without one every icon would come from fallback, where an installed font with the same code point could win.

- Upstream: npm package `@vscode/codicons` 0.0.46-24 (font version 1.15), `dist/codicon.ttf`, SHA-256
  `3819e4ae4b87350e7c37a5d8f24e71ada2f1f2ee58f7ce5ebc1f88e3c8c38c80`, fetched 2026-12-08 with
  `npm pack @vscode/codicons@0.0.46-24`.
- Built with fontTools by [`scripts/lenz-icons.py`](../../scripts/lenz-icons.py), which lists the kept code points:
  `python3 scripts/lenz-icons.py codicon.ttf assets/fonts/LenzIcons.ttf`.

To add an icon, add its code point to the script's list, rebuild from the same upstream file and update the checksum
here; `every_icon_the_window_draws_is_in_the_embedded_font` (sql-gui) checks the glyphs the window draws.
