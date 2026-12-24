#!/usr/bin/env python3
"""Builds the BigText website in docs/ (served by GitHub Pages).

    python scripts/build-site.py [--shots target/shots] [--no-images]

Writes docs/index.html (English) and docs/<lang>/ for the other seven languages (ru and uz
here, zh, es, pt, de and tr in site_<lang>.py), the guides (site_guides.py), sitemap.xml and
404.html. Unless
--no-images is given it also converts the app screenshots (made with
`bigtext --screenshots target/shots testdata/random-lines-10g.txt`) to WebP and draws the
logo, favicons, the social preview image and the app icons in assets/ (bigtext.ico for the
exe and installer, icon-256.png for the window). Needs Pillow; fonts from Windows if available.
"""

import argparse
import html
import json
import os
import re
import sys
from pathlib import Path

# Importing the guides would leave a __pycache__ folder in scripts/.
sys.dont_write_bytecode = True
from site_guides import GUIDES, LABELS as GUIDE_LABELS  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / "docs"
BASE = "https://erkinbek.github.io/bigtext/"
REPO = "https://github.com/Erkinbek/bigtext"
RELEASES = REPO + "/releases/latest"
VERSION = "0.27.2"
# When the demo animation (docs/img/demo.mp4) was last recorded.
DEMO_DATE = "2026-11-12"


def last_release_date():
    """Date of the newest numbered CHANGELOG heading: the site's text changes with releases."""
    text = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    m = re.search(r"^## \d+\.\d+\.\d+ — (\d{4}-\d{2}-\d{2})$", text, re.M)
    if not m:
        sys.exit("CHANGELOG.md has no '## X.Y.Z — YYYY-MM-DD' heading")
    return m.group(1)


# sitemap lastmod and dateModified: a fixed date here stayed at 2026-10-24 for weeks of changes.
UPDATED = last_release_date()
LANGS = ["en", "ru", "uz"]
LOCALE = {"en": "en_US", "ru": "ru_RU", "uz": "uz_UZ"}
LANG_NAME = {"en": "English", "ru": "Русский", "uz": "O'zbekcha"}
SHOTS = ["hero", "search", "compare", "hex", "json"]
# Also written as PNG to docs/img/appstream/ for the AppStream metainfo's screenshots.
APPSTREAM_SHOTS = ["hero", "search", "json", "compare"]

# Logo: four "text lines" on a rounded square, on a 512 grid (shared by the SVG and PNGs).
LOGO_BG = "#0f172a"
LOGO_LINES = [(96, 118, 300, "#2dd4bf"), (96, 206, 416, "#e2e8f0"), (96, 294, 352, "#f59e0b"), (96, 382, 256, "#e2e8f0")]
# Pixel-snapped variants for small icon sizes (menus, title bars): x0 and (y0, y1, x1) per
# line, end-exclusive. 16 and 20 px keep three lines so each stays 2 px tall.
LOGO_HINTED = {
    16: (3, [(3, 5, 10), (7, 9, 13), (11, 13, 11)]),
    20: (4, [(4, 6, 12), (9, 11, 16), (14, 16, 13)]),
    24: (5, [(3, 6, 14), (8, 11, 20), (13, 16, 17), (18, 21, 12)]),
    32: (6, [(5, 8, 19), (11, 14, 26), (17, 20, 22), (23, 26, 16)]),
}
ICON_SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]


def url(lang):
    return BASE if lang == "en" else f"{BASE}{lang}/"


# --- Text ----------------------------------------------------------------------------------

