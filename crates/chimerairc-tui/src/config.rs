//! Settings, read from `~/.config/chimerairc/tui.ini` (or `$XDG_CONFIG_HOME/chimerairc/tui.ini`).
//!
//! ```text
//! bell=1
//! nick=howard
//! user=howard
//! realname=Howard
//! quit_msg=See ya
//! connect=irc.libera.chat 6697 tls #rust,#linux sasl=myaccount
//! connect=irc.example.org 6667 plain
//! ```
//!
//! Each `connect=` line is a network to connect to at start: host, port, `tls` or `plain`, and then in any order the
//! channels to join, `sasl=account` to log in and `askpass` to ask for a server password. Passwords are never kept
//! anywhere: they are asked for each time you connect.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connect {
    pub host: String,
    pub port: u16,
    pub tls: bool,
    pub join: Vec<String>,
    /// A SASL account (the password is asked for at each connection and never kept).
    pub sasl: Option<String>,
    /// Ask for a server password at each connection.
    pub ask_pass: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub nick: String,
    pub user: String,
    pub realname: String,
    pub quit_msg: String,
    /// Ring the terminal bell when a highlight, a private message or our nick turns up (`/bell on|off` to change it).
    pub bell: bool,
    pub connects: Vec<Connect>,
}

/// A nickname from the login name: letters and digits only, not starting with a digit.
fn default_nick() -> String {
    let user = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
    let mut n: String = user.chars().filter(|c| c.is_ascii_alphanumeric()).take(16).collect();
    if n.is_empty() || n.starts_with(|c: char| c.is_ascii_digit()) {
        n = format!("chimera{n}");
    }
    n
}

impl Default for Settings {
    fn default() -> Settings {
        let nick = default_nick();
        Settings { user: nick.clone(), nick, realname: "ChimeraIRC".into(), quit_msg: "ChimeraIRC".into(), bell: false, connects: Vec::new() }
    }
}

impl Settings {
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        let mut user_set = false;
        for line in text.lines() {
            let line = line.trim();
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match k.trim() {
                "nick" if valid_word(v) => {
                    s.nick = v.to_owned();
                    if !user_set {
                        s.user = v.to_owned();
                    }
                }
                "user" if valid_word(v) => {
                    s.user = v.to_owned();
                    user_set = true;
                }
                "realname" if !v.is_empty() => s.realname = v.to_owned(),
                "quit_msg" => s.quit_msg = v.to_owned(),
                "bell" => s.bell = matches!(v, "1" | "on" | "yes" | "true"),
                "connect" => s.connects.extend(parse_connect(v)),
                _ => {}
            }
        }
        s
    }

    pub fn path() -> Option<PathBuf> {
        dir().map(|d| d.join("tui.ini"))
    }

    pub fn load() -> Settings {
        Settings::path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| Settings::parse(&t)).unwrap_or_default()
    }
}

/// The folder of the settings: `$XDG_CONFIG_HOME/chimerairc`, else `~/.config/chimerairc` (`%AppData%` on Windows).
pub fn dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))?;
    Some(base.join("chimerairc"))
}

fn valid_word(v: &str) -> bool {
    !v.is_empty() && !v.contains(char::is_whitespace) && v.len() <= 64
}

fn parse_connect(v: &str) -> Option<Connect> {
    let mut it = v.split_whitespace();
    let host = it.next()?.to_owned();
    let port: u16 = it.next()?.parse().ok().filter(|p| *p > 0)?;
    let tls = match it.next()? {
        "tls" => true,
        "plain" => false,
        _ => return None,
    };
    let (mut join, mut sasl, mut ask_pass) = (Vec::new(), None, false);
    for word in it {
        if let Some(acct) = word.strip_prefix("sasl=") {
            sasl = Some(acct.to_owned()).filter(|a| !a.is_empty());
        } else if word == "askpass" {
            ask_pass = true;
        } else {
            join = word.split(',').filter(|c| !c.is_empty()).map(crate::command::channel_name).collect();
        }
    }
    Some(Connect { host, port, tls, join, sasl, ask_pass })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_read_and_junk_is_ignored() {
        let s = Settings::parse(
            "# comment\nnick=howard\nrealname=Howard D\nquit_msg=Bye now\nconnect=irc.libera.chat 6697 tls #rust,linux sasl=alice\nconnect=broken\nconnect=h 6667 plain askpass\nnick=two words\n",
        );
        assert_eq!(s.nick, "howard");
        assert_eq!(s.user, "howard", "the user name follows the nick until it is set");
        assert_eq!(s.realname, "Howard D");
        assert_eq!(s.quit_msg, "Bye now");
        assert_eq!(s.connects.len(), 2);
        assert_eq!(s.connects[0], Connect { host: "irc.libera.chat".into(), port: 6697, tls: true, join: vec!["#rust".into(), "#linux".into()], sasl: Some("alice".into()), ask_pass: false });
        assert_eq!(s.connects[1], Connect { host: "h".into(), port: 6667, tls: false, join: vec![], sasl: None, ask_pass: true });
    }

    #[test]
    fn user_can_differ_from_nick() {
        let s = Settings::parse("user=ident\nnick=howard\n");
        assert_eq!((s.nick.as_str(), s.user.as_str()), ("howard", "ident"));
    }

    #[test]
    fn defaults_are_usable() {
        let s = Settings::parse("");
        assert!(!s.nick.is_empty() && !s.nick.starts_with(|c: char| c.is_ascii_digit()));
        assert!(s.connects.is_empty());
    }
}
