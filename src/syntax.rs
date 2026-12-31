use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::path::Path;

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId};
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

use crate::theme::ThemeMode;

const MAX_CACHE_ENTRIES: usize = 64;
const PLAIN_TEXT_LANGUAGE: &str = "Plain Text";

/// Parameters controlling syntax highlighting, layout wrapping, search overlays,
/// and cache lookup for a single document render.
#[derive(Debug, Clone, Copy)]
pub struct HighlightParams<'a> {
    pub doc_id: u64,
    pub revision: u64,
    pub language: &'a str,
    pub theme_mode: ThemeMode,
    pub font_size: f32,
    pub wrap_width: f32,
    pub search_query: &'a str,
    pub search_case_sensitive: bool,
    pub active_match_index: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    doc_id: u64,
    revision: u64,
    language: String,
    theme_is_dark: bool,
    font_size_bits: u32,
    wrap_width_bits: u32,
    search_query: String,
    search_case_sensitive: bool,
    active_match_index: Option<usize>,
}

impl CacheKey {
    fn from_params(params: &HighlightParams<'_>) -> Self {
        Self {
            doc_id: params.doc_id,
            revision: params.revision,
            language: params.language.to_string(),
            theme_is_dark: params.theme_mode.is_dark(),
            font_size_bits: params.font_size.to_bits(),
            wrap_width_bits: params.wrap_width.to_bits(),
            search_query: params.search_query.to_string(),
            search_case_sensitive: params.search_case_sensitive,
            active_match_index: params.active_match_index,
        }
    }
}

/// Syntax highlighter backed by `syntect` with a bounded FIFO `LayoutJob` cache
/// so unchanged frames (scrolling, hovering) avoid re-highlighting.
pub struct SyntaxHighlighter {
    syntax_set: SyntaxSet,
    theme_set: ThemeSet,
    cache: HashMap<CacheKey, LayoutJob>,
    cache_order: VecDeque<CacheKey>,
}

impl Default for SyntaxHighlighter {
    fn default() -> Self {
        Self::new()
    }
}

impl SyntaxHighlighter {
    pub fn new() -> Self {
        Self {
            syntax_set: SyntaxSet::load_defaults_newlines(),
            theme_set: ThemeSet::load_defaults(),
            cache: HashMap::new(),
            cache_order: VecDeque::new(),
        }
    }

