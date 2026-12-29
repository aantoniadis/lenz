# Installing and building Lenz

The [README](../README.md#install) has the short version.

## Install

Builds for macOS (Apple Silicon) and Linux (x86_64, aarch64) are on the [GitHub Releases page](https://github.com/aantoniadis/lenz/releases); the current one is a beta.

- **Homebrew** (macOS arm64, Linux): `brew install aantoniadis/lenz/lenz`, from the tap's formula (`packaging/homebrew/lenz.rb`). On macOS the formula keeps `Lenz.app` (Lenz Code), `Lenz Diff.app` and `Lenz SQL.app` in its own prefix; for Launchpad and Spotlight, link them into `/Applications` (the links follow upgrades; remove them after `brew uninstall`):

  ```sh
  ln -s "$(brew --prefix lenz)"/Lenz*.app /Applications/
  ```
- **Arch Linux**: `packaging/aur/PKGBUILD` builds `lenz-bin` from the release tarball: `curl -LO https://raw.githubusercontent.com/aantoniadis/lenz/main/packaging/aur/PKGBUILD && makepkg -si`. It will be submitted to the AUR as `lenz-bin` once account registration there reopens.
- **Tarball**: `lenz-<version>-<target>.tar.gz` from the [releases](https://github.com/aantoniadis/lenz/releases) holds `lenz`, `lenz-code`, `lenz-code-tui`, `lenz-diff`, `lenz-diff-tui`, `lenz-sql`, `lenz-sql-tui`, this README and the licences; put the seven executables on your `PATH`, together. On macOS they are inside `Lenz.app`, `Lenz Diff.app` and `Lenz SQL.app` (so the Dock shows each app's icon), with a symlink for each executable: keep the symlinks and the three bundles together.
- **Windows x64** (from 0.0.28; not yet verified on a Windows machine): `lenz-<version>-x86_64-pc-windows-msvc.zip` holds the seven `.exe` files, with the C runtime built in (no Visual C++ Redistributable needed); unpack it and put the folder on your `PATH`. For JetBrains Mono and the terminal icons, install a [Nerd Font](#terminal-icons-nerd-fonts). See [Windows](windows.md).
- **From source**: build the release package with `packaging/package.sh <version>` and put the seven executables from `target/package/lenz-<version>-<target>/` on your `PATH`; see [Build](#build) for the system libraries.

Every package installs all seven executables; `lenz` finds the others beside it. Linux binaries need glibc 2.35 or later; the GUI also loads the system's libxkbcommon-x11, libxcb and Vulkan loader at runtime (Debian/Ubuntu: `libxkbcommon-x11-0 libxcb1 libvulkan1`), which desktop installations already have.

Lenz runs the first `git` on its `PATH`, then one installed where an app started from the desktop cannot look: on macOS Homebrew's and MacPorts' prefixes and the Command Line Tools' own `git`, on Linux `/usr/local/bin` and Homebrew's `/home/linuxbrew/.linuxbrew/bin`. macOS's `/usr/bin/git` is Apple's stub and is only run when the Command Line Tools are installed, so an installed Homebrew git is used instead of asking for them; `LENZ_GIT` names an absolute path to run instead.

Linux tarballs include three desktop entries, each with its own icon, **Lenz Code** (`lenz.desktop`), **Lenz Diff** (`lenz-diff.desktop`, which opens the comparison/repository chooser described below) and **Lenz SQL** (`lenz-sql.desktop`); the AUR and Linux Homebrew packages install them.

Language servers and debuggers are not part of Lenz. **Language Tools…** in Lenz Code installs most of them
([which, and where they go](code/providers.md#language-tools)).

## Terminal icons (Nerd Fonts)

Both terminal apps (`lenz --tui` and `lenz diff --tui`) show file-type icons by default. They are [Nerd Font](https://www.nerdfonts.com/) glyphs, so the terminal needs a Nerd Font, ideally a **Mono** variant so each icon takes one cell. Without one you see boxes or question marks. Lenz never installs fonts. Any Nerd Font Mono works; JetBrainsMono is used below.

1. Install the font:

   ```sh
   # macOS (Homebrew)
   brew install --cask font-jetbrains-mono-nerd-font

   # Arch Linux
   sudo pacman -S ttf-jetbrains-mono-nerd

   # Other Linux: from the Nerd Fonts release
   mkdir -p ~/.local/share/fonts/JetBrainsMonoNerd
   curl -fLo /tmp/JetBrainsMono.tar.xz https://github.com/ryanoasis/nerd-fonts/releases/latest/download/JetBrainsMono.tar.xz
   tar -xJf /tmp/JetBrainsMono.tar.xz -C ~/.local/share/fonts/JetBrainsMonoNerd
   fc-cache -f
   ```

   On Windows, download `JetBrainsMono.zip` from the [Nerd Fonts releases](https://github.com/ryanoasis/nerd-fonts/releases/latest), extract it, select the `.ttf` files, and choose **Install** (or **Install for all users**) from the right-click menu. Windows ships no JetBrains Mono, so this also gives the desktop apps their code font; without it they use Cascadia Mono or Consolas.

2. Select **JetBrainsMono Nerd Font Mono** as your terminal's font, then restart the terminal:

   | Terminal | Setting |
   | --- | --- |
   | Ghostty | `font-family = "JetBrainsMono Nerd Font Mono"` in `~/.config/ghostty/config` |
   | Kitty | `font_family JetBrainsMono Nerd Font Mono` in `~/.config/kitty/kitty.conf` |
   | Alacritty | `[font.normal]` then `family = "JetBrainsMono Nerd Font Mono"` in `~/.config/alacritty/alacritty.toml` |
   | WezTerm | `config.font = wezterm.font("JetBrainsMono Nerd Font Mono")` in `~/.wezterm.lua` |
   | foot | `font=JetBrainsMono Nerd Font Mono:size=11` in `~/.config/foot/foot.ini` |
   | iTerm2 | Settings → Profiles → Text → Font |
   | Terminal.app | Settings → Profiles → Text → Font → Change… |
   | Windows Terminal | Settings → Profiles → Defaults → Appearance → Font face |

3. Check: `fc-list | grep -i "JetBrainsMono Nerd Font Mono"` on Linux lists it, and file names in `lenz --tui` show their icons.

To turn icons off:
- **Lenz Code:** **File Icons** in the View menu (remembered).
- **Lenz Diff:** the ☰ toggle, or `icons = "plain"` under `[tools]` in the [settings file](diff.md#settings-and-last-position).
- **Either, for one run:** `LENZ_ICONS=plain`.

## Build

Needs a stable Rust toolchain and git 2.30 or later at runtime. Before git 2.35, `merge.conflictStyle=zdiff3` is refused by git itself, in its merges as in the Merge View and Re-open, which then show git's error.

### Command family

With the system libraries listed below, build every app and stage the seven commands together:

```sh
scripts/try-launcher.sh
target/launcher-trial/lenz path/to/project
target/launcher-trial/lenz path/to/source.rs
target/launcher-trial/lenz --tui path/to/source.rs
target/launcher-trial/lenz diff --no-index left.txt right.txt
target/launcher-trial/lenz diff --tui --no-index left.txt right.txt
```

The script prints the staging directory (which may differ with a custom Cargo target directory).
It installs nothing globally. Cargo's build names differ from the installed ones: `lenz-launcher` is `lenz`,
`lenz-code`, `lenz-code-tui`, `lenz-sql` and `lenz-sql-tui` keep their build names, and Diff's `lenz` and `lenz-tui` become
`lenz-diff` and `lenz-diff-tui`. To build only Lenz Code, use `cargo build --release --locked -p code-gui`
and run `target/release/lenz-code`. Lenz Code opens Lenz Diff (Show Diff, test value mismatches) from beside itself
and, in a Cargo target folder, finds it by its build name, so also build `-p lenz` (and `-p lenz-tui` for the
terminal editor) there.

### Diff binaries

```sh
cargo build --release --locked -p lenz       # GUI: target/release/lenz
cargo build --release --locked -p lenz-tui   # TUI: target/release/lenz-tui
```

On Linux, gpui needs: `libxkbcommon-x11-dev libwayland-dev libfontconfig-dev libx11-xcb-dev libvulkan1 libglib2.0-dev libzstd-dev` (Debian/Ubuntu names). On macOS, full Xcode with the Metal toolchain (`xcodebuild -downloadComponent MetalToolchain`).

On Windows x64, Rust's MSVC toolchain needs Visual Studio's C++ build tools and the Windows SDK (Visual Studio 2022 or its Build Tools, workload **Desktop development with C++**), and `packaging/package.sh` runs in Git Bash with Python 3:

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools --override "--passive --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install --id Rustlang.Rustup
winget install --id Git.Git
winget install --id Python.Python.3.13
```

See [Windows](windows.md) for the package build, the Linux cross-check, and what is missing.

### macOS app bundle

`cargo build` makes bare executables. They work, but the Dock shows a generic icon while they start and quit, and Lenz Diff's own only once its window is up. For the right icon throughout, build the release package, which puts the seven executables in three bundles: `Lenz Diff.app` and `Lenz SQL.app` hold those two apps, `Lenz.app` holds Lenz Code, the launcher and the terminal apps:

```sh
packaging/package.sh <version>
```

The bundles are in `target/package/lenz-<version>-aarch64-apple-darwin/`, next to a symlink for each executable; the same folder is packed as `target/package/lenz-<version>-aarch64-apple-darwin.tar.gz`. `cargo build` does not update them: run the script again after changes. The argument is the bundles' version (Finder's Get Info) and goes into the file names; About shows the workspace version. It builds in `/tmp/lenz-dist` (set `CARGO_TARGET_DIR` to choose another folder outside your home): the shaders record their build folder, and no home folder may ship. The script creates that folder private (0700) and stops before building if it is a link, another account's, or writable by group or others.

```sh
open target/package/lenz-<version>-aarch64-apple-darwin/Lenz.app                          # Lenz Code, as from Finder
target/package/lenz-<version>-aarch64-apple-darwin/lenz diff path/to/left path/to/right  # a comparison
```

To install them, copy all three bundles to `/Applications` (they find each other there, so keep them in one folder) and put symlinks to the executables in their `Contents/MacOS/` folders on your `PATH` (as the Homebrew formula does); launched through them, from a terminal or as a git difftool, each app still shows its icon.
