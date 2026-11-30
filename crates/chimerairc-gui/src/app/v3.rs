//! The program's side of invitations, labeled replies, message replies and reactions. The bookkeeping is in `ircv3.rs`.

use super::*;
use crate::ircv3;
use crate::script::Val;

/// The lower-case name that identifies a window's conversation: the channel, or the other person.
pub(super) fn conversation_key(target: &str, other_party: &str) -> String {
    if is_channel(target) { target.to_lowercase() } else { other_party.to_lowercase() }
}

/// Learn what the server can do.
pub(super) fn caps(conn: u32, enabled: &[String]) {
    with(|a| {
        if let Some(c) = a.conns.get_mut(&conn) {
            c.v3.labeled = enabled.iter().any(|e| e == "labeled-response");
            c.v3.metadata = enabled.iter().any(|e| e == "draft/metadata-2");
            c.v3.tags = enabled.iter().any(|e| e == "message-tags");
        }
    });
}

/// The events that follow answer the command with this label (or, with `None`, no longer do).
pub(super) fn label(conn: u32, label: Option<String>) {
    with(|a| {
        if let Some(c) = a.conns.get_mut(&conn) {
            c.v3.set_scope(label);
        }
    });
}

/// The window a numeric reply should go to: where the command was typed, if the server labels its answers.
pub(super) fn answer_window(conn: u32) -> Option<isize> {
    let h = with(|a| a.conns.get(&conn).and_then(|c| c.v3.scope_window()))?;
    ui::child(hw(h)).is_some().then_some(h)
}

/// Send a command typed in window `h`; where the server labels its answers they come back to that window.
pub(super) fn send_from(h: HWND, conn: u32, m: Message) {
    let sent = with(|a| {
        let c = a.conns.get_mut(&conn)?;
        if !c.v3.labeled {
            return None;
        }
        let label = c.v3.new_label(raw(h));
        Some(c.client.as_ref()?.send_labeled(m.clone(), &label))
    });
    if sent.is_none() {
        send(conn, m);
    }
}

/// Remember a message so it can be replied to; returns the text that goes before the message (the reply context)
/// when it is a reply.
pub(super) fn note_chat(conn: u32, key: &str, nick: &str, text: &str, msgid: Option<&str>, reply_to: Option<&str>) -> Option<String> {
    with(|a| {
        let c = a.conns.get_mut(&conn)?;
        let ctx = reply_to.map(|r| ircv3::reply_context(c.v3.find(key, r)));
        if let Some(id) = msgid {
            c.v3.remember(key, id, nick, text);
        }
        ctx
    })
}

/// `INVITE`: someone invited us, or (with `invite-notify`) someone else to a channel we are in.
pub(super) fn on_invite(conn: u32, me: &str, by: &str, nick: &str, channel: &str) {
    if eq_ic(by, me) {
        return; // our own invitation: the server's confirmation (341) tells us
    }
    let mine = eq_ic(nick, me);
    let (line, win) = if mine {
        (format!("* {by} has invited you to {channel} (type /join {channel} to accept)"), None)
    } else {
        (format!("* {by} has invited {nick} to {channel}"), window_for(conn, Kind::Channel, channel, false))
    };
    match win {
        Some(h) => print(h, &line),
        None => server_print(conn, &line),
    }
    if mine {
        play_sound("invite", "");
    }
    let fields = [("nick", Val::from(by)), ("invitee", Val::from(nick)), ("channel", Val::from(channel)), ("mine", Val::from(mine))];
    scripts::event(conn, win, channel, "invite", &fields);
}

/// Is the window `h` the one being read: the front window of the program in use?
fn being_read(h: Option<isize>) -> bool {
    h.is_some_and(|h| ui::active_child() == Some(hw(h))) && ui::app_is_foreground()
}

/// A message arrived (or was sent) in a conversation. Puts a "new messages" line before the first one that arrives
/// while the window is not being read, and keeps track of how far the conversation has been read.
pub(super) fn arrived(conn: u32, key: &str, win: Option<isize>, time: Option<&str>, from_me: bool) {
    let reading = from_me || being_read(win);
    let line = with(|a| {
        let c = a.conns.get_mut(&conn)?;
        c.v3.note_time(key, time);
        // our own message shows we are reading; it is told to the server by the next tick
        Some(c.v3.needs_unread_line(key, reading))
    });
    if line == Some(true) {
        if let Some(h) = win {
            print_k(h, LineKind::Info, "* ---------- new messages ----------");
        }
    }
}

/// The server told us where a conversation was read up to.
pub(super) fn marker(conn: u32, target: &str, time: Option<String>) {
    let key = conversation_key(target, target);
    with(|a| {
        if let Some(c) = a.conns.get_mut(&conn) {
            c.v3.set_marker(&key, time.as_deref());
        }
    });
}