    /// Detects the best matching `syntect` syntax name for a file path.
    /// Returns `"Plain Text"` when the path is `None` or unrecognized.
    pub fn detect_language(&self, path: Option<&Path>) -> String {
        let Some(path) = path else {
            return PLAIN_TEXT_LANGUAGE.to_string();
        };

        if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
            let lower = file_name.to_ascii_lowercase();
            match lower.as_str() {
                "makefile" | "gnumakefile" => {
                    return self.first_available_syntax(&["Makefile"], &["mk", "mak"]);
                }
                "dockerfile" => {
                    return self
                        .first_available_syntax(&["Dockerfile", "Bourne Again Shell (bash)"], &["sh"]);
                }
                "cargo.toml" | "cargo.lock" => {
                    return self.first_available_syntax(&["TOML", "INI", "YAML"], &["toml", "ini", "yaml"]);
                }
                ".gitignore" | ".gitattributes" | ".editorconfig" => {
                    return self.first_available_syntax(
                        &["Git Ignore", "INI", "Bourne Again Shell (bash)"],
                        &["ini", "sh"],
                    );
                }
                "cmakelists.txt" => {
                    return self.first_available_syntax(
                        &["CMake", "Makefile", "Bourne Again Shell (bash)"],
                        &["cmake", "mk", "sh"],
                    );
                }
                ".env" | ".bashrc" | ".bash_profile" | ".zshrc" | ".profile" => {
                    return self.first_available_syntax(&["Bourne Again Shell (bash)"], &["sh"]);
                }
                _ => {}
            }
        }

        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            return PLAIN_TEXT_LANGUAGE.to_string();
        };
        let ext_lower = ext.to_ascii_lowercase();

        // Syntect's default dump does not include TypeScript or several modern JS extensions;
        // check fallback names first for extensions that are missing or ambiguous.
        match ext_lower.as_str() {
            "ts" | "tsx" | "mts" | "cts" => {
                return self.first_available_syntax(
                    &["TypeScript", "TypeScriptReact", "JavaScript"],
                    &["ts", "js"],
                );
            }
            "jsx" | "mjs" | "cjs" => {
                return self.first_available_syntax(&["JavaScript (Babel)", "JavaScript"], &["js"]);
            }
            "toml" => {
                return self.first_available_syntax(&["TOML", "INI", "YAML"], &["toml", "ini", "yaml"]);
            }
            "jsonc" | "json5" => {
                return self.first_available_syntax(&["JSON", "JavaScript"], &["json", "js"]);
            }
            "zsh" | "fish" | "env" => {
                return self.first_available_syntax(&["Bourne Again Shell (bash)"], &["sh"]);
            }
            "scss" | "sass" | "less" => {
                return self.first_available_syntax(&["SCSS", "CSS"], &["scss", "css"]);
            }
            "md" | "markdown" | "mdx" => {
                return self.first_available_syntax(&["Markdown"], &["md"]);
            }
            "rs" => return self.first_available_syntax(&["Rust"], &["rs"]),
            "py" | "pyi" | "pyw" => return self.first_available_syntax(&["Python"], &["py"]),
            "js" => return self.first_available_syntax(&["JavaScript"], &["js"]),
            "json" | "webmanifest" => return self.first_available_syntax(&["JSON"], &["json"]),
            "htm" | "html" | "xhtml" => return self.first_available_syntax(&["HTML"], &["html"]),
            "css" => return self.first_available_syntax(&["CSS"], &["css"]),
            "yml" | "yaml" => return self.first_available_syntax(&["YAML"], &["yaml"]),
            "xml" | "svg" => return self.first_available_syntax(&["XML", "HTML"], &["xml", "html"]),
            "ini" | "cfg" | "conf" => {
                return self.first_available_syntax(&["INI", "YAML"], &["ini", "yaml"]);
            }
            "cmake" => {
                return self.first_available_syntax(
                    &["CMake", "Makefile", "Bourne Again Shell (bash)"],
                    &["cmake", "mk", "sh"],
                );
            }
            "dockerfile" => {
                return self
                    .first_available_syntax(&["Dockerfile", "Bourne Again Shell (bash)"], &["sh"]);
            }
            _ => {}
        }

        if let Some(syntax) = self
            .syntax_set
            .find_syntax_by_extension(ext)
            .or_else(|| self.syntax_set.find_syntax_by_extension(&ext_lower))
        {
            return syntax.name.clone();
        }

        PLAIN_TEXT_LANGUAGE.to_string()
    }

    /// Highlights `text` into an `egui::text::LayoutJob`, overlaying search match backgrounds.
    /// Results are cached up to `MAX_CACHE_ENTRIES` entries.
    pub fn highlight_layout_job(&mut self, params: HighlightParams<'_>, text: &str) -> LayoutJob {
        if text.is_empty() {
            let mut job = LayoutJob::default();
            job.wrap.max_width = params.wrap_width;
            return job;
        }

        let key = CacheKey::from_params(&params);
        if let Some(cached) = self.cache.get(&key) {
            return cached.clone();
        }

        let job = self.build_layout_job(&params, text);
        self.insert_cache(key, job.clone());
        job
    }

    #[cfg(test)]
    pub(crate) fn cache_len(&self) -> usize {
        self.cache.len()
    }

    fn first_available_syntax(&self, names: &[&str], extensions: &[&str]) -> String {
        for name in names {
            if let Some(syntax) = self.syntax_set.find_syntax_by_name(name) {
                return syntax.name.clone();
            }
        }
        for ext in extensions {
            if let Some(syntax) = self.syntax_set.find_syntax_by_extension(ext) {
                return syntax.name.clone();
            }
        }
        PLAIN_TEXT_LANGUAGE.to_string()
    }

    fn build_layout_job(&self, params: &HighlightParams<'_>, text: &str) -> LayoutJob {
        let palette = params.theme_mode.palette();
        let matches = find_matches(text, params.search_query, params.search_case_sensitive);

        let mut job = LayoutJob::default();
        job.wrap.max_width = params.wrap_width;

        let mut emitter = SpanEmitter {
            job,
            matches: &matches,
            match_cursor: 0,
            offset: 0,
            active_match_index: params.active_match_index,
            font_size: params.font_size,
            search_match_bg: palette.bg_search_match,
            search_current_bg: palette.bg_search_current,
        };

        let syntax = self
            .syntax_set
            .find_syntax_by_name(params.language)
            .unwrap_or_else(|| self.syntax_set.find_syntax_plain_text());

        let theme = self
            .theme_set
            .themes
            .get(params.theme_mode.syntect_theme_name())
            .or_else(|| self.theme_set.themes.values().next());

        let Some(theme) = theme else {
            emitter.push_span(text, palette.text_primary);
            return emitter.job;
        };

        let mut highlighter = HighlightLines::new(syntax, theme);
        for line in LinesWithEndings::from(text) {
            match highlighter.highlight_line(line, &self.syntax_set) {
                Ok(ranges) => {
                    for (style, segment) in ranges {
                        if segment.is_empty() {
                            continue;
                        }
                        let fg = Color32::from_rgb(
                            style.foreground.r,
                            style.foreground.g,
                            style.foreground.b,
                        );
                        emitter.push_span(segment, fg);
                    }
                }
                Err(_) => {
                    emitter.push_span(line, palette.text_primary);
                }
            }
        }

        emitter.job
    }

    fn insert_cache(&mut self, key: CacheKey, job: LayoutJob) {
        if !self.cache.contains_key(&key) {
            while self.cache.len() >= MAX_CACHE_ENTRIES {
                if let Some(oldest) = self.cache_order.pop_front() {
                    self.cache.remove(&oldest);
                } else {
                    self.cache.clear();
                    break;
                }
            }
            self.cache_order.push_back(key.clone());
        }
        self.cache.insert(key, job);
    }
}

