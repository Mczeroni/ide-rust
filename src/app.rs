use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{
    Align, Color32, CornerRadius, FontId, Frame, Key, KeyboardShortcut, Layout, Margin, Modifiers,
    Pos2, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Vec2, ViewportCommand,
};

use crate::editor::EditorState;
use crate::fs_tree::{self, FileNode, FileTree};
use crate::syntax::SyntaxHighlighter;
use crate::theme::{Palette, ThemeMode};

const TOOLBAR_HEIGHT: f32 = 34.0;
const STATUS_BAR_HEIGHT: f32 = 24.0;
const TAB_BAR_HEIGHT: f32 = 30.0;
const TOAST_DURATION: Duration = Duration::from_secs(4);
const SIDEBAR_DEFAULT_WIDTH: f32 = 240.0;
const SIDEBAR_MIN_WIDTH: f32 = 180.0;
const SIDEBAR_MAX_WIDTH: f32 = 420.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToastLevel {
    Info,
    Success,
    Error,
}

struct StatusToast {
    message: String,
    level: ToastLevel,
    expires_at: Instant,
}

enum ModalState {
    NewFile {
        parent_dir: PathBuf,
        input: String,
        error: Option<String>,
        focus: bool,
    },
    NewFolder {
        parent_dir: PathBuf,
        input: String,
        error: Option<String>,
        focus: bool,
    },
    Rename {
        path: PathBuf,
        input: String,
        error: Option<String>,
        focus: bool,
    },
    ConfirmDelete {
        path: PathBuf,
        is_dir: bool,
        error: Option<String>,
    },
    ConfirmCloseTab {
        tab_idx: usize,
        title: String,
        error: Option<String>,
    },
}

enum TreeAction {
    ToggleDir(PathBuf),
    OpenFile(PathBuf),
    NewFile(PathBuf),
    NewFolder(PathBuf),
    Rename(PathBuf),
    Delete { path: PathBuf, is_dir: bool },
    Refresh,
}

pub struct IdeApp {
    theme: ThemeMode,
    file_tree: FileTree,
    editor: EditorState,
    highlighter: SyntaxHighlighter,
    sidebar_visible: bool,
    modal: Option<ModalState>,
    toast: Option<StatusToast>,
    last_window_title: String,
}

impl IdeApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_path: Option<PathBuf>) -> Self {
        let theme = ThemeMode::Dark;
        theme.apply(&cc.egui_ctx);

        let mut app = Self {
            theme,
            file_tree: FileTree::default(),
            editor: EditorState::new(),
            highlighter: SyntaxHighlighter::new(),
            sidebar_visible: true,
            modal: None,
            toast: None,
            last_window_title: "ide-rust".to_string(),
        };

        if let Some(path) = initial_path {
            app.handle_initial_path(path);
        }