/// Ask where `target` was last read (when a window is opened).
pub(super) fn ask_marker(conn: u32, target: &str) {
    with(|a| a.conns.get(&conn).and_then(|c| c.client.as_ref()).map(|c| c.read_marker(target, None)));
}

/// Where the "unread" line goes in `lines` of history for `target`: the index of the first unread line, if the
/// server's marker is known.
pub(super) fn unread_index(conn: u32, target: &str, times: &[Option<&str>]) -> Option<usize> {
    let key = conversation_key(target, target);
    let marker = with(|a| a.conns.get(&conn).and_then(|c| c.v3.marker_at_open(&key).map(str::to_owned)))?;
    ircv3::first_unread(times, &marker)
}

/// A message of the conversation `target` has the time `time` (history lines count too).
pub(super) fn note_time(conn: u32, target: &str, time: &str) {
    let key = conversation_key(target, target);
    with(|a| {
        if let Some(c) = a.conns.get_mut(&conn) {
            c.v3.note_time(&key, Some(time));
        }
    });
}

/// About once a second: the conversation being read is now read; tell the server (so other devices know).
pub(super) fn read_tick() {
    if !ui::app_is_foreground() {
        return;
    }
    let Some((conn, name, kind)) = ui::active_child().and_then(|h| ui::child(h).map(|c| (c.conn, c.name.clone(), c.kind))) else { return };
    if !matches!(kind, Kind::Channel | Kind::Query) {
        return;
    }
    let key = name.to_lowercase();
    let time = with(|a| a.conns.get_mut(&conn).and_then(|c| c.v3.read_up_to(&key)));
    if let Some(t) = time {
        with(|a| a.conns.get(&conn).and_then(|c| c.client.as_ref()).map(|c| c.read_marker(&name, Some(&t))));
    }
}

/// Registered: subscribe to the keys we show, and give the server our own details.
pub(super) fn on_registered(conn: u32) {
    let has = with(|a| a.conns.get(&conn).is_some_and(|c| c.v3.metadata));
    if !has {
        return;
    }
    let mut sub = vec!["*".to_owned(), "SUB".to_owned()];
    sub.extend(crate::metadata::PROFILE_KEYS.iter().map(|(k, _)| (*k).to_owned()));
    let profile = settings().profile;
    with(|a| {
        if let Some(cl) = a.conns.get(&conn).and_then(|c| c.client.as_ref()) {
            cl.metadata(&sub.iter().map(String::as_str).collect::<Vec<_>>());
            for (k, v) in &profile {
                cl.metadata(&crate::metadata::set_params(k, v).iter().map(String::as_str).collect::<Vec<_>>());
            }
        }
    });
}

/// The profile dialog changed our details: tell the servers that keep them (only what changed).
pub(super) fn send_profile(new: &[(String, String)], old: &[(String, String)]) {
    let was = |k: &str| old.iter().find(|(x, _)| x == k).map(|(_, v)| v.trim().to_owned()).unwrap_or_default();
    with(|a| {
        for c in a.conns.values() {
            let (true, Some(cl)) = (c.v3.metadata, c.client.as_ref()) else { continue };
            for (k, v) in new {
                if was(k) != v.trim() {
                    cl.metadata(&crate::metadata::set_params(k, v).iter().map(String::as_str).collect::<Vec<_>>());
                }
            }
        }
    });
}

/// Where the answer to a metadata command goes: the window it was typed in, else the one a label leads back to.
fn answer_target(conn: u32) -> Option<isize> {
    answer_window(conn)
        .or_else(|| with(|a| a.conns.get(&conn).map(|c| c.v3.metadata_window)).filter(|h| *h != 0 && ui::child(hw(*h)).is_some()))
}

/// `/metadata ...`
pub(super) fn metadata_command(h: HWND, conn: u32, rest: &str) {
    // `show [nick]`: what we already know, without asking the server
    if let Some(arg) = rest.trim().strip_prefix("show") {
        let who = arg.trim();
        let (target, label) = if who.is_empty() { ("*", "you".to_owned()) } else { (who, who.to_owned()) };
        let all = with(|a| a.conns.get(&conn).map(|c| c.meta.all(target))).unwrap_or_default();
        if all.is_empty() {
            local(h, &format!("* Nothing is known about {label} yet (try /metadata list {who})."));
        }
        for (k, v) in all {
            local(h, &crate::metadata::value_line(target, &k, Some(&v)));
        }
        return;
    }
    let params = match crate::metadata::parse_command(rest) {
        Ok(p) => p,
        Err(e) => return local(h, &format!("* {e}")),
    };
    if !with(|a| a.conns.get(&conn).is_some_and(|c| c.client.is_some())) {
        return local(h, "* Not connected. Use /server <host>.");
    }
    if !with(|a| a.conns.get(&conn).is_some_and(|c| c.v3.metadata)) {
        return local(h, "* This server does not support metadata (it needs the draft/metadata-2 capability).");
    }
    with(|a| {
        if let Some(c) = a.conns.get_mut(&conn) {
            c.v3.metadata_window = raw(h);
        }
    });
    let refs: Vec<&str> = params.iter().map(String::as_str).collect();
    with(|a| a.conns.get(&conn).and_then(|c| c.client.as_ref()).map(|c| c.metadata(&refs)));
}

