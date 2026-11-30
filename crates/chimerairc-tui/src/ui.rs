//! Drawing, in the style of WeeChat: a numbered window list on the left, a topic bar, the chat in columns (time, nick,
//! a rule, the text), a status bar and a prompt in the middle, and the nick list on the right.

use crate::app::{App, Buffer, Kind, Line, LineKind, NetState};
use crate::text;
use chimerairc_lists::buddies::{self, Buddy};
use chimerairc_proto::format as irc;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line as RLine, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;
use std::sync::OnceLock;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// The colour of the bars' rules and of the chosen window.
const RULE: Color = Color::Blue;
/// The background of the status bar.
const BAR: Color = Color::Indexed(236);
/// The nick column of the chat is this wide at least and at most.
const NICK_COLS: (usize, usize) = (6, 14);

/// The colour of a nick: the same one every time it is seen.
pub fn nick_color(nick: &str) -> Color {
    const PALETTE: [Color; 12] = [
        Color::Red,
        Color::Green,
        Color::Yellow,
        Color::Blue,
        Color::Magenta,
        Color::Cyan,
        Color::LightRed,
        Color::LightGreen,
        Color::LightYellow,
        Color::LightBlue,
        Color::LightMagenta,
        Color::LightCyan,
    ];
    let h = nick.to_lowercase().bytes().fold(5381u32, |h, b| h.wrapping_mul(33).wrapping_add(u32::from(b)));
    PALETTE[h as usize % PALETTE.len()]
}

/// The colour of a rank symbol in the nick list.
fn rank_color(sym: &str) -> Color {
    match sym {
        "~" => Color::LightMagenta,
        "&" => Color::Magenta,
        "@" => Color::LightRed,
        "%" => Color::LightYellow,
        "+" => Color::LightGreen,
        _ => Color::Reset,
    }
}

/// The nearest colour the terminal can show: the exact one where it does true colour, else the closest of the 256.
fn color(c: irc::Rgb) -> Color {
    static TRUE_COLOR: OnceLock<bool> = OnceLock::new();
    let truecolor = *TRUE_COLOR.get_or_init(|| std::env::var("COLORTERM").is_ok_and(|v| v == "truecolor" || v == "24bit"));
    if truecolor {
        Color::Rgb(c.0, c.1, c.2)
    } else {
        Color::Indexed(nearest_256(c))
    }
}

/// The index in the 256-colour palette (the 6x6x6 cube or the grey ramp) closest to `c`.
fn nearest_256(c: irc::Rgb) -> u8 {
    const LEVELS: [i32; 6] = [0, 95, 135, 175, 215, 255];
    let near = |v: u8| LEVELS.iter().enumerate().min_by_key(|(_, l)| (i32::from(v) - **l).abs()).map_or(0, |(i, _)| i);
    let (r, g, b) = (near(c.0), near(c.1), near(c.2));
    let cube = (16 + 36 * r + 6 * g + b) as u8;
    let cube_rgb = (LEVELS[r], LEVELS[g], LEVELS[b]);
    let grey = ((i32::from(c.0) + i32::from(c.1) + i32::from(c.2)) / 3 - 8).clamp(0, 230) / 10;
    let grey_level = 8 + grey * 10;
    let dist = |p: (i32, i32, i32)| (p.0 - i32::from(c.0)).pow(2) + (p.1 - i32::from(c.1)).pow(2) + (p.2 - i32::from(c.2)).pow(2);
    if dist((grey_level, grey_level, grey_level)) < dist(cube_rgb) {
        (232 + grey) as u8
    } else {
        cube
    }
}

/// `base` with what an IRC style (colours, bold, ...) adds to it.
fn span_style(base: Style, s: &irc::Style) -> Style {
    let mut st = base;
    // black on a dark terminal cannot be read, so a very dark text colour is left to the terminal
    if let Some(fg) = s.fg.filter(|c| u16::from(c.0) + u16::from(c.1) + u16::from(c.2) > 90 || s.bg.is_some()) {
        st = st.fg(color(fg));
    }
    if let Some(bg) = s.bg {
        st = st.bg(color(bg));
    }
    for (on, m) in [(s.bold, Modifier::BOLD), (s.italic, Modifier::ITALIC), (s.underline, Modifier::UNDERLINED), (s.strike, Modifier::CROSSED_OUT), (s.reverse, Modifier::REVERSED)] {
        if on {
            st = st.add_modifier(m);
        }
    }
    st
}

