//! Drawing, in the style of WeeChat: a numbered window list on the left, a topic bar, the chat in columns (time, nick,
//! a rule, the text), a status bar and a prompt in the middle, and the nick list on the right.

use crate::app::{App, Buffer, Kind, Line, LineKind, NetState};
use crate::text;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line as RLine, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;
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

/// A line split into what goes in the nick column and what goes in the text column.
struct Parts {
    label: String,
    label_style: Style,
    text: String,
    text_style: Style,
}

fn parts(l: &Line) -> Parts {
    let nick = Style::new().fg(nick_color(&l.nick)).add_modifier(if l.mine { Modifier::BOLD } else { Modifier::empty() });
    let plain = |label: &str, label_fg: Color, text_fg: Color| Parts {
        label: label.to_owned(),
        label_style: Style::new().fg(label_fg),
        text: l.text.clone(),
        text_style: Style::new().fg(text_fg),
    };
    match l.kind {
        LineKind::Chat => Parts {
            label: l.nick.clone(),
            label_style: nick,
            text: l.text.clone(),
            text_style: if l.mention { Style::new().fg(Color::LightYellow).add_modifier(Modifier::BOLD) } else { Style::new() },
        },
        LineKind::Action => Parts {
            label: "*".into(),
            label_style: Style::new().fg(Color::Magenta).add_modifier(Modifier::BOLD),
            text: format!("{} {}", l.nick, l.text),
            text_style: Style::new().fg(Color::Magenta).add_modifier(Modifier::ITALIC),
        },
        LineKind::Notice => Parts { label: format!("-{}-", l.nick), label_style: Style::new().fg(Color::Cyan), text: l.text.clone(), text_style: Style::new().fg(Color::Cyan) },
        LineKind::Info => plain("--", Color::DarkGray, Color::Gray),
        LineKind::Error => plain("!!", Color::Red, Color::Red),
        LineKind::Join => plain("-->", Color::Green, Color::Green),
        LineKind::Part => plain("<--", Color::Yellow, Color::Yellow),
    }
}

/// How wide the nick column should be for the recent lines of a window.
fn nick_width(lines: &[Line]) -> usize {
    let widest = lines.iter().rev().take(300).map(|l| parts(l).label.width()).max().unwrap_or(0);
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
    for (i, row) in text::wrap(&p.text, avail).into_iter().enumerate() {
        let mut spans = Vec::new();
        if i == 0 {
            spans.push(Span::styled(time_cols(&l.time), Style::new().fg(Color::DarkGray)));
            spans.push(Span::raw(" "));
            spans.push(Span::styled(fit(&p.label, nick_cols), p.label_style));
        } else {
            spans.push(Span::raw(" ".repeat(4 + 1 + nick_cols)));
        }
        spans.push(rule.clone());
        spans.push(Span::styled(row, p.text_style));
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
        draw_nicks(f, cols[next + 1], &mut app.bufs[app.active]);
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
            (Kind::Status, Some(NetState::Connecting)) => Style::new().fg(Color::Yellow),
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

fn draw_nicks(f: &mut Frame, area: Rect, b: &mut Buffer) {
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
            Span::styled(clip(nick, (inner.width as usize).saturating_sub(1)), Style::new().fg(nick_color(nick))),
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
            NetState::Connecting => Style::new().bg(BAR).fg(Color::Yellow),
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
    let prompt = vec![
        Span::styled("[", dim),
        Span::styled(b.name.clone(), Style::new().fg(Color::Cyan)),
        Span::styled("][", dim),
        Span::styled(nick.to_owned(), Style::new().fg(Color::LightGreen)),
        Span::styled("] ", dim),
    ];
    let prompt_w: usize = prompt.iter().map(|s| s.content.width()).sum();
    let width = (area.width as usize).saturating_sub(prompt_w).max(1);
    let chars: Vec<char> = app.input.text().chars().collect();
    let cursor = app.input.cursor().min(chars.len());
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
        let mut a = App::new(s);
        a.connect(crate::command::ServerSpec { host: "irc.test".into(), port: 6697, tls: true }, vec![]);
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
        let l = Line { time: "10:07".into(), kind: LineKind::Chat, nick: "bob".into(), text: "aaa bbb ccc ddd".into(), mention: false, mine: false };
        let rows = rows_for(&l, 4 + 1 + 6 + 3 + 12, 6);
        let plain: Vec<String> = rows.iter().map(|r| r.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect();
        assert_eq!(plain, ["1007 bob    │ aaa bbb ccc".to_owned(), format!("{}│ ddd", " ".repeat(12))]);
    }

    #[test]
    fn long_nicks_are_cut_with_a_plus_and_the_column_follows_the_nicks() {
        assert_eq!(fit("verylongnickname", 8), "verylon+");
        assert_eq!(fit("bob", 6), "bob   ");
        let l = |nick: &str| Line { time: String::new(), kind: LineKind::Chat, nick: nick.into(), text: "x".into(), mention: false, mine: false };
        assert_eq!(nick_width(&[l("bob")]), NICK_COLS.0);
        assert_eq!(nick_width(&[l("bob"), l("someonewithanicklongerthanallowed")]), NICK_COLS.1);
        assert_eq!(nick_width(&[l("eightnick")]), 9);
    }

    #[test]
    fn nick_colours_are_stable_and_case_blind() {
        assert_eq!(nick_color("Alice"), nick_color("alice"));
        assert_eq!(nick_color("bob"), nick_color("bob"));
    }
}