T = {
    "en": {
        "title": "BigText — Free Editor for Huge Text and Log Files (1–50+ GB)",
        "description": "Open, search and edit 1 GB, 10 GB or 50 GB text and log files without loading them into "
        "memory. A free, open-source alternative to EmEditor and UltraEdit for Windows, Linux and macOS.",
        "og_title": "BigText — open 50 GB text files without waiting",
        "skip": "Skip to content",
        "nav": ["Features", "Performance", "Download", "FAQ"],
        "h1": "Open 50 GB text files without waiting",
        "sub": "Free and open source, for Windows, Linux and macOS. No waiting for the file to load, whatever its size.",
        "lead": "BigText is an editor for log files, CSV exports, database dumps and any other file that is "
        "too big for ordinary editors, and a free alternative to EmEditor and UltraEdit. It never loads the "
        "whole file into memory: a 10 GB log opens in milliseconds and uses about 100 MB of RAM.",
        "cta": "Download free",
        "cta2": "Source on GitHub",
        "note": "Windows · Linux · macOS · MIT license · Written in Rust",
        "demo_alt": "BigText opens a 50 GB log file at once, jumps to its end and its middle, searches it with a "
                    "regular expression while the matches come in, and follows a growing log.",
        "stats": [
            ("24 ms", "to draw the first screen of a 50 GB file"),
            ("> 4 GB/s", "full-text search speed"),
            ("108 MB", "of RAM with a 50 GB file open"),
            ("< 3 ms", "UI frame time while indexing"),
        ],
        "audience_h2": "Who it is for",
        "audience": [
            ("DevOps / SRE", "Find the cause of an outage in gigabytes of logs, without uploading them."),
            ("DBA", "Extract one table from a huge SQL dump without restoring the database."),
            ("Data analysts", "Explore a 40 GB CSV without importing it into RAM."),
            ("SOC / DFIR", "Inspect evidence files locally and share only sanitized findings."),
        ],
        "features_h2": "Everything you need for giant files",
        "features_intro": "Made for logs, CSV and SQL dumps, JSON exports and any text file that makes other editors hang.",
        "features": [
            ("Opens files of any size", "Only the visible part is read: through memory-mapped windows on Windows, in blocks read on demand on Linux and macOS. Background work streams the rest, and network drives (on Linux and macOS NFS, SMB and sshfs mounts) and, on Windows, USB sticks are read in cached blocks by a background loader, so a slow drive does not block the window."),
            ("Instant go to line", "A sparse line index (8 bytes per 64 KB) is built in the background at 4–5 GB/s. "
             "Go to line and the scrollbar work immediately, even before indexing finishes."),
            ("Fast search and regex", "Plain text at over 4 GB/s and linear-time regular expressions with case, whole-word "
             "and multiline options. Find All lists up to a million results; F3 works right away. A counter next to the find field shows how many matches the file has and which one you are on. The matched text or the lines with a match can be copied, saved or opened in a new tab."),
            ("Replace across gigabytes", "Replace with $1 and named groups. Up to 50,000 changes are one undoable edit; "
             "bigger jobs stream to a new file: 22 million replacements in a 10 GB file used at most 63 MB of RAM."),
            ("Real editing", "Type, cut, copy, paste, undo and redo, duplicate or delete lines, auto-indent — on top of a piece table, so edits never rewrite the file until you save. View → Toolbars → Toolbar adds icon buttons for the common commands, and right-click menus in the text, on the line numbers and in the table have the commands for what you clicked."),
            ("Crash-safe saving", "Saving writes a temporary file, flushes it to disk and atomically replaces the "
             "original. A crash or power cut never leaves a half-written file. Optional .bak backups."),
            ("Encodings and hex view", "UTF-8, UTF-16 LE/BE, GBK, GB18030, Big5, Windows-1251, Windows-1252 and ISO-8859-1 are detected "
             "automatically; LF, CRLF and CR line endings are kept or converted. Binary files open in a hex view. File → Open in another way → Open in hex view… opens any file in it; select bytes and copy them as hex."),
            ("Tools for logs", "Follow mode (like tail -f) for growing logs, syntax highlighting for logs, JSON, XML, "
             "CSV, SQL and INI, bookmarks and a split view of one file. A bookmark can carry a note, and Edit → Bookmarks… lists them and saves them as Markdown."),
            ("Compare huge files", "A streaming line diff of two multi-gigabyte files: 1 GB against 1 GB in 0.6 s using "
             "about 2 MB of memory. Click a difference to jump to it."),
            ("Filter and highlight", "Show only the lines that match, or only those that don't, like grep over the whole file, and save them to a new file. Paint patterns such as ERROR in their own colours and see on the scrollbar where the matches cluster."),
            ("Jump to a time", "Type 14:32:05 and land on the first log line at that time: a binary search reads a few hundred kilobytes of a 50 GB log. Select lines to see the time between them."),
            ("Compressed logs and pipes", "Open .gz and .zst files directly, pipe a command into BigText (journalctl -f | bigtext -), or open app.log:120 at a line from the command line."),
            ("CSV tables", "CSV and TSV files open as a table that scrolls as fast as text. Sort by a column, get column statistics, filter by a column, and rename, move, export or delete columns. A record whose quoted fields hold line breaks is one row. Edit a cell in place with Enter or a double click, and move from cell to cell with the arrow keys. A toolbar over the table switches the delimiter with one click: comma, semicolon, tab, pipe or a character of your own."),
            ("Text tools", "Sort, de-duplicate and reverse lines, change case, trim whitespace, pretty-print or minify JSON, and edit many lines at once with an Alt+drag column selection."),
            ("Your way", "A command palette (Ctrl+Shift+P), shortcuts you can change, any monospaced font, and an interface in English, Russian, Uzbek, Simplified or Traditional Chinese, Spanish, Portuguese, German or Turkish. Arabic and Hebrew lines read right to left, with Arabic letters joined."),
            ("Log analysis", "A level bar with ERROR, WARN, INFO and DEBUG filters and F8 to the next error, a time histogram, log fields, message patterns, top values, time gaps, and the lines around each match or with the same request id. Search → Compare logs (before / after)… sets two logs, or two time ranges of one, side by side: new and vanished message patterns, error rates and request times."),
            ("Logs side by side in time", "Merge several logs by timestamp into one coloured view, or line up the open logs and scroll them together by time, with a clock skew you can set. Following survives log rotation."),
            ("Investigation cases", "File → Investigation case… collects the lines of an incident from several logs, on this computer or on servers, each with a note, in one .bigtext-case file to keep or hand on; Ctrl+Alt+F2 adds the caret's line. The case keeps where each line is, its time and a short excerpt, never the files. Check tells which files grew, changed or were replaced, Find moved lines finds lines that moved, and the case saves as a Markdown report sorted by time. bigtext-cli case does the same in scripts."),
            ("Trace waterfall", "Search → Trace waterfall… lists the traces of an OpenTelemetry (OTLP JSON), Jaeger or Zipkin export, or of JSON log lines with trace ids and durations, slowest first, and shows one as a waterfall: each span under its parent with a bar for when it ran, errors in red. No tracing server needed: a 400 MB export with a million spans is listed in under a second. A click goes to the span's line, and the log can be filtered to the trace. bigtext-cli traces does the same in scripts."),
            ("JSON and XML", "A structure panel, the JSON path of the caret in the status bar, folding, JSON Lines as a table, a strict check that points at the error, conversion between JSON, JSON Lines and logfmt, and a structural diff."),
            ("Tables that calculate", "Group by with sums, pivot tables, a join of two files by a key, computed columns, column charts, frozen and hidden columns, row checks, and export to JSON, Markdown or Excel."),
            ("Compare your way", "Side by side or as a unified diff, next and previous difference, ignore white space, case or timestamps, lines found in only one file, CSV compared by key, and patches applied. File → Comparison → Compare two texts… compares two pasted texts too, with no files saved first. File → Comparison → Compare binary files… compares two files byte by byte, side by side in the hex view, with the differing bytes marked."),
            ("Archives and big edits", "Files inside zip and tar archives, .xz and .bz2 files shown while they unpack, saving straight to .gz or .zst, multiple cursors, a column editor, and sort, de-duplicate or run any command on a file of any size."),
            ("Find in files and scripts", "Search a whole folder with file:line results, and use bigtext-cli for count, head, tail, slice, replace, CSV tools and JSON output in scripts. Sessions, portable mode, and a second launch opens in the running window."),
            ("Comfortable for everyone", "High-contrast and colour-blind-safe themes, interface scaling, screen reader support, zen mode, a column ruler above the text, wrapping at a column with a guide line, a clickable status bar, settings remembered for each file, and a window that opens where you closed it."),
            ("Also a comfortable code editor", "Syntax colours for Python, JavaScript, TypeScript, Java, C#, C/C++, Go, Rust, PHP, shell scripts, YAML and more, in One Dark, Monokai, GitHub or Solarized; a folder side bar as in Sublime Text; Ctrl+P to find a file, Ctrl+R for the functions and classes of a file, Ctrl+/ to comment lines out, and brackets that close themselves. Multiple cursors as in Sublime Text: Ctrl+D, Alt+F3, Ctrl+Alt+↑/↓ and Ctrl+click. Markdown files open rendered, or side by side with their source, and export to HTML. Only the rows on screen are coloured, so a huge file stays just as fast."),
            ("Logs on servers", "Open user@server:/var/log/app.log over SSH with your keys, an https:// file, or an s3:// object with your AWS keys (MinIO and other S3-compatible stores too) without downloading it: only what is on screen comes over, and over SSH searches run on the server. Or follow a log's last megabytes like tail -F."),
            ("Web server logs", "nginx and Apache access logs, AWS load balancer and IIS logs, and syslog open as a table with a column per field. The web log report gives the top URLs, the 5xx errors per minute and the slowest requests from one pass: a 1 GB log in under 2 seconds. A log in a format of your own opens the same way: File → Convert data → Log formats… takes a regular expression with a named group per column."),
            ("Container and service logs", "Pick a Docker or Podman container, a Kubernetes pod or a systemd service from a list, on this computer or on a server over SSH, and open its log: the last lines or minutes, followed as it grows. A pod's restarts are shown, and its run before the last restart, where a crash's error is, opens too."),
            ("Alerts on new lines", "Give a followed log a few patterns, such as ERROR or a regular expression: each new line that matches is counted on the tab and announced with a system notification and a sound, at most one every ten seconds. On Windows a click on the notification goes to the line. Smart alerts warn of more than N errors in M minutes, a message pattern the log has not had before, or a slow request, and can be muted."),
            ("SQL dump tables", "The tables of a mysqldump, pg_dump or SQLite dump with their rows and sizes: a 1 GB dump is listed in about a second. Save one table as a file that restores on its own, or split the dump into a file per table that restores the whole database in the order of the names. A table's rows can be previewed, opened as a table, or saved as CSV or JSON Lines."),
            ("Parquet and Arrow", "A .parquet file or an Arrow IPC file (Feather v2) opens as a read-only table of its rows, without Python. File → Parquet / Arrow file info… shows the columns with their types, nulls and min / max from the footer, the row groups and the metadata; the columns you check open on their own, or the whole file as JSON Lines. Only the columns asked for are read, a row group at a time, so 10 million rows take about 33 MB of memory. bigtext-cli parquet does the same in scripts."),
            ("Share safely", "File → Export → Share safely… hides tokens (GitHub, AWS, Slack, Stripe and Google keys even with no name in front), passwords, API keys, cookies, secrets in URLs and e-mail addresses (and on request IP addresses or your own patterns) in a selection or a whole file before you paste it into an issue. Each value becomes a label such as <email-3f9a2c>, and a preview shows exactly what will be written. The rules find common secrets, not every one, so look before you share. bigtext-cli redact does the same in scripts."),
            ("One query for every log", "Switch the search bar to {} and the filter view keeps only the lines that match a query, such as .status >= 500 and .method = POST on an nginx log. Field queries read JSON Lines, logfmt and the columns of web server and syslog logs, with or, not, parentheses, in (a, b) and times such as .time >= 10:00. bigtext-cli query does the same in scripts."),
            ("Ask BigText (optional AI)", "Press Ctrl+K and ask in your own words, such as “find all errors” or “when did the timeouts start?”. The AI never reads the file: it turns the request into BigText's own steps (the level filter, Find All with a regular expression it writes, field queries, the time histogram, table conditions), which run on your computer, and it gets back only counts and a few lines, so a 50 GB file costs as little as a small one. Answers link to their lines, and a change to the file waits for your Apply. The AI button in the find bar writes a pattern from a description or from example lines. Off until you choose a provider: a cloud API (Anthropic, OpenAI, Gemini, Mistral, DeepSeek, OpenRouter and others) or a model on your own computer with Ollama, LM Studio or llama.cpp. bigtext-cli ask does the same in scripts."),
        ],
        "gallery_h2": "Screenshots",
        "gallery": {
            "search": "Regex Find All over a 10 GB log: 166 matches in 4 s (2.5 GB/s).",
            "compare": "Comparing two 48 MB logs: differences found in 0.04 s, click one to jump to it.",
            "hex": "Hex view in the middle of a 10 GB file, at offset 0x140000000.",
            "json": "Light theme with JSON highlighting, a split view and bookmarks.",
        },
        "how_h2": "How BigText stays fast",
        "how_intro": "Ordinary editors read the entire file before they show anything. BigText reads only what is on "
        "screen and does everything else on background threads, so the window answers in under 3 ms.",
        "how": [
            ("Memory-mapped windows", "The file is mapped in 256 MB windows and only the bytes you look at are touched. Search, indexing and saving use separate streaming reads. On Linux and macOS the screen reads 64 KB blocks instead, so a file truncated while open cannot crash the program."),
            ("Sparse line index", "One 8-byte checkpoint per 64 KB: 8 MB of index for a 50 GB file. Line positions "
             "between checkpoints are counted on demand with SIMD."),
            ("Piece table", "Edits are stored as small pieces over the original file, so inserting a line into a 50 GB "
             "file costs a few bytes, and undo is instant."),
            ("Atomic save", "A temporary file next to the original, fsync, then an atomic replace (ReplaceFileW on "
             "Windows keeps attributes and permissions)."),
        ],
        "perf_h2": "Measured performance",
        "perf_intro": "Results of the built-in benchmarks of BigText 0.14.0 on 1 GB, 10 GB and 50 GB test files on "
        "Windows 11, with the files in the OS cache. The method and the raw reports are in BENCHMARKS.md.",
        "perf_cols": ("Task", "Result"),
        "perf": [
            ("Open → first screen of text (1–50 GB)", "drawn in 22–26 ms, on screen in about 0.1 s"),
            ("Jump to a line in a 50 GB file", "under 2 ms"),
            ("Build the line index", "4.4–5.3 GB/s (50 GB in about 10 s)"),
            ("Plain-text search", "4.4–5.0 GB/s"),
            ("Regex search", "4.0–4.6 GB/s with a literal part"),
            ("Replace All in a 10 GB file", "47–63 MB peak memory; the time is set by the drive"),
            ("Memory with a 50 GB file open", "108 MB"),
            ("Start → first frame", "139–157 ms"),
        ],
        "dl_h2": "Download BigText",
        "dl_intro": "Free for personal and commercial use. No account, no telemetry, one executable.",
        "dl": [
            ("Windows 10 / 11", "Installer with “Open with” and Explorer context-menu integration, or a portable build. "
             "The programs are not signed: if SmartScreen asks, choose More info → Run anyway.",
             [("Installer (.exe)", "bigtext-setup-windows-x64.exe"), ("Portable (.zip)", "bigtext-windows-x64.zip")]),
            ("Linux x64", "An AppImage that runs on most distributions, a .deb package for Debian and Ubuntu, an .rpm for Fedora, RHEL 10 and openSUSE Tumbleweed, or a portable .tar.gz.",
             [("AppImage", "bigtext-linux-x64.AppImage"), (".deb", "bigtext-linux-x64.deb"), (".rpm", "bigtext-linux-x64.rpm"), (".tar.gz", "bigtext-linux-x64.tar.gz")]),
            ("macOS", "BigText.app for Apple Silicon and Intel. It is not notarized by Apple: on first launch open System "
             "Settings → Privacy & Security and click Open Anyway (or run xattr -dr com.apple.quarantine /Applications/BigText.app).",
             [("Apple Silicon", "bigtext-macos-arm64.app.zip"), ("Intel", "bigtext-macos-x64.app.zip")]),
        ],
        "dl_all": "All releases and release notes",
        "dl_pm": "Install with a package manager",
        "dl_pm_scoop": "Windows, with Scoop:",
        "dl_pm_brew": "macOS and Linux, with Homebrew: the command-line build, or the app with --cask:",
        "dl_pm_aur": "Arch Linux, from the AUR with yay or another AUR helper:",
        "dl_source": "Install with Cargo",
        "dl_source_text": "Install Rust from rustup.rs, then run:",
        "dl_source_text2": "Or build it from source:",
        "faq_h2": "Frequently asked questions",
        "faq": [
            ("How do I open a 50 GB text file?",
             "Install BigText and open the file with File → Open, by dragging it onto the window, or with right-click → "
             "“Open with BigText”. The first screen is drawn in about 25 ms whatever the size and is on screen within about 0.1 s (file in the OS cache); scrolling and go to line "
             "work while the line index is built in the background."),
            ("Is BigText an alternative to EmEditor or UltraEdit?",
             "For large files, yes. Like them, BigText opens multi-gigabyte files without loading them into memory and "
             "searches, edits and saves them; unlike them, it is free and open source. "
             "It has no macros or plug-ins: its effort goes into huge files, logs and tables."),
            ("Does BigText load the whole file into memory?",
             "No. It reads only the part on screen and streams everything else in the background. With a 50 GB file "
             "open it uses about 108 MB of RAM, most of which is the user interface itself."),
            ("Can I edit and save very large files?",
             "Yes. Edits are kept in a piece table over the original file, so typing is instant at any size. Saving "
             "streams the result to a temporary file and replaces the original atomically, so the original is never "
             "damaged if something goes wrong."),
            ("How fast is search in huge files?",
             "Plain text is searched at 4.4–5.0 GB/s and typical regular expressions at 4.0–4.6 GB/s, so a 10 GB log takes "
             "about 2–3 seconds. F3 finds the next match immediately, without waiting for a full search."),
            ("Can it follow a growing log file like tail -f?",
             "Yes. View → Follow file → Follow keeps the view at the end of the file and indexes new lines as they arrive. BigText "
             "also notices when a file changes on disk and offers to reload it."),
            ("Can it open a file that is one huge line, like minified JSON?",
             "Yes. Lines longer than 64 KB are shown as soft-broken rows, so even a single 2 GB line scrolls smoothly."),
            ("Which encodings and line endings are supported?",
             "UTF-8, UTF-16 LE/BE (with or without BOM), GBK, GB18030, Big5, Windows-1251, Windows-1252 and ISO-8859-1, detected "
             "automatically and switchable with File → Reopen with encoding. LF, CRLF, CR and mixed line endings are "
             "detected and can be converted on save."),
            ("Is BigText free, and which systems does it run on?",
             "BigText is free and open source under the MIT license. Windows 10 and 11 is the main, fully tested "
             "platform; Linux and macOS (Apple Silicon and Intel) builds are made and tested by CI on every change."),
        ],
        "privacy": "Privacy",
        "privacy_items": [
            "Update check: only when you ask for it (Help → Check for updates…), or once a day if you agreed to "
            "automatic checks when BigText first started. The request goes to GitHub's API and carries BigText's "
            "version; nothing about you or your files.",
            "Remote files: BigText connects only to the server or address you type.",
            "AI assistant: off, and sends nothing, until you choose a provider (AI → AI settings…). Then a request goes to that provider with a short profile of the open file and the short results of the steps BigText runs on your computer, never the whole file. Lines for a cloud provider pass through Share safely's redaction first, one question sends at most 16 KB of file text, and BigText shows what it will send before the first request. With a model on your own computer nothing leaves it. Keys stay in the system keychain, not in the settings.",
            "No telemetry, usage statistics or crash reports.",
        ],
        "made_by": "Made by",
        "license": "MIT license",
        "lang_label": "Language",
        "nf_title": "Page not found",
        "nf_text": "This page does not exist.",
        "nf_home": "Go to the BigText home page",
    },
    "ru": {
        "title": "BigText — бесплатный редактор огромных текстовых и лог-файлов (1–50+ ГБ)",
        "description": "Открывайте, ищите и редактируйте текстовые и лог-файлы на 1, 10 и 50 ГБ, не загружая их в память. "
        "Бесплатная альтернатива EmEditor и UltraEdit с открытым кодом для Windows, Linux и macOS.",
        "og_title": "BigText — открывайте файлы на 50 ГБ без ожидания",
        "skip": "Перейти к содержимому",
        "nav": ["Возможности", "Скорость", "Скачать", "Вопросы"],
        "h1": "Открывайте текстовые файлы на 50 ГБ без ожидания",
        "sub": "Бесплатно и с открытым кодом, для Windows, Linux и macOS. Не нужно ждать, пока файл загрузится, какого бы размера он ни был.",
        "lead": "BigText — редактор для лог-файлов, выгрузок CSV, дампов баз данных и любых файлов, которые "
        "слишком велики для обычных редакторов, и бесплатная альтернатива EmEditor и UltraEdit. Он никогда не "
        "загружает файл в память целиком: лог на 10 ГБ открывается за миллисекунды и занимает около 100 МБ ОЗУ.",
        "cta": "Скачать бесплатно",
        "cta2": "Исходный код на GitHub",
        "note": "Windows · Linux · macOS · Лицензия MIT · Написан на Rust",
        "demo_alt": "BigText сразу открывает лог-файл на 50 ГБ, переходит в его конец и середину, ищет по "
                    "регулярному выражению, пока приходят совпадения, и следит за растущим логом.",
        "stats": [
            ("24 мс", "до отрисовки первого экрана файла на 50 ГБ"),
            ("> 4 ГБ/с", "скорость полнотекстового поиска"),
            ("108 МБ", "ОЗУ с открытым файлом на 50 ГБ"),
            ("< 3 мс", "время кадра интерфейса во время индексации"),
        ],
        "audience_h2": "Для кого",
        "audience": [
            ("DevOps / SRE", "Найдите причину сбоя в гигабайтах логов, никуда их не загружая."),
            ("Администраторы БД", "Извлеките одну таблицу из огромного SQL-дампа, не восстанавливая базу."),
            ("Аналитики данных", "Изучите CSV на 40 ГБ, не загружая его в память."),
            ("SOC / DFIR", "Изучайте файлы-улики локально и делитесь только очищенными выводами."),
        ],
        "features_h2": "Всё для работы с гигантскими файлами",
        "features_intro": "Для логов, дампов CSV и SQL, выгрузок JSON и любых текстовых файлов, на которых другие редакторы зависают.",
        "features": [
            ("Файлы любого размера", "Читается только видимая часть: в Windows — через окна отображения файла в память, в Linux и macOS — блоками по запросу. Фоновые задачи читают остальное потоком, а сетевые диски (в Linux и macOS — точки монтирования NFS, SMB и sshfs) и, в Windows, USB-флешки читаются кэшированными блоками фоновым загрузчиком, поэтому медленный диск не блокирует окно."),
            ("Мгновенный переход к строке", "Разреженный индекс строк (8 байт на 64 КБ) строится в фоне со скоростью "
             "4–5 ГБ/с. Переход к строке и полоса прокрутки работают сразу, ещё до конца индексации."),
            ("Быстрый поиск и регулярные выражения", "Обычный текст — больше 4 ГБ/с, регулярные выражения за линейное время, "
             "учёт регистра, целые слова, многострочный режим. «Найти все» выводит до миллиона результатов, F3 "
             "работает сразу. Счётчик рядом с полем поиска показывает, сколько совпадений в файле и какое из них текущее. Найденный текст или строки с совпадениями можно скопировать, сохранить или открыть в новой вкладке."),
            ("Замена в гигабайтах", "Замена с $1 и именованными группами. До 50 000 замен — одна отменяемая правка; "
             "большие задачи пишутся в новый файл потоком: 22 млн замен в файле на 10 ГБ — не больше 63 МБ ОЗУ."),
            ("Полноценное редактирование", "Ввод, вырезание, копирование, вставка, отмена и повтор, дублирование и удаление строк, автоотступ — поверх таблицы фрагментов, так что файл не переписывается до сохранения. Вид → Панели инструментов → Панель инструментов добавляет кнопки со значками для частых команд, а контекстные меню в тексте, на номерах строк и в таблице дают команды для того, по чему вы щёлкнули."),
            ("Безопасное сохранение", "Сохранение пишет временный файл, сбрасывает его на диск и атомарно заменяет "
             "оригинал. Сбой или отключение питания не оставят полузаписанный файл. Резервная копия .bak по желанию."),
            ("Кодировки и hex-режим", "UTF-8, UTF-16 LE/BE, GBK, GB18030, Big5, Windows-1251, Windows-1252 и ISO-8859-1 определяются "
             "автоматически; концы строк LF, CRLF и CR сохраняются или конвертируются. Двоичные файлы — в hex-режиме. Файл → Открыть особым образом → Открыть в шестнадцатеричном виде… открывает в нём любой файл; байты можно выделить и скопировать в hex."),
            ("Инструменты для логов", "Режим слежения (как tail -f) за растущими логами, подсветка логов, JSON, XML, "
             "CSV, SQL и INI, закладки и разделённый вид одного файла. К закладке можно добавить заметку, а Правка → Закладки… показывает их списком и сохраняет в Markdown."),
            ("Сравнение огромных файлов", "Потоковое построчное сравнение двух многогигабайтных файлов: 1 ГБ с 1 ГБ "
             "за 0,6 с и около 2 МБ памяти. Щелчок по отличию переходит к нему."),
            ("Фильтр и подсветка", "Показывайте только строки с совпадениями или, наоборот, без них, как grep по всему файлу, и сохраняйте их в новый файл. Подсвечивайте шаблоны вроде ERROR своими цветами и смотрите на полосе прокрутки, где скапливаются совпадения."),
            ("Переход ко времени", "Введите 14:32:05 и окажетесь на первой строке лога с этим временем: двоичный поиск читает несколько сотен килобайт из лога на 50 ГБ. Выделите строки, чтобы увидеть время между ними."),
            ("Сжатые логи и конвейеры", "Открывайте файлы .gz и .zst напрямую, передавайте BigText вывод команды (journalctl -f | bigtext -) или открывайте app.log:120 сразу на нужной строке из командной строки."),
            ("Таблицы CSV", "CSV и TSV открываются таблицей, которая прокручивается так же быстро, как текст. Сортировка по столбцу, статистика столбца, фильтр по столбцу, переименование, перемещение, экспорт и удаление столбцов. Запись, в кавычках которой есть переводы строк, — одна строка таблицы. Ячейку можно править прямо в таблице по Enter или двойному щелчку, а стрелки переходят от ячейки к ячейке. Панель над таблицей переключает разделитель одним щелчком: запятая, точка с запятой, табуляция, вертикальная черта или свой символ."),
            ("Инструменты для текста", "Сортировка, удаление повторов и разворот строк, смена регистра, удаление пробелов, форматирование и сжатие JSON, правка многих строк сразу выделением столбцом (Alt+перетаскивание)."),
            ("Как вам удобно", "Палитра команд (Ctrl+Shift+P), настраиваемые сочетания клавиш, любой моноширинный шрифт и интерфейс на английском, русском, узбекском, упрощённом или традиционном китайском, испанском, португальском, немецком или турецком. Строки на арабском и иврите читаются справа налево, арабские буквы соединены."),
            ("Анализ логов", "Панель уровней с фильтрами ERROR, WARN, INFO и DEBUG и F8 к следующей ошибке, гистограмма по времени, поля логов, шаблоны сообщений, частые значения, разрывы во времени, а также строки вокруг каждого совпадения или с тем же id запроса. Поиск → Сравнить логи (до / после)… ставит рядом два лога или два отрезка времени одного: новые и исчезнувшие шаблоны сообщений, доли ошибок и время запросов."),
            ("Логи бок о бок во времени", "Объединяйте несколько логов по времени в один цветной вид или выравнивайте открытые логи и прокручивайте их вместе по времени с настраиваемым сдвигом часов. Слежение переживает ротацию логов."),
            ("Дела расследования", "Файл → Дело расследования… собирает строки инцидента из нескольких логов, на этом компьютере или на серверах, с заметкой к каждой, в один файл .bigtext-case, который можно сохранить или передать; Ctrl+Alt+F2 добавляет строку с курсором. Дело хранит, где каждая строка, её время и короткий фрагмент, но не сами файлы. «Проверить» показывает, какие файлы выросли, изменились или были заменены, «Найти сдвинутые строки» находит сдвинувшиеся строки, а дело сохраняется как отчёт Markdown, упорядоченный по времени. bigtext-cli case делает то же в скриптах."),
            ("Водопад трассировки", "Поиск → Водопад трассировки… перечисляет трассы экспорта OpenTelemetry (OTLP JSON), Jaeger или Zipkin либо строк JSON-лога с id трассы и длительностями, самые медленные первыми, и показывает выбранную как водопад: каждый спан под родительским, с полосой его времени, ошибки красным. Сервер трассировки не нужен: экспорт на 400 МБ с миллионом спанов перечисляется быстрее чем за секунду. Щелчок ведёт к строке спана, а лог можно отфильтровать по трассе. bigtext-cli traces делает то же в скриптах."),
            ("JSON и XML", "Панель структуры, JSON-путь курсора в строке состояния, сворачивание, JSON Lines в виде таблицы, строгая проверка с указанием места ошибки, преобразование между JSON, JSON Lines и logfmt и структурное сравнение."),
            ("Таблицы с расчётами", "Группировка с суммами, сводные таблицы, объединение двух файлов по ключу, вычисляемые столбцы, диаграммы по столбцам, закреплённые и скрытые столбцы, проверка строк и экспорт в JSON, Markdown или Excel."),
            ("Сравнение как вам нужно", "Бок о бок или в виде unified diff, следующее и предыдущее отличие, без учёта пробелов, регистра или меток времени, строки только из одного файла, сравнение CSV по ключу и применение патчей. Файл → Сравнение → Сравнить два текста… сравнивает и два вставленных текста, без сохранения в файлы. Файл → Сравнение → Сравнить двоичные файлы… сравнивает два файла байт за байтом, бок о бок в шестнадцатеричном виде, с отмеченными различающимися байтами."),
            ("Архивы и большие правки", "Файлы внутри архивов zip и tar, файлы .xz и .bz2, видимые ещё во время распаковки, сохранение сразу в .gz или .zst, несколько курсоров, редактор столбцов, сортировка, удаление повторов и любая команда над файлом любого размера."),
            ("Поиск в файлах и скрипты", "Поиск по всей папке с результатами file:line и bigtext-cli для count, head, tail, slice, replace, работы с CSV и вывода JSON в скриптах. Сеансы, портативный режим, а повторный запуск открывает файл в уже запущенном окне."),
            ("Удобно каждому", "Высококонтрастные темы и темы для людей с нарушением цветового зрения, масштаб интерфейса, поддержка экранного диктора, режим дзен, линейка столбцов над текстом, перенос по столбцу с направляющей, кликабельная строка состояния, настройки, запоминаемые для каждого файла, и окно, которое открывается там, где его закрыли."),
            ("И удобный редактор кода", "Подсветка Python, JavaScript, TypeScript, Java, C#, C/C++, Go, Rust, PHP, shell-скриптов, YAML и других языков в цветах One Dark, Monokai, GitHub или Solarized; боковая панель папки, как в Sublime Text; Ctrl+P для поиска файла, Ctrl+R для функций и классов файла, Ctrl+/ для комментирования строк и автозакрытие скобок. Несколько курсоров, как в Sublime Text: Ctrl+D, Alt+F3, Ctrl+Alt+↑/↓ и Ctrl+щелчок. Файлы Markdown открываются в готовом виде или рядом с исходником и экспортируются в HTML. Раскрашиваются только строки на экране, поэтому огромный файл остаётся таким же быстрым."),
            ("Логи на серверах", "Открывайте user@server:/var/log/app.log по SSH с вашими ключами, файл по https:// или объект s3:// с вашими ключами AWS (MinIO и другие S3-совместимые хранилища тоже), не скачивая его: передаётся только то, что на экране, а по SSH поиск выполняется на сервере. Или следите за последними мегабайтами лога, как tail -F."),
            ("Логи веб-серверов", "Логи доступа nginx и Apache, логи балансировщиков AWS и IIS, а также syslog открываются таблицей со столбцом на каждое поле. Отчёт по веб-логу за один проход даёт топ URL, ошибки 5xx по минутам и самые медленные запросы: лог в 1 ГБ меньше чем за 2 секунды. Лог в собственном формате открывается так же: в Файл → Преобразование данных → Форматы логов… задаётся регулярное выражение с именованной группой на каждый столбец."),
            ("Логи контейнеров и служб", "Выберите из списка контейнер Docker или Podman, под Kubernetes или службу systemd, на этом компьютере или на сервере по SSH, и откройте его лог: последние строки или минуты, с отслеживанием по мере роста. Для пода видны перезапуски, и можно открыть его запуск до последнего перезапуска — там, где ошибка падения."),
            ("Оповещения о новых строках", "Задайте отслеживаемому логу несколько шаблонов, например ERROR или регулярное выражение: каждая новая подходящая строка считается на вкладке и сопровождается системным уведомлением и звуком — не чаще раза в десять секунд. В Windows щелчок по уведомлению переходит к строке. Умные оповещения сообщают, когда ошибок больше N за M минут, когда появляется шаблон сообщения, которого в логе ещё не было, или когда запрос идёт слишком долго; их можно приглушить."),
            ("Таблицы дампа SQL", "Таблицы дампа mysqldump, pg_dump или SQLite с числом строк и размером: дамп в 1 ГБ читается примерно за секунду. Сохраните одну таблицу в файл, который восстанавливается сам по себе, или разбейте дамп на файлы по таблицам, которые в порядке имён восстанавливают всю базу. Строки таблицы можно просмотреть, открыть таблицей или сохранить в CSV или JSON Lines."),
            ("Parquet и Arrow", "Файл .parquet или файл Arrow IPC (Feather v2) открывается как таблица его строк только для чтения, без Python. Файл → Сведения о файле Parquet / Arrow… показывает столбцы с типами, числом null и min / max из футера, группы строк и метаданные; отмеченные столбцы открываются отдельно, а весь файл — как JSON Lines. Читаются только нужные столбцы, по одной группе строк, поэтому 10 миллионов строк занимают около 33 МБ памяти. bigtext-cli parquet делает то же в скриптах."),
            ("Поделиться безопасно", "Файл → Экспорт → Поделиться безопасно… скрывает токены (ключи GitHub, AWS, Slack, Stripe и Google — даже без имени перед ними), пароли, API-ключи, cookie, секреты в URL и адреса e-mail (а по желанию IP-адреса и ваши шаблоны) в выделении или во всём файле, прежде чем вы вставите его в issue. Каждое значение заменяется меткой вроде <email-3f9a2c>, а предпросмотр показывает ровно то, что будет записано. Правила находят распространённые секреты, но не все, поэтому проверьте текст перед отправкой. bigtext-cli redact делает то же в скриптах."),
            ("Один запрос для любого лога", "Переключите строку поиска в режим {}, и режим фильтра оставит только строки, подходящие под запрос, например .status >= 500 and .method = POST в логе nginx. Запросы по полям читают JSON Lines, logfmt и столбцы логов веб-серверов и syslog; есть or, not, скобки, in (a, b) и время вроде .time >= 10:00. bigtext-cli query делает то же в скриптах."),
            ("Спросите BigText (ИИ по желанию)", "Нажмите Ctrl+K и спросите своими словами, например «найди все ошибки» или «когда начались таймауты?». ИИ никогда не читает файл: он превращает запрос в собственные шаги BigText (фильтр по уровням, «Найти все» с регулярным выражением, которое он пишет, запросы по полям, гистограмму времени, условия для таблицы), они выполняются на вашем компьютере, а модель получает только числа и несколько строк, поэтому файл на 50 ГБ обходится не дороже маленького. Ответы ссылаются на свои строки, а изменение файла ждёт, пока вы нажмёте «Применить». Кнопка AI в строке поиска пишет шаблон по описанию или по строкам-примерам. Выключено, пока вы не выберете провайдера: облачный API (Anthropic, OpenAI, Gemini, Mistral, DeepSeek, OpenRouter и другие) или модель на вашем компьютере через Ollama, LM Studio или llama.cpp. bigtext-cli ask делает то же в скриптах."),
        ],
        "gallery_h2": "Скриншоты",
        "gallery": {
            "search": "«Найти все» по регулярному выражению в логе на 10 ГБ: 166 совпадений за 4 с (2,5 ГБ/с).",
            "compare": "Сравнение двух логов по 48 МБ: отличия найдены за 0,04 с, щелчок переходит к строке.",
            "hex": "Hex-режим в середине файла на 10 ГБ, смещение 0x140000000.",
            "json": "Светлая тема, подсветка JSON, разделённый вид и закладки.",
        },
        "how_h2": "Почему BigText такой быстрый",
        "how_intro": "Обычные редакторы читают весь файл, прежде чем что-то показать. BigText читает только то, что "
        "на экране, а всё остальное делает в фоновых потоках, поэтому окно отвечает быстрее чем за 3 мс.",
        "how": [
            ("Окна отображения в память", "Файл отображается окнами по 256 МБ, и читаются только байты, которые вы видите. Поиск, индексация и сохранение используют отдельное потоковое чтение. В Linux и macOS экран читает блоки по 64 КБ, поэтому файл, урезанный во время работы, не может уронить программу."),
            ("Разреженный индекс строк", "Одна 8-байтовая контрольная точка на 64 КБ: 8 МБ индекса для файла на 50 ГБ. "
             "Строки между точками считаются по запросу с помощью SIMD."),
            ("Таблица фрагментов", "Правки хранятся как небольшие фрагменты поверх исходного файла: вставка строки "
             "в файл на 50 ГБ стоит несколько байт, а отмена мгновенна."),
            ("Атомарное сохранение", "Временный файл рядом с оригиналом, fsync, затем атомарная замена (ReplaceFileW "
             "в Windows сохраняет атрибуты и права доступа)."),
        ],
        "perf_h2": "Измеренная производительность",
        "perf_intro": "Результаты встроенных бенчмарков BigText 0.14.0 на тестовых файлах 1, 10 и 50 ГБ в Windows 11, "
        "файлы в кэше ОС. Методика и исходные отчёты — в BENCHMARKS.md.",
        "perf_cols": ("Задача", "Результат"),
        "perf": [
            ("Открытие → первый экран текста (1–50 ГБ)", "отрисовка за 22–26 мс, на экране примерно через 0,1 с"),
            ("Переход к строке в файле на 50 ГБ", "меньше 2 мс"),
            ("Построение индекса строк", "4,4–5,3 ГБ/с (50 ГБ примерно за 10 с)"),
            ("Поиск обычного текста", "4,4–5,0 ГБ/с"),
            ("Поиск по регулярному выражению", "4,0–4,6 ГБ/с с литеральной частью"),
            ("«Заменить все» в файле на 10 ГБ", "пик памяти 47–63 МБ; время зависит от диска"),
            ("Память с открытым файлом на 50 ГБ", "108 МБ"),
            ("Запуск → первый кадр", "139–157 мс"),
        ],
        "dl_h2": "Скачать BigText",
        "dl_intro": "Бесплатно для личного и коммерческого использования. Без аккаунта, без телеметрии, один исполняемый файл.",
        "dl": [
            ("Windows 10 / 11", "Установщик с пунктом «Открыть с помощью» и контекстным меню Проводника или портативная версия. "
             "Программы не подписаны: если SmartScreen спросит, выберите «Подробнее» → «Выполнить в любом случае».",
             [("Установщик (.exe)", "bigtext-setup-windows-x64.exe"), ("Портативная (.zip)", "bigtext-windows-x64.zip")]),
            ("Linux x64", "AppImage для большинства дистрибутивов, пакет .deb для Debian и Ubuntu, пакет .rpm для Fedora, RHEL 10 и openSUSE Tumbleweed или портативный архив .tar.gz.",
             [("AppImage", "bigtext-linux-x64.AppImage"), (".deb", "bigtext-linux-x64.deb"), (".rpm", "bigtext-linux-x64.rpm"), (".tar.gz", "bigtext-linux-x64.tar.gz")]),
            ("macOS", "BigText.app для Apple Silicon и Intel. Приложение не нотаризовано Apple: при первом запуске откройте "
             "Системные настройки → Конфиденциальность и безопасность и нажмите «Все равно открыть» (или выполните xattr -dr com.apple.quarantine /Applications/BigText.app).",
             [("Apple Silicon", "bigtext-macos-arm64.app.zip"), ("Intel", "bigtext-macos-x64.app.zip")]),
        ],
        "dl_all": "Все релизы и примечания к ним",
        "dl_pm": "Установка через менеджер пакетов",
        "dl_pm_scoop": "Windows, через Scoop:",
        "dl_pm_brew": "macOS и Linux, через Homebrew: сборка для командной строки или приложение с --cask:",
        "dl_pm_aur": "Arch Linux, из AUR через yay или другой AUR-помощник:",
        "dl_source": "Установка через Cargo",
        "dl_source_text": "Установите Rust с rustup.rs и выполните:",
        "dl_source_text2": "Или соберите из исходников:",
        "faq_h2": "Частые вопросы",
        "faq": [
            ("Как открыть текстовый файл на 50 ГБ?",
             "Установите BigText и откройте файл через Файл → Открыть, перетащив его в окно или через правый щелчок → "
             "«Открыть в BigText». Первый экран отрисовывается примерно за 25 мс при любом размере и появляется на мониторе примерно через 0,1 с (файл в кэше ОС); прокрутка и переход к "
             "строке работают, пока индекс строится в фоне."),
            ("BigText — альтернатива EmEditor или UltraEdit?",
             "Для больших файлов — да. Как и они, BigText открывает файлы на несколько гигабайт, не загружая их в "
             "память, ищет, редактирует и сохраняет их; в отличие от них, он бесплатный и с открытым кодом. "
             "Макросов и плагинов в нём нет: он сосредоточен на огромных файлах, логах и таблицах."),
            ("BigText загружает весь файл в память?",
             "Нет. Он читает только видимую часть, а остальное читает потоком в фоне. С открытым файлом на "
             "50 ГБ он занимает около 108 МБ ОЗУ, и большая часть этого — сам интерфейс."),
            ("Можно ли редактировать и сохранять очень большие файлы?",
             "Да. Правки хранятся в таблице фрагментов поверх исходного файла, поэтому ввод мгновенный при любом размере. "
             "При сохранении результат пишется во временный файл и атомарно заменяет оригинал, так что оригинал не "
             "пострадает, если что-то пойдёт не так."),
            ("Насколько быстрый поиск в огромных файлах?",
             "Обычный текст ищется со скоростью 4,4–5,0 ГБ/с, типичные регулярные выражения — 4,0–4,6 ГБ/с, то есть лог "
             "на 10 ГБ просматривается за 2–3 секунды. F3 находит следующее совпадение сразу, без полного поиска."),
            ("Можно ли следить за растущим логом, как tail -f?",
             "Да. Вид → Слежение за файлом → Следить держит конец файла на экране и индексирует новые строки по мере появления. BigText "
             "также замечает изменения файла на диске и предлагает перезагрузить его."),
            ("Откроет ли он файл из одной огромной строки, например минифицированный JSON?",
             "Да. Строки длиннее 64 КБ показываются с мягкими переносами, поэтому даже одна строка на 2 ГБ прокручивается плавно."),
            ("Какие кодировки и концы строк поддерживаются?",
             "UTF-8, UTF-16 LE/BE (с BOM и без), GBK, GB18030, Big5, Windows-1251, Windows-1252 и ISO-8859-1 определяются автоматически и "
             "переключаются через Файл → Открыть заново в кодировке. Концы строк LF, CRLF, CR и смешанные распознаются "
             "и могут быть преобразованы при сохранении."),
            ("BigText бесплатный? На каких системах он работает?",
             "BigText бесплатный, с открытым кодом под лицензией MIT. Основная, полностью протестированная платформа — "
             "Windows 10 и 11; сборки для Linux и macOS (Apple Silicon и Intel) собираются и тестируются в CI при каждом изменении."),
        ],
        "privacy": "Конфиденциальность",
        "privacy_items": [
            "Проверка обновлений: только по вашей просьбе (Справка → Проверить обновления…) или раз в день, если вы "
            "согласились на автоматическую проверку при первом запуске. Запрос уходит в API GitHub и содержит только "
            "версию BigText — ничего о вас и ваших файлах.",
            "Удалённые файлы: BigText подключается только к серверу или адресу, который вы ввели.",
            "ИИ-помощник: выключен и ничего не отправляет, пока вы не выберете провайдера (ИИ → Настройки ИИ…). Затем запрос уходит этому провайдеру вместе с кратким описанием открытого файла и короткими результатами шагов, которые BigText выполняет на вашем компьютере, но не сам файл. Строки для облачного провайдера сначала проходят через скрытие секретов, как в «Поделиться безопасно», один вопрос отправляет не больше 16 КБ текста файла, а перед первым запросом BigText показывает, что будет отправлено. С моделью на вашем компьютере ничто его не покидает. Ключи хранятся в системном хранилище ключей, а не в настройках.",
            "Никакой телеметрии, статистики использования и отчётов о сбоях.",
        ],
        "made_by": "Автор:",
        "license": "Лицензия MIT",
        "lang_label": "Язык",
        "nf_title": "Страница не найдена",
        "nf_text": "Такой страницы нет.",
        "nf_home": "На главную BigText",
    },
    "uz": {
        "title": "BigText — ulkan matn va log fayllar uchun bepul muharrir (1–50+ GB)",
        "description": "1, 10 va 50 GB hajmdagi matn va log fayllarni xotiraga yuklamasdan oching, qidiring va tahrirlang. "
        "Windows, Linux va macOS uchun EmEditor va UltraEdit'ning bepul, ochiq kodli muqobili.",
        "og_title": "BigText — 50 GB matn fayllarini kutmasdan oching",
        "skip": "Asosiy qismga o'tish",
        "nav": ["Imkoniyatlar", "Tezlik", "Yuklab olish", "Savollar"],
        "h1": "50 GB matn fayllarini kutmasdan oching",
        "sub": "Bepul va ochiq kodli, Windows, Linux va macOS uchun. Fayl qanchalik katta bo'lmasin, uning yuklanishini kutish shart emas.",
        "lead": "BigText — log fayllar, CSV eksportlar, ma'lumotlar bazasi damplari va oddiy muharrirlar uchun juda "
        "katta bo'lgan har qanday fayl uchun muharrir, EmEditor va UltraEdit'ning bepul muqobili. U faylni hech "
        "qachon xotiraga to'liq yuklamaydi: 10 GB log millisekundlarda ochiladi va taxminan 100 MB operativ xotira "
        "ishlatadi.",
        "cta": "Bepul yuklab olish",
        "cta2": "GitHub'dagi manba kodi",
        "note": "Windows · Linux · macOS · MIT litsenziyasi · Rust tilida yozilgan",
        "demo_alt": "BigText 50 GB log faylni darhol ochadi, uning oxiri va o'rtasiga o'tadi, mosliklar kelib "
                    "turganda regex bilan qidiradi va o'sib borayotgan logni kuzatadi.",
        "stats": [
            ("24 ms", "50 GB faylning birinchi ekrani chizilguncha"),
            ("> 4 GB/s", "to'liq matnli qidiruv tezligi"),
            ("108 MB", "50 GB fayl ochiq turganda xotira"),
            ("< 3 ms", "indekslash paytida interfeys kadri"),
        ],
        "audience_h2": "Kim uchun",
        "audience": [
            ("DevOps / SRE", "Gigabaytlab loglardan nosozlik sababini ularni hech qayerga yuklamasdan toping."),
            ("Ma'lumotlar bazasi administratorlari", "Ulkan SQL dampdan bitta jadvalni bazani tiklamasdan ajratib oling."),
            ("Ma'lumot tahlilchilari", "40 GB lik CSV ni xotiraga import qilmasdan o'rganing."),
            ("SOC / DFIR", "Dalil fayllarini kompyuteringizda tekshiring va faqat tozalangan xulosalarni ulashing."),
        ],
        "features_h2": "Ulkan fayllar bilan ishlash uchun hamma narsa",
        "features_intro": "Loglar, CSV va SQL damplar, JSON eksportlar va boshqa muharrirlarni qotiradigan har qanday matn fayli uchun.",
        "features": [
            ("Istalgan hajmdagi fayllar", "Faqat ko'rinib turgan qism o'qiladi: Windows'da xotiraga akslantirilgan oynalar orqali, Linux va macOS'da kerak bo'lganda bloklab. Fon vazifalari qolganini oqim bilan o'qiydi, tarmoq disklari (Linux va macOS'da NFS, SMB va sshfs ulanmalari) va Windows'da USB fleshkalar esa fon yuklovchisi orqali keshli bloklab o'qiladi, shuning uchun sekin disk oynani to'xtatmaydi."),
            ("Satrga bir zumda o'tish", "Siyrak satr indeksi (har 64 KB ga 8 bayt) fonda 4–5 GB/s tezlikda quriladi. "
             "Satrga o'tish va aylantirish paneli indekslash tugashidan oldin ham darhol ishlaydi."),
            ("Tezkor qidiruv va regex", "Oddiy matn 4 GB/s dan tez, chiziqli vaqtli muntazam ifodalar, katta-kichik harf, "
             "butun so'z va ko'p satrli rejimlar. «Hammasini topish» milliongacha natijani ko'rsatadi, F3 darhol ishlaydi. Qidiruv maydoni yonidagi hisoblagich faylda nechta moslik borligini va hozir qaysi birida turganingizni ko'rsatadi. Topilgan matnni yoki mosligi bor satrlarni nusxalash, saqlash yoki yangi varaqda ochish mumkin."),
            ("Gigabaytlab almashtirish", "$1 va nomlangan guruhlar bilan almashtirish. 50 000 tagacha o'zgarish — bitta "
             "bekor qilinadigan tahrir; kattaroq ishlar yangi faylga oqim bilan yoziladi: 10 GB faylda 22 million "
             "almashtirish ko'pi bilan 63 MB xotira oldi."),
            ("To'laqonli tahrirlash", "Yozish, kesish, nusxalash, qo'yish, bekor qilish va qaytarish, satrni nusxalash yoki o'chirish, avtomatik chekinish — bo'laklar jadvali ustida, shuning uchun saqlamaguncha fayl qayta yozilmaydi. Ko'rinish → Asboblar panellari → Asboblar paneli ko'p ishlatiladigan buyruqlar uchun belgili tugmalar qo'shadi, matndagi, satr raqamlaridagi va jadvaldagi o'ng tugma menyulari esa bosilgan joyga oid buyruqlarni beradi."),
            ("Xavfsiz saqlash", "Saqlashda vaqtinchalik fayl yoziladi, diskka to'liq tushiriladi va asl fayl atomar "
             "almashtiriladi. Nosozlik yoki tok o'chishi chala yozilgan fayl qoldirmaydi. Ixtiyoriy .bak zaxira nusxasi."),
            ("Kodirovkalar va hex ko'rinish", "UTF-8, UTF-16 LE/BE, GBK, GB18030, Big5, Windows-1251, Windows-1252 va ISO-8859-1 avtomatik "
             "aniqlanadi; LF, CRLF va CR satr oxirlari saqlanadi yoki o'zgartiriladi. Ikkilik fayllar hex ko'rinishda ochiladi. Fayl → Boshqacha ochish → Hex ko'rinishda ochish… istalgan faylni shu ko'rinishda ochadi; baytlarni belgilab, hex qilib nusxalash mumkin."),
            ("Loglar uchun vositalar", "O'sib borayotgan loglarni kuzatish rejimi (tail -f kabi), log, JSON, XML, CSV, "
             "SQL va INI uchun rangli ko'rinish, xatcho'plar va bitta faylni ikki panelda ko'rish. Xatcho'pga izoh qo'shish mumkin, Tahrir → Xatcho'plar… esa ularni ro'yxat qilib ko'rsatadi va Markdown qilib saqlaydi."),
            ("Ulkan fayllarni taqqoslash", "Ikki ko'p gigabaytli faylni oqim bilan satrma-satr taqqoslash: 1 GB ga "
             "1 GB — 0,6 soniya va taxminan 2 MB xotira. Farqni bosib, unga o'tasiz."),
            ("Filtr va ajratish", "Faqat mosligi bor satrlarni yoki, aksincha, mosligi yo'qlarini butun fayl bo'ylab grep kabi ko'rsating va yangi faylga saqlang. ERROR kabi shablonlarni o'z rangida ajrating va mosliklar qayerda to'planganini aylantirish chizig'ida ko'ring."),
            ("Vaqtga o'tish", "14:32:05 ni yozing va logdagi shu vaqtli birinchi satrga o'tasiz: ikkilik qidiruv 50 GB logning bir necha yuz kilobaytinigina o'qiydi. Satrlarni belgilab, ular orasidagi vaqtni ko'ring."),
            ("Siqilgan loglar va konveyer", ".gz va .zst fayllarni to'g'ridan-to'g'ri oching, buyruq chiqishini BigText ga uzating (journalctl -f | bigtext -) yoki buyruq qatoridan app.log:120 ni kerakli satrda oching."),
            ("CSV jadvallar", "CSV va TSV fayllar matn kabi tez aylanadigan jadval bo'lib ochiladi. Ustun bo'yicha saralash, ustun statistikasi, ustun bo'yicha filtr, ustunlarni qayta nomlash, surish, eksport qilish va o'chirish. Qo'shtirnoq ichida satr oxiri bo'lgan yozuv jadvalda bitta qator bo'ladi. Katakni Enter yoki ikki marta bosish bilan joyida tahrirlash va strelkalar bilan katakdan katakka o'tish mumkin. Jadval ustidagi panel ajratgichni bir bosishda almashtiradi: vergul, nuqtali vergul, tabulyatsiya, vertikal chiziq yoki o'zingiz tanlagan belgi."),
            ("Matn vositalari", "Satrlarni saralash, takrorlarini olib tashlash va teskari tartiblash, harf registrini o'zgartirish, bo'shliqlarni tozalash, JSON ni formatlash va ixchamlash, Alt+sudrash bilan ustunli belgilab ko'p satrni birdaniga tahrirlash."),
            ("O'zingizga qulay", "Buyruqlar palitrasi (Ctrl+Shift+P), o'zgartiriladigan tezkor tugmalar, istalgan bir xil kenglikdagi shrift va ingliz, rus, o'zbek, soddalashtirilgan va an'anaviy xitoy, ispan, portugal, nemis yoki turk tilidagi interfeys. Arab va ivrit tilidagi satrlar o'ngdan chapga o'qiladi, arab harflari ulangan holda."),
            ("Loglarni tahlil qilish", "ERROR, WARN, INFO va DEBUG filtrli darajalar paneli va F8 bilan keyingi xatoga o'tish, vaqt gistogrammasi, log maydonlari, xabar shablonlari, eng ko'p uchraydigan qiymatlar, vaqtdagi uzilishlar, har bir moslik atrofidagi yoki bir xil so'rov id'li satrlar. Qidiruv → Loglarni taqqoslash (oldin / keyin)… ikki logni yoki bitta logning ikki vaqt oralig'ini yonma-yon qo'yadi: yangi va yo'qolgan xabar shablonlari, xatolar ulushi va so'rovlar vaqti."),
            ("Loglar vaqt bo'yicha yonma-yon", "Bir nechta logni vaqt bo'yicha bitta rangli ko'rinishga birlashtiring yoki ochiq loglarni vaqt bo'yicha tekislab, soatlar farqini sozlagan holda birga aylantiring. Kuzatish rejimi log rotatsiyasidan keyin ham davom etadi."),
            ("Tergov ishlari", "Fayl → Tergov ishi… hodisaning bir nechta logdagi (shu kompyuterdagi yoki serverlardagi) satrlarini har biriga izoh bilan bitta .bigtext-case fayliga yig'adi: uni saqlab qo'yish yoki boshqalarga berish mumkin; Ctrl+Alt+F2 kursor turgan satrni qo'shadi. Ishda har satrning joyi, vaqti va qisqa parchasi saqlanadi, fayllarning o'zi hech qachon. «Tekshirish» qaysi fayllar o'sgani, o'zgargani yoki almashtirilganini aytadi, «Ko'chgan satrlarni topish» joyi o'zgargan satrlarni topadi, ish esa vaqt bo'yicha tartiblangan Markdown hisobot bo'lib saqlanadi. bigtext-cli case skriptlarda xuddi shuni qiladi."),
            ("Treys sharsharasi", "Qidiruv → Treys sharsharasi… OpenTelemetry (OTLP JSON), Jaeger yoki Zipkin eksportidagi yoki treys id'si va davomiyligi yozilgan JSON log satrlaridagi treyslarni eng sekinidan boshlab ro'yxat qiladi va tanlanganini sharshara qilib ko'rsatadi: har span o'z ota span'i ostida, qachon ishlaganini ko'rsatuvchi chiziq bilan, xatolar qizil rangda. Treys serveri kerak emas: million span'li 400 MB eksport bir soniyaga yetmay ro'yxatlanadi. Bosish span satriga olib boradi, logni shu treys bo'yicha filtrlash mumkin. bigtext-cli traces skriptlarda xuddi shuni qiladi."),
            ("JSON va XML", "Tuzilma paneli, holat qatorida kursordagi JSON yo'li, yig'ish, jadval ko'rinishidagi JSON Lines, xato joyini ko'rsatadigan qat'iy tekshiruv, JSON, JSON Lines va logfmt orasida konvertatsiya hamda tuzilmaviy taqqoslash."),
            ("Hisoblaydigan jadvallar", "Yig'indilar bilan guruhlash, pivot jadvallar, ikki faylni kalit bo'yicha birlashtirish, hisoblanadigan ustunlar, ustun diagrammalari, qotirilgan va yashirin ustunlar, qatorlarni tekshirish hamda JSON, Markdown yoki Excel'ga eksport."),
            ("Qulay taqqoslash", "Yonma-yon yoki unified diff ko'rinishida, keyingi va oldingi farq, bo'shliqlar, harf registri yoki vaqt belgilarini hisobga olmaslik, faqat bitta faylda bor satrlar, CSV'ni kalit bo'yicha taqqoslash va patch qo'llash. Fayl → Taqqoslash → Ikki matnni taqqoslash… qo'yilgan ikki matnni ham faylga saqlamasdan taqqoslaydi. Fayl → Taqqoslash → Binar fayllarni taqqoslash… ikki faylni baytma-bayt, hex ko'rinishda yonma-yon taqqoslaydi va farqli baytlarni belgilaydi."),
            ("Arxivlar va katta tahrirlar", "zip va tar arxivlari ichidagi fayllar, ochilayotgan paytdayoq ko'rinadigan .xz va .bz2 fayllar, to'g'ridan-to'g'ri .gz yoki .zst'ga saqlash, bir nechta kursor, ustun muharriri, istalgan hajmdagi faylda saralash, takrorlarni olib tashlash yoki istalgan buyruqni bajarish."),
            ("Fayllar ichida qidiruv va skriptlar", "Butun papka bo'ylab file:line natijali qidiruv va skriptlar uchun bigtext-cli: count, head, tail, slice, replace, CSV vositalari va JSON chiqishi. Seanslar, portativ rejim, ikkinchi ishga tushirish esa faylni ochiq oynada ochadi."),
            ("Hamma uchun qulay", "Yuqori kontrastli va ranglarni ajratishda qiynaladiganlar uchun mavzular, interfeys masshtabi, ekran o'quvchi qo'llab-quvvatlashi, zen rejimi, matn ustidagi ustunlar chizg'ichi, belgilangan ustunda o'rash va chiziq, bosiladigan holat qatori, har bir fayl uchun eslab qolinadigan sozlamalar va yopilgan joyida ochiladigan oyna."),
            ("Qulay kod muharriri ham", "Python, JavaScript, TypeScript, Java, C#, C/C++, Go, Rust, PHP, shell skriptlar, YAML va boshqa tillar One Dark, Monokai, GitHub yoki Solarized ranglarida; Sublime Text'dagidek papka paneli; faylni topish uchun Ctrl+P, fayldagi funksiya va klasslar uchun Ctrl+R, satrlarni izohga aylantirish uchun Ctrl+/ va o'zi yopiladigan qavslar. Sublime Text'dagidek bir nechta kursor: Ctrl+D, Alt+F3, Ctrl+Alt+↑/↓ va Ctrl+bosish. Markdown fayllar tayyor ko'rinishda yoki manbasi bilan yonma-yon ochiladi va HTML'ga eksport qilinadi. Faqat ekrandagi satrlar bo'yaladi, shuning uchun ulkan fayl ham xuddi shunday tez qoladi."),
            ("Serverdagi loglar", "user@server:/var/log/app.log faylini kalitlaringiz bilan SSH orqali, https:// faylni yoki AWS kalitlaringiz bilan s3:// obyektni (MinIO va S3 bilan mos boshqa omborlar ham) yuklab olmasdan oching: faqat ekrandagi qism keladi, SSH orqali esa qidiruv serverning o'zida bajariladi. Yoki logning oxirgi megabaytlarini tail -F kabi kuzatib boring."),
            ("Veb-server loglari", "nginx va Apache kirish loglari, AWS load balancer va IIS loglari hamda syslog har bir maydon alohida ustunda bo'lgan jadval bo'lib ochiladi. Veb-log hisoboti bir o'tishda eng ko'p so'ralgan URL'lar, daqiqalik 5xx xatolari va eng sekin so'rovlarni beradi: 1 GB log 2 soniyadan kamroq vaqtda. O'zingizning formatingizdagi log ham shunday ochiladi: Fayl → Ma'lumotlarni o'zgartirish → Log formatlari… da har bir ustun uchun nomli guruhli muntazam ifoda beriladi."),
            ("Konteyner va xizmat loglari", "Docker yoki Podman konteynerini, Kubernetes podini yoki systemd xizmatini ro'yxatdan tanlang — shu kompyuterda yoki SSH orqali serverda — va uning logini oching: oxirgi satrlar yoki daqiqalar, o'sib borgan sari kuzatib boriladi. Podning qayta ishga tushishlari ko'rinadi, oxirgi qayta ishga tushishdan oldingi ishini ham ochish mumkin — qulash xatosi o'sha yerda bo'ladi."),
            ("Yangi satrlar haqida ogohlantirish", "Kuzatilayotgan logga bir nechta naqsh bering, masalan ERROR yoki muntazam ifoda: mos kelgan har bir yangi satr varaqda sanaladi va tizim bildirishnomasi hamda ovoz bilan xabar qilinadi, o'n soniyada ko'pi bilan bir marta. Windows'da bildirishnoma bosilsa, o'sha satrga o'tadi. Aqlli ogohlantirishlar M daqiqada N tadan ko'p xato, logda avval bo'lmagan xabar shabloni yoki sekin so'rov haqida xabar beradi; ularni vaqtincha o'chirib qo'yish mumkin."),
            ("SQL damp jadvallari", "mysqldump, pg_dump yoki SQLite dampidagi jadvallar qatorlar soni va hajmi bilan: 1 GB damp taxminan bir soniyada ro'yxatlanadi. Bitta jadvalni o'zi alohida tiklanadigan faylga saqlang yoki dampni har jadval uchun alohida fayllarga bo'ling: nomlari tartibida ular butun bazani tiklaydi. Jadval qatorlarini ko'rib chiqish, jadval sifatida ochish yoki CSV va JSON Lines qilib saqlash mumkin."),
            ("Parquet va Arrow", ".parquet fayl yoki Arrow IPC fayli (Feather v2) Python'siz, faqat o'qish uchun qatorlar jadvali bo'lib ochiladi. Fayl → Parquet / Arrow fayli haqida… ustunlarni turi, null'lar soni va fayl oxiridagi statistikadan min / max bilan, qator guruhlarini va metadata'ni ko'rsatadi; belgilangan ustunlar alohida, butun fayl esa JSON Lines bo'lib ochiladi. Faqat so'ralgan ustunlar, har safar bitta qator guruhi o'qiladi, shuning uchun 10 million qator taxminan 33 MB xotira oladi. bigtext-cli parquet skriptlarda xuddi shuni qiladi."),
            ("Xavfsiz ulashish", "Fayl → Eksport → Xavfsiz ulashish… belgilangan qismni yoki butun faylni issue'ga qo'yishdan oldin undagi tokenlar (GitHub, AWS, Slack, Stripe va Google kalitlari oldida nomi bo'lmasa ham), parollar, API kalitlari, cookie'lar, URL'lardagi sirlar va e-mail manzillarini (xohlasangiz IP manzillar va o'z shablonlaringizni ham) yashiradi. Har bir qiymat <email-3f9a2c> kabi belgiga aylanadi, oldindan ko'rish esa aynan nima yozilishini ko'rsatadi. Qoidalar keng tarqalgan sirlarni topadi, lekin hammasini emas, shuning uchun ulashishdan oldin tekshiring. bigtext-cli redact skriptlarda xuddi shuni qiladi."),
            ("Har qanday log uchun bitta so'rov", "Qidiruv panelini {} rejimiga o'tkazing: filtr rejimi faqat so'rovga mos qatorlarni qoldiradi, masalan nginx logida .status >= 500 and .method = POST. Maydon so'rovlari JSON Lines, logfmt hamda veb-server va syslog loglarining ustunlarini o'qiydi; or, not, qavslar, in (a, b) va .time >= 10:00 kabi vaqtlar bor. bigtext-cli query skriptlarda xuddi shuni qiladi."),
            ("BigText'dan so'rang (ixtiyoriy AI)", "Ctrl+K ni bosing va o'z so'zlaringiz bilan so'rang, masalan, «barcha xatolarni top» yoki «taymautlar qachon boshlangan?». AI faylni hech qachon o'qimaydi: so'rovni BigText'ning o'z qadamlariga aylantiradi (darajalar filtri, o'zi yozgan muntazam ifoda bilan «Hammasini topish», maydon so'rovlari, vaqt gistogrammasi, jadval shartlari), ular kompyuteringizda bajariladi, model esa faqat sonlar va bir nechta satrni oladi, shuning uchun 50 GB fayl kichik fayldan qimmatga tushmaydi. Javoblar o'z satrlariga havola beradi, faylga o'zgartirish esa siz «Qo'llash»ni bosguningizcha kutadi. Qidiruv panelidagi AI tugmasi tavsif yoki namuna satrlardan naqsh yozadi. Provayder tanlamaguningizcha o'chiq: bulutdagi API (Anthropic, OpenAI, Gemini, Mistral, DeepSeek, OpenRouter va boshqalar) yoki Ollama, LM Studio yoxud llama.cpp orqali o'z kompyuteringizdagi model. bigtext-cli ask skriptlarda xuddi shuni qiladi."),
        ],
        "gallery_h2": "Skrinshotlar",
        "gallery": {
            "search": "10 GB logda regex bo'yicha «Hammasini topish»: 4 soniyada 166 ta moslik (2,5 GB/s).",
            "compare": "Ikki 48 MB logni taqqoslash: farqlar 0,04 soniyada topildi, bosib satrga o'tish mumkin.",
            "hex": "10 GB faylning o'rtasida hex ko'rinish, 0x140000000 siljish.",
            "json": "Yorug' mavzu, JSON rang berish, ikki panelli ko'rinish va xatcho'plar.",
        },
        "how_h2": "BigText nega bunchalik tez",
        "how_intro": "Oddiy muharrirlar biror narsa ko'rsatishdan oldin butun faylni o'qiydi. BigText faqat ekrandagini "
        "o'qiydi, qolgan hamma ishni fon oqimlarida bajaradi, shuning uchun oyna 3 ms dan tez javob beradi.",
        "how": [
            ("Xotiraga akslantirilgan oynalar", "Fayl 256 MB lik oynalar bilan akslantiriladi va faqat siz ko'rayotgan baytlar o'qiladi. Qidiruv, indekslash va saqlash alohida oqimli o'qishdan foydalanadi. Linux va macOS'da ekran 64 KB lik bloklarni o'qiydi, shuning uchun ochiq turgan fayl qisqartirilsa ham dastur yiqilmaydi."),
            ("Siyrak satr indeksi", "Har 64 KB ga bitta 8 baytli nazorat nuqtasi: 50 GB fayl uchun 8 MB indeks. "
             "Nuqtalar orasidagi satrlar kerak bo'lganda SIMD bilan sanaladi."),
            ("Bo'laklar jadvali", "Tahrirlar asl fayl ustidagi kichik bo'laklar sifatida saqlanadi: 50 GB faylga satr "
             "qo'shish bir necha baytga tushadi, bekor qilish esa bir zumda."),
            ("Atomar saqlash", "Asl fayl yonida vaqtinchalik fayl, fsync, so'ng atomar almashtirish (Windows'da "
             "ReplaceFileW atributlar va ruxsatlarni saqlaydi)."),
        ],
        "perf_h2": "O'lchangan unumdorlik",
        "perf_intro": "BigText 0.14.0 ning Windows 11 da 1, 10 va 50 GB test fayllaridagi ichki benchmark natijalari, "
        "fayllar OS keshida. Usul va xom hisobotlar BENCHMARKS.md faylida.",
        "perf_cols": ("Vazifa", "Natija"),
        "perf": [
            ("Ochish → matnning birinchi ekrani (1–50 GB)", "22–26 ms da chiziladi, ekranda taxminan 0,1 soniyada"),
            ("50 GB faylda satrga o'tish", "2 ms dan kam"),
            ("Satr indeksini qurish", "4,4–5,3 GB/s (50 GB taxminan 10 soniyada)"),
            ("Oddiy matn qidiruvi", "4,4–5,0 GB/s"),
            ("Regex qidiruvi", "literal qismi bilan 4,0–4,6 GB/s"),
            ("10 GB faylda «Hammasini almashtirish»", "eng ko'pi 47–63 MB xotira; vaqti diskka bog'liq"),
            ("50 GB fayl ochiq turganda xotira", "108 MB"),
            ("Ishga tushish → birinchi kadr", "139–157 ms"),
        ],
        "dl_h2": "BigText'ni yuklab olish",
        "dl_intro": "Shaxsiy va tijorat maqsadlarida bepul. Akkaunt yo'q, telemetriya yo'q, bitta ishga tushiriladigan fayl.",
        "dl": [
            ("Windows 10 / 11", "«Open with» va Explorer kontekst menyusi bilan o'rnatuvchi yoki portativ versiya. "
             "Dasturlar imzolanmagan: SmartScreen so'rasa, «More info» → «Run anyway» ni tanlang.",
             [("O'rnatuvchi (.exe)", "bigtext-setup-windows-x64.exe"), ("Portativ (.zip)", "bigtext-windows-x64.zip")]),
            ("Linux x64", "Ko'pchilik distributivlarda ishlaydigan AppImage, Debian va Ubuntu uchun .deb paket, Fedora, RHEL 10 va openSUSE Tumbleweed uchun .rpm paket yoki portativ .tar.gz arxiv.",
             [("AppImage", "bigtext-linux-x64.AppImage"), (".deb", "bigtext-linux-x64.deb"), (".rpm", "bigtext-linux-x64.rpm"), (".tar.gz", "bigtext-linux-x64.tar.gz")]),
            ("macOS", "Apple Silicon va Intel uchun BigText.app. Ilova Apple tomonidan notarizatsiya qilinmagan: birinchi "
             "ishga tushirishda System Settings → Privacy & Security'ni ochib, Open Anyway'ni bosing (yoki xattr -dr com.apple.quarantine /Applications/BigText.app buyrug'ini bajaring).",
             [("Apple Silicon", "bigtext-macos-arm64.app.zip"), ("Intel", "bigtext-macos-x64.app.zip")]),
        ],
        "dl_all": "Barcha relizlar va ular haqida",
        "dl_pm": "Paket menejeri orqali o'rnatish",
        "dl_pm_scoop": "Windows, Scoop orqali:",
        "dl_pm_brew": "macOS va Linux, Homebrew orqali: buyruq qatori versiyasi yoki --cask bilan ilova:",
        "dl_pm_aur": "Arch Linux, AUR'dan yay yoki boshqa AUR yordamchisi bilan:",
        "dl_source": "Cargo orqali o'rnatish",
        "dl_source_text": "rustup.rs dan Rust'ni o'rnating, so'ng bajaring:",
        "dl_source_text2": "Yoki manba koddan yig'ing:",
        "faq_h2": "Ko'p beriladigan savollar",
        "faq": [
            ("50 GB matn faylini qanday ochaman?",
             "BigText'ni o'rnating va faylni File → Open orqali, oynaga sudrab tashlab yoki o'ng tugma → «Open with "
             "BigText» bilan oching. Hajmidan qat'i nazar birinchi ekran taxminan 25 ms da chiziladi va taxminan 0,1 soniyada ekranda paydo bo'ladi (fayl OS keshida bo'lsa); indeks fonda "
             "qurilayotganda ham aylantirish va satrga o'tish ishlaydi."),
            ("BigText EmEditor yoki UltraEdit'ning muqobilimi?",
             "Katta fayllar uchun — ha. Ular kabi BigText ham bir necha gigabaytli fayllarni xotiraga yuklamasdan ochadi, "
             "qidiradi, tahrirlaydi va saqlaydi; ulardan farqli o'laroq, u bepul va ochiq kodli. "
             "Makros va plaginlar yo'q: u ulkan fayllar, loglar va jadvallarga e'tibor qaratadi."),
            ("BigText butun faylni xotiraga yuklaydimi?",
             "Yo'q. U faqat ekrandagi qismni o'qiydi, qolganini fonda oqim bilan o'qiydi. 50 GB fayl ochiq "
             "turganda taxminan 108 MB operativ xotira ishlatadi, uning katta qismi interfeysning o'zi."),
            ("Juda katta fayllarni tahrirlab saqlash mumkinmi?",
             "Ha. Tahrirlar asl fayl ustidagi bo'laklar jadvalida saqlanadi, shuning uchun istalgan hajmda yozish bir "
             "zumda. Saqlashda natija vaqtinchalik faylga yoziladi va asl faylni atomar almashtiradi — biror narsa "
             "noto'g'ri ketsa ham asl fayl buzilmaydi."),
            ("Ulkan fayllarda qidiruv qanchalik tez?",
             "Oddiy matn 4,4–5,0 GB/s, odatiy muntazam ifodalar 4,0–4,6 GB/s tezlikda qidiriladi — 10 GB log taxminan "
             "2–3 soniyada ko'rib chiqiladi. F3 to'liq qidiruvni kutmasdan keyingi moslikni darhol topadi."),
            ("O'sib borayotgan logni tail -f kabi kuzatsa bo'ladimi?",
             "Ha. View → Follow file → Follow faylning oxirini ekranda ushlab turadi va yangi satrlarni kelishi bilan indekslaydi. "
             "BigText fayl diskda o'zgarganini ham sezadi va qayta yuklashni taklif qiladi."),
            ("Bitta ulkan satrdan iborat faylni, masalan siqilgan JSON'ni ochadimi?",
             "Ha. 64 KB dan uzun satrlar yumshoq bo'lib ko'rsatiladi, shuning uchun 2 GB lik bitta satr ham silliq aylanadi."),
            ("Qaysi kodirovkalar va satr oxirlari qo'llab-quvvatlanadi?",
             "UTF-8, UTF-16 LE/BE (BOM bilan yoki usiz), GBK, GB18030, Big5, Windows-1251, Windows-1252 va ISO-8859-1 avtomatik aniqlanadi "
             "va File → Reopen with encoding orqali almashtiriladi. LF, CRLF, CR va aralash satr oxirlari aniqlanadi "
             "va saqlashda o'zgartirilishi mumkin."),
            ("BigText bepulmi va qaysi tizimlarda ishlaydi?",
             "BigText bepul va MIT litsenziyasi ostida ochiq kodli. Asosiy, to'liq sinovdan o'tgan platforma — Windows 10 "
             "va 11; Linux va macOS (Apple Silicon va Intel) yig'malari har bir o'zgarishda CI tomonidan yig'iladi va sinanadi."),
        ],
        "privacy": "Maxfiylik",
        "privacy_items": [
            "Yangilanishni tekshirish: faqat siz so'raganda (Yordam → Yangilanishlarni tekshirish…) yoki birinchi "
            "ishga tushishda avtomatik tekshiruvga rozi bo'lgan bo'lsangiz, kuniga bir marta. So'rov GitHub API'siga "
            "boradi va faqat BigText versiyasini o'z ichiga oladi; siz yoki fayllaringiz haqida hech narsa yo'q.",
            "Masofadagi fayllar: BigText faqat siz yozgan server yoki manzilga ulanadi.",
            "AI yordamchisi: provayder tanlamaguningizcha (AI → AI sozlamalari…) o'chiq va hech narsa yubormaydi. Shundan keyin so'rov o'sha provayderga ochiq fayl haqidagi qisqa ma'lumot va BigText kompyuteringizda bajargan qadamlarning qisqa natijalari bilan boradi, faylning o'zi emas. Bulut provayderiga ketadigan satrlar avval «Xavfsiz ulashish»dagi kabi maxfiy ma'lumotlardan tozalanadi, bitta savol fayl matnidan ko'pi bilan 16 KB yuboradi, BigText esa birinchi so'rovdan oldin nima yuborilishini ko'rsatadi. O'z kompyuteringizdagi model bilan hech narsa tashqariga chiqmaydi. Kalitlar sozlamalarda emas, tizimning kalitlar omborida saqlanadi.",
            "Telemetriya, foydalanish statistikasi va xatolik hisobotlari yo'q.",
        ],
        "made_by": "Muallif:",
        "license": "MIT litsenziyasi",
        "lang_label": "Til",
        "nf_title": "Sahifa topilmadi",
        "nf_text": "Bunday sahifa mavjud emas.",
        "nf_home": "BigText bosh sahifasiga o'tish",
    },
}

