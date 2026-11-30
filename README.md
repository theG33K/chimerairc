<p align="center">
  <img src="docs/logo.png" alt="ChimeraIRC" width="220">
</p>

<h1 align="center">ChimeraIRC</h1>

<p align="center">
  <strong>A Windows IRC client written in Rust, in the spirit of HydraIRC.</strong><br>
  Classic docked-pane look, modern IRCv3 underneath.
</p>

<p align="center">
  <a href="LICENSE"><img alt="License: GPL-3.0-or-later" src="https://img.shields.io/badge/license-GPL--3.0--or--later-blue"></a>
  <img alt="Platform: Windows" src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078d4">
  <img alt="Written in Rust" src="https://img.shields.io/badge/written%20in-Rust-b7410e">
  <img alt="Status: early" src="https://img.shields.io/badge/status-early%20release-orange">
</p>

<p align="center">
  <img src="docs/screenshot-dark.png" alt="ChimeraIRC in the dark theme" width="49%">
  <img src="docs/screenshot-light.png" alt="ChimeraIRC in the light theme" width="49%">
</p>

---

## ✨ What it is

ChimeraIRC keeps what made IRC clients of days past pleasant — MDI chat windows, panes docked around the edges, a classic menu and toolbar — built as a native, memory-safe Win32 program with current RFC standards. No runtime, no web view, no Electron, no tracking or telemetry. Security minded: TLS by default, SASL, and the IRCv3 extensions that make IRC feel modern. One `.exe` of about 7 MB with a small memory footprint.

## 🚀 Features

| | |
|---|---|
| 🔒 **Secure by default** | TLS everywhere, SASL PLAIN / SCRAM-SHA-256 / EXTERNAL (client certificates), Strict Transport Security. **No password is ever stored**: you are asked each time. |
| 📡 **IRCv3** | `server-time`, `message-tags`, `echo-message`, `extended-join`, `account-notify`, `away-notify`, `chghost`, `setname`, `batch` (netsplit summaries), `chathistory`, typing indicators, `MONITOR`, `invite-notify`, `labeled-response`, message replies and reactions, `read-marker` (a "new messages" line, synced between devices), `metadata` (your profile and theirs). |
| 🪟 **Docked panes** | Servers, Events, Messages, Notices, URLs, Channels, Connections, Users, Buddies and Output panes; drag them to any edge, split, float, and save up to five layouts. |
| 🎨 **Themes** | Light, Dark or follow Windows, all flat; choose your own chat colors and fonts. |
| 💬 **Chat comforts** | Tab completion, highlights, clickable links (with a "where does this really go" hint), double-click a `#channel` or nick, find in window, log search, multi-line paste protection. |
| 📁 **DCC** | Send and receive files and chats: resume, passive, IPv6, turbo, TLS; UPnP / NAT-PMP / PCP port mapping; drag a file onto a chat to send it. |
| 👥 **People** | Buddy list with groups, ignore list, away marks in the nick list, a global user list. |
| 🧰 **Make it yours** | Identities per network, auto-perform scripts, your own aliases, favorites with auto-join, and [Lua scripts](docs/SCRIPTING.md) that answer messages, add commands and run timers (chat only: no files or network). |
| 📦 **Easy to install** | A per-user MSI (no administrator rights) or a portable ZIP. **Help → Check for Updates…** tells you when a newer release is out. |

## 📥 Install

