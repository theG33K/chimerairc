//! The `/highlight`, `/ignore` and `/buddy` commands: they change a [`Lists`] and say what they did.

use crate::lists::Lists;
use chimerairc_lists::buddies;
use chimerairc_lists::highlight::{self, Rule};
use chimerairc_lists::ignorelist::{self, Entry};

/// What a command changed, so the program can tell the servers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Nothing,
    Highlights,
    Ignores,
    Buddies,
}

pub struct Done {
    pub lines: Vec<String>,
    pub change: Change,
}

fn done(lines: Vec<String>, change: Change) -> Result<Done, String> {
    Ok(Done { lines, change })
}

fn one(line: String, change: Change) -> Result<Done, String> {
    done(vec![line], change)
}

/// A 1-based list position typed by the user.
fn position(word: &str, len: usize) -> Result<usize, String> {
    match word.parse::<usize>() {
        Ok(n) if (1..=len).contains(&n) => Ok(n - 1),
        Ok(_) => Err(format!("There is no number {word} (the list has {len}).")),
        Err(_) => Err(format!("\"{word}\" is not a number from the list.")),
    }
}

const HIGHLIGHT_USAGE: &str = "Usage: /highlight [list]   /highlight add [-r regex] [-c case] [-w whole word] [-l whole line] [-color name|RRGGBB] [-in #a,#b|query] [-sound name|off] [--] <word>   /highlight del <number>";

pub fn highlight(lists: &mut Lists, args: &str) -> Result<Done, String> {
    let words: Vec<&str> = args.split_whitespace().collect();
    match words.split_first() {
        None | Some((&"list", _)) => {
            let mut out = vec![if lists.highlights.is_empty() { "No highlight rules. Add one with /highlight add <word>.".to_owned() } else { "Highlights:".to_owned() }];
            out.extend(lists.highlights.iter().enumerate().map(|(i, r)| format!("  {}. {}", i + 1, r.describe())));
            done(out, Change::Nothing)
        }
        Some((&"del" | &"rm" | &"remove", rest)) => {
            let [n] = rest else { return Err("Usage: /highlight del <number>".into()) };
            let i = position(n, lists.highlights.len())?;
            let r = lists.highlights.remove(i);
            one(format!("Removed highlight: {}", r.describe()), Change::Highlights)
        }
        Some((&"add", rest)) => {
            let mut r = Rule::new("", highlight::parse_color("orange").expect("a named colour"));
            let mut it = rest.iter().copied().peekable();
            while let Some(&flag) = it.peek() {
                if flag == "--" {
                    it.next();
                    break;
                }
                if !flag.starts_with('-') || flag.len() < 2 {
                    break;
                }
                it.next();
                let mut value = |what: &str| it.next().ok_or_else(|| format!("{flag} needs {what}."));
                match flag {
                    "-r" | "-regex" => r.regex = true,
                    "-c" | "-case" => r.case_sensitive = true,
                    "-w" | "-word" => r.whole_word = true,
                    "-l" | "-line" => r.whole_line = true,
                    "-color" | "-colour" => {
                        let c = value("a colour")?;
                        r.color = highlight::parse_color(c).ok_or_else(|| format!("\"{c}\" is not a colour (a name such as red, teal, gold, or RRGGBB)."))?;
                    }
                    "-in" => r.places = value("channels")?.replace(',', " "),
                    "-sound" => r.sound = value("a sound name or off")?.to_owned(),
                    _ => return Err(format!("Unknown option {flag}. {HIGHLIGHT_USAGE}")),
                }
            }
            r.word = it.collect::<Vec<_>>().join(" ");
            if r.word.is_empty() {
                return Err(HIGHLIGHT_USAGE.into());
            }
            if r.regex {
                highlight::compile(&r.word, r.case_sensitive).map_err(|e| format!("That regular expression does not work: {e}"))?;
            }
            if lists.highlights.contains(&r) {
                return Err("That highlight is already in the list.".into());
            }
            if lists.highlights.len() >= 200 {
                return Err("The highlight list is full (200).".into());
            }
            let text = format!("Added highlight {}: {}", lists.highlights.len() + 1, r.describe());
            lists.highlights.push(r);
            one(text, Change::Highlights)
        }
        Some(_) => Err(HIGHLIGHT_USAGE.into()),
    }
}

