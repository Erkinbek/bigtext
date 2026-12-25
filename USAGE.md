# Using BigText

The command line, the `bigtext-cli` commands for scripts and the keyboard shortcuts. Every
feature is described in [FEATURES.md](FEATURES.md).

## Command line

```
bigtext [OPTIONS] [FILE[:LINE] ...]

  FILE:LINE        open FILE at line LINE (FILE:LINE:COLUMN, as compilers and grep -n
                   print it, works too)
  FOLDER           show FOLDER's files in the side bar
  user@host:/path  a file on a server, read over ssh with your keys (with -f: its
                   last megabyte, then what is added); also ssh://user@host:port/path
  https://URL      a file on the web, read in parts as they are shown (downloaded
                   whole when the server cannot send parts)
  s3://bucket/key  an S3 object, read the same way and signed with the AWS keys of
                   the environment or ~/.aws (AWS_PROFILE); a public object without
                   them; AWS_ENDPOINT_URL for MinIO and other S3-compatible stores
  -                read standard input, following it as it grows
                   (e.g.  journalctl -f | bigtext -)
  -n, --line N     go to line N in the last file
  --find TEXT      search for TEXT (from the start, or from --line)
  --regex RE       search for a regular expression
  -f, --follow     follow the files as they grow and are rotated, like tail -F
  --hex            open the files in the hex view
  --new-window     open a window of its own (files otherwise open in the
                   BigText already running)
  -h, --help       show this help
  -V, --version    print the version
```

## Commands for scripts

For scripts, **`bigtext-cli`** (in every download; `bigtext --filter …` works too, with the two
dashes: a bare name is a file for `bigtext`) runs the same streaming code without a window:

```
bigtext-cli filter [-v] [-i] [-w] [-E] PATTERN FILE [-o OUT]   lines with (-v: without) a match
bigtext-cli levels ERROR,WARN FILE [-o OUT]                    lines of these log levels
bigtext-cli count [-v] [-i] [-w] [-E] PATTERN FILE             number of matching lines
bigtext-cli extract [-E] [-g N] [--count] PATTERN FILE          only the matched texts (or counts)
bigtext-cli split (--size 100MB | --lines N) FILE [--out-dir DIR] [--csv] [--repeat-header]
                                                                parts; a CSV between records
bigtext-cli grep [-i] [-w] [-E] PATTERN FILES... | -r DIR      find in files (file:line:text)
bigtext-cli head [-n N] FILE / tail [-n N] FILE                the first / last N lines
bigtext-cli replace [-E] PATTERN REPLACEMENT FILE [-o OUT | --in-place [--bak]]   Replace All, streamed
bigtext-cli saved / filter --saved NAME [--settings FILE]     searches saved in the app
bigtext-cli slice FILE --lines A-B | --bytes A-B | --from T --to T [--with-header]   a part, by binary search
bigtext-cli diff A B [-w] [-i] [-t] [--mask RE] [-U N] [-q]    a unified diff
bigtext-cli diff-bytes A B [-l] [--max N]                      byte by byte, like cmp (-l: the places as CSV)
bigtext-cli only-in A B [-t] [--mask RE]                       lines of A nowhere in B
bigtext-cli diff-table A B --on COL                            tables compared by key
bigtext-cli sort [-r] [-n] [-i] [-u] FILE / uniq [-c] FILE     any size, through temp runs
bigtext-cli transform --op upper|lower|trim|tabs FILE          text operations, streamed
bigtext-cli format FILE [--style pretty|minify]                JSON formatting, streamed
bigtext-cli stats FILE...                                      size, lines, encoding, first/last time
bigtext-cli merge FILE FILE... [-o OUT]                        logs merged by time
bigtext-cli convert FILE --to json|jsonl|md|xlsx|csv [-o OUT]  tables (JSON Lines, logfmt, web and syslog logs → CSV)
bigtext-cli query FILE -q '.status >= 500 and .method = POST'   lines that meet a field query (JSON, logfmt, web, syslog)
bigtext-cli report FILE [--urls | --minutes | --slow] [--top N]  web log: top URLs, 5xx per minute, slowest
bigtext-cli redact FILE [-o OUT] [--ips] [--pattern RE]...    secrets and e-mails hidden, to share it
bigtext-cli sqldump FILE [tables | extract TABLE[,TABLE] | rows TABLE | split] [-o OUT] [--out-dir DIR] [--format csv|jsonl]  SQL dump tables, a table's rows as CSV / JSON Lines
bigtext-cli parquet FILE [--json]                              a Parquet / Arrow file's columns, statistics, row groups
bigtext-cli parquet FILE --rows|--jsonl [--columns A,B] [--head N] [-o OUT]  its rows as CSV / JSON Lines
bigtext-cli validate FILE [--as csv|json|jsonl] [--numeric 3,5]  malformed CSV / TSV rows, JSON
bigtext-cli csv FILE cut|drop COLS | sort --by COL | where COND... | stats COL | group COL
bigtext-cli values FIELD FILE [-o OUT]                         a JSON Lines / logfmt field's values
bigtext-cli gaps FILE [--min 30s]                              time gaps, with line numbers
bigtext-cli patterns FILE [--top N] [--rare] [-o OUT]          message templates with counts
bigtext-cli compare-logs BEFORE AFTER [--top N]                 before / after a deploy, as Markdown
bigtext-cli traces FILE [--sort slowest|errors|spans|start] [--top N]  distributed traces (OTLP, Jaeger, Zipkin JSON) as CSV
bigtext-cli traces FILE TRACE_ID                                one trace as a text waterfall
bigtext-cli case CASE add FILE:LINE [--lines N] [--note TEXT]   a line into an investigation case
bigtext-cli case CASE [show | check [--relocate] | report [-o OUT]]  its files and lines, are they in place
bigtext-cli ask FILE QUESTION... [--plan] [--json]            the AI assistant (AI → AI settings)
```

