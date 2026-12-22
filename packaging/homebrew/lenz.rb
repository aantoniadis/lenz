# Homebrew formula for a tap (e.g. a `homebrew-lenz` repository): `brew install <owner>/lenz/lenz`.
# packaging/bump.sh fills in the version and checksums from a release.
class Lenz < Formula
  desc "Code editor, diff viewer, Git client and merge tool with GUI and terminal frontends"
  homepage "https://github.com/aantoniadis/lenz"
  version "0.0.33"
  license all_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/aantoniadis/lenz/releases/download/v#{version}/lenz-#{version}-aarch64-apple-darwin.tar.gz"
      sha256 "f3365b5418a8f4580e10b31461785b687c40d2081da5771f63bb3ba4e794c9e7"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/aantoniadis/lenz/releases/download/v#{version}/lenz-#{version}-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "0174897fd3cf999890beb2fef227e1051443e60b68570e988a8b0e7c90a6f444"
    end
    on_arm do
      url "https://github.com/aantoniadis/lenz/releases/download/v#{version}/lenz-#{version}-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "e4f5daf7702017a7819e19e80330f96c0de2d111450c7983212f5ad20a10dfa4"
    end
  end

  depends_on "git"

  def install
    if OS.mac?
      # Each bundle gives the Dock its app's icon from launch to quit; the apps find each other through the bundles, side
      # by side.
      prefix.install "Lenz.app", "Lenz Diff.app", "Lenz SQL.app"
      bin.install_symlink Dir[prefix/"*.app/Contents/MacOS/*"]
    else
      bin.install %w[lenz lenz-code lenz-code-tui lenz-diff lenz-diff-tui lenz-sql lenz-sql-tui]
    end
    doc.install "README.md"
    doc.install "LICENSE-THEMES" if File.exist?("LICENSE-THEMES")
    doc.install "LICENSE-FONTS" if File.exist?("LICENSE-FONTS")
    if OS.linux?
      (share/"applications").install "lenz.desktop", "lenz-diff.desktop", "lenz-sql.desktop"
      # one 512 px PNG each: pixmaps is the size-independent location the icon lookup always searches
      (share/"pixmaps").install "lenz-code.png", "lenz-diff.png", "lenz-sql.png"
    end
  end

  def caveats
    on_linux do
      <<~EOS
        The GUI loads the system's libxkbcommon-x11, libxcb and Vulkan loader at runtime
        (Debian/Ubuntu: libxkbcommon-x11-0 libxcb1 libvulkan1; Fedora: libxkbcommon-x11 libxcb vulkan-loader).
        Desktop installations have them; a minimal server image may not. The --tui apps need none.
      EOS
    end
  end

  test do
    assert_match "Usage: lenz [file-or-folder]", shell_output("#{bin}/lenz --help")
    assert_match "Usage: lenz --tui", shell_output("#{bin}/lenz --tui --help")
    assert_match "usage: lenz diff [options]", shell_output("#{bin}/lenz diff --bogus 2>&1", 2)
    assert_match "usage: lenz diff --tui", shell_output("#{bin}/lenz diff --tui --bogus 2>&1", 2)
    assert_match "Usage: lenz-sql", shell_output("#{bin}/lenz sql --help")
    assert_match "Usage: lenz-sql-tui", shell_output("#{bin}/lenz sql --tui --help")
  end
end