/// A line split into what goes in the nick column and what goes in the text column.
struct Parts {
    label: String,
    label_style: Style,
    runs: Vec<(String, Style)>,
}

/// What the nick column of a line says.
fn label_of(l: &Line) -> String {
    match l.kind {
        LineKind::Chat => l.nick.clone(),
        LineKind::Action => "*".into(),
        LineKind::Notice => format!("-{}-", l.nick),
        LineKind::Info => "--".into(),
        LineKind::Error => "!!".into(),
        LineKind::Join => "-->".into(),
        LineKind::Part => "<--".into(),
    }
}

/// The text of a line as styled runs (its formatting and highlights on top of `base`).
fn runs_of(l: &Line, base: Style) -> Vec<(String, Style)> {
    let base = match l.color {
        Some(c) => base.fg(color(c)),
        None => base,
    };
    if l.spans.is_empty() {
        vec![(l.text.clone(), base)]
    } else {
        l.spans.iter().map(|s| (s.text.clone(), span_style(base, &s.style))).collect()
    }
}

fn parts(l: &Line) -> Parts {
    let label = label_of(l);
    let nick = Style::new().fg(nick_color(&l.nick)).add_modifier(if l.mine { Modifier::BOLD } else { Modifier::empty() });
    let plain = |label_fg: Color, text_fg: Color| Parts { label: label.clone(), label_style: Style::new().fg(label_fg), runs: runs_of(l, Style::new().fg(text_fg)) };
    match l.kind {
        LineKind::Chat => {
            let base = if l.mention && !l.hit { Style::new().fg(Color::LightYellow).add_modifier(Modifier::BOLD) } else { Style::new() };
            Parts { label: label.clone(), label_style: nick, runs: runs_of(l, base) }
        }
        LineKind::Action => {
            let base = Style::new().fg(Color::Magenta).add_modifier(Modifier::ITALIC);
            let mut runs = vec![(format!("{} ", l.nick), base)];
            runs.extend(runs_of(l, base));
            Parts { label: label.clone(), label_style: Style::new().fg(Color::Magenta).add_modifier(Modifier::BOLD), runs }
        }
        LineKind::Notice => Parts { label: label.clone(), label_style: Style::new().fg(Color::Cyan), runs: runs_of(l, Style::new().fg(Color::Cyan)) },
        LineKind::Info => plain(Color::DarkGray, Color::Gray),
        LineKind::Error => plain(Color::Red, Color::Red),
        LineKind::Join => plain(Color::Green, Color::Green),
        LineKind::Part => plain(Color::Yellow, Color::Yellow),
    }
}

/// How wide the nick column should be for the recent lines of a window.
fn nick_width(lines: &[Line]) -> usize {
    let widest = lines.iter().rev().take(300).map(|l| label_of(l).width()).max().unwrap_or(0);
    widest.clamp(NICK_COLS.0, NICK_COLS.1)
}

/// `s` padded (or cut, with a `+` to show it) to exactly `width` columns.
fn fit(s: &str, width: usize) -> String {
    if s.width() <= width {
        format!("{s}{}", " ".repeat(width - s.width()))
    } else {
        format!("{}+", clip(s, width.saturating_sub(1)))
    }
}

/// `HHMM` for the time column (blank when there is no time).
fn time_cols(t: &str) -> String {
    let digits: String = t.chars().filter(char::is_ascii_digit).collect();
    if digits.len() == 4 {
        digits
    } else {
        "    ".into()
    }
}