# The other languages, one module each (scripts/site_zh.py and so on) with the texts, the guides
# and their labels, in the order of the program's own language menu.
import site_de, site_es, site_pt, site_tr, site_zh  # noqa: E402

for _m in (site_zh, site_es, site_pt, site_de, site_tr):
    LANGS.append(_m.CODE)
    LOCALE[_m.CODE] = _m.LOCALE
    LANG_NAME[_m.CODE] = _m.NAME
    T[_m.CODE] = _m.T
    GUIDES[_m.CODE] = _m.GUIDES
    GUIDE_LABELS[_m.CODE] = _m.LABELS

# Every language has every text, with lists as long as the English ones.
for _l in LANGS:
    assert set(T[_l]) == set(T["en"]), (_l, set(T["en"]) ^ set(T[_l]))
    for _k, _v in T["en"].items():
        if isinstance(_v, (list, tuple, dict)):
            assert len(T[_l][_k]) == len(_v), (_l, _k)
    assert set(GUIDE_LABELS[_l]) == set(GUIDE_LABELS["en"]), _l
    assert [g["slug"] for g in GUIDES[_l]] == [g["slug"] for g in GUIDES["en"]], _l
    for _g, _ge in zip(GUIDES[_l], GUIDES["en"]):
        assert set(_g) == set(_ge), (_l, _g["slug"])

