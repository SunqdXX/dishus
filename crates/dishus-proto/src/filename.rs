//! File names from the other side, made safe to save: the same rules on the PC (files from the
//! phone) and on the phone (files from the PC, through the core). A name is only a wish: the
//! result is always one plain name for a file directly inside the save folder, never a path.
//!
//! What [`clean_name`] guarantees, for any input (tested below, also on random input):
//! * no `/` or `\`, so no folders, `..` or absolute paths (Linux or Windows, `C:\`, `\\server`);
//! * no control characters, nothing Windows forbids (`< > : " | ? *`, so no `C:` drive or `:stream`),
//!   no invisible characters that can disguise a name (right-to-left override, zero width);
//! * no leading or trailing dots or spaces, so never `.`, `..` or a hidden file;
//! * never a Windows device name (`CON`, `NUL`, `COM1`...): those get a `_` in front;
//! * never empty (then "file"), at most [`MAX_NAME_BYTES`] bytes, cut on a character boundary,
//!   keeping a normal extension.

use crate::files::MAX_SAVED_NAME;

/// Longest name we save (bytes), leaving room for " (123)" and ".part".
pub const MAX_NAME_BYTES: usize = 200;
const _: () = assert!(MAX_NAME_BYTES + 16 <= MAX_SAVED_NAME);

/// Characters left out of names: control characters, what Windows forbids, look-alike slashes,
/// and invisible characters that can disguise a name (a right-to-left override shows "evil\u{202E}gpj.exe" as
/// "evilexe.jpg").
fn unwanted(c: char) -> bool {
    c.is_control()
        || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '/' | '\\')
        || matches!(c,
            '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
        // look like a slash ("a∕..∕b" reads as a path) or break lines in logs and terminals
        || matches!(c, '\u{2044}' | '\u{2215}' | '\u{29F8}' | '\u{FF0F}' | '\u{FF3C}' | '\u{2028}' | '\u{2029}')
}

/// Windows device names; "CON.txt" opens the console there. Checked on every OS so a name
/// that is fine here stays fine when copied to Windows.
fn is_device_name(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or("").trim_end();
    let upper = base.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ((upper.starts_with("COM") || upper.starts_with("LPT"))
        && upper.chars().count() == 4
        && upper[3..]
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '¹' | '²' | '³')))
}

fn trim_edges(s: &str) -> &str {
    s.trim_matches(|c: char| c == '.' || c.is_whitespace())
}

/// Largest prefix of `s` that fits in `max` bytes.
fn cut(s: &str, max: usize) -> &str {
    let mut end = max.min(s.len());
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// "stem", ".ext" (the extension is from the last dot; a leading dot is no extension).
fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    }
}

/// Make a phone-supplied name safe to create on Linux and Windows.
pub fn clean_name(raw: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let kept: String = last.chars().filter(|c| !unwanted(*c)).collect();
    let mut name = trim_edges(&kept).to_owned();
    if is_device_name(&name) {
        name.insert(0, '_');
    }
    if name.len() > MAX_NAME_BYTES {
        let (stem, ext) = split_ext(&name);
        name = if ext.len() <= 16 {
            let stem = trim_edges(cut(stem, MAX_NAME_BYTES - ext.len()));
            format!("{stem}{ext}")
        } else {
            trim_edges(cut(&name, MAX_NAME_BYTES)).to_owned()
        };
    }
    if name.is_empty() {
        name = "file".into();
    }
    name
}