        app
    }

    fn handle_initial_path(&mut self, path: PathBuf) {
        if !path.exists() {
            self.set_toast(
                format!("Path does not exist: {}", path.display()),
                ToastLevel::Error,
            );
            return;
        }

        if path.is_dir() {
            if let Err(err) = self.file_tree.open_folder(path) {
                self.set_toast(err, ToastLevel::Error);
            }
            return;
        }

        if path.is_file() {
            let file_path = std::fs::canonicalize(&path).unwrap_or(path);
            if let Some(parent) = file_path.parent() {
                if !parent.as_os_str().is_empty() {
                    if let Err(err) = self.file_tree.open_folder(parent.to_path_buf()) {
                        self.set_toast(err, ToastLevel::Error);
                    } else {
                        self.file_tree.expand_ancestors(&file_path);
                        self.file_tree.selected = Some(file_path.clone());
                    }
                }
            }
            if let Err(err) = self.editor.open_file(file_path, &self.highlighter) {
                self.set_toast(err, ToastLevel::Error);
            }
            return;
        }

        self.set_toast(
            format!("Invalid path: {}", path.display()),
            ToastLevel::Error,
        );
    }

    fn set_toast(&mut self, message: impl Into<String>, level: ToastLevel) {
        self.toast = Some(StatusToast {
            message: message.into(),
            level,
            expires_at: Instant::now() + TOAST_DURATION,
        });
    }

    fn expire_toast_if_needed(&mut self, ctx: &egui::Context) {
        if let Some(toast) = &self.toast {
            let now = Instant::now();
            if now >= toast.expires_at {
                self.toast = None;
            } else {
                ctx.request_repaint_after(toast.expires_at.saturating_duration_since(now));
            }
        }
    }

    fn sync_window_title(&mut self, ctx: &egui::Context) {
        let mut parts = Vec::with_capacity(3);
        if let Some(doc) = self.editor.active_doc() {
            if doc.is_dirty() {
                parts.push(format!("● {}", doc.title));
            } else {
                parts.push(doc.title.clone());
            }
        }
        if let Some(root_name) = self.file_tree.root_name() {
            parts.push(root_name);
        }
        parts.push("ide-rust".to_string());
        let title = parts.join(" — ");

        if title != self.last_window_title {
            self.last_window_title = title.clone();
            ctx.send_viewport_cmd(ViewportCommand::Title(title));
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.modal.is_some() {
            return;
        }

        let cmd = Modifiers::COMMAND;
        let cmd_shift = Modifiers::COMMAND | Modifiers::SHIFT;

        let mut open_folder = false;
        let mut save_active = false;
        let mut save_all = false;
        let mut new_file = false;
        let mut close_tab = false;
        let mut toggle_sidebar = false;
        let mut open_find = false;
        let mut open_goto = false;
        let mut zoom_in = false;
        let mut zoom_out = false;
        let mut zoom_reset = false;
        let mut toggle_wrap = false;
        let mut cycle_forward = false;
        let mut cycle_backward = false;
        let mut rename_selected = false;
        let mut close_overlay = false;

        ctx.input_mut(|i| {
            // Check shifted variants before their unshifted counterparts.
            if i.consume_shortcut(&KeyboardShortcut::new(cmd_shift, Key::S)) {
                save_all = true;
            } else if i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::S)) {
                save_active = true;
            }

            if i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::O)) {
                open_folder = true;
            }
            if i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::N)) {
                new_file = true;
            }
            if i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::W)) {
                close_tab = true;
            }
            if i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::B)) {
                toggle_sidebar = true;
            }
            if i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::F)) {
                open_find = true;
            }
            if i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::G)) {
                open_goto = true;
            }
            if i.consume_shortcut(&KeyboardShortcut::new(cmd_shift, Key::Equals))
                || i.consume_shortcut(&KeyboardShortcut::new(cmd_shift, Key::Plus))
                || i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::Equals))
                || i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::Plus))
            {
                zoom_in = true;
            }
            if i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::Minus)) {
                zoom_out = true;
            }
            if i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::Num0)) {
                zoom_reset = true;
            }
            if i.consume_shortcut(&KeyboardShortcut::new(Modifiers::ALT, Key::Z)) {
                toggle_wrap = true;
            }
            if i.consume_shortcut(&KeyboardShortcut::new(cmd_shift, Key::Tab)) {
                cycle_backward = true;
            } else if i.consume_shortcut(&KeyboardShortcut::new(cmd, Key::Tab)) {
                cycle_forward = true;
            }
            if i.consume_shortcut(&KeyboardShortcut::new(Modifiers::NONE, Key::F2)) {
                rename_selected = true;
            }
            if (self.editor.find.open || self.editor.goto_line.open)
                && i.consume_shortcut(&KeyboardShortcut::new(Modifiers::NONE, Key::Escape))
            {
                close_overlay = true;
            }
        });

        if open_folder {
            self.prompt_open_folder();
        }
        if save_all {
            self.save_all_tabs();
        } else if save_active {
            self.save_active_tab();
        }
        if new_file {
            self.trigger_new_file();
        }
        if close_tab {
            if let Some(idx) = self.editor.active_tab {
                self.request_close_tab(idx);
            }
        }
        if toggle_sidebar {
            self.sidebar_visible = !self.sidebar_visible;
        }
        if open_find {
            self.open_find_bar();
        }
        if open_goto {
            self.open_goto_bar();
        }
        if zoom_in {
            self.editor.zoom_in();
        }
        if zoom_out {
            self.editor.zoom_out();
        }
        if zoom_reset {
            self.editor.zoom_reset();
        }
        if toggle_wrap {
            self.editor.word_wrap = !self.editor.word_wrap;
        }
        if cycle_forward {
            self.editor.cycle_tab(true);
        } else if cycle_backward {
            self.editor.cycle_tab(false);
        }
        if rename_selected {
            self.open_rename_for_selected();
        }
        if close_overlay {
            self.editor.find.open = false;
            self.editor.goto_line.open = false;
        }
    }

    fn prompt_open_folder(&mut self) {
        let mut dialog = rfd::FileDialog::new();
        if let Some(root) = &self.file_tree.root {
            dialog = dialog.set_directory(root);
        }
        if let Some(folder) = dialog.pick_folder() {
            match self.file_tree.open_folder(folder) {
                Ok(()) => {
                    self.sidebar_visible = true;
                    if let Some(name) = self.file_tree.root_name() {
                        self.set_toast(format!("Opened {name}"), ToastLevel::Info);
                    }
                }
                Err(err) => self.set_toast(err, ToastLevel::Error),
            }
        }
    }

    fn refresh_file_tree(&mut self) {
        if let Err(err) = self.file_tree.refresh() {
            self.set_toast(err, ToastLevel::Error);
        }
    }

    fn refresh_tree_if_contains(&mut self, path: &Path) {
        if let Some(root) = &self.file_tree.root {
            if path.starts_with(root) {
                self.refresh_file_tree();
                self.file_tree.expand_ancestors(path);
                self.file_tree.selected = Some(path.to_path_buf());
            }
        }
    }

    fn trigger_new_file(&mut self) {
        if let Some(parent_dir) = self.file_tree.target_dir_for_creation() {
            self.modal = Some(ModalState::NewFile {
                parent_dir,
                input: String::new(),
                error: None,
                focus: true,
            });
        } else {
            self.editor.new_untitled();
        }
    }

    fn open_new_file_modal(&mut self, parent_dir: PathBuf) {
        self.modal = Some(ModalState::NewFile {
            parent_dir,
            input: String::new(),
            error: None,
            focus: true,
        });
    }

    fn open_new_folder_modal(&mut self, parent_dir: PathBuf) {
        self.modal = Some(ModalState::NewFolder {
            parent_dir,
            input: String::new(),
            error: None,
            focus: true,
        });
    }

    fn open_rename_modal(&mut self, path: PathBuf) {
        let initial_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.modal = Some(ModalState::Rename {
            path,
            input: initial_name,
            error: None,
            focus: true,
        });
    }

    fn open_rename_for_selected(&mut self) {
        let Some(selected) = self.file_tree.selected.clone() else {
            return;
        };
        if self.file_tree.root.as_deref() == Some(selected.as_path()) {
            return;
        }
        if selected.symlink_metadata().is_ok() {
            self.open_rename_modal(selected);
        }
    }

    fn open_file_in_editor(&mut self, path: PathBuf) {
        match self.editor.open_file(path.clone(), &self.highlighter) {
            Ok(()) => {
                self.file_tree.selected = Some(path);
            }
            Err(err) => self.set_toast(err, ToastLevel::Error),
        }
    }

    fn save_active_tab(&mut self) {
        let Some(idx) = self.editor.active_tab else {
            return;
        };
        match self.save_tab_or_prompt_as(idx) {
            Ok(Some(path)) => {
                let display = self.file_tree.relative_display(&path);
                self.set_toast(format!("Saved {display}"), ToastLevel::Success);
            }
            Ok(None) => {}
            Err(err) => self.set_toast(err, ToastLevel::Error),
        }
    }

    fn save_tab_or_prompt_as(&mut self, idx: usize) -> Result<Option<PathBuf>, String> {
        let (has_path, suggested_name) = match self.editor.tabs.get(idx) {
            Some(doc) => (doc.path.is_some(), doc.title.clone()),
            None => return Ok(None),
        };

        if has_path {
            return if self.editor.active_tab == Some(idx) {
                self.editor.save_active()
            } else {
                self.editor.save_tab(idx)
            };
        }

        let mut dialog = rfd::FileDialog::new().set_file_name(&suggested_name);
        if let Some(dir) = self.file_tree.target_dir_for_creation() {
            dialog = dialog.set_directory(dir);
        }
        let Some(chosen) = dialog.save_file() else {
            return Ok(None);
        };

        let saved_path = self.editor.save_tab_as(idx, chosen, &self.highlighter)?;
        let canonical = std::fs::canonicalize(&saved_path).unwrap_or_else(|_| saved_path.clone());
        if canonical != saved_path {
            if let Some(doc) = self.editor.tabs.get_mut(idx) {
                doc.path = Some(canonical.clone());
            }
        }
        self.refresh_tree_if_contains(&canonical);
        Ok(Some(canonical))
    }

    fn save_all_tabs(&mut self) {
        if !self.editor.has_unsaved_changes() {
            self.set_toast("No unsaved changes", ToastLevel::Info);
            return;
        }

        let untitled_dirty = self
            .editor
            .tabs
            .iter()
            .filter(|doc| doc.is_dirty() && doc.path.is_none())
            .count();

        match self.editor.save_all() {
            Ok(saved) => {
                if untitled_dirty > 0 {
                    let level = if saved > 0 {
                        ToastLevel::Success
                    } else {
                        ToastLevel::Info
                    };
                    self.set_toast(
                        format!(
                            "Saved {saved} file(s); {untitled_dirty} untitled tab(s) skipped — save individually"
                        ),
                        level,
                    );
                } else {
                    self.set_toast(format!("Saved {saved} file(s)"), ToastLevel::Success);
                }
            }
            Err(err) => self.set_toast(err, ToastLevel::Error),
        }
    }

    fn request_close_tab(&mut self, idx: usize) {
        let Some(doc) = self.editor.tabs.get(idx) else {
            return;
        };
        if doc.is_dirty() {
            self.modal = Some(ModalState::ConfirmCloseTab {
                tab_idx: idx,
                title: doc.title.clone(),
                error: None,
            });
        } else {
            self.editor.close_tab(idx);
        }
    }

    fn open_find_bar(&mut self) {
        if self.editor.active_doc().is_none() {
            return;
        }
        self.editor.goto_line.open = false;
        self.editor.find.open = true;
        self.editor.find.request_focus = true;
        self.editor.refresh_find_matches();
    }

    fn open_goto_bar(&mut self) {
        if self.editor.active_doc().is_none() {
            return;
        }
        self.editor.find.open = false;
        self.editor.goto_line.open = true;
        self.editor.goto_line.request_focus = true;
    }

    fn show_toolbar(&mut self, ctx: &egui::Context, palette: Palette) {
        let frame = Frame::NONE
            .fill(palette.bg_bar)
            .inner_margin(Margin::symmetric(8, 0));

        let resp = egui::TopBottomPanel::top("toolbar")
            .exact_height(TOOLBAR_HEIGHT)
            .frame(frame)
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;

                    if ui
                        .button("Open Folder")
                        .on_hover_text("Open Folder (Ctrl+O)")
                        .clicked()
                    {
                        self.prompt_open_folder();
                    }

                    if ui
                        .button("New File")
                        .on_hover_text("New File (Ctrl+N)")
                        .clicked()
                    {
                        self.trigger_new_file();
                    }

                    let has_doc = self.editor.active_doc().is_some();
                    if ui
                        .add_enabled(has_doc, egui::Button::new("Save"))
                        .on_hover_text("Save (Ctrl+S)")
                        .clicked()
                    {
                        self.save_active_tab();
                    }

                    if ui
                        .add_enabled(has_doc, egui::Button::new("Find"))
                        .on_hover_text("Find (Ctrl+F)")
                        .clicked()
                    {
                        self.open_find_bar();
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;

                        let next_theme_label = if self.theme.is_dark() {
                            "Light"
                        } else {
                            "Dark"
                        };
                        if ui
                            .button(next_theme_label)
                            .on_hover_text(format!(
                                "Theme: {} (click to switch to {})",
                                self.theme.label(),
                                next_theme_label
                            ))
                            .clicked()
                        {
                            self.theme.toggle();
                            self.theme.apply(ctx);
                        }

                        if ui
                            .button("A+")
                            .on_hover_text("Zoom In (Ctrl+=)")
                            .clicked()
                        {
                            self.editor.zoom_in();
                        }

                        let font_label = format!("{:.0}px", self.editor.font_size);
                        if ui
                            .add(egui::Button::new(RichText::new(font_label).small().color(palette.text_muted)).frame(false))
                            .on_hover_text("Reset Zoom (Ctrl+0)")
                            .clicked()
                        {
                            self.editor.zoom_reset();
                        }

                        if ui
                            .button("A-")
                            .on_hover_text("Zoom Out (Ctrl+-)")
                            .clicked()
                        {
                            self.editor.zoom_out();
                        }

                        let wrap_btn = toggle_button("Wrap", self.editor.word_wrap, palette);
                        if ui
                            .add(wrap_btn)
                            .on_hover_text("Toggle Word Wrap (Alt+Z)")
                            .clicked()
                        {
                            self.editor.word_wrap = !self.editor.word_wrap;
                        }

                        let sidebar_btn = toggle_button("Sidebar", self.sidebar_visible, palette);
                        if ui
                            .add(sidebar_btn)
                            .on_hover_text("Toggle Sidebar (Ctrl+B)")
                            .clicked()
                        {
                            self.sidebar_visible = !self.sidebar_visible;
                        }
                    });
                });
            });

        draw_horizontal_border(
            ctx,
            resp.response.layer_id,
            resp.response.rect.left(),
            resp.response.rect.right(),
            resp.response.rect.bottom() - 0.5,
            palette.border,
        );
    }

    fn show_status_bar(&mut self, ctx: &egui::Context, palette: Palette) {
        let frame = Frame::NONE
            .fill(palette.bg_bar)
            .inner_margin(Margin::symmetric(10, 0));

        let resp = egui::TopBottomPanel::bottom("status_bar")
            .exact_height(STATUS_BAR_HEIGHT)
            .frame(frame)
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // Right side metrics first so left side truncates gracefully on narrow windows.
                    if let Some(doc) = self.editor.active_doc() {
                        let line_count = doc.line_count();
                        let line_word = if line_count == 1 { "line" } else { "lines" };
                        let eol = if doc.crlf { "CRLF" } else { "LF" };
                        let metrics = format!(
                            "Ln {}, Col {}  |  {} {}  |  {}  |  UTF-8  |  {}",
                            doc.cursor_line, doc.cursor_col, line_count, line_word, doc.language, eol
                        );

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(metrics)
                                    .small()
                                    .color(palette.text_muted),
                            );

                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                self.render_status_left(ui, palette);
                            });
                        });
                    } else {
                        self.render_status_left(ui, palette);
                    }
                });
            });

        draw_horizontal_border(
            ctx,
            resp.response.layer_id,
            resp.response.rect.left(),
            resp.response.rect.right(),
            resp.response.rect.top() + 0.5,
            palette.border,
        );
    }

    fn render_status_left(&self, ui: &mut egui::Ui, palette: Palette) {
        if let Some(toast) = &self.toast {
            let color = match toast.level {
                ToastLevel::Info => palette.text_primary,
                ToastLevel::Success => palette.success,
                ToastLevel::Error => palette.danger,
            };
            ui.add(
                egui::Label::new(RichText::new(&toast.message).small().color(color)).truncate(),
            );
            return;
        }

        if let Some(doc) = self.editor.active_doc() {
            let path_text = doc
                .path
                .as_deref()
                .map(|p| self.file_tree.relative_display(p))
                .unwrap_or_else(|| doc.title.clone());
            ui.add(
                egui::Label::new(RichText::new(path_text).small().color(palette.text_muted))
                    .truncate(),
            );
            ui.label(RichText::new(" · ").small().color(palette.text_muted));
            if doc.is_dirty() {
                ui.label(RichText::new("● Unsaved").small().color(palette.dirty_dot));
            } else {
                ui.label(RichText::new("Saved").small().color(palette.text_muted));
            }
        } else {
            ui.label(RichText::new("Ready").small().color(palette.text_muted));
        }
    }

    fn show_sidebar(&mut self, ctx: &egui::Context, palette: Palette) {
        let frame = Frame::NONE
            .fill(palette.bg_sidebar)
            .inner_margin(Margin::same(0));

        let resp = egui::SidePanel::left("file_tree")
            .resizable(true)
            .default_width(SIDEBAR_DEFAULT_WIDTH)
            .width_range(SIDEBAR_MIN_WIDTH..=SIDEBAR_MAX_WIDTH)
            .frame(frame)
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);

                // Sidebar header
                let header_resp = Frame::NONE
                    .inner_margin(Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                let has_root = self.file_tree.root.is_some();

                                let hidden_btn =
                                    compact_toggle_button(".*", self.file_tree.show_hidden, palette);
                                if ui
                                    .add(hidden_btn)
                                    .on_hover_text("Toggle Hidden & Ignored Files")
                                    .clicked()
                                {
                                    self.file_tree.show_hidden = !self.file_tree.show_hidden;
                                    self.refresh_file_tree();
                                }

                                if ui
                                    .add_enabled(has_root, compact_button("↻", palette))
                                    .on_hover_text("Refresh Tree")
                                    .clicked()
                                {
                                    self.refresh_file_tree();
                                }

                                if ui
                                    .add_enabled(has_root, compact_button("+D", palette))
                                    .on_hover_text("New Folder")
                                    .clicked()
                                {
                                    if let Some(dir) = self.file_tree.target_dir_for_creation() {
                                        self.open_new_folder_modal(dir);
                                    }
                                }

                                if ui
                                    .add_enabled(has_root, compact_button("+F", palette))
                                    .on_hover_text("New File")
                                    .clicked()
                                {
                                    if let Some(dir) = self.file_tree.target_dir_for_creation() {
                                        self.open_new_file_modal(dir);
                                    }
                                }

                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    let title = self
                                        .file_tree
                                        .root_name()
                                        .unwrap_or_else(|| "EXPLORER".to_string());
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(title)
                                                .small()
                                                .strong()
                                                .color(palette.text_muted),
                                        )
                                        .truncate(),
                                    );
                                });
                            });
                        });
                    });

                let header_bottom = header_resp.response.rect.bottom();
                ui.painter().line_segment(
                    [
                        Pos2::new(ui.max_rect().left(), header_bottom),
                        Pos2::new(ui.max_rect().right(), header_bottom),
                    ],
                    Stroke::new(1.0_f32, palette.border),
                );

                if self.file_tree.root.is_none() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(32.0);
                        ui.label(
                            RichText::new("No folder opened")
                                .small()
                                .color(palette.text_muted),
                        );
                        ui.add_space(10.0);
                        if ui.button("Open Folder...").clicked() {
                            self.prompt_open_folder();
                        }
                    });
                    return;
                }

                // Filter bar
                Frame::NONE
                    .inner_margin(Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let has_filter = !self.file_tree.filter.is_empty();
                            let input_width = if has_filter {
                                (ui.available_width() - 22.0).max(60.0)
                            } else {
                                ui.available_width().max(60.0)
                            };
                            ui.add(
                                TextEdit::singleline(&mut self.file_tree.filter)
                                    .hint_text("Filter files...")
                                    .desired_width(input_width),
                            );
                            if has_filter
                                && ui
                                    .add(compact_button("×", palette))
                                    .on_hover_text("Clear filter")
                                    .clicked()
                            {
                                self.file_tree.filter.clear();
                            }
                        });
                    });

                let query_lower = self.file_tree.filter.trim().to_lowercase();
                let filtering = !query_lower.is_empty();
                let active_path = self
                    .editor
                    .active_doc()
                    .and_then(|d| d.path.as_deref());
                let selected_path = self.file_tree.selected.as_deref();
                let root_path = self.file_tree.root.clone();

                let mut action: Option<TreeAction> = None;

                ScrollArea::vertical()
                    .id_salt("file_tree_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;

                        let mut any_rendered = false;
                        for node in &self.file_tree.nodes {
                            if !FileTree::node_matches_filter(node, &query_lower) {
                                continue;
                            }
                            any_rendered = true;
                            render_tree_node(
                                ui,
                                node,
                                0,
                                &self.file_tree.expanded,
                                filtering,
                                &query_lower,
                                selected_path,
                                active_path,
                                palette,
                                &mut action,
                            );
                        }

                        if !any_rendered {
                            Frame::NONE
                                .inner_margin(Margin::symmetric(12, 12))
                                .show(ui, |ui| {
                                    let msg = if filtering {
                                        "No matching files"
                                    } else {
                                        "Empty folder"
                                    };
                                    ui.label(RichText::new(msg).small().color(palette.text_muted));
                                });
                        }

                        // Empty area below the tree supports right-click folder creation / refresh.
                        let remaining_h = ui.available_height().max(48.0);
                        let empty_size = Vec2::new(ui.available_width().max(1.0), remaining_h);
                        let (_, empty_resp) = ui.allocate_exact_size(empty_size, Sense::click());
                        if let Some(root) = &root_path {
                            empty_resp.context_menu(|ui| {
                                if ui.button("New File...").clicked() {
                                    action = Some(TreeAction::NewFile(root.clone()));
                                    ui.close();
                                }
                                if ui.button("New Folder...").clicked() {
                                    action = Some(TreeAction::NewFolder(root.clone()));
                                    ui.close();
                                }
                                ui.separator();
                                if ui.button("Refresh").clicked() {
                                    action = Some(TreeAction::Refresh);
                                    ui.close();
                                }
                            });
                        }
                    });

                if let Some(act) = action {
                    self.apply_tree_action(act);
                }
            });

        // Crisp 1px vertical separator along sidebar right edge.
        let r = resp.response.rect;
        ctx.layer_painter(resp.response.layer_id).line_segment(
            [
                Pos2::new(r.right() - 0.5, r.top()),
                Pos2::new(r.right() - 0.5, r.bottom()),
            ],
            Stroke::new(1.0_f32, palette.border),
        );
    }

    fn apply_tree_action(&mut self, action: TreeAction) {
        match action {
            TreeAction::ToggleDir(path) => {
                self.file_tree.selected = Some(path.clone());
                self.file_tree.toggle_dir(&path);
            }
            TreeAction::OpenFile(path) => {
                self.open_file_in_editor(path);
            }
            TreeAction::NewFile(parent_dir) => {
                self.open_new_file_modal(parent_dir);
            }
            TreeAction::NewFolder(parent_dir) => {
                self.open_new_folder_modal(parent_dir);
            }
            TreeAction::Rename(path) => {
                self.open_rename_modal(path);
            }
            TreeAction::Delete { path, is_dir } => {
                self.modal = Some(ModalState::ConfirmDelete {
                    path,
                    is_dir,
                    error: None,
                });
            }
            TreeAction::Refresh => {
                self.refresh_file_tree();
            }
        }
    }

    fn show_central(&mut self, ctx: &egui::Context, palette: Palette) {
        let frame = Frame::NONE.fill(palette.bg_app).inner_margin(Margin::same(0));
        let modal_open = self.modal.is_some();

        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            if self.editor.tabs.is_empty() {
                self.show_welcome(ui, palette);
                return;
            }

            self.show_tab_bar(ui, palette);

            if self.editor.find.open {
                self.show_find_bar(ui, palette);
            } else if self.editor.goto_line.open {
                self.show_goto_line_bar(ui, palette);
            }

            self.editor
                .show_editor(ui, &mut self.highlighter, self.theme, modal_open);
        });
    }

    fn show_tab_bar(&mut self, ui: &mut egui::Ui, palette: Palette) {
        let bar_rect = ui.allocate_space(Vec2::new(ui.available_width(), TAB_BAR_HEIGHT)).1;
        ui.painter().rect_filled(bar_rect, CornerRadius::same(0), palette.bg_bar);
        ui.painter().line_segment(
            [
                Pos2::new(bar_rect.left(), bar_rect.bottom() - 0.5),
                Pos2::new(bar_rect.right(), bar_rect.bottom() - 0.5),
            ],
            Stroke::new(1.0_f32, palette.border),
        );

        let mut activate_idx: Option<usize> = None;
        let mut close_idx: Option<usize> = None;
        let active_tab = self.editor.active_tab;

        let mut child_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bar_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );

        ScrollArea::horizontal()
            .id_salt("tab_bar_scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut child_ui, |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;

                for (idx, doc) in self.editor.tabs.iter().enumerate() {
                    let is_active = active_tab == Some(idx);
                    let is_dirty = doc.is_dirty();

                    let font = FontId::proportional(12.5);
                    let title_width = ui.painter().layout_no_wrap(
                        doc.title.clone(),
                        font.clone(),
                        palette.text_primary,
                    ).size().x;
                    let dot_space = if is_dirty { 12.0 } else { 0.0 };
                    let close_btn_w = 18.0;
                    let pad_x = 10.0;
                    let tab_width = (pad_x + title_width + dot_space + 6.0 + close_btn_w + 6.0).ceil();

                    let (tab_rect, _) =
                        ui.allocate_exact_size(Vec2::new(tab_width, TAB_BAR_HEIGHT), Sense::hover());

                    let close_rect = Rect::from_center_size(
                        Pos2::new(tab_rect.right() - 6.0 - close_btn_w * 0.5, tab_rect.center().y),
                        Vec2::new(close_btn_w, 18.0),
                    );
                    let body_rect = Rect::from_min_max(
                        tab_rect.min,
                        Pos2::new(close_rect.left(), tab_rect.max.y),
                    );

                    let body_resp =
                        ui.interact(body_rect, ui.id().with(("tab_body", doc.id)), Sense::click());
                    let close_resp =
                        ui.interact(close_rect, ui.id().with(("tab_close", doc.id)), Sense::click());

                    let tab_hovered = body_resp.hovered() || close_resp.hovered();
                    let bg = if is_active {
                        palette.bg_tab_active
                    } else if tab_hovered {
                        palette.bg_tab_hover
                    } else {
                        palette.bg_bar
                    };
                    ui.painter().rect_filled(tab_rect, CornerRadius::same(0), bg);

                    if is_active {
                        ui.painter().rect_filled(
                            Rect::from_min_max(
                                tab_rect.left_top(),
                                Pos2::new(tab_rect.right(), tab_rect.top() + 2.0),
                            ),
                            CornerRadius::same(0),
                            palette.accent,
                        );
                    }

                    // Right divider between tabs.
                    ui.painter().line_segment(
                        [
                            Pos2::new(tab_rect.right() - 0.5, tab_rect.top()),
                            Pos2::new(tab_rect.right() - 0.5, tab_rect.bottom()),
                        ],
                        Stroke::new(1.0_f32, palette.border),
                    );

                    let text_color = if is_active {
                        palette.text_primary
                    } else {
                        palette.text_muted
                    };
                    ui.painter().text(
                        Pos2::new(tab_rect.left() + pad_x, tab_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        &doc.title,
                        font.clone(),
                        text_color,
                    );

                    if is_dirty {
                        let dot_x = tab_rect.left() + pad_x + title_width + 7.0;
                        ui.painter().circle_filled(
                            Pos2::new(dot_x, tab_rect.center().y),
                            3.0,
                            palette.dirty_dot,
                        );
                    }

                    if close_resp.hovered() {
                        ui.painter().rect_filled(
                            close_rect,
                            CornerRadius::same(3),
                            palette.bg_tab_hover,
                        );
                    }
                    let close_color = if close_resp.hovered() {
                        palette.text_primary
                    } else {
                        palette.text_muted
                    };
                    ui.painter().text(
                        close_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "×",
                        FontId::proportional(13.0),
                        close_color,
                    );

                    let tooltip = doc
                        .path
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "Untitled".to_string());
                    let body_resp = body_resp.on_hover_text(tooltip);

                    if close_resp.clicked() || body_resp.middle_clicked() || close_resp.middle_clicked() {
                        close_idx = Some(idx);
                    } else if body_resp.clicked() {
                        activate_idx = Some(idx);
                    }
                }
            });

        if let Some(idx) = close_idx {
            self.request_close_tab(idx);
        } else if let Some(idx) = activate_idx {
            self.editor.active_tab = Some(idx);
            self.editor.pending_cursor_char_index = None;
            if self.editor.find.open {
                self.editor.refresh_find_matches();
            }
        }
    }

    fn show_find_bar(&mut self, ui: &mut egui::Ui, palette: Palette) {
        let mut refresh_needed = false;
        let mut jump_next = false;
        let mut jump_prev = false;
        let mut close = false;

        let resp = Frame::NONE
            .fill(palette.bg_sidebar)
            .inner_margin(Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;

                    let input_resp = ui.add(
                        TextEdit::singleline(&mut self.editor.find.query)
                            .hint_text("Find...")
                            .desired_width(220.0),
                    );

                    if self.editor.find.request_focus {
                        input_resp.request_focus();
                        self.editor.find.request_focus = false;
                    }

                    if input_resp.changed() {
                        refresh_needed = true;
                    }

                    if input_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        if ui.input(|i| i.modifiers.shift) {
                            jump_prev = true;
                        } else {
                            jump_next = true;
                        }
                        self.editor.find.request_focus = true;
                    }

                    let case_btn =
                        toggle_button("Aa", self.editor.find.case_sensitive, palette);
                    if ui
                        .add(case_btn)
                        .on_hover_text("Match Case")
                        .clicked()
                    {
                        self.editor.find.case_sensitive = !self.editor.find.case_sensitive;
                        refresh_needed = true;
                    }

                    let match_count = self.editor.find.matches.len();
                    let counter = if match_count == 0 {
                        "0 / 0".to_string()
                    } else {
                        let current = self.editor.find.current_match.min(match_count - 1) + 1;
                        format!("{current} / {match_count}")
                    };
                    ui.label(RichText::new(counter).small().color(palette.text_muted));

                    if ui
                        .add_enabled(match_count > 0, compact_button("↑", palette))
                        .on_hover_text("Previous Match (Shift+Enter)")
                        .clicked()
                    {
                        jump_prev = true;
                    }

                    if ui
                        .add_enabled(match_count > 0, compact_button("↓", palette))
                        .on_hover_text("Next Match (Enter)")
                        .clicked()
                    {
                        jump_next = true;
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(compact_button("×", palette))
                            .on_hover_text("Close (Esc)")
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
            });

        let r = resp.response.rect;
        ui.painter().line_segment(
            [
                Pos2::new(r.left(), r.bottom() - 0.5),
                Pos2::new(r.right(), r.bottom() - 0.5),
            ],
            Stroke::new(1.0_f32, palette.border),
        );

        if refresh_needed {
            self.editor.refresh_find_matches();
            if !self.editor.find.matches.is_empty() {
                self.editor.find.scroll_to_match = true;
            }
        }
        if jump_next {
            self.editor.next_match();
        } else if jump_prev {
            self.editor.prev_match();
        }
        if close {
            self.editor.find.open = false;
        }
    }

    fn show_goto_line_bar(&mut self, ui: &mut egui::Ui, palette: Palette) {
        let mut submit = false;
        let mut close = false;

        let line_count = self
            .editor
            .active_doc()
            .map(|d| d.line_count())
            .unwrap_or(1);

        let resp = Frame::NONE
            .fill(palette.bg_sidebar)
            .inner_margin(Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;

                    ui.label(
                        RichText::new("Go to line:")
                            .small()
                            .color(palette.text_muted),
                    );

                    let input_resp = ui.add(
                        TextEdit::singleline(&mut self.editor.goto_line.input)
                            .hint_text(format!("1–{line_count}"))
                            .desired_width(140.0),
                    );

                    if self.editor.goto_line.request_focus {
                        input_resp.request_focus();
                        self.editor.goto_line.request_focus = false;
                    }

                    if input_resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        submit = true;
                    }

                    if ui.button("Go").clicked() {
                        submit = true;
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(compact_button("×", palette))
                            .on_hover_text("Close (Esc)")
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
            });

        let r = resp.response.rect;
        ui.painter().line_segment(
            [
                Pos2::new(r.left(), r.bottom() - 0.5),
                Pos2::new(r.right(), r.bottom() - 0.5),
            ],
            Stroke::new(1.0_f32, palette.border),
        );

        if submit {
            let trimmed = self.editor.goto_line.input.trim();
            match trimmed.parse::<usize>() {
                Ok(line) if line >= 1 => {
                    self.editor.jump_to_line(line);
                    self.editor.goto_line.open = false;
                }
                _ => {
                    self.set_toast(
                        format!("Enter a valid line number (1–{line_count})"),
                        ToastLevel::Error,
                    );
                    self.editor.goto_line.request_focus = true;
                }
            }
        }
        if close {
            self.editor.goto_line.open = false;
        }
    }

    fn show_welcome(&mut self, ui: &mut egui::Ui, palette: Palette) {
        let mut open_folder = false;
        let mut new_file = false;

        ui.vertical_centered(|ui| {
            let top_pad = (ui.available_height() * 0.24).clamp(40.0, 180.0);
            ui.add_space(top_pad);

            ui.label(
                RichText::new("ide-rust")
                    .size(26.0)
                    .color(palette.text_primary),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new("Minimalist native code editor")
                    .size(13.0)
                    .color(palette.text_muted),
            );

            ui.add_space(20.0);
            ui.allocate_ui(Vec2::new(260.0, 32.0), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Open Folder").color(Color32::WHITE),
                            )
                            .fill(palette.accent)
                            .stroke(Stroke::NONE)
                            .min_size(Vec2::new(124.0, 30.0)),
                        )
                        .clicked()
                    {
                        open_folder = true;
                    }
                    if ui
                        .add(
                            egui::Button::new("New File")
                                .stroke(Stroke::new(1.0_f32, palette.border))
                                .min_size(Vec2::new(124.0, 30.0)),
                        )
                        .clicked()
                    {
                        new_file = true;
                    }
                });
            });

            ui.add_space(28.0);
            let shortcuts: &[(&str, &str)] = &[
                ("Ctrl+O", "Open Folder"),
                ("Ctrl+N", "New File"),
                ("Ctrl+S / Ctrl+Shift+S", "Save / Save All"),
                ("Ctrl+W", "Close Tab"),
                ("Ctrl+F", "Find"),
                ("Ctrl+G", "Go to Line"),
                ("Ctrl+B", "Toggle Sidebar"),
                ("Alt+Z", "Word Wrap"),
                ("Ctrl+= / Ctrl+- / Ctrl+0", "Zoom In / Out / Reset"),
            ];

            egui::Grid::new("welcome_shortcuts")
                .num_columns(2)
                .spacing([20.0, 6.0])
                .show(ui, |ui| {
                    for (keys, desc) in shortcuts {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(*keys)
                                    .monospace()
                                    .small()
                                    .color(palette.text_primary),
                            );
                        });
                        ui.label(
                            RichText::new(*desc)
                                .small()
                                .color(palette.text_muted),
                        );
                        ui.end_row();
                    }
                });
        });

        if open_folder {
            self.prompt_open_folder();
        }
        if new_file {
            self.trigger_new_file();
        }
    }

    fn show_modal(&mut self, ctx: &egui::Context, palette: Palette) {
        let Some(mut modal_state) = self.modal.take() else {
            return;
        };

        let keep_open;
        let mut toast_after: Option<(String, ToastLevel)> = None;
        let mut refresh_tree = false;
        let mut open_created_file: Option<PathBuf> = None;

        match &mut modal_state {
            ModalState::NewFile {
                parent_dir,
                input,
                error,
                focus,
            } => {
                let mut confirm = false;
                let mut cancel = false;
                let parent_display = self.file_tree.relative_display(parent_dir);

                let modal_resp = egui::Modal::new(egui::Id::new("modal_new_file")).show(ctx, |ui| {
                    ui.set_min_width(340.0);
                    ui.label(RichText::new("New File").strong().color(palette.text_primary));
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(format!("In: {parent_display}"))
                            .small()
                            .color(palette.text_muted),
                    );
                    ui.add_space(8.0);

                    let resp = ui.add(
                        TextEdit::singleline(input)
                            .hint_text("e.g. main.rs or sub/mod.rs")
                            .desired_width(f32::INFINITY),
                    );
                    if *focus {
                        resp.request_focus();
                        *focus = false;
                    }
                    if ui.input(|i| i.key_pressed(Key::Enter)) {
                        confirm = true;
                    }

                    if let Some(err) = error.as_deref() {
                        ui.add_space(6.0);
                        ui.label(RichText::new(err).small().color(palette.danger));
                    }

                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Create").color(Color32::WHITE))
                                    .fill(palette.accent)
                                    .stroke(Stroke::NONE),
                            )
                            .clicked()
                        {
                            confirm = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });

                if modal_resp.should_close() || cancel {
                    keep_open = false;
                } else if confirm {
                    match fs_tree::create_file(parent_dir, input) {
                        Ok(created) => {
                            let canonical = std::fs::canonicalize(&created).unwrap_or(created);
                            refresh_tree = true;
                            open_created_file = Some(canonical);
                            keep_open = false;
                        }
                        Err(err) => {
                            *error = Some(err);
                            *focus = true;
                            keep_open = true;
                        }
                    }
                } else {
                    keep_open = true;
                }
            }

            ModalState::NewFolder {
                parent_dir,
                input,
                error,
                focus,
            } => {
                let mut confirm = false;
                let mut cancel = false;
                let parent_display = self.file_tree.relative_display(parent_dir);

                let modal_resp =
                    egui::Modal::new(egui::Id::new("modal_new_folder")).show(ctx, |ui| {
                        ui.set_min_width(340.0);
                        ui.label(
                            RichText::new("New Folder")
                                .strong()
                                .color(palette.text_primary),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(format!("In: {parent_display}"))
                                .small()
                                .color(palette.text_muted),
                        );
                        ui.add_space(8.0);

                        let resp = ui.add(
                            TextEdit::singleline(input)
                                .hint_text("e.g. utils or a/b")
                                .desired_width(f32::INFINITY),
                        );
                        if *focus {
                            resp.request_focus();
                            *focus = false;
                        }
                        if ui.input(|i| i.key_pressed(Key::Enter)) {
                            confirm = true;
                        }

                        if let Some(err) = error.as_deref() {
                            ui.add_space(6.0);
                            ui.label(RichText::new(err).small().color(palette.danger));
                        }

                        ui.add_space(12.0);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Create").color(Color32::WHITE),
                                    )
                                    .fill(palette.accent)
                                    .stroke(Stroke::NONE),
                                )
                                .clicked()
                            {
                                confirm = true;
                            }
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    });

                if modal_resp.should_close() || cancel {
                    keep_open = false;
                } else if confirm {
                    match fs_tree::create_dir(parent_dir, input) {
                        Ok(created) => {
                            let canonical = std::fs::canonicalize(&created).unwrap_or(created);
                            self.file_tree.expand_ancestors(&canonical);
                            self.file_tree.expanded.insert(canonical.clone());
                            self.file_tree.selected = Some(canonical.clone());
                            let rel = self.file_tree.relative_display(&canonical);
                            refresh_tree = true;
                            toast_after = Some((format!("Created folder {rel}"), ToastLevel::Success));
                            keep_open = false;
                        }
                        Err(err) => {
                            *error = Some(err);
                            *focus = true;
                            keep_open = true;
                        }
                    }
                } else {
                    keep_open = true;
                }
            }

            ModalState::Rename {
                path,
                input,
                error,
                focus,
            } => {
                let mut confirm = false;
                let mut cancel = false;
                let rel_display = self.file_tree.relative_display(path);

                let modal_resp = egui::Modal::new(egui::Id::new("modal_rename")).show(ctx, |ui| {
                    ui.set_min_width(340.0);
                    ui.label(RichText::new("Rename").strong().color(palette.text_primary));
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(rel_display)
                            .small()
                            .color(palette.text_muted),
                    );
                    ui.add_space(8.0);

                    let resp = ui.add(
                        TextEdit::singleline(input)
                            .hint_text("New name")
                            .desired_width(f32::INFINITY),
                    );
                    if *focus {
                        resp.request_focus();
                        *focus = false;
                    }
                    if ui.input(|i| i.key_pressed(Key::Enter)) {
                        confirm = true;
                    }

                    if let Some(err) = error.as_deref() {
                        ui.add_space(6.0);
                        ui.label(RichText::new(err).small().color(palette.danger));
                    }

                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Rename").color(Color32::WHITE))
                                    .fill(palette.accent)
                                    .stroke(Stroke::NONE),
                            )
                            .clicked()
                        {
                            confirm = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });

                if modal_resp.should_close() || cancel {
                    keep_open = false;
                } else if confirm {
                    match fs_tree::rename_entry(path, input) {
                        Ok(new_path) => {
                            if new_path != *path {
                                self.editor.update_paths_after_rename(
                                    path,
                                    &new_path,
                                    &self.highlighter,
                                );
                                remap_tree_paths(&mut self.file_tree, path, &new_path);
                                let new_name = new_path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| new_path.display().to_string());
                                refresh_tree = true;
                                toast_after =
                                    Some((format!("Renamed to {new_name}"), ToastLevel::Success));
                            }
                            keep_open = false;
                        }
                        Err(err) => {
                            *error = Some(err);
                            *focus = true;
                            keep_open = true;
                        }
                    }
                } else {
                    keep_open = true;
                }
            }

            ModalState::ConfirmDelete {
                path,
                is_dir,
                error,
            } => {
                let mut confirm = false;
                let mut cancel = false;
                let rel_display = self.file_tree.relative_display(path);
                let heading = if *is_dir {
                    "Delete Folder?"
                } else {
                    "Delete File?"
                };

                let modal_resp =
                    egui::Modal::new(egui::Id::new("modal_confirm_delete")).show(ctx, |ui| {
                        ui.set_min_width(340.0);
                        ui.label(RichText::new(heading).strong().color(palette.text_primary));
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(rel_display)
                                .monospace()
                                .small()
                                .color(palette.text_primary),
                        );
                        ui.add_space(4.0);
                        let warning = if *is_dir {
                            "This permanently deletes the folder and all its contents."
                        } else {
                            "This permanently deletes the file from disk."
                        };
                        ui.label(RichText::new(warning).small().color(palette.text_muted));

                        if let Some(err) = error.as_deref() {
                            ui.add_space(6.0);
                            ui.label(RichText::new(err).small().color(palette.danger));
                        }

                        if ui.input(|i| i.key_pressed(Key::Enter)) {
                            confirm = true;
                        }

                        ui.add_space(12.0);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Delete").color(Color32::WHITE),
                                    )
                                    .fill(palette.danger)
                                    .stroke(Stroke::NONE),
                                )
                                .clicked()
                            {
                                confirm = true;
                            }
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    });

                if modal_resp.should_close() || cancel {
                    keep_open = false;
                } else if confirm {
                    match fs_tree::delete_entry(path) {
                        Ok(()) => {
                            let name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_else(|| path.display().to_string());
                            self.editor.handle_deleted_path(path);
                            refresh_tree = true;
                            toast_after = Some((format!("Deleted {name}"), ToastLevel::Success));
                            keep_open = false;
                        }
                        Err(err) => {
                            *error = Some(err);
                            keep_open = true;
                        }
                    }
                } else {
                    keep_open = true;
                }
            }

            ModalState::ConfirmCloseTab {
                tab_idx,
                title,
                error,
            } => {
                let mut save_and_close = false;
                let mut discard_and_close = false;
                let mut cancel = false;

                let modal_resp =
                    egui::Modal::new(egui::Id::new("modal_confirm_close_tab")).show(ctx, |ui| {
                        ui.set_min_width(340.0);
                        ui.label(
                            RichText::new("Unsaved Changes")
                                .strong()
                                .color(palette.text_primary),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("Save changes to \"{title}\" before closing?"))
                                .color(palette.text_primary),
                        );

                        if let Some(err) = error.as_deref() {
                            ui.add_space(6.0);
                            ui.label(RichText::new(err).small().color(palette.danger));
                        }

                        ui.add_space(12.0);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Save").color(Color32::WHITE))
                                        .fill(palette.accent)
                                        .stroke(Stroke::NONE),
                                )
                                .clicked()
                            {
                                save_and_close = true;
                            }
                            if ui.button("Don't Save").clicked() {
                                discard_and_close = true;
                            }
                            if ui.button("Cancel").clicked() {
                                cancel = true;
                            }
                        });
                    });

                if modal_resp.should_close() || cancel {
                    keep_open = false;
                } else if discard_and_close {
                    self.editor.close_tab(*tab_idx);
                    keep_open = false;
                } else if save_and_close {
                    match self.save_tab_or_prompt_as(*tab_idx) {
                        Ok(Some(saved_path)) => {
                            let rel = self.file_tree.relative_display(&saved_path);
                            self.editor.close_tab(*tab_idx);
                            toast_after = Some((format!("Saved {rel}"), ToastLevel::Success));
                            keep_open = false;
                        }
                        Ok(None) => {
                            // User cancelled Save As dialog — keep the tab open and close modal.
                            keep_open = false;
                        }
                        Err(err) => {
                            *error = Some(err);
                            keep_open = true;
                        }
                    }
                } else {
                    keep_open = true;
                }
            }
        }

        if keep_open {
            self.modal = Some(modal_state);
        }

        if refresh_tree {
            self.refresh_file_tree();
        }
        if let Some(created_path) = open_created_file {
            self.file_tree.expand_ancestors(&created_path);
            let rel = self.file_tree.relative_display(&created_path);
            match self.editor.open_file(created_path.clone(), &self.highlighter) {
                Ok(()) => {
                    self.file_tree.selected = Some(created_path);
                    self.set_toast(format!("Created {rel}"), ToastLevel::Success);
                }
                Err(err) => {
                    self.file_tree.selected = Some(created_path);
                    self.set_toast(err, ToastLevel::Error);
                }
            }
        }
        if let Some((msg, level)) = toast_after {
            self.set_toast(msg, level);
        }
    }
}

