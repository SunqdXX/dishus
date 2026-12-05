//! Update check: which GitHub release is newer than this build, and what its `SHA256SUMS` says.
//! Shared by the PC (doctor, daily notification) and the phone (through the core), so both pick
//! the same release.
//!
//! **The only request** is a GET of [`RELEASES_API`]: no account, no ID, no cookie. GitHub sees
//! the IP address and the `DiShus/<version>` User-Agent. Nothing else is sent.
//!
//! **Trust.** A release is only offered when it carries [`SUMS_NAME`] and the file for this
//! platform. The phone downloads the APK and checks its SHA-256 against that list; Android then
//! also checks that the APK is signed with the same key as the installed app. The PC only
//! notifies, it never downloads or replaces itself.
//!
//! **Later: signed checksums.** A release may add [`SUMS_SIG_NAME`] (a signature over
//! `SHA256SUMS`). Builds from before that ignore files they don't know, so they keep working; the
//! format of `SHA256SUMS` and the file names stay as they are. Newer builds would verify the
//! signature in one place, before calling [`Sums::parse`], and refuse releases without it from
//! the first signed version on.

use std::cmp::Ordering;

use serde::Deserialize;

/// GitHub's list of releases for the project (newest first; drafts are not visible without an
/// account).
pub const RELEASES_API: &str = "https://api.github.com/repos/SunqdXX/dishus/releases?per_page=30";

/// Checksum list attached to every release (`sha256sum` output).
pub const SUMS_NAME: &str = "SHA256SUMS";
/// Reserved for a future signature over [`SUMS_NAME`]; see the module docs.
pub const SUMS_SIG_NAME: &str = "SHA256SUMS.sig";

/// Largest answer read from the releases API.
pub const MAX_API_BYTES: usize = 2 << 20;
/// Largest `SHA256SUMS` read.
pub const MAX_SUMS_BYTES: usize = 64 << 10;
/// Release notes are cut to this many characters for display.
pub const MAX_NOTES_CHARS: usize = 8000;
/// How often a background check may run.
pub const CHECK_EVERY_SECS: u64 = 24 * 3600;

/// A version like `0.69`, `1.31` or `1.31-test`. Parts compare as numbers, one by one, missing
/// parts count as 0 (`1.31` = `1.31.0`). A suffix makes it older than the same numbers without
/// one (`1.31-test` < `1.31`), like a pre-release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    parts: Vec<u64>,
    suffix: Option<String>,
}

impl Version {
    /// Parses `1.31`, `v1.31`, `1.31-test`. `None` for anything else.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let s = s.strip_prefix(['v', 'V']).unwrap_or(s);
        let (nums, suffix) = match s.split_once('-') {
            Some((n, suf)) => (n, Some(suf)),
            None => (s, None),
        };
        if let Some(suf) = suffix
            && (suf.is_empty()
                || suf.len() > 32
                || !suf
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-'))
        {
            return None;
        }
        let parts = nums
            .split('.')
            .map(|p| {
                if p.is_empty() || p.len() > 9 || !p.bytes().all(|b| b.is_ascii_digit()) {
                    None
                } else {
                    p.parse().ok()
                }
            })
            .collect::<Option<Vec<u64>>>()?;
        if parts.len() > 4 {
            return None;
        }
        Some(Self {
            parts,
            suffix: suffix.map(str::to_owned),
        })
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let n = self.parts.len().max(other.parts.len());
        for i in 0..n {
            let a = self.parts.get(i).copied().unwrap_or(0);
            let b = other.parts.get(i).copied().unwrap_or(0);
            match a.cmp(&b) {
                Ordering::Equal => {}
                o => return o,
            }
        }
        match (&self.suffix, &other.suffix) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Which file of a release this build would use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Android,
    Linux,
    Windows,
}

impl Platform {
    /// The release file for `version` (the tag without its `v`), as `packaging/make-release.sh`
    /// and CI name them.
    pub fn file_name(self, version: &str) -> String {
        match self {
            Self::Android => format!("DiShus-{version}.apk"),
            Self::Linux => format!("dishus-{version}-linux-x86_64.tar.gz"),
            Self::Windows => format!("DiShus-{version}-windows-x86_64.exe"),
        }
    }