AUTHOR = "Erkin Pardayev"
# Google Search Console ownership checks (one tag each, on every page). Google re-checks them,
# so removing one drops that owner's access. The first is the https://erkinbek.github.io/bigtext/
# property; the second was given on 2026-11-21 for the property made after the HTML-file check
# failed (the same token is on the root page, repo Erkinbek/Erkinbek.github.io).
GOOGLE_SITE_VERIFICATION = (
    "QgL5syO4K_1FI8hLvYGe4zgqZoO_Q0rM3lbszdY8FUE",
    "u9xSue2rCFNYZuBsctyCtK7TwA5MpZ6w2ruZRhiGHj8",
)
AUTHOR_LINKS = [
    ("GitHub", "https://github.com/Erkinbek"),
    ("Telegram", "https://t.me/ErkinPardayev"),
    ("E-mail", "mailto:erkin.pardayev@gmail.com"),
]


# --- HTML ----------------------------------------------------------------------------------

def e(s):
    return html.escape(s, quote=True)


def head(lang, t, path_prefix, canonical, noindex=False, alternates=None, og_type="website"):
    """`alternates`: the URL of this page in each language (the home pages when not given)."""
    alternates = alternates or {l: url(l) for l in LANGS}
    og_alt = "".join(f'  <meta property="og:locale:alternate" content="{LOCALE[l]}">\n' for l in LANGS if l != lang)
    if noindex:
        # Error pages: no canonical or language alternates, only a noindex.
        links = '  <meta name="robots" content="noindex">\n'
    else:
        links = f'  <link rel="canonical" href="{canonical}">\n'
        links += "".join(f'  <link rel="alternate" hreflang="{l}" href="{alternates[l]}">\n' for l in LANGS)
        links += f'  <link rel="alternate" hreflang="x-default" href="{alternates["en"]}">\n'
    verify = "".join(f'  <meta name="google-site-verification" content="{v}">\n' for v in GOOGLE_SITE_VERIFICATION)
    return f"""<!doctype html>
<html lang="{lang}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{e(t['title'])}</title>
  <meta name="description" content="{e(t['description'])}">
{links}  <meta name="theme-color" content="#0b0f17">
  <meta name="color-scheme" content="dark light">
  <meta name="author" content="{AUTHOR}">
{verify}  <meta property="og:type" content="{og_type}">
  <meta property="og:site_name" content="BigText">
  <meta property="og:title" content="{e(t['og_title'])}">
  <meta property="og:description" content="{e(t['description'])}">
  <meta property="og:url" content="{canonical}">
  <meta property="og:image" content="{BASE}img/og-image.png">
  <meta property="og:image:width" content="1280">
  <meta property="og:image:height" content="640">
  <meta property="og:image:alt" content="{e(t['og_title'])}">
  <meta property="og:locale" content="{LOCALE[lang]}">
{og_alt}  <meta name="twitter:card" content="summary_large_image">
  <meta name="twitter:title" content="{e(t['og_title'])}">
  <meta name="twitter:description" content="{e(t['description'])}">
  <meta name="twitter:image" content="{BASE}img/og-image.png">
  <link rel="icon" href="{path_prefix}favicon.ico" sizes="48x48">
  <link rel="icon" href="{path_prefix}img/logo.svg" type="image/svg+xml">
  <link rel="apple-touch-icon" href="{path_prefix}img/apple-touch-icon.png">
  <link rel="manifest" href="{path_prefix}site.webmanifest">
  <link rel="stylesheet" href="{path_prefix}assets/style.css">
"""


