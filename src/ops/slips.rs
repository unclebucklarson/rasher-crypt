//! "I typed my password twice, the same wrong way."
//!
//! Given what the user meant to type, work out what common slips would have produced,
//! and try those. This gives an attacker nothing: anyone with the file could already
//! try the same guesses. Assumes a US keyboard; other keys are left as they are.

use super::pieces::Source;
use super::*;
use zeroize::Zeroizing;

/// Rows of keys, plain and with Shift, and how many belong to the left hand.
const ROWS: [(&str, &str, usize); 4] = [
    ("`1234567890-=", "~!@#$%^&*()_+", 6),
    (r"qwertyuiop[]\", "QWERTYUIOP{}|", 5),
    ("asdfghjkl;'", "ASDFGHJKL:\"", 5),
    ("zxcvbnm,./", "ZXCVBNM<>?", 5),
];

/// The key `left` or `right` places over, depending on which hand types `c`.
/// None if that is off the edge, where there is no character to type.
fn moved(c: char, left: isize, right: isize) -> Option<char> {
    for (plain, shifted, left_keys) in ROWS {
        for row in [plain, shifted] {
            if let Some(at) = row.find(c) {
                let by = if at < left_keys { left } else { right };
                return Some(row.as_bytes().get(at.checked_add_signed(by)?).copied()? as char);
            }
        }
    }
    Some(c)
}

fn caps(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_ascii_lowercase() { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() })
        .collect()
}

/// Every candidate, most likely first, with words for what went wrong.
fn slips(meant: &str) -> Vec<(Zeroizing<String>, String)> {
    let mut out: Vec<(Zeroizing<String>, String)> = Vec::new();
    let mut add = |text: String, why: String| {
        let text = Zeroizing::new(text);
        if !text.is_empty() && *text != meant && out.iter().all(|(t, _)| *t != text) {
            out.push((text, why));
        }
    };
    add(caps(meant), "Caps Lock was on".into());
    add(meant.trim().into(), "there was no space at the start or end".into());
    let mut chars = meant.chars();
    if let Some(first) = chars.next() {
        add(caps(&first.to_string()) + chars.as_str(), "the first letter had the other case".into());
    }
    let word = |by: isize| if by < 0 { "left" } else { "right" };
    for (l, r) in [(-1, -1), (1, 1), (-1, 0), (1, 0), (0, -1), (0, 1), (-1, 1), (1, -1)] {
        let Some(text) = meant.chars().map(|c| moved(c, l, r)).collect::<Option<String>>() else {
            continue;
        };
        let text = Zeroizing::new(text);
        let why = match (l, r) {
            (0, r) => format!("your right hand was one key too far {}", word(r)),
            (l, 0) => format!("your left hand was one key too far {}", word(l)),
            (l, r) if l == r => format!("both hands were one key too far {}", word(l)),
            (l, r) => format!("your left hand was one key too far {}, your right hand {}", word(l), word(r)),
        };
        add(text.to_string(), why.clone());
        add(caps(&text), format!("{why}, and Caps Lock was on"));
    }
    out
}

/// Try the common slips on an encrypted file. Returns the password that works.
pub fn try_slips(
    src: &Path,
    meant: &str,
    progress: &Progress,
) -> Result<Option<(Zeroizing<String>, String)>> {
    let source = Source::open(src)?;
    let candidates = slips(meant);
    progress.start("Trying common typing slips".into(), candidates.len() as u64);
    // Opening the file also counts bytes, which would confuse this progress bar.
    let quiet = Progress::default();
    for (text, why) in candidates {
        progress.check()?;
        let secret = SecretString::from(text.as_str().to_owned());
        match open_encrypted(source.reader(), &secret, &quiet).map(drop) {
            Ok(()) => return Ok(Some((text, why))),
            Err(e) if is_wrong_password(&e) => {}
            Err(e) => return Err(e),
        }
        progress.advance(1)?;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_is_consistent() {
        for (plain, shifted, _) in ROWS {
            assert_eq!(plain.len(), shifted.len());
        }
    }

    #[test]
    fn known_slips() {
        let all = slips("Hello 5");
        let why = |t: &str| all.iter().find(|(s, _)| **s == t).map(|(_, w)| w.as_str());
        assert_eq!(why("hELLO 5"), Some("Caps Lock was on"));
        assert_eq!(why("hello 5"), Some("the first letter had the other case"));
        assert_eq!(why("Jr;;p 6"), Some("both hands were one key too far right"));
        assert_eq!(why("Gwkki 4"), Some("both hands were one key too far left"));
        assert_eq!(why("Hrllo 6"), Some("your left hand was one key too far right"));
        assert!(all.iter().all(|(s, _)| **s != "Hello 5"));
        assert!(all.len() < 25, "each one takes about a second");
    }

    #[test]
    fn odd_input_is_fine() {
        assert!(slips("").is_empty());
        slips("é日本 \u{1F600}");
        // "a" has no letter to its left.
        assert!(slips("a").iter().all(|(_, w)| !w.contains("both hands were one key too far left")));
    }

    #[test]
    fn finds_the_password_that_was_really_typed() {
        let t = tempfile::tempdir().unwrap();
        for typed in ["NKIR EUCRE", "nkir eucre", "bluw eivwe"] {
            let src = t.path().join("a.txt");
            fs::write(&src, "x").unwrap();
            let pw = SecretString::from(typed.to_owned());
            let e = encrypt(&src, &pw, false, true, &Progress::default()).unwrap().path;
            let found = try_slips(&e, "blue river", &Progress::default()).unwrap();
            let by_hand = slips("blue river").iter().any(|(s, _)| **s == typed);
            assert_eq!(found.is_some(), by_hand, "{typed}");
            if let Some((text, _)) = found {
                assert_eq!(*text, typed);
            }
            fs::remove_file(e).unwrap();
        }
    }
}
