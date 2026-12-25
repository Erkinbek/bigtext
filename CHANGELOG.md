# Changelog

All notable changes to BigText. Each release on
[GitHub](https://github.com/Erkinbek/bigtext/releases) has the full notes and the downloads.

## Unreleased

### Fixed

- Protect existing files during case-only renames, remote opens, batch filtering and SQL splits.
  Saving rechecks the destination after writing the temporary file. Reloading keeps edits made
  while the file was being read.
- Keep the last complete recovery journal if a rewrite fails. Restore fully replaced text even
  when the original is gone, and rebuild the line index for restored files.
- Keep searches and replacements in their selected range. Fix repeated navigation, multi-cursor
  typing, regular expression captures at a byte order mark and byte patterns on UTF-16 text.
- Start a fresh assistant conversation after settings change. Apply complete lines in the file's
  encoding and wait for Replace All to finish before reporting success.
- Stream grep output and report write failures. Fix CLI argument handling, missing join keys,
  byte ranges past the end of a file and case-insensitive duplicate removal in sorted output.

## 0.27.2 — 2026-12-24

### Fixed

- **Windows: a save cut off at its very last step no longer leaves the file missing.** When BigText
  was killed in the moment the new file took the old one's place, there was no file under that name,
  only two temporary ones beside it with the old and the new text. (Disks without hard links, such
  as FAT, still have that moment.)
- **Saving through a symbolic link keeps the link.** Save As, exports and `bigtext-cli` (`-o`,
  `--in-place`) put a new file in the link's place and left the linked file with the old text.
  (Ctrl+S in a file opened through a link was right already.)
- **Linux and macOS: a saved file keeps its owner and group.** A user's or a service's file saved
  by root became root's, so the service could lose access to it; a file shared by a group lost the
  group.
- Linux and macOS: a full disk, a used-up quota and a read-only disk are named when a save fails,
  and a disk or network error is no longer reported as "Access denied". `-o /dev/null` and other
  devices are refused; as root, the device was replaced with a file.
- An untitled tab whose text was all deleted closes without asking to save it, and does not
  count as unsaved when BigText exits. An emptied file still asks (#50, by @Bountyacaunt).
- In a small window the notice after a save or an export no longer covers the line, selection and
  other fields on the left of the status bar; its buttons move into an **Open…** menu.

## 0.27.1 — 2026-12-24

### Fixed

- **Undo works after a save** (#48, #49, by @Bountyacaunt): Ctrl+Z after Ctrl+S (or Save As) goes on to the edits from before
  it, so text that was cut and saved away comes back; nothing is written until the next save.
  Up to 256 MB of deleted text is kept for this; the status bar says when older steps were
  dropped. Saving with another encoding or other line breaks still clears the undo history.
- **Linux and macOS: a read-only file is no longer replaced by a save.** With READ-ONLY switched
  off in BigText, Ctrl+S silently wrote over a file that has no write permission; now it says
  that access is denied and keeps the edits, as on Windows. The same goes for Save As, exports
  and `bigtext-cli` (`-o`, `--in-place`) onto such a file. Reported by @workpro and
  @Bountyacaunt.
- Long submenus and right-click menus scroll independently in small windows. Clicking a
  scrollbar keeps the menu open, and Tab brings the focused command into view. The Markdown
  toolbar menus, including the heading outline, also fit the window (#47, by @workpro).

## 0.27.0 — 2026-12-23

### Added

- **Markdown preview** (#42, by @erwincoumans): a `.md` file opens rendered (headings, tables, task lists, code blocks in
  colour, GitHub alerts, links). The bar above it switches between Source, Split (the source and
  a live preview side by side, scrolling together) and Preview, also with **Ctrl+Shift+M** and
  **Ctrl+Alt+M**; the choice is remembered for each file. It has buttons for bold, lists, links,
  tables and the rest, and a list of the headings. Enter continues a list, folding folds heading
  sections, a click ticks a task, a found match or a line number scrolls the preview to it, and
  **File → Export → Export Markdown as HTML…** writes a page of its own. Large files are previewed
  2 MB at a time, around the current position.
- **Chinese encodings** (#46, by @FreshFeel1ng): GBK (which also reads GB2312), GB18030 and Big5 are detected when a file is
  opened, and can be chosen with File → Reopen with encoding or the encoding menu in the status bar.
  Search, replace, editing, saving and File → Save with encoding work in them; characters a target
  cannot represent are written as `?` and counted in the message.

### Changed

- **Find and Replace is a window** (#39, #40, by @Bountyacaunt), laid out like EmEditor's: the Find and Replace with
  fields one under another, every option a named checkbox (Case sensitive, Whole word, Regular
  expression, Dot matches newline, In selection; for the filter, Lines without a match, By
  fields, Time range), and the buttons in a column on the right, with Find next as the default.
  It is a window of its own, so it can be moved past BigText's edges or to another screen,
  and it doesn't push the text down; F3, Ctrl+F, Ctrl+H and Ctrl+Shift+F work in it too.
  Ctrl+F opens it without the replace field, Ctrl+H with it. **View → Toolbars →
  Compact find bar** brings back the row over the text; every feature and shortcut works the same in both.
- **The View menu is grouped** (#41, #45, by @Bountyacaunt), as EmEditor's is: wrapping, line numbers and rulers, then
  submenus: Marks (spaces, line breaks, right-to-left order), View mode (hex, table, JSON and
  log views), Window (split, side by side, linked scrolling), Follow file, Toolbars, Text size
  and Appearance (theme, interface scale, language, font). It went from about 40 lines to
  about 20. Every command and shortcut is the same; Performance overlay (F12) moved to Help.
- **The File menu is grouped** (#41, #45, by @Bountyacaunt) the same way: New, Open, Open recent, Sessions, Save and Save
  as stay at the top, and the rest goes to submenus: Open in another way (hex, folder, remote,
  container log), Save options (backup, recovery journal, line endings), Export, Comparison,
  Convert data (merge logs, join tables, JSON array ↔ JSON Lines, log as table, log formats,
  SQL dump) and File in the system (show in folder, terminal, default app). It went from about
  50 lines, more than a Full HD screen holds, to about 22.

### Fixed

- Linux (X11) (#43, by @erwincoumans): the launch feedback ends when the window shows its first frame (some desktops kept
  the busy cursor for 30 seconds), and a file opened while BigText is closing starts a new window
  instead of being lost.
- A menu taller than the room under the menu bar scrolls (#41, #45, by @Bountyacaunt); before,
  egui moved it up over the bar and the button that opened it.

### Thanks

This release is mostly the work of contributors. Thank you, @erwincoumans (Markdown preview, the
Linux launch fixes), @Bountyacaunt (the find window, the grouped menus) and @FreshFeel1ng (Chinese
encodings)!

## 0.26.0 — 2026-12-16

### Added

- **More ways to make multiple cursors, as in Sublime Text** (Edit → Multiple cursors):
  **Ctrl+Alt+Up / Down** adds a cursor on the line above or below, in the same column, which
  it keeps through shorter lines. **Alt+F3** selects every occurrence of the selection, or of
  the word at the caret, at once. **Alt+Shift+I** splits the selection into one per line, with
  the caret at each line's end. **Ctrl+click** adds a cursor too (Cmd+click on macOS), and a
  Ctrl+drag adds a selection. The search for Alt+F3 runs in the background, so it never blocks
  the window on a large file; up to 10,000 cursors at once (Find all lists more matches).
- With several cursors, **Up / Down** move them all, each keeping its own column, and
  **Ctrl+← / →** and **Ctrl+Backspace / Delete** move and delete by words at every cursor;
  with Shift the arrows select. Before, these keys went back to one cursor.

### Fixed

- **macOS: Chinese punctuation from Sogou, WeChat and other input methods** (#37): `。`, `，`,
  `！` and the rest came out as `.`, `,`, `!`. These input methods insert punctuation without
  composing it first, and the window library BigText uses (winit 0.30) passed on only the key
  that was pressed. BigText now builds with a copy of winit 0.30.13 that takes such text from
  the input method (`vendor/README.md`). Plain typing and keyboard layouts such as Russian
  still arrive as keys.
- **Zip files from Chinese, Japanese, Korean and Russian Windows** (#38): their file names
  were garbled in the list of files (`╨┬╜¿╬─╝■╝╨` for `新建文件夹`). Zip tools there write
  names in the system's code page (GBK, Big5, Shift_JIS, EUC-KR, CP866) without marking it.
  BigText now tells which one from all the names in the archive, with the system's language
  as a hint, and the unpacked file's tab gets the real name too. Names in UTF-8 and Western
  names (code page 437) read as before.

## 0.25.0 — 2026-12-13

### Added

- **Compare binary files** (#33, File → Compare binary files…): two files compared byte by byte
  at the same offsets, of any size, side by side in the hex view. They scroll together, the
  bytes that differ are marked on both sides and on the scroll bar, F7 / Shift+F7 go through
  the differences, and a panel lists them with their offsets, lengths and first bytes, how many
  places and bytes differ, and whether the sizes do. Archives and compressed files are compared
  as they are on disk. The Compare two texts window switches to it when a file opened on a side
  looks binary, and File → Compare with… does it for a file in the hex view or a binary one;
  before, that compared their "lines". In scripts: `bigtext-cli diff-bytes A B` (`-l` lists the
  places as CSV).

## 0.24.0 — 2026-12-12

### Added

- **The window opens where it was closed** (#35): at the same position and size, and maximized
  if it was. If that place is on no screen any more (a monitor was unplugged), the window opens at
  the usual place. On Wayland, where a program does not place its window, the size and the
  maximized state come back.
- **Compare two texts** (#33, File → Compare two texts…, also on the toolbar and the start
  screen): two sides, each a pasted or typed text or a file. A paste or a file that fills the
  second side, or the Compare button, opens side A as a tab with B beside it, in the side-by-side
  comparison with F7 / Shift+F7 and Save as .diff…. Before, the second side had to be a file
  saved on disk, and File → Compare with… did nothing without an open file; now it opens this
  window.

### Added (contributed by audichuang)

- **Traditional Chinese (Taiwan)** joins the interface languages (View → Language → 繁體中文). A
  first start on a system set to `zh-TW`, `zh-HK`, `zh-MO` or `zh-Hant` picks it; before,
  these got Simplified Chinese. On Windows it prefers Microsoft JhengHei for Chinese characters.

### Fixed (contributed by Bountyacaunt)

- On Wayland, a file opened from the file manager or another program brings the BigText already
  running to the front, also when it is minimized. The file used to open in a window that stayed
  where it was.
- A file opened while an older BigText is still running (after an update) goes to that window
  instead of a second one.
- On X11, a file handed to the running BigText ends the launch feedback at once: a GTK desktop
  or program (Telegram, for example) kept the busy cursor for 30 seconds.

## 0.23.0 — 2026-12-09

### Added

- **Investigation cases** (File → Investigation case…): the lines of an incident from several
  files, local or remote, in a `.bigtext-case` file to keep or hand on. **Edit → Add line to
  case** (Ctrl+Alt+F2) adds the caret's line or the selected lines with a note, and the Bookmarks
  window adds a file's bookmarks. The case keeps where each line is, its timestamp and zone, a
  hash and a short excerpt, never the files. **Check** tells which files grew, changed or were
  replaced and which lines are still in place, **Find moved lines** finds them again after lines
  were written above them, a click opens the file at the lines, and the case is sorted by time
  and saved as a Markdown report. `bigtext-cli case CASE add FILE:LINE`, `show`, `check
  [--relocate]` (exit code 1 when a line is not in place) and `report`.
- **Search → Trace waterfall…**: the distributed traces of an OpenTelemetry (OTLP JSON), Jaeger
  or Zipkin JSON export, or of JSON log lines with trace and span ids and durations, listed
  slowest first, and the chosen one as a waterfall: each span under its parent with a bar for
  when it ran, errors in red, spans whose parent is not in the file marked. A click goes to the
  span's record, ▸ folds its children, and the log can be filtered to the trace. The caret's
  trace is chosen when the window opens. `bigtext-cli traces FILE` lists the traces as CSV and
  `bigtext-cli traces FILE TRACE_ID` prints one as text.
- **Private S3 objects**: `s3://bucket/key` (File → Open remote file or URL…, or on the command
  line) is read with the AWS keys of the environment or of `~/.aws/credentials` and
  `~/.aws/config` (`AWS_PROFILE`, session tokens too), each request signed with Signature
  Version 4: in place like a web file, or downloaded whole. The bucket's region is learned from
  S3's answer, `AWS_ENDPOINT_URL` points at MinIO, Ceph, R2 or another S3-compatible store, and
  without keys public objects open as before. The keys stay in memory and are never logged;
  errors name the problem (a wrong secret key, an unknown access key, an expired token, no
  permission) and where the keys came from. Investigation cases check S3 sources too.
- **Parquet and Arrow files**: a `.parquet` file, an Arrow IPC file (Feather v2) or an `.arrows`
  stream opens as a read-only table of its rows (CSV in a temporary copy, the first rows shown
  while the rest are read), with times in their zone, decimals exact and lists, structs and
  maps as text. **File → Parquet / Arrow file info…** shows its columns with their types, nulls
  and min / max from the footer's statistics, how Parquet stores each leaf (physical type,
  compression, sizes), its row groups (an Arrow file's record batches), its key-value metadata
  and schema; the columns checked open in a new tab as a table, or the file as JSON Lines with
  the nesting kept. Only the columns asked for are read, a row group at a time, so memory stays
  small. `bigtext-cli parquet FILE` prints the same information (`--json`), and `--rows`,
  `--jsonl`, `--columns A,B` and `--head N` write the rows. A damaged file is an error that
  says so, never a crash. Parquet and Arrow support is the `parquet` Cargo feature, on by
  default.
- **Right-to-left text in reading order**: lines with Arabic or Hebrew are laid out by the
  Unicode Bidirectional Algorithm, each line on its own with its first letter's direction:
  right-to-left words read right to left with Arabic letters joined, and numbers and Latin words
  keep their order inside them. The caret, clicks and the selection follow the letters as they
  show, table cells are laid out the same way (aligned right when they start in Arabic or
  Hebrew), and rows without right-to-left letters cost nothing more. Explicit direction controls
  are not applied, so they cannot rearrange code ("Trojan Source"). **View → Right-to-left text
  in reading order** turns it off; kept across sessions.

### Added (contributed by Bountyacaunt)

- **Right-click menus in the text**: cut, copy, paste, delete and select all; highlight, filter by
  or filter out the selection or the word at the caret; submenus for converting the selection,
  encoding and decoding, bookmarks, folding and sorting. On the line numbers the menu works on
  whole lines (cut, copy, delete, duplicate) and bookmarks.
- **Right-click menus in the table**: a cell's value to copy or filter by, and on a row number the
  same line commands on the whole record, also one that spans lines.

### Fixed

- The id chips of a long line in the status bar (an OpenTelemetry export has several span ids on
  a line) no longer run under the fields on the right: as many as fit are shown.

### Fixed (contributed by Bountyacaunt)

- A right click with the menu already open, on a table header or in the hex view, opens it again at
  the pointer instead of only closing it.

## 0.22.0 — 2026-12-08

### Added

- **File → Log formats…**: a log format of your own, as a regular expression with a named group
  per column (`(?P<time>\S+ \S+) \[(?P<thread>[^\]]+)\] (?P<level>\w+) (?P<msg>.*)`). The
  window tries the pattern on the open log as you type it: what is wrong with it, the columns,
  how many of the first lines match, and the first rows split into the columns. A log whose
  first lines mostly match a saved format opens with **File → Open log as table**, field
  queries use its columns (`.level = ERROR and .logger = com.shop.Pay`), and `bigtext-cli
  convert` and `query` read it too. The known formats come first. The formats are kept with the
  settings and go along with Help → Export settings.
- **Notes on bookmarks**: Edit → Note on this line… (Ctrl+Shift+F2) bookmarks the line and puts
  a note on it, shown over the line numbers. **Edit → Bookmarks…** lists the bookmarked lines
  with their notes, goes to one with a click, and copies or saves them as Markdown (a heading
  per bookmark with its line number and note, and the line in a code block). The notes are kept
  with the session and named sessions, and AI → Incident report from bookmarks reads them.
- **Search → Compare logs (before / after)…**: two open logs, or two time ranges of one (before
  and after a deploy), side by side: lines, time span and message patterns, and for web server
  logs the requests, 4xx and 5xx rates and p50 / p95 / p99 request times; then each message
  pattern's lines and share on both sides with the change in percentage points, biggest first,
  or only the patterns new in B or gone from A. N/A where a side has no data. A click on a
  pattern shows its first line, and the report copies or saves as Markdown.
  `bigtext-cli compare-logs BEFORE AFTER` (or one log with `--a-to` and `--b-from`) prints it.
- **Smart alerts** in View → Alerts on new lines…: **more than N error lines in M minutes**
  (ERROR / FATAL / CRITICAL lines and a web log's 5xx responses, by the lines' times; once, and
  again only after they fell to half), **a message pattern the log has not had before** (against
  the last 32 MB before the alerts started; only warning and error lines unless unchecked), and
  **a request that takes longer than N seconds** (web logs with request times). **Mute** for 15
  minutes, an hour or until resumed; the lines are still listed and counted. The numbers are
  kept with the settings.
- **A SQL dump table's rows as a grid, CSV or JSON Lines**: right-click a table in File → SQL
  dump tables… for **Show its rows** (the first 100 in a grid under the list), **Open its rows
  as a table**, and **Save its rows as CSV… / JSON Lines…**. The INSERT values (several rows per
  statement, MySQL's backslash escapes, `_binary '…'`, `X'…'`, function calls) and COPY lines
  are split into columns named by the CREATE TABLE or the column list; NULL stays NULL, and
  numbers of number columns (and PostgreSQL's `t` / `f` of boolean ones) are numbers and
  booleans in JSON. `bigtext-cli sqldump FILE rows TABLE [--format jsonl] [--limit N]`.
- **File → Open in hex view…** opens files straight in the hex view, and `bigtext --hex FILE`
  does it from the command line (also into the BigText already running). The hex view selects:
  Shift+arrows, Shift+click, dragging (past the edge it scrolls) and Ctrl+A; Home and End go to
  the start and end of the row. **Ctrl+C** copies the selected bytes as hex pairs, 16 to a line
  (up to 1 MB of bytes), and the right-click menu has Copy as hex, Copy the offset and Select
  all. The status bar counts the selected bytes.
- **A .rpm package** for Fedora, RHEL 10 and its rebuilds (AlmaLinux, Rocky) and openSUSE
  Tumbleweed, next to the .deb and from the same binaries: `sudo dnf install
  ./bigtext-linux-x64.rpm`, on openSUSE `sudo zypper install --allow-unsigned-rpm
  ./bigtext-linux-x64.rpm`. It requires the window libraries by name, so dnf and zypper bring
  them along, and the glibc version the binaries need, so RHEL 9 and Leap 15 refuse it instead
  of installing a program that does not start. The update window tells a copy installed from
  it the command and offers the download page. Contributed by Bountyacaunt (#28, after #27).

### Changed

- **The AI windows have room**: AI → AI settings… opens in the middle of the window instead of
  its corner, wider, with its fields in three framed groups (Connection, How it works, Privacy),
  wider fields with space between the text and their border, and rows and buttons apart. The
  find bar's Pattern from a description window and the Ask BigText panel got the same padding;
  the panel's question field is three lines tall with a larger Ask button on the right, and the
  buttons under an answer are no longer squeezed.
- **Threads read a large file on Windows through handles of their own**, so the background line
  index and whole-file searches are no longer held back by one another: Windows serializes the
  reads of a file handle opened for synchronous I/O. On a 24-core PC with a 4 GB file in the
  cache, the line index went from 4.7 to 16.5 GB/s and a literal search from 4.6 to 8.3 GB/s;
  reading past the cache from an SSD, eight threads went from 0.6 to 0.9–1.1 GB/s.

### Fixed

- **Undo and redo move bookmarks back** with the text: after undoing a typed line above a
  bookmark, the bookmark used to stay at its new offset, in the middle of another line, and
  disappear from the line numbers.
- **`bigtext-cli` reads a time without seconds** in `--from` and `--to` (`filter`, `count`,
  `levels`, `slice`), as the help shows it: `--from 14:30` used to stop with "not a time".
- **serde_json 1.0.157** for two advisories (RUSTSEC-2026-0649 and -0650): a reply from an AI
  provider nested deeply enough could overflow the stack.

## 0.21.0 — 2026-12-07

### Added (contributed by Bountyacaunt)

- **View → Toolbar**: icon buttons under the menu for new, open, save, cut, copy, paste, undo,
  redo, find, replace, go to line, find in files, filter, word wrap, font, line numbers, the
  column ruler, spaces and tabs, line breaks, the table, hex and split views, read-only, follow
  and the command palette. Toggles show pressed while on, and the buttons that do not fit the
  window go into a » menu. Off by default. Edit → Cut, Copy and Paste are in the menu too.
- **A CSV toolbar under the tab bar** takes the place of the table's own bar: Text, Comma,
  Semicolon, Tab, Pipe and Custom (a character of your own) split the document into columns,
  Columns ▾ has the selected column's commands, and the rest checks rows, sorts, removes or
  counts duplicate lines, joins tables, exports and opens the Header menu. It is always there
  over a table; View → CSV toolbar shows it over text too.

### Changed (contributed by Bountyacaunt)

- **The result of a save goes to the status bar** and fades, like exports and copies, instead of
  a banner over the text that pushed it down and stayed until dismissed. The same goes for
  replace, sort, deleting columns and the other writes to disk. A save that took under a second
  no longer says how long it took. A save in another encoding that had to write some characters
  as `?` or `�` still shows a banner, since that is a loss.

## 0.20.0 — 2026-12-06

### Added

- **Find All: Matching lines ▾ and Matches ▾ menus** save to a file, copy, or open in a new tab
  every line with a match, or only the matched text (or a capture group of it), one per line.
  The new tab is a document of any size to edit and save (Save asks where); Copy takes up to
  100 MB. The Save lines…, Copy lines and Save matches… buttons moved into these menus.
- **A + button on the tab bar** opens a new tab (Ctrl+N). It comes right after the last tab,
  followed by the ▾ list of all tabs, and both stay at the right end once the tabs do not fit.

### Added (contributed by Bountyacaunt)

- **View → Column ruler**: a scale above the text with a tick for every column, a number every 10
  (counted from 0) and the caret's column marked. It follows tabs, wide characters, wrapped rows
  and horizontal scrolling, and each pane of a split or comparison has its own. Off by default.
- **View → Show line breaks and end of file** is a switch of its own: LF, CRLF and CR show as
  `↓`, `↵` and `←`, and the end of the file as `[EOF]`. **View → Show whitespace and line
  breaks** is now **Show spaces and tabs**. Whoever had whitespace shown keeps seeing the line
  breaks. The marks have a colour of their own, so they no longer look like control characters.
- **The line numbers stand apart from the text**: a tinted gutter with a thin line next to the
  text, and a background behind the caret's line number. In the light theme the gutter and the
  text had almost the same background.

### Fixed

- **A double click on a table cell right after another click** opens the cell for editing. egui
  counted it as a triple click when the earlier click came less than 0.6 s before, and nothing
  happened. The same goes for a double click on a column's border, which fits the column to its
  content.

## 0.19.1 — 2026-12-05

### Fixed

- **An Anthropic API key of the organization** (not scoped to a workspace) no longer fails with
  HTTP 400 asking for the `anthropic-workspace-id` header: **AI → AI settings…** has a
  **Workspace ID** field for Anthropic, sent with every request and with the model list (empty:
  `ANTHROPIC_WORKSPACE_ID`, if it is set), and `bigtext-cli ask` takes `--workspace ID`. The
  error now says where to enter it.
- **Esc in the table view closes the find bar**, as in the text view. The first Esc drops the
  selected columns and the next one closes the bar. The Esc that cancels a cell edit only
  cancels the edit.

## 0.19.0 — 2026-12-05

### Added

- **Ask BigText** (**AI → Ask BigText…**, Ctrl+K): an optional AI assistant for reading,
  searching and editing the open file in your own words. It never reads the file: a request such
  as "find all errors" becomes BigText's own steps (the level filter, Find All with a regular
  expression it writes, a field query, the time histogram, message patterns, the lines around a
  line, the values a pattern matches counted like `grep -o | sort | uniq -c`, and for CSV
  tables the rows that meet conditions, a column's statistics and rows per value), which run on
  your computer and show their results where they always appear; the model
  gets only the file's first lines and the steps' short results (counts and at most 20 lines
  each), so a 50 GB file costs as little as a small one. Steps that only read run without
  asking (with a cloud provider once you allow it); a change to the file (Replace All, deleting
  lines, replacing a few lines) is shown with a preview and made only when you click **Apply**,
  and Undo takes it back. Answers link to the lines they mention. A question may take up to 8
  steps, so it can investigate ("when did the errors start?"), or one step for small models.
  **Bookmark these lines** under an answer turns the lines it names into bookmarks (the
  evidence, F2 between them), and ★ on a step saves its search to the saved searches.
  **AI → Explain the selection** explains the selected lines (what they say, the likely cause,
  what to check next); **AI → Incident report from bookmarks** writes a Markdown report from the
  bookmarked lines and their context, and **Open in a new tab** puts an answer in a new document
  to edit and save.
- **`bigtext-cli ask FILE QUESTION`**: the assistant for scripts, with the provider set up in the
  app (or `--provider`, `--model`, `--url`): the steps run on your computer, each is printed on
  stderr and the answer on stdout (`--json`: the answer, the steps with their counts and lines,
  and the tokens). `--plan` prints the first step planned without running it. It never changes
  the file.
- **AI → AI settings…**: providers through their own API: Anthropic (Claude) natively, and
  OpenAI, Google Gemini, Mistral, DeepSeek, xAI, Groq, OpenRouter, Qwen, Kimi and GLM, or a model
  on your own computer with Ollama, LM Studio, llama.cpp or vLLM, through the OpenAI-compatible
  API; models are listed from the provider, and **Test connection** checks that the model can
  call tools (otherwise it plans one step as JSON). Off until you choose a provider; nothing is
  sent before. Keys stay in the system keychain (Windows Credential Manager, the macOS keychain,
  the Secret Service) or, in portable mode, in an encrypted file that moves with the copy,
  optionally locked with a passphrase; a key in the provider's environment variable works too.
  Lines sent to a cloud provider pass through Share safely's redaction first, one question sends
  at most 16 KB of file text (adjustable), BigText shows what it will send before the first
  request to each provider, and a journal of what was sent is kept only if you turn it on.
- **AI** button in the find bar: describe what to find ("IPv4 addresses", "durations over 2
  seconds") or select example lines, and the AI writes the pattern. BigText compiles it (an
  error goes back to the model to fix), checks that it matches every example line and says how
  many of the file's first lines it matches; **Use** puts it in the find field, **Find All**
  runs it.

## 0.18.0 — 2026-12-04

### Added

- **Select lines from the line numbers**: a click on a line number selects the whole line, a
  drag over the line numbers selects whole lines, and Shift+click selects from the anchor's line
  to that one, as in VS Code and Notepad++. A press in the narrow gap between the line numbers
  and the text puts the caret at the line's start; before, a press there did nothing, and a
  selection from a line's first character had to start on that character (suggested in
  discussion #20).

### Changed

- A double click on a table cell edits it in place, as Enter does, the way spreadsheets work.
  Before, it opened the cell in the text view; Ctrl+T (or the toolbar's **Text view**) still
  shows the cell there. A value with line breaks, a very long row and a read-only file open in
  the text view as before (suggested in discussion #19).

### Fixed

- With word wrap off, a selection dragged past the right or left edge of the text scrolls the
  text that way while the button is held, faster the farther out the pointer goes; Alt+drag
  does too. Before, the view stayed put while the selection went on past the edge, out of
  sight (issue #21).
- **Esc** closes the find bar again. Pressed in the find or replace field, it closes the bar and
  the text keeps its selection; in the text, an Esc with no selection or extra cursors to drop
  closes the bar (then zen mode). Before, Esc only took the focus out of the field, and the bar
  closed only with its × button (suggested in discussion #20).
- In the table view, Find next (and Go to line, a Find All result, an undo) scrolls sideways to
  the cell it lands on. Before, only the row came into view, and a match in a column out of
  sight had to be found with the horizontal scroll bar (discussion #20).
- A click on a scroll bar's thumb no longer moves the view: the thumb stays where it was
  grabbed, and a drag moves it as far as the pointer moves. Before, the view jumped to put the
  thumb's middle under the pointer. A click on the track elsewhere still goes there. This holds
  for the text, table and hex views (discussion #20).
- File dialogs (Open, Open folder, Save as, Compare with and the others) belong to BigText's
  window. Before, a click on BigText while one was open put the dialog behind it, and BigText,
  waiting for the dialog, looked hung (discussion #20).

## 0.17.0 — 2026-12-03

### Added

- **Edit a table cell in place**: in the table view Enter opens the caret's cell in a text field
  over it, and typing over a cell replaces its value. Enter saves and goes down, Tab and
  Shift+Tab save and go right and left, Escape cancels, and a click elsewhere saves. Each
  saved cell is one undoable edit; a quoted field stays quoted, and a value with the delimiter,
  a quote or spaces at its ends is quoted. A value with line breaks opens in the text view, as
  a double click does (suggested in discussion #19).
- **Match counter in the find bar**: "3 of 1,204" next to the find field shows how many
  matches the whole file has and which one Find next or previous selected. The first Find next
  with a pattern starts the count on a worker, about as fast as Find All (4 GB a second on
  cached files), and the total grows while it runs; typing in the field starts nothing, and a
  new pattern or an edit cancels it. Complete Find All results give the numbers right away.
  Files read over SSH or the web are not counted (suggested in discussion #20).
- **▾ at the right end of the tab bar**: a list of every open tab, opened on the active one,
  to pick a tab with the mouse when the bar cannot show them all. It works in the text and the
  table view (suggested in discussion #20).

### Changed

- In the table view the arrow keys move the caret from cell to cell, and the table scrolls to
  keep it in view; they used to scroll the table. Home and End go to the row's first and last
  cell, PageUp and PageDown move a page of rows, Ctrl+Home and Ctrl+End go to the first and the
  last row. Up and Down keep the column through rows with fewer fields. Ctrl+arrows scroll the
  table as the arrows did (suggested in discussion #19).
- **Ctrl+F** selects the text in the find field: the old pattern, or the selected text it has
  just put there. Typing a new pattern replaces it instead of adding to it (suggested in
  discussion #20).

### Fixed

- A table whose header has one field more or less than its rows shows that header. Rows that end
  with a delimiter (`"a","b",`), or a header that names a column more or less than the rows hold,
  made BigText take the header for a title before the table: it was hidden and the first data
  row became the header. This holds for the table view and for `bigtext-cli csv`, `convert` and
  `validate` (which now reports the rows' other field count).
- **Update now**, the update check and files opened from `https://` or `s3://` go through the
  system's proxy: on Windows the one in Settings → Network & internet → Proxy, on macOS the one
  in the network settings. VPN and proxy programs (Clash, v2rayN and the like) set it, and
  BigText connected directly, so where GitHub's download server is slow or blocked without the
  proxy, the update failed (an update failing behind a VPN was reported in discussion #19).
  `HTTPS_PROXY`, `HTTP_PROXY` and `ALL_PROXY` still come first, and SOCKS5 proxies work now too.

## 0.16.3 — 2026-12-02

### Fixed

- With more tabs than the window holds, the tab bar scrolls to the tab that becomes active: a
  newly opened file, a tab picked with Ctrl+Tab or Ctrl+1…9, or one clicked while partly out of
  sight. Before, a new file's tab was added out of sight at the end of the bar. Scrolling the
  bar by hand is left alone until another tab becomes active.
- In the light theme the table view's toolbar (Delimiter, First row is header, the column
  count) was a near-black strip with dark grey text on it. It is light now and easy to read.
- The Ctrl+Tab list fits in the window and keeps the picked tab in view. With twenty-odd tabs
  it ran past the bottom of the window. While the list is open, Ctrl+Shift+Tab steps back; it
  stepped forward.
- F4 and Shift+F4 scroll the Find All results, the filter view and the Find in files list to
  the current entry, which went out of sight after a screenful of steps. Find in files marks
  the current hit, and a new search starts F4 from its first hit instead of the old list's
  position. The arrow keys scroll the archive file picker the same way.
- A long notice in the status bar (such as “Saved the differences as … Compressed to 174 B.”
  with Open and Show in folder) no longer covers the line, selection and encoding fields: it is
  cut short with “…” and shows in full on hover.
- In a table with a header row, the vertical scroll bar's thumb fills its track when every row
  is on screen, and a click on the track no longer shows the header row as a data row.
- An untitled tab no longer shows an empty tooltip.

## 0.16.2 — 2026-12-02

### Fixed

- **BigText.app** downloaded with a browser no longer opens as “damaged” on Apple Silicon Macs,
  with only **Move to Trash** offered. The app is now signed as a whole (ad hoc: it is still not
  notarized by Apple), so the first launch can be allowed under **System Settings → Privacy &
  Security → Open Anyway**. If macOS still calls it damaged,
  `xattr -dr com.apple.quarantine /Applications/BigText.app` opens it.
- A file opened while BigText was minimized (a double-click in Explorer, `bigtext FILE`) now
  brings the window back and opens in a tab. Before, nothing happened until the window was
  restored by hand.
- With more tabs than the window holds, the tab bar's scroll bar no longer covers the tab
  names: it has a strip of its own under them.

## 0.16.1 — 2026-11-29

### Fixed

- BigText closed soon after **View → Structure (JSON / XML)** was opened when the interface was
  in Russian or Uzbek: the panel's path row was wider than the panel (“Перейти” and “O'tish” are
  wider than “Go”), so the panel grew a little every frame until the text beside it had no room
  left, and the text view then stopped on an impossible position. The row now fits the panel,
  the side panels (folder, structure, fields) take at most 60% of the width beside them, and
  the text view no longer stops when it is left without room.

## 0.16.0 — 2026-11-29

### Added

- On Linux and macOS a file on a network mount (NFS, SMB, sshfs and other FUSE mounts, WSL2's
  `/mnt/c`) is read in chunks by a loader thread, as Windows reads network drives, so a slow
  server cannot stall the window. It was read like a local disk, with missing blocks read on
  the UI thread. The status bar's **File access** shows `chunked` for such a file.
- `bigtext --version` and `bigtext-cli --version` (or `-V`) print the version and exit with 0,
  for package managers, bug reports and scripts.
- `bigtext-cli COMMAND --help` (or `-h`, also `bigtext --COMMAND --help`) prints only that
  command's part of the help: its entry, the notes that apply to it (the `CONTEXT` options of
  `filter` and `levels`, `--json`, several files) and the exit codes. After `--`, or as an
  option's value (`filter -e --help`), `--help` is still text to find.
- **Share safely** and `bigtext-cli redact` hide tokens that their prefix gives away, also alone
  in a line with no name in front: GitHub tokens (`ghp_`, `gho_`, `ghu_`, `ghs_` including the
  longer JWT kind GitHub has issued since 2026, `ghr_`, `github_pat_`), AWS access key ids
  (`AKIA…`, `ASIA…`), Slack tokens (`xoxb-`, `xoxp-`, `xapp-`, `xwfp-`, rotating `xoxe.`),
  Stripe secret and restricted keys (`sk_live_`, `rk_test_`, …) and Google API keys (`AIza…`).
  Publishable Stripe keys (`pk_`) are public and stay.
- More files open with colours: `.jsonc`, `.webmanifest` and Jupyter's `.ipynb` as JSON;
  `.xsl`, `.xslt`, `.rss`, `.atom`, `.kml`, `.gpx`, `.resx` and `.nuspec` as XML;
  `.editorconfig`, `.gitconfig`, `.gitmodules`, `.npmrc` and `.env` files (`.env.local`, …) as
  INI; `.envrc` as shell. JSON's highlighting shows `//` and `/* */` comments (`.jsonc`,
  `tsconfig.json`, VS Code's settings) as comments.

## 0.15.0 — 2026-11-26

### `bigtext-cli` made consistent before 1.0

From 1.0 on, the commands, options, exit codes and machine-readable output will not change
before 2.0. The renamed options below keep their old names until 2.0, hidden from the help.

- `--json` always means one JSON record per line now. `format` takes `--style pretty|minify`
  (was `--json pretty|minify`) and `validate` takes `--as csv|json|jsonl` (was `--json` and
  `--lines`).
- Options BigText invented have one name and meaning each: `convert --kind` (was `--from`, which
  elsewhere is a time), `slice --with-header` (was `--header`, which elsewhere says a table has
  one) and `diff-table --on COL` / `--left-on COL --right-on COL` as in `join` (was `--key` and
  `--key-b`). Options known from grep, diff and sort (`-n`, `-w`, `-v`, `-i`, `-q`, `-U`, `-r`,
  `-u`) keep their meaning in each command.
- The exit codes are listed per command in USAGE.md: 0 done, 1 nothing found (for the diff
  commands and `validate`: the files differ, or there are problems), 2 an error. `split` of an
  empty file now exits with 1, as it writes no parts.
- CSV headers are all snake_case: `patterns` writes `first_offset` and `last_offset` (were
  `first offset`, `last offset`), `csv … group --sum COL` writes `sum_COL`, `mean_COL`, `min_COL`
  and `max_COL` (were `sum of COL` and so on), and `pivot` ends with a `total` column (was
  `Total`). The same headers are in the app's exports.
- JSON records have no spaces, as `filter --json` always wrote them: `jsonl --fields` and CSV →
  JSON Lines write `{"a":"1","b":"2"}` (were `{"a": "1", "b": "2"}`), and CSV → JSON writes one
  record per line, as JSON Lines → JSON does.
- `values` and `gaps` write times as the file writes them (`2024-05-01T10:00:00.120Z`,
  `10/Oct/2000:13:55:36 -0700`), as log → CSV already did; they were reformatted as
  `2024-05-01 10:00:00`. The app's export of a field's values does the same.
- USAGE.md says what scripts can rely on from 1.0 until 2.0 (commands, options, exit codes, CSV
  headers and columns, JSON fields, the encoding and line breaks of `-o` files) and what can
  change in any release (text written for people, help and error messages, speed).
- The windowed `bigtext` runs a script command only with two dashes (`bigtext --sort FILE`), so
  `bigtext sort` opens a file named `sort`. `bigtext-cli` takes both forms, and `bigtext --help`
  points to `bigtext-cli --help` for all commands instead of listing eight.
- `split --size` takes `MiB`, `GiB` and the like too; the help says that sizes are binary
  (`100MB` is 100 × 1,048,576 bytes). `gaps --min 1M` is an error rather than a minute, since `M`
  could be a month: minutes are `m` or `min`.

### Changed

- Saving in UTF-8 or UTF-16 writes the characters that could not be read in the file's encoding
  as “�”, as the editor shows them, and says how many there were. 0.14.0 wrote them as “?”, which
  cannot be told from a real question mark afterwards. Windows-1251, Windows-1252 and ISO-8859-1
  have no “�”: saving in them still writes “?” and counts those characters with the ones the
  encoding lacks.

## 0.14.0 — 2026-11-25

### Faster (contributed by Jahongir Qurbonov)

- Counting a file's lines, which line numbers, the scrollbar and Go to line wait for, is about
  twice as fast: newlines are counted 16 bytes at a time (SSE2 on x86-64, NEON on ARM).
- A large file on a local disk has its lines counted on several threads (up to 8), in file
  order, so the top is still ready first: on Linux about three times as fast again for a file
  in the system's cache. On Windows, where the reads of one file queue up, it adds little to the
  faster counting above. Network drives, rotating disks (recognised on Linux, as are most USB
  hard disks), removable drives on Windows and remote files keep one reader, and
  `BIGTEXT_INDEX_THREADS=1` turns the threads off.
- Typing stays fast in a document with many pieces (after a large Replace All or paste) and
  while a search runs in the background: from milliseconds to microseconds per key, and from
  about 50 ms to about 1 µs after a 100 MB paste. A Replace All with many matches is prepared
  in a fraction of the time and no longer stalls the window when it is applied.
- Replace All with `$1` style replacements is about a third faster.
- Find All, filters and `bigtext-cli` filter, grep, count and extract search a local file over
  64 MB on up to 4 threads, with the same matches in the same order: about 1.5 times as fast
  for case-insensitive text, up to 1.3 times for regular expressions with a literal part, and
  2.5 to 3 times in UTF-16 and Windows-1251 files. `BIGTEXT_SEARCH_THREADS` sets the number of
  threads (1 to turn it off).

### Faster column statistics

- A CSV column's statistics (the table view's column menu, `bigtext-cli csv FILE stats COL`)
  take less than half the time: on a 2 GB file 6.3 s instead of 14 s for a numeric column and
  3.8 s instead of 9.7 s for a text column, with the same results.

### Fixed

- Saving in another encoding says how many unreadable bytes were written as "?", and keeps the
  choice about lone CR characters; before, they always became line breaks.
- **Convert to LF** and **Convert to CRLF** work on a file whose line breaks are CR only (old
  Mac files); before, the file was saved unchanged.
- On Linux and macOS, a file only you can read is no longer readable by others while it is
  being saved: the temporary file now has the file's permissions from the start.
- **Make portable** moves the recovery journal of unsaved edits to the portable folder too, so
  edits are journaled on the stick and offered from there after a crash.
- When a save fails and another program changed the file meanwhile, the tab says the file
  changed instead of showing your edits over the changed file.
- A running Replace preview stops when you start another one, change the search or the
  replacement, or edit or close the document, and an older preview no longer replaces a newer
  one.
- Two table comparisons started at the same moment no longer mix up each other's results.
- A log read from a command (Docker, SSH, kubectl) no longer joins a last output line without a
  line break to the next error line.
- A screen of a remote (SSH) file that spans several blocks is fetched with one request, not
  two, however the threads are scheduled.
- `bigtext-cli convert --to csv` converts a JSON array written on one line, or with items spread
  over several lines, at any size; before, it wrote only an empty header.
- `bigtext-cli saved --settings FILE` says when FILE is not a BigText settings file (exit code 2)
  instead of printing nothing.

- In a UTF-16 file, a regex match longer than 1 MB that ran past the end of a 16 MB search
  window was found one character late: search showed it short, and Replace All left its first
  character unchanged.
- In a UTF-16 file, a character made of two code units (an emoji, for example) that lay across
  the edge of a 16 MB search window counted as two unknown characters, so a search could miss a
  match there.

## 0.13.0 — 2026-11-24

### Fixed: an idle window used a third of a CPU core

- With nothing happening, BigText repainted its window as fast as it could (about 725 frames a
  second, 33–53 % of one core), because it sent the window title to the system on every frame.
  An idle window now uses no CPU, which matters most on a laptop's battery.

### Fixed: data safety (found by an audit before 1.0)

- Closing the window while a save was running exited without asking about unsaved changes. It
  asks now.
- Unsaved edits are kept in the recovery journal until a save succeeds (it went when the save
  started), and a journal restored after a crash stays until the document's own one is
  written. A journal write that failed no longer leaves the typed text in twice, and a write
  still running when the journal was dropped no longer brings it back as a false "did not close
  properly" offer.
- **Save text as** from the recovery window, for a file that changed on disk since, scrambled
  the text; it saves only what you typed and says so.
- Saving a file that another program changed after it was opened (a log that grew) asks first;
  before, the new lines were dropped.
- A failed Save As of an untitled document made its text unreachable.
- Undo and redo during a save, a large Cut copied in the background, a follow-mode reload while
  typing, and "on disk" operations on an unpacked or remote copy could lose text.
- After Replace All the caret could be left past the end of the text or inside a character,
  which could crash Base64 decode or hang typing with several cursors.
- Line commands, block Backspace, the column editor and Replace All (`^`) took a file's byte
  order mark as part of line 1. With several cursors, Backspace, Delete and the arrows split
  CRLF line breaks. The column editor's "down to the end" from inside a long line dropped the
  rest of that line.
- Searching a UTF-16 file with an odd number of bytes never ended; Replace All in a selection
  that ends at the start of a line no longer changes that line too.
- An unreadable settings file is no longer replaced by the defaults; settings and sessions are
  written whole or not at all.
- A file set to **View → Highlight as** INI in 0.4–0.6 keeps that choice again (it was dropped
  since 0.7 renamed the language). Settings, sessions and journals written by every earlier
  release are now checked by tests.

### Demos

- `bigtext --demo DIR --demo-for devops|data|dba|soc` records a short demo for each kind of
  user on a sample file it makes itself.

### Command line

- `--` ends the options (a pattern may start with a dash), and negative numbers are values.
- `--json` works with several files, and `validate FILE --json` checks strict JSON again.
- `-o` with several input files is an error instead of keeping only the last file's lines;
  `--out-dir` is created when missing and never overwrites one input's output with another's.
- `replace` without `-E` uses the replacement as written (`C:\new` stays a path).
- `jsonl --fields` reads logfmt keys and web server log columns, not only JSON keys.
- `replace --in-place` works with Git Bash paths like `E:/logs/x.log`.

## 0.12.0 — 2026-11-23

### One query for every structured log

- **Field queries** (the search bar's **{}**) read logfmt lines and, by their columns, web
  server and syslog logs, besides JSON Lines: `.status >= 500 and .method = POST` on an nginx
  log. Conditions now join with `or`, `not` and parentheses as well as `and`; `in (a, b)` checks
  a list; a time value compares as a time, and one without a date with the time of day
  (`.time >= 10:00 and .time < 11:00`). A mistake is reported with the character it is at.
  `bigtext-cli query FILE -q …` (also `jsonl`) does the same.

### Fixed

- Times typed without seconds (`14:30`), dates alone (`2024-05-01`) and dates with such a time are
  accepted by the time range, Go to time and Export lines by time, as their hints said; before,
  only times with seconds were.

### Share safely

- **File → Share safely…** hides secrets and personal data in the selection (or the whole
  document) before you paste it into an issue or a ticket: tokens (Bearer, Basic, JWT),
  Authorization, API key and Cookie headers, secrets in URLs (`?token=`, `&sig=`), named secrets
  (`password=`, `"secret": "…"`), e-mail addresses, and on request IP addresses and your own
  patterns. Each value becomes a label like `<email-3f9a2c>`, the same for the same value in one
  export and not reversible. A preview shows the first lines exactly as they will be written,
  with counts; then **Copy** (up to 4 MB) or **Save as…** (any size, streamed). The rules find
  common secrets, not every one, so look before you share. `bigtext-cli redact FILE` does the
  same in scripts.

## 0.11.0 — 2026-11-14

### CSV records with line breaks

- **One row per record**: in the table view, a record whose quoted fields hold line breaks is
  one row, with the line it starts on in the gutter, instead of a row per line. A background
  pass (about 1 GB a second, one byte of memory per 64 KB) finds where records start, so
  scrolling, jumping and the scrollbar work from any point of a huge file.
- The delimiter, the lines before the table and the header row are detected from records
  too, so a file whose first records hold line breaks no longer takes its header for a title.
- **Split file…** cuts a CSV shown as a table only between records, so no part ends inside a
  quoted field, and a number of lines counts records; **Repeat the header row in every part**
  (on by default for a table with a header) starts each part with the column names, as Excel
  needs. `bigtext-cli split` does this for `.csv` and `.tsv` files (or with `--csv`;
  `--repeat-header` for the header). Column names, the Add column preview and the
  header that Row checks writes with the problem rows read the first record, not the first
  line.
- **Filter by a column** reads records: a match counts in the field it is in, also on the
  second line of a record, and a kept record keeps all its lines.

### Files truncated while open (Linux, macOS)

- A local file is read in 64 KB blocks on demand instead of being mapped into memory, so
  another program truncating it while it is open (logrotate's `copytruncate`, a script
  rewriting it) can no longer crash BigText with SIGBUS: reads past the new end fail and the
  file is offered for reloading. Background work already read this way. Measured on a 1 GB
  file: the first screen takes the same time, frames 0.2–0.8 ms more (well under the 16 ms of a
  frame), and the block cache holds up to 64 MB. Windows keeps the mapping, since it does not
  let a mapped file be truncated.

### Syntax colours after a jump

- In a large file of code, SQL or HTML, a background pass from the start keeps the highlighting
  state every 64 KB, so after a jump (or a scroll into the middle of a long INSERT line) the
  rows start in the comment or string they are in, instead of guessing from 64 KB above,
  which could swap the colours of strings and code. 200–700 MB a second, about 40 bytes of
  memory per 64 KB.

### Release files you can check

- Every release file has a signed build provenance (SLSA): `gh attestation verify FILE --repo
  Erkinbek/bigtext` checks that it was built by this repository's workflow from the tagged
  source. `bigtext-sbom.cdx.json` lists the Rust libraries inside BigText (CycloneDX).

### Lone CRs

- In a file that mixes lone CRs into LF line breaks (the status bar says Mixed), **Line
  endings on save** offers **Lone CR characters become line breaks too**: converting to LF or
  CRLF then turns every CR without an LF after it into a line break, so one save makes such
  a file regular. Without it lone CRs stay as they are, as before.

## 0.10.0 — 2026-11-13

### Container and service logs

- **File → Open container or service log…** lists Docker (or Podman) containers, Kubernetes
  pods and systemd services, on this computer or on a server over SSH, and opens the chosen
  one's log: the last N lines, the last N minutes or all of it, followed as it grows or read
  once. Kubernetes pods show their status and restarts; a pod's container or all of them can be
  chosen, and its run before the last restart, where a crash's error is. A container's stderr
  comes in the same tab, and the journal's times are ISO 8601 for the time tools. Only lists
  and logs are read; closing a followed tab ends its command.

### Alerts on new lines

- **View → Alerts on new lines…**: patterns for a followed log (text or regex). Each line added
  from then on that matches one is listed, counted on the tab and in the status bar, and
  announced with a system notification and a sound — at most one every ten seconds, the lines in
  between counted in — and the taskbar button flashes when BigText is in the background. On
  Windows a click on the notification goes to the line. Growing files, pipes, `tail -F` over
  SSH and container logs all alert.

### SQL dumps

- **File → SQL dump tables…** lists the tables of a mysqldump (MySQL, MariaDB), a pg_dump in
  plain format or an SQLite `.dump` with their rows and sizes, read in one pass (a 1 GB dump in
  about a second); a click goes to a table's CREATE TABLE. One table or several are saved as a
  file that restores on its own (with the dump's settings, and for PostgreSQL the sequences and
  the functions they need), or opened in a tab; **Split into a file per table…** writes files
  that restore the whole dump in the order of their names. `bigtext-cli sqldump FILE tables`,
  `extract TABLE` and `split` do the same in scripts. Checked against real MySQL 8.4 and
  PostgreSQL 16 dumps: every table restores on its own, and the split files restore the same
  database.

## 0.9.0 — 2026-11-13

### Web server logs, summed up

- **Logs split into columns**: nginx and Apache access logs, AWS Application and Classic Load
  Balancer logs, IIS logs and syslog (RFC 3164 and RFC 5424) are recognised from their first
  lines, and **File → Open log as table** (Open logfmt as table before, which it still is for
  logfmt) splits them into a table with a column per field.
- **Web log report** (Search → Web log report…): the top URLs, the requests and 5xx errors per
  minute with a chart, and the slowest requests, from one pass over the log (a 1 GB log in under
  2 seconds). A URL filters the file to its requests, a minute or a slow request goes to its
  line, and each report opens as a table or is saved as CSV.
- **`bigtext-cli report FILE`** prints the reports (`--urls`, `--minutes` or `--slow` gives one
  of them as CSV), and `bigtext-cli convert FILE --to csv` converts these logs.

### Remote files without downloading them

- **Read only what is shown**: a file on the web (`https://…`, public `s3://…`) or on an SSH
  server opens without being downloaded: a 50 GB log opens with its first megabyte read, and
  jumping to its end or middle fetches only the parts around it. The status bar shows how much
  was read. A web server that sends only whole files gets a download, as before.
- **Searches run on the SSH server**: Find, Find next and Find all on a file read over SSH run
  `grep` on the server, so only the matches come over.
- The whole file and "its last N MB, then follow" are still in File → Open remote file or URL…
  Line numbers past the first megabyte are estimates (~), since counting them would read the
  whole file.

## 0.8.1 — 2026-11-13

### At home on your system

- **Light or dark like the system**: **View → Theme → Same as the system** is the default for a
  new installation: BigText is light or dark as Windows, macOS or the Linux desktop is set, and
  switches with Windows and macOS. A theme you chose before is kept.
- **Updates the way it was installed**: a copy installed with Scoop, Homebrew, the AUR or the
  `.deb` package is told the command that updates it (`scoop update bigtext`,
  `brew upgrade bigtext`, …), so the package manager keeps knowing the version; before, BigText
  replaced its own file behind the manager's back.
- **"What's new" covers every version you skipped**: after an update from 0.7.x, the note also
  shows what 0.8.0 brought.

### Linux

- **The AppImage updates itself**: **Update now** failed in the AppImage, which runs from a
  read-only mount; it now replaces the AppImage file.
- **AppImageUpdate**: the AppImage carries update information, and the release a `.zsync` file,
  so AppImageUpdate and similar tools download only what changed.
- **A description and screenshots for software centres**: the AppImage and the `.deb` carry
  AppStream metadata.

## 0.8.0 — 2026-11-13

### A first start that explains itself

- **A page over the empty document**: a fresh start no longer opens on a blank editor. The page
  offers Open, Open folder and Open remote file, lists the recent files and the main keys as
  you have bound them, and goes away as soon as you type or open a file.
- **Create a 1 GB sample log**: no big file at hand? BigText writes a web-service log to the
  temporary folder in the background, with a progress bar, and opens it when it is complete;
  the next time it opens at once.
- **What's new after an update**: after an update, a note like this one shows what changed in
  the new version, with a link to the full release notes.

### Around BigText

- **Open in BigText for VS Code**: an extension opens files and folders in BigText from VS Code's
  Explorer, a tab or the editor (at the caret's line), and offers BigText when VS Code opens a
  file larger than 50 MB. The release carries it as `bigtext-vscode.vsix`
  (`code --install-extension bigtext-vscode.vsix`).
- **The website in eight languages**: Chinese, Spanish, Portuguese, German and Turkish join
  English, Russian and Uzbek, with a demo of a 50 GB file and guides for a CSV past Excel's row
  limit, a 10 GB log file and one table out of a mysqldump.

## 0.7.3 — 2026-11-12

Linux packaging only; nothing changes on Windows and macOS.

### Linux

- **Starts on desktops without libxkbcommon-x11**: on X11 BigText needs the
  `libxkbcommon-x11` library, which a desktop without Qt or GNOME programs may not have; it then
  quit at start with “Library libxkbcommon-x11.so could not be loaded”. The AppImage now carries
  it (with `libxkbcommon` and `libxcb-xkb`), and the `.deb` depends on the window libraries
  BigText loads (X11, Wayland, OpenGL), so `apt` installs what is missing. With the tarball,
  install your distribution's `libxkbcommon-x11` package.

## 0.7.2 — 2026-11-12

### Linux

- **Starts on older systems again**: the Linux downloads of 0.5.0 to 0.7.1 (the AppImage, the
  `.deb` and the tarball) were built on Ubuntu 26.04 and needed its C library, glibc 2.43, so on
  Ubuntu 22.04 and 24.04, Debian 12 and 13, Linux Mint 22, Fedora 43 and the like BigText quit
  at once with “GLIBC_2.43 not found”. They are built on Ubuntu 22.04 now and need glibc 2.35:
  Ubuntu 22.04, Debian 12, Fedora 36 and later. The `.deb` states the glibc it needs, so it no
  longer installs where it cannot start.

### Updates

- **Asks before checking for updates**: the first start asks “Check for updates
  automatically?”; until you agree, BigText sends nothing on its own (Help → Check for updates…
  works either way, and Help → Check for updates automatically changes the answer). A check
  turned off in an earlier version stays off; one left on by the old default is asked about
  once. The README and the website say what the update check and remote files send (Privacy).

### Fixes

- **Arrows in the interface**: the → in texts such as “Help → Check for updates…”, “JSON array
  → JSON Lines…” and “View → Word wrap” showed as a box, because the built-in interface font
  has no arrows; the built-in monospaced font now fills in for it.

## 0.7.1 — 2026-11-12

### Chinese input and other scripts

- **Typing Chinese with an input method** (Microsoft Pinyin and others): the caret no longer
  falls behind into the middle of the characters, the candidate window opens at the caret
  instead of at the bottom of the window, and the pinyin being composed is shown at the caret,
  underlined, until a candidate is picked. Moving the caret or the focus ends the composition.
  ([#2](https://github.com/Erkinbek/bigtext/issues/2))
- **Every script on the cell grid**: Chinese, Japanese and Korean characters and most emoji take
  two columns, accents and other combining marks none, as in terminals. A letter with its marks,
  a Hindi syllable or an emoji sequence is drawn as one, and each fills its own cells, so the
  caret, the selection and the text after it stay in step with Arabic, Hebrew, Hindi, Thai,
  decomposed Vietnamese, emoji sequences and zero-width characters too. Glyphs much wider than
  their cells (Tamil, circled numbers) are drawn smaller to fit. Left and Right step over a
  letter's marks with it, and the column in the status bar counts columns as they are shown.
- **System fonts for other scripts**: characters the built-in fonts lack (Arabic, Hebrew, Hindi
  and the other Indian scripts, Thai, Khmer, Myanmar, Korean, Japanese, Vietnamese, Ethiopic,
  Tibetan, symbols…) get a system font that has them (Segoe UI, Nirmala UI, Leelawadee UI,
  Malgun Gothic, Yu Gothic, Noto…), found on a worker the first time such a character is on
  screen, so starting up reads no big font files. Chinese text now shows in every interface
  language, not only in Chinese. Right-to-left text is still shown left to right, unjoined.

## 0.7.0 — 2026-11-11

### Working with code

- **Go to file** (Search → Go to file…, **Ctrl+P**): a few letters of a file's name or path find
  it among the open folder's files, as in Sublime Text — `ftree` finds `folder_tree.rs`. Letters
  in the file name, at the start of a word and next to each other count more, the matched
  letters are lit, and `name:42` opens the file at line 42. The folder is listed on a worker (up
  to 200,000 files, without `.git`, `node_modules`, `target`, `__pycache__`, virtual environments
  and the like); with no folder open, the open tabs and recent files are offered.
- **Go to symbol** (Search → Go to symbol…, **Ctrl+R**): the functions, methods, classes, types
  and macros of a code file, indented under their class, with their line numbers; type to filter
  and Enter goes there. A `def` inside a docstring or a comment is not listed, nor a call such as
  `return format(x);`. Markdown headings, CSS selectors, top-level YAML keys, Makefile targets
  and Dockerfile stages are listed too.
- **Toggle comment** (Edit → Toggle comment, **Ctrl+/**): the selected lines, or the caret's, get
  the language's line comment (`//`, `#`, `--`) at their common indentation, or lose it when they
  all have it. XML and HTML get `<!-- … -->`. One undo step.
- **Brackets and quotes pair themselves** in code and JSON: `(`, `[`, `{`, `"`, `'` get their
  partner after the caret, a selection is wrapped instead, typing the closing one steps over it,
  Backspace between an empty pair removes both, and Enter between `{}` opens an indented line
  with the closing bracket below. A quote does not pair after a letter (`don't`), and a Rust `'`
  never does (lifetimes).

### Files in the side bar

- Right-click in the folder side bar for **New file…**, **New folder…**, **Rename…** (the name is
  selected without its extension) and **Move to the Recycle Bin** (the Trash on macOS and Linux),
  which asks first, so a mistake can be undone there. A new file opens in a tab, the tabs of
  renamed files move with them, and a file with unsaved changes is not renamed or moved until it
  is saved or closed.

### More languages highlighted

- **Kotlin, Swift and Dart**: triple-quoted strings, Dart raw strings, annotations and Swift
  `#if` directives.
- **Ruby, Lua and PowerShell**: Ruby `@vars`, `:symbols`, `=begin … =end` and heredocs; Lua
  `--[[ … ]]` and long strings; PowerShell `$variables`, `-eq` style operators, `Verb-Noun`
  commands, `<# … #>` and here-strings.
- **CSS / SCSS / Less, Markdown, YAML, Dockerfiles and Makefiles**: selectors, properties,
  numbers and colours; Markdown headings, emphasis, links and fenced code; YAML keys, anchors,
  tags and block scalars (`.yaml` was highlighted as INI before); the commands of Dockerfiles
  and Makefile recipes as shell.

### Code colour themes

- **View → Theme → Code colours** picks the palette of code apart from the interface theme:
  One Dark / One Light (following the theme, as before), **Monokai**, **GitHub Dark**,
  **GitHub Light**, **Solarized Dark** or **Solarized Light** — background, text, line numbers,
  caret and every kind of token. Copy as HTML uses it too, and it is kept with the settings.

### Remote files and URLs

- **File → Open remote file or URL…** (**Ctrl+Shift+U**) or the command line:
  `user@server:/var/log/app.log` or `ssh://user@server:2222/path` is read with the system's
  `ssh` and your keys or agent (there is no password prompt); `https://…` and public
  `s3://bucket/key` addresses are downloaded, with progress and Cancel in the status bar.
- **Its last N MB, then follow** opens a server's log at once and keeps adding what `tail -F`
  sends, like a local log in follow mode; `bigtext -f user@server:/var/log/syslog` does the same.
  The copies are temporary and go away with their tabs, closing a followed tab ends its `ssh`,
  and errors (a refused key, a missing file) are shown in ssh's own words.

### Five more interface languages

- **Simplified Chinese, Spanish, Brazilian Portuguese, German and Turkish** join English, Russian
  and Uzbek in **View → Language**. On a first start BigText speaks the system's language when it
  is one of these; a language chosen before is kept. Chinese adds a system font with its
  characters (Microsoft YaHei, PingFang, Noto Sans CJK…) behind the built-in fonts.

## 0.6.0 — 2026-11-10

### Fixed: whitespace display

- **Code files are no longer buried under whitespace marks.** With **View → Show whitespace and
  line breaks** on, a code file was drawn with a `·` for every space, a `→` for every tab and a
  `↓` at the end of every line, so the indentation of a Python or JavaScript file turned into
  rows of dots. The setting was one switch for all files: turning it on for a log turned it on
  for code as well, and it stayed on in the next session. Now spaces and tabs in code are plain
  space, the indentation is shown by thin guides instead, and **Show whitespace is kept
  separately for code and for other text**: in code it is off by default, while logs and other
  text keep whatever you had chosen. The menu item switches the kind of file in the active tab
  and its check mark shows that kind's setting.

### Code looks like it does in a code editor

- **One palette for code, One Dark** (One Light on the light theme). Before, the colours mixed
  two palettes. Now keywords are purple, strings green, numbers and constants orange
  (`true`, `None`, `nil` and `UPPER_CASE` names), types yellow, functions blue, `self`, `this`
  and `$variables` red, decorators and attributes (`@dataclass`, `#[derive]`) cyan, comments
  grey.
- **A softer background and brighter plain text** in code instead of grey on black, **rows a
  little taller** than the font's line, and the current line's background and **line number lit**.
  The caret's line number is lit in every file.
- **Indent guides**: a thin line at each indentation level, carried over blank lines by the lines
  around them. The step (2 or 4 spaces, or tabs) is guessed from the first 64 KB of the file.
- **Edit → Copy as ▸ HTML** gives code the same background and text colour. The high-contrast
  themes keep pure black and white, and the colour-blind-safe colours cover the new kinds.

### Folder side bar

- **File → Open folder…** (Ctrl+Shift+O) shows a folder as a tree on the left, as in Sublime
  Text: folders first, names in natural order (`file2` before `file10`), file sizes, and the
  open file marked. A click opens a file or expands a folder; **Filter names** narrows the tree
  to the folders read so far. **View → Side bar** (Ctrl+Shift+E) shows or hides it and
  **File → Close folder** closes it.
- Right-click a folder for **Find in files…** in it, **Open terminal here**, **Show in folder**
  and **Copy path**; a file adds **Open with the default app**. `.git`, `.svn`, `.hg`,
  `.DS_Store`, `Thumbs.db` and `desktop.ini` are not shown.
- A folder is read only when it is expanded, on a worker, and only the rows on screen are drawn,
  so a folder of a million files or a slow network drive never stops the window. The tree is
  read again when the window gets the focus back.
- `bigtext FOLDER`, a folder dropped on the window or passed to a running BigText opens in the
  side bar instead of failing in an empty tab. The folder, its expanded subfolders and whether
  the side bar is shown come back with the session, and **Find in files** starts in it.

## 0.5.0 — 2026-11-10

### Code highlighting

- **Programming languages are highlighted**: Python, JavaScript, TypeScript, Java, C#, C/C++,
  Go, Rust, PHP and shell scripts (Bash). The language comes from the extension (`.py`,
  `.js` / `.mjs` / `.jsx`, `.ts` / `.tsx`, `.java`, `.cs`, `.c` / `.h` / `.cpp` / `.hpp`, `.go`,
  `.rs`, `.php`, `.sh` / `.bash` / `.zsh`, `.bashrc`, `.profile` …) or, for a script without
  one, from its `#!` line (`#!/usr/bin/env python3`, `#!/bin/bash`, `node`, `php`). Keywords,
  strings, numbers, comments, types, function calls, constants, variables, annotations and
  decorators, attributes and macros, regular expressions, heredocs and preprocessor lines get
  their own colours; the HTML around PHP's `<?php … ?>` is coloured as HTML. **View →
  Highlight as** lists the languages under the data formats, and **Edit → Copy as ▸ Markdown**
  tags the code block with the language.
- **Comments, strings and tags that span lines** are followed: a `/* … */` block, a Python
  docstring, a JavaScript template literal, a Java text block, a Rust raw string, a shell or PHP
  heredoc, and also an XML comment, a CDATA section or a tag whose attributes go over several
  lines, and a SQL `/* … */` comment. Each row starts in the state the row above left it in,
  remembered while you scroll; after a jump BigText reads at most 64 KB above the screen
  (starting at a line that begins a declaration, such as `class` or `#include`), never the file
  from its start. In a 500 MB Java file a jump takes about 1 ms instead of 0.5 ms; opening and
  scrolling are as fast as before.
- Highlighting looks at the characters as they are in the file, so tabs and the dots of
  **View → Show whitespace** no longer split or join words, and **Copy as ▸ HTML** keeps a
  comment or string that began above the selection in its colour.
- Types and function calls have their own colours in every theme, including the high-contrast
  and colour-blind-safe ones.

## 0.4.1 — 2026-10-29

0.4.0 was tagged but never released: a test failed on the Windows build. 0.4.1 is that
version with the test fixed.

### Logs

- **Logs in step**: **Search → Go to this time in all tabs** (Ctrl+Alt+T) moves every other open
  text tab to the first line at or after the caret line's time, marked ◆ in the gutter; when
  both logs give UTC offsets the time is converted. **View → Link scrolling with ▸** (or a tab's
  menu) shows the active log and another one side by side, the second following the first while
  you scroll or step (F8) **by time**, **by line number** or **by position in the file**; by time,
  a **Skew** in the status bar shifts the lookup for clocks that disagree. Lookups run on a worker,
  the latest one winning.
- **Context around filter matches**: **±N** in the filter view's header shows N lines before
  and after each match, dimmed, with a rule between groups (like `grep -C`), and **Whole entry**
  keeps each log entry together — the stack trace under an ERROR line, or, for a match inside a
  trace, the entry's first line above it. The level bar, **Save lines…** and **Copy lines** use
  the same lines (files get `--` between groups); the header counts the matches and the lines
  around them; scrollbar marks stay on the matches. `bigtext-cli filter` and `levels` take
  `-A` / `-B` / `-C N`, `--entries` and `-n` (line numbers, `12:` a match, `13-` context).
- **Time range**: the search bar's **Time** button opens "From / To" ("14:30",
  "2024-05-01 14:30:00"; either may be empty, To includes its second) with **±30 s** and
  **±5 min around the caret** buttons. While a range is set, Filter, Find All and the level bar
  read only the lines between those times — found with two binary searches, so a five-minute
  window of a 20 GB log is filtered in a moment — and the filter header says "between 14:30 and
  14:35". `bigtext-cli filter`, `count` and `levels` take `--from` / `--to`.
- **Narrow a filter**: the filter view's **Narrow** row adds a condition on top of the current
  filter — lines that also have `timeout`, or (with **without**) that do not have
  `healthcheck` — instead of replacing it. Conditions show as chips (`ERROR › “timeout” ›
  ¬ “healthcheck”`); × removes one, the first chip goes back to the filter alone. Narrowing a
  finished filter reads only the lines it kept, so it is quick on millions of lines. Works on
  level-bar filters (changing the levels keeps the conditions) and followed ids; sessions keep
  the conditions. **Search → Narrow the filter by the search text** adds the search box's
  pattern. `bigtext-cli filter` / `count` take `-e PAT` (each must match; `--any`: one of them)
  and `--not PAT`, both repeatable.
- **Follow an id**: the request, trace, span or session ids on the caret's line
  (`request_id=r-42`, `"traceId": "4bf9…"`, `[req_id: 7]`, or a bare UUID) appear as chips in
  the status bar. Click one, or press **Ctrl+Shift+I** (which takes the selected text when there
  is one), to filter the file to that id with whole log entries; the filter header shows when
  the id was first and last seen, the time between, and how many of its lines are errors, with
  a button to highlight the id everywhere. **Search → Id patterns…** edits the list of keys
  (kept with the settings).
- **View → Log fields** (Ctrl+Shift+L): a side panel with the caret's JSON Lines or logfmt
  (`key=value`, `key="quoted"`) line as a key → value table that follows the caret. Nested
  objects become `user.id`, escaped values (`"line1\nline2"`) are shown unescaped. Each field's
  menu filters the file to the lines with that value or without it, highlights it, copies it,
  or **counts the field's values** over the whole file in one streaming pass into a table
  (value, lines, percent, first and last time), most frequent first. `bigtext-cli values FIELD
  FILE` prints the same table.
- **Search → Message patterns…**: groups a log's lines by template in one streaming pass —
  the leading timestamp dropped and numbers, hex ids, UUIDs, IP addresses and paths replaced
  by `<n>`, `<hex>`, `<uuid>`, `<ip>` and `<path>` — and lists the templates with their line
  counts and levels, **most lines first** (what floods the log) or **rarest first** (the one
  new message). Click a template to show only its lines; right-click to hide them instead, go
  to the first one or copy it; hover for a sample line and its first and last time. **Only
  the filtered lines** builds the list from the current filter; **Export CSV…** saves it.
  `bigtext-cli patterns FILE [--top N] [--rare]` prints it as CSV.
- **Search → Find time gaps…**: a list under the text of every place where the next line with a
  timestamp is at least N seconds (30 by default) later than the one before — the service was
  down or quiet — or earlier, when the clock went back; largest first or in file order, with
  both times and the line; click one to go there. A single line with a stray time (a time
  inside a message) does not make a gap. The status bar shows **Δ** — the time since the
  previous timestamped line — for the caret's line in logs. `bigtext-cli gaps FILE --min 5m`
  lists them with line numbers.
- **Level bar** above log files: **ERROR**, **WARN**, **INFO** and **DEBUG** buttons list only the
  lines of those levels in the filter view (click several to combine them). **F8** / **Shift+F8**
  jump to the next / previous error line, or to the next line of the levels shown. Upper-case
  level words count anywhere; `[error]`, `level=error` and `"level":"error"` count too, but
  "no error found" does not. View → Log level bar hides it.
- **File → Merge logs by time…**: the lines of several open logs (say `app.log` and
  `nginx.log`) in timestamp order in a new read-only document. Each line starts with its file's
  name in that file's colour (the status bar shows the legend); lines without a time, like
  stack traces, stay with the line above. Logs in different encodings can be merged, and the
  files are read once from front to back, so it works on logs of any size.
- **Search → Time histogram** (Ctrl+Shift+H): a bar chart under the text of how many lines fall
  in each second, minute, hour or day, with the errors (or the search matches) in colour. Hover
  a bar for its counts, click it to jump to its first line; the caret's time is marked. It is
  built in one pass with partial results on the way, and its buckets widen as needed, so it
  stays small for logs of any length.
- **Search → Find in files…** (Ctrl+Alt+F): the search pattern in every file of a folder whose
  name fits (`*.log *.txt`; sub-folders too, hidden ones like `.git` skipped), listed as
  `file:line` with the text around each match. Click a match to open the file with the match
  selected. Each file is searched with the streaming search in its own encoding; binary files
  are skipped and open tabs are searched with their unsaved edits.
- More timestamp formats for Go to time, Δt, the histogram and merging: **Unix times** (10-digit
  seconds with an optional fraction, or 13-, 16- and 19-digit milli-, micro- and nanoseconds)
  as a line's first word or as `"ts":`, `"time":`, `time=` values; **time zones** (`Z`,
  `+05:00`, `-0800`); 12-hour clocks with **AM/PM**; Java's `May 1, 2024 2:32:05 PM`, .NET's
  `5/1/2024 2:32:05 PM`, one-digit days and months, and `Wed May 01 14:32:05 UTC 2024`. Logs
  that all give their time zone are merged in UTC. Hovering a Unix time in the text shows it
  as a date and time (UTC).
- Files without a telling extension (`syslog`, `stdin`, `app.txt`) are recognised as logs when
  their lines start with a time, and as JSON or XML by their first line.

### Follow

- **Follow mode survives log rotation**, like `tail -F`: when the followed file is truncated and
  written again (copytruncate) or renamed away and created again, BigText reopens it and goes on
  from its end, with a banner offering to open the rotated file (`app.log.1`) and FOLLOW ×n in
  the status bar. The file is told apart by its identity (volume and file number), not its
  creation time, and a path that vanishes for a moment is not taken as deleted.
- A followed file is read in chunks instead of mapped, so the writer can truncate it on Windows
  and a shrinking file cannot crash BigText with SIGBUS on Linux and macOS.

### Search

- **Top values… and Save matches…** in the Find All results: count the different matched texts —
  or one capture group of a regular expression, picked by number or name — into a table, most
  frequent first (`grep -o | sort | uniq -c` in one pass; 100,000 different values at most), or
  save only the matched texts, one per line. `bigtext-cli extract [-g N] [--count] PATTERN FILE`
  does the same.
- **Back and forward** (Search → Back / Forward, **Alt+Left** / **Alt+Right**, or the mouse's
  side buttons): back to where the caret was before a jump — Go to, F3, F8, a bookmark, a
  bracket jump, a click in the filter, Find All, histogram, gaps, JSON or Find-in-files lists —
  or to the tab left, across tabs; the last 100 places are kept. In a text field Alt+arrows still
  move by words.
- **Go to** (Ctrl+G / Ctrl+Shift+G) also takes `50%` (a share of the file), `+1000` / `-250`
  (lines from the caret), `$` and `$-100` (from the last line); in byte-offset mode the same
  with bytes (`+0x100`, `$-4096`). Dragging the scrollbar shows `~Ln 45,357,933 · 48 %` next to
  the pointer.
- **Saved searches**: the ★ menu of the search bar keeps a pattern with its options, the **!**
  switch and the table column under a name ("Timeouts", "5xx responses"); one click applies it
  as a filter. They are kept across sessions.

### Editing

- **Run a command on the text**: **Edit → Run command on selection…** (Ctrl+Shift+R) sends the
  selection or the whole document (as UTF-8) to a shell command's standard input and takes its
  standard output: it replaces the text (one undo step; over 64 MB it opens in a new tab), opens
  in a new tab, or only the exit code is shown. Input, output and errors are pumped on their own
  threads and the output goes through a temporary file, so huge selections do not sit in memory
  and chatty commands do not hang; Cancel in the status bar stops the whole pipeline. A non-zero
  exit changes nothing and shows the end of its error output. The shell is `cmd /C`, Git Bash or
  WSL on Windows, the login shell on macOS and `/bin/sh` elsewhere; Up and Down recall earlier
  commands. **Save as external tool** adds a command to **Edit → External tools**, which fills in
  `{file}`, `{dir}`, `{line}`, `{col}` and `{selection}` (`code -g "{file}:{line}"`).
- **Multiple cursors.** **Ctrl+D** selects the word at the caret, and each further press adds
  the next occurrence of the selection as another cursor (searched in the background, so it
  never blocks on a large file). **Alt+click** adds a cursor where you click. Typing, pasting
  (one line per cursor when the counts match), Backspace, Delete, Enter and Tab change the text
  at every cursor as one undoable edit; Left/Right/Home/End move them all; copy joins their
  selections line by line; **Esc** goes back to one cursor. The status bar shows the count.
- **Duplicate line** moves to **Ctrl+Shift+D**, and can now be rebound.
- **Matching brackets and tags**: the `()`, `[]`, `{}` pair next to the caret is highlighted, and
  in XML / HTML the opening and closing tag names. **Ctrl+]** (Search → Go to matching bracket)
  jumps to the partner, or, away from a bracket, to the bracket around the caret. Brackets
  inside double-quoted strings do not count; the jump searches the whole file in the
  background, so it works from the first `[` of a gigabyte-long JSON array too.
- **View → Show whitespace and line breaks**: spaces as `·`, tabs as `→`, and each line's break
  as `↓` (LF), `↵` (CRLF) or `←` (CR), dimmed — to see which lines have tabs or mixed line
  endings.

### JSON

- **Fold objects, arrays and tags**: **View → Folding ▸ Fold** (Ctrl+Shift+{) folds the
  object, array or XML element at the caret (or the brackets around it) into its first line with
  a ▸ in the gutter and a "… 1,234 lines …" chip; the chip or **Unfold** (Ctrl+Shift+}) opens it.
  **Fold all at level 1 / level 2** folds every object and array at that depth of a JSON document
  (at most a million), and **Unfold all** opens them. The ranges are found on a worker, scrolling,
  arrow keys and paging step over folded lines, line numbers jump past them, and a jump into a
  fold (Find, Go to) opens it. Folds are dropped when the text changes.
- **A live JSON path in the status bar**: `$ › items › [1234] › address › city` for the value at
  the caret (the last four parts; the whole path on hover), updated once the caret rests. Each
  part goes to that parent, a right-click copies the path. In files over 8 MB one background pass
  records the scanner's state every 8 MB (greyed old path and a small progress bar meanwhile), so
  the path deep in a multi-GB file is read from the checkpoint before it; JSON Lines are read
  from the caret's line. **View → JSON path in the status bar** turns it off.
- **File → Compare JSON with…** compares the JSON document with another JSON file by structure:
  `$.items[1234].price: 10 → 12`, `$.users[7].name: added "x"`, `$.gone: removed true` — key
  order and formatting do not count. Both are flattened into sorted `$.path = value` lines on
  disk and compared with the streaming line diff, so memory stays bounded; click a change to
  select it in the document. `bigtext-cli jsondiff A B` prints the changes (exit code 1 when the
  files differ).
- **View → JSON fields…** (also **Fields…** in the structure panel): reads a JSON Lines file —
  or the items of a JSON array — once and lists every key path to three levels
  (`user.address.city`, array items as `tags[]`) with its types, how often it appears, nulls, the
  minimum, maximum and mean of numbers, the number of distinct values and examples; filter the
  list, **Copy as JSON Schema** (a sketch with `required` for keys every record has) or **Export
  CSV…**. `bigtext-cli stats --fields FILE` prints the same as CSV.
- **View → Structure (JSON / XML)** (Ctrl+Shift+J) now also outlines XML: the element tree in the
  same side panel, opened element by element (200 at a time), each shown as `item id="42"` with
  its text, click to go there; paths like `/catalog/item[1234]/price` (1-based, as in XPath) jump
  to an element, and **Copy path at caret** gives the element's path. Only the opened element's
  children are read, so a 20 GB dump stays quick. Comments, CDATA, the prolog and DOCTYPE are
  skipped; mismatched tags are reported.
- **Search → Check JSON**: the file checked strictly in the background — bad escapes, control
  characters in strings, trailing commas, NaN and other words, numbers like `01` or `1.`,
  brackets that do not match, invalid UTF-8, text after the value — as one document (stopping at
  the first problem) or as JSON Lines (every bad line), chosen from the file and switchable. The
  problems are listed under the text with their line and byte; click to go there; "Valid JSON:
  12,345,678 values" otherwise. `bigtext-cli validate` checks JSON files too (`--json`,
  `--lines`) and exits with 1 on a problem.
- **File → JSON array → JSON Lines…** writes each item of a JSON array — the top-level one, or
  the first array of the top-level object (`{"events": [...]}`) — on a line of its own, streamed
  at any size; **File → JSON Lines → JSON array…** does the opposite, and **File → Open logfmt
  as table** turns `key=value` log lines into a table (sort, group, filter by conditions,
  export). `bigtext-cli convert` takes these too: `--to jsonl` for a JSON array (`--path
  $.events`), `--to json` for JSON Lines, `--to csv` for logfmt, with `--from` when a file is
  not what it looks like.
- **Filter JSON Lines by fields**: with the search bar's **{}** switch (or in a JSON file, a
  pattern starting with a dot) the filter takes a field query instead of a pattern —
  `.level == "error" and .duration > 500`, `.user.id = 42`, `.msg contains timeout`,
  `.path ~ "^/api/"`, `.err exists`, `.trace missing` — and lists the lines that meet it, with
  **!**, context lines, **Narrow**, Save lines and Copy lines as usual. Numbers compare as
  numbers; values are found without parsing whole lines, so it streams at disk speed.
  `bigtext-cli jsonl FILE -q QUERY [--fields a,b.c] [--to csv] [--count]` filters and picks
  fields in one pass.
- **View → JSON structure** (Ctrl+Shift+J): the outline of a JSON file in a side panel, opened
  node by node, 200 children at a time, so even a root array of millions of items opens at
  once. Click a node to go to its value. Type a path such as `$.items[1234].id` (or
  `items[3]["a b"]`) to jump there, and **Copy path at caret** gives the path of the value under
  the caret. Everything is read in a streaming pass in the background; nothing is held as a
  tree in memory.
- **View → Open JSON Lines as table**: a `.jsonl` / `.ndjson` file becomes a table with a column
  per key (keys from the first 1,000 lines, strings unescaped, nested values as JSON), so the
  table's sorting, statistics and filters work on it. It is converted into a temporary CSV in
  the background and opens read-only.

### CSV tables

- **Chart…** (a column header's menu): a panel under the table with how many rows have each
  value of the column — in ranges for numbers (which widen as needed, so outliers do not hide
  the rest), in periods for times, and the 50 most frequent values for text — filling in while
  the file is read. Click a bar to open **Filter rows by conditions…** set to its rows (or, for
  a period, to go to its first row).
- **Add column…** (a column header's menu): a new last column computed from each row by an
  expression — `{price} * {qty}`, `substr({ts}, 0, 10)`, `regex({url}, "id=([0-9]+)")`,
  `if({status} = "ok", 1, 0)` — previewed on the rows on screen as you type, with errors shown
  where they are. Arithmetic on numbers (an operand that is not a number gives an empty cell),
  `&` to join text, comparisons, `and` / `or` / `not`, and upper, lower, trim, len, substr,
  replace, regex, if, num, abs and round. Up to 64 MB it is one undo step; larger tables are
  rewritten on disk with the usual confirmation. `bigtext-cli derive FILE --name N --expr E`.
- **Pivot by this column…** (a column header's menu): a new read-only table with a row per value
  of that column — or per hour, day or month when it holds times — a column per value of another
  column, and in each cell the number of rows or the sum, mean, minimum or maximum of a third
  column, with a Total column; rows by time, or largest total first. `bigtext-cli pivot FILE
  --rows COL --cols COL [--value COL --agg sum] [--by day]` does the same.
- **File → Join tables…**: picks two open tables and a key column of each, and opens a new
  read-only table with each row of the first followed by the other columns of the lookup table's
  rows with the same key (all of them when there are several; empty fields, or with **Only the
  rows with a match** none, when there is none). The lookup table is held in memory (up to
  256 MB of values), the first one streams, so it can be of any size. `bigtext-cli join LEFT
  RIGHT --on COL` (or `--left-on` / `--right-on`, `--inner`) does the same.
- **Freeze and hide columns** (a column header's right-click menu): **Freeze columns up to here**
  keeps those columns on the left while the others scroll; **Hide from the view** leaves columns
  out of the table without touching the file, and the toolbar's "3 hidden · Show all" brings them
  back. Moving and deleting columns keep both in step.
- **Tables read their own layout**: Excel's `sep=;` first line sets the delimiter, and comment
  (`#`), blank and title lines before the table are skipped by the view, statistics, grouping,
  filters, checks and exports — and kept as they are by sorting, moving and deleting columns.
  **First row is header** is now decided from the data: a first row of numbers over rows of
  numbers is data. The toolbar's **Table…** menu sets **Skip lines before the table** and the
  **Quote** (`"` or `'`). `bigtext-cli convert` and `validate` detect the same and take
  `--header` / `--no-header`, `--skip N` and `--quote '`.
- **Check rows…** (in a column header's menu, and View → Check table rows…) streams over the table
  once and lists, under it, every record whose field count differs from the header's (or the
  usual one), with a stray quote or a quote that is never closed, with a control character, or
  with text in the columns typed into **Number columns** — "12 of 48,000,000 rows have
  problems". Click one to go there; **Save rows…** writes the header and those rows to a file.
  Quoted fields with line breaks are fine. `bigtext-cli validate FILE [--numeric 3,5]` prints
  `line: problem` and exits with 1 when something is wrong.
- **Group rows by this column…** (column header menu): the number of rows of each value, like
  `GROUP BY`, optionally with the sum, mean, minimum and maximum of another column; largest
  groups first, exportable to CSV.
- **Filter rows by conditions…**: several conditions on columns at once (contains, does not
  contain, is, is not, `>` and `<` on numbers, empty, not empty); the rows that meet all of
  them open as a new read-only table, which can be saved with Save As.
- **Export to other formats**: File → Export table as, or a column header's Export menu for some
  columns: **JSON** (an array of objects keyed by the header), **JSON Lines**, a **Markdown**
  table, or an **Excel workbook (.xlsx)** with numbers as numbers (`007` stays text). Streamed,
  so large tables export in the background; Excel's 1,048,576-row limit is reported.

### Compare

- **F7 / Shift+F7** (Search → Next / Previous difference) step the caret through the differences
  of a comparison, around the ends, with "Difference 12 of 340"; the compare panel has the same
  as ◀ ▶ buttons and **Swap A↔B** to compare the other way round. **File → Compare with tab ▸**
  lists the other open files, so a comparison takes one click.
- The compare panel can ignore **white space**, **case**, the **timestamp** at the start of
  each line, and whatever a **mask** regular expression matches (`req=[0-9a-f]+`, durations), so
  two runs of the same job compare by what they did, not when; the header says what is ignored.
  On the command line, `bigtext diff A B [-w] [-i] [-t] [--mask RE]` prints `@@ -12,2 +12,3 @@`
  hunks and exits 0 when the files are the same, 1 when they differ.
- **File → Compare with the saved file** shows exactly what you changed before Ctrl+S, and
  **Compare with the backup (.bak)** what the last save changed (with Keep backup on). Every
  comparison now reads the document as you see it, unsaved edits included, so the scrollbar
  marks and jumps are right on edited files; the panel says "(outdated, run again)" after
  further edits, and a save closes a comparison that holds the file open.
- **View → Compare side by side** (or **Side by side** in the compare panel) opens the other file
  read-only beside the document: removed lines tinted red with a − in the gutter, added lines
  green with a +, the changed middle of a changed line brighter, and a line where the other side
  has extra lines. The panes keep corresponding lines at the top as you scroll either one; the
  difference list stays below for jumping.
- **Save as .diff…** in the compare panel writes a unified diff (`diff -u`, 3 lines of context)
  of files of any size, streamed from both sides, that GNU patch and git apply accept; for the
  saved file and the backup it records what was changed. **File → Apply patch…** applies a
  .diff/.patch to the document in one pass as a single undo step: each hunk where it says, or
  up to 4,096 lines away when it matches one place only; the hunks it cannot place are listed.
- `bigtext diff A B` now prints a unified diff with context (`-U N`, default 3), `-q` only says
  whether the files differ, `-o OUT` writes it to a file.
- **Search → Lines only in this file…** lists the lines of one open file that occur nowhere in
  another, in the file's order whatever the other's, with how many are in both; white space,
  case, timestamps and a mask can be ignored as in Compare. The list jumps to each line, and
  Save lines… / Copy lines write them out. Any size: past 25 million distinct lines the
  comparison splits both files by hash into partitions on disk. On the command line:
  `bigtext only-in A B [-w] [-i] [-t] [--mask RE] [--count] [-o OUT]`.
- **Compare table by this column…** (a column header's menu) pairs each row with the other open
  table's row with the same key, whatever the order (the n-th duplicate with the n-th), and
  opens the rows changed, removed and added as a new read-only table: status, key, the changed
  columns, and the values with `old → new` where they changed. Columns pair up by header name,
  encodings and line endings may differ; tables of any size are split by key hash into 64
  buckets on disk. On the command line: `bigtext diff-table A B --key COL [--key-b COL] [--all]`.
- Fixed: a comparison where one file's last line lost its line break ("b\n" against "b")
  reported a difference in the middle of the line.

### Files

- **Compressed files open while they unpack**: a `.gz`, `.zst`, `.xz` or `.bz2` file opens as
  soon as the first megabyte of its temporary copy is written, instead of after the whole file;
  the rest arrives the way a followed log grows (line index kept), with "Unpacking 37%" and
  **Cancel** in the status bar, which stops unpacking and keeps what is there. The copy stays
  read-only until it is whole, and a damaged file shows its error with the part that unpacked.
- **BigText remembers each file's choices**: the encoding picked with File → Reopen with
  encoding (a remembered one opens the file in one pass; a byte order mark the file has since
  gained wins), Highlight as, table, hex, follow, read-only and word wrap, and for tables the
  delimiter, the header switch, dragged column widths and the horizontal scroll. They come back
  from session restore, Open recent, a saved session or the command line; a table whose first
  line changed starts with a fresh layout. **Reopen with encoding → Auto-detect (forget)** goes
  back to detecting. Up to 200 files are remembered in `state.txt`.
- **Archives open**: a `.zip`, `.tar`, `.tar.gz` / `.tgz`, `.tar.zst`, `.tar.xz` or `.tar.bz2`
  lists its files in a picker (name, size, date; type to filter, arrows and Enter to open), and
  the file picked is unpacked into a temporary read-only copy like a `.gz`, titled
  `bundle.zip › app.log`. A compressed file inside the archive is unpacked as well, an archive
  with a single file skips the picker, and sessions reopen the same file of the archive. A
  `.tgz` used to open as one unpacked `.tar`; it now lists its files.
- **`.xz` and `.bz2`** files open directly (pure-Rust decoders; several streams back to back,
  as `xz` and `bzip2` write them, are read as one). Zip members compressed with Deflate64,
  bzip2, LZMA or xz can be read too.
- **Saving compressed**: when the name of a Save lines…, Export lines…, Save selection as…,
  table, diff or value export ends in `.gz`, `.zst`, `.xz` or `.bz2`, the file is compressed on
  the way out, with the same progress and Cancel, and the notice gives the compressed size.
  Split file… has *Compress the parts* (`app.part001.log.gz`, …). On the command line every
  `-o OUT` with such a name is compressed, and `split` takes `--gz`, `--zst`, `--xz`, `--bz2`.
- **Free space is checked first**: before a compressed file or an archive member is unpacked
  (its size estimated from the gzip or zstd header, the archive's listing, or 12× the packed
  size) and before a save writes its copy, BigText compares the size with the free space on
  that drive and asks *Continue* / *Choose folder…* / *Cancel* instead of failing halfway with
  "disk full". **Help → Unpacked copies folder…** puts unpacked copies (and other temporary
  files) on another drive; the setting is kept, and leftovers in both folders are cleaned up.
- **File → Properties…** (Ctrl+I) shows the size, how the file is read (mapped or in chunks),
  the encoding, whether and why it is read-only, where an unpacked copy came from and when the
  file changed, and fills in from one background pass: the exact line count, LF / CRLF / CR
  counts, the longest line, NUL bytes and bytes that are not UTF-8 (each with Go to), whether
  it ends with a line break, and the first and last time. The SHA-256 is computed on request,
  with a Copy button. `bigtext-cli stats` prints the new figures too.
- **Recovery journal for unsaved edits**: a couple of seconds after a pause in editing (or
  every 30 s of typing) a modified document's piece list and the bytes typed into it are
  journaled next to the settings — a few KB for a thousand edits to a 50 GB file, written on a
  worker. After a crash or a power cut the next start lists the documents with Restore (once
  the file's size and time show it unchanged), Save text as… and Discard. Each running BigText
  holds a lock so another one's journals are left alone; journals go when the edits are saved,
  undone or discarded and on a clean exit. File → Keep a recovery journal of unsaved edits
  turns it off.
- **Delete these** and **Keep only these** in the filter panel change the open document instead
  of writing a copy — drop every DEBUG line, or keep only the errors, a level-bar filter
  included. Up to 50,000 runs of lines are one undoable edit; beyond that the document is
  rewritten on disk (temp file, atomic swap, optional `.bak`) like Replace All. They are off
  while the filter shows lines around matches, a column or a time range.
- **Text operations on files of any size**: UPPERCASE, lowercase, trimming trailing white
  space, tabs ↔ spaces and Format / Minify JSON no longer stop at 64 MB. A larger document or
  selection streams through them — whole lines at a time, each piece checked to survive its
  encoding — into a new file that replaces the document on disk, after asking, with progress,
  Cancel and an optional `.bak`. The JSON formatter now works a piece at a time, and the
  command line runs the same code: `bigtext-cli transform --op upper|lower|trim|tabs|untabs`
  and `bigtext-cli format FILE --json pretty|minify`.
- **Edit → Text decodes and encodes**: Base64 (standard or URL-safe, padded or not), URL
  `%xx` (`+` as a space in `a=b&c=d` forms), hex (spaces, `:` and `0x` allowed), HTML entities
  (numeric and the common named ones) and JSON string escapes (surrogate pairs included), on the
  selection or, with nothing selected, the word at the caret. Decoding a JWT shows its header and
  payload pretty-printed; bytes that are not text (as a hex dump) and characters the document's
  encoding lacks open in a result window with Copy and Open in a new tab instead of being put in.
- **Column blocks from the keyboard**: Shift+Alt+arrows (Home, End, PageUp, PageDown;
  Ctrl+Shift+Alt+Home/End to the first and last row) make and grow a column block from the
  caret, as Alt+drag does. **Edit → Column editor…** fills the block's column with a number
  sequence (first number, step, at least N digits, hexadecimal) or the same text on every row
  — on the block's rows as one undo step, or on every line from there to the end of a file of
  any size, streamed into a new file that replaces it (optional `.bak`).
- **Sorting without a size limit**: Sort lines (A → Z, Z → A, by number) and Remove duplicate
  lines on a whole document over 64 MB now sort it through temporary runs of 64 MB and a k-way
  merge (two levels past 256 runs) and replace it on disk, after asking, with an optional
  `.bak`. **Edit → Text → Count duplicate lines…** opens each line with how often it occurs,
  most frequent first, as a new table, for files of any size. On the command line:
  `bigtext-cli sort [-r] [-n] [-i] [-u] FILE` and `bigtext-cli uniq [-c] FILE`.

### Tabs

- **Keyboard-only moving around**: **Ctrl+1 … Ctrl+8** go to that tab and **Ctrl+9** to the last,
  **Ctrl+PageDown / Ctrl+PageUp** step through the tabs in bar order, and **F4 / Shift+F4** go to
  the next / previous entry of the list under the text — Find All (with "Match 3 of 41"), the
  filter's matches or Find in files — around the ends. All can be rebound.
- **Ctrl+Tab** shows the tabs in most-recently-used order: hold Ctrl, press Tab (Shift+Tab back)
  to step, release Ctrl to switch, so a quick Ctrl+Tab goes back to the previous tab.
- **Pinned tabs** (right-click a tab → Pin tab, or File → Pin / unpin tab) stay first, have no
  close button and are kept by **Close other tabs** and **Close tabs to the right** (also in the
  tab's right-click menu, which can copy the file's path too). Tabs with unsaved changes are
  never closed by these. Pinned tabs are restored as pinned.
- **Drag a tab** to move it.
- **File → Sessions**: save the open files with their positions, bookmarks, pins and filters,
  and the highlights, under a name ("Incident 2026-10-28"), and open them again later in one
  click. Sessions are small text files next to BigText's settings.
- **Portable mode** (Help → Portable mode…): with a `BigText-data` folder next to `bigtext.exe`,
  the settings, recent files and sessions are kept there, so BigText runs from a USB stick with
  its settings. The button creates the folder and moves the settings and sessions in.
- **Help → Export settings… / Import settings…**: highlights, key bindings, saved searches,
  theme, font, language and view options in one file, to take to another computer (no file
  names or tabs). Importing adds highlights and saved searches and replaces the rest.
- **Edit → Copy file:line** (Ctrl+Shift+C) copies `C:\logs\app.log:1234` for the caret's line, to
  send to a colleague: `bigtext C:\logs\app.log:1234` opens it right there.

### Desktop

- **Files open in the running window**: a second `bigtext app.log:120` (Explorer's Open with, a
  grep result, a script) hands its files, lines, search and follow flag to the BigText already
  running, which opens them as tabs and comes to the front, so sessions, Copy file:line and
  the settings stay in one place. The running window listens on a loopback port named, with a
  random token, in a lock file next to the settings; `--new-window` opts out, and standard
  input always opens its own window.
- **Show in folder**, **Open terminal here** and **Open with the default app** in the File
  menu and a tab's right-click menu: the file selected in Explorer (Finder; the folder in a
  Linux file manager), a terminal in its folder, or the program the system opens it with —
  for an unpacked copy, the compressed file or archive it came from. The notice after Save
  lines, an export or a split gets a Show in folder link, and Open on an exported `.xlsx` opens
  the spreadsheet app instead of BigText.
- **Edit → Paste from history…** (Ctrl+Shift+V) lists the last 30 texts copied in BigText —
  their first line and how many lines — to copy and paste again with ↑ ↓ and Enter (copied
  only, in a read-only document). Texts over 1 MB are not kept, and they stay out of the
  settings file unless *Keep across restarts* is ticked.
- **Edit → Copy as ▸ Markdown / HTML**: the selection (up to 4 MB) as a fenced code block —
  with the language tag (` ```log `, ` ```json `…) and a `file:line` caption, the fence longer
  than any backticks inside — or as HTML in the theme's syntax colours, put on the clipboard
  as HTML with the plain text beside it, so it keeps its colours when pasted into mail, wikis
  and documents (plain text where the system clipboard takes no HTML).

### Interface

- **Wrap at a column, ruler**: **View → Wrap at ▸** the window width, 80, 120, 160 or any column
  (4 and up), so wrapped rows stay put when a panel or the split view changes the width; a column
  wider than the pane scrolls sideways. **View → Ruler at column** draws a faint guide line.
  Wrapped rows get a dim mark in the gutter, apart from the ↪ of a huge line's 64 KB pieces. Both
  are kept with the settings; Ctrl+D and the benchmarks now wrap exactly as the view does.
- **Full screen, zen mode, line numbers**: **View → Full screen** (F11) and **View → Zen mode**
  (Ctrl+Shift+F11), which hides the menu, tab, level and status bars for the text alone; the menu
  bar floats in while the pointer is at the top edge, and Esc (with nothing selected) or the same
  key leaves. **View → Line numbers** hides the gutter of the text and table views (kept with the
  settings). Zen mode and full screen are not kept across starts.
- **Screen reader support (AccessKit)**: menus, dialogs, the search bar, result lists and the
  command palette are exposed to screen readers, and the text view is a multi-line text field
  whose rows on screen are text runs, with the caret, the selection and "Ln N, Col M"; its
  scrollbar reports its position, and table headers their column names. A file opened, a save
  or another task finished, a Find All's match count and "No matches" are announced through a
  polite live region. Confirmation dialogs put the keyboard on Cancel. Nothing is built until an
  assistive technology asks.
- **High-contrast and colour-blind-safe themes**: View → Theme ▸ Dark, Light, High contrast dark
  or High contrast light (pure black or white, 1.5 px outlines, an opaque selection, a bright
  focus colour), and **Colour-blind-safe colours** (Okabe-Ito) for syntax and log levels (ERROR
  vermillion, WARN yellow, INFO blue, so they differ in lightness too), highlight marks, merged
  logs, scrollbar marks, search and bracket fills, diff colours, the histogram and the status
  bar. With high contrast, painted colours move away from the background and fills are stronger.
  **View → Interface scale ▸ 100–200 %** enlarges menus and dialogs while the text keeps its own
  size. All three are kept with the settings and exported with them; View → Dark theme still
  flips between dark and light, and every theme is in the command palette.
- **The status bar is clickable**: Ln/Col opens Go to line, the offset Go to byte offset, the
  encoding a Reopen with encoding list (with Auto-detect), LF / CRLF a menu of the line ending to
  save with (shown as `CRLF → LF` while a conversion is set), READ-ONLY turns it off (not for a
  merged log), and the file path, when shown, copies itself. Right-click the bar, or click **…**
  at its end, to choose the fields: byte offset, selection size, time since the previous line,
  the merged log's files (otherwise "3 files" with the colours on hover), file access, indexing
  time and the file path. The choice is kept and exported with the settings; file access and
  indexing time are now off by default.

### Command line

- **`bigtext-cli csv FILE …`** runs the table view's column tools in scripts: `cut COLS` and
  `drop COLS`, `sort --by COL [--desc]` (files up to 1 GB, as in the app), `where COND...`
  (`col=v`, `col!=v`, `col~v`, `col>n`, `col<n`, or in words `col eq|ne|has|gt|lt v`, `col empty`,
  for cmd.exe), `stats COL` (also `--json`) and `group COL [--sum COL]`; columns by header name or
  1-based number (a wrong name lists the columns), the dialect detected as the app does, with
  `--delimiter`, `--no-header`, `--skip` and `--quote`.
- **`--json`** on `filter`, `levels`, `grep`, `count`, `stats`, `replace` and `saved` prints one
  JSON record per line — `{file, line, offset, text, context}` with exact line numbers for kept
  lines — and errors as `{"error": …}` with exit code 2.
- **`bigtext-cli replace [-i] [-w] [-E] PATTERN REPLACEMENT FILE`** streams Replace All (`$1`,
  `${name}` with `-E`) to stdout or `-o OUT`, or `--in-place [--bak]` swaps the file atomically,
  keeping its encoding and line breaks; exit code 1 when nothing matched.
- **Saved searches on the command line**: `bigtext-cli saved` lists the searches saved in the app,
  and `filter`, `count` and `grep --saved NAME` run one, from the app's settings or an exported
  settings file (`--settings FILE`, so a team can keep its searches in a repository).
- **Many files at once**: `filter`, `count` and `levels` take several files, `*.log` patterns
  (expanded by BigText, since Windows shells do not) and `-r DIR --names '*.log;*.gz'`, put the
  file name before each output line (count: each file's count and a total), or write one
  `name.filtered.ext` per input with `--out-dir DIR`; the exit code is 2 if a file failed, else 0
  if any matched. **`bigtext-cli grep PATTERN FILES... | -r DIR`** is Find in files without a
  window (`file:line:text`). Every command now reads `.gz`, `.zst`, `.xz` and `.bz2` inputs,
  unpacking them on the way.
- `bigtext-cli head -n N` and `tail -n N` read only that end of the file (tail scans backwards),
  and `bigtext-cli slice FILE --lines A-B | --bytes A-B | --from TIME --to TIME` cuts out a part
  — bytes widened to whole lines, times found by binary search in a time-ordered log, a `--to`
  without a date taken on `--from`'s day — with `--header` to put line 1 first (CSV samples).
  On the console the text is decoded to UTF-8; `-o` writes it as it is, with its byte order
  mark. **File → Export lines…** has a *Between times* mode.
- **Script commands without a window**, in the new console program **`bigtext-cli`** (also
  `bigtext --filter …`): `filter` (grep-like, `-v -i -w -E`, to a file in the original
  encoding with `-o` or to the console), `levels ERROR,WARN`, `count`, `split --size 100MB` /
  `--lines N`, `stats` (size, lines, encoding, line endings, first and last time), `merge` (logs
  in time order) and `convert --to json|jsonl|md|xlsx|csv`. Exit codes: 0 done, 1 nothing
  matched, 2 error. They stream like the editor, so they work on files of any size.
  `bigtext-cli.exe` comes with the Windows zip and installer, since `bigtext.exe` is a windowed
  program that consoles do not wait for.

### Packages

- **Linux**: a `.deb` package (`bigtext`, `bigtext-cli`, a menu entry and the icon) and an
  **AppImage**; the tarball now has `bigtext.desktop` and the icon too. The window identifies
  itself as `bigtext`, so desktops show its icon.
- **macOS**: `BigText.app` (zipped, for the Applications folder) next to the plain binaries.
- **Homebrew**: a cask (the app) and a formula (built from source, Linux and macOS) ready for a
  tap; see `packaging/README.md`.
- Releases carry `SHA256SUMS.txt`.

## 0.3.0 — 2026-10-28

### Logs

- **Filter view** (Ctrl+Shift+F, or **Filter** in the search bar): only the lines with a match,
  or with **!** only the lines without one, like `grep` over the whole file, in a list under
  the text. Click a line to jump to it. **Save lines…** writes every kept line to a new file;
  **Copy lines** copies them (up to 100 MB). Find All results have the same two buttons.
- **Highlights** (View → Highlights…, or **Mark** in the search bar): patterns painted in their
  own colours in every document, kept across sessions.
- **Scrollbar marks** for Find All matches, filter lines, bookmarks and the differences from
  File → Compare.
- **Go to time** (Ctrl+Shift+T): the first log line at or after `14:32:05` or
  `2024-05-01 14:32:05`, found with a binary search that reads a few hundred KB even in a 50 GB
  log. ISO 8601, `DD.MM.YYYY`, `MM/DD/YYYY`, Apache, syslog and bare times are recognised.
  A selection over timestamped lines shows the time between them (**Δt**) in the status bar.
- **Compressed files**: `.gz` and `.zst` (also several members or frames back to back) are
  unpacked into a temporary read-only copy, with progress and Cancel.

### Search and editing

- Other occurrences of a selected word are highlighted.
- **Search history**: the ▾ button next to the find field, or Up/Down inside it.
- Regular-expression errors are shown in full under the search field, with a `^` under the
  problem (before, only "error parsing pattern 0" was shown).
- **Column (block) selection** with Alt+drag: copy it line by line; typing, Backspace, Delete
  and Tab change every row at once (one undo step).
- **Edit → Text** on the selection (or a whole document up to 64 MB): sort lines (A→Z, Z→A,
  by number), reverse, remove duplicate lines, UPPER / lower case, trim trailing whitespace,
  tabs ↔ spaces, and JSON pretty-print / minify that keeps key order and numbers as written.

### Files

- **File → Export lines…** writes a line range to a new file, **Save selection as…** the
  selection, and **Split file…** cuts the document into `name.part001.ext`, … of a given size
  or number of lines, always at line breaks.
- **File → Save with encoding**: UTF-8 (with or without BOM), UTF-16 LE/BE, Windows-1251/1252
  or ISO-8859-1; characters the target cannot represent are counted in the message.

### CSV tables

- Right-click a column header: **sort** rows ascending or descending (numbers numerically,
  text ignoring case; files up to 1 GB), **Statistics…** (rows, empty, distinct values,
  sum / mean / min / max, the most frequent values), **Filter rows by this column**,
  **Rename…**, **Move left/right**, and **Export** columns to a new CSV. Files up to 64 MB
  change in one undo step; larger files are rewritten on disk with an optional `.bak`.

### Interface

- **Command palette** (Ctrl+Shift+P): run any command by typing part of its name.
- **Help → Keyboard shortcuts**: every command with its key; click one and press new keys to
  change it.
- **View → Font…**: any installed monospaced font or font file, with a preview.
- **View → Language**: English, Russian or Uzbek.
- The status bar shows the lines, characters and bytes of the selection.
- Background tasks (exports, splitting, statistics) show their progress with Cancel in the
  status bar and a notice with an **Open** link when they finish.

### Command line

- `bigtext app.log:120` (also `FILE:LINE:COLUMN`) opens at a line; `-n/--line N`,
  `--find TEXT`, `--regex RE`, `-f/--follow`, and `-` reads standard input
  (`journalctl -f | bigtext -`). `bigtext --help` lists them.

### Build

- The winget job of the release workflow skips itself until the package is in winget-pkgs,
  instead of failing the run.

## 0.2.0 — 2026-10-27

- **Updates from inside the app**: a daily check against GitHub releases (Help → Check for
  updates…), a dialog with the release notes, **Skip this version**, and an install that
  replaces the portable `bigtext.exe` or runs the installer silently, then restarts.
- **CSV and TSV as a table** (Ctrl+T): detected delimiter, pinned header, resizable columns,
  numbers aligned right; only the visible rows are read.
- **Delete CSV columns** with their values from every row (one undo step up to 64 MB,
  rewritten on disk above that).
- `bigtext.exe` no longer needs the Visual C++ runtime, and an error dialog explains when the
  window cannot open (OpenGL 2.0 is needed).
- `cargo install bigtext`; releases are published to crates.io.

## 0.1.1 — 2026-10-24

- The BigText icon in the executable, the window, the installer and the Explorer context menu.

## 0.1.0 — 2026-10-24

First release: a text editor for files of 1–50+ GB that never loads a whole file into memory.
Instant opening and go to line with a background line index, plain-text and linear-time regex
search (2.4 GB/s), Replace All streamed to disk for large jobs, piece-table editing with
undo/redo, crash-safe atomic saving, encoding and line-ending detection, a hex view, follow
mode, syntax highlighting, bookmarks, split view, a streaming file comparison, session
restore, and Windows, Linux and macOS builds.