def json_ld(lang, t):
    page = url(lang)
    graph = [
        {
            "@type": "SoftwareApplication",
            "@id": BASE + "#app",
            "name": "BigText",
            "alternateName": "BigText large file editor",
            "description": t["description"],
            "url": page,
            "inLanguage": lang,
            "applicationCategory": "DeveloperApplication",
            "applicationSubCategory": "Text editor",
            "operatingSystem": "Windows 10, Windows 11, Linux, macOS",
            "softwareVersion": VERSION,
            "downloadUrl": RELEASES,
            "installUrl": RELEASES,
            "license": "https://opensource.org/licenses/MIT",
            "isAccessibleForFree": True,
            "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"},
            "image": BASE + "img/og-image.png",
            "screenshot": [BASE + f"img/{s}.webp" for s in SHOTS],
            "featureList": [f[0] for f in t["features"]],
            "codeRepository": REPO,
            "programmingLanguage": "Rust",
            "author": {"@id": BASE + "#author"},
        },
        {
            "@type": "Person",
            "@id": BASE + "#author",
            "name": AUTHOR,
            "url": "https://github.com/Erkinbek",
            "email": "mailto:erkin.pardayev@gmail.com",
            "sameAs": ["https://github.com/Erkinbek", "https://t.me/ErkinPardayev"],
        },
        {
            "@type": "WebPage",
            "@id": page + "#webpage",
            "url": page,
            "name": t["title"],
            "description": t["description"],
            "inLanguage": lang,
            "dateModified": UPDATED,
            "about": {"@id": BASE + "#app"},
            "primaryImageOfPage": BASE + "img/hero.webp",
            "video": {"@id": BASE + "#demo"},
        },
        {
            "@type": "VideoObject",
            "@id": BASE + "#demo",
            "name": "BigText: a 50 GB log file",
            "description": t["demo_alt"],
            "thumbnailUrl": BASE + "img/demo-poster.webp",
            "contentUrl": BASE + "img/demo.mp4",
            "uploadDate": DEMO_DATE,
            "duration": "PT28S",
        },
        {
            "@type": "FAQPage",
            "@id": page + "#faq",
            "inLanguage": lang,
            "mainEntity": [
                {"@type": "Question", "name": q, "acceptedAnswer": {"@type": "Answer", "text": a}} for q, a in t["faq"]
            ],
        },
    ]
    data = json.dumps({"@context": "https://schema.org", "@graph": graph}, ensure_ascii=False, indent=1)
    data = data.replace("</", "<\\/")
    return f'  <script type="application/ld+json">\n{data}\n  </script>\n'


