//! What the user types: plain text to say, or a `/command`. Parsing only; `app.rs` carries the commands out.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSpec {
    pub host: String,
    pub port: u16,
    pub tls: bool,
    /// A SASL account to log in with (its password is asked for each time).
    pub sasl: Option<String>,
    /// Ask for a server password (PASS) each time.
    pub ask_pass: bool,
}

impl ServerSpec {
    pub fn new(host: &str, port: u16, tls: bool) -> ServerSpec {
        ServerSpec { host: host.to_owned(), port, tls, sasl: None, ask_pass: false }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Plain text for the current window.
    Say(String),
    Join(String, Option<String>),
    Part(Option<String>, Option<String>),
    Msg(String, String),
    Query(String, Option<String>),
    Me(String),
    Notice(String, String),
    Nick(String),
    Quit(Option<String>),
    Server(ServerSpec),
    Disconnect(Option<String>),
    Topic(Option<String>),
    Kick(String, Option<String>),
    Mode(String),
    Whois(String),
    Away(Option<String>),
    List(Option<String>),
    Names(Option<String>),
    Invite(String, Option<String>),
    /// Answer someone's latest message: nick and text.
    Reply(String, String),
    /// React to someone's latest message: nick and emoji.
    React(String, String),
    Unreact(String, String),
    Metadata(String),
    Profile(String),
    Highlight(String),
    Ignore(String),
    Unignore(String),
    Buddy(String),
    Bell(Option<String>),
    Raw(String),
    Close,
    Clear,
    Help,
    Window(usize),
    /// Something that cannot be run, with the reason.
    Bad(String),
}

/// Split off the first word.
fn word(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    match s.split_once(char::is_whitespace) {
        Some((w, rest)) => (w, rest.trim_start()),
        None => (s, ""),
    }
}

fn opt(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_owned())
}

/// A channel name gets its `#` if it was left off.
pub fn channel_name(s: &str) -> String {
    if s.starts_with(['#', '&', '+', '!']) {
        s.to_owned()
    } else {
        format!("#{s}")
    }
}

/// `host`, `host:port`, `host port`, with `+port` or `-tls` for TLS and `-plain` for no TLS (TLS is the default),
/// `-sasl <account>` to log in (the password is asked for) and `-pass` to ask for a server password.
fn server_spec(args: &str) -> Result<ServerSpec, String> {
    let mut host = String::new();
    let mut port: Option<u16> = None;
    let mut tls: Option<bool> = None;
    let mut sasl: Option<String> = None;
    let mut ask_pass = false;
    let mut words = args.split_whitespace();
    while let Some(a) = words.next() {
        match a {
            "-tls" | "-ssl" => tls = Some(true),
            "-plain" | "-notls" | "-nossl" => tls = Some(false),
            "-pass" | "-password" => ask_pass = true,
            "-sasl" => match words.next() {
                Some(acct) if !acct.starts_with('-') && !acct.contains(['\0', '\r', '\n', ' ']) => sasl = Some(acct.to_owned()),
                _ => return Err("-sasl needs the account name, e.g. /server irc.libera.chat -sasl myaccount".into()),
            },
            _ if host.is_empty() => {
                let (h, p) = match a.rsplit_once(':') {
                    Some((h, p)) if !h.is_empty() && !h.ends_with(':') && p.trim_start_matches('+').parse::<u16>().is_ok() => (h, Some(p)),
                    _ => (a, None),
                };
                host = h.to_owned();
                if let Some(p) = p {
                    if p.starts_with('+') {
                        tls = Some(true);
                    }
                    port = p.trim_start_matches('+').parse().ok();
                }
            }
            _ => {
                if a.starts_with('+') {
                    tls = Some(true);
                }
                match a.trim_start_matches('+').parse::<u16>() {
                    Ok(p) if p > 0 => port = Some(p),
                    _ => return Err(format!("\"{a}\" is not a port number.")),
                }
            }
        }
    }
    if host.is_empty() {
        return Err("Usage: /server <host>[:port] [-plain] [-sasl account] [-pass]   (TLS on port 6697 unless -plain)".into());
    }
    if host.contains(['/', '\\', '@']) {
        return Err(format!("\"{host}\" is not a host name."));
    }
    let tls = tls.unwrap_or(true);
    Ok(ServerSpec { host, port: port.unwrap_or(if tls { 6697 } else { 6667 }), tls, sasl, ask_pass })
}