/// The screen rows of one line of chat: `HHMM nick │ text`, the text wrapped under itself.
fn rows_for(l: &Line, width: usize, nick_cols: usize) -> Vec<RLine<'static>> {
    let prefix = 4 + 1 + nick_cols + 3;
    let avail = width.saturating_sub(prefix).max(8);
    let p = parts(l);
    let rule = Span::styled(" │ ", Style::new().fg(RULE));
    let mut out = Vec::new();
    for (i, row) in text::wrap_styled(&p.runs, avail).into_iter().enumerate() {
        let mut spans = Vec::new();
        if i == 0 {
            spans.push(Span::styled(time_cols(&l.time), Style::new().fg(Color::DarkGray)));
            spans.push(Span::raw(" "));
            spans.push(Span::styled(fit(&p.label, nick_cols), p.label_style));
        } else {
            spans.push(Span::raw(" ".repeat(4 + 1 + nick_cols)));
        }
        spans.push(rule.clone());
        spans.extend(row.into_iter().map(|(t, st)| Span::styled(t, st)));
        out.push(RLine::from(spans));
    }
    out
}

pub fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    let show_buffers = app.show_buffers && area.width >= 60;
    let show_nicks = app.show_nicks && area.width >= 80 && app.active_buf().kind == Kind::Channel;
    let list_w = app.bufs.iter().map(|b| b.name.width() + 9).max().unwrap_or(18).clamp(18, 30) as u16;
    let nick_w = app.active_buf().members.iter().map(|(s, n)| s.width() + n.width() + 2).max().unwrap_or(12).clamp(14, 24) as u16;
    let mut widths = Vec::new();
    if show_buffers {
        widths.push(Constraint::Length(list_w));
    }
    widths.push(Constraint::Min(20));
    if show_nicks {
        widths.push(Constraint::Length(nick_w));
    }
    let cols = Layout::horizontal(widths).split(area);
    let mut next = 0;
    if show_buffers {
        draw_buffers(f, cols[next], app);
        next += 1;
    }
    let center = cols[next];
    if show_nicks {
        draw_nicks(f, cols[next + 1], &mut app.bufs[app.active], &app.lists.buddies);
    }
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Min(1), Constraint::Length(1), Constraint::Length(1)]).split(center);
    draw_topic(f, rows[0], app);
    draw_chat(f, rows[1], app);
    draw_status(f, rows[2], app);
    draw_input(f, rows[3], app);
}

/// A mark in the last column of `area`'s first or last row, showing that there is more in that direction.
fn more(f: &mut Frame, area: Rect, top: bool, mark: &'static str) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let y = if top { area.y } else { area.y + area.height - 1 };
    f.render_widget(Paragraph::new(Span::styled(mark, Style::new().fg(Color::LightYellow).add_modifier(Modifier::BOLD))), Rect::new(area.x + area.width - 1, y, 1, 1));
}

fn draw_topic(f: &mut Frame, area: Rect, app: &App) {
    let b = app.active_buf();
    let text = match (&b.topic, b.kind) {
        (Some(t), _) => t.clone(),
        (None, Kind::Query) => format!("Conversation with {}", b.name),
        (None, _) => b.name.clone(),
    };
    let width = area.width as usize;
    let lead = format!("[{}] ", app.active + 1);
    let full = format!("{lead}{text}");
    let clipped = full.width() > width;
    let shown = fit(&clip(&full, width.saturating_sub(usize::from(clipped))), width);
    let bar = Style::new().bg(RULE).fg(Color::White);
    let lead_n = lead.chars().count().min(shown.chars().count());
    let (a, rest): (String, String) = (shown.chars().take(lead_n).collect(), shown.chars().skip(lead_n).collect());
    f.render_widget(Paragraph::new(RLine::from(vec![Span::styled(a, bar.add_modifier(Modifier::BOLD)), Span::styled(rest, bar)])), area);
    if clipped {
        f.render_widget(Paragraph::new(Span::styled("▸", bar.add_modifier(Modifier::BOLD))), Rect::new(area.x + area.width - 1, area.y, 1, 1));
    }
}

/// `s` cut to `width` columns.
fn clip(s: &str, width: usize) -> String {
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        let cw = c.width().unwrap_or(0);
        if w + cw > width {
            break;
        }
        out.push(c);
        w += cw;
    }
    out
}

