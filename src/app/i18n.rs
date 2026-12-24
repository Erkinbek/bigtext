//! Interface languages. The English text in the code is the key: [`tr`] returns its translation
//! for the chosen language, or the English text when there is none.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Ru,
    Uz,
    /// Simplified Chinese.
    Zh,
    Es,
    /// Brazilian Portuguese.
    Pt,
    De,
    Tr,
    /// Traditional Chinese (Taiwan).
    ZhTw,
}

impl Lang {
    pub const ALL: [Lang; 9] = [
        Lang::En,
        Lang::Ru,
        Lang::Uz,
        Lang::Zh,
        Lang::Es,
        Lang::Pt,
        Lang::De,
        Lang::Tr,
        Lang::ZhTw,
    ];

    /// Native name, shown in the language menu.
    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Ru => "Русский",
            Lang::Uz => "O'zbekcha",
            Lang::Zh => "简体中文",
            Lang::Es => "Español",
            Lang::Pt => "Português",
            Lang::De => "Deutsch",
            Lang::Tr => "Türkçe",
            Lang::ZhTw => "繁體中文",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ru => "ru",
            Lang::Uz => "uz",
            Lang::Zh => "zh",
            Lang::Es => "es",
            Lang::Pt => "pt",
            Lang::De => "de",
            Lang::Tr => "tr",
            Lang::ZhTw => "zh-TW",
        }
    }

    pub fn from_code(s: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|l| l.code() == s)
    }

    /// Simplified or Traditional Chinese: both need a font with Chinese characters.
    pub fn is_chinese(self) -> bool {
        matches!(self, Lang::Zh | Lang::ZhTw)
    }
}

#[cfg(not(test))]
static LANG: AtomicU8 = AtomicU8::new(0);
// Tests run side by side: one that changes the language must not change it under another that
// looks for a text on the screen.
#[cfg(test)]
thread_local!(static LANG: AtomicU8 = const { AtomicU8::new(0) });

#[cfg(not(test))]
fn with_lang<R>(f: impl FnOnce(&AtomicU8) -> R) -> R {
    f(&LANG)
}
#[cfg(test)]
fn with_lang<R>(f: impl FnOnce(&AtomicU8) -> R) -> R {
    LANG.with(f)
}

pub fn set_lang(l: Lang) {
    with_lang(|c| c.store(l as u8, Ordering::Relaxed));
}

pub fn lang() -> Lang {
    Lang::ALL
        .get(with_lang(|c| c.load(Ordering::Relaxed)) as usize)
        .copied()
        .unwrap_or(Lang::En)
}

/// The language the system is set to, when BigText speaks it (for a first start).
pub fn system_lang() -> Option<Lang> {
    locale_lang(&bigtext::sysinfo::os_locale()?)
}

/// The language of a locale tag such as `zh_TW.UTF-8` or `zh-Hant-HK`.
fn locale_lang(tag: &str) -> Option<Lang> {
    let mut parts = tag
        .split(['-', '_', '.', '@'])
        .map(|p| p.to_ascii_lowercase());
    let primary = parts.next()?;
    if primary == "zh" {
        // A script subtag decides; otherwise Taiwan, Hong Kong and Macau write Traditional
        // characters.
        let rest: Vec<String> = parts.collect();
        let has = |s: &str| rest.iter().any(|p| p == s);
        let traditional = !has("hans") && (has("hant") || has("tw") || has("hk") || has("mo"));
        return Some(if traditional { Lang::ZhTw } else { Lang::Zh });
    }
    Lang::from_code(&primary)
}

type Table = HashMap<&'static str, &'static str>;

