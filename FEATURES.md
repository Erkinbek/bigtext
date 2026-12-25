# BigText features

Everything BigText does, in detail. The [README](README.md) has the overview, the downloads and a
comparison with other editors; [USAGE.md](USAGE.md) has the command line, `bigtext-cli` and the
keyboard shortcuts.

- **Open anything**: File → Open, drag & drop, command line (`bigtext file.txt`), Windows
  "Open with" (registered by the installer), multiple tabs.
- **Never reads the whole file**: the visible text comes from a small cache of memory-mapped
  views on Windows and of 64 KB blocks read on demand on Linux and macOS (there another
  program may truncate an open file, which would crash a process reading it through a
  mapping); background work streams with positional reads. On Windows, network, removable and
  optical drives (or an mmap failure) fall back to buffered chunked reads served from a cache by
  a loader thread, so a slow drive can never stall the UI; on Linux and macOS so do network
  mounts (NFS, SMB, sshfs and other FUSE mounts, WSL2's Windows drives), known by their file
  system type.
- **Sparse, incremental line index**: one `u64` per 64 KB, built in the background from the top.
  Go to line and the scrollbar work immediately (estimated positions, shown with `~`, refined
  when the index catches up).
- **Compressed files** (`.gz`, `.zst`, `.xz`, `.bz2`, also multi-member/multi-frame as log
  rotators write them): unpacked once, streaming, into a temporary copy that opens as soon as
  its first megabyte is there; the rest appears as it is unpacked (progress and Cancel in the
  status bar, which keeps what is unpacked). The copy is read-only; Save becomes Save As. It
  is deleted when the tab closes, and the session remembers the compressed file.
  Before unpacking (and before a save) BigText compares the size with the free space and asks
  first when it would not fit; **Help → Unpacked copies folder…** puts the copies on another drive.
- **Archives** (`.zip`, `.tar`, `.tar.gz` / `.tgz`, `.tar.zst`, `.tar.xz`, `.tar.bz2`): a picker
  lists the files with their sizes and dates (filter, arrows, Enter), and the one picked opens
  as `bundle.zip › app.log`; a compressed file inside (`app.log.gz`) is unpacked too. An archive
  with one file opens straight away, and the session remembers which file was open.
- **Compressed output**: Save lines…, Export lines…, Save selection as…, the table and diff
  exports write `.gz`, `.zst`, `.xz` or `.bz2` when the name ends so (streaming, with progress
  and Cancel); Split file… can compress its parts; on the command line `-o out.gz` and
  `split --gz`.
- **Encodings**: BOM, UTF-8, UTF-16 LE/BE (with or without BOM), heuristic Windows-1251 /
  Windows-1252 / ISO-8859-1, and the Chinese encodings GBK (which also reads GB2312), GB18030
  and Big5, detected automatically; File → Reopen with encoding. Invalid bytes show as U+FFFD, control
  characters and NUL as dim placeholders. **File → Save with encoding** writes a copy in
  UTF-8 (with or without BOM), UTF-16 LE/BE, GBK, GB18030, Big5, Windows-1251/1252 or ISO-8859-1, streaming
  (with the line-ending conversion if one is chosen); characters the target cannot represent
  become `?` and are counted in the message. Binary-looking files open as text with a one-click
  **hex view**; **File → Open in another way → Open in hex view…** (or `bigtext --hex FILE`) opens a file straight in
  it. The hex view selects bytes (Shift+arrows, Shift+click, drag, Ctrl+A) and copies them as hex
  pairs with Ctrl+C (up to 1 MB), or the caret's offset from the right-click menu.
- **Line endings**: LF / CRLF / CR / Mixed detection in the status bar, optional conversion on
  save. In a file of LF line breaks a lone CR (a progress bar's "back to the start of the
  line") is not a line break, as in `wc -l` and `less`, and conversions keep it; **Lone CR
  characters become line breaks too** (shown for a Mixed file) makes the conversion to LF or
  CRLF turn them into line breaks as well, when saved in the same encoding.
- **Status bar you can click**: Ln/Col goes to a line, the offset to a byte offset, the encoding
  reopens in another one, the line ending picks the one to save with, READ-ONLY turns it off;
  right-click the bar (or …) to choose its fields, kept with the settings.
- **Huge lines**: a single 2 GB line, minified JSON, base64 — lines longer than 64 KB are
  soft-broken (`↪` in the gutter) so every row computation is bounded; horizontal
  virtualization renders only the visible slice.
- **Search** (Ctrl+F): plain text or regex (linear-time `regex-automata`), case sensitive,
  whole word, multiline (dot matches newline), search in selection. Streams over the mmap on a
  worker with a live counter and cancel; F3 / Shift+F3 work before any full search finishes;
  "Find All" results in a virtualized list (capped at 1,000,000 with a "more exist" note), with
  **Top values…** (the different matched texts or a capture group counted, most frequent first,
  like `grep -o | sort | uniq -c`), **Matches ▾** (only the matched texts or a group, one per
  line) and **Matching lines ▾**, each with Save to a file…, Copy and Open in a new tab (an
  editable document of any size, like `grep -o … > new file`);
  matches highlighted in the viewport only. Non-UTF-8 files are searched by transcoding the
  pattern (literal) or decoding windows (regex) with exact byte mapping. Matches spanning
  chunk or piece boundaries are found.
- **Filter view** (Ctrl+Shift+F, or **Filter** in the search bar): only the lines with a match
  — or, with **!**, the lines without one — in a virtualized list under the text, like `grep`
  over the whole file. **±N** in its header adds N dimmed lines before and after each match
  (`grep -C`), and **Whole entry** keeps a log entry together: the stack trace under an ERROR
  line, or the entry's first line above a match inside a trace. The **Narrow** row adds
  conditions on top (`timeout`, then without `healthcheck`), shown as chips that can be removed;
  narrowing a finished filter reads only its lines. Click a line to jump to it.
  **Save lines…** streams every kept line to a new file (no limit); **Copy lines** puts them on
  the clipboard (up to 100 MB). Find All results offer both in their **Matching lines ▾** menu.
  **Delete these** / **Keep only these** change the document itself (drop every DEBUG line,
  keep only the errors): one undo step up to 50,000 runs of lines, beyond that rewritten on disk
  like Replace All, with an optional `.bak`.
- **Highlights** (View → Highlights…, or **Mark** in the search bar): patterns painted in their
  own colours in every document — `ERROR` in red, a request id in blue — kept across sessions.
  Selecting a word (double click) also highlights its other occurrences on screen.
- **Scrollbar marks**: Find All matches, filter lines, bookmarks and the differences from
  File → Comparison → Compare with… are marked on the vertical scrollbar, so you see where they cluster in a 50 GB
  file at a glance.
- **Logs in step**: **Search → Go to this time in all tabs** (Ctrl+Alt+T) moves every other open
  log to the caret line's time (marked ◆; UTC offsets are converted when both logs give them), and
  **View → Window → Link scrolling with ▸** shows two logs side by side, the second following the first
  by time (with a skew in the status bar), line number or position in the file.
- **Go to time** (Ctrl+Shift+T): type `14:32:05` or `2024-05-01 14:32:05` to jump to the first
  log line at or after that time. A binary search over byte offsets reads only a few hundred
  KB, so it is instant even before indexing finishes. Recognises ISO 8601, `DD.MM.YYYY`,
  `MM/DD/YYYY`, Apache `[01/May/2024:14:32:05`, syslog `May  1 14:32:05` and bare times, with
  milliseconds. When a selection spans timestamped lines, the status bar shows the time
  between its first and last line (**Δt**).
- **Find window or compact bar**: the search is a window like EmEditor's, with the fields one
  under another, named checkboxes and a column of buttons (Ctrl+F: find, Ctrl+H: with the
  replace field), in a window of its own that can go past BigText's edges; **View → Toolbars → Compact find bar** shows it as one row over the text instead.
- **Search history**: the ▾ button next to the find field, or Up/Down inside it, brings back
  recent patterns (kept across sessions).
- **Ctrl+F** puts selected text (one line, up to 256 bytes) into the find field and selects
  what the field holds, so typing a new pattern replaces the old one. **Esc** in the find or
  replace field closes the find bar and keeps the selection; in the text, an Esc with no
  selection or extra cursors to drop closes it.
- **Match counter**: next to the find field, "3 of 1,204" — how many matches the whole file has
  and which one Find next / previous selected ("? of 1,204" when the selection is not one of
  them). Find next starts the count on a worker (about as fast as Find All, cancelled by a new
  pattern or an edit); typing starts nothing. A checkpoint every 4,096 matches (and every 4 MB)
  lets a match be numbered by searching at most that much. Complete Find All results give the
  numbers with no count. Files read over SSH or the web are not counted.
- **Replace** (Ctrl+H): replace current / replace all with `$1`, `${name}`, `\n`, `\t`. Up to
  50,000 matches are applied as one undoable piece-table edit; beyond that the result is
  streamed to a temp file and swapped in atomically (optional `.bak`), with bounded memory and
  progress/cancel. Preview of the first 200 replacements.
- **Editing**: piece table over the mmap + add buffer; insert/delete, cut/copy/paste (copies
  above 100 MB ask first and run on a worker), undo/redo, also past a save (up to 256 MB of
  deleted text), multi-line selection, duplicate line (zero-copy), delete line, auto-indent,
  large-file-safe Select All.
- **Copy as Markdown / HTML** (Edit → Copy as): the selection as a fenced code block with its
  language and a `file:line` caption, or as HTML in the theme's syntax colours (with the plain
  text beside it) for mail, wikis and documents.
- **Paste from history** (Edit, Ctrl+Shift+V): the last 30 texts copied in BigText (up to 1 MB
  each), to paste again with ↑ ↓ and Enter; kept across restarts only when you tick it.
- **Show in folder**, **Open terminal here** and **Open with the default app** (File menu and a
  tab's right-click menu; for an unpacked copy, the compressed file it came from); the notice
  after a save or an export has a Show in folder link, and an exported `.xlsx` opens in the
  spreadsheet app.
- **One window**: opening a file while BigText runs (`bigtext app.log:120`, Explorer's Open with, a
  grep result) opens it as a tab of the running window, at its line, and brings that window to
  the front; `--new-window` starts another one. (On macOS only terminal launches are handed
  over.)
- **The window's place is kept**: BigText opens where it was closed, at the same size and
  maximized if it was. A place on no screen any more (a monitor unplugged) gives the usual place;
  on Wayland only the size and the maximized state come back, and a `--new-window` window keeps
  the size but is placed by the system.
- **Recovery journal**: a couple of seconds after a pause in editing, the edits of a modified
  document (its piece list and the bytes typed — a few KB for a thousand edits to a 50 GB file)
  are written next to the settings; after a crash or a power cut the next start offers
  Restore / Save text as… / Discard, once the file on disk is checked to be unchanged
  (File → Save options → Keep a recovery journal of unsaved edits). The journal stores typed
  text in plain form. A failed rewrite leaves the previous complete journal available. If all
  text was replaced, BigText can restore it in a separate tab even if the original is gone.
- **Crash-safe save**: stream to a temp file in the same folder → fsync → atomic replace
  (`ReplaceFileW` on Windows, keeps attributes/ACLs). Any failure leaves the original intact;
  "file in use" / permission errors produce clear messages. Save As, optional `.bak` backup
  (File → Save options → Keep backup), unsaved-changes prompts. Closing the window during a save waits for a
  clean cancel or for the atomic swap to finish. BigText checks the destination again just
  before replacing it and stops if the file changed during the save.
- **Status bar**: line and column of the caret, byte offset, the number of lines (exact once
  indexing has finished, `~` before), and for a selection its lines, characters (up to 4 MB)
  and bytes, the time it spans in a log (Δt) and the width of a block selection.
- **Screen readers**: menus, dialogs, the search bar and lists go to screen readers through
  AccessKit; the text view is a multi-line text field with the rows on screen, the caret, the
  selection and "Ln N, Col M", and finished work (file opened, saved, matches found) is announced.
- **Themes**: View → Appearance → Theme offers **Same as the system** (the default until a theme is chosen:
  dark or light as Windows, macOS or the Linux desktop is set, also when that changes on Windows
  and macOS; light when the system does not say), Dark, Light, High contrast dark and High
  contrast light, and
  **Colour-blind-safe colours** (the Okabe-Ito palette) for everything BigText paints itself:
  syntax and log levels, highlights, merged logs, scrollbar marks, search hits, the histogram and
  the status bar. **View → Appearance → Interface scale** (100–200 %) enlarges menus and dialogs, leaving the
  text at its own size.
- **Scrollable menus**: long menus, including right-click menus, scroll to fit the window.
  Each submenu scrolls independently and keeps the focused item in view as you press Tab.
  This also works in the Markdown toolbar’s heading, table and outline menus.
- **Full screen and zen mode**: F11 for full screen; View → Zen mode (Ctrl+Shift+F11) hides the
  menu, tab, level and status bars (the menu comes back at the top edge, Esc leaves); View → Line
  numbers turns the gutter off in the text and table views; View → Column ruler shows a scale of
  columns above the text (a tick per column, numbers every 10, counted from 0) with the caret's
  column marked, scrolling with the text and following tabs, wide characters and wrapped rows.
- **Toolbar** (View → Toolbars → Toolbar, off by default): icon buttons under the menu for new, open, save,
  cut, copy, paste, undo, redo, find (previous, next, replace, go to line), find in files, filter,
  word wrap, font, line numbers, column ruler, spaces and tabs, line breaks, table, hex and split
  views, read-only, follow and the command palette. Toggles show pressed while on, Save is grey
  until there is an edit, and the buttons that do not fit the window go into a » menu. Edit →
  Cut, Copy and Paste are in the menu too.
- **CSV toolbar** (under the tab bar: always over a table, over text with View → Toolbars → CSV toolbar):
  Text, then Comma, Semicolon, Tab, Pipe and Custom (your own character, chosen with ▾) split
  the document into columns as a table without changing the file; Columns ▾ has the selected
  column's commands (sort, statistics, chart, filters, group, pivot, compare, rename, move,
  export, delete) with Show all hidden and Clear selection; buttons for checking rows, sorting
  by the selected column, removing and counting duplicate lines, joining tables, exporting the
  selected columns or the table as JSON / Markdown / Excel, line numbers, the column ruler, and
  the Header menu.
- **Other**: line numbers, zoom (Ctrl+wheel), word wrap (off by default; View → Wrap at the window
  width or a column, View → Ruler at column), light/dark theme,
  read-only toggle (auto for read-only files), external change detection with Reload, and a
  **File → Properties…** (Ctrl+I): size, backing, encoding, origin, and from one background pass
  the exact line count, line breaks by kind, the longest line, NUL and non-UTF-8 bytes (with Go
  to), the first and last time, and on request the SHA-256 (`bigtext-cli stats` prints them too).
  **follow (tail) mode** for growing logs that resumes indexing where it stopped. Like
  `tail -F` it survives log rotation: when the file is truncated (copytruncate) or renamed away
  and created again, it goes on in the new file, with a button to open the rotated one
  (`app.log.1`); the status bar shows FOLLOW ×n.
- **Alerts on new lines** (View → Follow file → Alerts on new lines…): patterns for a followed tab — text or
  regex, with case and whole-word options, and a menu of recent ones. Each complete line added
  from then on that matches one is listed (a click goes to it), counted on the tab (🔔3 while you
  are elsewhere) and in the status bar, and announced with a **system notification** (Windows'
  notification area — a click brings BigText to that line; Linux `notify-send` or the
  notification service; macOS Notification Center) and a **sound**, at most one every ten
  seconds with the lines in between counted in; the taskbar button flashes when BigText is in the
  background. Notifications can be kept to when BigText is in the background. Works for every
  kind of following: growing files, pipes, `tail -F` over SSH and container logs. Only the added
  bytes are read; the lines already there and a line still being written do not alert.
  **Smart alerts** in the same window say what no pattern can: **more than N error lines in M
  minutes** (ERROR, FATAL and CRITICAL lines and a web log's 5xx responses, by the lines' own
  times; once, and again only after the errors fell to half), **a message pattern the log has
  not had before** (compared with the patterns of the last 32 MB before the alerts started, so
  numbers, IDs and times make nothing new; by default only warning and error lines), and **a
  request that takes longer than N seconds** (web logs with request times). **Mute** for 15
  minutes, an hour or until resumed: the lines are still listed and counted, not announced.
  A day of an ordinary log with random errors gives no false signal (a test checks it).
- **Selecting lines with the mouse**: a click on a line number selects the line, a drag over the
  line numbers (or on into the text) selects whole lines, and Shift+click selects from the
  anchor's line to that one. A press in the narrow gap before the text puts the caret at the
  line's start, so a selection from a line's first character is easy to begin.
- **Column (block) selection**: Alt+drag, or Shift+Alt+arrows (Home/End, PageUp/PageDown; with
  Ctrl too), selects a rectangle. Copy copies it line by line; typing, Backspace, Delete and Tab
  change every row at once (one undo step); pasting as many lines as the block has rows puts one
  on each row. **Edit → Column editor…** fills the column with a number sequence (start, step,
  zero padding, hex) or the same text, on the block's rows or down to the end of the file as a
  rewrite on disk. Works without word wrap, up to 10,000 rows in the editor.
- **Text operations** (Edit → Text) on the selection, or on the whole document up to 64 MB:
  sort lines (A→Z, Z→A, by leading number), reverse, remove duplicate lines, UPPER / lower
  case, trim trailing whitespace, tabs ↔ spaces, and JSON pretty-print / minify (token by
  token: key order, numbers and escapes stay as written; JSON Lines stay one value per line).
  Runs on a worker and is one undo step. Above 64 MB, case, trimming, tabs and JSON formatting
  stream through the whole file instead and replace it on disk (optional `.bak`); the same code
  runs as `bigtext-cli transform --op upper|lower|trim|tabs|untabs` and `format --json`.
- **Sorting files of any size**: with nothing selected, Sort lines and Remove duplicate lines on a
  document over 64 MB sort it through temporary runs and a k-way merge and replace it on disk;
  **Count duplicate lines…** opens each line with its count, most frequent first, as a table.
  `bigtext-cli sort [-r] [-n] [-i] [-u]` and `uniq [-c]` do the same.
- **Run a command on the text** (Edit → Run command on selection…, Ctrl+Shift+R): `sort | uniq
  -c`, `jq .` or `python fix.py` gets the selection or the document on its standard input, and
  its output replaces the selection (one undo step), opens in a new tab or only its exit code is
  shown; both stream through pipes and a temporary file, with Cancel in the status bar. The shell
  is cmd, Git Bash or WSL on Windows. Saved commands become **Edit → External tools** with
  `{file}`, `{dir}`, `{line}`, `{col}` and `{selection}` filled in (`code -g "{file}:{line}"`).
- **Decode and encode** (Edit → Text): Base64 (either alphabet; a JWT shows its header and payload),
  URL `%xx`, hex, HTML entities and JSON string escapes, on the selection or the word at the
  caret. A result that is not text for the document (bytes, characters its encoding lacks) opens
  in a window with Copy and Open in a new tab instead of replacing anything.
- **Font** (View → Appearance → Font…): the monospaced fonts installed on the system (Consolas, Cascadia,
  JetBrains Mono, DejaVu Sans Mono, Menlo, …) or any `.ttf`/`.otf`/`.ttc` file, with a preview
  and a warning for fonts that are not monospaced; the built-in font stays as the fallback
  for missing characters. Kept across sessions.
- **Every script on the cell grid**: Chinese, Japanese and Korean characters and most emoji take
  two columns, accents and other combining marks none, as in terminals; a letter with its
  marks, a Hindi syllable or an emoji sequence is drawn as one, and every character fills its
  own cells, so the caret, the selection and the columns stay in step whatever the font.
  Characters the built-in fonts lack (Arabic, Hebrew, Hindi, Thai, Korean, Japanese,
  Vietnamese, Ethiopic, Tibetan, symbols…) get a system font that has them (Segoe UI, Nirmala
  UI, Leelawadee UI, Malgun Gothic, Yu Gothic, Noto…), found on a worker the first time such a
  character is on screen, so starting up reads no big font files. The caret steps over a
  letter's marks with it, and an input method's candidate window opens at the caret, with the
  text being composed shown there.
- **Right-to-left text in reading order**: a line with Arabic or Hebrew is laid out by the
  Unicode Bidirectional Algorithm (UAX #9), each line on its own, its direction taken from its
  first letter: right-to-left words read right to left, numbers and Latin words inside them
  keep their own order, and Arabic letters are joined. The caret is drawn where the letters
  show, a click lands between the letters under the pointer, and a selection that crosses the
  edge of a right-to-left run shows as the pieces it covers. Table cells are laid out the same
  way, and a cell that starts in Arabic or Hebrew is aligned right. Rows without right-to-left
  letters cost nothing more: their bytes are only scanned for them (about 35 ns for a log
  line); a row with them takes about 7 µs for 120 characters. Explicit direction controls
  (U+202A–U+202E, U+2066–U+2069) are not applied, so they cannot rearrange code the way the
  "Trojan Source" attack does. **View → Marks → Right-to-left text in reading order** turns it off (the
  stored order, as before); kept across sessions.
- **Interface languages**: English, Russian, Uzbek, Simplified Chinese, Spanish, Brazilian
  Portuguese, German, Turkish and Traditional Chinese (Taiwan) (View → Appearance → Language), kept across
  sessions; a first start speaks the system's language when it is one of them (`zh-TW`,
  `zh-HK`, `zh-MO` and `zh-Hant` pick Traditional Chinese). In Chinese a system font with its
  characters (Microsoft YaHei, or Microsoft JhengHei for Traditional, PingFang, Noto Sans CJK…)
  is added behind the built-in fonts.
  A unit test checks that every interface text has all eight translations with the same
  placeholders. Error details that come from the operating system stay in English.
- **Command palette** (Ctrl+Shift+P): type a few letters of any command (menus, views, text
  operations) and press Enter. **Help → Keyboard shortcuts** lists every command with its key;
  click a key and press a new one to change it (a key taken from another command is moved,
  with a note). Changes are kept across sessions.
- **Bookmarks** (Ctrl+F2, F2 / Shift+F2) that stay on their lines while you edit, undo and redo.
  **Edit → Note on this line…** (Ctrl+Shift+F2) bookmarks the line and puts a note on it; the
  note shows over the line numbers (a bookmark with a note has a flag). **Edit → Bookmarks…**
  lists the bookmarked lines with their notes and text: a click goes to a line, the notes are
  edited in place, and **Copy as Markdown** / **Save as Markdown…** hand the findings on — a
  heading per bookmark with its line number and note, and the line in a code block. The notes
  are kept with the session (and named sessions), and **AI → Incident report from bookmarks**
  reads them too.
- **Investigation cases** (File → Investigation case…): the lines of an incident from several
  files (local, web, S3, SSH, inside an archive or a compressed file) in one `.bigtext-case` file
  to keep or hand on. **Edit → Add line to case** (Ctrl+Alt+F2) adds the caret's line or the
  selected lines, and the Bookmarks window adds a file's bookmarks with their notes. The case
  keeps each file's path (also relative to the case, so a folder moved to another computer still
  works), size, time and a hash of its start, and for each piece of evidence its place, line
  number, the line's timestamp and zone (and UTC), a hash, a short excerpt and a note — never the
  files themselves, and no passwords or signed parameters of an address. **Check** tells which
  files grew, changed or were replaced and which lines are still in place; **Find moved lines**
  finds a line again after lines were written above it. A click on a line opens its file with
  the lines selected; the case sorts by time and is copied or saved as a Markdown report.
  Opening a `.bigtext-case` (File → Open, the command line, drag and drop) shows it in the
  window and opens nothing else, and the case has paths and excerpts in it: look before sharing.