/// `n` = 0: the name itself; otherwise "stem (n).ext".
pub fn numbered(name: &str, n: u32) -> String {
    if n == 0 {
        return name.to_owned();
    }
    let (stem, ext) = split_ext(name);
    format!("{stem} ({n}){ext}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_normal_names() {
        assert_eq!(clean_name("holiday.jpg"), "holiday.jpg");
        assert_eq!(clean_name("Résumé final v2.pdf"), "Résumé final v2.pdf");
        assert_eq!(clean_name("archive.tar.gz"), "archive.tar.gz");
    }

    #[test]
    fn drops_folders_and_dots() {
        assert_eq!(clean_name("../../x"), "x");
        assert_eq!(clean_name("..\\..\\x"), "x");
        assert_eq!(clean_name("/etc/passwd"), "passwd");
        assert_eq!(clean_name("C:\\Windows\\evil.dll"), "evil.dll");
        assert_eq!(clean_name("a/b\\c.txt"), "c.txt");
        assert_eq!(clean_name(".bashrc"), "bashrc");
        assert_eq!(clean_name("..."), "file");
        assert_eq!(clean_name(".."), "file");
        assert_eq!(clean_name("dir/"), "file");
        assert_eq!(clean_name("  name.txt  "), "name.txt");
        assert_eq!(clean_name("name.txt..."), "name.txt");
    }

    #[test]
    fn drops_characters_windows_or_terminals_choke_on() {
        assert_eq!(clean_name("a:b.txt"), "ab.txt");
        assert_eq!(clean_name("what?*<>|\".txt"), "what.txt");
        assert_eq!(clean_name("line\nbreak\u{7}.txt"), "linebreak.txt");
        // Right-to-left override: "evil\u{202E}gpj.exe" shows as "evilexe.jpg".
        assert_eq!(clean_name("evil\u{202E}gpj.exe"), "evilgpj.exe");
        assert_eq!(clean_name("zero\u{200B}width\u{FEFF}.txt"), "zerowidth.txt");
        assert_eq!(clean_name(""), "file");
        assert_eq!(clean_name("\u{0}"), "file");
    }

    #[test]
    fn renames_windows_device_names_everywhere() {
        for n in [
            "CON",
            "con.txt",
            "PRN.log",
            "aux",
            "NUL.tar.gz",
            "COM1",
            "lpt9.x",
        ] {
            let c = clean_name(n);
            assert_eq!(c, format!("_{n}"), "{n}");
        }
        assert_eq!(clean_name("CONSOLE.txt"), "CONSOLE.txt");
        assert_eq!(clean_name("com10"), "com10");
        assert_eq!(clean_name("nul "), "_nul");
    }

    #[test]
    fn shortens_long_names_keeping_the_extension() {
        let long = format!("{}.mp4", "é".repeat(300)); // 600 bytes + ".mp4"
        let c = clean_name(&long);
        assert!(c.len() <= MAX_NAME_BYTES, "{}", c.len());
        assert!(c.ends_with(".mp4"), "{c}");
        assert!(c.starts_with("éé"));
        // a silly "extension" is not kept whole
        let c = clean_name(&format!("a.{}", "x".repeat(300)));
        assert!(c.len() <= MAX_NAME_BYTES);
        assert!(c.starts_with("a."));
    }

    #[test]
    fn numbering() {
        assert_eq!(numbered("a.txt", 0), "a.txt");
        assert_eq!(numbered("a.txt", 1), "a (1).txt");
        assert_eq!(numbered("archive.tar.gz", 2), "archive.tar (2).gz");
        assert_eq!(numbered("README", 3), "README (3)");
    }

    /// Everything [`clean_name`] promises (see the top of this file), for one result.
    fn assert_safe(raw: &str, c: &str) {
        use std::path::{Component, Path};
        let ctx = format!("{raw:?} -> {c:?}");
        assert!(!c.is_empty(), "{ctx}");
        assert!(c.len() <= MAX_NAME_BYTES, "{ctx}");
        assert!(!c.contains(['/', '\\', ':']), "separator or drive: {ctx}");
        assert!(!c.chars().any(unwanted), "unwanted character: {ctx}");
        assert!(
            !c.starts_with(['.', ' ']) && !c.ends_with(['.', ' ']),
            "{ctx}"
        );
        assert!(
            !c.starts_with(char::is_whitespace) && !c.ends_with(char::is_whitespace),
            "{ctx}"
        );
        assert!(!is_device_name(c), "device name: {ctx}");
        // joined to the save folder it is exactly one plain name inside it, nothing else
        let dir = Path::new("/save/DiShus");
        let joined = dir.join(c);
        assert_eq!(joined.parent(), Some(dir), "{ctx}");
        let extra: Vec<_> = joined.strip_prefix(dir).unwrap().components().collect();
        assert!(matches!(extra[..], [Component::Normal(_)]), "{ctx}");
        // the numbered and temporary names stay plain names too
        for n in [1, 9999] {
            let numbered_name = numbered(c, n);
            let part = format!("{numbered_name}.part");
            assert!(part.len() <= MAX_SAVED_NAME, "{ctx}");
            assert_eq!(dir.join(&part).parent(), Some(dir), "{ctx}");
        }
    }

    /// Names an attacker would try. Each must come out as a plain name in the folder.
    const HOSTILE: &[&str] = &[
        "../../../../etc/passwd",
        "..\\..\\..\\Windows\\System32\\evil.dll",
        "/etc/shadow",
        "/",
        "\\",
        "C:\\Windows\\win.ini",
        "C:evil.txt",
        "c:",
        "\\\\server\\share\\x.txt",
        "\\\\?\\C:\\x.txt",
        "//server/share/y.txt",
        "file.txt:hidden-stream",
        "..",
        ".",
        "...",
        ". .",
        " .. / .. ",
        ".bashrc",
        ".ssh/authorized_keys",
        "...hidden",
        "CON",
        "nul.txt",
        "Com1.tar.gz",
        "LPT9",
        "aux .txt",
        "CONIN$",
        "COM\u{b9}",
        "photo\u{202E}gpj.exe",
        "a\u{200F}b\u{200E}c",
        "\u{FEFF}\u{200B}",
        "a\u{2215}..\u{2215}b.txt",
        "a\u{FF0F}etc\u{FF0F}passwd",
        "line\u{2028}break",
        "nul\u{0}byte.txt",
        "\u{1b}[31mred\u{1b}[0m.txt",
        "tab\there\r\n.txt",
        "e\u{301}\u{301}\u{301}.txt",
        "😀/../😀.png",
        "",
        "      ",
    ];

    #[test]
    fn hostile_names_become_plain_names() {
        for raw in HOSTILE {
            assert_safe(raw, &clean_name(raw));
        }
        assert_eq!(clean_name("../../../../etc/passwd"), "passwd");
        assert_eq!(clean_name("\\\\server\\share\\x.txt"), "x.txt");
        assert_eq!(clean_name("C:evil.txt"), "Cevil.txt");
        assert_eq!(
            clean_name("file.txt:hidden-stream"),
            "file.txthidden-stream"
        );
        assert_eq!(clean_name(".ssh/authorized_keys"), "authorized_keys");
        assert_eq!(clean_name("...hidden"), "hidden");
        assert_eq!(clean_name("a\u{2215}..\u{2215}b.txt"), "a..b.txt");
        assert_eq!(clean_name("photo\u{202E}gpj.exe"), "photogpj.exe");
    }

    #[test]
    fn very_long_names_are_cut_on_a_character_boundary() {
        for unit in ["a", "é", "😀", "e\u{301}", "/", "../"] {
            for len in [199, 200, 201, 1024, 10_000] {
                let raw = format!("{}.txt", unit.repeat(len));
                let c = clean_name(&raw);
                assert_safe(&raw, &c);
            }
        }
    }

    /// Random names made of dangerous pieces: the promises hold for every one.
    #[test]
    fn random_hostile_names_always_come_out_safe() {
        const PIECES: &[&str] = &[
            "/", "\\", "..", ".", " ", ":", "C:", "\\\\", "\u{0}", "\u{7}", "\n", "\u{85}",
            "\u{202E}", "\u{200B}", "\u{FEFF}", "\u{2215}", "\u{FF0F}", "\u{2028}", "CON", "nul",
            "COM1", "lpt", "é", "😀", "\u{301}", "a", "B", ".txt", "*", "?", "\"", "<", "|", "~",
            "$", "\t", "\u{3000}",
        ];
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15; // xorshift, fixed seed: the same run every time
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for _ in 0..50_000 {
            let n = (next() % 120) as usize;
            let raw: String = (0..n)
                .map(|_| PIECES[(next() % PIECES.len() as u64) as usize])
                .collect();
            assert_safe(&raw, &clean_name(&raw));
        }
    }
}