def logo_svg_inline(size):
    lines = "".join(
        f'<rect x="{x}" y="{y}" width="{w - x}" height="44" rx="22" fill="{c}"/>' for x, y, w, c in LOGO_LINES
    )
    return (f'<svg width="{size}" height="{size}" viewBox="0 0 512 512" aria-hidden="true" focusable="false">'
            f'<rect width="512" height="512" rx="112" fill="{LOGO_BG}"/>{lines}</svg>')


def lang_switch(lang, t, p, suffix=""):
    items = []
    for l in LANGS:
        href = p + ("" if l == "en" else f"{l}/") + suffix
        cur = ' aria-current="true"' if l == lang else ""
        items.append(f'<a href="{href}" hreflang="{l}" lang="{l}"{cur}>{l.upper()}</a>')
    return f'<nav class="langs" aria-label="{e(t["lang_label"])}">{"".join(items)}</nav>'


def header(lang, t, p, home="", suffix=""):
    """Site header; `home` prefixes the section links on pages other than the home page."""
    n = t["nav"]
    links = "".join(f'<a href="{home}#{a}">{e(b)}</a>' for a, b in zip(["features", "performance", "download", "faq"], n))
    return f"""<a class="skip" href="#main">{e(t['skip'])}</a>
<header class="top">
  <div class="wrap bar">
    <a class="brand" href="{p}{'' if lang == 'en' else lang + '/'}">{logo_svg_inline(28)}<span>BigText</span></a>
    <nav class="links" aria-label="BigText">{links}<a href="{REPO}">GitHub</a></nav>
    {lang_switch(lang, t, p, suffix)}
  </div>
</header>
"""


