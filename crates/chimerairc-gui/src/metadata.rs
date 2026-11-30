//! IRCv3 metadata (`draft/metadata-2`): small pieces of information that go with a person, such as a display name or
//! a status line. Pure data and text, tested here; the program (`app/v3.rs`) puts it to use.

use std::collections::{BTreeMap, HashMap};

/// The keys ChimeraIRC asks to be told about, and lets the user set in their profile.
pub const PROFILE_KEYS: [(&str, &str); 5] = [
    ("display-name", "Display name"),
    ("status", "Status"),
    ("pronouns", "Pronouns"),
    ("url", "Web address"),
    ("avatar", "Picture (web address)"),
];

/// Keys whose changes are shown in the chat windows of the people they belong to.
pub const ANNOUNCED_KEYS: [&str; 2] = ["status", "display-name"];

/// Most people, keys per person and characters per value kept.
const PEOPLE: usize = 1000;
const KEYS_PER_PERSON: usize = 24;
const VALUE_CHARS: usize = 400;

/// What changed when a value was stored.
#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    pub old: Option<String>,
    pub new: Option<String>,
}

impl Change {
    pub fn is_change(&self) -> bool {
        self.old != self.new
    }
}

/// What we know about other people (lower-case nick) and ourselves (`*`).
#[derive(Default)]
pub struct Store {
    people: HashMap<String, BTreeMap<String, String>>,
}

impl Store {
    /// Store (or, with `None`, remove) one value; the old and new values come back.
    pub fn set(&mut self, target: &str, key: &str, value: Option<&str>) -> Change {
        let who = target.to_lowercase();
        let key = key.to_lowercase();
        if !self.people.contains_key(&who) && self.people.len() >= PEOPLE {
            if let Some(k) = self.people.keys().next().cloned() {
                self.people.remove(&k);
            }
        }
        let map = self.people.entry(who).or_default();
        let old = map.get(&key).cloned();
        match value {
            Some(v) => {
                if map.len() < KEYS_PER_PERSON || map.contains_key(&key) {
                    map.insert(key, v.chars().take(VALUE_CHARS).collect());
                }
            }
            None => {
                map.remove(&key);
            }
        }
        let new = value.map(|v| v.chars().take(VALUE_CHARS).collect());
        Change { old, new }
    }

    #[cfg(test)]
    pub fn get(&self, target: &str, key: &str) -> Option<&str> {
        self.people.get(&target.to_lowercase())?.get(&key.to_lowercase()).map(String::as_str)
    }

    /// Everything known about `target`, by key.
    pub fn all(&self, target: &str) -> Vec<(String, String)> {
        self.people.get(&target.to_lowercase()).map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default()
    }

}

/// A key is lower-case letters, digits and `_ . / -`, as the specification has it.
pub fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 64 && key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_./-".contains(c))
}

/// The line shown for a value.
pub fn value_line(target: &str, key: &str, value: Option<&str>) -> String {
    let who = if target == "*" { "You" } else { target };
    match value {
        Some(v) => format!("* {who}: {key} = {v}"),
        None => format!("* {who}: {key} is not set"),
    }
}

/// The line shown when somebody's announced value changed (`None` for a change not worth a line).
pub fn change_line(nick: &str, key: &str, change: &Change) -> Option<String> {
    if !change.is_change() {
        return None;
    }
    let what = match key {
        "status" => "status",
        "display-name" => "display name",
        _ => key,
    };
    Some(match &change.new {
        Some(v) => format!("* {nick} set their {what}: {v}"),
        None => format!("* {nick} cleared their {what}"),
    })
}

/// The usage text of `/metadata`.
pub const USAGE: &str = "/metadata set <key> [value]   /metadata get [nick] <key>...   /metadata list [nick]   /metadata show [nick]   /metadata clear   /metadata sub|unsub <key>...   /metadata subs   /metadata sync <nick|#channel>   (keys such as display-name, status, pronouns, url, avatar; set with no value removes a key)";

/// Turn what was typed after `/metadata` into the parameters of the `METADATA` command (`*` stands for ourselves).
pub fn parse_command(args: &str) -> Result<Vec<String>, String> {
    let words: Vec<&str> = args.split_whitespace().collect();
    let Some((sub, rest)) = words.split_first() else { return Err(USAGE.into()) };
    let key_ok = |k: &str| if valid_key(k) { Ok(k.to_owned()) } else { Err(format!("\"{k}\" is not a metadata key (lower-case letters, digits and _ . / - only).")) };
    match sub.to_ascii_lowercase().as_str() {
        "list" => Ok(vec![rest.first().copied().unwrap_or("*").into(), "LIST".into()]),
        "clear" => Ok(vec!["*".into(), "CLEAR".into()]),
        "subs" => Ok(vec!["*".into(), "SUBS".into()]),
        "get" => match rest {
            [] => Err("Usage: /metadata get [nick] <key>...".into()),
            [key] => Ok(vec!["*".into(), "GET".into(), key_ok(key)?]),
            [target, keys @ ..] => {
                let mut p = vec![(*target).to_owned(), "GET".to_owned()];
                for k in keys {
                    p.push(key_ok(k)?);
                }
                Ok(p)
            }
        },
        "set" => {
            let Some((key, value)) = rest.split_first() else { return Err("Usage: /metadata set <key> [value]".into()) };
            let mut p = vec!["*".into(), "SET".into(), key_ok(key)?];
            if !value.is_empty() {
                p.push(value.join(" "));
            }
            Ok(p)
        }
        "sub" | "unsub" => {
            if rest.is_empty() {
                return Err(format!("Usage: /metadata {} <key>...", sub.to_ascii_lowercase()));
            }
            let mut p = vec!["*".to_owned(), sub.to_ascii_uppercase()];
            for k in rest {
                p.push(key_ok(k)?);
            }
            Ok(p)
        }
        "sync" => match rest {
            [target] => Ok(vec![(*target).to_owned(), "SYNC".into()]),
            _ => Err("Usage: /metadata sync <nick|#channel>".into()),
        },
        _ => Err(USAGE.into()),
    }
}

