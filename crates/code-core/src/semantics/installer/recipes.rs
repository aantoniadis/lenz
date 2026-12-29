//! What Lenz installs: each tool's version, where it comes from, and the size and SHA-256 of that very file.
//! `scripts/tool-versions.py` reads this table and lists newer versions.

/// How one tool is installed. Its version is exact: an install gets what was tried with this Lenz.
#[derive(Debug, PartialEq, Eq)]
pub enum Recipe {
    /// The first package is the tool; the others go beside it.
    Npm { packages: &'static [&'static str] },
    Gem { version: &'static str },
    Go { version: &'static str },
    Download(Download),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Download {
    pub version: &'static str,
    pub form: Form,
    /// Whether it is a program, not a file that another program loads.
    pub runs: bool,
    pub releases: &'static [Release],
}

/// What a download is, and the file in it that is started or loaded.
#[derive(Debug, PartialEq, Eq)]
pub enum Form { File, Gzip { program: &'static str }, Tar { program: &'static str } }

#[derive(Debug, PartialEq, Eq)]
pub struct Release {
    /// The system and processor it is for, as [`std::env::consts`] names them; `None` is every one.
    pub on: Option<(&'static str, &'static str)>,
    pub url: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

impl Recipe {
    pub fn version(&self) -> &'static str {
        match self {
            Self::Npm { packages } => packages.first().and_then(|package| package.rsplit_once('@')).map_or("", |(_, version)| version),
            Self::Gem { version } | Self::Go { version } | Self::Download(Download { version, .. }) => version,
        }
    }

    /// The file for this computer. `None`: it is no download, or there is none for its system and processor.
    pub fn release(&self) -> Option<&'static Release> {
        let Self::Download(Download { releases, .. }) = self else { return None };
        releases.iter().find(|release| release.on.is_none_or(|on| on == (std::env::consts::OS, std::env::consts::ARCH)))
    }
}

/// How `tool` is installed: a language server's id, or a debugger's name. `None`: Lenz does not install it.
pub fn recipe(tool: &str) -> Option<&'static Recipe> { RECIPES.iter().find(|(id, _)| *id == tool).map(|(_, recipe)| recipe) }

const LINUX_X64: Option<(&str, &str)> = Some(("linux", "x86_64"));
const LINUX_ARM: Option<(&str, &str)> = Some(("linux", "aarch64"));
const MAC_ARM: Option<(&str, &str)> = Some(("macos", "aarch64"));

pub static RECIPES: &[(&str, Recipe)] = &[
    ("bash-language-server", Recipe::Npm { packages: &["bash-language-server@5.8.1"] }),
    ("pyright", Recipe::Npm { packages: &["pyright@1.1.414"] }),
    ("yaml-language-server", Recipe::Npm { packages: &["yaml-language-server@2.0.0"] }),
    ("typescript-language-server", Recipe::Npm { packages: &["typescript-language-server@6.0.1", "typescript@6.0.3"] }),
    ("vscode-html", Recipe::Npm { packages: &["vscode-langservers-extracted@4.10.0"] }),
    ("vscode-css", Recipe::Npm { packages: &["vscode-langservers-extracted@4.10.0"] }),
    ("ruby-lsp", Recipe::Gem { version: "0.26.11" }),
    ("gopls", Recipe::Go { version: "0.24.0" }),
    ("rust-analyzer", Recipe::Download(Download {
        version: "2026-12-28",
        form: Form::Gzip { program: "rust-analyzer" },
        runs: true,
        releases: &[
            Release {
                on: LINUX_X64, bytes: 15_817_564,
                url: "https://github.com/rust-lang/rust-analyzer/releases/download/2026-12-28/rust-analyzer-x86_64-unknown-linux-gnu.gz",
                sha256: "2611c78a21cddfc3f7e8755783b1d984b81f4cf23f5cfec70a4f3a0378429578",
            },
            Release {
                on: LINUX_ARM, bytes: 15_336_382,
                url: "https://github.com/rust-lang/rust-analyzer/releases/download/2026-12-28/rust-analyzer-aarch64-unknown-linux-gnu.gz",
                sha256: "8c44f363581353a47fe8d8f200548ee98526015c9e0d9e40480ef83a434c4a77",
            },
            Release {
                on: MAC_ARM, bytes: 14_504_901,
                url: "https://github.com/rust-lang/rust-analyzer/releases/download/2026-12-28/rust-analyzer-aarch64-apple-darwin.gz",
                sha256: "556215a084e400e6deb987b8709af36ccc06813c48188e417806e617a211eb44",
            },
        ],
    })),
    ("jdtls", Recipe::Download(Download {
        version: "1.61.0",
        form: Form::Tar { program: "bin/jdtls" },
        runs: true,
        releases: &[Release {
            on: None, bytes: 51_037_522,
            url: "https://download.eclipse.org/jdtls/milestones/1.61.0/jdt-language-server-1.61.0-202609031315.tar.gz",
            sha256: "338e7e73d61836651ba2453919a0d34fa763eb4e7c03342092309bffb8934c64",
        }],
    })),
    ("delve", Recipe::Download(Download {
        version: "1.28.0",
        form: Form::Tar { program: "dlv" },
        runs: true,
        releases: &[
            Release {
                on: LINUX_X64, bytes: 13_034_592,
                url: "https://github.com/go-delve/delve/releases/download/v1.28.0/dlv_1.28.0_linux_amd64.tar.gz",
                sha256: "e73b870f10846ac04b96539f81a51f3ff7e55afd24b0488ee9ffc3d82d5dc420",
            },
            Release {
                on: LINUX_ARM, bytes: 10_998_545,
                url: "https://github.com/go-delve/delve/releases/download/v1.28.0/dlv_1.28.0_linux_arm64.tar.gz",
                sha256: "8d122bb7b517088bd8557b85effd92d54cb151cf42067fd5b6dcfa998470d18a",
            },
            Release {
                on: MAC_ARM, bytes: 11_353_190,
                url: "https://github.com/go-delve/delve/releases/download/v1.28.0/dlv_1.28.0_darwin_arm64.tar.gz",
                sha256: "3c9ce93f1d0d265251a20da0e6ecb9f5a36c62e0866d2957ed835f1e08565c6f",
            },
        ],
    })),
    ("java-debug", Recipe::Download(Download {
        version: "0.53.1",
        form: Form::File,
        runs: false,
        releases: &[Release {
            on: None, bytes: 2_960_556,
            url: "https://repo1.maven.org/maven2/com/microsoft/java/com.microsoft.java.debug.plugin/0.53.1/com.microsoft.java.debug.plugin-0.53.1.jar",
            sha256: "4f4778d452a6a0665536f43ce4e32403a24be6593336b80dc85a322912859e24",
        }],
    })),
    ("js-debug", Recipe::Download(Download {
        version: "1.151.0",
        form: Form::Tar { program: "js-debug/src/dapDebugServer.js" },
        runs: false,
        releases: &[Release {
            on: None, bytes: 1_265_567,
            url: "https://github.com/microsoft/vscode-js-debug/releases/download/v1.151.0/js-debug-dap-v1.151.0.tar.gz",
            sha256: "e106f4b93e28240a6d02587709c9b243b866f0fa4a2db3fc44d6e7f69bef27d4",
        }],
    })),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_recipe_is_pinned() {
        let exact = |version: &str| version.split('.').count() == 3 && version.split('.').all(|part| part.parse::<u32>().is_ok());
        for (tool, recipe) in RECIPES {
            match recipe {
                Recipe::Npm { packages } => for package in *packages { assert!(package.rsplit_once('@').is_some_and(|(name, version)| !name.is_empty() && exact(version)), "{package}") },
                Recipe::Gem { version } | Recipe::Go { version } => assert!(exact(version), "{tool} {version}"),
                Recipe::Download(download) => {
                    assert!(!download.releases.is_empty(), "{tool}");
                    for (n, release) in download.releases.iter().enumerate() {
                        assert!(release.url.starts_with("https://") && release.url.contains(download.version), "{tool}: {}", release.url);
                        assert!(release.sha256.len() == 64 && release.sha256.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')), "{tool}: {}", release.sha256);
                        assert!(release.bytes > 0, "{tool}");
                        assert!(download.releases[..n].iter().all(|other| other.on != release.on && other.sha256 != release.sha256), "{tool}: {:?} twice", release.on);
                    }
                }
            }
            assert_eq!(RECIPES.iter().filter(|(other, _)| other == tool).count(), 1, "{tool}");
        }
        assert_eq!(recipe("typescript-language-server").unwrap().version(), "6.0.1");
        assert_eq!(recipe("rust-analyzer").unwrap().version(), "2026-12-28");
        assert!(recipe("kotlin-lsp").is_none());
    }
}
