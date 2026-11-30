ChimeraIRC for the terminal
===========================

A text-mode IRC client with the same engine as the Windows program: TLS, SASL, channel and private windows, a nick
list, scrollback, highlights, ignores, buddies, IRC colours and automatic reconnecting.

Run it
------

    ./chimerairc-tui irc.libera.chat --nick yourname --join '#chimerairc-test'

It is one file with no dependencies; put it anywhere, for example in ~/.local/bin. Type /help inside for the
commands. Keys: Tab completes, PgUp/PgDn scroll, Ctrl-P/Ctrl-N or Alt-1..9 switch windows, F2/F3 hide the window
and nick lists, Ctrl-Q quits.

Logging in
----------

    ./chimerairc-tui irc.libera.chat --sasl youraccount

asks for the SASL password on the input line (typed hidden, used for that connection only, never saved).
--ask-password does the same for a server password.

Settings
--------

~/.config/chimerairc/tui.ini (or $XDG_CONFIG_HOME/chimerairc/tui.ini); tui.ini.example shows every setting.
/highlight, /ignore and /buddy keep their lists in ~/.config/chimerairc/lists.ini.

More: https://github.com/theG33K/chimerairc
Licence: GPL-3.0-or-later (the file LICENSE).
