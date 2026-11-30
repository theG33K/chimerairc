//! Small text helpers: word wrapping for the screen, cutting long messages for the wire, hiding passwords.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Wrap `text` to rows at most `width` columns wide, breaking at spaces (and inside words that are too long).
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut rows = Vec::new();
    let mut cur = String::new();
    let mut cw = 0usize;
    for word in text.split(' ') {
        let ww = word.width();
        let sep = usize::from(!cur.is_empty());
        if cw + sep + ww <= width {
            if sep == 1 {
                cur.push(' ');
            }
            cur.push_str(word);
            cw += sep + ww;
        } else if ww <= width {
            rows.push(std::mem::take(&mut cur));
            cur.push_str(word);
            cw = ww;
        } else {
            if !cur.is_empty() {
                rows.push(std::mem::take(&mut cur));
                cw = 0;
            }
            for ch in word.chars() {
                let w = ch.width().unwrap_or(0);
                if cw + w > width {
                    rows.push(std::mem::take(&mut cur));
                    cw = 0;
                }
                cur.push(ch);
                cw += w;
            }
        }
    }
    rows.push(cur);
    rows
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