const IGNORE_USAGE: &str = "Usage: /ignore [list]   /ignore [add] <nick|mask> [-msg] [-notice] [-ctcp] [-net host] [-in #a,#b]   /ignore del <number|mask>   /ignore on|off <number>   /unignore <number|mask>";

pub fn ignore(lists: &mut Lists, args: &str) -> Result<Done, String> {
    let words: Vec<&str> = args.split_whitespace().collect();
    match words.split_first() {
        None | Some((&"list", _)) => {
            let mut out = vec![if lists.ignores.is_empty() { "The ignore list is empty. /ignore <nick> adds someone.".to_owned() } else { "Ignoring:".to_owned() }];
            out.extend(lists.ignores.iter().enumerate().map(|(i, e)| format!("  {}. {}", i + 1, e.describe())));
            done(out, Change::Nothing)
        }
        Some((&"del" | &"rm" | &"remove", rest)) => unignore(lists, &rest.join(" ")),
        Some((&"on" | &"off", rest)) if rest.len() == 1 => {
            let i = position(rest[0], lists.ignores.len())?;
            lists.ignores[i].enabled = words[0] == "on";
            one(format!("{}. {}", i + 1, lists.ignores[i].describe()), Change::Ignores)
        }
        Some((&"add", rest)) => add_ignore(lists, rest),
        Some(_) => add_ignore(lists, &words),
    }
}

pub fn unignore(lists: &mut Lists, what: &str) -> Result<Done, String> {
    let what = what.trim();
    if what.is_empty() {
        return Err("Usage: /unignore <number|mask>".into());
    }
    if let Ok(n) = what.parse::<usize>() {
        let i = position(&n.to_string(), lists.ignores.len())?;
        let e = lists.ignores.remove(i);
        return one(format!("No longer ignoring {}", e.rule.mask), Change::Ignores);
    }
    match ignorelist::remove(&mut lists.ignores, what) {
        0 => Err(format!("\"{what}\" is not on the ignore list.")),
        n => one(format!("No longer ignoring {what} ({n} {})", if n == 1 { "entry" } else { "entries" }), Change::Ignores),
    }
}

fn add_ignore(lists: &mut Lists, words: &[&str]) -> Result<Done, String> {
    let (mut msg, mut notice, mut ctcp) = (false, false, false);
    let mut mask: Option<&str> = None;
    let mut network = None;
    let mut channels: Vec<String> = Vec::new();
    let mut it = words.iter().copied();
    while let Some(w) = it.next() {
        match w {
            "-msg" | "-m" => msg = true,
            "-notice" | "-n" => notice = true,
            "-ctcp" | "-c" => ctcp = true,
            "-net" => network = Some(it.next().ok_or("-net needs a server name.")?.to_owned()),
            "-in" => channels = it.next().ok_or("-in needs channels.")?.split(',').filter(|c| !c.is_empty()).map(crate::command::channel_name).collect(),
            _ if w.starts_with('-') && w.len() > 1 => return Err(format!("Unknown option {w}. {IGNORE_USAGE}")),
            _ if mask.is_none() => mask = Some(w),
            _ => return Err(format!("Only one nick or mask at a time. {IGNORE_USAGE}")),
        }
    }
    let mask = mask.ok_or(IGNORE_USAGE)?;
    if !(msg || notice || ctcp) {
        (msg, notice, ctcp) = (true, true, true); // no kind named: all of them
    }
    if lists.ignores.len() >= 500 {
        return Err("The ignore list is full (500).".into());
    }
    let mut e = Entry::new(mask);
    e.rule.messages = msg;
    e.rule.notices = notice;
    e.rule.ctcp = ctcp;
    e.rule.network = network;
    e.rule.channels = channels;
    let text = format!("Ignoring {}", e.describe().trim_start_matches("[x] "));
    if ignorelist::add(&mut lists.ignores, e) {
        one(text, Change::Ignores)
    } else {
        Err(format!("{mask} is already ignored there."))
    }
}