impl eframe::App for IdeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.expire_toast_if_needed(ctx);
        self.handle_shortcuts(ctx);

        let palette = self.theme.palette();
        self.show_toolbar(ctx, palette);
        self.show_status_bar(ctx, palette);

        if self.sidebar_visible {
            self.show_sidebar(ctx, palette);
        }

        self.show_central(ctx, palette);
        self.show_modal(ctx, palette);
        self.sync_window_title(ctx);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_tree_node(
    ui: &mut egui::Ui,
    node: &FileNode,
    depth: usize,
    expanded: &HashSet<PathBuf>,
    filtering: bool,
    query_lower: &str,
    selected_path: Option<&Path>,
    active_path: Option<&Path>,
    palette: Palette,
    action: &mut Option<TreeAction>,
) {
    let row_height = 22.0;
    let indent = depth as f32 * 14.0 + 8.0;
    let is_expanded = node.is_dir && (filtering || expanded.contains(&node.path));
    let is_selected = selected_path == Some(node.path.as_path());
    let is_active_file = !node.is_dir && active_path == Some(node.path.as_path());

    let row_width = ui.available_width().max(1.0);
    let (row_rect, row_resp) =
        ui.allocate_exact_size(Vec2::new(row_width, row_height), Sense::click());

    if is_selected {
        ui.painter()
            .rect_filled(row_rect, CornerRadius::same(0), palette.bg_selection);
    } else if is_active_file {
        ui.painter()
            .rect_filled(row_rect, CornerRadius::same(0), palette.bg_tab_active);
    } else if row_resp.hovered() {
        ui.painter()
            .rect_filled(row_rect, CornerRadius::same(0), palette.bg_tab_hover);
    }

    if is_active_file {
        ui.painter().rect_filled(
            Rect::from_min_max(
                row_rect.left_top(),
                Pos2::new(row_rect.left() + 2.0, row_rect.bottom()),
            ),
            CornerRadius::same(0),
            palette.accent,
        );
    }

    let font = FontId::proportional(12.5);
    let marker_x = row_rect.left() + indent;
    let text_x = marker_x + 14.0;

    if node.is_dir {
        let arrow = if is_expanded { "▾" } else { "▸" };
        ui.painter().text(
            Pos2::new(marker_x + 4.0, row_rect.center().y),
            egui::Align2::CENTER_CENTER,
            arrow,
            FontId::proportional(11.0),
            palette.text_muted,
        );
    } else {
        let dot_color = if is_active_file {
            palette.accent
        } else {
            palette.text_gutter
        };
        ui.painter()
            .circle_filled(Pos2::new(marker_x + 4.0, row_rect.center().y), 1.8, dot_color);
    }

    let name_color = if is_active_file || is_selected || node.is_dir {
        palette.text_primary
    } else {
        palette.text_muted
    };

    let clip_rect = Rect::from_min_max(
        Pos2::new(text_x, row_rect.top()),
        Pos2::new(row_rect.right() - 6.0, row_rect.bottom()),
    );
    ui.painter().with_clip_rect(clip_rect).text(
        Pos2::new(text_x, row_rect.center().y),
        egui::Align2::LEFT_CENTER,
        &node.name,
        font,
        name_color,
    );

    if row_resp.clicked() {
        if node.is_dir {
            *action = Some(TreeAction::ToggleDir(node.path.clone()));
        } else {
            *action = Some(TreeAction::OpenFile(node.path.clone()));
        }
    }

    let new_item_dir = if node.is_dir {
        node.path.clone()
    } else {
        node.path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| node.path.clone())
    };
    let node_path = node.path.clone();
    let is_dir = node.is_dir;

    row_resp.context_menu(|ui| {
        if ui.button("New File...").clicked() {
            *action = Some(TreeAction::NewFile(new_item_dir.clone()));
            ui.close();
        }
        if ui.button("New Folder...").clicked() {
            *action = Some(TreeAction::NewFolder(new_item_dir.clone()));
            ui.close();
        }
        ui.separator();
        if ui.button("Rename...").clicked() {
            *action = Some(TreeAction::Rename(node_path.clone()));
            ui.close();
        }
        if ui.button("Delete...").clicked() {
            *action = Some(TreeAction::Delete {
                path: node_path.clone(),
                is_dir,
            });
            ui.close();
        }
        ui.separator();
        if ui.button("Refresh").clicked() {
            *action = Some(TreeAction::Refresh);
            ui.close();
        }
    });

    if node.is_dir && is_expanded {
        for child in &node.children {
            if !FileTree::node_matches_filter(child, query_lower) {
                continue;
            }
            render_tree_node(
                ui,
                child,
                depth + 1,
                expanded,
                filtering,
                query_lower,
                selected_path,
                active_path,
                palette,
                action,
            );
        }
    }
}