`bigtext-cli --help` lists every command; `bigtext-cli COMMAND --help` (or `-h`) prints only that
command's part.
`--json` gives one JSON record per line on filter, levels, grep, count, stats, replace and saved
(`{file, line, offset, text}`, errors as `{"error": …}`).
`filter`, `count` and `levels` take several files, `*.log` patterns (expanded on Windows too) and
`-r DIR --names '*.log;*.gz'`, printing `file:` before each line (count: per file and a total),
or `--out-dir DIR` for one output per input. Compressed inputs are unpacked on the way.
If `app.filtered.log` already exists, the next output uses `app.filtered-2.log`, then
`app.filtered-3.log` and so on. For `sqldump FILE split`, use an empty output directory.
An existing part stops the split and BigText removes only the parts created by that run.
For `replace`, choose either `-o OUT` or `--in-place`. Giving both is an error.

`ask` uses the provider set up in the app (or `--provider ID --model M --url URL`, the key from
the provider's environment variable such as `ANTHROPIC_API_KEY`, or the keychain; `--workspace ID`
or `ANTHROPIC_WORKSPACE_ID` for an Anthropic organization key not scoped to a workspace): the model plans
BigText's steps, which run on your computer, and gets only the file's profile and the steps'
short results. It prints each step on stderr and the answer on stdout, never changes the file,
and `--plan` prints the first step planned without running it.
`filter` and `count` take more patterns: `-e PAT` (each must match, or one of them with `--any`)
and `--not PAT`. `filter` and `levels` take `-A N` / `-B N` / `-C N` (lines after / before / around each match),
`--entries` (whole log entries) and `-n` (line numbers, `12:` a match and `13-` context), with
`--` between groups like grep, and `--from TIME` / `--to TIME` (only the lines between two
times).
`parquet` reads Parquet files, Arrow IPC files (Feather v2) and Arrow IPC streams (`.arrows`):
without `--rows` it prints the footer's information (`--json` for the same as JSON); `--rows`
writes CSV (nested values as text), `--jsonl` JSON Lines (nested values as JSON), `--columns`
only those top-level columns in that order, `--head N` the first N rows. A damaged file, an
unknown column or a build without the `parquet` feature is exit code 2 with a message.
`case CASE add` creates the case file when it is missing (`--title TEXT` names it) and adds `N`
lines from `LINE` on; `check` reads only each file's start and the evidence's bytes, and
`--relocate` moves the lines it finds again to where they are now and saves the case.