struct SpanEmitter<'a> {
    job: LayoutJob,
    matches: &'a [Range<usize>],
    match_cursor: usize,
    offset: usize,
    active_match_index: Option<usize>,
    font_size: f32,
    search_match_bg: Color32,
    search_current_bg: Color32,
}

impl SpanEmitter<'_> {
    fn push_span(&mut self, segment: &str, fg: Color32) {
        if segment.is_empty() {
            return;
        }

        let span_start = self.offset;
        let span_end = span_start + segment.len();

        let mut pos = span_start;
        while pos < span_end {
            while self.match_cursor < self.matches.len()
                && self.matches[self.match_cursor].end <= pos
            {
                self.match_cursor += 1;
            }

            if self.match_cursor < self.matches.len()
                && self.matches[self.match_cursor].start < span_end
            {
                let m = &self.matches[self.match_cursor];
                if pos < m.start {
                    self.append_slice(segment, span_start, pos, m.start, fg, Color32::TRANSPARENT);
                    pos = m.start;
                }

                let hl_end = m.end.min(span_end);
                if pos < hl_end {
                    let bg = if self.active_match_index == Some(self.match_cursor) {
                        self.search_current_bg
                    } else {
                        self.search_match_bg
                    };
                    self.append_slice(segment, span_start, pos, hl_end, fg, bg);
                    pos = hl_end;
                }

                if m.end <= span_end {
                    self.match_cursor += 1;
                }
            } else {
                self.append_slice(segment, span_start, pos, span_end, fg, Color32::TRANSPARENT);
                pos = span_end;
            }
        }

        self.offset = span_end;
    }

    fn append_slice(
        &mut self,
        segment: &str,
        span_start: usize,
        start: usize,
        end: usize,
        fg: Color32,
        bg: Color32,
    ) {
        if start >= end {
            return;
        }
        let local_start = start - span_start;
        let local_end = end - span_start;
        let mut format = TextFormat::simple(FontId::monospace(self.font_size), fg);
        // Leave normal spans transparent so the editor's active line and selection backgrounds show through.
        format.background = bg;
        self.job.append(&segment[local_start..local_end], 0.0, format);
    }
}

/// Finds non-overlapping UTF-8-safe byte ranges matching `query` inside `text` in ascending order.
pub fn find_matches(text: &str, query: &str, case_sensitive: bool) -> Vec<Range<usize>> {
    if text.is_empty() || query.is_empty() {
        return Vec::new();
    }

    let mut matches = Vec::new();
    if case_sensitive {
        let mut pos = 0;
        while let Some(rel) = text[pos..].find(query) {
            let start = pos + rel;
            let end = start + query.len();
            matches.push(start..end);
            pos = end;
        }
        return matches;
    }

    let needle: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    if needle.is_empty() {
        return Vec::new();
    }

    let mut byte_pos = 0;
    while byte_pos < text.len() {
        if let Some(match_end) = match_case_insensitive_at(text, byte_pos, &needle) {
            matches.push(byte_pos..match_end);
            byte_pos = match_end;
        } else {
            let Some(ch) = text[byte_pos..].chars().next() else {
                break;
            };
            byte_pos += ch.len_utf8();
        }
    }

    matches
}