fn draw_chat(f: &mut Frame, area: Rect, app: &mut App) {
    let (width, height) = (area.width as usize, area.height as usize);
    app.page = height;
    let b = &mut app.bufs[app.active];
    let nick_cols = nick_width(&b.lines);
    let need = height + b.scroll;
    let mut newest_first: Vec<RLine<'static>> = Vec::new();
    for l in b.lines.iter().rev() {
        let mut rows = rows_for(l, width, nick_cols);
        rows.reverse();
        newest_first.extend(rows);
        if newest_first.len() >= need {
            break;
        }
    }
    b.scroll = b.scroll.min(newest_first.len().saturating_sub(height));
    let end = (b.scroll + height).min(newest_first.len());
    let mut shown: Vec<RLine<'static>> = newest_first[b.scroll..end].to_vec();
    shown.reverse();
    let mut rows = vec![RLine::default(); height.saturating_sub(shown.len())];
    rows.extend(shown);
    f.render_widget(Paragraph::new(rows), area);
}

fn draw_buffers(f: &mut Frame, area: Rect, app: &App) {
    let block = Block::default().borders(Borders::RIGHT).border_style(Style::new().fg(RULE));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let width = inner.width as usize;
    let height = inner.height as usize;
    let start = (app.active + 1).saturating_sub(height);
    let mut rows: Vec<RLine<'static>> = Vec::new();
    for (i, b) in app.bufs.iter().enumerate().skip(start).take(height) {
        let state = app.net(b.net).map(|n| n.state);
        let indent = if b.kind == Kind::Status { "" } else { " " };
        let count = if b.unread > 0 { b.unread.to_string() } else { String::new() };
        let label = format!("{:>3}.{indent}{}", i + 1, b.name);
        let room = width.saturating_sub(count.width() + usize::from(!count.is_empty()));
        let left = fit(&label, room);
        let mut style = match (b.kind, state) {
            (Kind::Status, Some(NetState::Offline)) => Style::new().fg(Color::DarkGray),
            (Kind::Status, Some(NetState::Connecting | NetState::Reconnecting)) => Style::new().fg(Color::Yellow),
            (Kind::Status, _) => Style::new().add_modifier(Modifier::BOLD),
            (Kind::Channel, _) if !b.joined => Style::new().fg(Color::DarkGray),
            _ => Style::new(),
        };
        let mut count_style = Style::new().fg(Color::LightYellow).add_modifier(Modifier::BOLD);
        if b.mention {
            style = Style::new().fg(Color::LightMagenta).add_modifier(Modifier::BOLD);
            count_style = Style::new().fg(Color::LightMagenta).add_modifier(Modifier::BOLD);
        } else if b.unread > 0 {
            style = Style::new().fg(Color::LightYellow);
        }
        let chosen = Style::new().bg(RULE).fg(Color::White).add_modifier(Modifier::BOLD);
        if i == app.active {
            style = chosen;
            count_style = chosen;
        }
        let gap = if count.is_empty() { String::new() } else { " ".to_owned() };
        rows.push(RLine::from(vec![Span::styled(left, style), Span::styled(gap, style), Span::styled(count, count_style)]));
    }
    f.render_widget(Paragraph::new(rows), inner);
    if start > 0 {
        more(f, inner, true, "▲");
    }
    if start + height < app.bufs.len() {
        more(f, inner, false, "▼");
    }
}

fn draw_nicks(f: &mut Frame, area: Rect, b: &mut Buffer, buddy_list: &[Buddy]) {
    let block = Block::default().borders(Borders::LEFT).border_style(Style::new().fg(RULE));
    let inner = block.inner(area);
    f.render_widget(block, area);
    let height = inner.height as usize;
    b.nick_scroll = b.nick_scroll.min(b.members.len().saturating_sub(height));
    let mut rows: Vec<RLine<'static>> = Vec::new();
    for (sym, nick) in b.members.iter().skip(b.nick_scroll).take(height) {
        let pad = if sym.is_empty() { " ".to_owned() } else { sym.clone() };
        rows.push(RLine::from(vec![
            Span::styled(pad, Style::new().fg(rank_color(sym)).add_modifier(Modifier::BOLD)),
            Span::styled(clip(nick, (inner.width as usize).saturating_sub(1)), {
                // buddies stand out in the list
                let st = Style::new().fg(nick_color(nick));
                if buddies::find(buddy_list, nick).is_some() { st.add_modifier(Modifier::BOLD | Modifier::UNDERLINED) } else { st }
            }),
        ]));
    }
    f.render_widget(Paragraph::new(rows), inner);
    if b.nick_scroll > 0 {
        more(f, inner, true, "▲");
    }
    if b.nick_scroll + height < b.members.len() {
        more(f, inner, false, "▼");
    }
}