const BUDDY_USAGE: &str = "Usage: /buddy [list]   /buddy add <nick> [group] [note]   /buddy del <nick>";

/// `online(nick)` gives the servers where that buddy is online.
pub fn buddy(lists: &mut Lists, args: &str, online: &dyn Fn(&str) -> Vec<String>) -> Result<Done, String> {
    let words: Vec<&str> = args.split_whitespace().collect();
    match words.split_first() {
        None | Some((&"list", _)) => {
            let mut out = vec![if lists.buddies.is_empty() { "No buddies. /buddy add <nick> adds one.".to_owned() } else { "Buddies:".to_owned() }];
            for b in &lists.buddies {
                let on = online(&b.nick);
                let state = if on.is_empty() { "offline".to_owned() } else { format!("online on {}", on.join(", ")) };
                let group = if b.group.is_empty() { String::new() } else { format!(" [{}]", b.group) };
                let note = if b.note.is_empty() { String::new() } else { format!(" \u{2014} {}", b.note) };
                out.push(format!("  {}{group}: {state}{note}", b.nick));
            }
            done(out, Change::Nothing)
        }
        Some((&"del" | &"rm" | &"remove", rest)) => {
            let [nick] = rest else { return Err("Usage: /buddy del <nick>".into()) };
            if buddies::remove(&mut lists.buddies, nick) {
                one(format!("{nick} is no longer a buddy."), Change::Buddies)
            } else {
                Err(format!("{nick} is not a buddy."))
            }
        }
        Some((&"add", rest)) => add_buddy(lists, rest),
        Some(_) => add_buddy(lists, &words),
    }
}