    /// This build's own platform (the PC side; the phone passes [`Platform::Android`]).
    pub fn this_pc() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    #[serde(default)]
    size: u64,
    browser_download_url: String,
}

/// A downloadable release file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// A newer release this build could update to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// The tag without its `v`, e.g. `1.31`.
    pub version: String,
    /// Release notes as written on GitHub (Markdown), cut to [`MAX_NOTES_CHARS`].
    pub notes: String,
    /// The release page.
    pub page_url: String,
    pub prerelease: bool,
    /// The file for the requested platform.
    pub file: Asset,
    /// The release's `SHA256SUMS`.
    pub sums: Asset,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum UpdateError {
    #[error("the release list is too large")]
    TooLarge,
    #[error("unexpected answer from GitHub: {0}")]
    BadJson(String),
}

/// The newest release that is newer than `current`, has `SHA256SUMS` and the file for
/// `platform`. Pre-releases count only with `beta`. Drafts and tags that are not a version are
/// skipped. `Ok(None)`: up to date. A `current` that isn't a version is treated as 0 (offers the
/// newest release).
pub fn pick(
    releases_json: &str,
    current: &str,
    platform: Platform,
    beta: bool,
) -> Result<Option<Offer>, UpdateError> {
    if releases_json.len() > MAX_API_BYTES {
        return Err(UpdateError::TooLarge);
    }
    let list: Vec<GhRelease> =
        serde_json::from_str(releases_json).map_err(|e| UpdateError::BadJson(e.to_string()))?;
    let current = Version::parse(current).unwrap_or(Version {
        parts: vec![0],
        suffix: Some("unknown".into()),
    });
    let mut best: Option<(Version, Offer)> = None;
    for r in list {
        if r.draft || (r.prerelease && !beta) {
            continue;
        }
        let Some(v) = Version::parse(&r.tag_name) else {
            continue;
        };
        if v <= current || best.as_ref().is_some_and(|(b, _)| v <= *b) {
            continue;
        }
        let version = r.tag_name.trim().trim_start_matches(['v', 'V']).to_string();
        let find = |name: &str| {
            r.assets.iter().find(|a| a.name == name).map(|a| Asset {
                name: a.name.clone(),
                url: a.browser_download_url.clone(),
                size: a.size,
            })
        };
        let (Some(file), Some(sums)) = (find(&platform.file_name(&version)), find(SUMS_NAME))
        else {
            continue;
        };
        let notes: String = r
            .body
            .unwrap_or_default()
            .chars()
            .take(MAX_NOTES_CHARS)
            .collect();
        best = Some((
            v,
            Offer {
                version,
                notes,
                page_url: r.html_url,
                prerelease: r.prerelease,
                file,
                sums,
            },
        ));
    }
    Ok(best.map(|(_, o)| o))
}

/// A parsed `SHA256SUMS` (`<64 hex>  <name>` or `<64 hex> *<name>` per line).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sums(Vec<(String, String)>);

impl Sums {
    /// Lines that don't fit the format are ignored. `None` if the text is too large.
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > MAX_SUMS_BYTES {
            return None;
        }
        let mut out = Vec::new();
        for line in text.lines() {
            let Some((hash, rest)) = line.split_once(' ') else {
                continue;
            };
            let name = rest
                .strip_prefix(' ')
                .or_else(|| rest.strip_prefix('*'))
                .unwrap_or("");
            if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) && !name.is_empty() {
                out.push((name.to_string(), hash.to_ascii_lowercase()));
            }
        }
        Some(Self(out))
    }

    /// The expected SHA-256 of `file` as lowercase hex. `None` if the file isn't listed, or is
    /// listed twice with different hashes.
    pub fn sha256_of(&self, file: &str) -> Option<&str> {
        let mut found: Option<&str> = None;
        for (name, hash) in &self.0 {
            if name == file {
                match found {
                    Some(h) if h != hash => return None,
                    _ => found = Some(hash),
                }
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap_or_else(|| panic!("{s} should parse"))
    }

    #[test]
    fn versions_compare_part_by_part_as_numbers() {
        // The release numbering: 0.69 < 1.31 < 1.69 < 2.31 < 2.69 < 3.31 ...
        let order = [
            "0.1.0",
            "0.1.4",
            "0.4.0",
            "0.32",
            "0.69",
            "1.31-test",
            "1.31",
            "1.69",
            "2.31",
            "2.69",
            "3.31",
            "3.69",
            "10.31",
        ];
        for w in order.windows(2) {
            assert!(v(w[0]) < v(w[1]), "{} < {}", w[0], w[1]);
            assert!(v(w[1]) > v(w[0]), "{} > {}", w[1], w[0]);
        }
        assert_eq!(v("1.31"), v("v1.31"));
        assert_eq!(v("1.31").cmp(&v("1.31.0")), Ordering::Equal);
        assert!(v("0.9") < v("0.10"), "numbers, not text");
        assert!(v("1.31-beta") < v("1.31-test"));
    }

    #[test]
    fn bad_versions_are_refused() {
        for s in [
            "",
            "v",
            "1..2",
            "1.x",
            "-test",
            "1.31-",
            "1.2.3.4.5",
            "1.31-te st",
            "1.31 ",
            "¹.31",
            "1234567890.1",
        ] {
            // "1.31 " is trimmed and fine; everything else is not a version.
            if s == "1.31 " {
                assert!(Version::parse(s).is_some());
            } else {
                assert!(Version::parse(s).is_none(), "{s:?}");
            }
        }
    }

    fn release(tag: &str, pre: bool, draft: bool, files: &[&str]) -> String {
        let assets: Vec<String> = files
            .iter()
            .map(|f| {
                format!(
                    r#"{{"name":"{f}","size":10,"browser_download_url":"https://github.com/SunqdXX/dishus/releases/download/{tag}/{f}"}}"#
                )
            })
            .collect();
        format!(
            r#"{{"tag_name":"{tag}","name":"DiShus {tag}","body":"notes for {tag}","draft":{draft},"prerelease":{pre},"html_url":"https://github.com/SunqdXX/dishus/releases/tag/{tag}","assets":[{}]}}"#,
            assets.join(",")
        )
    }

    fn full(tag: &str, pre: bool) -> String {
        let ver = tag.trim_start_matches('v');
        release(
            tag,
            pre,
            false,
            &[
                &format!("DiShus-{ver}.apk"),
                &format!("dishus-{ver}-linux-x86_64.tar.gz"),
                &format!("dishus_{ver}_amd64.deb"),
                &format!("DiShus-{ver}-windows-x86_64.exe"),
                "SHA256SUMS",
            ],
        )
    }

    fn list(items: &[String]) -> String {
        format!("[{}]", items.join(","))
    }

    #[test]
    fn picks_the_highest_stable_version_not_the_first_listed() {
        let json = list(&[
            full("v1.31", false),
            full("v1.69", false),
            full("v0.69", true),
        ]);
        for p in [Platform::Android, Platform::Linux, Platform::Windows] {
            let o = pick(&json, "0.69", p, false).unwrap().unwrap();
            assert_eq!(o.version, "1.69");
            assert_eq!(o.file.name, p.file_name("1.69"));
            assert_eq!(o.sums.name, "SHA256SUMS");
            assert_eq!(o.notes, "notes for v1.69");
            assert!(o.page_url.ends_with("/tag/v1.69"));
            assert!(o.file.url.ends_with(&p.file_name("1.69")));
        }
        assert_eq!(pick(&json, "1.69", Platform::Linux, false).unwrap(), None);
        assert_eq!(pick(&json, "2.31", Platform::Linux, false).unwrap(), None);
    }

    #[test]
    fn pre_releases_only_with_beta() {
        let json = list(&[full("v1.69", true), full("v1.31", false)]);
        let stable = pick(&json, "0.69", Platform::Android, false)
            .unwrap()
            .unwrap();
        assert_eq!(stable.version, "1.31");
        assert!(!stable.prerelease);
        let beta = pick(&json, "0.69", Platform::Android, true)
            .unwrap()
            .unwrap();
        assert_eq!(beta.version, "1.69");
        assert!(beta.prerelease);
        // Today's state: 0.69 is a pre-release, 0.32 the latest stable.
        let today = list(&[full("v0.69", true), full("v0.32", false)]);
        assert_eq!(
            pick(&today, "0.69", Platform::Android, false).unwrap(),
            None
        );
        assert_eq!(pick(&today, "0.69", Platform::Android, true).unwrap(), None);
        let o = pick(&today, "0.32", Platform::Linux, true)
            .unwrap()
            .unwrap();
        assert_eq!(o.version, "0.69");
    }

    #[test]
    fn drafts_and_odd_tags_are_skipped() {
        let json = list(&[
            release("v9.31", false, true, &["DiShus-9.31.apk", "SHA256SUMS"]),
            release(
                "nightly",
                false,
                false,
                &["DiShus-nightly.apk", "SHA256SUMS"],
            ),
            full("v1.31", false),
        ]);
        assert_eq!(
            pick(&json, "0.69", Platform::Android, true)
                .unwrap()
                .unwrap()
                .version,
            "1.31"
        );
    }

    #[test]
    fn a_release_needs_sums_and_this_platforms_file() {
        let no_sums = list(&[release(
            "v1.31",
            false,
            false,
            &["DiShus-1.31.apk", "DiShus-1.31-windows-x86_64.exe"],
        )]);
        assert_eq!(
            pick(&no_sums, "0.69", Platform::Android, false).unwrap(),
            None
        );
        // A release missing the Windows file is offered to Android, not to Windows; an older
        // complete one is offered to Windows instead.
        let json = list(&[
            release("v1.69", false, false, &["DiShus-1.69.apk", "SHA256SUMS"]),
            full("v1.31", false),
        ]);
        assert_eq!(
            pick(&json, "0.69", Platform::Android, false)
                .unwrap()
                .unwrap()
                .version,
            "1.69"
        );
        assert_eq!(
            pick(&json, "0.69", Platform::Windows, false)
                .unwrap()
                .unwrap()
                .version,
            "1.31"
        );
    }

    #[test]
    fn extra_files_like_a_future_signature_are_ignored() {
        // Builds from before signed checksums must keep picking signed releases.
        let json = list(&[release(
            "v1.31",
            false,
            false,
            &["DiShus-1.31.apk", "SHA256SUMS", SUMS_SIG_NAME, "notes.txt"],
        )]);
        let o = pick(&json, "0.69", Platform::Android, false)
            .unwrap()
            .unwrap();
        assert_eq!(o.file.name, "DiShus-1.31.apk");
        assert_eq!(o.sums.name, "SHA256SUMS");
    }

    #[test]
    fn the_test_build_and_its_successor() {
        let json = list(&[full("v1.31-test", false)]);
        assert_eq!(
            pick(&json, "0.69", Platform::Android, false)
                .unwrap()
                .unwrap()
                .file
                .name,
            "DiShus-1.31-test.apk"
        );
        // The phone keeps 1.31-test; the real 1.31 replaces it.
        let json = list(&[full("v1.31", false), full("v1.31-test", false)]);
        assert_eq!(
            pick(&json, "1.31-test", Platform::Android, false)
                .unwrap()
                .unwrap()
                .version,
            "1.31"
        );
    }

    #[test]
    fn real_github_answer_shape() {
        // Trimmed from the real api.github.com answer for v0.69 (extra fields, null body).
        let json = r#"[{"url":"https://api.github.com/repos/SunqdXX/dishus/releases/1","html_url":"https://github.com/SunqdXX/dishus/releases/tag/v0.69","id":1,"author":{"login":"x"},"node_id":"n","tag_name":"v0.69","target_commitish":"main","name":"DiShus 0.69","draft":false,"immutable":false,"prerelease":false,"created_at":"2026-12-03T15:00:00Z","published_at":"2026-12-03T15:12:00Z","assets":[{"url":"u","id":2,"name":"DiShus-0.69.apk","label":"","content_type":"application/vnd.android.package-archive","state":"uploaded","size":28344706,"download_count":0,"browser_download_url":"https://github.com/SunqdXX/dishus/releases/download/v0.69/DiShus-0.69.apk"},{"url":"u","id":3,"name":"SHA256SUMS","size":365,"browser_download_url":"https://github.com/SunqdXX/dishus/releases/download/v0.69/SHA256SUMS"}],"tarball_url":null,"body":null}]"#;
        let o = pick(json, "0.32", Platform::Android, false)
            .unwrap()
            .unwrap();
        assert_eq!(o.version, "0.69");
        assert_eq!(o.file.size, 28_344_706);
        assert_eq!(o.notes, "");
    }

    #[test]
    fn bad_answers_are_errors_not_offers() {
        assert!(matches!(
            pick(
                "{\"message\":\"API rate limit exceeded\"}",
                "0.69",
                Platform::Linux,
                false
            ),
            Err(UpdateError::BadJson(_))
        ));
        assert!(matches!(
            pick("<html>", "0.69", Platform::Linux, false),
            Err(UpdateError::BadJson(_))
        ));
        let huge = format!("[{}]", " ".repeat(MAX_API_BYTES));
        assert_eq!(
            pick(&huge, "0.69", Platform::Linux, false),
            Err(UpdateError::TooLarge)
        );
        assert_eq!(pick("[]", "0.69", Platform::Linux, false), Ok(None));
    }

    #[test]
    fn notes_are_cut() {
        let long = "é".repeat(MAX_NOTES_CHARS + 50);
        let json = full("v1.31", false).replace("notes for v1.31", &long);
        let o = pick(&format!("[{json}]"), "0.69", Platform::Linux, false)
            .unwrap()
            .unwrap();
        assert_eq!(o.notes.chars().count(), MAX_NOTES_CHARS);
    }

    #[test]
    fn sums_file_is_read_like_sha256sum_writes_it() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let text = format!(
            "{a}  DiShus-1.31.apk\n{b} *dishus-1.31-linux-x86_64.tar.gz\nnot a line\n{}  short\n\n",
            "c".repeat(63)
        );
        let s = Sums::parse(&text).unwrap();
        assert_eq!(s.sha256_of("DiShus-1.31.apk"), Some(a.as_str()));
        assert_eq!(
            s.sha256_of("dishus-1.31-linux-x86_64.tar.gz"),
            Some("b".repeat(64).as_str())
        );
        assert_eq!(s.sha256_of("short"), None);
        assert_eq!(s.sha256_of("DiShus-1.31"), None);
        assert_eq!(s.sha256_of("missing.apk"), None);
        // Listed twice with different hashes: not trusted.
        let twice = format!("{a}  x.apk\n{}  x.apk\n", "d".repeat(64));
        assert_eq!(Sums::parse(&twice).unwrap().sha256_of("x.apk"), None);
        let same = format!("{a}  x.apk\n{a}  x.apk\n");
        assert_eq!(
            Sums::parse(&same).unwrap().sha256_of("x.apk"),
            Some(a.as_str())
        );
        assert!(Sums::parse(&" ".repeat(MAX_SUMS_BYTES + 1)).is_none());
    }

    #[test]
    fn real_sums_file_of_0_69() {
        // The published v0.69 SHA256SUMS (make-release.sh: `sha256sum -- *`).
        let text = "faa71d429bc73edcffde2ba5d3467ba517bbedc81ccf5b958254b5b7ac4c9530  DiShus-0.69.apk\n\
                    e22b9a2cde39c2dd849b203f1bc13a0e5bf700ef5bc62885e478e04cdfbcf2b7  dishus-0.69-linux-x86_64.tar.gz\n\
                    135df2941ccbf2b3e700bc1d56c10aaf3a33e5973e595f8ea241dd272b8fb272  dishus_0.69_amd64.deb\n\
                    20d14b09f0063282655fcdb7a5dd34526be71b9352cb99afb2a3182c5cd89316  DiShus-0.69-windows-x86_64.exe\n";
        let s = Sums::parse(text).unwrap();
        assert_eq!(
            s.sha256_of(&Platform::Android.file_name("0.69")),
            Some("faa71d429bc73edcffde2ba5d3467ba517bbedc81ccf5b958254b5b7ac4c9530")
        );
        assert_eq!(
            s.sha256_of(&Platform::Windows.file_name("0.69")),
            Some("20d14b09f0063282655fcdb7a5dd34526be71b9352cb99afb2a3182c5cd89316")
        );
        assert!(s.sha256_of(&Platform::Linux.file_name("0.69")).is_some());
    }
}