def picture(p, name, alt, w=1200, h=800, eager=False):
    load = 'fetchpriority="high" decoding="async"' if eager else 'loading="lazy" decoding="async"'
    return f'<img src="{p}img/{name}.webp" width="{w}" height="{h}" alt="{e(alt)}" {load}>'


def demo_video(p, label):
    """The demo animation (scripts/make-demo.py), muted and looping; with reduced motion asked
    for, it does not play by itself and gets its controls instead."""
    return (f'<video src="{p}img/demo.mp4" poster="{p}img/demo-poster.webp" width="1280" height="720" '
            f'autoplay muted loop playsinline preload="metadata" aria-label="{e(label)}"></video>'
            "<script>if(matchMedia('(prefers-reduced-motion: reduce)').matches)"
            "document.querySelectorAll('video[autoplay]').forEach(v=>{v.removeAttribute('autoplay');v.pause();v.controls=true})"
            "</script>")


def page(lang):
    t = T[lang]
    p = "" if lang == "en" else "../"
    out = [head(lang, t, p, url(lang)), json_ld(lang, t), "</head>\n<body>\n", header(lang, t, p)]
    stats = "".join(f'<li><strong>{e(v)}</strong><span>{e(l)}</span></li>' for v, l in t["stats"])
    out.append(f"""<main id="main">
<section class="hero">
  <div class="wrap">
    <h1>{e(t['h1'])}</h1>
    <p class="sub">{e(t['sub'])}</p>
    <p class="lead">{e(t['lead'])}</p>
    <div class="cta">
      <a class="btn primary" href="#download">{e(t['cta'])}</a>
      <a class="btn" href="{REPO}">{e(t['cta2'])}</a>
    </div>
    <p class="note">{e(t['note'])}</p>
    <figure class="shot hero-shot">{demo_video(p, t['demo_alt'])}</figure>
    <ul class="stats">{stats}</ul>
  </div>
</section>
""")
    who = "".join(f'<article class="card"><h3>{e(a)}</h3><p>{e(b)}</p></article>' for a, b in t["audience"])
    out.append(f"""<section id="who" class="section alt">
  <div class="wrap">
    <h2>{e(t['audience_h2'])}</h2>
    <div class="grid cards">{who}</div>
  </div>
</section>
""")
    cards = "".join(f'<article class="card"><h3>{e(a)}</h3><p>{e(b)}</p></article>' for a, b in t["features"])
    out.append(f"""<section id="features" class="section">
  <div class="wrap">
    <h2>{e(t['features_h2'])}</h2>
    <p class="intro">{e(t['features_intro'])}</p>
    <div class="grid cards">{cards}</div>
  </div>
</section>
""")
    figs = "".join(
        f'<figure class="shot">{picture(p, k, v)}<figcaption>{e(v)}</figcaption></figure>' for k, v in t["gallery"].items()
    )
    out.append(f"""<section id="screenshots" class="section alt">
  <div class="wrap">
    <h2>{e(t['gallery_h2'])}</h2>
    <div class="grid gallery">{figs}</div>
  </div>
</section>
""")
    how = "".join(f'<article class="card"><h3>{e(a)}</h3><p>{e(b)}</p></article>' for a, b in t["how"])
    out.append(f"""<section id="how" class="section">
  <div class="wrap">
    <h2>{e(t['how_h2'])}</h2>
    <p class="intro">{e(t['how_intro'])}</p>
    <div class="grid how">{how}</div>
  </div>
</section>
""")
    rows = "".join(f"<tr><th scope=\"row\">{e(a)}</th><td>{e(b)}</td></tr>" for a, b in t["perf"])
    c1, c2 = t["perf_cols"]
    out.append(f"""<section id="performance" class="section alt">
  <div class="wrap">
    <h2>{e(t['perf_h2'])}</h2>
    <p class="intro">{e(t['perf_intro'])} <a href="{REPO}#measured-performance">README</a></p>
    <div class="table"><table>
      <thead><tr><th scope="col">{e(c1)}</th><th scope="col">{e(c2)}</th></tr></thead>
      <tbody>{rows}</tbody>
    </table></div>
  </div>
</section>
""")
    def buttons(items):
        return "".join(
            f'<a class="btn{" primary" if i == 0 else ""}" href="{REPO}/releases/latest/download/{f}">{e(label)}</a>'
            for i, (label, f) in enumerate(items)
        )

    dl = "".join(
        f'<article class="card dl"><h3>{e(a)}</h3><p>{e(b)}</p><div class="btns">{buttons(items)}</div></article>'
        for a, b, items in t["dl"]
    )
    out.append(f"""<section id="download" class="section">
  <div class="wrap">
    <h2>{e(t['dl_h2'])}</h2>
    <p class="intro">{e(t['dl_intro'])}</p>
    <div class="grid downloads">{dl}</div>
    <p class="all"><a href="{REPO}/releases">{e(t['dl_all'])}</a> · <a href="#privacy">{e(t['privacy'])}</a></p>
    <h3 class="src">{e(t['dl_pm'])}</h3>
    <p>{e(t['dl_pm_scoop'])}</p>
    <pre><code>scoop bucket add bigtext https://github.com/Erkinbek/scoop-bigtext
scoop install bigtext/bigtext</code></pre>
    <p>{e(t['dl_pm_brew'])}</p>
    <pre><code>brew install erkinbek/tap/bigtext
brew install --cask erkinbek/tap/bigtext-app</code></pre>
    <p>{e(t['dl_pm_aur'])}</p>
    <pre><code>yay -S bigtext-bin</code></pre>
    <h3 class="src">{e(t['dl_source'])}</h3>
    <p>{e(t['dl_source_text'])}</p>
    <pre><code>cargo install bigtext</code></pre>
    <p>{e(t['dl_source_text2'])}</p>
    <pre><code>git clone {REPO}.git
cd bigtext
cargo build --release</code></pre>
  </div>
</section>
""")
    gl = GUIDE_LABELS[lang]
    guides = "".join(f'<a class="card guide" href="guides/{g["slug"]}/"><h3>{e(g["h1"])}</h3><p>{e(g["card"])}</p></a>' for g in GUIDES[lang])
    out.append(f"""<section id="guides" class="section">
  <div class="wrap">
    <h2>{e(gl['guides_h2'])}</h2>
    <p class="intro">{e(gl['guides_intro'])}</p>
    <div class="grid cards">{guides}</div>
  </div>
</section>
""")
    faq = "".join(f"<details><summary>{e(q)}</summary><p>{e(a)}</p></details>" for q, a in t["faq"])
    out.append(f"""<section id="faq" class="section alt">
  <div class="wrap narrow">
    <h2>{e(t['faq_h2'])}</h2>
    <div class="faq">{faq}</div>
  </div>
</section>
""")
    privacy = "".join(f"<li>{e(x)}</li>" for x in t["privacy_items"])
    out.append(f"""<section id="privacy" class="section">
  <div class="wrap narrow">
    <h2>{e(t['privacy'])}</h2>
    <ul>{privacy}</ul>
  </div>
</section>
</main>
""")
    out.append(footer(lang, t, p))
    out.append("</body>\n</html>\n")
    return "".join(out)


