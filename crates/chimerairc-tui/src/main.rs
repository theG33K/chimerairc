//! ChimeraIRC for the terminal.
//!
//! The protocol, TLS, SASL, IRCv3 and the rest live in `chimerairc-core`, the same engine the Windows program
//! uses; this crate is the screen, the keys and the commands.

mod app;
mod clock;
mod command;
mod config;
mod input;
mod listcmd;
mod lists;
mod text;
mod ui;

use app::{App, NetId, Out};
use chimerairc_core::{net, Config, Event};
use ratatui::crossterm::event::{self, DisableBracketedPaste, DisableFocusChange, EnableBracketedPaste, EnableFocusChange, Event as TermEvent, KeyEvent, KeyEventKind};
use ratatui::crossterm::execute;
use std::collections::HashMap;
use std::io::{self, Write};
use std::time::Duration;
use tokio::sync::mpsc;

enum Msg {
    Key(KeyEvent),
    Paste(String),
    Redraw,
    Net(NetId, Event),
    /// A reconnect timer ran out (connection, generation).
    Retry(NetId, u32),
    /// About once a second.
    Tick,
    /// The terminal gained (true) or lost (false) the user's attention.
    Focus(bool),
}

const USAGE: &str = "ChimeraIRC (terminal)

Usage: chimerairc-tui [options] [host[:port]]

  --plain          connect without TLS (TLS on port 6697 is the default)
  --sasl <account> log in with this SASL account (the password is asked for)
  --ask-password   ask for a server password
  --nick <nick>    nickname to use
  --user <name>    user name (ident) to use
  --join <list>    channels to join, e.g. #rust,#linux
  -h, --help       this text
  -V, --version    the version

Settings are read from ~/.config/chimerairc/tui.ini; see the README. Inside the program, /help lists the commands.";

struct Args {
    host: Option<String>,
    plain: bool,
    sasl: Option<String>,
    ask_password: bool,
    nick: Option<String>,
    user: Option<String>,
    join: Vec<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args { host: None, plain: false, sasl: None, ask_password: false, nick: None, user: None, join: Vec::new() };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("chimerairc-tui {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--plain" => a.plain = true,
            "--sasl" => a.sasl = Some(it.next().ok_or("--sasl needs the account name")?),
            "--ask-password" => a.ask_password = true,
            "--nick" => a.nick = Some(it.next().ok_or("--nick needs a value")?),
            "--user" => a.user = Some(it.next().ok_or("--user needs a value")?),
            "--join" => a.join = it.next().ok_or("--join needs a value")?.split(',').filter(|c| !c.is_empty()).map(command::channel_name).collect(),
            s if s.starts_with('-') => return Err(format!("unknown option {s} (try --help)")),
            s => {
                if a.host.replace(s.to_owned()).is_some() {
                    return Err("only one server can be given on the command line (use /server for more)".into());
                }
            }
        }
    }
    Ok(a)
}

fn main() -> io::Result<()> {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("chimerairc-tui: {e}");
            std::process::exit(2);
        }
    };
    let mut settings = config::Settings::load();
    if let Some(n) = args.nick.filter(|n| !n.is_empty() && !n.contains(char::is_whitespace)) {
        if settings.user == settings.nick {
            settings.user = n.clone(); // the user name follows the nick unless it was chosen separately
        }
        settings.nick = n;
    }
    if let Some(u) = args.user.filter(|n| !n.is_empty() && !n.contains(char::is_whitespace)) {
        settings.user = u;
    }
    let mut app = App::new(settings, lists::Lists::load());
    // a server on the command line replaces the ones in the settings file
    let from_command_line = match &args.host {
        Some(h) => match command::parse(&format!(
            "/server {h}{}{}{}",
            if args.plain { " -plain" } else { "" },
            args.sasl.as_deref().map(|a| format!(" -sasl {a}")).unwrap_or_default(),
            if args.ask_password { " -pass" } else { "" }
        )) {
            command::Command::Server(spec) => Some(spec),
            command::Command::Bad(e) => {
                eprintln!("chimerairc-tui: {e}");
                std::process::exit(2);
            }
            _ => None,
        },
        None => None,
    };
    match from_command_line {
        Some(spec) => app.connect(spec, args.join),
        None => app.autoconnect(),
    }

    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    let (tx, rx) = mpsc::unbounded_channel::<Msg>();
    spawn_input_thread(tx.clone());

    let mut terminal = ratatui::init();
    let _ = execute!(io::stdout(), EnableBracketedPaste, EnableFocusChange);
    let result = run(&mut terminal, &mut app, &rt, tx, rx);
    let _ = execute!(io::stdout(), DisableBracketedPaste, DisableFocusChange);
    ratatui::restore();
    rt.shutdown_timeout(Duration::from_millis(200));
    result
}

fn spawn_input_thread(tx: mpsc::UnboundedSender<Msg>) {
    std::thread::spawn(move || loop {
        let msg = match event::read() {
            Ok(TermEvent::Key(k)) if k.kind != KeyEventKind::Release => Msg::Key(k),
            Ok(TermEvent::Paste(s)) => Msg::Paste(s),
            Ok(TermEvent::Resize(..)) => Msg::Redraw,
            Ok(TermEvent::FocusGained) => Msg::Focus(true),
            Ok(TermEvent::FocusLost) => Msg::Focus(false),
            Ok(_) => continue,
            Err(_) => break,
        };
        if tx.send(msg).is_err() {
            break;
        }
    });
}

