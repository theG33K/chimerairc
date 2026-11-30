//! The lists that commands change and keep: highlights, ignores and buddies, in `lists.ini` next to the settings.
//!
//! The lines are the same as in the Windows program's `settings.ini`, so they can be copied between the two:
//! `highlight=…`, `ignore=…` and `buddy=…`.

use chimerairc_lists::buddies::{self, Buddy};
use chimerairc_lists::highlight::Rule;
use chimerairc_lists::ignorelist::Entry;
use std::io;
use std::path::PathBuf;

const MAX_HIGHLIGHTS: usize = 200;
const MAX_IGNORES: usize = 500;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lists {
    pub highlights: Vec<Rule>,
    pub ignores: Vec<Entry>,
    pub buddies: Vec<Buddy>,
}

impl Lists {
    pub fn parse(text: &str) -> Lists {
        let mut l = Lists::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            match k.trim() {
                "highlight" if l.highlights.len() < MAX_HIGHLIGHTS => l.highlights.extend(Rule::from_setting(v)),
                "ignore" if l.ignores.len() < MAX_IGNORES => l.ignores.extend(Entry::from_setting(v)),
                "buddy" => {
                    if let Some(b) = Buddy::from_setting(v) {
                        let _ = buddies::add(&mut l.buddies, &b.nick, &b.group, &b.note);
                    }
                }
                _ => {}
            }
        }
        l
    }

    pub fn serialize(&self) -> String {
        let mut out = String::from("# ChimeraIRC lists: highlights, ignores and buddies. Changed by /highlight, /ignore and /buddy.\n");
        for r in &self.highlights {
            out.push_str(&format!("highlight={}\n", r.to_setting()));
        }
        for e in &self.ignores {
            out.push_str(&format!("ignore={}\n", e.to_setting()));
        }
        for b in &self.buddies {
            out.push_str(&format!("buddy={}\n", b.to_setting()));
        }
        out
    }

    pub fn path() -> Option<PathBuf> {
        crate::config::dir().map(|d| d.join("lists.ini"))
    }

    pub fn load() -> Lists {
        Lists::path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| Lists::parse(&t)).unwrap_or_default()
    }

    /// Write the file (through a temporary file, so a crash cannot leave half of it).
    pub fn save(&self) -> io::Result<()> {
        let path = Lists::path().ok_or_else(|| io::Error::other("no settings folder (HOME is not set)"))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("ini.tmp");
        std::fs::write(&tmp, self.serialize())?;
        std::fs::rename(&tmp, &path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimerairc_lists::highlight::parse_color;
    use chimerairc_lists::ignorelist;

    fn sample() -> Lists {
        let mut l = Lists::default();
        let mut r = Rule::new("rust|lang", parse_color("red").unwrap());
        r.regex = true;
        r.places = "#rust !#rust-ot".into();
        r.sound = "off".into();
        l.highlights.push(r);
        l.highlights.push(Rule::new("plain", parse_color("00FF00").unwrap()));
        let mut e = Entry::new("troll");
        e.rule.notices = false;
        e.notes = "noisy".into();
        ignorelist::add(&mut l.ignores, e);
        buddies::add(&mut l.buddies, "alice", "Work", "met on #rust").unwrap();
        l
    }

    #[test]
    fn the_lists_survive_a_round_trip() {
        let l = sample();
        assert_eq!(Lists::parse(&l.serialize()), l);
    }

    #[test]
    fn junk_and_comments_are_skipped() {
        let l = Lists::parse("# comment\nhighlight=nonsense\nignore=\nbuddy=bad nick\nfoo=bar\nbuddy=bob\tg\tn\nno equals sign\n");
        assert!(l.highlights.is_empty() && l.ignores.is_empty());
        assert_eq!(l.buddies.len(), 1);
        assert_eq!(l.buddies[0].nick, "bob");
    }

    #[test]
    fn the_windows_program_lines_are_understood() {
        let l = Lists::parse("highlight=w|C00000|bob\nignore=-\t\t\t*!*@evil.example\tspam\nbuddy=carol\tFriends\t\n");
        assert_eq!(l.highlights[0].word, "bob");
        assert!(l.highlights[0].whole_word);
        assert_eq!(l.ignores[0].rule.mask, "*!*@evil.example");
        assert_eq!(l.buddies[0].group, "Friends");
    }
}
