//! The input line: editing, history and nick completion. No terminal in here, so it can be tested.

#[derive(Default)]
pub struct Input {
    chars: Vec<char>,
    cursor: usize,
    history: Vec<String>,
    /// Where we are in `history` while browsing it (`None` = editing a new line).
    browsing: Option<usize>,
    /// The line being typed when browsing started.
    draft: String,
    comp: Option<Completion>,
}

struct Completion {
    start: usize,
    /// What the word was before completion began.
    prefix: String,
    matches: Vec<String>,
    next: usize,
    /// Characters inserted in place of the word right now.
    len: usize,
}

const HISTORY: usize = 200;

impl Input {
    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    /// The cursor, as a count of characters from the start.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    pub fn set(&mut self, text: &str) {
        self.chars = text.chars().collect();
        self.cursor = self.chars.len();
        self.comp = None;
    }

    pub fn insert(&mut self, c: char) {
        if c.is_control() {
            return;
        }
        self.comp = None;
        self.chars.insert(self.cursor, c);
        self.cursor += 1;
    }

    pub fn insert_str(&mut self, s: &str) {
        for c in s.chars() {
            self.insert(if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c });
        }
    }

    pub fn backspace(&mut self) {
        self.comp = None;
        if self.cursor > 0 {
            self.cursor -= 1;
            self.chars.remove(self.cursor);
        }
    }

    pub fn delete(&mut self) {
        self.comp = None;
        if self.cursor < self.chars.len() {
            self.chars.remove(self.cursor);
        }
    }

    pub fn left(&mut self) {
        self.comp = None;
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.comp = None;
        self.cursor = (self.cursor + 1).min(self.chars.len());
    }

    pub fn home(&mut self) {
        self.comp = None;
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.comp = None;
        self.cursor = self.chars.len();
    }

    /// Delete the word before the cursor (and the spaces after it).
    pub fn kill_word(&mut self) {
        self.comp = None;
        let mut i = self.cursor;
        while i > 0 && self.chars[i - 1] == ' ' {
            i -= 1;
        }
        while i > 0 && self.chars[i - 1] != ' ' {
            i -= 1;
        }
        self.chars.drain(i..self.cursor);
        self.cursor = i;
    }

    /// Delete everything before the cursor.
    pub fn kill_to_start(&mut self) {
        self.comp = None;
        self.chars.drain(..self.cursor);
        self.cursor = 0;
    }

    /// Delete everything from the cursor on.
    pub fn kill_to_end(&mut self) {
        self.comp = None;
        self.chars.truncate(self.cursor);
    }

    /// The line to send: it is remembered in the history and the box is emptied.
    pub fn take(&mut self) -> String {
        let text = self.text();
        if !text.trim().is_empty() && self.history.last() != Some(&text) {
            self.history.push(text.clone());
            if self.history.len() > HISTORY {
                self.history.remove(0);
            }
        }
        self.chars.clear();
        self.cursor = 0;
        self.browsing = None;
        self.comp = None;
        text
    }

    pub fn history_prev(&mut self) {
        if self.history.is_empty() {
            return;
        }
        let at = match self.browsing {
            None => {
                self.draft = self.text();
                self.history.len() - 1
            }
            Some(i) => i.saturating_sub(1),
        };
        self.browsing = Some(at);
        let line = self.history[at].clone();
        self.set(&line);
    }

    pub fn history_next(&mut self) {
        let Some(i) = self.browsing else { return };
        if i + 1 < self.history.len() {
            self.browsing = Some(i + 1);
            let line = self.history[i + 1].clone();
            self.set(&line);
        } else {
            self.browsing = None;
            let draft = std::mem::take(&mut self.draft);
            self.set(&draft);
        }
    }

    /// Tab: complete the word before the cursor from `candidates` (nicks and channels); again for the next one.
    pub fn complete(&mut self, candidates: &[String]) {
        if self.comp.is_none() {
            let mut start = self.cursor;
            while start > 0 && self.chars[start - 1] != ' ' {
                start -= 1;
            }
            let prefix: String = self.chars[start..self.cursor].iter().collect();
            if prefix.is_empty() {
                return;
            }
            let lower = prefix.to_lowercase();
            let mut matches: Vec<String> = candidates.iter().filter(|c| c.to_lowercase().starts_with(&lower)).cloned().collect();
            matches.sort_by_key(|m| m.to_lowercase());
            matches.dedup();
            if matches.is_empty() {
                return;
            }
            self.comp = Some(Completion { start, prefix, matches, next: 0, len: self.cursor - start });
        }
        let Some(c) = self.comp.as_mut() else { return };
        let pick = c.matches[c.next % c.matches.len()].clone();
        c.next += 1;
        // a nick at the start of the line gets ": " after it, like people write when they answer someone
        let suffix = if c.start == 0 && !pick.starts_with(['#', '&', '/']) { ": " } else { " " };
        let word: Vec<char> = format!("{pick}{suffix}").chars().collect();
        let end = c.start + c.len;
        self.chars.splice(c.start..end, word.iter().copied());
        c.len = word.len();
        self.cursor = c.start + c.len;
        let _ = &c.prefix;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(s: &str) -> Input {
        let mut i = Input::default();
        i.insert_str(s);
        i
    }

    #[test]
    fn editing_moves_the_cursor_and_changes_text() {
        let mut i = typed("hello world");
        i.left();
        i.left();
        i.insert('X');
        assert_eq!(i.text(), "hello worXld");
        i.home();
        i.delete();
        assert_eq!(i.text(), "ello worXld");
        i.end();
        i.backspace();
        assert_eq!(i.text(), "ello worXl");
        i.kill_word();
        assert_eq!(i.text(), "ello ");
        i.kill_to_start();
        assert!(i.is_empty());
        let mut j = typed("abc def");
        j.home();
        j.right();
        j.kill_to_end();
        assert_eq!(j.text(), "a");
    }

    #[test]
    fn control_characters_and_line_breaks_do_not_get_in() {
        let mut i = Input::default();
        i.insert('\u{7}');
        i.insert_str("a\nb\tc");
        assert_eq!(i.text(), "a b c");
    }

    #[test]
    fn history_is_browsed_and_the_draft_comes_back() {
        let mut i = typed("one");
        assert_eq!(i.take(), "one");
        i.insert_str("two");
        i.take();
        i.insert_str("draft");
        i.history_prev();
        assert_eq!(i.text(), "two");
        i.history_prev();
        assert_eq!(i.text(), "one");
        i.history_prev();
        assert_eq!(i.text(), "one");
        i.history_next();
        i.history_next();
        assert_eq!(i.text(), "draft");
        // repeats and blanks are not remembered
        i.set("two");
        i.take();
        i.set("  ");
        i.take();
        i.history_prev();
        assert_eq!(i.text(), "two");
    }

    #[test]
    fn tab_completes_nicks_and_cycles() {
        let names: Vec<String> = ["alice", "Albert", "bob"].iter().map(|s| s.to_string()).collect();
        let mut i = typed("al");
        i.complete(&names);
        assert_eq!(i.text(), "Albert: ");
        i.complete(&names);
        assert_eq!(i.text(), "alice: ");
        i.complete(&names);
        assert_eq!(i.text(), "Albert: ");
        // after a typed character, completing starts afresh; mid-line there is no colon
        let mut j = typed("hi bo");
        j.complete(&names);
        assert_eq!(j.text(), "hi bob ");
        // nothing matches: nothing changes
        let mut k = typed("zz");
        k.complete(&names);
        assert_eq!(k.text(), "zz");
        // channels complete too
        let mut c = typed("/join #ru");
        c.complete(&["#rust".to_string()]);
        assert_eq!(c.text(), "/join #rust ");
    }
}
