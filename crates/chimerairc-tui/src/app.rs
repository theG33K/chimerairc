//! The state of the program and what happens to it: keys in, network events in, lines and messages out.
//! Nothing in here touches the terminal or the network, so the tests can drive all of it.

use crate::command::{self, Command, ServerSpec};
use crate::config::Settings;
use crate::input::Input;
use crate::listcmd::{self, Change};
use crate::lists::Lists;
use crate::{clock, text};
use chimerairc_core::reconnect::{self, Backoff};
use chimerairc_core::{ChatKind, Event, IgnoreRule};
use chimerairc_lists::buddies;
use chimerairc_lists::highlight::{self, Marks, Place};
use chimerairc_lists::ignorelist;
use chimerairc_proto::{format, Message, Source};
use std::collections::{HashSet, VecDeque};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

pub type NetId = u32;

/// Lines kept per window.
const SCROLLBACK: usize = 5000;
/// Longest piece of text sent in one message (the server's limit is about 512 bytes for the whole line).
const MAX_TEXT: usize = 380;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Status,
    Channel,
    Query,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineKind {
    Chat,
    Action,
    Notice,
    Info,
    Error,
    Join,
    Part,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub time: String,
    pub kind: LineKind,
    pub nick: String,
    pub text: String,
    /// Says our nick (or is a private message): drawn so that it stands out.
    pub mention: bool,
    /// Written by us.
    pub mine: bool,
    /// The text with its formatting and highlights (empty: use `text`).
    pub spans: Vec<format::Span>,
    /// The colour of the whole line, from a whole-line highlight.
    pub color: Option<format::Rgb>,
    /// A highlight rule matched (it colours the line itself, so the line is not drawn as a plain mention).
    pub hit: bool,
}

impl Line {
    pub fn new(time: String, kind: LineKind, nick: String, text: String, mention: bool, mine: bool) -> Line {
        Line { time, kind, nick, text, mention, mine, spans: Vec::new(), color: None, hit: false }
    }
}

/// A message's text ready to show: formatting parsed, highlights found.
struct Styled {
    plain: String,
    spans: Vec<format::Span>,
    color: Option<format::Rgb>,
    /// A highlight rule matched.
    hit: bool,
    /// The sound named by the rule (`off` silences the bell).
    sound: String,
}

pub struct Buffer {
    pub net: NetId,
    pub kind: Kind,
    pub name: String,
    pub lines: Vec<Line>,
    pub unread: u32,
    pub mention: bool,
    pub topic: Option<String>,
    /// `(rank symbol or "", nick)`, best rank first.
    pub members: Vec<(String, String)>,
    pub joined: bool,
    /// Rows scrolled up from the newest line.
    pub scroll: usize,
    /// Channel mode letters that are set (flags only, no lists or ranks).
    pub modes: String,
    /// How far the nick list is scrolled down.
    pub nick_scroll: usize,
}