Download `ChimeraIRC-<version>-x64.msi` (or the portable `.zip`) from the
[Releases page](https://github.com/theG33K/chimerairc/releases) and run it. The installer puts the program in
`%LocalAppData%\Programs\ChimeraIRC` and adds a Start menu shortcut.

> The files are not code-signed yet, so Windows SmartScreen may say "unknown publisher": choose **More info → Run anyway**.

**Linux (terminal client):** download `chimerairc-tui-<version>-linux-x86_64.tar.gz` from the same page, unpack it and run
`./chimerairc-tui` (see [the terminal version](#-terminal-version-linux-in-progress)). It is one static file with no
dependencies, so it runs on any distribution; check it against `SHA256SUMS.txt`.

Or build it yourself (see [Build from source](#-build-from-source)).

## ⚡ Quick start

1. Start ChimeraIRC and choose **File → Connect** (<kbd>Ctrl</kbd>+<kbd>S</kbd>), or double-click a network in the **Servers** pane.
2. Or type in the entry box:
   ```
   /server irc.libera.chat
   /join #rust
   ```
   `/server` uses TLS on port 6697 by default; `/server -plain host 6667` connects without TLS.
3. Type `/help` for the list of commands.

## ⌨️ Commands

Everything starts with `/`; anything else you type is said in the current window. Type `/help` in the program for the
full list, and press <kbd>Tab</kbd> to complete commands, `#channels` and nicks.

| Command | What it does |
|---|---|
| `/server [-plain] <host> [port] [nick]` | Connect to a server (TLS unless `-plain`). |
| `/join #chan[,#chan2] [key]`, `/part [#chan] [reason]` | Join or leave channels. |
| `/query <nick> [text]`, `/msg <target> <text>`, `/notice <target> <text>` | Private chats and messages. |
| `/me <action>`, `/say <text>` | Do an action; say a line that starts with a slash. |
| `/nick <newnick>`, `/away [reason]`, `/back`, `/setname <real name>` | Your own identity and status. |
| `/topic [text]`, `/mode [target] <modes>`, `/whois <nick>`, `/list [words]` | Channel and user information. |
| `/ns <command>`, `/cs <command>` | Talk to NickServ / ChanServ (their answers come to the server window; logins are masked). |
| `/ignore [mask]`, `/unignore <mask>` | Hide people (no argument lists the rules). |
| `/buddy add\|remove\|list`, `/monitor + <nick>` | Watch when people come and go. |
| `/history [n]`, `/history before\|after\|around\|between …` | Fetch chat history from servers that have it. |
| `/dcc send <nick> [file]`, `/dcc chat <nick>` | File transfers and direct chats. |
| `/find <text>`, `/logsearch <text>` | Search the window; search your saved logs. |
| `/script [reload\|unload name\|folder]` | List, reload or stop Lua scripts; scripts can add commands of their own. |
| `/invite <nick> [#chan]`, `/reply <nick> <text>`, `/react <nick> <emoji>` | Invite someone; answer a person's latest message so the reply shows what it answers; react to it (`/unreact` takes it back). |
| `/metadata set\|get\|list\|show ...` | Your profile (display name, status, pronouns, web address) and other people's, on servers that keep metadata. |
| `/sound [event sound]` | List the event sounds, try one (`/sound message`) or set one (`/sound private mail`). |
| `/alias [name text]`, `/uptime`, `/identity`, `/perform` | Your own commands, uptime, identities, connect scripts. |
| `/quit [reason]`, `/clear`, `/close`, `/raw <line>` | Leave, tidy up, or send a raw IRC line. |

Handy keys: <kbd>Ctrl</kbd>+<kbd>S</kbd> connect · <kbd>Ctrl</kbd>+<kbd>J</kbd> join · <kbd>Ctrl</kbd>+<kbd>L</kbd> channel list ·
<kbd>Ctrl</kbd>+<kbd>F</kbd> find (<kbd>F3</kbd> next) · <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F</kbd> search logs ·
<kbd>Ctrl</kbd>+<kbd>P</kbd> preferences · <kbd>Alt</kbd>+<kbd>1</kbd>…<kbd>5</kbd> dock layouts ·
<kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>W</kbd> close window.

## ⚙️ Settings

Almost everything is set from the **Options** menu; the program saves it for you in a plain text file:

```
%AppData%\ChimeraIRC\settings.ini
```

| Where | What you can set |
|---|---|
| **Options → Preferences** (<kbd>Ctrl</kbd>+<kbd>P</kbd>) | Nick, user name, real name, quit message, timestamps, logging and the log folder, history lines on join, DCC address, ports and limits, client certificate, and an optional built-in ident server (port 113: servers that ask which user owns a connection are told your user name; answers only about your own connections, only to the server they go to). |
| **Options → Theme** | Light, Dark, or Follow Windows. **Chat Colors…**, **Chat Font…** and **Interface Font…** change the look. |
| **Options → Identities…** | A nickname, alternates, user name, real name and SASL account per network (the SASL password is asked at connect time). |
| **Options → Auto-Perform…** | Commands that run when a network connects, e.g. `/msg NickServ identify {ask:Password}` — `{ask:…}` prompts you and never saves it. |
| **Options → Aliases…** | Your own commands: `slap = /me slaps $1 around with a large trout`. |
| **Options → Chat Colors…** | Colors of the chat text, and of owners, admins, ops, half-ops and voiced people in the nick list. |
| **Options → Highlights…** | Words or regular expressions that light up a message: choose the color, limit a rule to some channels (`#rust #py* !#offtopic`, or `query` for private chats) and give it its own sound. |
| **Options → My Profile (Metadata)…** | The details other people can see next to your name: display name, status, pronouns, web address, picture. Sent to servers that keep metadata each time you connect. |
| **Options → Sounds…** | A sound for each event: highlight, private message, DCC offer, finished transfer, connected, disconnected. Pick a Windows sound or your own `.wav` file; sounds can be limited to when the program is in the background. |
| **Options → Reload Scripts**, **Open Scripts Folder** | Lua scripts are `.lua` files in `%AppData%\ChimeraIRC\scripts`; see [docs/SCRIPTING.md](docs/SCRIPTING.md). |
| **Options → Ignore List…** | People to hide. |
| **Options → Show Typing Indicators / Send Typing Notices** | See who is typing; choose whether to tell others you are. |
| **Options → Check for Updates at Start** | Off by default. When on, ChimeraIRC looks for a newer release on GitHub at start-up (at most once a day) and says so in the status window. **Help → Check for Updates…** does it on request. |
| **Favorites** | Servers and channels to join automatically. |
| **View → Layouts** | Save and recall up to five arrangements of the docked panes. |

### 🗄️ Where your data is kept

Everything is stored per user, outside the program's install folder, so upgrading or uninstalling ChimeraIRC never
touches it.

| What | Where |
|---|---|
| **All settings** — nick and identity, Preferences, theme, colors and fonts, dock layouts, window positions and sizes, servers and favorites, identities, auto-perform scripts, aliases, highlights, buddies, ignores, typing options, servers that must use TLS | `%AppData%\ChimeraIRC\settings.ini` (usually `C:\Users\<you>\AppData\Roaming\ChimeraIRC\settings.ini`) |
| **Chat logs** (when logging is on) | `%AppData%\ChimeraIRC\logs\`, or the folder you choose in Preferences: one folder per server, one file per channel or private chat |
| **Pictures you paste to send over DCC** | `%TEMP%\ChimeraIRC\` (small temporary files) |
| **Files you receive over DCC** | Wherever you choose when you accept them |
| **Install location note** (installer only) | `HKCU\Software\ChimeraIRC` in the registry; the program itself does not use it |

Tips:

- **Back up or move your setup:** copy `settings.ini` to the other PC's `%AppData%\ChimeraIRC\` folder.
- **Edit by hand:** it is plain text, but close ChimeraIRC first — the program rewrites the file whenever a setting
  changes and would overwrite your edit.
- **Passwords are never in these files.** Server, SASL, NickServ and oper passwords are asked for each time.
- **Older winIRC users:** the first time ChimeraIRC starts it copies `%AppData%\winIRC\settings.ini` into the new
  location and leaves the old file where it is. Logs written by winIRC stay in its own folder.

## 🛡️ Privacy and safety

- Passwords (server, SASL, NickServ, oper) are **never** written to the settings file or the logs.
- Logins you type to services are masked on screen (`identify ******`).
- Pasting several lines asks first, sends them slowly, and never runs a pasted `/command`.
- Pointing at a link shows where it really goes; nothing is fetched to make a preview.
- The update check is the only thing ChimeraIRC ever asks of the internet by itself, and only if you switch it on: one
  request to GitHub for the list of releases, carrying just the program name and version. Nothing is downloaded or installed
  automatically.

## 🔨 Build from source

You need Windows and [Rust](https://rustup.rs/). The repository pins the GNU toolchain in `rust-toolchain.toml`.

```powershell
cargo test --workspace      # run the tests
cargo run -p chimerairc     # start the program
```

To make the installer and the portable ZIP (into `dist\`), see [`packaging/README.md`](packaging/README.md):

```powershell
.\packaging\build-installer.ps1
```

## 🐧 Terminal version (Linux, in progress)

`chimerairc-tui` is a text-mode client on the same engine, for Linux and other terminals (it also runs in Windows Terminal).
It is early: connecting with TLS, channel and private windows, a nick list with ranks, scrollback, history, Tab completion,
IRC colours and the everyday commands, plus highlights, an ignore list and a buddy list that work as in the Windows program,
logging in with SASL or a server password, automatic reconnecting, and the IRCv3 extras of the Windows program (message
replies and reactions, read markers, labeled replies, metadata and your profile). DCC, scripting, sounds and most settings
are not there yet.

```sh
cargo run -p chimerairc-tui -- irc.libera.chat --nick yourname --join '#rust'
```

On Linux, `rust-toolchain.toml` pins the Windows toolchain; if rustup tries to install it, run with `RUSTUP_TOOLCHAIN=stable`
(or use your distribution's `rust` package, which ignores it). Type `/help` inside for the commands. Keys: <kbd>Tab</kbd> completes, <kbd>PgUp</kbd>/<kbd>PgDn</kbd> scroll,
<kbd>Ctrl</kbd>+<kbd>P</kbd>/<kbd>Ctrl</kbd>+<kbd>N</kbd> or <kbd>Alt</kbd>+<kbd>1</kbd>…<kbd>9</kbd> switch windows,
<kbd>F2</kbd>/<kbd>F3</kbd> hide the window and nick lists, <kbd>Ctrl</kbd>+<kbd>Q</kbd> quits. Settings go in
`~/.config/chimerairc/tui.ini`: `nick=`, `user=`, `realname=`, `quit_msg=` and one `connect=host port tls|plain #chan,#chan`
line for each network to join at start (after the channels, add `sasl=account` to log in and `askpass` to ask for a server
password), and `bell=1` to ring the terminal bell for highlights, private messages and buddies.

**Logging in:** `/server irc.libera.chat -sasl youraccount` (or `--sasl youraccount` on the command line) asks for the
SASL password on the input line. It is typed hidden, used for that connection only and never saved or shown. `-pass` (or
`--ask-password`) asks for a server password the same way, and a `connect=` line with `sasl=account` does it at start.
SCRAM-SHA-256 is used when the server offers it, otherwise PLAIN; if the connection is not encrypted you are asked to
confirm before a password is sent.

**Reconnecting:** when a connection that worked is lost, the client tries again after 5 s, then 10 s, 20 s and so on up
to 2 minutes (15 tries, with a little randomness), logs in the same way and joins the channels that were open. The
password you typed is kept in memory for that, and only for that: it is never written to disk, and it is forgotten when
you `/disconnect`, when the client gives up, or when the server refuses it. `/disconnect` also stops a reconnect that is
waiting. A server that never worked, such as a mistyped name, is not retried.

**IRCv3:** where the server supports them, `/reply <nick> <text>` answers that person's latest message (the answer shows
what it replies to), `/react <nick> <emoji>` and `/unreact` react to it, a line `---------- new messages ----------`
marks what arrived while you were away (read markers also keep this in step between your devices, and the client tells the
server what you have read), the answer to a command such as `/whois` comes back to the window you typed it in even if you
have moved on, and `/metadata ...` and `/profile set <key> <value>` (display-name, status, pronouns, url, avatar) work
with servers that keep metadata; the profile is kept in `lists.ini` and given to the server each time you connect.

`/highlight add [-r] [-c] [-w] [-l] [-color red] [-in #a,#b] [-sound off] <word>`, `/ignore <nick|mask> [-msg] [-notice] [-ctcp] [-net host] [-in #a,#b]`
and `/buddy add <nick> [group]` change the lists (each command alone lists them, `del` removes). They are kept in
`~/.config/chimerairc/lists.ini` in the same line format as the Windows program's `settings.ini`, so lines can be copied
between the two.

## 🗂️ Project layout

| Path | Purpose |
|---|---|
| `crates/chimerairc-proto` | IRC wire protocol: message parse/encode, IRCv3 tags, CTCP. No I/O. |
| `crates/chimerairc-core` | Client engine: sans-IO `Session` (CAP, SASL, ISUPPORT, channel state), the TLS transport, DCC, port mapping. |
| `crates/chimerairc-lists` | Highlight rules, the ignore list and the buddy list, with their settings-file lines. Shared by both programs. |
| `crates/chimerairc-gui` | The native Win32 program (`chimerairc.exe`). |
| `crates/chimerairc-tui` | The terminal program (`chimerairc-tui`), built on the same engine. |
| `packaging/` | Installer (WiX), portable ZIP and icon scripts. |
| `docs/ROADMAP.md` | What works today, what comes next, and ideas. |
| `docs/SCRIPTING.md` | Writing Lua scripts. |

## 🧭 Roadmap

See [`docs/ROADMAP.md`](docs/ROADMAP.md) for what works today and what comes next (ideas such as
a Linux version).

## 📜 License

GPL-3.0-or-later, inherited from HydraIRC (see [`LICENSE`](LICENSE)). The original copyright remains with the
HydraIRC authors.