/// A metadata value: the answer to something asked, or a change announced by the server.
pub(super) fn on_metadata(conn: u32, me: &str, target: &str, key: &str, value: Option<String>, notified: bool) {
    let mine = target == "*" || eq_ic(target, me);
    let who = if mine { "*" } else { target };
    let (change, synced) = with(|a| {
        let c = a.conns.get_mut(&conn)?;
        let synced = c.registered_at.is_some_and(|t| t.elapsed().as_secs() > 20);
        Some((c.meta.set(who, key, value.as_deref()), synced))
    })
    .unwrap_or((crate::metadata::Change { old: None, new: value.clone() }, false));
    let removed = notified && value.is_none();
    let fields = [
        ("nick", Val::from(if mine { me } else { target })),
        ("key", Val::from(key)),
        ("value", Val::from(value.as_deref().unwrap_or(""))),
        ("removed", Val::from(removed)),
        ("notified", Val::from(notified)),
        ("mine", Val::from(mine)),
    ];
    if !notified {
        let line = crate::metadata::value_line(who, key, value.as_deref());
        match answer_target(conn) {
            Some(h) => print_k(h, LineKind::Info, &line),
            None => server_print(conn, &line),
        }
    } else if !mine && crate::metadata::ANNOUNCED_KEYS.contains(&key) && (change.old.is_some() || synced) {
        // the first values arrive in a burst after joining; later changes are worth a line in the windows of that person
        if let Some(line) = crate::metadata::change_line(target, key, &change) {
            for h in all_windows(conn) {
                if ui::has_member(hw(h), target) {
                    print_k(h, LineKind::Info, &line);
                }
            }
        }
    }
    scripts::event(conn, None, "", "metadata", &fields);
}

/// `FAIL`, `WARN` or `NOTE` from the server.
pub(super) fn on_standard_reply(conn: u32, kind: &str, command: &str, code: &str, text: &str) {
    let line = format!("* {kind} {command} {code}: {text}");
    let level = match kind {
        "FAIL" => LineKind::Error,
        "WARN" => LineKind::Notice,
        _ => LineKind::Info,
    };
    let win = if command.eq_ignore_ascii_case("METADATA") { answer_target(conn) } else { answer_window(conn) };
    match win {
        Some(h) => print_k(h, level, &line),
        None => match with(|a| a.conns.get(&conn).map(|c| c.server_win)).filter(|h| *h != 0) {
            Some(h) => print_k(h, level, &line),
            None => {}
        },
    }
}

/// A reaction was added (or taken back).
pub(super) fn on_react(conn: u32, me: &str, nick: &str, target: &str, msgid: &str, emoji: &str, remove: bool) {
    let mine = eq_ic(nick, me);
    // in a private chat the conversation is with the other person
    let other = if mine { target } else { nick };
    let key = conversation_key(target, other);
    let original = with(|a| a.conns.get(&conn).and_then(|c| c.v3.find(&key, msgid).cloned()));
    let line = ircv3::reaction_line(nick, mine, emoji, remove, original.as_ref());
    let win = if is_channel(target) { window_for(conn, Kind::Channel, target, false) } else { window_for(conn, Kind::Query, other, false) };
    match win {
        Some(h) => print_k(h, LineKind::Info, &line),
        None => server_print(conn, &format!("[{target}] {}", line.trim_start_matches("* "))),
    }
    let fields = [
        ("nick", Val::from(nick)),
        ("target", Val::from(target)),
        ("emoji", Val::from(emoji)),
        ("msgid", Val::from(msgid)),
        ("remove", Val::from(remove)),
        ("mine", Val::from(mine)),
    ];
    scripts::event(conn, win, target, "react", &fields);
}

fn conversation(h: HWND) -> Option<(Kind, u32, String)> {
    ui::child(h).map(|c| (c.kind, c.conn, c.name.clone())).filter(|(k, _, _)| matches!(k, Kind::Channel | Kind::Query))
}

