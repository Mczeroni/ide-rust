use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use egui::text::{CCursor, CCursorRange};
use egui::{Align, Align2, Color32, CornerRadius, FontId, Key, Pos2, Rect, ScrollArea, Shape, TextEdit, Vec2};

use crate::fs_tree::{read_text_file, write_text_file};
use crate::syntax::{find_matches, HighlightParams, SyntaxHighlighter};
use crate::theme::ThemeMode;

const DEFAULT_FONT_SIZE: f32 = 14.0;
const MIN_FONT_SIZE: f32 = 10.0;
const MAX_FONT_SIZE: f32 = 28.0;
const FONT_SIZE_STEP: f32 = 1.0;

pub struct Document {
    pub id: u64,
    pub path: Option<PathBuf>,
    pub title: String,
    pub content: String,
    pub saved_content: String,
    pub revision: u64,
    pub language: String,
    pub crlf: bool,
    /// 1-based cursor line.
    pub cursor_line: usize,
    /// 1-based cursor column.
    pub cursor_col: usize,
}

impl Document {
    pub fn is_dirty(&self) -> bool {
        self.content != self.saved_content
    }

    pub fn mark_saved(&mut self) {
        self.saved_content = self.content.clone();
    }

    /// Counts logical lines: an empty buffer has 1 line, and a trailing `\n` adds an empty last line.
    pub fn line_count(&self) -> usize {
        self.content.bytes().filter(|&b| b == b'\n').count() + 1
    }
}

#[derive(Debug, Default)]
pub struct FindState {
    pub open: bool,
    pub query: String,
    pub case_sensitive: bool,
    pub matches: Vec<std::ops::Range<usize>>,
    pub current_match: usize,
    pub request_focus: bool,
    pub scroll_to_match: bool,
}

#[derive(Debug, Default)]
pub struct GoToLineState {
    pub open: bool,
    pub input: String,
    pub request_focus: bool,
}

pub struct EditorState {
    pub tabs: Vec<Document>,
    pub active_tab: Option<usize>,
    pub font_size: f32,
    pub word_wrap: bool,
    pub find: FindState,
    pub goto_line: GoToLineState,
    pub pending_cursor_char_index: Option<usize>,
    next_id: u64,
    untitled_counter: usize,
    layout_hashes: HashMap<u64, u64>,
}