fn table(l: Lang) -> Option<&'static Table> {
    static TABLES: [OnceLock<Table>; 9] = [const { OnceLock::new() }; 9];
    let column = |col: usize| -> Table {
        TEXTS
            .iter()
            .map(|t| (t[0], t[col]))
            .filter(|(_, v)| !v.is_empty())
            .collect()
    };
    let pairs = |p: &'static [(&'static str, &'static str)]| -> Table {
        p.iter().copied().filter(|(_, v)| !v.is_empty()).collect()
    };
    let cell = &TABLES[l as usize];
    Some(match l {
        Lang::En => return None,
        Lang::Ru => cell.get_or_init(|| column(1)),
        Lang::Uz => cell.get_or_init(|| column(2)),
        Lang::Zh => cell.get_or_init(|| pairs(super::i18n_zh::ZH)),
        Lang::Es => cell.get_or_init(|| pairs(super::i18n_es::ES)),
        Lang::Pt => cell.get_or_init(|| pairs(super::i18n_pt::PT)),
        Lang::De => cell.get_or_init(|| pairs(super::i18n_de::DE)),
        Lang::Tr => cell.get_or_init(|| pairs(super::i18n_tr::TR)),
        Lang::ZhTw => cell.get_or_init(|| pairs(super::i18n_zh_tw::ZH_TW)),
    })
}

