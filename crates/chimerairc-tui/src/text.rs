//! Small text helpers: word wrapping for the screen, cutting long messages for the wire, hiding passwords.

use unicode_width::UnicodeWidthChar;

/// Wrap styled text to rows at most `width` columns wide, breaking at spaces (and inside words that are too long).
/// A row is a list of runs; each keeps the style of the text it came from.
pub fn wrap_styled<S: Clone>(runs: &[(String, S)], width: usize) -> Vec<Vec<(String, S)>> {
    let width = width.max(1);
    let mut rows: Vec<Vec<(char, usize)>> = Vec::new();
    let mut cur: Vec<(char, usize)> = Vec::new();
    let mut cw = 0usize;
    let mut last_space: Option<usize> = None;
    let row_width = |r: &[(char, usize)]| r.iter().map(|(c, _)| c.width().unwrap_or(0)).sum::<usize>();
    for (ri, (text, _)) in runs.iter().enumerate() {
        for ch in text.chars() {
            let ch = if ch == '\t' { ' ' } else { ch };
            let w = ch.width().unwrap_or(0);
            if cw + w > width {
                if ch == ' ' {
                    // the space would be the first thing on the next row: let it go
                    rows.push(std::mem::take(&mut cur));
                    cw = 0;
                    last_space = None;
                    continue;
                }
                match last_space {
                    Some(i) => {
                        let rest = cur.split_off(i + 1);
                        cur.pop(); // the space the row was broken at
                        rows.push(std::mem::replace(&mut cur, rest));
                        cw = row_width(&cur);
                    }
                    None => {
                        rows.push(std::mem::take(&mut cur));
                        cw = 0;
                    }
                }
                last_space = None;
            }
            if ch == ' ' {
                if cur.is_empty() && !rows.is_empty() {
                    continue; // no space at the start of a continuation row
                }
                last_space = Some(cur.len());
            }
            cur.push((ch, ri));
            cw += w;
        }
    }
    rows.push(cur);
    rows.into_iter()
        .map(|row| {
            let mut out: Vec<(String, S)> = Vec::new();
            let mut last: Option<usize> = None;
            for (ch, ri) in row {
                if last == Some(ri) {
                    out.last_mut().expect("a run was started").0.push(ch);
                } else {
                    out.push((ch.to_string(), runs[ri].1.clone()));
                    last = Some(ri);
                }
            }
            out
        })
        .collect()
}

/// Wrap plain `text` (see [`wrap_styled`]).
#[cfg(test)]
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    wrap_styled(&[(text.to_owned(), ())], width).into_iter().map(|row| row.into_iter().map(|(t, _)| t).collect()).collect()
}

/// Cut `text` into pieces of at most `max` bytes, at spaces where there are any and never inside a character.
pub fn split_message(text: &str, max: usize) -> Vec<String> {
    let max = max.max(8);
    let mut out = Vec::new();
    let mut rest = text;
    while rest.len() > max {
        let mut cut = max;
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        // prefer the last space in the second half of the piece
        let at = rest[..cut].rfind(' ').filter(|i| *i > cut / 2).unwrap_or(cut);
        out.push(rest[..at].trim_end().to_owned());
        rest = rest[at..].trim_start();
    }
    let rest = rest.trim_end();
    if !rest.is_empty() || out.is_empty() {
        out.push(rest.to_owned());
    }
    out
}

/// What to show for a line sent to a network service: the passwords are replaced by `******`.
pub fn mask_secret(target: &str, text: &str) -> String {
    const SERVICES: [&str; 6] = ["nickserv", "chanserv", "authserv", "userserv", "q", "x"];
    const SECRET_COMMANDS: [&str; 9] = ["identify", "id", "login", "auth", "register", "ghost", "recover", "release", "regain"];
    let t = target.to_ascii_lowercase();
    let t = t.split('@').next().unwrap_or("");
    let (first, rest) = text.split_once(' ').unwrap_or((text, ""));
    if SERVICES.contains(&t) && SECRET_COMMANDS.contains(&first.to_ascii_lowercase().as_str()) && !rest.is_empty() {
        format!("{first} ******")
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_breaks_at_spaces() {
        assert_eq!(wrap("the quick brown fox", 10), ["the quick", "brown fox"]);
        assert_eq!(wrap("short", 10), ["short"]);
        assert_eq!(wrap("", 10), [""]);
        assert_eq!(wrap("a b c d", 3), ["a b", "c d"]);
    }

    #[test]
    fn styled_runs_keep_their_styles_across_rows() {
        let runs = vec![("hello ".to_owned(), 1), ("wonderful ".to_owned(), 2), ("world".to_owned(), 3)];
        let rows = wrap_styled(&runs, 12);
        let plain: Vec<String> = rows.iter().map(|r| r.iter().map(|(t, _)| t.as_str()).collect()).collect();
        assert_eq!(plain, ["hello", "wonderful", "world"]);
        assert_eq!(rows[1], vec![("wonderful".to_owned(), 2)]);
        let rows = wrap_styled(&[("aaa ".to_owned(), 'a'), ("bbb ccc".to_owned(), 'b')], 7);
        assert_eq!(rows[0], vec![("aaa ".to_owned(), 'a'), ("bbb".to_owned(), 'b')], "one row holds both styles");
        assert_eq!(rows[1], vec![("ccc".to_owned(), 'b')]);
    }

    #[test]
    fn long_words_are_broken_and_wide_characters_counted() {
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("hi abcdefghij", 4), ["hi", "abcd", "efgh", "ij"]);
        // each of these takes two columns
        assert_eq!(wrap("日本語日本語", 6), ["日本語", "日本語"]);
        assert_eq!(wrap("x", 0), ["x"], "a zero width is treated as one");
    }

    #[test]
    fn long_messages_are_cut_for_the_wire() {
        assert_eq!(split_message("hello", 400), ["hello"]);
        let long = "word ".repeat(200);
        let parts = split_message(&long, 100);
        assert!(parts.len() >= 10 && parts.iter().all(|p| p.len() <= 100 && !p.starts_with(' ') && !p.ends_with(' ')));
        assert_eq!(parts.join(" "), long.trim());
        // no spaces: cut anywhere, but never inside a character
        let s = "é".repeat(100);
        let parts = split_message(&s, 51);
        assert!(parts.iter().all(|p| p.len() <= 51));
        assert_eq!(parts.concat(), s);
    }

    #[test]
    fn service_logins_are_hidden() {
        assert_eq!(mask_secret("NickServ", "IDENTIFY hunter2"), "IDENTIFY ******");
        assert_eq!(mask_secret("nickserv", "identify me hunter2"), "identify ******");
        assert_eq!(mask_secret("NickServ@services.libera.chat", "id hunter2"), "id ******");
        assert_eq!(mask_secret("NickServ", "info bob"), "info bob");
        assert_eq!(mask_secret("alice", "identify yourself"), "identify yourself");
    }
}
