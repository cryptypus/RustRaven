//! Comparing text the way Windows does, which mostly ignores case.

use std::borrow::Cow;

/// Text in a form that is equal for any difference in case.
pub(crate) fn fold(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        if text.bytes().any(|b| b.is_ascii_uppercase()) {
            Cow::Owned(text.to_ascii_lowercase())
        } else {
            Cow::Borrowed(text)
        }
    } else {
        // Letter by letter, so the result for a part does not depend on what surrounds it.
        Cow::Owned(text.chars().flat_map(char::to_lowercase).collect())
    }
}

/// `*` stands for any text and `?` for one character. Takes at most the product of the
/// two lengths, whatever the pattern is.
pub(crate) fn glob(pattern: &[char], text: &str) -> bool {
    let mut position = 0;
    let mut rest = text.chars();
    // Where to continue after letting the last `*` stand for one more character.
    let mut retry: Option<(usize, std::str::Chars)> = None;
    loop {
        match pattern.get(position) {
            Some('*') => {
                position += 1;
                retry = Some((position, rest.clone()));
                continue;
            }
            Some(expected) => {
                let mut ahead = rest.clone();
                if ahead
                    .next()
                    .is_some_and(|c| *expected == '?' || c == *expected)
                {
                    rest = ahead;
                    position += 1;
                    continue;
                }
            }
            None if rest.as_str().is_empty() => return true,
            None => {}
        }
        match &mut retry {
            Some((after, start)) => {
                if start.next().is_none() {
                    return false;
                }
                position = *after;
                rest = start.clone();
            }
            None => return false,
        }
    }
}

/// Shortens a value for display. Registry values and command lines can be very long.
pub(crate) fn shorten(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, text: &str) -> bool {
        glob(&pattern.chars().collect::<Vec<_>>(), text)
    }

    #[test]
    fn globs() {
        for (pattern, text, expected) in [
            ("", "", true),
            ("", "a", false),
            ("*", "", true),
            ("a*c", "abbbc", true),
            ("a*c", "abbbd", false),
            ("*\\temp\\*.exe", "c:\\temp\\x\\a.exe", true),
            ("a?c", "abc", true),
            ("a?c", "ac", false),
            ("?", "é", true),
            ("*a*b", "aabab", true),
            ("**", "x", true),
            ("a*", "ba", false),
        ] {
            assert_eq!(matches(pattern, text), expected, "{pattern} on {text}");
        }
    }

    #[test]
    fn a_hostile_glob_ends_soon() {
        let started = std::time::Instant::now();
        assert!(!matches(&"a*".repeat(200), &"a".repeat(150)));
        assert!(!matches(
            &format!("{}b", "*a".repeat(200)),
            &"a".repeat(30_000)
        ));
        assert!(started.elapsed().as_secs() < 5);
    }

    #[test]
    fn folding_ignores_case_in_any_language() {
        assert_eq!(fold("ÄÖÜ.EXE"), "äöü.exe");
        assert_eq!(fold("ΣΑΣ"), "σασ");
        assert_eq!(shorten("ééé", 2), "éé…");
    }
}