/// `[` text `]` with dim brackets.
fn bracketed(spans: &mut Vec<Span<'static>>, inner: Vec<Span<'static>>) {
    let dim = Style::new().fg(Color::DarkGray).bg(BAR);
    spans.push(Span::styled("[", dim));
    spans.extend(inner);
    spans.push(Span::styled("]", dim));
    spans.push(Span::styled(" ", Style::new().bg(BAR)));
}

fn draw_status(f: &mut Frame, area: Rect, app: &App) {
    let b = app.active_buf();
    let net = app.net(b.net);
    let base = Style::new().bg(BAR).fg(Color::Gray);
    let cyan = Style::new().bg(BAR).fg(Color::Cyan);
    let mut spans: Vec<Span<'static>> = Vec::new();
    bracketed(&mut spans, vec![Span::styled(crate::clock::now_hhmm(), base)]);
    bracketed(&mut spans, vec![Span::styled(app.bufs.len().to_string(), cyan)]);
    if let Some(n) = net {
        let state = match n.state {
            NetState::Online => Style::new().bg(BAR).fg(Color::LightGreen),
            NetState::Connecting | NetState::Reconnecting => Style::new().bg(BAR).fg(Color::Yellow),
            NetState::Offline | NetState::Idle => Style::new().bg(BAR).fg(Color::Red),
        };
        bracketed(&mut spans, vec![Span::styled(n.host.clone(), state)]);
    }
    spans.push(Span::styled(format!("{}:", app.active + 1), Style::new().bg(BAR).fg(Color::LightYellow).add_modifier(Modifier::BOLD)));
    spans.push(Span::styled(b.name.clone(), Style::new().bg(BAR).fg(Color::White).add_modifier(Modifier::BOLD)));
    if !b.modes.is_empty() {
        spans.push(Span::styled(format!("(+{})", b.modes), cyan));
    }
    if b.kind == Kind::Channel && b.joined {
        spans.push(Span::styled(format!(" {{{}}}", b.members.len()), base));
    }
    let busy: Vec<String> = app.bufs.iter().enumerate().filter(|(i, x)| *i != app.active && x.unread > 0).map(|(i, x)| format!("{}{}", i + 1, if x.mention { "!" } else { "" })).collect();
    if !busy.is_empty() {
        spans.push(Span::styled(format!("  [Act: {}]", busy.join(",")), Style::new().bg(BAR).fg(Color::LightYellow)));
    }
    let width = area.width as usize;
    let used: usize = spans.iter().map(|s| s.content.width()).sum();
    let right = if b.scroll > 0 { format!("-MORE({})- ", b.scroll) } else { String::new() };
    let gap = width.saturating_sub(used + right.width());
    spans.push(Span::styled(" ".repeat(gap), Style::new().bg(BAR)));
    spans.push(Span::styled(right, Style::new().bg(BAR).fg(Color::LightYellow).add_modifier(Modifier::BOLD)));
    f.render_widget(Paragraph::new(RLine::from(spans)).style(Style::new().bg(BAR)), area);
}