impl Buffer {
    fn new(net: NetId, kind: Kind, name: &str) -> Buffer {
        Buffer { net, kind, name: name.to_owned(), lines: Vec::new(), unread: 0, mention: false, topic: None, members: Vec::new(), joined: false, scroll: 0, modes: String::new(), nick_scroll: 0 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NetState {
    Idle,
    Connecting,
    Online,
    Offline,
    /// Lost, and waiting to try again.
    Reconnecting,
}

pub struct Net {
    pub id: NetId,
    pub host: String,
    pub port: u16,
    pub tls: bool,
    pub nick: String,
    pub state: NetState,
    /// The server sends our own messages back to us (`echo-message`), so we do not show them ourselves.
    pub echo: bool,
    /// Channels to join once registered.
    pub join: Vec<String>,
    /// Buddies known to be online here (lower case).
    pub online: HashSet<String>,
    /// The user asked to disconnect: never reconnect on our own.
    want_quit: bool,
    /// The connection has been registered at least once (a server that never worked is not retried).
    ever_registered: bool,
    /// Waiting for a retry, or trying one.
    retrying: bool,
    /// Bumped whenever the user connects or disconnects, so a timer that is already running is ignored.
    retry_gen: u32,
    backoff: Backoff,
    /// What was used to connect, kept in memory only so that a reconnect needs no questions.
    last: Option<Last>,
    /// Channels to join again after a reconnect.
    rejoin: Vec<String>,
}

/// How the connection was made, for the next one.
#[derive(Clone)]
struct Last {
    host: String,
    port: u16,
    tls: bool,
    nick: String,
    user: String,
    realname: String,
    sasl: Option<(String, Secret)>,
    password: Option<Secret>,
}

/// A password. It prints as `***`, so it cannot get into a log or a test failure by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

/// One thing to ask the user before a connection is made.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// The connection is not encrypted: send the password anyway?
    ConfirmPlain,
    /// The password of this SASL account.
    SaslPass(String),
    ServerPass,
}

/// A connection waiting for its answers.
struct Pending {
    net: NetId,
    spec: ServerSpec,
    steps: VecDeque<Step>,
    sasl_pass: Option<String>,
    server_pass: Option<String>,
}

/// The question being asked on the input line.
struct Prompt {
    pending: Pending,
    text: String,
}

/// What the program has to do in the world outside, in the order it was asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Connect { net: NetId, host: String, port: u16, tls: bool, nick: String, user: String, realname: String, ignores: Vec<IgnoreRule>, watch: Vec<String>, sasl: Option<(String, Secret)>, password: Option<Secret> },
    Send(NetId, Message),
    /// New ignore rules for every live connection.
    SetIgnores(Vec<IgnoreRule>),
    /// The nicks to watch on every live connection.
    Watch(Vec<String>),
    /// Write the lists to their file.
    SaveLists(Lists),
    /// Call `App::on_retry(net, generation)` after `delay`.
    Retry { net: NetId, generation: u32, delay: std::time::Duration },
    /// Ring the terminal bell.
    Bell,
    Quit(NetId, Option<String>),
    Exit,
}

pub struct App {
    pub nets: Vec<Net>,
    pub bufs: Vec<Buffer>,
    pub active: usize,
    pub input: Input,
    pub show_nicks: bool,
    pub show_buffers: bool,
    pub settings: Settings,
    pub lists: Lists,
    /// The question on the input line (a password, or whether to send it unencrypted), if any.
    prompt: Option<Prompt>,
    /// Connections that still have to ask their questions.
    waiting: VecDeque<Pending>,
    /// Rows of the chat area at the last draw (the size of a page).
    pub page: usize,
    out: Vec<Out>,
    next_net: NetId,
}

pub fn is_channel(name: &str) -> bool {
    name.starts_with(['#', '&', '+', '!'])
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Does `text` mention `nick` as a word?
fn mentions(text: &str, nick: &str) -> bool {
    if nick.is_empty() {
        return false;
    }
    let (t, n) = (text.to_lowercase(), nick.to_lowercase());
    let word = |c: char| c.is_alphanumeric() || "[]\\`_^{|}-".contains(c);
    t.match_indices(&n).any(|(i, m)| {
        let before = t[..i].chars().next_back().is_none_or(|c| !word(c));
        let after = t[i + m.len()..].chars().next().is_none_or(|c| !word(c));
        before && after
    })
}

pub const HELP: &[&str] = &[
    "Commands: /server host[:port] [-plain] [-sasl account] [-pass]  /join #chan  /part  /msg nick text  /query nick  /me text  /nick new",
    "          /topic [text]  /kick nick  /mode ...  /whois nick  /away [why]  /list  /names  /invite nick",
    "          /raw line  /close  /clear  /window n  /disconnect  /quit [message]",
    "Lists:    /highlight [add|del]  /ignore [nick|mask]  /unignore  /buddy [add|del]  /bell [on|off]   (each shows its own usage)",
    "Keys: Tab complete   PgUp/PgDn scroll   Ctrl-P/Ctrl-N or Alt-Left/Alt-Right switch window   Alt-1..9 window n",
    "      F2 window list   F3 nick list   F11/F12 scroll the nick list   Ctrl-Q quit   Up/Down history   Ctrl-W/U/K delete word/before/after",
];

impl App {
    pub fn new(settings: Settings, lists: Lists) -> App {
        let mut app = App {
            nets: Vec::new(),
            bufs: vec![Buffer::new(0, Kind::Status, "chimerairc")],
            active: 0,
            input: Input::default(),
            show_nicks: true,
            show_buffers: true,
            settings,
            lists,
            prompt: None,
            waiting: VecDeque::new(),
            page: 10,
            out: Vec::new(),
            next_net: 1,
        };
        app.line(0, LineKind::Info, concat!("ChimeraIRC ", env!("CARGO_PKG_VERSION"), " (terminal). Type /help for the commands, /server <host> to connect."));
        app
    }

    pub fn take_out(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.out)
    }

    // ---- lookups ---------------------------------------------------------------------------------------------

    pub fn net(&self, id: NetId) -> Option<&Net> {
        self.nets.iter().find(|n| n.id == id)
    }

    fn net_mut(&mut self, id: NetId) -> Option<&mut Net> {
        self.nets.iter_mut().find(|n| n.id == id)
    }

    pub fn active_buf(&self) -> &Buffer {
        &self.bufs[self.active]
    }

    fn find(&self, net: NetId, name: &str) -> Option<usize> {
        self.bufs.iter().position(|b| b.net == net && b.kind != Kind::Status && same(&b.name, name))
    }

    fn status_of(&self, net: NetId) -> usize {
        self.bufs.iter().position(|b| b.net == net && b.kind == Kind::Status).unwrap_or(0)
    }

    /// The window for `name` on `net`, made (after the last window of that network) if it does not exist yet.
    fn ensure(&mut self, net: NetId, kind: Kind, name: &str) -> usize {
        if let Some(i) = self.find(net, name) {
            return i;
        }
        let at = self.bufs.iter().rposition(|b| b.net == net).map_or(self.bufs.len(), |i| i + 1);
        self.bufs.insert(at, Buffer::new(net, kind, name));
        if self.active >= at {
            self.active += 1;
        }
        at
    }

    pub fn select(&mut self, idx: usize) {
        if idx < self.bufs.len() {
            self.active = idx;
            let b = &mut self.bufs[idx];
            b.unread = 0;
            b.mention = false;
            b.scroll = 0;
        }
    }

    fn select_offset(&mut self, delta: isize) {
        let n = self.bufs.len() as isize;
        self.select((self.active as isize + delta).rem_euclid(n) as usize);
    }

    // ---- lines -----------------------------------------------------------------------------------------------

    fn push(&mut self, idx: usize, line: Line) {
        let active = idx == self.active;
        let b = &mut self.bufs[idx];
        let counts = matches!(line.kind, LineKind::Chat | LineKind::Action | LineKind::Notice) && !line.mine;
        if !active && counts {
            b.unread += 1;
            b.mention |= line.mention;
        }
        b.lines.push(line);
        if b.lines.len() > SCROLLBACK {
            b.lines.drain(..b.lines.len() - SCROLLBACK + SCROLLBACK / 10);
        }
        if b.scroll > 0 {
            b.scroll += 1; // keep what is being read where it is
        }
    }

    fn line(&mut self, idx: usize, kind: LineKind, text: &str) {
        self.push(idx, Line::new(clock::now_hhmm(), kind, String::new(), format::strip(text), false, false));
    }

    fn status_line(&mut self, net: NetId, kind: LineKind, text: &str) {
        let i = self.status_of(net);
        self.line(i, kind, text);
    }

    fn here(&mut self, kind: LineKind, text: &str) {
        let i = self.active;
        self.line(i, kind, text);
    }

    // ---- network -----------------------------------------------------------------------------------------------

    /// Connect to `spec`; the active window's network is used again if it is not connected. A login or a server
    /// password is asked for first (on the input line, hidden, and never kept).
    pub fn connect(&mut self, spec: ServerSpec, join: Vec<String>) {
        let id = self.prepare(&spec, join);
        let mut steps = VecDeque::new();
        if (spec.sasl.is_some() || spec.ask_pass) && !spec.tls {
            steps.push_back(Step::ConfirmPlain);
        }
        if let Some(account) = &spec.sasl {
            steps.push_back(Step::SaslPass(account.clone()));
        }
        if spec.ask_pass {
            steps.push_back(Step::ServerPass);
        }
        let pending = Pending { net: id, spec, steps, sasl_pass: None, server_pass: None };
        if pending.steps.is_empty() {
            self.finish_connect(pending);
        } else {
            self.waiting.push_back(pending);
            self.next_prompt();
        }
    }

    /// The window and settings of a connection that is about to be made.
    fn prepare(&mut self, spec: &ServerSpec, join: Vec<String>) -> NetId {
        let reuse = self
            .bufs
            .get(self.active)
            .map(|b| b.net)
            .filter(|id| matches!(self.net(*id).map(|n| n.state), Some(NetState::Idle | NetState::Offline | NetState::Reconnecting)));
        let id = match reuse {
            Some(id) => id,
            None => {
                let id = self.next_net;
                self.next_net += 1;
                self.nets.push(Net { id, host: String::new(), port: 0, tls: true, nick: self.settings.nick.clone(), state: NetState::Idle, echo: false, join: Vec::new(), online: HashSet::new(), want_quit: false, ever_registered: false, retrying: false, retry_gen: 0, backoff: Backoff::default(), last: None, rejoin: Vec::new() });
                let at = self.bufs.len();
                self.bufs.insert(at, Buffer::new(id, Kind::Status, &spec.host));
                id
            }
        };
        let nick = self.settings.nick.clone();
        if let Some(n) = self.net_mut(id) {
            n.host = spec.host.clone();
            n.port = spec.port;
            n.tls = spec.tls;
            n.nick = nick;
            n.state = NetState::Idle;
            n.echo = false;
            n.join = join;
            n.online.clear();
            // a connection the user asked for starts afresh (and stops any retry that is waiting)
            n.want_quit = false;
            n.ever_registered = false;
            n.retrying = false;
            n.retry_gen = n.retry_gen.wrapping_add(1);
            n.backoff.reset();
            n.last = None;
            n.rejoin.clear();
        }
        let status = self.status_of(id);
        self.bufs[status].name = spec.host.clone();
        self.select(status);
        id
    }

    /// Everything needed is known: start the connection.
    fn finish_connect(&mut self, p: Pending) {
        let sasl = p.spec.sasl.clone().zip(p.sasl_pass).map(|(account, pw)| (account, Secret(pw)));
        let password = p.server_pass.map(Secret);
        let last = Last {
            host: p.spec.host,
            port: p.spec.port,
            tls: p.spec.tls,
            nick: self.settings.nick.clone(),
            user: self.settings.user.clone(),
            realname: self.settings.realname.clone(),
            sasl,
            password,
        };
        self.emit_connect(p.net, last.clone());
        if let Some(n) = self.net_mut(p.net) {
            n.last = Some(last); // in memory only, for reconnecting
        }
    }

    /// Ask for the connection to be made and say so.
    fn emit_connect(&mut self, net: NetId, last: Last) {
        if let Some(n) = self.net_mut(net) {
            n.state = NetState::Connecting;
        }
        let status = self.status_of(net);
        let login = if last.sasl.is_some() { ", logging in with SASL" } else { "" };
        self.line(status, LineKind::Info, &format!("Connecting to {}:{} ({}{login})...", last.host, last.port, if last.tls { "TLS" } else { "plaintext" }));
        let (ignores, watch) = (ignorelist::rules(&self.lists.ignores), buddies::nicks(&self.lists.buddies));
        self.out.push(Out::Connect { net, host: last.host, port: last.port, tls: last.tls, nick: last.nick, user: last.user, realname: last.realname, ignores, watch, sasl: last.sasl, password: last.password });
    }

    /// After a connection was lost: unless the user asked for it, or it never worked, try again after a growing delay.
    fn schedule_retry(&mut self, id: NetId) {
        let Some(n) = self.net_mut(id) else { return };
        if n.want_quit || n.last.is_none() || !(n.ever_registered || n.retrying) {
            n.retrying = false;
            return;
        }
        n.retrying = true;
        match n.backoff.next_delay(reconnect::random_unit()) {
            Some(delay) => {
                n.state = NetState::Reconnecting;
                let (attempt, max, generation) = (n.backoff.attempts(), n.backoff.max_attempts(), n.retry_gen);
                let text = format!("Reconnecting in {} s (attempt {attempt} of {max}). /disconnect stops it.", delay.as_secs().max(1));
                self.net_lines(id, LineKind::Info, &text);
                self.out.push(Out::Retry { net: id, generation, delay });
            }
            None => {
                let max = n.backoff.max_attempts();
                n.retrying = false;
                n.last = None; // nothing more to try: forget the login too
                self.net_lines(id, LineKind::Error, &format!("Giving up after {max} attempts to reconnect. Use /server to connect again."));
            }
        }
    }

    /// A retry timer ran out: connect again with the same login and rejoin the channels.
    pub fn on_retry(&mut self, net: NetId, generation: u32) {
        let job = self.net_mut(net).and_then(|n| {
            let valid = n.retry_gen == generation && n.retrying && n.state == NetState::Reconnecting && !n.want_quit;
            if !valid {
                return None;
            }
            n.join = std::mem::take(&mut n.rejoin);
            n.last.clone()
        });
        if let Some(last) = job {
            self.emit_connect(net, last);
        }
    }

    /// A line in every window of a network.
    fn net_lines(&mut self, net: NetId, kind: LineKind, text: &str) {
        for i in 0..self.bufs.len() {
            if self.bufs[i].net == net {
                self.line(i, kind, text);
            }
        }
    }

    /// The networks of the settings file.
    pub fn autoconnect(&mut self) {
        for c in self.settings.connects.clone() {
            let mut spec = ServerSpec::new(&c.host, c.port, c.tls);
            spec.sasl = c.sasl;
            spec.ask_pass = c.ask_pass;
            self.connect(spec, c.join);
        }
    }

    /// `/server host` uses the login the settings file names for that host.
    fn with_known_login(&self, mut spec: ServerSpec) -> ServerSpec {
        if let Some(c) = self.settings.connects.iter().find(|c| c.host.eq_ignore_ascii_case(&spec.host)) {
            if spec.sasl.is_none() {
                spec.sasl = c.sasl.clone();
            }
            spec.ask_pass |= c.ask_pass;
        }
        spec
    }

    // ---- questions ---------------------------------------------------------------------------------------------

    /// Start the next waiting question, if none is being asked.
    fn next_prompt(&mut self) {
        if self.prompt.is_none() {
            if let Some(pending) = self.waiting.pop_front() {
                let note = "Passwords are asked for each connection and are never saved. Enter sends, Esc cancels.";
                let status = self.status_of(pending.net);
                self.line(status, LineKind::Info, note);
                self.prompt = Some(Prompt { pending, text: String::new() });
            }
        }
    }

    /// What the input line shows while a question is open: the question and the (hidden) answer so far.
    pub fn prompt_view(&self) -> Option<(String, String)> {
        let p = self.prompt.as_ref()?;
        let host = &p.pending.spec.host;
        Some(match p.pending.steps.front()? {
            Step::ConfirmPlain => (format!("{host} is not encrypted and the password would be readable on the network. Send it anyway? (y/N) "), p.text.clone()),
            Step::SaslPass(account) => (format!("SASL password for {account} on {host}: "), "*".repeat(p.text.chars().count())),
            Step::ServerPass => (format!("Server password for {host} (Enter for none): "), "*".repeat(p.text.chars().count())),
        })
    }

    fn cancel_connect(&mut self, net: NetId) {
        let status = self.status_of(net);
        self.line(status, LineKind::Info, "Connection cancelled.");
        self.next_prompt();
    }

    fn on_prompt_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let Some(mut pr) = self.prompt.take() else { return };
        match key.code {
            KeyCode::Esc => self.cancel_connect(pr.pending.net),
            KeyCode::Enter => {
                let answer = std::mem::take(&mut pr.text);
                self.answer(pr, answer);
            }
            KeyCode::Backspace => {
                pr.text.pop();
                self.prompt = Some(pr);
            }
            KeyCode::Char('u') if ctrl => {
                pr.text.clear();
                self.prompt = Some(pr);
            }
            KeyCode::Char(c) if !ctrl && !c.is_control() => {
                pr.text.push(c);
                self.prompt = Some(pr);
            }
            _ => self.prompt = Some(pr),
        }
    }