fn echo_and_nick(conn: u32) -> (bool, String, bool) {
    with(|a| a.conns.get(&conn).map(|c| (c.echo, c.nick.clone(), c.client.is_some())).unwrap_or((false, String::new(), false)))
}

/// `/reply <nick> <text>`: answer that person's latest message in this window.
pub(super) fn reply_command(h: HWND, rest: &str) {
    let Some((_, conn, name)) = conversation(h) else {
        local(h, "* /reply works in a channel or a private chat window.");
        return;
    };
    let Some((nick, text)) = ircv3::split_nick_text(rest) else {
        local(h, "* Usage: /reply <nick> <text>   (answers that person's latest message in this window)");
        return;
    };
    let (echo, me, up) = echo_and_nick(conn);
    if !up {
        local(h, "* Not connected.");
        return;
    }
    let key = name.to_lowercase();
    let original = with(|a| a.conns.get(&conn).and_then(|c| c.v3.last_from(&key, nick).cloned()));
    let Some(original) = original else {
        local(h, &format!("* No recent message from {nick} with an id in this window; sending it as an ordinary message."));
        send_chat(h, conn, &name, "PRIVMSG", &format!("{nick}: {text}"));
        return;
    };
    let mut parts = split_text(text, 400).into_iter();
    let first = parts.next().unwrap_or(text);
    with(|a| a.conns.get(&conn).and_then(|c| c.client.as_ref()).map(|c| c.reply(&name, &original.msgid, first)));
    if !echo {
        let line = format!("<{me}> {} {first}", ircv3::reply_context(Some(&original)));
        print_k(raw(h), LineKind::Normal, &line);
    }
    for part in parts {
        send_chat(h, conn, &name, "PRIVMSG", part);
    }
}

/// `/react <nick> <emoji>` (or `/unreact`): react to that person's latest message in this window.
pub(super) fn react_command(h: HWND, rest: &str, remove: bool) {
    let verb = if remove { "unreact" } else { "react" };
    let Some((_, conn, name)) = conversation(h) else {
        local(h, &format!("* /{verb} works in a channel or a private chat window."));
        return;
    };
    let Some((nick, emoji)) = ircv3::split_nick_text(rest) else {
        local(h, &format!("* Usage: /{verb} <nick> <emoji>   (the reaction goes to that person's latest message in this window)"));
        return;
    };
    let (echo, me, up) = echo_and_nick(conn);
    if !up {
        local(h, "* Not connected.");
        return;
    }
    if !with(|a| a.conns.get(&conn).is_some_and(|c| c.v3.tags)) {
        local(h, "* This server does not support reactions (it needs the message-tags capability).");
        return;
    }
    let key = name.to_lowercase();
    let original = with(|a| a.conns.get(&conn).and_then(|c| c.v3.last_from(&key, nick).cloned()));
    let Some(original) = original else {
        local(h, &format!("* No recent message from {nick} with an id in this window to react to."));
        return;
    };
    let emoji = emoji.split_whitespace().next().unwrap_or(emoji);
    with(|a| a.conns.get(&conn).and_then(|c| c.client.as_ref()).map(|c| c.react(&name, &original.msgid, emoji, remove)));
    if !echo {
        print_k(raw(h), LineKind::Info, &ircv3::reaction_line(&me, true, emoji, remove, Some(&original)));
    }
}

/// The nick menu's "React": ask for the reaction (a thumbs up to start with), then send it.
pub(super) fn react_dialog(h: HWND, nick: &str) {
    let fields = [
        Field::note(&format!("React to {nick}'s latest message in this window. Write an emoji, for example 👍 ❤ 😂 🎉.")),
        Field::text("Reaction", "👍"),
    ];
    let Some(v) = dialogs::show(ui::frame(), &format!("React to {nick}"), &fields) else { return };
    let emoji = v[1].trim();
    if !emoji.is_empty() {
        react_command(h, &format!("{nick} {emoji}"), false);
    }
}

/// `/invite <nick> [#channel]`: the channel is the one of this window when not given.
pub(super) fn invite_command(h: HWND, kind: Kind, conn: u32, name: &str, rest: &str) {
    let mut words = rest.split_whitespace();
    let (Some(nick), channel) = (words.next(), words.next()) else {
        local(h, "* Usage: /invite <nick> [#channel]");
        return;
    };
    let channel = match channel {
        Some(c) => c.to_owned(),
        None if kind == Kind::Channel => name.to_owned(),
        None => {
            local(h, "* Say which channel: /invite <nick> #channel");
            return;
        }
    };
    if !with(|a| a.conns.get(&conn).is_some_and(|c| c.client.is_some())) {
        local(h, "* Not connected. Use /server <host>.");
        return;
    }
    send_from(h, conn, Message::new("INVITE", &[nick, &channel]));
}