fn draw_input(f: &mut Frame, area: Rect, app: &App) {
    let b = app.active_buf();
    let nick = app.net(b.net).map(|n| n.nick.as_str()).unwrap_or(&app.settings.nick);
    let dim = Style::new().fg(Color::DarkGray);
    // a question (a password, say) takes over the line, and what is typed for it is not shown
    let asking = app.prompt_view();
    let prompt = match &asking {
        Some((label, _)) => vec![Span::styled(label.clone(), Style::new().fg(Color::LightYellow).add_modifier(Modifier::BOLD))],
        None => vec![
            Span::styled("[", dim),
            Span::styled(b.name.clone(), Style::new().fg(Color::Cyan)),
            Span::styled("][", dim),
            Span::styled(nick.to_owned(), Style::new().fg(Color::LightGreen)),
            Span::styled("] ", dim),
        ],
    };
    let prompt_w: usize = prompt.iter().map(|s| s.content.width()).sum();
    let width = (area.width as usize).saturating_sub(prompt_w).max(1);
    let (typed, at) = match &asking {
        Some((_, shown)) => (shown.clone(), shown.chars().count()),
        None => (app.input.text(), app.input.cursor()),
    };
    let chars: Vec<char> = typed.chars().collect();
    let cursor = at.min(chars.len());
    // scroll sideways so the cursor stays on screen
    let mut start = 0;
    while start < cursor && chars[start..cursor].iter().map(|c| c.width().unwrap_or(0)).sum::<usize>() >= width {
        start += 1;
    }
    let mut shown = String::new();
    let mut w = 0;
    for c in &chars[start..] {
        let cw = c.width().unwrap_or(0);
        if w + cw > width {
            break;
        }
        shown.push(*c);
        w += cw;
    }
    let x: usize = chars[start..cursor].iter().map(|c| c.width().unwrap_or(0)).sum();
    let mut spans = prompt;
    spans.push(Span::raw(shown));
    f.render_widget(Paragraph::new(RLine::from(spans)), area);
    f.set_cursor_position((area.x + (prompt_w + x) as u16, area.y));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;
    use crate::lists::Lists;
    use chimerairc_core::{ChatKind, Event};
    use chimerairc_proto::Source;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn screen(app: &mut App, w: u16, h: u16) -> Vec<String> {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| draw(f, app)).unwrap();
        let buf = t.backend().buffer().clone();
        (0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol().to_owned()).collect::<String>()).collect()
    }

    fn chat(from: &str, target: &str, text: &str) -> Event {
        Event::Chat { source: Source::parse(from), target: target.into(), text: text.into(), kind: ChatKind::Message, time: Some("2024-05-05T10:00:00.000Z".into()), msgid: None, reply_to: None }
    }

    fn joined_app() -> App {
        let mut s = Settings::default();
        s.nick = "me".into();
        let mut a = App::new(s, Lists::default());
        a.connect(crate::command::ServerSpec::new("irc.test", 6697, true), vec![]);
        a.on_net(1, Event::Registered { nick: "me".into() });
        a.on_net(1, Event::Join { channel: "#rust".into(), nick: "me".into(), account: None, realname: None });
        a.on_net(1, Event::Members { channel: "#rust".into(), members: vec![("@".into(), "op".into()), ("+".into(), "bob".into()), ("".into(), "me".into())] });
        a.on_net(1, Event::Topic { channel: "#rust".into(), topic: Some("All about Rust".into()) });
        a.on_net(1, chat("bob!b@h", "#rust", "hello there"));
        a
    }

    #[test]
    fn the_screen_has_a_numbered_window_list_topic_bar_chat_status_prompt_and_nicks() {
        let mut a = joined_app();
        let rows = screen(&mut a, 100, 20);
        let all = rows.join("\n");
        assert!(rows.iter().any(|r| r.contains("  2.irc.test")), "{all}");
        assert!(rows.iter().any(|r| r.contains("  3. #rust")), "{all}");
        assert!(rows[0].contains("[3] All about Rust"), "the topic bar: {}", rows[0]);
        let line = rows.iter().find(|r| r.contains("hello there")).expect("the chat line");
        assert!(line.contains("bob") && line.contains("│ hello there"), "nick, rule and text: {line}");
        assert!(rows.iter().any(|r| r.contains("@op")) && rows.iter().any(|r| r.contains("+bob")), "{all}");
        let status = &rows[18];
        assert!(status.contains("[irc.test]") && status.contains("3:#rust") && status.contains("{3}"), "{status}");
        assert!(rows[19].contains("[#rust][me]"), "the prompt: {}", rows[19]);
    }

    #[test]
    fn modes_unread_counts_and_activity_show_in_the_bars() {
        let mut a = joined_app();
        a.on_net(1, Event::Numeric { code: 324, params: vec!["#rust".into(), "+ntC".into()] });
        a.on_net(1, chat("carol!c@h", "me", "psst"));
        a.on_net(1, chat("carol!c@h", "me", "psst again"));
        let rows = screen(&mut a, 100, 20);
        assert!(rows[18].contains("3:#rust(+ntC)"), "{}", rows[18]);
        assert!(rows[18].contains("Act: 4!"), "a private message is a mention: {}", rows[18]);
        assert!(rows.iter().any(|r| r.contains("  4. carol") && r.contains(" 2")), "the count sits at the end of the row: {rows:#?}");
    }

    #[test]
    fn narrow_screens_drop_the_side_panels() {
        let mut a = joined_app();
        let all = screen(&mut a, 50, 12).join("\n");
        assert!(all.contains("│ hello there"), "{all}");
        assert!(!all.contains("@op") && !all.contains("irc.test\n"), "{all}");
    }

    #[test]
    fn what_is_typed_is_shown_and_long_lines_scroll_sideways() {
        let mut a = joined_app();
        a.input.insert_str("hi there");
        assert!(screen(&mut a, 100, 20)[19].contains("[#rust][me] hi there"));
        a.input.set(&format!("{}END", "x".repeat(200)));
        let row = &screen(&mut a, 100, 20)[19];
        assert!(row.contains("END"), "the end of a long line is in view: {row}");
    }

    #[test]
    fn a_password_prompt_hides_what_is_typed() {
        let mut a = joined_app();
        let mut spec = crate::command::ServerSpec::new("irc.two", 6697, true);
        spec.sasl = Some("alice".into());
        a.connect(spec, vec![]);
        for c in "hunter2".chars() {
            a.on_key(ratatui::crossterm::event::KeyEvent::new(ratatui::crossterm::event::KeyCode::Char(c), ratatui::crossterm::event::KeyModifiers::NONE));
        }
        let rows = screen(&mut a, 100, 20).join("\n");
        assert!(rows.contains("SASL password for alice on irc.two: *******"), "{rows}");
        assert!(!rows.contains("hunter2"), "the password is never drawn: {rows}");
    }

    #[test]
    fn long_chat_lines_wrap_and_scrolling_shows_older_ones() {
        let mut a = joined_app();
        for i in 0..40 {
            a.on_net(1, chat("bob!b@h", "#rust", &format!("number {i} {}", "word ".repeat(30))));
        }
        let bottom = screen(&mut a, 100, 20).join("\n");
        assert!(bottom.contains("number 39"), "{bottom}");
        assert!(!bottom.contains("number 30"), "{bottom}");
        a.bufs[a.active].scroll = 60;
        let up = screen(&mut a, 100, 20);
        assert!(!up.join("\n").contains("number 39"));
        assert!(up[18].contains("-MORE(60)-"), "{}", up[18]);
        // far past the top: held at the oldest line
        a.bufs[a.active].scroll = 100_000;
        screen(&mut a, 100, 20);
        assert!(a.bufs[a.active].scroll < 100_000);
    }

    #[test]
    fn a_long_nick_list_scrolls_and_says_so() {
        let mut a = joined_app();
        let members: Vec<(String, String)> = (0..60).map(|i| (String::new(), format!("user{i:02}"))).collect();
        a.on_net(1, Event::Members { channel: "#rust".into(), members });
        let top = screen(&mut a, 100, 20);
        assert!(top.iter().any(|r| r.contains("user00")) && !top.iter().any(|r| r.contains("user59")));
        assert!(top[19].ends_with('▼') || top.iter().any(|r| r.ends_with('▼')), "a mark shows there is more below");
        a.bufs[a.active].nick_scroll = 1000;
        let end = screen(&mut a, 100, 20);
        assert!(end.iter().any(|r| r.contains("user59")) && !end.iter().any(|r| r.contains("user00")));
    }

    #[test]
    fn rows_have_the_time_and_nick_columns_and_hang_their_continuations() {
        let l = Line::new("10:07".into(), LineKind::Chat, "bob".into(), "aaa bbb ccc ddd".into(), false, false);
        let rows = rows_for(&l, 4 + 1 + 6 + 3 + 12, 6);
        let plain: Vec<String> = rows.iter().map(|r| r.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect();
        assert_eq!(plain, ["1007 bob    │ aaa bbb ccc".to_owned(), format!("{}│ ddd", " ".repeat(12))]);
    }

    #[test]
    fn long_nicks_are_cut_with_a_plus_and_the_column_follows_the_nicks() {
        assert_eq!(fit("verylongnickname", 8), "verylon+");
        assert_eq!(fit("bob", 6), "bob   ");
        let l = |nick: &str| Line::new(String::new(), LineKind::Chat, nick.into(), "x".into(), false, false);
        assert_eq!(nick_width(&[l("bob")]), NICK_COLS.0);
        assert_eq!(nick_width(&[l("bob"), l("someonewithanicklongerthanallowed")]), NICK_COLS.1);
        assert_eq!(nick_width(&[l("eightnick")]), 9);
    }

    /// The colour of the first cell on the screen that shows `word`'s first letter.
    fn colour_of(app: &mut App, word: &str) -> Option<Color> {
        let mut t = Terminal::new(TestBackend::new(100, 20)).unwrap();
        t.draw(|f| draw(f, app)).unwrap();
        let buf = t.backend().buffer().clone();
        for y in 0..20u16 {
            let row: Vec<String> = (0..100u16).map(|x| buf[(x, y)].symbol().to_owned()).collect();
            let text = row.concat();
            if let Some(i) = text.find("│ ") {
                if let Some(at) = text[i..].find(word) {
                    let col = text[..i + at].chars().count() as u16;
                    return Some(buf[(col, y)].fg);
                }
            }
        }
        None
    }

    #[test]
    fn highlights_irc_colours_and_whole_line_rules_are_drawn() {
        let mut a = joined_app();
        a.on_net(1, chat("carol!c@h", "#rust", "plain words and \u{3}04red words\u{3} here"));
        let plain = colour_of(&mut a, "plain").unwrap();
        let red = colour_of(&mut a, "red words").unwrap();
        assert_eq!(plain, Color::Reset);
        assert_ne!(red, Color::Reset, "an IRC colour is shown");
        a.exec(crate::command::parse("/highlight add -color teal needle"));
        a.exec(crate::command::parse("/highlight add -l -color 00FF00 urgent"));
        a.on_net(1, chat("carol!c@h", "#rust", "a needle in a stack"));
        a.on_net(1, chat("carol!c@h", "#rust", "this is urgent now"));
        assert_ne!(colour_of(&mut a, "needle").unwrap(), Color::Reset);
        assert_eq!(colour_of(&mut a, "stack").unwrap(), Color::Reset, "only the matching word has the colour");
        let whole = colour_of(&mut a, "this is urgent").unwrap();
        assert_ne!(whole, Color::Reset, "a whole-line rule colours the line");
        assert_eq!(colour_of(&mut a, "now").unwrap(), whole);
    }

    #[test]
    fn colours_are_matched_to_the_256_palette() {
        assert_eq!(nearest_256(irc::Rgb(255, 0, 0)), 196);
        assert_eq!(nearest_256(irc::Rgb(0, 0, 0)), 16);
        assert_eq!(nearest_256(irc::Rgb(255, 255, 255)), 231);
        assert!((232..=255).contains(&nearest_256(irc::Rgb(128, 128, 128))), "a mid grey comes from the grey ramp");
    }

    #[test]
    fn wrapped_text_keeps_the_colour_of_each_part() {
        let mut a = joined_app();
        a.on_net(1, chat("carol!c@h", "#rust", &format!("{} \u{3}04{}", "word ".repeat(15), "redword ".repeat(10))));
        let rows = screen(&mut a, 100, 20);
        assert!(rows.iter().filter(|r| r.contains("redword")).count() >= 2, "{rows:#?}");
    }

    #[test]
    fn nick_colours_are_stable_and_case_blind() {
        assert_eq!(nick_color("Alice"), nick_color("alice"));
        assert_eq!(nick_color("bob"), nick_color("bob"));
    }
}