- **Split view** (Ctrl+\\): two panes over one document with independent scrolling.
- **Syntax highlighting** for logs, JSON (with `//` and `/* */` comments too), XML/HTML, CSV/TSV, SQL, INI/TOML, YAML (keys, anchors,
  tags, block scalars), CSS/SCSS/Less, Markdown (headings, emphasis, links, fenced code),
  Dockerfiles and Makefiles (their commands as shell), and for
  code in Python, JavaScript, TypeScript, Java, Kotlin, Swift, Dart, C#, C/C++, Go, Rust, PHP, Ruby, Lua,
  PowerShell and shell scripts
  (Bash; a script without an extension is known by its `#!` line): keywords, strings, numbers,
  comments, types, function calls, constants, variables, annotations, decorators, attributes,
  macros, lifetimes, regular expressions, heredocs and preprocessor lines (and the HTML around
  PHP's `<?php … ?>`) — computed only for the visible slice of the
  visible rows; View → Highlight as overrides the extension. Comments, strings and tags that
  span lines are followed: each row starts in the state the row above left (remembered while
  you scroll), and after a jump the 64 KB above the screen are read to find it, starting at a
  line that begins a declaration.
- **Code looks like it does in a code editor**: One Dark colours (One Light on the light theme)
  on a softer background, slightly taller rows, the caret's line number lit, and thin indent
  guides at each level instead of whitespace marks (the step — 2 or 4 spaces, or tabs — is
  guessed from the start of the file; blank lines carry the guides of the lines around them).
  Show spaces and tabs is switched for code apart from other text, so logs can keep showing it.
  **View → Appearance → Theme → Code colours** picks the palette of code apart from the interface's theme:
  One Dark / One Light (following the theme), Monokai, GitHub Dark, GitHub Light, Solarized Dark
  or Solarized Light — background, text, line numbers, caret and every kind of token; Copy as
  HTML uses it too. The high-contrast themes and colour-blind-safe colours keep their own.
- **CSV / TSV table view**: `.csv` and `.tsv` files open as a table (View → View mode → Table view or
  Ctrl+T switches any file between table and text). The delimiter (comma, semicolon, tab, pipe)
  is detected from the first records and can be changed in the CSV toolbar; quoted fields follow
  RFC 4180, and a record whose quoted fields hold line breaks is one row (the gutter shows the
  line it starts on). A background pass (about 1 GB a second, one byte of memory per 64 KB)
  finds where such records start, so this works from any point of a huge file; until it has
  read that far, rows there are lines. The first row is a pinned header, numbers align right, columns fit their content
  (drag a header border to resize, double-click it to fit again). Like the text view it reads
  only the rows on screen, so a 10 GB CSV scrolls as fast as a small one. Click a cell to put
  the caret there. **Enter or a double click edits the cell in place** (typing over it replaces
  its value; Ctrl+T shows the cell in the text view): Enter saves and goes down, Tab / Shift+Tab save
  and go right / left, Escape cancels, a click elsewhere saves. Each saved cell is one undoable
  edit; a quoted field stays quoted, and a value that needs quotes gets them. A value with line
  breaks opens in the text view. The arrow keys, Home / End,
  PageUp / PageDown and Ctrl+Home / Ctrl+End move the caret from cell to cell and the table
  follows it (up and down keep the column through shorter rows); with Ctrl the arrows scroll
  without moving it. Find next, Go to line and Find All results bring the cell with the caret
  into view, sideways too.
- **Delete CSV columns**: click column headers to select them (Ctrl+click adds, Shift+click
  selects a range), then **Delete columns** (or the Delete key) removes them and their values
  from every row, after a confirmation that names them. Files up to 64 MB change as one undoable
  edit (Ctrl+Z); larger files are rewritten on disk like Replace All (temp file, atomic swap,
  optional `.bak`) in one streaming pass with bounded memory.
- **Share safely** (File menu): the selection, or the whole document, with secrets and personal
  data hidden before it goes into an issue or a ticket: tokens (Bearer, Basic, JWT, and
  GitHub tokens, AWS access key ids, Slack tokens, Stripe secret keys and Google API keys even
  with no name in front), Authorization, API key and Cookie headers, secrets in URLs (`?token=`, `&sig=`), named
  secrets (`password=`, `"secret": "…"`; the name stays), e-mail addresses, and on request IP
  addresses and your own regular expressions (the first group, or the match). Each value
  becomes a label like `<email-3f9a2c>`: the same for the same value within one export, so
  lines can still be followed, and made from a hash with a random salt, so it cannot be turned
  back. A preview shows the first lines exactly as they will be written, with how many values
  of each kind were hidden; then **Copy** (up to 4 MB) or **Save as…** (any size, streamed with
  progress). The rules find common secrets, not every one: look at the preview before you
  share (`bigtext-cli redact`).
- **Export and split** (File menu): **Export lines…** writes a line range (say 100,000–200,000)
  to a new file, **Save selection as…** writes the selection, and **Split file…** cuts the
  document into `name.part001.ext`, `name.part002.ext`, … of a given size in MB or number of
  lines, always at line breaks (UTF-16 parts each get the byte order mark); a CSV shown as a
  table is cut only between records, and its number of lines counts records; **Repeat the
  header row in every part** (on by default for a table with a header) starts each part with
  the column names, as Excel needs. All of them
  stream on a worker with progress and Cancel in the status bar.
- **CSV column tools** (right-click a column header in the table view): sort rows ascending or
  descending (numbers numerically, text ignoring case, empty values last, header kept; files
  up to 1 GB), **Statistics…** (rows, empty, distinct values, numeric sum/mean/min/max and the
  most frequent values, in one streaming pass), **Filter rows by this column** (the filter
  then only counts matches inside that field), **Rename…**, **Move left/right**, and **Export**
  the column or the selected columns to a new CSV. Like Delete columns, changes to files up
  to 64 MB are one undo step; larger files are rewritten on disk (temp file, atomic swap,
  optional `.bak`).
- **Compare files** (File → Comparison → Compare with…): streaming line diff of two huge files with bounded
  memory; identical stretches are skipped at memory speed (1 GB vs 1 GB with two changed lines:
  0.6 s, ~2 MB of memory). Click a difference to jump there in either file; F7 / Shift+F7 step
  through them; **Compare with tab ▸** picks another open file; Swap A↔B turns it round.
  It can ignore white space, case, timestamps and a mask regex (`bigtext diff -w -i -t --mask`).
  Unsaved edits are compared too; **Compare with the saved file** shows what you changed
  before Ctrl+S, **Compare with the backup (.bak)** what the last save changed.
  **View → Window → Compare side by side** shows the other file beside the document: removed lines red
  with −, added green with +, the changed part of a changed line brighter, and the two panes
  scroll together (the pane under the pointer leads).
  **Save as .diff…** in the compare panel writes a standard unified diff (3 lines of context,
  streamed, any size); **File → Comparison → Apply patch…** applies a .diff/.patch to the document as one undo
  step, finding a hunk up to 4,096 lines away when it matches only one place there and listing
  the hunks it could not place.
- **Compare two texts** (File → Comparison → Compare two texts…, also on the toolbar and the start screen):
  two sides to paste or type a text into, or to open a file on each. A paste or a file that
  fills the second side starts the comparison: side A opens as a tab with B beside it, as
  above. Pasted texts are temporary files, deleted on exit. File → Comparison → Compare with… with no file
  open opens it too.
- **Compare binary files** (File → Comparison → Compare binary files…): two files compared byte by byte at
  the same offsets, as `cmp` does, of any size. They open side by side in the hex view and
  scroll together; the bytes that differ are marked on both sides and on the scroll bar, and
  F7 / Shift+F7 go through the differences. A panel below lists them (offset, length, the first
  bytes of A and of B) with how many places and bytes differ and whether the sizes do. Bytes that
  differ fewer than 8 equal bytes apart are one difference, and a longer file's tail is one.
  Archives and compressed files are compared as they are on disk, not unpacked. The Compare two
  texts window switches to it when a file opened on a side looks binary, and File → Compare
  with… does it for a file in the hex view. `bigtext-cli diff-bytes A B [-l]`.
- **Lines only in this file…** (Search): the lines of one open file that occur nowhere in another,
  whatever their order, listed below the text with jumps, Save lines… and Copy lines; ignore
  timestamps and mask ids to compare two runs of a job. Works on files of any size (the other
  file's line hashes spill to disk past 25 million). `bigtext only-in A B -t --mask RE`.
- **Log tools**: a **level bar** above logs (ERROR / WARN / INFO / DEBUG lines in the filter view,
  F8 / Shift+F8 to the next / previous error); **Search → Time histogram** (Ctrl+Shift+H), a bar
  chart of lines and errors per second, minute, hour or day, click a bar to go there;
  **File → Convert data → Merge logs by time…**, several logs in timestamp order with each line labelled in its
  file's colour. Timestamps: ISO 8601 with time zones, Unix seconds / milliseconds, syslog,
  Apache, Java and .NET formats with AM/PM; hovering a Unix time shows it as a date.
- **Follow an id**: request, trace, span and session ids on the caret's line (`request_id=…`,
  `"traceId": "…"`, bare UUIDs) show as chips in the status bar; a click or Ctrl+Shift+I filters
  the file to that id's whole log entries and shows when it was first and last seen, how long it
  took and how many errors it had. **Search → Id patterns…** edits the keys.
- **Trace waterfall** (Search → Trace waterfall…): the distributed traces of an OpenTelemetry
  export (OTLP JSON, as the collector's file exporter writes it), a Jaeger or Zipkin JSON export,
  or JSON log lines that carry a trace id, a span id and a duration or an end time. The traces
  are listed slowest first (or by errors, spans, start time; filtered by id, span name or
  service), and the chosen one is drawn as a waterfall: each span under its parent with a bar
  for when it ran, coloured by service and red for errors, spans whose parent is not in the
  file marked. ▸ folds a span's children; a click goes to the span's record (its id selected
  when a line holds many spans); **Filter the log to this trace** follows its id. The trace on
  the caret's line is chosen when the window opens. A 400 MB export of a million spans is read
  in about a second; `bigtext-cli traces FILE [TRACE_ID]` lists the traces as CSV or prints one
  as a text waterfall. Plain text logs are not guessed at: a line without a duration and a
  parent span id says nothing about which call made which.
- **Log fields** (View, Ctrl+Shift+L): the caret's JSON Lines or logfmt (`key=value`) line as a
  key → value table that follows the caret (nested objects as `user.id`, escaped stack traces
  shown as lines). Each field can filter the file to its value or away from it, highlight it,
  or **count its values** over the whole file into a table (lines, share, first and last time).
- **Time range**: the search bar's **Time** button sets "from 14:30 to 14:35" (or ±30 s / ±5 min
  around the caret's line); Filter, Find All and the level bar then read only those lines, found
  with two binary searches instead of a full pass.
- **Message patterns** (Search → Message patterns…): the log's lines grouped by template —
  timestamps dropped, numbers, hex ids, UUIDs, IPs and paths replaced by `<n>`, `<hex>`,
  `<uuid>`, `<ip>`, `<path>` — with counts and levels, most lines first (the noise) or rarest
  first (the anomalies); a click shows only that template's lines.
- **Compare logs, before and after** (Search → Compare logs (before / after)…): two open logs,
  or two time ranges of one (before and after a deploy: `14:00`–`14:30` against `14:30`–`15:00`),
  side by side. A summary gives the lines, the time span and the number of message patterns on
  each side, and for web server logs the requests, the 4xx and 5xx rates and the p50, p95 and
  p99 request times; then every message pattern with its lines and share on both sides and the
  change in percentage points, biggest changes first, or only the patterns new in B or gone
  from A. A side without data for a number shows N/A, never 0. A click on a pattern shows its
  first line; **Copy as Markdown** / **Save as Markdown…** give the report
  (`bigtext-cli compare-logs BEFORE AFTER`, or one log with `--a-to 14:30 --b-from 14:30`).
- **Web server and syslog formats**: nginx and Apache access logs (the common and combined
  formats, also with a virtual host first or more fields after them; a number of seconds there,
  as nginx's `$request_time`, is the request time), AWS Application and Classic Load Balancer
  logs, IIS logs (W3C extended: the `#Fields:` lines name the columns, also when they change in
  the middle of a file) and syslog (RFC 3164, also with RFC 3339 times as rsyslog writes them,
  and RFC 5424) are recognised from their first lines. **File → Convert data → Open log as table** splits such
  a log into a table with a column per field — method, URL, status, user agent, AWS's
  processing times, syslog's facility and severity — with access log times as ISO 8601, ready
  for sorting, statistics and pivots (`bigtext-cli convert FILE --to csv`).
- **Log formats of your own** (File → Convert data → Log formats…): a regular expression with a named group per
  column, such as `(?P<time>\S+ \S+) \[(?P<thread>[^\]]+)\] (?P<level>\w+)\s+(?P<msg>.*)` for an
  application's log. The window tries the pattern on the open log as it is typed — the mistake
  in it, the columns, how many of the first lines match and the first rows split into the
  columns — and keeps the formats with the settings (Help → Export settings takes them along).
  A log whose first lines mostly match a saved format, and that is in none of the known formats,
  opens as a table with Open log as table, its columns serve field queries
  (`.level = ERROR and .logger = com.shop.Pay`), and `bigtext-cli convert` and `query` read it
  the same way.
- **Web log report** (Search → Web log report…): one pass over an nginx / Apache, AWS load
  balancer or IIS log gives the requests by status code, the **top URLs** (requests, share, 4xx,
  5xx, bytes sent, mean and longest time), the **requests and 5xx errors per minute** with a
  chart, and the **1,000 slowest requests** with their times and clients. A URL filters the
  file to its requests, a minute or a slow request goes to its line, and each report opens as a
  table or is saved as CSV. A 1 GB log takes under 2 seconds (`bigtext-cli report FILE`, or
  `--urls`, `--minutes`, `--slow` for one report as CSV).
- **Time gaps** (Search → Find time gaps…): every place where the next timestamp is at least N
  seconds later — or earlier, when the clock went back — largest first; click one to go there.
  The status bar shows **Δ** since the previous timestamped line for the caret's line.
- **Find in files** (Search, Ctrl+Alt+F): the pattern in every `*.log` (or any pattern) file of a
  folder and its sub-folders, listed as `file:line`; click to open the file there.
- **Saved searches** (★ in the search bar): a pattern with its options, `!` and column under a
  name, applied as a filter with one click.
- **Brackets and quotes pair themselves in code** (and JSON): `(`, `[`, `{`, `"`, `'` and, where
  they are strings, backticks get their partner after the caret when nothing but space or a
  closing character follows; a selection is wrapped instead; typing the closing one over its
  partner steps over it; Backspace between an empty pair removes both; Enter between `{}`,
  `[]` or `()` puts the closing one on its own line below an indented empty one, and after an
  opening bracket or a Python `:` the new line is indented one step more. A quote does not pair
  after a letter (`don't`), and a Rust `'` never does (lifetimes).
- **Toggle comment** (Edit → Toggle comment, Ctrl+/): the selected lines, or the caret's, get
  the language's line comment (`//`, `#`, `--`) at their common indentation, or lose it when
  they all have it; blank lines are left alone. XML and HTML get `<!-- … -->` around the lines.
  One undo step; the caret moves with the text.
- **Right-click menus**: in the text, the clipboard commands, highlighting and filtering by the
  selection or the word at the caret, and submenus for the text tools, bookmarks and folding; on
  the line numbers, whole lines (cut, copy, delete, duplicate) and bookmarks. A click outside the
  selection moves the caret there. In the table, a cell's value to copy or filter by, and on a
  row number the whole record.
- **Multiple cursors**: Ctrl+D adds the next occurrence of the selection, Alt+F3 selects all
  of them, Ctrl+Alt+Up/Down add a cursor on the line above or below, Alt+Shift+I splits the
  selection into lines, Ctrl+click and Alt+click add a cursor; typing, paste, Backspace,
  Delete, Enter and Tab change the text at all of them, and the arrows (by words with Ctrl)
  move them all.
- **Markdown preview**: `.md` files open rendered: headings, tables, task lists, code blocks in
  colour, GitHub alerts and links (a link to a local file opens it in a tab). The Markdown bar
  switches between Source, Split (the source with a live preview beside it, scrolling together)
  and Preview (also View → View mode, Ctrl+Shift+M and Ctrl+Alt+M), and the choice is remembered
  for each file. The bar also has the formatting buttons, Format table, and the outline of
  headings; View → Toolbars → Markdown toolbar shows it for other files too. Enter continues
  a list or a quote, and folding folds heading sections. In the preview a click ticks a task, a
  double click goes to the source, and a jump (find, go to line) scrolls to its block. Pictures are
  shown as their text. File → Export → Export Markdown as HTML… writes a self-contained page,
  streaming, of a file of any size; the preview of a file over 2 MB shows the part around the
  current position. HTML inside Markdown is shown as text, not run.
- **Matching brackets and tags** highlighted next to the caret; Ctrl+] jumps to the partner.
  **View → Marks → Show spaces and tabs** shows them as `·` and `→` (on or off for code and for other
  text separately); **View → Marks → Show line breaks and end of file** marks LF / CRLF / CR as `↓` / `↵` /
  `←` and the end of the file as `[EOF]`.
- **JSON and XML**: **View → View mode → Structure** (Ctrl+Shift+J), an outline opened node by node (fine for a
  root array of millions of items, or an XML element tree), jumping to a path like `$.items[1234].id`
  (or `/catalog/item[1234]/price`) and copying the
  path at the caret; **View → View mode → Open JSON Lines as table**.
- **Folding**: View → Folding ▸ Fold (Ctrl+Shift+{) folds the object, array or XML element at
  the caret into one row with a "… 1,234 lines …" chip (a click opens it again); Fold all at
  level 1 or 2 folds a JSON document's values at that depth. The ranges are found in the
  background, so folding the root of a multi-GB array does not block.
- **JSON path in the status bar**: `$ › items › [1234] › city` for the value at the caret, live
  as it moves; a part jumps to that parent, a right-click copies the path. Deep in multi-GB files
  it is found from checkpoints one background pass records every 8 MB.
- **Field queries** (the search bar's **{}**): one query for every structured log, in the filter
  view — JSON Lines by their keys (`.level == "error" and .duration > 500`, `.user.id = 42`),
  logfmt (`key=value`) lines the same way, and web server and syslog logs by their columns
  (`.status >= 500 and .method = POST`). Conditions: `==`, `!=`, `<`, `>`, `<=`, `>=` (as numbers
  when both sides are numbers, as times when the value is a time: one without a date compares
  with the time of day, so `.time >= 10:00 and .time < 11:00` is an hour), `in (a, b, "c d")`,
  `contains`, `~` (a regular expression), `exists` and `missing`, joined with `and`, `or`,
  `not` and parentheses (`and` binds tighter). A mistake is shown with the character it is at
  (`bigtext-cli query FILE -q …`, also as `jsonl`).
- **SQL dump tables** (File → Convert data → SQL dump tables…): a mysqldump (MySQL, MariaDB), a pg_dump in
  plain format or an SQLite `.dump`, read in one pass (about 1 GB a second): its tables with
  their rows (INSERT rows or COPY lines) and sizes, in the dump's order or largest first. A
  click goes to a table's CREATE TABLE. **Save this table as…** (or several checked tables as
  one file) writes everything of those tables — DROP and CREATE, the rows, the keys and indexes,
  the triggers, and for PostgreSQL the sequences they own and the foreign keys added after the
  data — with the dump's opening and closing settings and what it defines before its tables
  (a trigger's function, a column's type), so the file restores on its own; or opens it in a
  tab. **Split into a file per table…** writes files that restore the whole dump in the order of
  their names: `NAME.0-before-tables.sql`, `NAME.1-TABLE.sql` per table,
  `NAME.2-after-tables.sql` (views, routines, events, foreign keys). Strings, quoted names,
  comments, MySQL's `/*!…*/` and `DELIMITER`, PostgreSQL's dollar quotes and COPY blocks are
  understood, so a `;` in a string ends nothing (`bigtext-cli sqldump`).
  **A table's rows** (right-click a table): its INSERT values or COPY lines split into columns
  named by its CREATE TABLE (or the INSERT's or COPY's column list; `column_1`… when the dump
  names none), with strings unescaped and NULL kept apart. **Show its rows** puts the first 100
  in a grid under the list; **Open its rows as a table** opens them all as a CSV table; **Save
  its rows as CSV… / JSON Lines…** writes them (NULL empty in CSV, `null` in JSON, numbers of
  number columns as numbers), about 120 MB of dump a second. Nothing is executed
  (`bigtext-cli sqldump FILE rows TABLE [--format jsonl] [--limit N]`).
- **Parquet and Arrow files**: a Parquet file (`PAR1` at both ends), an Arrow IPC file (Feather
  v2, `ARROW1`) or an Arrow IPC stream (`.arrows`, `.arrow`, `.feather`, `.ipc`) opens as a table
  of its rows: they are written as CSV into a temporary copy (like an unpacked file) that opens
  once its first megabyte is there, the rest appearing as it is read, with progress and Cancel.
  The copy is read-only, its banner names the format, and the session remembers the file.
  Values are written the way Arrow formats them: times in their own zone
  (`2026-12-08T15:00:00+05:00`, `…Z` for UTC), decimals exact, binary as hex, lists, structs
  and maps as text (`[1, 2]`, `{x: 1, y: a}`), NaN and infinities as words (null in JSON Lines,
  which has no such numbers), nulls empty. Every Parquet codec (Snappy, gzip, Brotli, LZ4,
  Zstandard), data pages v1 and v2, dictionaries, and compressed Arrow buffers (LZ4, Zstandard)
  are read. **File → Parquet / Arrow file info…** reads only the footer: the rows, row groups
  and size; each top-level column with its Arrow type, nulls and min / max (from the statistics
  of every row group, where the file has them); how Parquet stores each leaf column
  (`tags.list.element`: physical and logical type, compression, compressed and uncompressed
  size, nulls); the row groups (an Arrow file's record batches) with their rows and sizes; the
  key-value metadata (such as pandas' and `ARROW:schema`) and the schema as Parquet prints it,
  all copyable as text. The checked columns open in a new tab as a table (only those columns
  are read) or as JSON Lines, nested values kept as JSON objects and arrays; such a tab is not
  reopened by the session. Rows are read a row group at a time, in batches of up to 8,192 rows,
  so memory stays flat: a 100 MB file of 10 million rows becomes 1.3 GB of CSV in about 7
  seconds with about 35 MB of memory. A damaged or truncated file is an error that says so,
  never a crash (`bigtext-cli parquet FILE [--json]`, `--rows`, `--jsonl`, `--columns A,B`,
  `--head N`, `-o OUT`). Parquet and Arrow support is the `parquet` Cargo feature, on by
  default; a build without it says so when such a file opens.
- **Convert**: a JSON array to JSON Lines and back, and logfmt (`key=value`) logs to a table
  (File → Convert data → Open log as table, `bigtext-cli convert`).
- **Check JSON** (Search): strict checking of a JSON document or of JSON Lines line by line, with
  the problems listed and clickable (`bigtext-cli validate`).
- **JSON fields…** (View): every key path of JSON records with types, counts, nulls, number
  ranges and examples; copy as a JSON Schema sketch (`bigtext-cli stats --fields`).
- **Compare JSON with…** (File): two JSON files compared by structure, key order and formatting
  ignored (`bigtext-cli jsondiff`).
- **Tables find their header**: Excel's `sep=;` line, comment and title lines before the table
  are skipped (and kept as they are by sorting and other rewrites), and a table of numbers is
  shown without a header row. A header with one field more or less than the rows (rows that end
  with a delimiter, a column more or less) is still the header, not a title. The CSV toolbar's
  **Header** menu switches the header row and sets the lines to skip and the quote (`"` or `'`).
- **Freeze and hide columns** in tables (a header's right-click menu): frozen columns stay on the
  left while the rest scroll; hidden ones leave the view, not the file.
- **Join tables** (File → Convert data → Join tables…): the rows of one table with the matching rows of another,
  by a key column, as a new table (`bigtext-cli join`).
- **Compare tables by key** (a column's menu → Compare table by this column…): two tables paired
  by a key whatever their row order; the rows changed (with the changed columns and
  `old → new` values), removed and added open as a new table. Columns pair up by header name;
  any size, through hash buckets on disk (`bigtext-cli diff-table A B --on id`).
- **Pivot tables** (a column's menu → Pivot by this column…): rows by one column (or by hour, day
  or month), columns by another, counts or sums in the cells (`bigtext-cli pivot`).
- **Add column…** from an expression over the row (`{price} * {qty}`, `substr({ts}, 0, 10)`,
  `if(…)`, `regex(…)`), previewed as you type (`bigtext-cli derive`).
- **Chart…** of a column: the distribution of its numbers, times or most frequent texts as bars
  under the table; a bar filters the rows to it.
- **Check rows…** (a column's menu, or View → View mode → Check table rows…): every record with another field
  count, a stray or unclosed quote, a control character or text in a number column, listed under
  the table with its line; **Save rows…** writes them to a file.
- **More table tools**: **Group rows by this column…** (counts, with sums of another column),
  **Filter rows by conditions…** (several conditions at once), and export as JSON, JSON Lines,
  Markdown or Excel (.xlsx).
- **Folder side bar** (File → Open in another way → Open folder…, Ctrl+Shift+O; View → Side bar, Ctrl+Shift+E): a
  folder's files as a tree on the left, as in Sublime Text — folders first, names in natural
  order (`file2` before `file10`), each file's size, the open file marked. A click opens a file
  or expands a folder; a folder is read only when it is expanded, on a worker, so a folder of a
  million files or a slow network drive never stalls the window, and only the rows on screen
  are drawn. **Filter names** narrows the tree to matching names in the folders read so far.
  Right-click: Find in files here, Open terminal here, Show in folder, Copy path, Open with the
  default app, and **New file…**, **New folder…**, **Rename…** (the name is selected without
  its extension) and **Move to the Recycle Bin** (the Trash on macOS and Linux, after asking),
  so a mistake can be undone there. A new file opens in a tab; the tabs of renamed files move
  with them; a file with unsaved changes stops a rename or a move until it is saved or closed.
  `bigtext FOLDER`, dropping a folder on the window or opening one from another launch shows it
  there; the folder, the expanded folders and whether the side bar shows are
  kept with the session, and the folders are read again when BigText comes back to the front.
  Find in files starts in the open folder. `.git`, `.svn`, `.hg`, `.DS_Store` and `Thumbs.db`
  are hidden.
- **Remote files and URLs** (File → Open in another way → Open remote file or URL…, Ctrl+Shift+U, or on the command
  line): `user@server:/var/log/app.log` or `ssh://user@server:2222/path` is read with the
  system's `ssh` and your keys or agent (no password prompts); `https://…` addresses over the
  web; and `s3://bucket/key` objects (see **Private S3 objects** below). **Read only what is
  shown** (the default) downloads
  nothing up front: a 50 GB file opens with its first megabyte read, and jumping to its end or
  middle fetches the 256 KB blocks around it (the status bar counts what was read). Over the
  web BigText uses range requests (a server that sends only whole files gets a download); over
  SSH one session sends the parts asked for, and **Find, Find next and Find all run on the
  server** with `grep` (UTF-8 files; Rust regex syntax goes to `grep -P` where it exists), so
  only the matches come over. Line numbers past the first megabyte are estimates (~), since
  counting them would read the whole file. **The whole file** downloads as a task with progress
  and Cancel in the status bar and opens read-only; **its last N MB, then follow** (SSH) opens at once
  and keeps adding what `tail -F` on the server sends, like a local log in follow mode
  (`bigtext -f user@server:/var/log/syslog` does the same). The copies are temporary and go
  away with their tabs; closing a followed tab ends its `ssh`, and errors (a refused key, a
  missing file) are shown in ssh's own words.
- **Private S3 objects**: `s3://bucket/key` is read with the AWS keys of the environment
  (`AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_SESSION_TOKEN`) or of
  `~/.aws/credentials` and `~/.aws/config` (`AWS_PROFILE` picks the profile;
  `AWS_SHARED_CREDENTIALS_FILE` and `AWS_CONFIG_FILE` move the files), each range request
  signed with Signature Version 4, so a private 20 GB log opens in place like a web file or
  downloads whole in signed 8 MB parts. The bucket's region comes from `AWS_REGION`,
  `AWS_DEFAULT_REGION` or the profile, and when none is set or it is another, from S3's answer.
  `AWS_ENDPOINT_URL_S3`, `AWS_ENDPOINT_URL` or the profile's `endpoint_url` points BigText at
  MinIO, Ceph, Cloudflare R2 or another S3-compatible store (objects by path there). With no
  keys, public objects open as before. The dialog says whose keys sign the requests. The keys
  stay in memory and are never written or logged; errors name the problem (no such object or
  bucket, a secret key that does not belong to its access key, an unknown access key, an
  expired session token, no permission) and where the keys came from, never the keys. Profiles
  that sign in with AWS SSO, take on a role or get their keys from a program are not read, and
  the error says so. Investigation cases check their `s3://` sources the same way.
- **Container and service logs** (File → Open in another way → Open container or service log…): a picker of
  **Docker** (or Podman) containers, also stopped ones, with their state; **Kubernetes** pods
  of the kubeconfig's contexts, with namespace, ready containers, status (CrashLoopBackOff in
  red) and restarts, a pod's container or all of them, and **its run before the last restart**
  (`--previous`, where a crash's error is); and **systemd services** with the whole journal and
  the kernel's messages. Everything runs on this computer or, with a server in the field, over
  SSH with your keys. The chosen log opens read-only — the last N lines, the last N minutes or
  all of it — **followed** as it grows (`docker logs -f`, `kubectl logs -f`, `journalctl -f`)
  or read once; a container's stderr comes in the same tab, line by line, and journal times are
  ISO 8601 for the time tools. The command is shown before it runs; closing a followed tab ends
  it. Only lists and logs are read: nothing is started, stopped or changed.
- **Go to file** (Search → Go to file…, Ctrl+P): a few letters of a file's name or path find it
  among the open folder's files, as in Sublime Text — `ftree` finds `folder_tree.rs`. Letters in
  the file name, at the start of a word and next to each other count more, and the matched
  letters are lit; `name:42` opens the file at line 42. The folder is listed on a worker (at
  most 200,000 files, without `.git`, `node_modules`, `target`, `__pycache__`, virtual
  environments and the like) and listed again after 15 s or ⟳; with no folder open the open
  tabs and recent files are offered.
- **Go to symbol** (Search → Go to symbol…, Ctrl+R): the functions, methods, classes, types and
  macros defined in a code file, indented under their class, with their line numbers; a few
  letters filter them as in Go to file and Enter goes there. Definitions are found line by line
  on a worker with the highlighter's help, so a `def` inside a docstring or a comment is not
  listed, nor a call such as `return format(x);`. Python, JavaScript, TypeScript, Java, Kotlin,
  Swift, Dart, C#, C/C++, Go, Rust, PHP, Ruby, Lua, PowerShell and shell scripts, as well as
  Markdown headings, CSS selectors, top-level YAML keys, Makefile targets and Dockerfile
  stages; the first 32 MB of a file are read.
- **Tabs and sessions**: Ctrl+Tab in most-recently-used order, pinned tabs, close other tabs /
  tabs to the right, drag to move; after the last tab (at the right end once the tabs do not
  fit) **+** opens a new tab (Ctrl+N) and **▾** lists every open tab (opened on the active one)
  to pick one with the mouse; **File → Sessions** saves the open files with positions,
  bookmarks, pins, filters and highlights under a name; **Edit → Copy file:line**
  (Ctrl+Shift+C) for `bigtext path:line`.
- **Recent files and session restore**: tabs, positions, bookmarks and settings come back on
  the next start (state in `%APPDATA%\BigText\state.txt` / `~/.config/bigtext`). **Portable
  mode** keeps them in a `BigText-data` folder next to the program instead (Help → Portable
  mode…), and **Help → Export / Import settings** carries highlights, key bindings, saved
  searches and the look to another computer.
- **Per-file memory**: an encoding chosen with Reopen with encoding, Highlight as, table, hex,
  follow, read-only and wrap, and a table's delimiter, header switch, dragged column widths and
  scroll come back whenever the file opens again (Open recent, a session, the command line).
- **First start**: over the empty document a page offers Open, Open folder and Open remote
  file, the recent files, the main keys (as you have bound them) and **Create a 1 GB sample
  log**: a web-service log written to the temporary folder on a worker, with a progress bar,
  and opened when it is complete (the next time it opens at once). Typing or opening a file
  makes the page go away. After an update, a note shows what changed in every version since the
  one used before (the newest eight), from the changelog built into the program, with a link to
  the full release notes.
- **Updates**: Help → Check for updates asks GitHub for a newer release. Checking by itself
  once a day happens only if you agree when BigText first starts (Help → Check for updates
  automatically changes it); until then nothing goes out on its own. A dialog shows the
  release notes of every newer version and installs nothing until you choose **Update now**;
  **Skip this version** stops the reminders until the next release. The download is checked
  against its size and the SHA-256 that GitHub publishes. An installed copy runs the new
  installer silently when BigText closes; a portable copy (zip, tar.gz) swaps its executable in
  place, and an AppImage swaps the AppImage file. **Restart now** reopens your tabs in the new
  version. A copy a package manager installed shows its command instead, so the manager keeps
  knowing the version: `cargo install bigtext`, `scoop update bigtext`, `brew upgrade bigtext`
  (or `brew upgrade --cask bigtext-app`), an AUR helper for `bigtext-bin`, and for the `.deb`
  and the `.rpm` `sudo apt install`, `sudo dnf install` or (on openSUSE) `sudo zypper install`
  with the download page.
- **Proxies**: the update check and download and files opened from `https://` or `s3://` go
  through `HTTPS_PROXY`, `HTTP_PROXY` or `ALL_PROXY` (with `NO_PROXY`) when one is set, and
  otherwise through the system's proxy, which VPN and proxy programs set: on Windows
  Settings → Network & internet → Proxy (its exceptions too), on macOS the network settings.
  HTTP and SOCKS5 proxies work; an automatic configuration script (PAC) is not read.
- **Ask BigText** (**AI → Ask BigText…**, Ctrl+K), optional and off until set up: ask about
  the open file in your own words and an AI model plans BigText's own steps, which run on your
  computer. The model never reads the file; it gets the file's profile (kind, size, encoding,
  log format and columns, levels, first and last time, CSV header or JSON keys, the first 12
  lines) and each step's short result (counts and at most 20 lines of 200 characters), so the
  cost of a question does not grow with the file. The steps: Find All (with a regular
  expression the model writes, checked by BigText's engine first: one that does not compile goes
  back to the model with the error), count, filter lines (with context), field queries, the log
  level filter (lines per level counted in one pass), a time range, the time histogram, message
  patterns, the top values of a field, the values a regular expression or its capture group
  matches with their counts (the IPs, URLs or error codes of a log, like
  `grep -o | sort | uniq -c`), for CSV and TSV tables the rows that meet conditions on columns
  named by their header, a column's statistics (empty cells, sum, minimum, maximum, mean,
  distinct and most frequent values) and rows per value with sums (GROUP BY), reading lines or
  the lines around one, time gaps and the selection; highlights, bookmarks, saved searches and going to a line; and changes to the file
  (Replace All, deleting the lines with a match, replacing a few lines), each shown with a
  preview of the first changes and made only after **Apply** (Undo takes it back). Each step is
  a card: its pattern can be changed before **Run**, how many of the first lines it matches is
  shown, and **Show again** brings its result back. Steps that only read run without asking
  with a local model, and with a cloud one once allowed. Answers are short, in the interface's
  language, with clickable `L123` line links; **Bookmark these lines** makes the lines an
  answer names bookmarks (its evidence), and ★ on a search step saves that search under the
  question's name. **AI → Explain the selection** asks about the selected text (the model reads
  only the selection); **AI → Incident report from bookmarks** has the model read the bookmarked
  lines with two lines of context each and write a Markdown report (what happened and when, the
  evidence with line numbers, the likely cause, what to check next); **Copy** and **Open in a
  new tab** under an answer keep it. For scripts, `bigtext-cli ask FILE QUESTION` asks the
  provider set up in the app (or one given with `--provider`, `--model`, `--url`, `--workspace`), runs the steps
  (never one that changes the file), prints each on stderr and the answer on stdout, or with
  `--json` the answer, the steps with their counts and lines and the tokens; `--plan` prints the
  first step planned without running it. A question may take up to 8 steps (an
  investigation: histogram, patterns over a time range, the context of a line) or 1; the panel
  shows the tokens used and, for Anthropic's models, the cost.
- **AI providers** (**AI → AI settings…**): Anthropic's Messages API (Claude; Claude Opus 5.5 by
  default, with prompt caching and a thinking effort to choose) and the OpenAI-compatible API
  for OpenAI, Google Gemini, Mistral, DeepSeek, xAI, Groq, OpenRouter, Qwen (DashScope), Kimi
  (Moonshot), GLM (Zhipu), any other compatible server, and models on your own computer
  (Ollama, LM Studio, llama.cpp, vLLM). The address and model are editable and the model list
  comes from the provider; **Test connection** checks the key and whether the model calls
  tools; without tool calling the model plans one step as JSON, which small local models manage
  more often. An Anthropic API key of the organization, not scoped to a workspace, needs the
  workspace's ID (**Workspace ID**, or `ANTHROPIC_WORKSPACE_ID`), sent as the
  `anthropic-workspace-id` header. Answers stream and can be stopped; busy providers are retried after
  `retry-after`. Keys: the provider's environment variable (`ANTHROPIC_API_KEY`,
  `OPENAI_API_KEY`, … or `BIGTEXT_AI_KEY`), else the system keychain (Windows Credential
  Manager, the macOS keychain, the Secret Service on Linux via `secret-tool`), else (portable
  copies, computers without a keychain) `ai-keys.dat`, encrypted with ChaCha20-Poly1305 with a
  key file or a passphrase; never the settings file. Privacy: lines sent to a cloud provider pass
  through Share safely's redaction (IP addresses too if chosen; for a local model only if
  chosen), one question sends at most 16 KB of file text (4–256 KB; past it results keep their
  counts and lose their lines), the first request to each cloud provider is shown before it is
  sent, a local journal of what was sent (`ai-sent.log`) is kept only if turned on, and a server
  on `localhost` gets no proxy and counts as local. Log lines are treated as data, not
  instructions: the model cannot change the file without your Apply, opens no links and runs no
  commands.
- **Which models work**: `tests/ai_eval.rs` asks 33 questions about four generated files whose
  answers are known (a plain log, an nginx access log, JSON Lines and a CSV table: "find all
  errors", "500 responses to /api/pay", "events of user 7", "people from Tashkent older than
  30"…) and scores each model on a valid first step, the right tool, the right count, an answer,
  the time and the tokens. `BIGTEXT_EVAL_PROVIDER=ollama BIGTEXT_EVAL_MODEL=… cargo test
  --release --test ai_eval -- --ignored --nocapture` prints the model's row
  (`BIGTEXT_EVAL_TOOLS=0` for one step as JSON). A scripted model that makes the right calls is
  run with every test, so the questions and their answers stay right. A count counts as found
  when a step finds it or the answer says it. Measured so far (on 2026-12-04, a measurement, not
  a recommendation):

  | Model | Where | Mode | Valid first step | Right tool | Right count | Answered | Time per question | Tokens per question |
  | --- | --- | --- | --- | --- | --- | --- | --- | --- |
  | qwen3.8:27b-q8_0 (Ollama 0.40, RTX 5090) | local | tool calling, up to 8 steps | 100 % | 97 % | 96 % | 100 % | 8.4 s | 14,200 |
  | qwen3.8:27b-q8_0 (Ollama 0.40, RTX 5090) | local | JSON, 1 step | 100 % | 97 % | 96 % | 100 % | 8.8 s | 6,200 |
- **A pattern from a description**: the find bar's **AI** button. Describe what to find, or
  tick **The selected lines are examples it must match**; the model writes the text or regular
  expression (and its case and whole-word switches), BigText compiles it and tries it on the
  examples, asking the model again with the problem when it does not compile or misses an
  example (twice at most), and shows how many of the file's first lines it matches. **Use** puts
  it in the find field; **Find All** runs it.

## Known limitations

- Regex matches are exact up to 1 MB of length across window edges; longer matches are found
  by re-searching with a growing window, capped at 256 MB (longer matches are reported
  truncated). A match longer than 1 MB that only ends past the overlap may be reported from a
  later start than strict leftmost-first semantics would give, and one that needs text after
  it to match at all (like `"[^"]*"` around a 2 MB value) can be missed where it crosses one of
  the 16 MB windows the file is searched in.
- **Whole word** with a pattern of plain ASCII letters checks word boundaries by ASCII (it is
  much faster that way): a word that goes on with a non-ASCII letter counts as ending there,
  so a whole-word `caf` also matches the start of `café`.
- Sorting lines, removing duplicate lines and the column editor's "down to the end" read lines
  of up to 16 MB; a longer line is handled as 16 MB pieces.
- Column numbers inside soft-broken lines (> 64 KB) are byte-based estimates (`Col ~N`).
- A CR-only line break is recognised only in files without LF line breaks (mixed CR is shown
  as a `←` placeholder; **Line endings on save** can turn such CRs into line breaks).
- Right-to-left text is laid out row by row on the cell grid, left-aligned in the text view
  (each row of a wrapped line and each soft-broken piece of a long line on its own). A row
  longer than 4 KB keeps the stored order, so a screen of minified JSON stays fast; with word
  wrap on, rows are as wide as the window. The arrow keys move through the stored order, and a
  block (column) selection and the list of Find All results use the stored order too. A joined
  Arabic word keeps a cell per letter, so it is drawn narrower than its cells, with space
  around it, and inside it the caret falls on letter boundaries that the joined glyphs only
  approximate.
- A Parquet or Arrow file is shown as a CSV copy of its rows: it cannot be edited or saved
  back as Parquet, and its statistics are the footer's (a file written without them shows no
  min / max). A pandas index is a column like the others, in the file's order. An old Parquet
  file whose stored Arrow schema and column type disagree (pyarrow's `version="1.0"` with
  nanosecond times) shows its times in UTC instead of their zone; the instants are the same.
- On Linux/macOS a file that another program truncates while it is open shows what was read
  before, and reads past its new end fail (the file is offered for reloading): open files
  are read in blocks, not mapped, so this cannot crash BigText.
- Syntax highlighting of a file over 64 KB in a language with comments and strings that span
  lines (code, SQL, HTML, …) takes a background pass from the start (200–700 MB a second, about
  40 bytes per 64 KB), so after a jump a row starts in the comment or string it is in. Until
  the pass gets there, it looks 64 KB above the screen, and a comment or string opened further
  up is not seen until you scroll through it from above.
- In the CSV table, a quote that opens a field and is never closed makes the rest of the file
  one record, as RFC 4180 reads it; the table shows it in 64 KB pieces (`↪`).
- The file comparison compares lines by 64-bit hash + length (a collision would hide a
  difference; astronomically unlikely) and re-synchronises within 4,096 lines / 16 MB. It
  reads the whole document again however small the edit, and a comparison does not follow
  later edits (the panel says when it is outdated).