impl Default for EditorState {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorState {
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            active_tab: None,
            font_size: DEFAULT_FONT_SIZE,
            word_wrap: false,
            find: FindState::default(),
            goto_line: GoToLineState::default(),
            pending_cursor_char_index: None,
            next_id: 1,
            untitled_counter: 0,
            layout_hashes: HashMap::new(),
        }
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        id
    }

    pub fn open_file(
        &mut self,
        path: PathBuf,
        highlighter: &SyntaxHighlighter,
    ) -> Result<(), String> {
        if let Some(existing_idx) = self
            .tabs
            .iter()
            .position(|doc| doc.path.as_deref() == Some(path.as_path()))
        {
            self.active_tab = Some(existing_idx);
            if self.find.open {
                self.refresh_find_matches();
            }
            return Ok(());
        }

        let (content, crlf) = read_text_file(&path)?;
        let language = highlighter.detect_language(Some(&path));
        let title = display_title_for_path(&path);
        let id = self.alloc_id();
        let saved_content = content.clone();

        self.tabs.push(Document {
            id,
            path: Some(path),
            title,
            content,
            saved_content,
            revision: 0,
            language,
            crlf,
            cursor_line: 1,
            cursor_col: 1,
        });
        self.active_tab = Some(self.tabs.len() - 1);
        self.pending_cursor_char_index = None;

        if self.find.open {
            self.refresh_find_matches();
        }
        Ok(())
    }

    pub fn new_untitled(&mut self) {
        self.untitled_counter += 1;
        let title = format!("Untitled-{}", self.untitled_counter);
        let id = self.alloc_id();

        self.tabs.push(Document {
            id,
            path: None,
            title,
            content: String::new(),
            saved_content: String::new(),
            revision: 0,
            language: "Plain Text".to_string(),
            crlf: false,
            cursor_line: 1,
            cursor_col: 1,
        });
        self.active_tab = Some(self.tabs.len() - 1);
        self.pending_cursor_char_index = None;

        if self.find.open {
            self.refresh_find_matches();
        }
    }

    pub fn active_doc(&self) -> Option<&Document> {
        self.active_tab.and_then(|idx| self.tabs.get(idx))
    }

    pub fn active_doc_mut(&mut self) -> Option<&mut Document> {
        self.active_tab.and_then(|idx| self.tabs.get_mut(idx))
    }

    pub fn save_active(&mut self) -> Result<Option<PathBuf>, String> {
        match self.active_tab {
            Some(idx) => self.save_tab(idx),
            None => Ok(None),
        }
    }

    pub fn save_tab(&mut self, idx: usize) -> Result<Option<PathBuf>, String> {
        let Some(doc) = self.tabs.get_mut(idx) else {
            return Ok(None);
        };
        let Some(path) = doc.path.clone() else {
            return Ok(None);
        };
        write_text_file(&path, &doc.content, doc.crlf)?;
        doc.mark_saved();
        Ok(Some(path))
    }

    pub fn save_tab_as(
        &mut self,
        idx: usize,
        path: PathBuf,
        highlighter: &SyntaxHighlighter,
    ) -> Result<PathBuf, String> {
        let Some(doc) = self.tabs.get_mut(idx) else {
            return Err("Tab does not exist".to_string());
        };
        write_text_file(&path, &doc.content, doc.crlf)?;
        doc.title = display_title_for_path(&path);
        doc.language = highlighter.detect_language(Some(&path));
        doc.path = Some(path.clone());
        doc.revision = doc.revision.wrapping_add(1);
        doc.mark_saved();
        Ok(path)
    }

    pub fn save_all(&mut self) -> Result<usize, String> {
        let mut saved = 0usize;
        for idx in 0..self.tabs.len() {
            if self.tabs[idx].is_dirty() && self.tabs[idx].path.is_some() {
                self.save_tab(idx)?;
                saved += 1;
            }
        }
        Ok(saved)
    }

    pub fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        let removed = self.tabs.remove(idx);
        self.layout_hashes.remove(&removed.id);

        let prev_active = self.active_tab;
        self.active_tab = if self.tabs.is_empty() {
            None
        } else {
            prev_active.map(|active| {
                if idx < active {
                    active - 1
                } else {
                    active.min(self.tabs.len() - 1)
                }
            })
        };

        if prev_active == Some(idx) {
            self.pending_cursor_char_index = None;
        }
        if self.find.open {
            self.refresh_find_matches();
        }
    }

    pub fn cycle_tab(&mut self, forward: bool) {
        let len = self.tabs.len();
        if len == 0 {
            return;
        }
        let current = self.active_tab.unwrap_or(0).min(len - 1);
        let next = if forward {
            (current + 1) % len
        } else {
            (current + len - 1) % len
        };
        self.active_tab = Some(next);
        self.pending_cursor_char_index = None;

        if self.find.open {
            self.refresh_find_matches();
        }
    }

    pub fn update_paths_after_rename(
        &mut self,
        old_path: &Path,
        new_path: &Path,
        highlighter: &SyntaxHighlighter,
    ) {
        for doc in &mut self.tabs {
            let Some(current_path) = doc.path.as_deref() else {
                continue;
            };
            let updated_path = if current_path == old_path {
                Some(new_path.to_path_buf())
            } else {
                current_path
                    .strip_prefix(old_path)
                    .ok()
                    .map(|rel| new_path.join(rel))
            };
            if let Some(new_doc_path) = updated_path {
                doc.title = display_title_for_path(&new_doc_path);
                doc.language = highlighter.detect_language(Some(&new_doc_path));
                doc.path = Some(new_doc_path);
                doc.revision = doc.revision.wrapping_add(1);
            }
        }
    }

    pub fn handle_deleted_path(&mut self, deleted_path: &Path) {
        let prev_active = self.active_tab;
        let mut new_active = None;
        let mut old_tabs = std::mem::take(&mut self.tabs);
        let mut kept = Vec::with_capacity(old_tabs.len());

        for (idx, mut doc) in old_tabs.drain(..).enumerate() {
            let matches = doc
                .path
                .as_deref()
                .is_some_and(|p| p == deleted_path || p.starts_with(deleted_path));
            if matches && !doc.is_dirty() {
                self.layout_hashes.remove(&doc.id);
                continue;
            }
            if matches {
                doc.path = None;
            }
            if prev_active == Some(idx) {
                new_active = Some(kept.len());
            }
            kept.push(doc);
        }

        self.tabs = kept;
        let active_was_removed = prev_active.is_some() && new_active.is_none();
        self.active_tab = if self.tabs.is_empty() {
            None
        } else if new_active.is_some() {
            new_active
        } else {
            prev_active.map(|idx| idx.min(self.tabs.len() - 1))
        };

        if active_was_removed {
            self.pending_cursor_char_index = None;
        }
        if self.find.open {
            self.refresh_find_matches();
        }
    }

    pub fn refresh_find_matches(&mut self) {
        if let Some(doc) = self.active_doc() {
            let matches = find_matches(&doc.content, &self.find.query, self.find.case_sensitive);
            if matches.is_empty() || self.find.current_match >= matches.len() {
                self.find.current_match = 0;
            }
            self.find.matches = matches;
        } else {
            self.find.matches.clear();
            self.find.current_match = 0;
        }
    }

    pub fn next_match(&mut self) {
        let len = self.find.matches.len();
        if len == 0 {
            return;
        }
        self.find.current_match = (self.find.current_match + 1) % len;
        self.queue_scroll_to_current_match();
    }

    pub fn prev_match(&mut self) {
        let len = self.find.matches.len();
        if len == 0 {
            return;
        }
        self.find.current_match = (self.find.current_match + len - 1) % len;
        self.queue_scroll_to_current_match();
    }

    fn queue_scroll_to_current_match(&mut self) {
        let Some(range) = self.find.matches.get(self.find.current_match) else {
            return;
        };
        let Some(doc) = self.active_doc() else {
            return;
        };
        let char_idx = byte_idx_to_char_idx(&doc.content, range.start);
        self.pending_cursor_char_index = Some(char_idx);
        self.find.scroll_to_match = true;
    }

    pub fn jump_to_line(&mut self, line_1based: usize) {
        let Some(doc) = self.active_doc_mut() else {
            return;
        };
        let target_line = line_1based.clamp(1, doc.line_count());
        let char_idx = char_index_from_line(&doc.content, target_line);
        doc.cursor_line = target_line;
        doc.cursor_col = 1;
        self.pending_cursor_char_index = Some(char_idx);
    }

    pub fn has_unsaved_changes(&self) -> bool {
        self.tabs.iter().any(Document::is_dirty)
    }

    pub fn zoom_in(&mut self) {
        self.font_size = (self.font_size + FONT_SIZE_STEP).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
    }

    pub fn zoom_out(&mut self) {
        self.font_size = (self.font_size - FONT_SIZE_STEP).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
    }

    pub fn zoom_reset(&mut self) {
        self.font_size = DEFAULT_FONT_SIZE;
    }

    pub fn show_editor(
        &mut self,
        ui: &mut egui::Ui,
        highlighter: &mut SyntaxHighlighter,
        theme: ThemeMode,
        modal_open: bool,
    ) {
        let Some(active_idx) = self.active_tab.filter(|&idx| idx < self.tabs.len()) else {
            return;
        };

        let palette = theme.palette();
        let font_size = self.font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        let font_id = FontId::monospace(font_size);
        let word_wrap = self.word_wrap;
        let find_open = self.find.open;
        let goto_open = self.goto_line.open;
        let search_query = if find_open {
            self.find.query.as_str()
        } else {
            ""
        };
        let search_case_sensitive = find_open && self.find.case_sensitive;
        let active_match_index = if find_open && !self.find.matches.is_empty() {
            Some(self.find.current_match.min(self.find.matches.len() - 1))
        } else {
            None
        };

        let doc_id = self.tabs[active_idx].id;
        let editor_id = egui::Id::new(("editor_text", doc_id));

        let editor_has_focus = ui.ctx().memory(|m| m.has_focus(editor_id));
        if editor_has_focus && !modal_open && !find_open && !goto_open {
            let indent = indent_for_language(&self.tabs[active_idx].language);
            ui.ctx().input_mut(|i| {
                for event in &mut i.events {
                    if let egui::Event::Key {
                        key: Key::Tab,
                        pressed: true,
                        modifiers,
                        ..
                    } = event
                    {
                        if modifiers.is_none() {
                            *event = egui::Event::Text(indent.to_string());
                        }
                    }
                }
            });
        }

        let mut text_changed = false;
        let mut bumped_in_layouter = false;
        let mut pending_cursor = self.pending_cursor_char_index.take();
        let scroll_to_match = self.find.scroll_to_match;
        self.find.scroll_to_match = false;
        let fallback_match_start = if scroll_to_match && pending_cursor.is_none() {
            self.find
                .matches
                .get(self.find.current_match)
                .map(|r| r.start)
        } else {
            None
        };

        let prev_layout_hash = self.layout_hashes.get(&doc_id).copied();
        let mut next_layout_hash = prev_layout_hash;

        ScrollArea::both()
            .auto_shrink([false, false])
            .id_salt(("editor_scroll", doc_id))
            .show(ui, |ui| {
                let doc = &mut self.tabs[active_idx];
                let available = ui.available_size();
                let line_count = doc.line_count();
                let digits = line_count.to_string().len().max(3);

                let (char_width, row_height) = ui.fonts_mut(|f| {
                    let w = f.glyph_width(&font_id, '0').max(1.0);
                    let h = f.row_height(&font_id).max(font_size);
                    (w, h)
                });

                let gutter_pad_x = 12.0;
                let editor_pad_left = 10.0;
                let gutter_width = (digits as f32 * char_width + gutter_pad_x * 2.0).ceil();
                let editor_area_width =
                    (available.x - gutter_width - editor_pad_left - 8.0).max(120.0);
                let wrap_width = if word_wrap {
                    editor_area_width
                } else {
                    f32::INFINITY
                };
                let desired_width = if word_wrap {
                    editor_area_width
                } else {
                    let max_line_chars = doc
                        .content
                        .split('\n')
                        .map(|line| line.chars().count())
                        .max()
                        .unwrap_or(0);
                    let content_width = max_line_chars as f32 * char_width + 32.0;
                    content_width.max(editor_area_width)
                };
                let visible_min_rows = ((available.y / row_height).ceil() as usize).max(1);

                // Reserve paint slots behind TextEdit so gutter & active-line fill never cover text.
                let gutter_bg_shape = ui.painter().add(Shape::Noop);
                let active_line_shape = ui.painter().add(Shape::Noop);
                let gutter_border_shape = ui.painter().add(Shape::Noop);

                let doc_language = doc.language.as_str();
                let doc_revision = &mut doc.revision;
                let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap_width: f32| {
                    let text_str = buf.as_str();
                    let current_hash = hash_str(text_str);
                    if let Some(prev_h) = next_layout_hash {
                        if prev_h != current_hash {
                            *doc_revision = doc_revision.wrapping_add(1);
                            bumped_in_layouter = true;
                        }
                    }
                    next_layout_hash = Some(current_hash);

                    let params = HighlightParams {
                        doc_id,
                        revision: *doc_revision,
                        language: doc_language,
                        theme_mode: theme,
                        font_size,
                        wrap_width,
                        search_query,
                        search_case_sensitive,
                        active_match_index,
                    };
                    let job = highlighter.highlight_layout_job(params, text_str);
                    ui.fonts_mut(|f| f.layout_job(job))
                };

                let row_origin = ui.cursor().min;
                let mut output = ui
                    .horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.allocate_space(Vec2::new(gutter_width + editor_pad_left, 0.0));

                        TextEdit::multiline(&mut doc.content)
                            .id(editor_id)
                            .frame(false)
                            .code_editor()
                            .lock_focus(true)
                            .font(font_id.clone())
                            .desired_width(desired_width)
                            .desired_rows(visible_min_rows)
                            .margin(egui::Margin::symmetric(0, 4))
                            .layouter(&mut layouter)
                            .show(ui)
                    })
                    .inner;

                text_changed = output.response.changed();
                if text_changed && !bumped_in_layouter {
                    doc.revision = doc.revision.wrapping_add(1);
                }

                if pending_cursor.is_none() {
                    if let Some(match_byte_start) = fallback_match_start {
                        pending_cursor = Some(byte_idx_to_char_idx(&doc.content, match_byte_start));
                    }
                }

                let mut active_cursor_char_idx = output
                    .cursor_range
                    .map(|range| range.primary.index);

                if let Some(target_char_idx) = pending_cursor {
                    let max_char_idx = doc.content.chars().count();
                    let clamped_idx = target_char_idx.min(max_char_idx);
                    let ccursor = CCursor::new(clamped_idx);
                    output
                        .state
                        .cursor
                        .set_char_range(Some(CCursorRange::one(ccursor)));
                    output.state.store(ui.ctx(), editor_id);
                    active_cursor_char_idx = Some(clamped_idx);

                    if !find_open && !goto_open && !modal_open {
                        ui.memory_mut(|m| m.request_focus(editor_id));
                    }

                    let cursor_rect = output
                        .galley
                        .pos_from_cursor(ccursor)
                        .translate(output.galley_pos.to_vec2());
                    ui.scroll_to_rect(cursor_rect.expand(4.0), Some(Align::Center));
                }

                if let Some(char_idx) = active_cursor_char_idx {
                    let (line, col) = line_col_from_char_index(&doc.content, char_idx);
                    doc.cursor_line = line;
                    doc.cursor_col = col;
                }

                let gutter_left = row_origin.x;
                let gutter_right = gutter_left + gutter_width;
                let content_top = row_origin.y.min(output.galley_pos.y);
                let content_bottom = (output.galley_pos.y + output.galley.size().y)
                    .max(content_top + available.y)
                    .max(output.response.rect.bottom());
                let editor_right = output
                    .response
                    .rect
                    .right()
                    .max(output.galley_pos.x + output.galley.size().x)
                    .max(gutter_right + editor_pad_left + editor_area_width);
                let square = CornerRadius::same(0);

                ui.painter().set(
                    gutter_bg_shape,
                    Shape::rect_filled(
                        Rect::from_min_max(
                            Pos2::new(gutter_left, content_top),
                            Pos2::new(gutter_right, content_bottom),
                        ),
                        square,
                        palette.bg_gutter,
                    ),
                );
                ui.painter().set(
                    gutter_border_shape,
                    Shape::rect_filled(
                        Rect::from_min_max(
                            Pos2::new(gutter_right - 1.0, content_top),
                            Pos2::new(gutter_right, content_bottom),
                        ),
                        square,
                        palette.border,
                    ),
                );

                let clip_y = ui.clip_rect().y_range();
                let mut logical_line = 1usize;
                let mut is_first_visual_row = true;
                let mut active_line_rects = Vec::new();
                let galley_pos = output.galley_pos;

                for placed_row in &output.galley.rows {
                    let row_rect = placed_row.rect().translate(galley_pos.to_vec2());
                    let visible = row_rect.bottom() >= clip_y.min && row_rect.top() <= clip_y.max;
                    let is_active = logical_line == doc.cursor_line;

                    if visible {
                        if is_active {
                            active_line_rects.push(Rect::from_min_max(
                                Pos2::new(gutter_left, row_rect.top()),
                                Pos2::new(editor_right, row_rect.bottom()),
                            ));
                        }
                        if is_first_visual_row {
                            let color: Color32 = if is_active {
                                palette.text_gutter_active
                            } else {
                                palette.text_gutter
                            };
                            ui.painter().text(
                                Pos2::new(gutter_right - gutter_pad_x, row_rect.center().y),
                                Align2::RIGHT_CENTER,
                                logical_line.to_string(),
                                font_id.clone(),
                                color,
                            );
                        }
                    }

                    if placed_row.row.ends_with_newline {
                        logical_line += 1;
                        is_first_visual_row = true;
                    } else {
                        is_first_visual_row = false;
                    }
                }

                if !active_line_rects.is_empty() {
                    let shapes = active_line_rects
                        .into_iter()
                        .map(|r| Shape::rect_filled(r, square, palette.bg_active_line))
                        .collect();
                    ui.painter().set(active_line_shape, Shape::Vec(shapes));
                }

                // Ensure the scroll area encloses the full gutter/text height cleanly.
                let min_rect_bottom = ui.min_rect().bottom();
                if content_bottom > min_rect_bottom {
                    ui.allocate_space(Vec2::new(0.0, content_bottom - min_rect_bottom));
                }
            });

        if let Some(h) = next_layout_hash {
            self.layout_hashes.insert(doc_id, h);
        }
        if text_changed && self.find.open {
            self.refresh_find_matches();
        }
    }
}