def footer(lang, t, p, home="", suffix=""):
    """Site footer; `home` prefixes the link to the privacy section on other pages."""
    links = " · ".join(f'<a href="{h}">{e(n)}</a>' for n, h in AUTHOR_LINKS)
    langs = " · ".join(
        f'<a href="{p}{"" if l == "en" else l + "/"}{suffix}" hreflang="{l}" lang="{l}">{LANG_NAME[l]}</a>' for l in LANGS
    )
    return f"""<footer class="foot">
  <div class="wrap">
    <p>{e(t['made_by'])} <strong>{AUTHOR}</strong> · {links}</p>
    <p><a href="{REPO}">github.com/Erkinbek/bigtext</a> · <a href="{REPO}/blob/main/LICENSE">{e(t['license'])}</a> · <a href="{home}#privacy">{e(t['privacy'])}</a> · v{VERSION}</p>
    <p class="langs-foot">{langs}</p>
  </div>
</footer>
"""


def guide_url(lang, slug):
    return f"{url(lang)}guides/{slug}/"


def rich(s):
    """Escapes `s` and shows the {{code}} parts as code."""
    return re.sub(r"\{\{(.+?)\}\}", r"<code>\1</code>", e(s))


def guide_page(lang, g):
    t = T[lang]
    gl = GUIDE_LABELS[lang]
    p = "../../" if lang == "en" else "../../../"
    home = p + ("" if lang == "en" else lang + "/")
    suffix = f"guides/{g['slug']}/"
    alternates = {l: guide_url(l, g["slug"]) for l in LANGS}
    tg = dict(t, title=g["title"], description=g["description"], og_title=g["h1"])
    data = {
        "@context": "https://schema.org",
        "@type": "TechArticle",
        "headline": g["h1"],
        "description": g["description"],
        "inLanguage": lang,
        "url": alternates[lang],
        "dateModified": UPDATED,
        "author": {"@type": "Person", "name": AUTHOR, "url": "https://github.com/Erkinbek"},
        "about": {"@type": "SoftwareApplication", "name": "BigText", "url": url(lang),
                  "applicationCategory": "DeveloperApplication", "operatingSystem": "Windows, Linux, macOS",
                  "offers": {"@type": "Offer", "price": "0", "priceCurrency": "USD"}},
    }
    ld = json.dumps(data, ensure_ascii=False, indent=1).replace("</", "<\\/")
    intro = "".join(f"<p>{rich(x)}</p>" for x in g["intro"])
    steps = "".join(f"<li><h3>{rich(a)}</h3><p>{rich(b)}</p></li>" for a, b in g["steps"])
    tips = "".join(f"<li>{rich(x)}</li>" for x in g["tips"])
    others = "".join(f'<li><a href="../{o["slug"]}/">{e(o["h1"])}</a></li>' for o in GUIDES[lang] if o["slug"] != g["slug"])
    body = f"""<main id="main" class="section guide-page">
  <article class="wrap narrow">
    <p class="crumb"><a href="{home}">{e(gl['home'])}</a> › <a href="{home}#guides">{e(gl['guides_h2'])}</a></p>
    <h1>{e(g['h1'])}</h1>
    {intro}
    <h2>{e(gl['steps'])}</h2>
    <ol class="steps">{steps}</ol>
    <h2>{e(gl['tips'])}</h2>
    <ul class="tips">{tips}</ul>
    <p class="cta"><a class="btn primary" href="{home}#download">{e(gl['cta'])}</a></p>
    <h2>{e(gl['more'])}</h2>
    <ul class="more">{others}</ul>
  </article>
</main>
"""
    return (head(lang, tg, p, alternates[lang], alternates=alternates, og_type="article")
            + f'  <script type="application/ld+json">\n{ld}\n  </script>\n'
            + "</head>\n<body>\n" + header(lang, t, p, home=home, suffix=suffix) + body
            + footer(lang, t, p, home=home, suffix=suffix) + "</body>\n</html>\n")


def not_found():
    t = T["en"]
    p = "/bigtext/"
    others = " · ".join(f'<a href="{p}{l}/" hreflang="{l}" lang="{l}">{e(T[l]["nf_home"])}</a>' for l in LANGS if l != "en")
    body = f"""<main id="main" class="section">
  <div class="wrap narrow">
    <h1>{e(t['nf_title'])}</h1>
    <p>{e(t['nf_text'])} <a href="{p}">{e(t['nf_home'])}</a></p>
    <p>{others}</p>
  </div>
</main>
"""
    t404 = dict(t, title=t["nf_title"] + " — BigText")
    return head("en", t404, p, BASE, noindex=True) + "</head>\n<body>\n" + header("en", t, p, home=p) + body + footer("en", t, p, home=p) + "</body>\n</html>\n"


def sitemap():
    alts = "".join(f'\n    <xhtml:link rel="alternate" hreflang="{l}" href="{url(l)}"/>' for l in LANGS)
    alts += f'\n    <xhtml:link rel="alternate" hreflang="x-default" href="{BASE}"/>'
    urls = "".join(
        f"""  <url>
    <loc>{url(l)}</loc>
    <lastmod>{UPDATED}</lastmod>{alts}
  </url>
""" for l in LANGS)
    for g in GUIDES["en"]:
        galts = "".join(f'\n    <xhtml:link rel="alternate" hreflang="{l}" href="{guide_url(l, g["slug"])}"/>' for l in LANGS)
        galts += f'\n    <xhtml:link rel="alternate" hreflang="x-default" href="{guide_url("en", g["slug"])}"/>'
        urls += "".join(f"""  <url>
    <loc>{guide_url(l, g["slug"])}</loc>
    <lastmod>{UPDATED}</lastmod>{galts}
  </url>
""" for l in LANGS)
    return f"""<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">
{urls}</urlset>
"""


def manifest():
    return json.dumps({
        "name": "BigText",
        "short_name": "BigText",
        "description": T["en"]["description"],
        "start_url": "/bigtext/",
        "display": "browser",
        "background_color": "#0b0f17",
        "theme_color": "#0b0f17",
        "icons": [
            {"src": "img/icon-192.png", "sizes": "192x192", "type": "image/png"},
            {"src": "img/icon-512.png", "sizes": "512x512", "type": "image/png"},
        ],
    }, indent=2) + "\n"


# --- Images --------------------------------------------------------------------------------

def font(names, size):
    from PIL import ImageFont
    for n in names:
        for d in [os.environ.get("WINDIR", "C:/Windows") + "/Fonts", "/usr/share/fonts/truetype/dejavu"]:
            f = Path(d) / n
            if f.exists():
                return ImageFont.truetype(str(f), size)
    return ImageFont.load_default(size)


def draw_logo(size):
    from PIL import Image, ImageDraw
    k = 4  # supersample for smooth edges
    s = size * k / 512
    im = Image.new("RGBA", (size * k, size * k), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle([0, 0, size * k - 1, size * k - 1], radius=112 * s, fill=LOGO_BG)
    hinted = LOGO_HINTED.get(size)
    if not hinted:
        for x, y, w, c in LOGO_LINES:
            d.rounded_rectangle([x * s, y * s, w * s, (y + 44) * s], radius=22 * s, fill=c)
    im = im.resize((size, size), Image.LANCZOS)
    if hinted:
        # Lines on whole pixels stay sharp at 16-32 px, where anti-aliased ones blur.
        x0, rows = hinted
        d = ImageDraw.Draw(im)
        for (y0, y1, x1), (_, _, _, c) in zip(rows, LOGO_LINES):
            d.rectangle([x0, y0, x1 - 1, y1 - 1], fill=c)
    return im


def write_ico(path, sizes):
    """Multi-size .ico with an individually drawn image per size (BMP entries for old APIs)."""
    imgs = [draw_logo(n) for n in sizes]
    imgs[-1].save(path, format="ICO", sizes=[(n, n) for n in sizes], append_images=imgs[:-1], bitmap_format="bmp")


def build_app_icons():
    """Icon embedded in bigtext.exe (build.rs) and the installer, plus the window icon PNG."""
    assets = ROOT / "assets"
    assets.mkdir(exist_ok=True)
    write_ico(assets / "bigtext.ico", ICON_SIZES)
    draw_logo(256).save(assets / "icon-256.png", optimize=True)


def build_images(shots):
    from PIL import Image, ImageDraw, ImageFilter
    img = DOCS / "img"
    img.mkdir(parents=True, exist_ok=True)
    for name in SHOTS:
        src = shots / f"{name}.png"
        if not src.exists():
            raise SystemExit(f"missing {src}; run: bigtext --screenshots {shots} testdata/random-lines-10g.txt")
        im = Image.open(src).convert("RGB")
        # Lossless is both smaller and sharper than lossy WebP for flat UI screenshots.
        im.save(img / f"{name}.webp", "WEBP", lossless=True, method=6)
        # Software centres and the AppImage catalog take PNG screenshots (named in
        # packaging/linux/io.github.erkinbek.bigtext.metainfo.xml).
        if name in APPSTREAM_SHOTS:
            (img / "appstream").mkdir(exist_ok=True)
            im.save(img / "appstream" / f"{name}.png", optimize=True)
    (img / "logo.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">'
        f'<rect width="512" height="512" rx="112" fill="{LOGO_BG}"/>'
        + "".join(f'<rect x="{x}" y="{y}" width="{w - x}" height="44" rx="22" fill="{c}"/>' for x, y, w, c in LOGO_LINES)
        + "</svg>\n", encoding="utf-8")
    draw_logo(180).save(img / "apple-touch-icon.png", optimize=True)
    draw_logo(192).save(img / "icon-192.png", optimize=True)
    draw_logo(512).save(img / "icon-512.png", optimize=True)
    write_ico(DOCS / "favicon.ico", [16, 32, 48])
    build_app_icons()
    build_og_image(shots, img / "og-image.png")


def build_og_image(shots, out):
    """Social preview (Open Graph / Twitter / GitHub): 1280x640. It needs only shots/hero.png, so it
    can be rebuilt alone when its text changes, without re-encoding the other images."""
    from PIL import Image, ImageDraw, ImageFilter
    W, H = 1280, 640
    og = Image.new("RGB", (W, H), "#0b0f17")
    d = ImageDraw.Draw(og)
    for y in range(H):  # subtle vertical gradient
        c = int(11 + 10 * y / H)
        d.line([(0, y), (W, y)], fill=(c, c + 4, c + 12))
    hero = Image.open(shots / "hero.png").convert("RGB")
    shot = hero.resize((760, 507), Image.LANCZOS)
    x0, y0 = 560, 96
    shadow = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle([x0 - 4, y0 + 10, x0 + 760, y0 + 530], radius=18, fill=(0, 0, 0, 170))
    og.paste(shadow.filter(ImageFilter.GaussianBlur(18)), (0, 0), shadow.filter(ImageFilter.GaussianBlur(18)))
    mask = Image.new("L", shot.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, shot.size[0] - 1, shot.size[1] - 1], radius=14, fill=255)
    og.paste(shot, (x0, y0), mask)
    d = ImageDraw.Draw(og)
    d.rounded_rectangle([x0, y0, x0 + 759, y0 + 506], radius=14, outline="#334155", width=2)
    og.paste(draw_logo(96), (64, 72), draw_logo(96))
    d.text((176, 80), "BigText", font=font(["segoeuib.ttf", "DejaVuSans-Bold.ttf"], 64), fill="#f8fafc")
    big = font(["segoeuib.ttf", "DejaVuSans-Bold.ttf"], 46)
    for i, line in enumerate(["Open 50 GB text", "files without waiting"]):
        d.text((64, 214 + i * 58), line, font=big, fill="#f8fafc")
    small = font(["segoeui.ttf", "DejaVuSans.ttf"], 26)
    for i, line in enumerate(["Search at 4 GB/s · edit · atomic save", "~100 MB of RAM for a 10 GB file"]):
        d.text((64, 350 + i * 38), line, font=small, fill="#94a3b8")
    chip = font(["segoeuib.ttf", "DejaVuSans-Bold.ttf"], 22)
    x = 64
    for label in ["Free · MIT", "Windows · Linux · macOS", "Rust"]:
        w = d.textlength(label, font=chip) + 32
        if x + w > x0 - 24:  # keep clear of the screenshot
            break
        d.rounded_rectangle([x, 470, x + w, 512], radius=21, fill="#132a2a", outline="#2dd4bf", width=2)
        d.text((x + 16, 476), label, font=chip, fill="#5eead4")
        x += w + 12
    d.text((64, 560), "erkinbek.github.io/bigtext", font=small, fill="#64748b")
    og.save(out, optimize=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--shots", default=str(ROOT / "target" / "shots"))
    ap.add_argument("--no-images", action="store_true")
    a = ap.parse_args()
    if not a.no_images:
        build_images(Path(a.shots))
    for lang in LANGS:
        d = DOCS if lang == "en" else DOCS / lang
        d.mkdir(parents=True, exist_ok=True)
        (d / "index.html").write_text(page(lang), encoding="utf-8", newline="\n")
        for g in GUIDES[lang]:
            gd = d / "guides" / g["slug"]
            gd.mkdir(parents=True, exist_ok=True)
            (gd / "index.html").write_text(guide_page(lang, g), encoding="utf-8", newline="\n")
    (DOCS / "404.html").write_text(not_found(), encoding="utf-8", newline="\n")
    (DOCS / "sitemap.xml").write_text(sitemap(), encoding="utf-8", newline="\n")
    (DOCS / "site.webmanifest").write_text(manifest(), encoding="utf-8", newline="\n")
    (DOCS / ".nojekyll").write_text("", encoding="utf-8")
    print("site written to", DOCS)


if __name__ == "__main__":
    main()