fn remap_tree_paths(tree: &mut FileTree, old_path: &Path, new_path: &Path) {
    if let Some(selected) = tree.selected.clone() {
        if let Some(updated) = replace_path_prefix(&selected, old_path, new_path) {
            tree.selected = Some(updated);
        }
    }

    let mut updated_expanded = HashSet::with_capacity(tree.expanded.len());
    for entry in tree.expanded.drain() {
        if let Some(updated) = replace_path_prefix(&entry, old_path, new_path) {
            updated_expanded.insert(updated);
        } else {
            updated_expanded.insert(entry);
        }
    }
    tree.expanded = updated_expanded;
}

fn replace_path_prefix(candidate: &Path, old_path: &Path, new_path: &Path) -> Option<PathBuf> {
    if candidate == old_path {
        Some(new_path.to_path_buf())
    } else {
        candidate
            .strip_prefix(old_path)
            .ok()
            .map(|rel| new_path.join(rel))
    }
}

fn toggle_button(label: &str, active: bool, palette: Palette) -> egui::Button<'_> {
    let mut btn = egui::Button::new(
        RichText::new(label).color(if active {
            palette.text_primary
        } else {
            palette.text_muted
        }),
    );
    if active {
        btn = btn
            .fill(palette.bg_selection)
            .stroke(Stroke::new(1.0_f32, palette.accent));
    } else {
        btn = btn.fill(Color32::TRANSPARENT).stroke(Stroke::NONE);
    }
    btn
}

fn compact_button(label: &str, palette: Palette) -> egui::Button<'_> {
    egui::Button::new(RichText::new(label).small().color(palette.text_muted))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .min_size(Vec2::new(20.0, 20.0))
}

fn compact_toggle_button(label: &str, active: bool, palette: Palette) -> egui::Button<'_> {
    let mut btn = egui::Button::new(
        RichText::new(label).small().color(if active {
            palette.text_primary
        } else {
            palette.text_muted
        }),
    )
    .min_size(Vec2::new(22.0, 20.0));
    if active {
        btn = btn
            .fill(palette.bg_selection)
            .stroke(Stroke::new(1.0_f32, palette.accent));
    } else {
        btn = btn.fill(Color32::TRANSPARENT).stroke(Stroke::NONE);
    }
    btn
}

fn draw_horizontal_border(
    ctx: &egui::Context,
    layer_id: egui::LayerId,
    left: f32,
    right: f32,
    y: f32,
    color: Color32,
) {
    ctx.layer_painter(layer_id)
        .line_segment([Pos2::new(left, y), Pos2::new(right, y)], Stroke::new(1.0_f32, color));
}