fn match_case_insensitive_at(text: &str, start: usize, needle: &[char]) -> Option<usize> {
    let mut needle_idx = 0;
    for (rel_idx, ch) in text[start..].char_indices() {
        for lc in ch.to_lowercase() {
            if needle_idx >= needle.len() || lc != needle[needle_idx] {
                return None;
            }
            needle_idx += 1;
        }
        if needle_idx == needle.len() {
            return Some(start + rel_idx + ch.len_utf8());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn default_params<'a>(language: &'a str) -> HighlightParams<'a> {
        HighlightParams {
            doc_id: 1,
            revision: 1,
            language,
            theme_mode: ThemeMode::Dark,
            font_size: 14.0,
            wrap_width: f32::INFINITY,
            search_query: "",
            search_case_sensitive: false,
            active_match_index: None,
        }
    }

    #[test]
    fn detect_language_extensions_and_special_filenames() {
        let highlighter = SyntaxHighlighter::new();

        assert_eq!(highlighter.detect_language(Some(Path::new("src/main.rs"))), "Rust");
        assert_eq!(highlighter.detect_language(Some(Path::new("script.py"))), "Python");
        assert_eq!(highlighter.detect_language(Some(Path::new("app.js"))), "JavaScript");
        assert_eq!(highlighter.detect_language(Some(Path::new("data.json"))), "JSON");
        assert_eq!(highlighter.detect_language(Some(Path::new("README.md"))), "Markdown");
        assert_eq!(highlighter.detect_language(Some(Path::new("index.html"))), "HTML");
        assert_eq!(highlighter.detect_language(Some(Path::new("style.css"))), "CSS");
        assert_eq!(highlighter.detect_language(Some(Path::new("Makefile"))), "Makefile");

        // Fallback-supported languages should resolve to a syntax rather than plain text.
        assert_ne!(
            highlighter.detect_language(Some(Path::new("Cargo.toml"))),
            PLAIN_TEXT_LANGUAGE
        );
        assert_ne!(
            highlighter.detect_language(Some(Path::new("app.ts"))),
            PLAIN_TEXT_LANGUAGE
        );
        assert_ne!(
            highlighter.detect_language(Some(Path::new("Dockerfile"))),
            PLAIN_TEXT_LANGUAGE
        );

        assert_eq!(
            highlighter.detect_language(Some(Path::new("notes.unknownext123"))),
            PLAIN_TEXT_LANGUAGE
        );
        assert_eq!(highlighter.detect_language(None), PLAIN_TEXT_LANGUAGE);
    }

    #[test]
    fn rust_highlighting_produces_multiple_foreground_colors() {
        let mut highlighter = SyntaxHighlighter::new();
        let code = r#"// Greeting comment
fn main() -> usize {
    let message: &str = "hello";
    let count = 42;
    println!("{} {}", message, count);
    count
}
"#;
        let job = highlighter.highlight_layout_job(default_params("Rust"), code);
        assert_eq!(job.text, code);

        let colors: HashSet<Color32> = job.sections.iter().map(|s| s.format.color).collect();
        assert!(
            colors.len() >= 4,
            "expected at least 4 distinct Rust syntax colors, got {}: {:?}",
            colors.len(),
            colors
        );
        assert!(
            job.sections
                .iter()
                .all(|s| s.format.background == Color32::TRANSPARENT),
            "normal highlighted spans must keep transparent backgrounds"
        );
    }

    #[test]
    fn find_matches_ascii_and_empty_and_non_overlapping() {
        assert!(find_matches("hello", "", false).is_empty());
        assert!(find_matches("", "hello", false).is_empty());
        assert!(find_matches("", "", true).is_empty());

        assert_eq!(find_matches("Foo foo FOO", "foo", true), vec![4..7]);
        assert_eq!(
            find_matches("Foo foo FOO", "foo", false),
            vec![0..3, 4..7, 8..11]
        );
        assert_eq!(find_matches("aaaa", "aa", false), vec![0..2, 2..4]);
        assert_eq!(find_matches("aaa", "aa", true), vec![0..2]);
    }

    #[test]
    fn find_matches_vietnamese_unicode_case_insensitive() {
        let text = "Tiếng Việt - Đường phố - Ệ và ệ";

        let viet = find_matches(text, "việt", false);
        assert_eq!(viet.len(), 1);
        assert_eq!(&text[viet[0].clone()], "Việt");
        assert!(text.is_char_boundary(viet[0].start));
        assert!(text.is_char_boundary(viet[0].end));

        let duong = find_matches(text, "đường", false);
        assert_eq!(duong.len(), 1);
        assert_eq!(&text[duong[0].clone()], "Đường");
        assert!(text.is_char_boundary(duong[0].start));
        assert!(text.is_char_boundary(duong[0].end));

        let e_dot = find_matches(text, "ệ", false);
        assert_eq!(e_dot.len(), 3);
        let matched_slices: Vec<&str> = e_dot.iter().map(|r| &text[r.clone()]).collect();
        assert_eq!(matched_slices, vec!["ệ", "Ệ", "ệ"]);
        for r in e_dot {
            assert!(text.is_char_boundary(r.start));
            assert!(text.is_char_boundary(r.end));
        }

        // Expanding lowercase char ('İ' -> 'i' + '\u{0307}') must never misalign offsets
        // or falsely match only part of the source character.
        let turkish = "İzmir i";
        assert_eq!(find_matches(turkish, "i", false), vec![4..5, 7..8]);
        assert_eq!(find_matches(turkish, "i\u{0307}", false), vec![0..2]);
    }

    #[test]
    fn search_overlay_splits_spans_cleanly_on_utf8_boundaries() {
        let mut highlighter = SyntaxHighlighter::new();
        let text = "let s = \"Tiếng Việt\"; // Đường Việt\n";
        let palette = ThemeMode::Dark.palette();

        let params = HighlightParams {
            doc_id: 7,
            revision: 3,
            language: "Rust",
            theme_mode: ThemeMode::Dark,
            font_size: 14.0,
            wrap_width: f32::INFINITY,
            search_query: "việt",
            search_case_sensitive: false,
            active_match_index: Some(1),
        };
        let job = highlighter.highlight_layout_job(params, text);
        assert_eq!(job.text, text);

        let mut cursor = 0usize;
        for section in &job.sections {
            let range = &section.byte_range;
            assert_eq!(range.start, cursor, "sections must be contiguous and non-overlapping");
            assert!(range.start < range.end, "sections must be non-empty");
            assert!(range.end <= job.text.len());
            assert!(job.text.is_char_boundary(range.start));
            assert!(job.text.is_char_boundary(range.end));
            cursor = range.end;
        }
        assert_eq!(cursor, job.text.len());

        let matches = find_matches(text, "việt", false);
        assert_eq!(matches.len(), 2);

        for section in &job.sections {
            let range = &section.byte_range;
            if range.start >= matches[0].start && range.end <= matches[0].end {
                assert_eq!(section.format.background, palette.bg_search_match);
            } else if range.start >= matches[1].start && range.end <= matches[1].end {
                assert_eq!(section.format.background, palette.bg_search_current);
            } else {
                assert_eq!(section.format.background, Color32::TRANSPARENT);
            }
        }
    }

    #[test]
    fn empty_text_highlighting_does_not_panic() {
        let mut highlighter = SyntaxHighlighter::new();
        let params = HighlightParams {
            wrap_width: 320.0,
            search_query: "abc",
            active_match_index: Some(0),
            ..default_params("Rust")
        };
        let job = highlighter.highlight_layout_job(params, "");
        assert!(job.text.is_empty());
        assert!(job.sections.is_empty());
        assert_eq!(job.wrap.max_width, 320.0);
        assert_eq!(highlighter.cache_len(), 0);
    }

    #[test]
    fn cache_reuses_identical_entries_and_evicts_at_limit() {
        let mut highlighter = SyntaxHighlighter::new();
        let params = default_params("Rust");

        let first = highlighter.highlight_layout_job(params, "fn a() {}");
        assert_eq!(highlighter.cache_len(), 1);
        let second = highlighter.highlight_layout_job(params, "fn a() {}");
        assert_eq!(highlighter.cache_len(), 1);
        assert_eq!(first.text, second.text);
        assert_eq!(first.sections.len(), second.sections.len());

        for rev in 0..(MAX_CACHE_ENTRIES as u64 + 10) {
            let p = HighlightParams {
                revision: rev,
                ..default_params("Rust")
            };
            highlighter.highlight_layout_job(p, "fn a() {}");
        }
        assert_eq!(highlighter.cache_len(), MAX_CACHE_ENTRIES);
    }

    #[test]
    fn search_overlay_spans_across_syntax_tokens() {
        let mut highlighter = SyntaxHighlighter::new();
        let text = "fn main() {}\n";
        let palette = ThemeMode::Dark.palette();

        let params = HighlightParams {
            search_query: "fn main",
            active_match_index: Some(0),
            ..default_params("Rust")
        };
        let job = highlighter.highlight_layout_job(params, text);
        assert_eq!(job.text, text);

        let match_range = 0.."fn main".len();
        let matched_sections: Vec<_> = job
            .sections
            .iter()
            .filter(|s| s.byte_range.start < match_range.end)
            .collect();

        assert!(
            matched_sections.len() >= 2,
            "expected match across multiple syntax tokens"
        );
        let distinct_fg: HashSet<Color32> =
            matched_sections.iter().map(|s| s.format.color).collect();
        assert!(distinct_fg.len() >= 2, "must preserve token foreground colors");
        for section in matched_sections {
            assert_eq!(section.format.background, palette.bg_search_current);
        }
    }
}