    fn answer(&mut self, mut pr: Prompt, answer: String) {
        let net = pr.pending.net;
        let Some(step) = pr.pending.steps.pop_front() else { return };
        match step {
            Step::ConfirmPlain => {
                if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
                    return self.cancel_connect(net);
                }
            }
            Step::SaslPass(account) => {
                if answer.is_empty() {
                    let status = self.status_of(net);
                    self.line(status, LineKind::Error, &format!("Enter the SASL password for {account}, or press Esc to stop connecting."));
                    pr.pending.steps.push_front(Step::SaslPass(account));
                    self.prompt = Some(pr);
                    return;
                }
                pr.pending.sasl_pass = Some(answer);
            }
            Step::ServerPass => {
                if !answer.is_empty() {
                    pr.pending.server_pass = Some(answer);
                }
            }
        }
        if pr.pending.steps.is_empty() {
            self.finish_connect(pr.pending);
            self.next_prompt();
        } else {
            self.prompt = Some(pr);
        }
    }

    fn send(&mut self, net: NetId, cmd: &str, params: &[&str]) {
        self.out.push(Out::Send(net, Message::new(cmd, params)));
    }

    pub fn on_net(&mut self, id: NetId, ev: Event) {
        if self.net(id).is_none() {
            return;
        }
        let me = self.net(id).map(|n| n.nick.clone()).unwrap_or_default();
        match ev {
            Event::Connected => self.status_line(id, LineKind::Info, "Connected. Logging in..."),
            Event::Registered { nick } => {
                let join = self.net_mut(id).map(|n| {
                    n.nick = nick.clone();
                    n.state = NetState::Online;
                    n.ever_registered = true;
                    n.retrying = false;
                    n.backoff.reset();
                    std::mem::take(&mut n.join)
                });
                self.status_line(id, LineKind::Info, &format!("Logged in as {nick}."));
                for ch in join.unwrap_or_default() {
                    self.send(id, "JOIN", &[&ch]);
                }
            }
            Event::CapsEnabled { enabled } => {
                if let Some(n) = self.net_mut(id) {
                    n.echo = enabled.iter().any(|c| c == "echo-message");
                }
            }
            Event::SaslResult { ok, text } => {
                self.status_line(id, if ok { LineKind::Info } else { LineKind::Error }, &format!("SASL: {text}"));
                if !ok {
                    // a password that was refused is not tried again by a reconnect
                    let forgot = self.net_mut(id).and_then(|n| n.last.as_mut()).is_some_and(|l| l.sasl.take().is_some());
                    if forgot {
                        self.status_line(id, LineKind::Info, "The password is forgotten; /server again to retry the login.");
                    }
                }
            }
            Event::StsPolicy { .. } => {}
            Event::StsUpgrade { port } => self.status_line(id, LineKind::Info, &format!("The server asks for TLS on port {port}: /server <host>:{port} to use it.")),
            Event::Chat { source, target, text, kind, time, .. } => self.on_chat(id, &me, &source, &target, &text, kind, time.as_deref()),
            Event::History { target, lines } => {
                let idx = self.ensure(id, if is_channel(&target) { Kind::Channel } else { Kind::Query }, &target);
                for l in lines {
                    let kind = match l.kind {
                        ChatKind::Message => LineKind::Chat,
                        ChatKind::Notice => LineKind::Notice,
                        ChatKind::Action => LineKind::Action,
                    };
                    let time = l.time.as_deref().and_then(clock::iso_to_hhmm).unwrap_or_default();
                    let st = self.styled(&l.text, Place::Private, false);
                    let mut line = Line::new(time, kind, l.source.name.clone(), st.plain, false, same(&l.source.name, &me));
                    line.spans = st.spans;
                    self.push(idx, line);
                }
            }
            Event::Ctcp { source, ctcp, reply, .. } => {
                let what = if reply { "CTCP reply" } else { "CTCP" };
                self.here_or_status(id, LineKind::Info, &format!("{what} {} {} from {}", ctcp.command, ctcp.args, source.name));
            }
            Event::Join { channel, nick, .. } => {
                if same(&nick, &me) {
                    let idx = self.ensure(id, Kind::Channel, &channel);
                    self.bufs[idx].joined = true;
                    self.bufs[idx].members.clear();
                    self.bufs[idx].modes.clear();
                    self.select(idx);
                    self.line(idx, LineKind::Join, &format!("You joined {channel}"));
                    self.send(id, "MODE", &[&channel]);
                } else if let Some(idx) = self.find(id, &channel) {
                    self.line(idx, LineKind::Join, &format!("{nick} joined"));
                }
            }
            Event::Part { channel, nick, reason } => {
                if let Some(idx) = self.find(id, &channel) {
                    let why = reason.filter(|r| !r.is_empty()).map(|r| format!(" ({r})")).unwrap_or_default();
                    if same(&nick, &me) {
                        self.bufs[idx].joined = false;
                        self.bufs[idx].members.clear();
                        self.line(idx, LineKind::Part, &format!("You left {channel}{why}"));
                    } else {
                        self.line(idx, LineKind::Part, &format!("{nick} left{why}"));
                    }
                }
            }
            Event::Quit { nick, reason, channels } => {
                let why = reason.filter(|r| !r.is_empty()).map(|r| format!(" ({})", format::strip(&r))).unwrap_or_default();
                for ch in channels {
                    if let Some(idx) = self.find(id, &ch) {
                        self.line(idx, LineKind::Part, &format!("{nick} quit{why}"));
                    }
                }
                if let Some(idx) = self.find(id, &nick) {
                    self.line(idx, LineKind::Part, &format!("{nick} quit{why}"));
                }
            }
            Event::Kick { channel, by, victim, reason } => {
                if let Some(idx) = self.find(id, &channel) {
                    let why = reason.filter(|r| !r.is_empty()).map(|r| format!(" ({})", format::strip(&r))).unwrap_or_default();
                    if same(&victim, &me) {
                        self.bufs[idx].joined = false;
                        self.bufs[idx].members.clear();
                        self.line(idx, LineKind::Part, &format!("{by} kicked you from {channel}{why}"));
                    } else {
                        self.line(idx, LineKind::Part, &format!("{by} kicked {victim}{why}"));
                    }
                }
            }
            Event::Nick { old, new } => {
                if same(&old, &me) {
                    if let Some(n) = self.net_mut(id) {
                        n.nick = new.clone();
                    }
                }
                let known: Vec<usize> = (0..self.bufs.len())
                    .filter(|&i| self.bufs[i].net == id && self.bufs[i].members.iter().any(|(_, n)| same(n, &old) || same(n, &new)))
                    .collect();
                let text = if same(&old, &me) { format!("You are now known as {new}") } else { format!("{old} is now known as {new}") };
                for i in known {
                    self.line(i, LineKind::Info, &text);
                }
                if let Some(i) = self.find(id, &old).filter(|&i| self.bufs[i].kind == Kind::Query) {
                    self.bufs[i].name = new;
                }
            }
            Event::Topic { channel, topic } => {
                if let Some(idx) = self.find(id, &channel) {
                    let t = topic.map(|t| format::strip(&t)).filter(|t| !t.is_empty());
                    let shown = match &t {
                        Some(t) => format!("Topic: {t}"),
                        None => "No topic is set.".to_owned(),
                    };
                    self.bufs[idx].topic = t;
                    self.line(idx, LineKind::Info, &shown);
                }
            }
            Event::Members { channel, members } => {
                if let Some(idx) = self.find(id, &channel) {
                    self.bufs[idx].members = members;
                }
            }
            Event::Mode { target, by, changes } => {
                let mut s = String::new();
                let mut sign = ' ';
                let mut args = Vec::new();
                for c in &changes {
                    let sg = if c.adding { '+' } else { '-' };
                    if sg != sign {
                        s.push(sg);
                        sign = sg;
                    }
                    s.push(c.mode);
                    if let Some(a) = &c.arg {
                        args.push(a.clone());
                    }
                }
                let line = format!("{} sets mode {s}{}{}", by.as_deref().unwrap_or("The server"), if args.is_empty() { "" } else { " " }, args.join(" "));
                let idx = self.find(id, &target).unwrap_or_else(|| self.status_of(id));
                if is_channel(&target) {
                    for c in &changes {
                        // ranks and lists (op, voice, bans...) are not channel flags
                        if "beIqaohv".contains(c.mode) {
                            continue;
                        }
                        let modes = &mut self.bufs[idx].modes;
                        modes.retain(|m| m != c.mode);
                        if c.adding {
                            modes.push(c.mode);
                        }
                    }
                }
                self.line(idx, LineKind::Info, &line);
            }
            Event::Invite { by, nick, channel } => {
                let text = if same(&nick, &me) { format!("{by} invites you to {channel} (/join {channel})") } else { format!("{by} invited {nick} to {channel}") };
                self.here_or_status(id, LineKind::Info, &text);
            }
            Event::React { nick, target, emoji, remove, .. } => {
                if let Some(idx) = self.find(id, &target) {
                    self.line(idx, LineKind::Info, &format!("{nick} {} {emoji}", if remove { "took back" } else { "reacted" }));
                }
            }
            Event::StandardReply { kind, command, code, text } => {
                self.here_or_status(id, if kind == "FAIL" { LineKind::Error } else { LineKind::Info }, &format!("{kind} {command} {code}: {text}"));
            }
            Event::NetSplit { servers, nicks, channels } => {
                let text = format!("Netsplit {}: {} people quit", servers.join(" "), nicks.len());
                for ch in channels {
                    if let Some(idx) = self.find(id, &ch) {
                        self.line(idx, LineKind::Part, &text);
                    }
                }
            }
            Event::NetJoin { servers, nicks, channels } => {
                let text = format!("Netjoin {}: {} people back", servers.join(" "), nicks.len());
                for ch in channels {
                    if let Some(idx) = self.find(id, &ch) {
                        self.line(idx, LineKind::Join, &text);
                    }
                }
            }
            Event::ListStart => self.status_line(id, LineKind::Info, "Channel list:"),
            Event::ListEntry { channel, users, topic } => {
                let text = format!("{channel} ({users}) {}", format::strip(&topic));
                self.status_line(id, LineKind::Info, text.trim_end());
            }
            Event::ListEnd => self.status_line(id, LineKind::Info, "End of the channel list."),
            Event::Numeric { code: 324, params } => {
                // the modes of a channel we asked about: `#chan +nt [args]`
                if let (Some(ch), Some(m)) = (params.first(), params.get(1)) {
                    if let Some(idx) = self.find(id, ch) {
                        self.bufs[idx].modes = m.trim_start_matches('+').chars().filter(|c| c.is_ascii_alphabetic()).collect();
                    }
                }
            }
            Event::Numeric { code, params } => {
                let text = format::strip(&params.join(" "));
                let on_this_net = self.bufs[self.active].net == id;
                // answers to something the user asked, and errors, go to the window being looked at
                let here = on_this_net && (matches!(code, 301 | 307 | 311..=319 | 330 | 338 | 378 | 379 | 671) || code >= 400);
                let kind = if code >= 400 && code < 600 { LineKind::Error } else { LineKind::Info };
                if here {
                    self.here(kind, &text);
                } else {
                    self.status_line(id, kind, &text);
                }
            }
            Event::Error { text } => self.status_line(id, LineKind::Error, &text),
            Event::Disconnected { reason } => {
                // the channels that were open, for rejoining after a reconnect (read before the flags change)
                let open: Vec<String> = self.bufs.iter().filter(|b| b.net == id && b.kind == Kind::Channel && b.joined).map(|b| b.name.clone()).collect();
                if let Some(n) = self.net_mut(id) {
                    if n.state == NetState::Online {
                        n.rejoin = open;
                    }
                    n.state = NetState::Offline;
                    n.online.clear();
                }
                let line = format!("Disconnected: {reason}");
                for i in 0..self.bufs.len() {
                    if self.bufs[i].net == id {
                        if self.bufs[i].kind == Kind::Channel {
                            self.bufs[i].joined = false;
                            self.bufs[i].members.clear();
                        }
                        self.line(i, LineKind::Error, &line);
                    }
                }
                self.schedule_retry(id);
            }
            // not shown (yet)
            Event::Away { .. }
            | Event::Account { .. }
            | Event::ChgHost { .. }
            | Event::SetName { .. }
            | Event::Metadata { .. }
            | Event::ReadMarker { .. }
            | Event::Label { .. }
            | Event::Typing { .. }
            | Event::NamesDone { .. } => {}
            Event::Presence { nick, online, announce, .. } => {
                let key = nick.to_lowercase();
                let host = self.net_mut(id).map(|n| {
                    if online {
                        n.online.insert(key);
                    } else {
                        n.online.remove(&key);
                    }
                    n.host.clone()
                });
                if announce {
                    let text = format!("{nick} is {} ({})", if online { "online" } else { "offline" }, host.unwrap_or_default());
                    let kind = if online { LineKind::Join } else { LineKind::Part };
                    let status = self.status_of(id);
                    self.line(status, kind, &text);
                    if self.bufs[self.active].net == id && self.active != status {
                        self.here(kind, &text);
                    }
                    if online && self.settings.bell {
                        self.out.push(Out::Bell);
                    }
                }
            }
        }
    }

    fn here_or_status(&mut self, net: NetId, kind: LineKind, text: &str) {
        if self.bufs[self.active].net == net {
            self.here(kind, text);
        } else {
            self.status_line(net, kind, text);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn on_chat(&mut self, id: NetId, me: &str, source: &Source, target: &str, text: &str, kind: ChatKind, time: Option<&str>) {
        let from_me = same(&source.name, me);
        let server = source.user.is_none() && source.host.is_none() && (source.name.contains('.') || source.name == "*" || source.name.is_empty());
        let idx = if is_channel(target) {
            self.ensure(id, Kind::Channel, target)
        } else if kind == ChatKind::Notice && server {
            self.status_of(id)
        } else if from_me {
            self.ensure(id, Kind::Query, target)
        } else if kind == ChatKind::Notice && self.find(id, &source.name).is_none() {
            // a notice (often from a service) with no conversation open: where the user is looking
            if self.bufs[self.active].net == id {
                self.active
            } else {
                self.status_of(id)
            }
        } else {
            self.ensure(id, Kind::Query, &source.name)
        };
        let here = if is_channel(target) { Place::Channel(target) } else { Place::Private };
        let st = self.styled(text, here, !from_me);
        let plain = st.plain.clone();
        let mention = !from_me && (!is_channel(target) && kind != ChatKind::Notice || mentions(&plain, me) || st.hit);
        let line_kind = match kind {
            ChatKind::Message => LineKind::Chat,
            ChatKind::Notice => LineKind::Notice,
            ChatKind::Action => LineKind::Action,
        };
        let time = time.and_then(clock::iso_to_hhmm).unwrap_or_else(clock::now_hhmm);
        let mut line = Line::new(time, line_kind, source.name.clone(), plain, mention, from_me);
        line.spans = st.spans;
        line.color = st.color;
        line.hit = st.hit;
        self.push(idx, line);
        if mention && self.settings.bell && st.sound != "off" {
            self.out.push(Out::Bell);
        }
    }

    /// Say something went wrong, in the window being looked at.
    pub fn error(&mut self, text: &str) {
        self.here(LineKind::Error, text);
    }

    /// A message's text with its formatting, and (when `scan`) the highlight rules applied to it.
    fn styled(&self, raw: &str, here: Place, scan: bool) -> Styled {
        let plain = format::strip(raw);
        let marks = if scan && !self.lists.highlights.is_empty() { highlight::scan(&plain, &self.lists.highlights, here) } else { Marks::default() };
        let spans = highlight::apply(format::parse(raw), &marks);
        Styled { plain, spans, color: marks.line, hit: !marks.is_empty(), sound: marks.sound }
    }

    /// Show what a list command said, and pass the change on to the servers and the file.
    fn finish_list(&mut self, result: Result<listcmd::Done, String>) {
        match result {
            Err(e) => self.here(LineKind::Error, &e),
            Ok(d) => {
                for l in &d.lines {
                    self.here(LineKind::Info, l);
                }
                match d.change {
                    Change::Nothing => return,
                    Change::Highlights => {}
                    Change::Ignores => self.out.push(Out::SetIgnores(ignorelist::rules(&self.lists.ignores))),
                    Change::Buddies => self.out.push(Out::Watch(buddies::nicks(&self.lists.buddies))),
                }
                self.out.push(Out::SaveLists(self.lists.clone()));
            }
        }
    }

    // ---- keys ----------------------------------------------------------------------------------------------------

    pub fn on_paste(&mut self, s: &str) {
        if let Some(p) = self.prompt.as_mut() {
            p.text.extend(s.chars().filter(|c| !c.is_control()));
        } else {
            self.input.insert_str(s);
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if self.prompt.is_some() && !(ctrl && key.code == KeyCode::Char('q')) {
            return self.on_prompt_key(key);
        }
        match key.code {
            KeyCode::Char('q') if ctrl => self.exec(Command::Quit(None)),
            KeyCode::Char('p') if ctrl => self.select_offset(-1),
            KeyCode::Char('n') if ctrl => self.select_offset(1),
            KeyCode::Left if alt => self.select_offset(-1),
            KeyCode::Right if alt => self.select_offset(1),
            KeyCode::Char(c @ '0'..='9') if alt => {
                let n = if c == '0' { 10 } else { c as usize - '0' as usize };
                self.select(n - 1);
            }
            KeyCode::Char('a') if ctrl => self.input.home(),
            KeyCode::Char('e') if ctrl => self.input.end(),
            KeyCode::Char('w') if ctrl => self.input.kill_word(),
            KeyCode::Char('u') if ctrl => self.input.kill_to_start(),
            KeyCode::Char('k') if ctrl => self.input.kill_to_end(),
            KeyCode::Char(c) if !ctrl && !alt => self.input.insert(c),
            KeyCode::Backspace => self.input.backspace(),
            KeyCode::Delete => self.input.delete(),
            KeyCode::Left => self.input.left(),
            KeyCode::Right => self.input.right(),
            KeyCode::Home => self.input.home(),
            KeyCode::End => self.input.end(),
            KeyCode::Up => self.input.history_prev(),
            KeyCode::Down => self.input.history_next(),
            KeyCode::Tab => {
                let names = self.candidates();
                self.input.complete(&names);
            }
            KeyCode::PageUp => {
                let step = (self.page / 2).max(1);
                self.bufs[self.active].scroll += step;
            }
            KeyCode::PageDown => {
                let step = (self.page / 2).max(1);
                let b = &mut self.bufs[self.active];
                b.scroll = b.scroll.saturating_sub(step);
            }
            KeyCode::F(11) => {
                let step = (self.page / 2).max(1);
                let b = &mut self.bufs[self.active];
                b.nick_scroll = b.nick_scroll.saturating_sub(step);
            }
            KeyCode::F(12) => {
                let step = (self.page / 2).max(1);
                self.bufs[self.active].nick_scroll += step;
            }
            KeyCode::F(2) => self.show_buffers = !self.show_buffers,
            KeyCode::F(3) => self.show_nicks = !self.show_nicks,
            KeyCode::Enter => {
                let line = self.input.take();
                if !line.trim().is_empty() {
                    self.exec(command::parse(&line));
                }
            }
            _ => {}
        }
    }

    /// Words Tab can complete: the nicks of this window, the other windows, and the commands.
    fn candidates(&self) -> Vec<String> {
        let b = self.active_buf();
        let mut v: Vec<String> = b.members.iter().map(|(_, n)| n.clone()).collect();
        v.extend(self.bufs.iter().filter(|x| x.net == b.net && x.kind != Kind::Status).map(|x| x.name.clone()));
        if self.input.text().starts_with('/') && !self.input.text().contains(' ') {
            v.extend(["/join", "/part", "/msg", "/query", "/me", "/nick", "/quit", "/server", "/topic", "/kick", "/mode", "/whois", "/away", "/list", "/names", "/invite", "/raw", "/close", "/clear", "/help", "/window", "/disconnect", "/notice"].map(String::from));
        }
        v
    }

    // ---- commands ------------------------------------------------------------------------------------------------

    /// The network of the window being looked at, if it is connected.
    fn online(&mut self) -> Option<NetId> {
        let id = self.bufs[self.active].net;
        if self.net(id).is_some_and(|n| n.state == NetState::Online) {
            Some(id)
        } else {
            self.here(LineKind::Error, "Not connected. Use /server <host> to connect.");
            None
        }
    }

    /// Say `text` to `target`: sent in pieces, and shown here unless the server sends it back to us.
    fn say_to(&mut self, net: NetId, target: &str, text: &str, action: bool, notice: bool) {
        let nick = self.net(net).map(|n| n.nick.clone()).unwrap_or_default();
        let echo = self.net(net).is_some_and(|n| n.echo);
        let shown = text::mask_secret(target, text);
        for piece in text::split_message(text, MAX_TEXT) {
            let body = if action { format!("\u{1}ACTION {piece}\u{1}") } else { piece.clone() };
            self.send(net, if notice { "NOTICE" } else { "PRIVMSG" }, &[target, &body]);
        }
        if !echo {
            let idx = if is_channel(target) {
                self.ensure(net, Kind::Channel, target)
            } else if notice && self.find(net, target).is_none() {
                self.bufs.iter().position(|b| b.net == net && b.kind == Kind::Status).unwrap_or(0)
            } else if text::mask_secret(target, text) != text {
                self.status_of(net) // a login to a service is not kept in a window of its own
            } else {
                self.ensure(net, Kind::Query, target)
            };
            let kind = if action { LineKind::Action } else if notice { LineKind::Notice } else { LineKind::Chat };
            self.push(idx, Line::new(clock::now_hhmm(), kind, nick, format::strip(&shown), false, true));
        }
    }

    pub fn exec(&mut self, cmd: Command) {
        let cur = self.bufs[self.active].net;
        let (name, kind) = (self.bufs[self.active].name.clone(), self.bufs[self.active].kind);
        match cmd {
            Command::Say(t) => {
                if kind == Kind::Status {
                    self.here(LineKind::Error, "This window is for the server. /join #channel or /query nick first.");
                } else if let Some(id) = self.online() {
                    self.say_to(id, &name, &t, false, false);
                }
            }
            Command::Join(ch, key) => {
                if let Some(id) = self.online() {
                    match key {
                        Some(k) => self.send(id, "JOIN", &[&ch, &k]),
                        None => self.send(id, "JOIN", &[&ch]),
                    }
                }
            }
            Command::Part(ch, why) => {
                let ch = ch.or_else(|| (kind == Kind::Channel).then(|| name.clone()));
                match (ch, self.online()) {
                    (Some(ch), Some(id)) => match why {
                        Some(w) => self.send(id, "PART", &[&ch, &w]),
                        None => self.send(id, "PART", &[&ch]),
                    },
                    (None, Some(_)) => self.here(LineKind::Error, "This is not a channel window. Usage: /part #channel"),
                    _ => {}
                }
            }
            Command::Msg(target, t) => {
                if let Some(id) = self.online() {
                    self.say_to(id, &target, &t, false, false);
                }
            }
            Command::Notice(target, t) => {
                if let Some(id) = self.online() {
                    self.say_to(id, &target, &t, false, true);
                }
            }
            Command::Query(nick, t) => {
                if let Some(id) = self.online() {
                    let idx = self.ensure(id, Kind::Query, &nick);
                    self.select(idx);
                    if let Some(t) = t {
                        self.say_to(id, &nick, &t, false, false);
                    }
                }
            }
            Command::Me(t) => {
                if kind == Kind::Status {
                    self.here(LineKind::Error, "This window is for the server.");
                } else if let Some(id) = self.online() {
                    self.say_to(id, &name, &t, true, false);
                }
            }
            Command::Nick(n) => {
                self.settings.nick = n.clone();
                if let Some(id) = self.online() {
                    self.send(id, "NICK", &[&n]);
                } else if let Some(net) = self.net_mut(cur) {
                    net.nick = n;
                }
            }
            Command::Quit(why) => {
                let why = why.or_else(|| Some(self.settings.quit_msg.clone()).filter(|m| !m.is_empty()));
                for id in self.nets.iter().filter(|n| matches!(n.state, NetState::Online | NetState::Connecting)).map(|n| n.id).collect::<Vec<_>>() {
                    self.out.push(Out::Quit(id, why.clone()));
                }
                self.out.push(Out::Exit);
            }
            Command::Server(spec) => {
                let spec = self.with_known_login(spec);
                self.connect(spec, Vec::new());
            }
            Command::Disconnect(why) => {
                let state = self.net(cur).map(|n| n.state);
                let live = matches!(state, Some(NetState::Online | NetState::Connecting));
                let waiting = state == Some(NetState::Reconnecting);
                if live || waiting {
                    // the user wants out: no reconnecting, and the login is forgotten
                    if let Some(n) = self.net_mut(cur) {
                        n.want_quit = true;
                        n.retrying = false;
                        n.retry_gen = n.retry_gen.wrapping_add(1);
                        n.last = None;
                    }
                }
                if live {
                    let why = why.or_else(|| Some(self.settings.quit_msg.clone()).filter(|m| !m.is_empty()));
                    self.out.push(Out::Quit(cur, why));
                } else if waiting {
                    if let Some(n) = self.net_mut(cur) {
                        n.state = NetState::Offline;
                    }
                    self.net_lines(cur, LineKind::Info, "Reconnecting cancelled.");
                } else {
                    self.here(LineKind::Error, "Not connected.");
                }
            }
            Command::Topic(t) => {
                if kind != Kind::Channel {
                    self.here(LineKind::Error, "This is not a channel window.");
                } else if let Some(id) = self.online() {
                    match t {
                        Some(t) => self.send(id, "TOPIC", &[&name, &t]),
                        None => self.send(id, "TOPIC", &[&name]),
                    }
                }
            }
            Command::Kick(nick, why) => {
                if kind != Kind::Channel {
                    self.here(LineKind::Error, "This is not a channel window.");
                } else if let Some(id) = self.online() {
                    match why {
                        Some(w) => self.send(id, "KICK", &[&name, &nick, &w]),
                        None => self.send(id, "KICK", &[&name, &nick]),
                    }
                }
            }
            Command::Mode(args) => {
                if let Some(id) = self.online() {
                    let mut parts: Vec<&str> = args.split_whitespace().collect();
                    // `/mode +o bob` in a channel window means that channel
                    if parts.first().is_none_or(|p| p.starts_with(['+', '-'])) && kind == Kind::Channel {
                        parts.insert(0, &name);
                    }
                    if parts.is_empty() {
                        self.here(LineKind::Error, "Usage: /mode [target] <modes> [args]");
                    } else {
                        self.send(id, "MODE", &parts);
                    }
                }
            }
            Command::Whois(n) => {
                if let Some(id) = self.online() {
                    self.send(id, "WHOIS", &[&n]);
                }
            }
            Command::Away(why) => {
                if let Some(id) = self.online() {
                    match why {
                        Some(w) => self.send(id, "AWAY", &[&w]),
                        None => self.send(id, "AWAY", &[]),
                    }
                }
            }
            Command::List(mask) => {
                if let Some(id) = self.online() {
                    match mask {
                        Some(m) => self.send(id, "LIST", &[&m]),
                        None => self.send(id, "LIST", &[]),
                    }
                }
            }
            Command::Names(ch) => {
                let ch = ch.or_else(|| (kind == Kind::Channel).then(|| name.clone()));
                if let (Some(ch), Some(id)) = (ch, self.online()) {
                    self.send(id, "NAMES", &[&ch]);
                }
            }
            Command::Invite(nick, ch) => {
                let ch = ch.or_else(|| (kind == Kind::Channel).then(|| name.clone()));
                match (ch, self.online()) {
                    (Some(ch), Some(id)) => self.send(id, "INVITE", &[&nick, &ch]),
                    (None, Some(_)) => self.here(LineKind::Error, "Usage: /invite <nick> <#channel>"),
                    _ => {}
                }
            }
            Command::Highlight(args) => {
                let r = listcmd::highlight(&mut self.lists, &args);
                self.finish_list(r);
            }
            Command::Ignore(args) => {
                let r = listcmd::ignore(&mut self.lists, &args);
                self.finish_list(r);
            }
            Command::Unignore(args) => {
                let r = listcmd::unignore(&mut self.lists, &args);
                self.finish_list(r);
            }
            Command::Buddy(args) => {
                let nets = &self.nets;
                let online = |nick: &str| nets.iter().filter(|n| n.online.contains(&nick.to_lowercase())).map(|n| n.host.clone()).collect::<Vec<_>>();
                let r = listcmd::buddy(&mut self.lists, &args, &online);
                self.finish_list(r);
            }
            Command::Bell(arg) => match arg.as_deref() {
                None => {
                    let on = self.settings.bell;
                    self.here(LineKind::Info, &format!("The bell is {}. /bell on or /bell off changes it.", if on { "on" } else { "off" }));
                }
                Some("on") => {
                    self.settings.bell = true;
                    self.here(LineKind::Info, "The terminal bell will ring for highlights, private messages and buddies.");
                }
                Some("off") => {
                    self.settings.bell = false;
                    self.here(LineKind::Info, "The bell is off.");
                }
                Some(_) => self.here(LineKind::Error, "Usage: /bell [on|off]"),
            },
            Command::Raw(line) => {
                if let Some(id) = self.online() {
                    match Message::parse(&line) {
                        Ok(m) => self.out.push(Out::Send(id, m)),
                        Err(e) => self.here(LineKind::Error, &format!("Not a valid IRC line: {e}")),
                    }
                }
            }
            Command::Close => {
                if kind == Kind::Status {
                    self.here(LineKind::Error, "The server window cannot be closed (use /disconnect).");
                } else {
                    if kind == Kind::Channel && self.bufs[self.active].joined {
                        if let Some(id) = self.online() {
                            self.send(id, "PART", &[&name]);
                        }
                    }
                    self.bufs.remove(self.active);
                    self.active = self.active.saturating_sub(1).min(self.bufs.len() - 1);
                    self.select(self.active);
                }
            }
            Command::Clear => {
                let b = &mut self.bufs[self.active];
                b.lines.clear();
                b.scroll = 0;
            }
            Command::Help => {
                for l in HELP {
                    self.here(LineKind::Info, l);
                }
            }
            Command::Window(n) => {
                if n <= self.bufs.len() {
                    self.select(n - 1);
                } else {
                    self.here(LineKind::Error, &format!("There are only {} windows.", self.bufs.len()));
                }
            }
            Command::Bad(why) => self.here(LineKind::Error, &why),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimerairc_proto::Ctcp;

    fn app() -> App {
        let mut s = Settings::default();
        s.nick = "me".into();
        s.user = "me".into();
        App::new(s, Lists::default())
    }

    fn src(s: &str) -> Source {
        Source::parse(s)
    }

    /// An app with one connected network (id 1) showing its status window.
    fn online() -> App {
        let mut a = app();
        a.connect(ServerSpec::new("irc.test", 6697, true), vec!["#rust".into()]);
        a.take_out();
        a.on_net(1, Event::Connected);
        a.on_net(1, Event::Registered { nick: "me".into() });
        a
    }

    fn texts(a: &App, idx: usize) -> Vec<String> {
        a.bufs[idx].lines.iter().map(|l| l.text.clone()).collect()
    }

    fn chat(from: &str, target: &str, text: &str) -> Event {
        Event::Chat { source: src(from), target: target.into(), text: text.into(), kind: ChatKind::Message, time: Some("2024-05-05T10:00:00.000Z".into()), msgid: None, reply_to: None }
    }

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn type_line(a: &mut App, s: &str) {
        for c in s.chars() {
            a.on_key(key(KeyCode::Char(c)));
        }
        a.on_key(key(KeyCode::Enter));
    }

    fn sent(out: Vec<Out>) -> Vec<String> {
        out.into_iter()
            .filter_map(|o| match o {
                Out::Send(_, m) => Some(m.encode()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn connecting_makes_a_window_and_asks_for_the_connection() {
        let mut a = app();
        type_line(&mut a, "/server irc.test");
        assert_eq!(a.bufs.len(), 2);
        assert_eq!(a.active_buf().name, "irc.test");
        let out = a.take_out();
        assert!(matches!(&out[0], Out::Connect { host, port: 6697, tls: true, nick, .. } if host == "irc.test" && nick == "me"));
        // once logged in, the channels of the settings are joined
        let mut a = app();
        a.connect(ServerSpec::new("h", 6667, false), vec!["#a".into(), "#b".into()]);
        a.take_out();
        a.on_net(1, Event::Registered { nick: "me".into() });
        assert_eq!(sent(a.take_out()), ["JOIN #a", "JOIN #b"]);
        assert_eq!(a.net(1).unwrap().state, NetState::Online);
    }

    #[test]
    fn a_second_server_command_reuses_an_unconnected_window_and_adds_a_new_one_otherwise() {
        let mut a = app();
        a.connect(ServerSpec::new("one", 6697, true), vec![]);
        a.on_net(1, Event::Disconnected { reason: "gone".into() });
        a.connect(ServerSpec::new("two", 6697, true), vec![]);
        assert_eq!(a.nets.len(), 1, "the dead network is used again");
        assert_eq!(a.bufs[a.active].name, "two");
        a.connect(ServerSpec::new("three", 6697, true), vec![]);
        assert_eq!(a.nets.len(), 2, "a live network is left alone");
    }

    #[test]
    fn joining_opens_and_selects_a_channel_window() {
        let mut a = online();
        a.on_net(1, Event::Join { channel: "#rust".into(), nick: "me".into(), account: None, realname: None });
        assert_eq!(a.active_buf().name, "#rust");
        assert!(a.active_buf().joined);
        a.on_net(1, Event::Members { channel: "#rust".into(), members: vec![("@".into(), "op".into()), ("".into(), "me".into())] });
        a.on_net(1, Event::Topic { channel: "#rust".into(), topic: Some("\u{2}Welcome\u{2} to #rust".into()) });
        assert_eq!(a.active_buf().topic.as_deref(), Some("Welcome to #rust"));
        a.on_net(1, Event::Join { channel: "#rust".into(), nick: "bob".into(), account: None, realname: None });
        assert!(texts(&a, a.active).contains(&"bob joined".to_string()));
        a.on_net(1, Event::Quit { nick: "bob".into(), reason: Some("Ping timeout".into()), channels: vec!["#rust".into()] });
        assert!(texts(&a, a.active).contains(&"bob quit (Ping timeout)".to_string()));
    }

    #[test]
    fn chat_goes_to_the_right_window_and_counts_what_is_unread() {
        let mut a = online();
        a.on_net(1, Event::Join { channel: "#rust".into(), nick: "me".into(), account: None, realname: None });
        let rust = a.active;
        a.select(0);
        a.on_net(1, chat("bob!b@h", "#rust", "hello everyone"));
        a.on_net(1, chat("bob!b@h", "#rust", "me: are you there?"));
        assert_eq!(a.bufs[rust].unread, 2);
        assert!(a.bufs[rust].mention, "saying our nick marks the window");
        assert_eq!(a.bufs[rust].lines[1].text, "hello everyone");
        // a private message opens a window of its own and always counts as a mention
        a.on_net(1, chat("carol!c@h", "me", "psst"));
        let q = a.find(1, "carol").unwrap();
        assert_eq!(a.bufs[q].kind, Kind::Query);
        assert!(a.bufs[q].mention);
        // looking at a window clears its count
        a.select(rust);
        assert_eq!((a.bufs[rust].unread, a.bufs[rust].mention), (0, false));
        a.on_net(1, chat("bob!b@h", "#rust", "and now"));
        assert_eq!(a.bufs[rust].unread, 0, "the window being read does not count");
    }

    #[test]
    fn words_are_matched_as_words() {
        assert!(mentions("hey Me, hi", "me"));
        assert!(mentions("me", "me"));
        assert!(!mentions("meeting at five", "me"));
        assert!(!mentions("some_me", "me"));
        assert!(!mentions("anything", ""));
    }

    #[test]
    fn notices_from_servers_and_services_land_somewhere_sensible() {
        let mut a = online();
        let status = a.status_of(1);
        a.on_net(1, Event::Chat { source: src("irc.test"), target: "me".into(), text: "*** Looking up your hostname".into(), kind: ChatKind::Notice, time: None, msgid: None, reply_to: None });
        assert_eq!(texts(&a, status).last().unwrap(), "*** Looking up your hostname");
        a.on_net(1, Event::Join { channel: "#rust".into(), nick: "me".into(), account: None, realname: None });
        let rust = a.active;
        a.on_net(1, Event::Chat { source: src("NickServ!NickServ@services"), target: "me".into(), text: "You are now identified".into(), kind: ChatKind::Notice, time: None, msgid: None, reply_to: None });
        assert_eq!(texts(&a, rust).last().unwrap(), "You are now identified", "shown where the user is looking");
        assert!(a.find(1, "NickServ").is_none(), "and no window is opened for it");
    }

    #[test]
    fn our_own_lines_are_shown_unless_the_server_echoes_them() {
        let mut a = online();
        a.on_net(1, Event::Join { channel: "#rust".into(), nick: "me".into(), account: None, realname: None });
        a.take_out();
        type_line(&mut a, "hello world");
        assert_eq!(sent(a.take_out()), ["PRIVMSG #rust :hello world"]);
        assert_eq!(texts(&a, a.active).last().unwrap(), "hello world");
        assert!(a.active_buf().lines.last().unwrap().mine);
        let before = a.active_buf().lines.len();
        a.on_net(1, Event::CapsEnabled { enabled: vec!["echo-message".into()] });
        type_line(&mut a, "again");
        assert_eq!(a.active_buf().lines.len(), before, "the server will send it back");
        assert_eq!(sent(a.take_out()), ["PRIVMSG #rust again"]);
        a.on_net(1, chat("me!me@h", "#rust", "again"));
        assert_eq!(a.active_buf().lines.len(), before + 1);
        assert!(a.active_buf().lines.last().unwrap().mine && !a.active_buf().lines.last().unwrap().mention);
    }

    #[test]
    fn commands_become_the_right_messages() {
        let mut a = online();
        a.take_out();
        a.on_net(1, Event::Join { channel: "#rust".into(), nick: "me".into(), account: None, realname: None });
        type_line(&mut a, "/me waves");
        type_line(&mut a, "/topic New topic here");
        type_line(&mut a, "/mode +m");
        type_line(&mut a, "/kick bob spam");
        type_line(&mut a, "/whois alice");
        type_line(&mut a, "/away lunch");
        type_line(&mut a, "/away");
        type_line(&mut a, "/nick other");
        type_line(&mut a, "/notice #rust heads up");
        type_line(&mut a, "/part bye");
        assert_eq!(
            sent(a.take_out()),
            [
                "MODE #rust",
                "PRIVMSG #rust :\u{1}ACTION waves\u{1}",
                "TOPIC #rust :New topic here",
                "MODE #rust +m",
                "KICK #rust bob spam",
                "WHOIS alice",
                "AWAY lunch",
                "AWAY",
                "NICK other",
                "NOTICE #rust :heads up",
                "PART #rust bye",
            ]
        );
    }

    #[test]
    fn a_private_conversation_and_a_login_to_services() {
        let mut a = online();
        a.take_out();
        type_line(&mut a, "/query alice hi");
        assert_eq!(a.active_buf().name, "alice");
        assert_eq!(sent(a.take_out()), ["PRIVMSG alice hi"]);
        type_line(&mut a, "/msg NickServ identify hunter2");
        assert_eq!(sent(a.take_out()), ["PRIVMSG NickServ :identify hunter2"]);
        let all: Vec<String> = (0..a.bufs.len()).flat_map(|i| texts(&a, i)).collect();
        assert!(!all.iter().any(|t| t.contains("hunter2")), "the password is not shown: {all:?}");
        assert!(all.iter().any(|t| t == "identify ******"));
        assert!(a.find(1, "NickServ").is_none());
    }

    #[test]
    fn long_text_is_sent_in_pieces() {
        let mut a = online();
        a.take_out();
        a.on_net(1, Event::Join { channel: "#rust".into(), nick: "me".into(), account: None, realname: None });
        type_line(&mut a, &"word ".repeat(200));
        let out = sent(a.take_out());
        assert!(out.len() >= 3);
        assert!(out.iter().all(|l| l.len() < 400 + 16));
    }

    #[test]
    fn nothing_is_sent_while_disconnected_or_in_the_server_window() {
        let mut a = app();
        type_line(&mut a, "hello");
        type_line(&mut a, "/join #x");
        assert!(a.take_out().is_empty());
        assert!(texts(&a, 0).iter().any(|t| t.contains("Not connected") || t.contains("server")));
        let mut b = online();
        b.take_out();
        type_line(&mut b, "hello");
        assert!(b.take_out().is_empty(), "the server window is not a place to talk");
    }

    #[test]
    fn disconnect_marks_everything_and_clears_the_lists() {
        let mut a = online();
        a.on_net(1, Event::Join { channel: "#rust".into(), nick: "me".into(), account: None, realname: None });
        a.on_net(1, Event::Members { channel: "#rust".into(), members: vec![("".into(), "me".into())] });
        a.on_net(1, Event::Disconnected { reason: "Ping timeout".into() });
        assert_eq!(a.net(1).unwrap().state, NetState::Reconnecting, "a connection that worked is retried");
        let b = &a.bufs[a.find(1, "#rust").unwrap()];
        assert!(!b.joined && b.members.is_empty());
        assert!(b.lines.iter().any(|l| l.text.contains("Disconnected: Ping timeout")));
    }

    #[test]
    fn nick_changes_rename_queries_and_ours() {
        let mut a = online();
        a.on_net(1, Event::Join { channel: "#rust".into(), nick: "me".into(), account: None, realname: None });
        a.on_net(1, Event::Members { channel: "#rust".into(), members: vec![("".into(), "bob".into()), ("".into(), "me".into())] });
        a.on_net(1, chat("bob!b@h", "me", "hi"));
        a.on_net(1, Event::Nick { old: "bob".into(), new: "robert".into() });
        assert!(a.find(1, "robert").is_some() && a.find(1, "bob").is_none());
        assert!(texts(&a, a.find(1, "#rust").unwrap()).contains(&"bob is now known as robert".to_string()));
        a.on_net(1, Event::Nick { old: "me".into(), new: "me2".into() });
        assert_eq!(a.net(1).unwrap().nick, "me2");
    }

    #[test]
    fn window_keys_and_commands_move_between_windows() {
        let mut a = online();
        a.on_net(1, Event::Join { channel: "#a".into(), nick: "me".into(), account: None, realname: None });
        a.on_net(1, Event::Join { channel: "#b".into(), nick: "me".into(), account: None, realname: None });
        assert_eq!(a.active_buf().name, "#b");
        a.on_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
        assert_eq!(a.active_buf().name, "#a");
        a.on_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL));
        a.on_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL));
        assert_eq!(a.active, 0, "wraps around to the first window");
        a.on_key(KeyEvent::new(KeyCode::Char('3'), KeyModifiers::ALT));
        assert_eq!(a.active_buf().name, "#a");
        type_line(&mut a, "/window 4");
        assert_eq!(a.active_buf().name, "#b");
        type_line(&mut a, "/close");
        assert_eq!(a.bufs.len(), 3);
        assert!(sent(a.take_out()).contains(&"PART #b".to_string()));
    }

    #[test]
    fn scrolling_keeps_the_place_when_new_lines_arrive() {
        let mut a = online();
        a.on_net(1, Event::Join { channel: "#a".into(), nick: "me".into(), account: None, realname: None });
        for i in 0..30 {
            a.on_net(1, chat("bob!b@h", "#a", &format!("line {i}")));
        }
        a.page = 10;
        a.on_key(key(KeyCode::PageUp));
        assert_eq!(a.active_buf().scroll, 5);
        a.on_net(1, chat("bob!b@h", "#a", "newer"));
        assert_eq!(a.active_buf().scroll, 6);
        a.on_key(key(KeyCode::PageDown));
        a.on_key(key(KeyCode::PageDown));
        assert_eq!(a.active_buf().scroll, 0);
    }

    #[test]
    fn quitting_says_goodbye_to_every_live_network_and_exits() {
        let mut a = online();
        a.take_out();
        a.settings.quit_msg = "Bye".into();
        a.on_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL));
        assert_eq!(a.take_out(), vec![Out::Quit(1, Some("Bye".into())), Out::Exit]);
    }

    fn in_rust(a: &mut App) {
        a.on_net(1, Event::Join { channel: "#rust".into(), nick: "me".into(), account: None, realname: None });
        a.take_out();
    }

    #[test]
    fn a_highlight_marks_the_window_colours_the_text_and_can_ring_the_bell() {
        let mut a = online();
        in_rust(&mut a);
        type_line(&mut a, "/highlight add -color teal needle");
        let out = a.take_out();
        assert!(out.iter().any(|o| matches!(o, Out::SaveLists(l) if l.highlights.len() == 1)), "the rule is saved");
        a.select(0);
        a.on_net(1, chat("bob!b@h", "#rust", "look at this needle here"));
        let rust = a.find(1, "#rust").unwrap();
        assert!(a.bufs[rust].mention, "a rule counts like a mention for the window list");
        let line = a.bufs[rust].lines.last().unwrap();
        assert!(line.hit && !line.spans.is_empty());
        assert!(line.spans.iter().any(|s| s.text == "needle" && s.style.fg.is_some()), "the word has the rule's colour: {:?}", line.spans);
        assert!(!a.take_out().contains(&Out::Bell), "no bell while it is off");
        type_line(&mut a, "/bell on");
        a.on_net(1, chat("bob!b@h", "#rust", "another needle"));
        assert!(a.take_out().contains(&Out::Bell));
        // a rule that is silent does not ring, and our own lines are never highlighted
        type_line(&mut a, "/highlight add -sound off quiet");
        a.take_out();
        a.on_net(1, chat("bob!b@h", "#rust", "so quiet"));
        assert!(!a.take_out().contains(&Out::Bell));
        a.on_net(1, chat("me!me@h", "#rust", "my needle"));
        assert!(!a.bufs[rust].lines.last().unwrap().hit);
        // a rule that is limited to another channel does nothing here
        type_line(&mut a, "/highlight add -in #other elsewhere");
        a.on_net(1, chat("bob!b@h", "#rust", "elsewhere"));
        assert!(!a.bufs[rust].lines.last().unwrap().hit);
    }

    #[test]
    fn ignoring_someone_tells_every_connection_and_new_ones() {
        let mut a = online();
        a.take_out();
        type_line(&mut a, "/ignore troll -notice");
        let out = a.take_out();
        let rules = out.iter().find_map(|o| if let Out::SetIgnores(r) = o { Some(r.clone()) } else { None }).expect("the connections are told");
        assert_eq!(rules.len(), 1);
        assert!(rules[0].notices && !rules[0].messages);
        assert!(out.iter().any(|o| matches!(o, Out::SaveLists(l) if l.ignores.len() == 1)));
        // a connection made now starts with the rules, and with the buddies
        type_line(&mut a, "/buddy add alice");
        a.take_out();
        a.connect(ServerSpec::new("two.test", 6697, true), vec![]);
        match &a.take_out()[0] {
            Out::Connect { ignores, watch, .. } => {
                assert_eq!(ignores.len(), 1);
                assert_eq!(watch, &["alice".to_string()]);
            }
            other => panic!("{other:?}"),
        }
        type_line(&mut a, "/unignore troll");
        assert!(a.take_out().iter().any(|o| matches!(o, Out::SetIgnores(r) if r.is_empty())));
    }

    #[test]
    fn buddies_are_watched_announced_and_listed() {
        let mut a = online();
        a.take_out();
        type_line(&mut a, "/buddy add alice Work");
        assert!(a.take_out().iter().any(|o| matches!(o, Out::Watch(n) if n == &["alice".to_string()])));
        // the first report after connecting is not announced, a change is
        a.on_net(1, Event::Presence { nick: "Alice".into(), online: true, mask: None, announce: false });
        let status = a.status_of(1);
        assert!(!texts(&a, status).iter().any(|t| t.contains("Alice is")));
        type_line(&mut a, "/buddy");
        assert!(texts(&a, a.active).iter().any(|t| t.contains("alice [Work]: online on irc.test")), "{:?}", texts(&a, a.active));
        a.on_net(1, Event::Presence { nick: "Alice".into(), online: false, mask: None, announce: true });
        assert!(texts(&a, status).iter().any(|t| t == "Alice is offline (irc.test)"));
        type_line(&mut a, "/buddy");
        assert!(texts(&a, a.active).iter().any(|t| t.contains("alice [Work]: offline")));
        // coming online while looking at another window of that network says so there too
        in_rust(&mut a);
        type_line(&mut a, "/bell on");
        a.take_out();
        a.on_net(1, Event::Presence { nick: "alice".into(), online: true, mask: None, announce: true });
        assert_eq!(texts(&a, a.active).last().unwrap(), "alice is online (irc.test)");
        assert!(a.take_out().contains(&Out::Bell));
        // a disconnect forgets who was online
        a.on_net(1, Event::Disconnected { reason: "gone".into() });
        assert!(a.net(1).unwrap().online.is_empty());
    }

    #[test]
    fn list_commands_report_mistakes_in_the_window() {
        let mut a = online();
        a.take_out();
        type_line(&mut a, "/highlight add -r (broken");
        assert_eq!(a.active_buf().lines.last().unwrap().kind, LineKind::Error);
        type_line(&mut a, "/ignore del 4");
        assert!(a.active_buf().lines.last().unwrap().text.contains("no number 4"));
        type_line(&mut a, "/bell maybe");
        assert!(a.active_buf().lines.last().unwrap().text.contains("Usage"));
        assert!(a.take_out().is_empty(), "a mistake changes and saves nothing");
    }

    fn type_secret(a: &mut App, s: &str) {
        for c in s.chars() {
            a.on_key(key(KeyCode::Char(c)));
        }
        a.on_key(key(KeyCode::Enter));
    }

    fn all_text(a: &App) -> String {
        (0..a.bufs.len()).flat_map(|i| texts(a, i)).collect::<Vec<_>>().join("\n")
    }

    fn connects(out: &[Out]) -> Vec<&Out> {
        out.iter().filter(|o| matches!(o, Out::Connect { .. })).collect()
    }

    #[test]
    fn a_sasl_login_asks_for_the_password_hidden_and_connects_with_it() {
        let mut a = app();
        type_line(&mut a, "/server irc.test -sasl alice");
        assert!(connects(&a.take_out()).is_empty(), "nothing is sent before the password is known");
        assert_eq!(a.net(1).unwrap().state, NetState::Idle);
        let (label, shown) = a.prompt_view().unwrap();
        assert_eq!(label, "SASL password for alice on irc.test: ");
        for c in "hunter2".chars() {
            a.on_key(key(KeyCode::Char(c)));
        }
        assert_eq!(a.prompt_view().unwrap().1, "*******", "was {shown:?}, now hidden");
        a.on_key(key(KeyCode::Backspace));
        assert_eq!(a.prompt_view().unwrap().1, "******");
        a.on_key(key(KeyCode::Char('2')));
        a.on_key(key(KeyCode::Enter));
        let out = a.take_out();
        match &out[0] {
            Out::Connect { sasl: Some((account, pw)), password: None, tls: true, .. } => {
                assert_eq!(account, "alice");
                assert_eq!(pw.expose(), "hunter2");
            }
            other => panic!("{other:?}"),
        }
        assert!(a.prompt_view().is_none());
        assert_eq!(a.net(1).unwrap().state, NetState::Connecting);
        // it is never shown, in any window or in the debug text of what is passed on
        assert!(!all_text(&a).contains("hunter2"));
        assert!(!format!("{out:?}").contains("hunter2"));
        assert!(a.input.text().is_empty(), "and it did not go through the input line");
    }

    #[test]
    fn escape_cancels_and_an_empty_sasl_password_is_asked_again() {
        let mut a = app();
        type_line(&mut a, "/server irc.test -sasl alice");
        a.on_key(key(KeyCode::Enter));
        assert!(a.prompt_view().is_some(), "an empty answer is not accepted");
        assert!(all_text(&a).contains("Enter the SASL password for alice"));
        a.on_key(key(KeyCode::Char('x')));
        a.on_key(key(KeyCode::Esc));
        assert!(a.prompt_view().is_none());
        assert!(connects(&a.take_out()).is_empty());
        assert!(all_text(&a).contains("Connection cancelled."));
        assert_eq!(a.net(1).unwrap().state, NetState::Idle);
        // asking again works, the window is used again
        type_line(&mut a, "/server irc.test -sasl alice");
        type_secret(&mut a, "pw");
        assert_eq!(connects(&a.take_out()).len(), 1);
        assert_eq!(a.nets.len(), 1);
    }

    #[test]
    fn a_login_and_a_server_password_are_asked_in_turn() {
        let mut a = app();
        type_line(&mut a, "/server irc.test -sasl alice -pass");
        assert!(a.prompt_view().unwrap().0.starts_with("SASL password"));
        type_secret(&mut a, "one");
        assert!(a.take_out().is_empty(), "still one question to go");
        assert!(a.prompt_view().unwrap().0.starts_with("Server password"));
        type_secret(&mut a, "two");
        match &a.take_out()[0] {
            Out::Connect { sasl: Some((_, s)), password: Some(p), .. } => assert_eq!((s.expose(), p.expose()), ("one", "two")),
            other => panic!("{other:?}"),
        }
        // the server password may be left out
        type_line(&mut a, "/disconnect");
        let mut b = app();
        type_line(&mut b, "/server irc.test -pass");
        a.take_out();
        b.on_key(key(KeyCode::Enter));
        match &b.take_out()[0] {
            Out::Connect { password: None, sasl: None, .. } => {}
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_password_over_plain_text_needs_a_yes_first() {
        let mut a = app();
        type_line(&mut a, "/server irc.test -plain -sasl alice");
        let (label, _) = a.prompt_view().unwrap();
        assert!(label.contains("not encrypted") && label.ends_with("(y/N) "), "{label}");
        type_secret(&mut a, "n");
        assert!(a.prompt_view().is_none() && connects(&a.take_out()).is_empty(), "anything but yes stops it");
        type_line(&mut a, "/server irc.test -plain -sasl alice");
        type_secret(&mut a, "y");
        assert!(a.prompt_view().unwrap().0.starts_with("SASL password"));
        type_secret(&mut a, "pw");
        assert_eq!(connects(&a.take_out()).len(), 1);
    }

    #[test]
    fn the_settings_file_names_the_login_for_a_host_and_networks_ask_one_after_another() {
        let mut s = Settings::default();
        s.nick = "me".into();
        s.connects = vec![
            crate::config::Connect { host: "one.test".into(), port: 6697, tls: true, join: vec!["#a".into()], sasl: Some("alice".into()), ask_pass: false },
            crate::config::Connect { host: "two.test".into(), port: 6697, tls: true, join: vec![], sasl: Some("bob".into()), ask_pass: false },
            crate::config::Connect { host: "three.test".into(), port: 6697, tls: true, join: vec![], sasl: None, ask_pass: false },
        ];
        let mut a = App::new(s, Lists::default());
        a.autoconnect();
        let out = a.take_out();
        assert_eq!(connects(&out).len(), 1, "the network with no login connects at once");
        assert!(a.prompt_view().unwrap().0.contains("alice on one.test"));
        type_secret(&mut a, "pw1");
        assert!(a.prompt_view().unwrap().0.contains("bob on two.test"), "the next one asks only when the first is done");
        type_secret(&mut a, "pw2");
        let out = a.take_out();
        assert_eq!(connects(&out).len(), 2);
        // /server with just the host picks the login up from the file
        a.on_net(1, Event::Disconnected { reason: "x".into() });
        a.select(a.bufs.iter().position(|b| b.net == 1).unwrap());
        type_line(&mut a, "/server ONE.test");
        assert!(a.prompt_view().unwrap().0.contains("alice on ONE.test"));
    }

    #[test]
    fn pasting_goes_to_the_question_and_ctrl_q_still_quits() {
        let mut a = app();
        type_line(&mut a, "/server irc.test -sasl alice");
        a.on_paste("secret\nline");
        assert_eq!(a.prompt_view().unwrap().1.len(), "secretline".len());
        assert!(a.input.text().is_empty());
        a.on_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL));
        assert!(a.take_out().contains(&Out::Exit));
    }

    /// A network that logged in with SASL and sits in #rust.
    fn logged_in() -> App {
        let mut a = app();
        type_line(&mut a, "/server irc.test -sasl alice");
        type_secret(&mut a, "hunter2");
        a.take_out();
        a.on_net(1, Event::Registered { nick: "me".into() });
        a.on_net(1, Event::Join { channel: "#rust".into(), nick: "me".into(), account: None, realname: None });
        a.take_out();
        a
    }

    fn retry_of(out: &[Out]) -> Option<(u32, std::time::Duration)> {
        out.iter().find_map(|o| if let Out::Retry { generation, delay, .. } = o { Some((*generation, *delay)) } else { None })
    }

    #[test]
    fn a_lost_connection_is_retried_with_the_same_login_and_the_channels_come_back() {
        let mut a = logged_in();
        a.on_net(1, Event::Disconnected { reason: "Ping timeout".into() });
        let out = a.take_out();
        let (generation, delay) = retry_of(&out).expect("a retry is planned");
        assert!((4..=6).contains(&delay.as_secs()), "the first delay is about 5 s: {delay:?}");
        assert_eq!(a.net(1).unwrap().state, NetState::Reconnecting);
        assert!(texts(&a, a.find(1, "#rust").unwrap()).iter().any(|t| t.starts_with("Reconnecting in") && t.contains("attempt 1 of 15")));
        // the timer runs out
        a.on_retry(1, generation);
        match &a.take_out()[0] {
            Out::Connect { sasl: Some((account, pw)), host, .. } => {
                assert_eq!((account.as_str(), pw.expose(), host.as_str()), ("alice", "hunter2", "irc.test"), "no question is asked again");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(a.net(1).unwrap().state, NetState::Connecting);
        assert!(a.prompt_view().is_none());
        // once logged in again, the channels that were open are joined
        a.on_net(1, Event::Registered { nick: "me".into() });
        assert_eq!(sent(a.take_out()), ["JOIN #rust"]);
        assert!(!all_text(&a).contains("hunter2"));
    }

    #[test]
    fn the_delays_grow_and_in_the_end_it_gives_up_and_forgets_the_login() {
        let mut a = logged_in();
        let mut last_delay = std::time::Duration::ZERO;
        for attempt in 1..=15 {
            a.on_net(1, Event::Disconnected { reason: "refused".into() });
            let (generation, delay) = retry_of(&a.take_out()).unwrap_or_else(|| panic!("attempt {attempt} is planned"));
            if attempt <= 4 {
                assert!(delay > last_delay.mul_f64(1.2), "{attempt}: {delay:?} after {last_delay:?}");
            }
            last_delay = delay;
            a.on_retry(1, generation);
            a.take_out();
        }
        a.on_net(1, Event::Disconnected { reason: "refused".into() });
        assert!(retry_of(&a.take_out()).is_none(), "after 15 attempts it stops");
        assert_eq!(a.net(1).unwrap().state, NetState::Offline);
        assert!(all_text(&a).contains("Giving up after 15 attempts"));
        assert!(a.net(1).unwrap().last.is_none(), "the password is forgotten");
    }

    #[test]
    fn disconnecting_stops_everything_and_forgets_the_password() {
        // while waiting for a retry
        let mut a = logged_in();
        a.on_net(1, Event::Disconnected { reason: "gone".into() });
        let (generation, _) = retry_of(&a.take_out()).unwrap();
        type_line(&mut a, "/disconnect");
        assert_eq!(a.net(1).unwrap().state, NetState::Offline);
        assert!(all_text(&a).contains("Reconnecting cancelled."));
        a.on_retry(1, generation);
        assert!(a.take_out().is_empty(), "the timer that was already running does nothing");
        assert!(a.net(1).unwrap().last.is_none());
        // while connected: the QUIT goes out, and the drop that follows is not retried
        let mut b = logged_in();
        type_line(&mut b, "/disconnect");
        assert!(matches!(b.take_out().as_slice(), [Out::Quit(1, _)]));
        b.on_net(1, Event::Disconnected { reason: "Client Quit".into() });
        assert!(retry_of(&b.take_out()).is_none());
        assert!(b.net(1).unwrap().last.is_none());
        // a new /server afterwards asks again
        type_line(&mut b, "/server irc.test -sasl alice");
        assert!(b.prompt_view().is_some());
    }

    #[test]
    fn a_server_that_never_worked_is_not_retried_and_a_new_server_command_cancels_a_retry() {
        let mut a = app();
        type_line(&mut a, "/server irc.test");
        a.take_out();
        a.on_net(1, Event::Disconnected { reason: "Connection refused".into() });
        assert!(retry_of(&a.take_out()).is_none(), "it never registered");
        let mut b = online();
        b.take_out();
        b.on_net(1, Event::Disconnected { reason: "gone".into() });
        let (generation, _) = retry_of(&b.take_out()).unwrap();
        type_line(&mut b, "/server other.test");
        b.take_out();
        b.on_retry(1, generation);
        assert!(b.take_out().is_empty(), "the old timer is stale");
        assert_eq!(b.nets.len(), 1, "the waiting window is used for the new server");
    }

    #[test]
    fn a_refused_password_is_forgotten_but_the_connection_goes_on() {
        let mut a = logged_in();
        a.on_net(1, Event::SaslResult { ok: false, text: "SASL authentication failed".into() });
        assert!(a.net(1).unwrap().last.as_ref().unwrap().sasl.is_none());
        assert!(all_text(&a).contains("The password is forgotten"));
        a.on_net(1, Event::Disconnected { reason: "x".into() });
        let (generation, _) = retry_of(&a.take_out()).unwrap();
        a.on_retry(1, generation);
        match &a.take_out()[0] {
            Out::Connect { sasl: None, .. } => {}
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn numerics_and_errors_are_shown() {
        let mut a = online();
        a.on_net(1, Event::Numeric { code: 372, params: vec!["- Welcome".into()] });
        assert_eq!(texts(&a, a.status_of(1)).last().unwrap(), "- Welcome");
        a.on_net(1, Event::Join { channel: "#a".into(), nick: "me".into(), account: None, realname: None });
        a.on_net(1, Event::Numeric { code: 401, params: vec!["ghost".into(), "No such nick".into()] });
        let last = a.active_buf().lines.last().unwrap();
        assert_eq!((last.kind, last.text.as_str()), (LineKind::Error, "ghost No such nick"));
        a.on_net(1, Event::Ctcp { source: src("x!y@z"), target: "me".into(), ctcp: Ctcp { command: "VERSION".into(), args: String::new() }, reply: false });
        assert!(a.active_buf().lines.last().unwrap().text.contains("VERSION"));
    }
}