/// The parameters that set (or, with an empty value, remove) one of our keys.
pub fn set_params(key: &str, value: &str) -> Vec<String> {
    let mut p = vec!["*".to_owned(), "SET".to_owned(), key.to_owned()];
    if !value.trim().is_empty() {
        p.push(value.trim().to_owned());
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_stored_changed_and_removed() {
        let mut s = Store::default();
        let c = s.set("Alice", "Status", Some("away"));
        assert_eq!(c, Change { old: None, new: Some("away".into()) });
        assert_eq!(s.get("alice", "status"), Some("away"));
        let c = s.set("ALICE", "status", Some("back"));
        assert_eq!(c, Change { old: Some("away".into()), new: Some("back".into()) });
        assert!(s.set("alice", "status", Some("back")).is_change() == false);
        let c = s.set("alice", "status", None);
        assert_eq!(c, Change { old: Some("back".into()), new: None });
        assert_eq!(s.get("alice", "status"), None);
        s.set("alice", "url", Some("https://x"));
        s.set("alice", "display-name", Some("Alice"));
        assert_eq!(s.all("alice"), vec![("display-name".to_string(), "Alice".to_string()), ("url".to_string(), "https://x".to_string())]);
        assert!(s.all("nobody").is_empty());
    }

    #[test]
    fn memory_is_bounded() {
        let mut s = Store::default();
        for i in 0..(KEYS_PER_PERSON + 10) {
            s.set("bob", &format!("k{i}"), Some("v"));
        }
        assert_eq!(s.all("bob").len(), KEYS_PER_PERSON);
        s.set("bob", "k0", Some("changed")); // an existing key can still change
        assert_eq!(s.get("bob", "k0"), Some("changed"));
        for i in 0..(PEOPLE + 10) {
            s.set(&format!("n{i}"), "k", Some("v"));
        }
        assert!(s.people.len() <= PEOPLE);
        s.set("carol", "k", Some(&"x".repeat(VALUE_CHARS + 50)));
        assert_eq!(s.get("carol", "k").map(|v| v.chars().count()), Some(VALUE_CHARS));
    }

    #[test]
    fn keys_follow_the_specification() {
        for ok in ["status", "display-name", "x.y_z/1", "avatar"] {
            assert!(valid_key(ok), "{ok}");
        }
        for bad in ["", "Status", "has space", "bad!key", "ünï", &"k".repeat(65)] {
            assert!(!valid_key(bad), "{bad}");
        }
    }

    #[test]
    fn lines_read_well() {
        assert_eq!(value_line("alice", "status", Some("away")), "* alice: status = away");
        assert_eq!(value_line("*", "url", None), "* You: url is not set");
        let set = Change { old: None, new: Some("out".into()) };
        assert_eq!(change_line("alice", "status", &set).unwrap(), "* alice set their status: out");
        let cleared = Change { old: Some("out".into()), new: None };
        assert_eq!(change_line("alice", "display-name", &cleared).unwrap(), "* alice cleared their display name");
        assert_eq!(change_line("alice", "status", &Change { old: Some("x".into()), new: Some("x".into()) }), None);
    }

    #[test]
    fn commands_become_metadata_parameters() {
        let p = |a: &str| parse_command(a).unwrap();
        assert_eq!(p("set status out for lunch"), ["*", "SET", "status", "out for lunch"]);
        assert_eq!(p("set status"), ["*", "SET", "status"]);
        assert_eq!(p("get url"), ["*", "GET", "url"]);
        assert_eq!(p("GET alice url status"), ["alice", "GET", "url", "status"]);
        assert_eq!(p("list"), ["*", "LIST"]);
        assert_eq!(p("list alice"), ["alice", "LIST"]);
        assert_eq!(p("clear"), ["*", "CLEAR"]);
        assert_eq!(p("subs"), ["*", "SUBS"]);
        assert_eq!(p("sub status url"), ["*", "SUB", "status", "url"]);
        assert_eq!(p("unsub status"), ["*", "UNSUB", "status"]);
        assert_eq!(p("sync #rust"), ["#rust", "SYNC"]);
        for bad in ["", "frobnicate", "set", "get", "set Bad!Key x", "sub", "sync", "get alice Bad Key"] {
            assert!(parse_command(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn profile_values_set_or_remove() {
        assert_eq!(set_params("status", "  busy "), ["*", "SET", "status", "busy"]);
        assert_eq!(set_params("status", "  "), ["*", "SET", "status"]);
    }
}