### Exit codes

| Code | Meaning | Commands |
| --- | --- | --- |
| 0 | Done: something was found, or the files are the same | all |
| 1 | Nothing was found | `filter`, `grep`, `count`, `levels`, `extract`, `jsonl` / `query`, `values`, `gaps`, `traces` (no spans, or no such trace), `report` (no requests), `csv … where`, `head`, `tail`, `slice`, `replace`, `saved`, `sqldump tables` and `sqldump split` (no tables), `sqldump rows` (no rows), `split` (an empty file) |
| 1 | The files differ, or the check found problems | `diff`, `diff-bytes`, `only-in` (lines only in A), `jsondiff`, `diff-table`, `validate`, `case check` (a line not in place or not checked) |
| 2 | An error: a wrong option, a file that cannot be read or written; with several files, any of them; for `ask`, the provider's error | all |

The commands that write a converted or reordered file (`convert`, `sort`, `uniq`, `transform`,
`format`, `derive`, `pivot`, `join`, `merge`, `redact`, `patterns`, `compare-logs`, `stats`, `csv … cut`, `drop`,
`sort`, `stats` and `group`, `sqldump extract`) exit with 0 even when the result is empty.

### What scripts can rely on

From 1.0 until 2.0, these do not change; an option that gets a better name keeps its old name
working until 2.0:

- the command names, their options and what each option means;
- the exit codes above;
- CSV headers and the order of their columns, and the fields of JSON records;
- that a file written with `-o` keeps the input's encoding and line breaks.

These can change in any release: text written for people (the output of `stats`, `report`,
`merge`, `gaps`, `jsondiff` and `validate`, and the `file:` in front of each line when several
files are searched), help and error messages (errors from the system come in its language), and
speed. Until 1.0 the list above can still change, as it did in 0.15.

## Environment variables

| Variable | Effect |
| --- | --- |
| `BIGTEXT_INDEX_THREADS` | Threads that count a large local file's lines (1 to 64; default: the cores, at most 8). `1` reads with one thread, which can be faster on a spinning disk Windows does not report as one. |
| `BIGTEXT_SEARCH_THREADS` | Threads for Find All, filters and the `bigtext-cli` searches of a local file over 64 MB (1 to 16; default: the cores, at most 4). `1` searches with one thread and less memory. |

Network and removable drives (and, on Linux, spinning disks) always use one thread.

## Long menus

When a menu is too tall for the window, move the pointer over it and scroll with the wheel
or trackpad, or use the scrollbar. In a submenu, scrolling leaves the parent menu in place.
Press Tab to move the focus through the commands and Enter to choose one. In a long Markdown
outline, scroll to a heading and click it to jump to that section.

## Keyboard shortcuts