pub fn parse(line: &str) -> Command {
    let line = line.trim_end();
    if let Some(rest) = line.strip_prefix("//") {
        return Command::Say(format!("/{rest}"));
    }
    let Some(body) = line.strip_prefix('/') else { return Command::Say(line.to_owned()) };
    let (cmd, args) = word(body);
    let args = args.trim();
    let need = |ok: bool, usage: &str| if ok { None } else { Some(Command::Bad(format!("Usage: {usage}"))) };
    let c = cmd.to_ascii_lowercase();
    match c.as_str() {
        "join" | "j" => {
            if let Some(b) = need(!args.is_empty(), "/join <#channel> [key]") {
                return b;
            }
            let (ch, key) = word(args);
            Command::Join(channel_name(ch), opt(key))
        }
        "part" | "leave" => {
            let (first, rest) = word(args);
            if first.starts_with(['#', '&', '+', '!']) {
                Command::Part(Some(first.to_owned()), opt(rest))
            } else {
                Command::Part(None, opt(args))
            }
        }
        "msg" | "privmsg" | "m" => {
            let (t, text) = word(args);
            if let Some(b) = need(!t.is_empty() && !text.is_empty(), "/msg <nick|#channel> <text>") {
                return b;
            }
            Command::Msg(t.to_owned(), text.to_owned())
        }
        "query" | "q" => {
            let (t, text) = word(args);
            if let Some(b) = need(!t.is_empty(), "/query <nick> [text]") {
                return b;
            }
            Command::Query(t.to_owned(), opt(text))
        }
        "me" | "action" => {
            if let Some(b) = need(!args.is_empty(), "/me <text>") {
                return b;
            }
            Command::Me(args.to_owned())
        }
        "notice" => {
            let (t, text) = word(args);
            if let Some(b) = need(!t.is_empty() && !text.is_empty(), "/notice <nick|#channel> <text>") {
                return b;
            }
            Command::Notice(t.to_owned(), text.to_owned())
        }
        "nick" => {
            if let Some(b) = need(!args.is_empty() && !args.contains(char::is_whitespace), "/nick <newnick>") {
                return b;
            }
            Command::Nick(args.to_owned())
        }
        "quit" | "exit" => Command::Quit(opt(args)),
        "server" | "connect" => match server_spec(args) {
            Ok(s) => Command::Server(s),
            Err(e) => Command::Bad(e),
        },
        "disconnect" => Command::Disconnect(opt(args)),
        "topic" | "t" => Command::Topic(opt(args)),
        "kick" => {
            let (n, why) = word(args);
            if let Some(b) = need(!n.is_empty(), "/kick <nick> [reason]") {
                return b;
            }
            Command::Kick(n.to_owned(), opt(why))
        }
        "mode" => Command::Mode(args.to_owned()),
        "whois" | "w" => {
            if let Some(b) = need(!args.is_empty(), "/whois <nick>") {
                return b;
            }
            Command::Whois(args.to_owned())
        }
        "away" => Command::Away(opt(args)),
        "back" => Command::Away(None),
        "list" => Command::List(opt(args)),
        "names" => Command::Names(opt(args)),
        "invite" => {
            let (n, ch) = word(args);
            if let Some(b) = need(!n.is_empty(), "/invite <nick> [#channel]") {
                return b;
            }
            Command::Invite(n.to_owned(), opt(ch))
        }
        "reply" | "react" | "unreact" => {
            let what = if c == "reply" { "text" } else { "emoji" };
            let Some((nick, rest)) = chimerairc_v3::ircv3::split_nick_text(args) else { return Command::Bad(format!("Usage: /{c} <nick> <{what}>   (it goes to that person's latest message in this window)")) };
            match c.as_str() {
                "reply" => Command::Reply(nick.to_owned(), rest.to_owned()),
                "react" => Command::React(nick.to_owned(), rest.to_owned()),
                _ => Command::Unreact(nick.to_owned(), rest.to_owned()),
            }
        }
        "metadata" | "meta" => Command::Metadata(args.to_owned()),
        "profile" => Command::Profile(args.to_owned()),
        "highlight" | "highlights" | "hl" => Command::Highlight(args.to_owned()),
        "ignore" | "ignores" => Command::Ignore(args.to_owned()),
        "unignore" => Command::Unignore(args.to_owned()),
        "buddy" | "buddies" | "notify" => Command::Buddy(args.to_owned()),
        "bell" => Command::Bell(opt(args)),
        "raw" | "quote" => {
            if let Some(b) = need(!args.is_empty(), "/raw <line>") {
                return b;
            }
            Command::Raw(args.to_owned())
        }
        "close" | "wc" => Command::Close,
        "clear" => Command::Clear,
        "help" | "?" => Command::Help,
        "win" | "window" | "w#" => match args.parse::<usize>() {
            Ok(n) if n >= 1 => Command::Window(n),
            _ => Command::Bad("Usage: /window <number>".into()),
        },
        "" => Command::Bad("Type /help for the commands.".into()),
        other => Command::Bad(format!("Unknown command /{other}. Type /help for the commands.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bad(line: &str) {
        assert!(matches!(parse(line), Command::Bad(_)), "{line}");
    }

    #[test]
    fn plain_text_is_said_and_double_slash_is_a_slash() {
        assert_eq!(parse("hello there"), Command::Say("hello there".into()));
        assert_eq!(parse("//shrug"), Command::Say("/shrug".into()));
        assert_eq!(parse("  not a command"), Command::Say("  not a command".into()));
    }

    #[test]
    fn channel_commands() {
        assert_eq!(parse("/join rust key"), Command::Join("#rust".into(), Some("key".into())));
        assert_eq!(parse("/j #a"), Command::Join("#a".into(), None));
        assert_eq!(parse("/part"), Command::Part(None, None));
        assert_eq!(parse("/part bye all"), Command::Part(None, Some("bye all".into())));
        assert_eq!(parse("/part #a see you"), Command::Part(Some("#a".into()), Some("see you".into())));
        assert_eq!(parse("/topic"), Command::Topic(None));
        assert_eq!(parse("/topic new topic"), Command::Topic(Some("new topic".into())));
        assert_eq!(parse("/kick bob spam"), Command::Kick("bob".into(), Some("spam".into())));
        assert_eq!(parse("/mode +o bob"), Command::Mode("+o bob".into()));
        bad("/join");
        bad("/kick");
    }

    #[test]
    fn messages() {
        assert_eq!(parse("/msg alice hi there"), Command::Msg("alice".into(), "hi there".into()));
        assert_eq!(parse("/query alice"), Command::Query("alice".into(), None));
        assert_eq!(parse("/query alice yo"), Command::Query("alice".into(), Some("yo".into())));
        assert_eq!(parse("/me waves"), Command::Me("waves".into()));
        assert_eq!(parse("/notice #a heads up"), Command::Notice("#a".into(), "heads up".into()));
        bad("/msg alice");
        bad("/me");
        bad("/nick two words");
    }

    #[test]
    fn servers_default_to_tls() {
        let s = |h: &str, p: u16, t: bool| Command::Server(ServerSpec::new(h, p, t));
        assert_eq!(parse("/server irc.libera.chat"), s("irc.libera.chat", 6697, true));
        assert_eq!(parse("/server irc.example.org:6667 -plain"), s("irc.example.org", 6667, false));
        assert_eq!(parse("/server irc.example.org 7000"), s("irc.example.org", 7000, true));
        assert_eq!(parse("/connect irc.example.org +6697"), s("irc.example.org", 6697, true));
        assert_eq!(parse("/server -plain irc.example.org"), s("irc.example.org", 6667, false));
        let login = |sasl: Option<&str>, pass: bool| Command::Server(ServerSpec { host: "irc.libera.chat".into(), port: 6697, tls: true, sasl: sasl.map(str::to_owned), ask_pass: pass });
        assert_eq!(parse("/server irc.libera.chat -sasl alice"), login(Some("alice"), false));
        assert_eq!(parse("/server -pass irc.libera.chat"), login(None, true));
        assert_eq!(parse("/server irc.libera.chat -sasl alice -pass"), login(Some("alice"), true));
        bad("/server irc.libera.chat -sasl");
        bad("/server irc.libera.chat -sasl -pass");
        bad("/server");
        bad("/server host notaport");
        bad("/server user@host");
    }

    #[test]
    fn other_commands() {
        assert_eq!(parse("/quit"), Command::Quit(None));
        assert_eq!(parse("/quit gone fishing"), Command::Quit(Some("gone fishing".into())));
        assert_eq!(parse("/away"), Command::Away(None));
        assert_eq!(parse("/back"), Command::Away(None));
        assert_eq!(parse("/win 3"), Command::Window(3));
        assert_eq!(parse("/raw PING x"), Command::Raw("PING x".into()));
        assert_eq!(parse("/CLOSE"), Command::Close);
        assert_eq!(parse("/highlight add -w bob"), Command::Highlight("add -w bob".into()));
        assert_eq!(parse("/hl"), Command::Highlight(String::new()));
        assert_eq!(parse("/highlights"), Command::Highlight(String::new()));
        assert_eq!(parse("/ignores"), Command::Ignore(String::new()));
        assert_eq!(parse("/ignore troll -notice"), Command::Ignore("troll -notice".into()));
        assert_eq!(parse("/unignore 2"), Command::Unignore("2".into()));
        assert_eq!(parse("/buddy add alice"), Command::Buddy("add alice".into()));
        assert_eq!(parse("/bell on"), Command::Bell(Some("on".into())));
        assert_eq!(parse("/reply bob good point"), Command::Reply("bob".into(), "good point".into()));
        assert_eq!(parse("/react bob 👍"), Command::React("bob".into(), "👍".into()));
        assert_eq!(parse("/unreact bob 👍"), Command::Unreact("bob".into(), "👍".into()));
        assert_eq!(parse("/metadata set status away"), Command::Metadata("set status away".into()));
        assert_eq!(parse("/meta list"), Command::Metadata("list".into()));
        assert_eq!(parse("/profile set pronouns they/them"), Command::Profile("set pronouns they/them".into()));
        bad("/reply bob");
        bad("/react");
        bad("/win");
        bad("/win 0");
        bad("/frobnicate");
        bad("/");
    }
}