fn add_buddy(lists: &mut Lists, words: &[&str]) -> Result<Done, String> {
    let Some((nick, rest)) = words.split_first() else { return Err(BUDDY_USAGE.into()) };
    let (group, note) = match rest.split_first() {
        Some((g, n)) => (*g, n.join(" ")),
        None => ("", String::new()),
    };
    buddies::add(&mut lists.buddies, nick, group, &note).map_err(|e| format!("{nick}: {}.", e.text()))?;
    one(format!("{nick} is now a buddy; you will be told when they come online."), Change::Buddies)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nobody(_: &str) -> Vec<String> {
        Vec::new()
    }

    #[test]
    fn highlights_are_added_listed_and_removed() {
        let mut l = Lists::default();
        let d = highlight(&mut l, "add -w -c -color teal -in #rust,#linux --  hello world").unwrap();
        assert_eq!(d.change, Change::Highlights);
        let r = &l.highlights[0];
        assert_eq!(r.word, "hello world");
        assert!(r.whole_word && r.case_sensitive && !r.regex);
        assert_eq!(r.places, "#rust #linux");
        highlight(&mut l, "add -r -l ^deploy\\b").unwrap();
        assert!(l.highlights[1].regex && l.highlights[1].whole_line);
        let lines = highlight(&mut l, "list").unwrap().lines;
        assert_eq!(lines.len(), 3);
        assert!(lines[1].starts_with("  1. hello world") && lines[2].starts_with("  2. ^deploy"));
        assert_eq!(highlight(&mut l, "del 1").unwrap().change, Change::Highlights);
        assert_eq!(l.highlights.len(), 1);
        assert!(highlight(&mut Lists::default(), "").unwrap().lines[0].contains("No highlight rules"));
    }

    #[test]
    fn bad_highlights_are_refused_with_a_reason() {
        let mut l = Lists::default();
        for (args, why) in [
            ("add", "Usage"),
            ("add -r (unclosed", "regular expression"),
            ("add -color nope word", "not a colour"),
            ("add -color", "needs a colour"),
            ("add -x word", "Unknown option"),
            ("del 1", "no number 1"),
            ("del x", "not a number"),
            ("frob", "Usage"),
        ] {
            let e = highlight(&mut l, args).err().unwrap_or_else(|| panic!("{args} should fail"));
            assert!(e.contains(why), "{args}: {e}");
        }
        highlight(&mut l, "add word").unwrap();
        assert!(highlight(&mut l, "add word").err().unwrap().contains("already"));
        assert_eq!(l.highlights.len(), 1);
    }

    #[test]
    fn people_are_ignored_by_nick_or_mask_and_scoped() {
        let mut l = Lists::default();
        assert_eq!(ignore(&mut l, "troll").unwrap().change, Change::Ignores);
        let r = &l.ignores[0].rule;
        assert!(r.messages && r.notices && r.ctcp, "all kinds when none is named");
        ignore(&mut l, "add *!*@evil.example -notice -ctcp -net irc.example.net -in #a,b").unwrap();
        let r = &l.ignores[1].rule;
        assert_eq!((r.messages, r.notices, r.ctcp), (false, true, true));
        assert_eq!(r.network.as_deref(), Some("irc.example.net"));
        assert_eq!(r.channels, ["#a", "#b"]);
        assert_eq!(chimerairc_lists::ignorelist::rules(&l.ignores).len(), 2);
        assert!(ignore(&mut l, "troll").err().unwrap().contains("already"));
        // switching one off takes it out of the rules the servers get
        ignore(&mut l, "off 1").unwrap();
        assert_eq!(chimerairc_lists::ignorelist::rules(&l.ignores).len(), 1);
        ignore(&mut l, "on 1").unwrap();
        assert_eq!(chimerairc_lists::ignorelist::rules(&l.ignores).len(), 2);
        let listing = ignore(&mut l, "").unwrap().lines;
        assert_eq!(listing.len(), 3);
        assert!(listing[1].contains("troll"));
        unignore(&mut l, "2").unwrap();
        unignore(&mut l, "troll").unwrap();
        assert!(l.ignores.is_empty());
    }

    #[test]
    fn bad_ignores_are_refused() {
        let mut l = Lists::default();
        for (args, why) in [("add", "Usage"), ("-net", "needs"), ("a b", "one nick"), ("-zzz bob", "Unknown option"), ("del 3", "no number 3"), ("on x", "not a number")] {
            let e = ignore(&mut l, args).err().unwrap_or_else(|| panic!("{args} should fail"));
            assert!(e.contains(why), "{args}: {e}");
        }
        assert!(unignore(&mut l, "nobody").err().unwrap().contains("not on the ignore list"));
        assert!(unignore(&mut l, "").err().unwrap().contains("Usage"));
    }

    #[test]
    fn buddies_are_added_listed_with_their_state_and_removed() {
        let mut l = Lists::default();
        assert_eq!(buddy(&mut l, "add alice Work met on #rust", &nobody).unwrap().change, Change::Buddies);
        buddy(&mut l, "bob", &nobody).unwrap();
        assert_eq!((l.buddies[0].group.as_str(), l.buddies[0].note.as_str()), ("Work", "met on #rust"));
        let online = |n: &str| if n == "alice" { vec!["irc.test".to_owned()] } else { vec![] };
        let lines = buddy(&mut l, "", &online).unwrap().lines;
        assert_eq!(lines[1], "  alice [Work]: online on irc.test \u{2014} met on #rust");
        assert_eq!(lines[2], "  bob: offline");
        assert!(buddy(&mut l, "add alice", &nobody).err().unwrap().contains("already"));
        assert!(buddy(&mut l, "add bad,nick", &nobody).err().unwrap().contains("valid"));
        assert_eq!(buddy(&mut l, "del bob", &nobody).unwrap().change, Change::Buddies);
        assert!(buddy(&mut l, "del bob", &nobody).err().unwrap().contains("not a buddy"));
        assert!(buddy(&mut l, "add", &nobody).err().unwrap().contains("Usage"));
    }
}
