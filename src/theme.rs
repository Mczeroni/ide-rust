use egui::{Color32, CornerRadius, Shadow, Stroke, Visuals};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg_app: Color32,
    pub bg_sidebar: Color32,
    pub bg_bar: Color32,
    pub bg_tab_active: Color32,
    pub bg_tab_hover: Color32,
    pub bg_gutter: Color32,
    pub bg_active_line: Color32,
    pub bg_selection: Color32,
    pub bg_search_match: Color32,
    pub bg_search_current: Color32,
    pub border: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub text_gutter: Color32,
    pub text_gutter_active: Color32,
    pub accent: Color32,
    pub dirty_dot: Color32,
    pub danger: Color32,
    pub success: Color32,
}

impl ThemeMode {
    pub fn toggle(&mut self) {
        *self = match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        };
    }

    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }

    pub fn syntect_theme_name(self) -> &'static str {
        match self {
            Self::Dark => "base16-ocean.dark",
            Self::Light => "InspiredGitHub",
        }
    }

    pub fn palette(self) -> Palette {
        match self {
            Self::Dark => Palette {
                bg_app: Color32::from_rgb(0x18, 0x1A, 0x1F),
                bg_sidebar: Color32::from_rgb(0x13, 0x15, 0x19),
                bg_bar: Color32::from_rgb(0x15, 0x17, 0x1C),
                bg_tab_active: Color32::from_rgb(0x18, 0x1A, 0x1F),
                bg_tab_hover: Color32::from_rgb(0x21, 0x25, 0x2C),
                bg_gutter: Color32::from_rgb(0x18, 0x1A, 0x1F),
                bg_active_line: Color32::from_rgb(0x1F, 0x23, 0x2A),
                bg_selection: Color32::from_rgb(0x28, 0x43, 0x66),
                bg_search_match: Color32::from_rgba_unmultiplied(0xE5, 0xC0, 0x7B, 0x3D),
                bg_search_current: Color32::from_rgba_unmultiplied(0xE5, 0xA5, 0x4B, 0x78),
                border: Color32::from_rgb(0x2A, 0x2E, 0x37),
                text_primary: Color32::from_rgb(0xDC, 0xE0, 0xE8),
                text_muted: Color32::from_rgb(0x8A, 0x91, 0x9E),
                text_gutter: Color32::from_rgb(0x58, 0x5F, 0x6B),
                text_gutter_active: Color32::from_rgb(0xC4, 0xCA, 0xD6),
                accent: Color32::from_rgb(0x52, 0x8B, 0xFF),
                dirty_dot: Color32::from_rgb(0xE5, 0xA5, 0x4B),
                danger: Color32::from_rgb(0xE0, 0x6C, 0x75),
                success: Color32::from_rgb(0x73, 0xC9, 0x91),
            },
            Self::Light => Palette {
                bg_app: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                bg_sidebar: Color32::from_rgb(0xF6, 0xF7, 0xF9),
                bg_bar: Color32::from_rgb(0xF2, 0xF4, 0xF7),
                bg_tab_active: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                bg_tab_hover: Color32::from_rgb(0xEA, 0xEC, 0xEF),
                bg_gutter: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                bg_active_line: Color32::from_rgb(0xF5, 0xF7, 0xFA),
                bg_selection: Color32::from_rgb(0xCB, 0xE0, 0xFA),
                bg_search_match: Color32::from_rgba_unmultiplied(0xF5, 0xC5, 0x42, 0x55),
                bg_search_current: Color32::from_rgba_unmultiplied(0xE6, 0x8A, 0x00, 0x7A),
                border: Color32::from_rgb(0xDF, 0xE3, 0xE8),
                text_primary: Color32::from_rgb(0x1F, 0x23, 0x28),
                text_muted: Color32::from_rgb(0x5F, 0x67, 0x73),
                text_gutter: Color32::from_rgb(0x9A, 0xA2, 0xAE),
                text_gutter_active: Color32::from_rgb(0x2F, 0x36, 0x40),
                accent: Color32::from_rgb(0x25, 0x63, 0xEB),
                dirty_dot: Color32::from_rgb(0xD9, 0x77, 0x06),
                danger: Color32::from_rgb(0xDC, 0x26, 0x26),
                success: Color32::from_rgb(0x16, 0xA3, 0x4A),
            },
        }
    }

    pub fn apply(self, ctx: &egui::Context) {
        let p = self.palette();
        let mut visuals = if self.is_dark() {
            Visuals::dark()
        } else {
            Visuals::light()
        };

        let radius = CornerRadius::same(4);
        let border_stroke = Stroke::new(1.0_f32, p.border);
        let accent_stroke = Stroke::new(1.0_f32, p.accent);

        visuals.panel_fill = p.bg_app;
        visuals.window_fill = p.bg_sidebar;
        visuals.extreme_bg_color = p.bg_app;
        visuals.faint_bg_color = p.bg_active_line;
        visuals.code_bg_color = p.bg_sidebar;

        visuals.window_corner_radius = radius;
        visuals.menu_corner_radius = radius;
        visuals.window_stroke = border_stroke;
        visuals.window_shadow = Shadow::NONE;
        visuals.popup_shadow = Shadow::NONE;

        visuals.hyperlink_color = p.accent;
        visuals.warn_fg_color = p.dirty_dot;
        visuals.error_fg_color = p.danger;

        visuals.selection.bg_fill = p.bg_selection;
        visuals.selection.stroke = accent_stroke;

        visuals.widgets.noninteractive.bg_fill = p.bg_bar;
        visuals.widgets.noninteractive.weak_bg_fill = p.bg_bar;
        visuals.widgets.noninteractive.bg_stroke = border_stroke;
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
        visuals.widgets.noninteractive.corner_radius = radius;

        visuals.widgets.inactive.bg_fill = p.bg_tab_hover;
        visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
        visuals.widgets.inactive.corner_radius = radius;

        visuals.widgets.hovered.bg_fill = p.bg_tab_hover;
        visuals.widgets.hovered.weak_bg_fill = p.bg_tab_hover;
        visuals.widgets.hovered.bg_stroke = border_stroke;
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
        visuals.widgets.hovered.corner_radius = radius;
        visuals.widgets.hovered.expansion = 0.0;

        visuals.widgets.active.bg_fill = p.bg_selection;
        visuals.widgets.active.weak_bg_fill = p.bg_selection;
        visuals.widgets.active.bg_stroke = accent_stroke;
        visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
        visuals.widgets.active.corner_radius = radius;
        visuals.widgets.active.expansion = 0.0;

        visuals.widgets.open.bg_fill = p.bg_tab_hover;
        visuals.widgets.open.weak_bg_fill = p.bg_tab_hover;
        visuals.widgets.open.bg_stroke = border_stroke;
        visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
        visuals.widgets.open.corner_radius = radius;

        visuals.striped = false;
        visuals.slider_trailing_fill = false;
        visuals.button_frame = true;

        ctx.set_theme(if self.is_dark() {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
        ctx.set_visuals(visuals);

        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(6.0, 4.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
        style.spacing.menu_margin = egui::Margin::same(6);
        style.spacing.window_margin = egui::Margin::same(10);
        style.spacing.scroll.floating = true;
        ctx.set_style(style);
    }
}