fn run(
    terminal: &mut ratatui::DefaultTerminal,
    app: &mut App,
    rt: &tokio::runtime::Runtime,
    tx: mpsc::UnboundedSender<Msg>,
    mut rx: mpsc::UnboundedReceiver<Msg>,
) -> io::Result<()> {
    let mut clients: HashMap<NetId, net::Client> = HashMap::new();
    {
        let tx = tx.clone();
        rt.spawn(async move {
            let mut every_second = tokio::time::interval(Duration::from_secs(1));
            loop {
                every_second.tick().await;
                if tx.send(Msg::Tick).is_err() {
                    break;
                }
            }
        });
    }
    loop {
        if serve(app, rt, &tx, &mut clients) {
            // let the QUIT messages leave before the process ends
            std::thread::sleep(Duration::from_millis(400));
            return Ok(());
        }
        terminal.draw(|f| ui::draw(f, app))?;
        let Some(first) = rx.blocking_recv() else { return Ok(()) };
        let mut next = Some(first);
        while let Some(msg) = next {
            match msg {
                Msg::Key(k) => app.on_key(k),
                Msg::Paste(s) => app.on_paste(&s),
                Msg::Redraw => {}
                Msg::Retry(id, generation) => app.on_retry(id, generation),
                Msg::Tick => app.on_tick(),
                Msg::Focus(on) => app.set_focus(on),
                Msg::Net(id, ev) => {
                    let gone = matches!(ev, Event::Disconnected { .. });
                    app.on_net(id, ev);
                    if gone {
                        clients.remove(&id);
                    }
                }
            }
            next = rx.try_recv().ok();
        }
    }
}

/// Carry out what the program asked for; true when it asked to end.
fn serve(app: &mut App, rt: &tokio::runtime::Runtime, tx: &mpsc::UnboundedSender<Msg>, clients: &mut HashMap<NetId, net::Client>) -> bool {
    let mut exit = false;
    for out in app.take_out() {
        match out {
            Out::Connect { net: id, host, port, tls, nick, user, realname, ignores, watch, sasl, password } => {
                let mut cfg = Config::new(&host, &nick);
                cfg.port = port;
                cfg.tls = tls;
                cfg.user = user;
                cfg.realname = realname;
                cfg.ignores = ignores;
                cfg.sasl = sasl.map(|(account, pw)| (account, pw.expose().to_owned()));
                cfg.password = password.map(|pw| pw.expose().to_owned());
                let (client, mut events) = {
                    let _guard = rt.enter();
                    net::spawn(cfg)
                };
                if !watch.is_empty() {
                    client.watch(watch);
                }
                clients.insert(id, client);
                let tx = tx.clone();
                rt.spawn(async move {
                    while let Some(e) = events.recv().await {
                        if tx.send(Msg::Net(id, e)).is_err() {
                            break;
                        }
                    }
                });
            }
            Out::Send(id, m) => {
                if let Some(c) = clients.get(&id) {
                    c.send(m);
                }
            }
            Out::SetIgnores(rules) => {
                for c in clients.values() {
                    c.set_ignores(rules.clone());
                }
            }
            Out::Watch(nicks) => {
                for c in clients.values() {
                    c.watch(nicks.clone());
                }
            }
            Out::SaveLists(l) => {
                if let Err(e) = l.save() {
                    app.error(&format!("The lists could not be saved: {e}"));
                }
            }
            Out::Retry { net: id, generation, delay } => {
                let tx = tx.clone();
                rt.spawn(async move {
                    tokio::time::sleep(delay).await;
                    let _ = tx.send(Msg::Retry(id, generation));
                });
            }
            Out::SendLabeled(id, message, label) => {
                if let Some(c) = clients.get(&id) {
                    c.send_labeled(message, &label);
                }
            }
            Out::Reply { net: id, target, msgid, text } => {
                if let Some(c) = clients.get(&id) {
                    c.reply(&target, &msgid, &text);
                }
            }
            Out::React { net: id, target, msgid, emoji, remove } => {
                if let Some(c) = clients.get(&id) {
                    c.react(&target, &msgid, &emoji, remove);
                }
            }
            Out::AskMarker(id, target) => {
                if let Some(c) = clients.get(&id) {
                    c.read_marker(&target, None);
                }
            }
            Out::MarkRead { net: id, target, time } => {
                if let Some(c) = clients.get(&id) {
                    c.read_marker(&target, Some(&time));
                }
            }
            Out::Metadata(id, params) => {
                if let Some(c) = clients.get(&id) {
                    c.metadata(&params.iter().map(String::as_str).collect::<Vec<_>>());
                }
            }
            Out::Bell => {
                let _ = io::stdout().write_all(b"").and_then(|()| io::stdout().flush());
            }
            Out::Quit(id, why) => {
                if let Some(c) = clients.get(&id) {
                    c.quit(why.as_deref());
                }
            }
            Out::Exit => exit = true,
        }
    }
    exit
}
