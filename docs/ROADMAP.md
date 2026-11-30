# ChimeraIRC roadmap

Where the project is and where it is going. These are plans and ideas, not promises, and the order can change.

**Current release: 0.1.10, an early release for Windows 10 and 11 (64-bit), with a terminal client for Linux.**

## ✅ Working today

**Connecting and security**
- TLS by default, Strict Transport Security, client certificates
- SASL: PLAIN, SCRAM-SHA-256 and EXTERNAL
- Automatic reconnect with growing delays; passwords are never stored
- An optional built-in ident server (RFC 1413, port 113) so servers see your chosen user name (Options > Preferences)

**IRCv3**
- `server-time`, `message-tags`, `echo-message`, `extended-join`, `multi-prefix`, `userhost-in-names`
- `account-notify`, `away-notify`, `chghost`, `setname`, `batch` (netsplit and netjoin summaries)
- `chathistory` with `/history before|after|around|between`, typing indicators, `MONITOR`
- `invite-notify` (see who is invited to a channel, and `/invite`), `labeled-response` (a server's answer to `/whois` comes
  back to the window you typed it in), message replies and reactions (`/reply`, `/react`, or right-click a name), and
  `read-marker` (a "new messages" line where you stopped reading, kept in step between devices), and `metadata` (your
  profile: display name, status, pronouns and more, and theirs; `/metadata`, Options > My Profile), plus the server's
  `FAIL`/`WARN`/`NOTE` replies

**Windows and panes**
- MDI chat windows with a topic bar and a nick list that shows away marks
- Docked panes (Servers, Events, Messages, Notices, URLs, Channels, Connections, Users, Buddies, Output):
  drag, split, float, reorder, and save five layouts
- Light and dark themes (flat, switchable at run time, or follow Windows), custom chat colors and fonts, toolbar icons
  drawn for each theme; tested at high DPI scales

**Chatting**
- Nick list colored by channel rank (owner, admin, op, half-op, voice), with colors you can change
- Tab completion, highlights, clickable links with a "where does this really go" hint, double-click a channel or nick
- Find in window, log search, multi-line paste protection, paste a picture or drop a file to send it over DCC
- Highlights with regular expressions, limited to chosen channels, each with its own color and sound
- Lua scripting: react to messages, joins and connections, add your own `/commands`, use timers (chat only: no files or
  network; see [SCRIPTING.md](SCRIPTING.md))
- Notification sounds per event (highlight, private message, DCC offer, finished transfer, connect, disconnect): a Windows
  sound or your own `.wav` file, with a file picker and a Play button to try it
- Aliases, `/uptime`, `/say`, away and back, and services messages kept out of the way (logins are masked)

**People and setup**
- Buddy list with groups, ignore list, favorites with auto-join
- Identities per network (nick, alternates, user name, real name, SASL account), auto-perform scripts
- DCC files and chats with resume, passive mode, IPv6, turbo, TLS, and UPnP / NAT-PMP / PCP port mapping
- Automatic pick-up of winIRC settings

**Packaging**
- Per-user MSI installer that upgrades in place, and a portable ZIP
- Update check: Help > Check for Updates, and an optional once-a-day check at start (off by default); it only tells you
  and opens the release page, it never installs anything

## 🔜 Next

**Terminal / Linux version** (`chimerairc-tui`), in progress: it connects with TLS, has channel and private windows, a
nick list, scrollback, input history, Tab completion, IRC colours, highlights, an ignore list, a buddy list and the common
commands, SASL or server-password logins (asked for hidden, never saved) and automatic reconnecting with growing
delays, and the IRCv3 extras (replies, reactions, read markers, labeled replies, metadata). Each release carries a static
Linux tarball of it (x86_64). Still to do: sounds, DCC, the ident server, Lua scripts, a shared settings file with the Windows program, an ARM64 build
and distribution packages (Arch AUR, .deb).

## 💡 Ideas

- A **Linux version**, started as a terminal program (`chimerairc-tui`) on the same engine crates; see the next section.
- 32-bit Windows and ARM64 builds
- More IRCv3 as servers take it up
- **Code signing**, on hold: SignPath's free program declined the project for now (no active user base yet), so releases stay
  unsigned and SmartScreen warns; see [CODE_SIGNING_POLICY.md](CODE_SIGNING_POLICY.md)

## ❌ Deliberately not done

- **Fetching a page to preview a link.** It would tell that site who looked at it. A hover shows where a link really
  goes instead.
- **Uploading pasted pictures to a web service.** A picture is sent to one person over DCC instead.
- **Storing passwords.** Never; you are asked each time.

## 🧩 How the code is organised

| Crate | Role |
|---|---|
| `chimerairc-proto` | Message parsing and encoding, IRCv3 tags, CTCP. No I/O. |
| `chimerairc-core` | The sans-IO session engine, the TLS transport, DCC and port mapping. |
| `chimerairc-gui` | The native Win32 program. |

Suggestions and bug reports are welcome as [GitHub issues](https://github.com/theG33K/chimerairc/issues).