/// The interface text `s` in the current language.
pub fn tr(s: &'static str) -> &'static str {
    match table(lang()) {
        Some(t) => t.get(s).copied().unwrap_or(s),
        None => s,
    }
}

/// [`tr`] with `{name}` placeholders filled in.
pub fn trf(s: &'static str, args: &[(&str, &str)]) -> String {
    let mut out = tr(s).to_string();
    for (k, v) in args {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

use super::i18n_texts::TEXTS;
use crate::menus;

impl super::BigTextApp {
    /// View → Language.
    pub(super) fn language_menu(&mut self, ui: &mut egui::Ui) {
        menus::button(ui, format!("{} (Language)", tr("Language")), |ui| {
            for l in Lang::ALL {
                if ui.radio(lang() == l, l.name()).clicked() {
                    set_lang(l);
                    // Chinese needs a font with its characters.
                    let _ = super::fonts::apply_font(ui.ctx(), self.settings.font_path.as_deref());
                    self.persist_state();
                    ui.close();
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::commands::Cmd;

    macro_rules! sources {
        ($($dir:literal / $file:literal),* $(,)?) => {
            &[$((concat!($dir, "/", $file), include_str!(concat!("../", $dir, "/", $file)))),*]
        };
    }

    /// The scanned files (path under `src`, content).
    const SOURCES: &[(&str, &str)] = sources![
        "app" / "mod.rs",
        "app" / "welcome.rs",
        "app" / "ai_panel.rs",
        "app" / "ai_settings.rs",
        "app" / "ai_regex.rs",
        "app" / "archive.rs",
        "app" / "column_chart.rs",
        "app" / "clipboard.rs",
        "app" / "column_editor.rs",
        "app" / "columns.rs",
        "app" / "copy_as.rs",
        "app" / "commands.rs",
        "app" / "convert.rs",
        "app" / "csv_tools.rs",
        "app" / "derive_column.rs",
        "app" / "document.rs",
        "app" / "export.rs",
        "app" / "extras.rs",
        "app" / "fields_panel.rs",
        "app" / "filter_panel.rs",
        "app" / "find_in_files.rs",
        "app" / "file_ops.rs",
        "app" / "folder_tree.rs",
        "app" / "quick_open.rs",
        "app" / "remote.rs",
        "app" / "symbols.rs",
        "app" / "fold.rs",
        "app" / "follow_id.rs",
        "app" / "gaps_panel.rs",
        "app" / "fonts.rs",
        "app" / "join_tables.rs",
        "app" / "json_crumb.rs",
        "app" / "json_diff_panel.rs",
        "app" / "json_fields_window.rs",
        "app" / "json_panel.rs",
        "app" / "json_validate.rs",
        "app" / "keynav.rs",
        "app" / "levels.rs",
        "app" / "lines_edit.rs",
        "app" / "marks.rs",
        "app" / "match_bracket.rs",
        "app" / "match_values.rs",
        "app" / "merge_logs.rs",
        "app" / "multi_cursor.rs",
        "app" / "nav.rs",
        "app" / "only_in.rs",
        "app" / "ops.rs",
        "app" / "patterns_window.rs",
        "app" / "log_report.rs",
        "app" / "log_sources.rs",
        "app" / "alerts.rs",
        "app" / "log_formats.rs",
        "app" / "markdown_tools.rs",
        "app" / "bookmarks.rs",
        "app" / "case_window.rs",
        "app" / "traces.rs",
        "app" / "columnar_window.rs",
        "app" / "compare_logs.rs",
        "app" / "compare_texts.rs",
        "app" / "bin_compare.rs",
        "app" / "share.rs",
        "app" / "sql_dump.rs",
        "app" / "pivot.rs",
        "app" / "portable.rs",
        "app" / "properties.rs",
        "app" / "recovery.rs",
        "app" / "problems_panel.rs",
        "app" / "run_command.rs",
        "app" / "saved_searches.rs",
        "app" / "search_panel.rs",
        "app" / "match_count.rs",
        "app" / "table_compare.rs",
        "app" / "sessions.rs",
        "app" / "shell.rs",
        "app" / "status_bar.rs",
        "app" / "tabs.rs",
        "app" / "tasks.rs",
        "app" / "theme.rs",
        "app" / "toolbar.rs",
        "app" / "time_link.rs",
        "app" / "text_menu.rs",
        "app" / "text_tools.rs",
        "app" / "time_range.rs",
        "app" / "timeline.rs",
        "app" / "update.rs",
        "view" / "block.rs",
        "view" / "hex_view.rs",
        "view" / "md_view.rs",
        "view" / "table_view.rs",
        "view" / "text_view.rs",
    ];

    #[test]
    fn every_file_with_texts_is_scanned() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for dir in ["app", "view"] {
            for e in std::fs::read_dir(src.join(dir)).unwrap().flatten() {
                let name = format!("{dir}/{}", e.file_name().to_string_lossy());
                let text = std::fs::read_to_string(e.path()).unwrap_or_default();
                let uses = !keys_in(&text).is_empty();
                assert!(
                    !uses || name == "app/i18n.rs" || SOURCES.iter().any(|s| s.0 == name),
                    "add {name} to SOURCES in i18n.rs"
                );
            }
        }
    }

    /// Texts translated through a variable rather than a literal at the call.
    const DYNAMIC: &[&str] = &[
        // The tip of "by fields" in the find bar and window (`search_panel::FIELDS_TIP`).
        "Filter by fields: JSON Lines, logfmt (key=value), or the columns of web server and syslog logs. .status >= 500 and (.method = POST or .time >= 10:00); also ==, !=, <, in (a, b), contains, ~ regex, exists, missing, not",
        // The right-click menus of the text.
        "Add to / remove from highlights",
        "Filter by this text",
        "Filter out this text",
        "Convert the selection",
        "Encode / decode",
        "Sort lines",
        "Cut lines",
        "Delete lines",
        "MySQL / MariaDB dump",
        "PostgreSQL dump",
        "SQLite dump",
        "SQL dump",
        "nginx / Apache access log",
        "AWS Application Load Balancer log",
        "AWS Classic Load Balancer log",
        "IIS log (W3C)",
        "syslog",
        "syslog (RFC 5424)",
        "custom log format",
        // The Markdown and check states of an investigation case (bigtext::case).
        "Sources",
        "None yet.",
        "Modified",
        "Evidence",
        "Check result",
        "Unchanged",
        "Grown (lines added)",
        "Changed",
        "Replaced (another file)",
        "Not found",
        "Not checked",
        "In place",
        "Changed since it was added",
        "Past the end of the file",
        "Investigation case",
        "Line {n}",
        "Lines {n}",
        "File",
        "Size",
        // The error of a trace file in another encoding (bigtext::trace).
        "Traces are read from UTF-8 JSON files",
        // The Markdown of a log comparison (bigtext::log_compare).
        "Log comparison",
        "And {n} more.",
        "New patterns (only in B)",
        "Gone patterns (only in A)",
        "Biggest changes in share",
        "Top URLs",
        "5xx per minute",
        "Slowest requests",
        "Count rows",
        "Sum",
        "Mean",
        "Minimum",
        "Maximum",
        "Each value",
        "By hour",
        "By day",
        "By month",
        "By time",
        "By line number",
        "By position in the file",
        "Link scrolling with this tab",
        "Unlink",
        "Tab 1",
        "Tab 2",
        "Tab 3",
        "Tab 4",
        "Tab 5",
        "Tab 6",
        "Tab 7",
        "Tab 8",
        "Last tab",
        "Comma",
        "Semicolon",
        "Tab",
        "Pipe",
        "Other",
        "Discard",
        "Replace on disk",
        "Copy",
        "Delete",
        "Rewrite",
        "Could not check for updates",
        "The update failed",
        "Saving",
        "Replacing",
        "Deleting columns",
        "Rewriting",
        "Go to line",
        "Go to byte offset",
        "Go to time",
        "UTF-8 with BOM",
        "GitHub",
        "Repository",
        "Telegram",
        "E-mail",
        "Word movement / delete word",
        "Line start (smart) / end, document start / end",
        "Zoom",
        "Select word / line",
        "Column (block) selection",
        "Add a cursor",
        "Add a selection",
        "Back to one cursor",
        "Search history",
        "Language",
        "Errors",
        "Search matches",
        "Lines only",
        "contains",
        "does not contain",
        "is",
        "is not",
        ">",
        "<",
        "is empty",
        "is not empty",
        "JSON",
        "JSON Lines",
        "Markdown table",
        "Excel workbook (.xlsx)",
        "Pin tab",
        "Unpin tab",
        "Close",
        "Close tabs to the right",
        "Copy path",
        "Show in folder",
        "Open terminal here",
        "Open with the default app",
    ];

    /// String literals in `span` (escapes resolved).
    fn literals(span: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut it = span.chars().peekable();
        let mut prev = ' ';
        while let Some(c) = it.next() {
            if c == '"' && prev != '\'' {
                let mut s = String::new();
                while let Some(c) = it.next() {
                    match c {
                        '"' => break,
                        '\\' => match it.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some(o) => s.push(o),
                            None => {}
                        },
                        _ => s.push(c),
                    }
                }
                out.push(s);
                prev = '"';
            } else {
                prev = c;
            }
        }
        out
    }

    /// Texts passed to `tr(…)` (every literal) and `trf(…)` / `tr_f(…)` (the first argument).
    fn keys_in(src: &str) -> Vec<String> {
        let b: Vec<char> = src.chars().collect();
        let mut keys = Vec::new();
        let mut i = 0;
        while i < b.len() {
            let name_len = ["tr_f(", "trf(", "tr("]
                .iter()
                .find(|n| b[i..].starts_with(&n.chars().collect::<Vec<_>>()))
                .map(|n| n.len());
            let word_start = i == 0 || !(b[i - 1].is_alphanumeric() || b[i - 1] == '_');
            let (Some(n), true) = (name_len, word_start) else {
                i += 1;
                continue;
            };
            let first_only = n > 3;
            let mut j = i + n;
            let (mut depth, mut in_str, mut first_end) = (1, false, None);
            while j < b.len() && depth > 0 {
                let c = b[j];
                if in_str {
                    if c == '\\' {
                        j += 1;
                    } else if c == '"' {
                        in_str = false;
                    }
                } else if c == '"' && b[j - 1] != '\'' {
                    in_str = true;
                } else if c == '(' || c == '[' || c == '{' {
                    depth += 1;
                } else if c == ')' || c == ']' || c == '}' {
                    depth -= 1;
                } else if c == ',' && depth == 1 && first_end.is_none() {
                    first_end = Some(j);
                }
                j += 1;
            }
            let end = if first_only {
                first_end.unwrap_or(j - 1)
            } else {
                j - 1
            };
            keys.extend(
                literals(&b[i + n..end].iter().collect::<String>())
                    .into_iter()
                    .filter(|s| !s.is_empty()),
            );
            i += n;
        }
        keys
    }

    fn placeholders(s: &str) -> Vec<String> {
        let mut v: Vec<String> = s
            .split('{')
            .skip(1)
            .filter_map(|p| p.split_once('}').map(|x| x.0.to_string()))
            .collect();
        v.sort();
        v.dedup();
        v
    }

    #[test]
    fn every_text_is_translated() {
        let mut keys: Vec<String> = SOURCES.iter().flat_map(|s| keys_in(s.1)).collect();
        keys.extend(
            Cmd::all()
                .flat_map(|c| [c.label(), c.group()])
                .map(String::from),
        );
        keys.extend(DYNAMIC.iter().map(|s| s.to_string()));
        // The messages of Parquet and Arrow files (bigtext::columnar).
        keys.extend(bigtext::columnar::TEXTS.iter().map(|s| s.to_string()));
        // S3's messages, translated by bigtext::s3::localize.
        keys.extend(
            bigtext::s3::texts::ALL
                .iter()
                .filter(|t| !t.is_empty())
                .map(|s| s.to_string()),
        );
        let known: HashMap<&str, &[&str; 3]> = TEXTS.iter().map(|t| (t[0], t)).collect();
        let mut missing: Vec<&String> = keys
            .iter()
            .filter(|k| !known.contains_key(k.as_str()))
            .collect();
        missing.sort();
        missing.dedup();
        assert!(
            missing.is_empty(),
            "texts without a translation: {missing:#?}"
        );
        assert!(keys.len() > 300, "the scan found only {} texts", keys.len());
    }

    #[test]
    fn translations_are_complete_and_keep_placeholders() {
        let mut seen = std::collections::HashSet::new();
        for t in TEXTS {
            assert!(seen.insert(t[0]), "duplicate entry {:?}", t[0]);
            for (i, x) in t.iter().enumerate().skip(1) {
                assert!(!x.trim().is_empty(), "{:?}: empty translation {i}", t[0]);
                assert_eq!(placeholders(x), placeholders(t[0]), "{:?} → {x:?}", t[0]);
            }
        }
    }

    #[test]
    fn every_language_has_every_text() {
        let tables: [(&str, &[(&str, &str)]); 6] = [
            ("zh", crate::app::i18n_zh::ZH),
            ("zh-TW", crate::app::i18n_zh_tw::ZH_TW),
            ("es", crate::app::i18n_es::ES),
            ("pt", crate::app::i18n_pt::PT),
            ("de", crate::app::i18n_de::DE),
            ("tr", crate::app::i18n_tr::TR),
        ];
        let english: std::collections::HashSet<&str> = TEXTS.iter().map(|t| t[0]).collect();
        for (code, table) in tables {
            let map: HashMap<&str, &str> = table.iter().copied().collect();
            assert_eq!(map.len(), table.len(), "{code}: a text is there twice");
            let mut missing: Vec<&&str> =
                english.iter().filter(|k| !map.contains_key(*k)).collect();
            missing.sort();
            assert!(
                missing.is_empty(),
                "{code}: texts without a translation: {missing:#?}"
            );
            for (k, v) in table {
                assert!(english.contains(k), "{code}: {k:?} is not an English text");
                assert!(
                    !v.trim().is_empty(),
                    "{code}: {k:?} has an empty translation"
                );
                assert_eq!(placeholders(v), placeholders(k), "{code}: {k:?} → {v:?}");
            }
        }
        for l in Lang::ALL {
            assert_eq!(Lang::from_code(l.code()), Some(l));
        }
    }

    #[test]
    fn locale_tags() {
        for (tag, l) in [
            ("zh_TW.UTF-8", Some(Lang::ZhTw)),
            ("zh-TW", Some(Lang::ZhTw)),
            ("zh-HK", Some(Lang::ZhTw)),
            ("zh-MO", Some(Lang::ZhTw)),
            ("zh-Hant", Some(Lang::ZhTw)),
            ("zh-Hant-SG", Some(Lang::ZhTw)),
            ("zh_CN.UTF-8", Some(Lang::Zh)),
            ("zh-CN", Some(Lang::Zh)),
            ("zh-SG", Some(Lang::Zh)),
            ("zh-Hans-HK", Some(Lang::Zh)),
            ("zh", Some(Lang::Zh)),
            ("de_DE.UTF-8", Some(Lang::De)),
            ("ja_JP", None),
        ] {
            assert_eq!(locale_lang(tag), l, "{tag}");
        }
    }

    #[test]
    fn lookup_and_fill() {
        set_lang(Lang::Ru);
        assert_eq!(tr("File"), "Файл");
        assert_eq!(trf("{n} lines", &[("n", "5")]), "строк: 5");
        set_lang(Lang::Uz);
        assert_eq!(tr("Not in the table"), "Not in the table");
        set_lang(Lang::En);
        assert_eq!(tr("File"), "File");
    }
}