/// Converts a byte offset into a UTF-8 char index, clamping to document bounds and char boundaries.
pub fn byte_idx_to_char_idx(text: &str, byte_idx: usize) -> usize {
    let mut clamped = byte_idx.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    text[..clamped].chars().count()
}

/// Converts a char index into a 1-based `(line, col)` position.
pub fn line_col_from_char_index(text: &str, char_idx: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut col = 1usize;
    for ch in text.chars().take(char_idx) {
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// Returns the char index at the start of `line_1based`, clamped to `1..=line_count`.
pub fn char_index_from_line(text: &str, line_1based: usize) -> usize {
    let line_count = text.bytes().filter(|&b| b == b'\n').count() + 1;
    let target = line_1based.clamp(1, line_count);
    if target <= 1 {
        return 0;
    }
    let mut current_line = 1usize;
    for (char_idx, ch) in text.chars().enumerate() {
        if ch == '\n' {
            current_line += 1;
            if current_line == target {
                return char_idx + 1;
            }
        }
    }
    text.chars().count()
}

fn display_title_for_path(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn indent_for_language(language: &str) -> &'static str {
    let lang = language.to_ascii_lowercase();
    if lang.contains("json")
        || lang.contains("yaml")
        || lang.contains("html")
        || lang.contains("css")
        || lang.contains("javascript")
        || lang.contains("typescript")
        || lang.contains("xml")
        || lang.contains("toml")
        || lang.contains("markdown")
    {
        "  "
    } else {
        "    "
    }
}

fn hash_str(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.len().hash(&mut hasher);
    text.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_doc(id: u64, path: Option<&str>, content: &str, saved: &str) -> Document {
        let p = path.map(PathBuf::from);
        let title = p
            .as_deref()
            .map(display_title_for_path)
            .unwrap_or_else(|| format!("Untitled-{id}"));
        Document {
            id,
            path: p,
            title,
            content: content.to_string(),
            saved_content: saved.to_string(),
            revision: 0,
            language: "Plain Text".to_string(),
            crlf: false,
            cursor_line: 1,
            cursor_col: 1,
        }
    }

    #[test]
    fn dirty_state_clears_when_reverted() {
        let mut doc = make_doc(1, Some("/tmp/a.rs"), "hello", "hello");
        assert!(!doc.is_dirty());

        doc.content.push_str(" world");
        assert!(doc.is_dirty());

        doc.content = "hello".to_string();
        assert!(!doc.is_dirty());

        doc.content = "changed".to_string();
        assert!(doc.is_dirty());
        doc.mark_saved();
        assert!(!doc.is_dirty());
    }

    #[test]
    fn line_count_edge_cases() {
        assert_eq!(make_doc(1, None, "", "").line_count(), 1);
        assert_eq!(make_doc(2, None, "single line", "").line_count(), 1);
        assert_eq!(make_doc(3, None, "a\n", "").line_count(), 2);
        assert_eq!(make_doc(4, None, "a\nb", "").line_count(), 2);
        assert_eq!(make_doc(5, None, "a\nb\n", "").line_count(), 3);
        assert_eq!(make_doc(6, None, "\n\n", "").line_count(), 3);
    }

    #[test]
    fn update_paths_after_rename_file_and_directory() {
        let highlighter = SyntaxHighlighter::new();
        let mut editor = EditorState::new();
        editor.tabs.push(make_doc(1, Some("/proj/src/old.rs"), "", ""));
        editor.tabs.push(make_doc(2, Some("/proj/dir/sub/a.py"), "", ""));
        editor.tabs.push(make_doc(3, Some("/proj/dir2/b.rs"), "", ""));
        editor.tabs.push(make_doc(4, None, "", ""));

        editor.update_paths_after_rename(
            Path::new("/proj/src/old.rs"),
            Path::new("/proj/src/new.py"),
            &highlighter,
        );
        assert_eq!(editor.tabs[0].path, Some(PathBuf::from("/proj/src/new.py")));
        assert_eq!(editor.tabs[0].title, "new.py");
        assert_eq!(editor.tabs[0].revision, 1);
        assert_eq!(
            editor.tabs[0].language,
            highlighter.detect_language(Some(Path::new("/proj/src/new.py")))
        );

        editor.update_paths_after_rename(
            Path::new("/proj/dir"),
            Path::new("/proj/renamed"),
            &highlighter,
        );
        assert_eq!(
            editor.tabs[1].path,
            Some(PathBuf::from("/proj/renamed/sub/a.py"))
        );
        assert_eq!(editor.tabs[1].title, "a.py");
        assert_eq!(editor.tabs[1].revision, 1);
        // Sibling prefix "/proj/dir2" must not be affected.
        assert_eq!(editor.tabs[2].path, Some(PathBuf::from("/proj/dir2/b.rs")));
        assert_eq!(editor.tabs[2].revision, 0);
        assert_eq!(editor.tabs[3].path, None);
    }

    #[test]
    fn handle_deleted_path_closes_clean_and_detaches_dirty() {
        let mut editor = EditorState::new();
        editor.tabs.push(make_doc(1, Some("/proj/clean.rs"), "a", "a"));
        editor.tabs.push(make_doc(2, Some("/proj/dirty.rs"), "edited", "orig"));
        editor.tabs.push(make_doc(3, Some("/proj/folder/clean_sub.rs"), "b", "b"));
        editor.tabs.push(make_doc(4, Some("/proj/folder/dirty_sub.rs"), "c2", "c1"));
        editor.tabs.push(make_doc(5, Some("/proj/folder2/keep.rs"), "k", "k"));
        editor.active_tab = Some(4);

        editor.handle_deleted_path(Path::new("/proj/clean.rs"));
        assert_eq!(editor.tabs.len(), 4);
        assert_eq!(editor.active_doc().map(|d| d.id), Some(5));

        editor.handle_deleted_path(Path::new("/proj/dirty.rs"));
        assert_eq!(editor.tabs.len(), 4);
        assert_eq!(editor.tabs[0].id, 2);
        assert_eq!(editor.tabs[0].path, None);
        assert_eq!(editor.tabs[0].content, "edited");
        assert!(editor.tabs[0].is_dirty());

        editor.handle_deleted_path(Path::new("/proj/folder"));
        assert_eq!(editor.tabs.len(), 3);
        assert_eq!(editor.tabs[1].id, 4);
        assert_eq!(editor.tabs[1].path, None);
        assert_eq!(editor.tabs[1].content, "c2");
        assert_eq!(editor.tabs[2].id, 5);
        assert_eq!(editor.tabs[2].path, Some(PathBuf::from("/proj/folder2/keep.rs")));
        assert_eq!(editor.active_doc().map(|d| d.id), Some(5));
        assert!(editor.has_unsaved_changes());

        // Deleting the active clean tab shifts active_tab to a valid index.
        editor.handle_deleted_path(Path::new("/proj/folder2/keep.rs"));
        assert_eq!(editor.tabs.len(), 2);
        assert_eq!(editor.active_tab, Some(1));
    }

    #[test]
    fn find_next_and_prev_match_wrap_and_handle_empty() {
        let mut editor = EditorState::new();
        editor.tabs.push(make_doc(1, None, "alpha beta alpha gamma alpha", ""));
        editor.active_tab = Some(0);
        editor.find.open = true;

        // Empty matches do not panic or queue a cursor move.
        editor.find.query = "missing".to_string();
        editor.refresh_find_matches();
        assert!(editor.find.matches.is_empty());
        editor.next_match();
        editor.prev_match();
        assert_eq!(editor.find.current_match, 0);
        assert_eq!(editor.pending_cursor_char_index, None);

        editor.find.query = "alpha".to_string();
        editor.refresh_find_matches();
        assert_eq!(editor.find.matches.len(), 3);
        assert_eq!(editor.find.current_match, 0);

        editor.prev_match();
        assert_eq!(editor.find.current_match, 2);
        assert_eq!(editor.pending_cursor_char_index, Some(23));
        assert!(editor.find.scroll_to_match);

        editor.next_match();
        assert_eq!(editor.find.current_match, 0);
        assert_eq!(editor.pending_cursor_char_index, Some(0));

        editor.next_match();
        assert_eq!(editor.find.current_match, 1);
        assert_eq!(editor.pending_cursor_char_index, Some(11));
    }

    #[test]
    fn jump_to_line_clamps_bounds() {
        let mut editor = EditorState::new();
        editor.tabs.push(make_doc(1, None, "first\nsecond\nthird", ""));
        editor.active_tab = Some(0);

        editor.jump_to_line(0);
        assert_eq!(editor.pending_cursor_char_index, Some(0));
        assert_eq!(editor.active_doc().unwrap().cursor_line, 1);

        editor.jump_to_line(2);
        assert_eq!(editor.pending_cursor_char_index, Some(6));
        assert_eq!(editor.active_doc().unwrap().cursor_line, 2);

        editor.jump_to_line(999);
        assert_eq!(editor.pending_cursor_char_index, Some(13));
        assert_eq!(editor.active_doc().unwrap().cursor_line, 3);
    }

    #[test]
    fn cycle_tab_wraps_forward_and_backward() {
        let mut editor = EditorState::new();
        editor.cycle_tab(true);
        assert_eq!(editor.active_tab, None);

        editor.new_untitled();
        editor.new_untitled();
        editor.new_untitled();
        assert_eq!(editor.active_tab, Some(2));

        editor.cycle_tab(true);
        assert_eq!(editor.active_tab, Some(0));
        editor.cycle_tab(true);
        assert_eq!(editor.active_tab, Some(1));
        editor.cycle_tab(false);
        assert_eq!(editor.active_tab, Some(0));
        editor.cycle_tab(false);
        assert_eq!(editor.active_tab, Some(2));
    }

    #[test]
    fn unicode_vietnamese_position_helpers() {
        let text = "Xin chào\nTiếng Việt\nĐường";
        // Byte offset of 'T' (after "Xin chào\n", where 'à' is 2 bytes): 10 bytes, 9 chars.
        let byte_t = text.find('T').unwrap();
        assert_eq!(byte_idx_to_char_idx(text, byte_t), 9);
        // Inside multi-byte 'ệ' clamps safely to the start of 'ệ'.
        let byte_e_viet = text.find('ệ').unwrap();
        assert_eq!(byte_idx_to_char_idx(text, byte_e_viet), 17);
        assert_eq!(byte_idx_to_char_idx(text, byte_e_viet + 1), 17);
        assert_eq!(byte_idx_to_char_idx(text, byte_e_viet + 2), 17);
        assert_eq!(byte_idx_to_char_idx(text, 9999), text.chars().count());

        assert_eq!(line_col_from_char_index(text, 0), (1, 1));
        assert_eq!(line_col_from_char_index(text, 9), (2, 1));
        assert_eq!(line_col_from_char_index(text, 17), (2, 9));
        let char_d = byte_idx_to_char_idx(text, text.find('Đ').unwrap());
        assert_eq!(line_col_from_char_index(text, char_d), (3, 1));
        assert_eq!(line_col_from_char_index(text, text.chars().count()), (3, 6));

        assert_eq!(char_index_from_line(text, 0), 0);
        assert_eq!(char_index_from_line(text, 1), 0);
        assert_eq!(char_index_from_line(text, 2), 9);
        assert_eq!(char_index_from_line(text, 3), char_d);
        assert_eq!(char_index_from_line(text, 42), char_d);
        assert_eq!(char_index_from_line("", 5), 0);
        assert_eq!(char_index_from_line("a\n", 2), 2);
    }

    #[test]
    fn zoom_clamps_to_bounds() {
        let mut editor = EditorState::new();
        assert_eq!(editor.font_size, 14.0);
        for _ in 0..30 {
            editor.zoom_in();
        }
        assert_eq!(editor.font_size, 28.0);
        for _ in 0..40 {
            editor.zoom_out();
        }
        assert_eq!(editor.font_size, 10.0);
        editor.zoom_reset();
        assert_eq!(editor.font_size, 14.0);
    }
}