| Shortcut | Action |
|---|---|
| Ctrl+O / Ctrl+N | Open / new |
| Ctrl+Shift+O / Ctrl+Shift+E | Open a folder in the side bar / show or hide the side bar |
| Ctrl+Shift+U | Open a remote file (SSH) or a URL |
| Ctrl+P | Go to file in the open folder (`name:42` opens at line 42) |
| Ctrl+R | Go to symbol: the functions and classes of a code file |
| Ctrl+S / Ctrl+Shift+S | Save / save as |
| Ctrl+W | Close tab |
| Ctrl+1 … Ctrl+8, Ctrl+9 | Tab 1 … 8, the last tab |
| Ctrl+PageDown / Ctrl+PageUp | Next / previous tab in the bar |
| F4 / Shift+F4 | Next / previous entry of the list under the text (Find All, filter, Find in files) |
| Ctrl+Tab / Ctrl+Shift+Tab | Tabs in most-recently-used order (hold Ctrl, release to switch) |
| Ctrl+F / Ctrl+H | Find / replace (Enter = next, Shift+Enter = previous, Esc = close) |
| F3 / Shift+F3 | Find next / previous |
| Ctrl+Shift+F | Filter: show only the lines with a match |
| Ctrl+Alt+F | Find in files |
| F8 / Shift+F8 | Next / previous error line (or line of the levels shown) |
| Ctrl+Shift+H | Time histogram |
| Ctrl+Shift+I | Follow the id at the caret (or the selected text) |
| Ctrl+Shift+V | Paste from the history of copied texts |
| Ctrl+I | File properties (lines, line breaks, longest line, SHA-256) |
| Ctrl+Shift+L | Log fields of the caret's line |
| Ctrl+] | Go to the matching bracket or tag |
| Ctrl+Shift+J | JSON structure |
| Ctrl+Shift+M / Ctrl+Alt+M | Markdown preview / source and preview side by side |
| Ctrl+Shift+C | Copy file:line |
| Ctrl+Shift+P | Command palette |
| Ctrl+K | Ask BigText: the AI assistant (set up in AI → AI settings…) |
| Alt+Left / Alt+Right | Back to where the caret jumped from / forward again (also the mouse's side buttons) |
| Ctrl+G / Ctrl+Shift+G | Go to line / go to byte offset (decimal or `0x` hex; also `50%`, `+100` / `-100` from the caret, `$-100` from the end) |
| Ctrl+Shift+T | Go to time (first log line at or after a timestamp) |
| Ctrl+Alt+T | Go to this time in all tabs |
| Ctrl+Shift+R | Run a command on the selection |
| Ctrl+Shift+{ / Ctrl+Shift+} | Fold / unfold the object, array or element at the caret |
| Ctrl+Z / Ctrl+Y (Ctrl+Shift+Z) | Undo / redo, also past a save |
| Ctrl+X / Ctrl+C / Ctrl+V | Cut / copy / paste |
| Ctrl+A | Select all |
| Ctrl+D | Select the word, then add its next occurrence as another cursor |
| Alt+F3 | Select every occurrence of the selection (or of the word at the caret), a cursor at each |
| Ctrl+Alt+↑ / Ctrl+Alt+↓ | Add a cursor on the line above / below, in the same column |
| Alt+Shift+I | Split the selection into lines, a cursor at the end of each |
| Ctrl+click, Alt+click | Add a cursor (Ctrl+drag: add a selection; Esc: back to one cursor) |
| Ctrl+Shift+D / Ctrl+Shift+K | Duplicate line (or selection) / delete line |
| Ctrl+/ | Toggle comment on the selected lines (or the caret's) |
| Ctrl+←/→, Ctrl+Backspace/Delete | Word movement / delete word |
| Home / End, Ctrl+Home / Ctrl+End | Line start (smart) / end, document start / end |
| Ctrl+wheel, Ctrl+= / Ctrl+- / Ctrl+0 | Zoom |
| Alt+Z | Toggle word wrap |
| Ctrl+F2 / F2 / Shift+F2 | Toggle / next / previous bookmark |
| Ctrl+Shift+F2 | Note on this line (bookmarks it; Edit → Bookmarks… lists them) |
| Ctrl+Alt+F2 | Add the line (or the selected lines) to the investigation case |
| Ctrl+\\ | Split view |
| Double / triple click | Select word / line |
| Alt+drag, Shift+Alt+arrows | Column (block) selection |
| Right click | Menu for the text, a line number, a table cell or a row number |
| F12 | Performance overlay (frame time, private memory, index size) |

View → View mode → Hex view (File → Open in another way → Open in hex view… opens a file in it; there Shift+arrows or a drag
select bytes and Ctrl+C copies them as hex), View → Follow file → Follow (tail), View → Syntax highlighting,
View → Marks → Right-to-left text in reading order, File → Open recent,
File → Comparison → Compare with…, File → Reopen with encoding, File → Save options → Line endings on save,
File → Save options → Keep backup (.bak) on save, Edit → Read-only, Help → About.
