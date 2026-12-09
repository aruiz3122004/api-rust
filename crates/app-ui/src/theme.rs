use core_net::HttpMethod;
use gpui::{rgb, Hsla};

/// Minimalist, professional theme palette (sharp radii, ghost buttons, semantic text colors).
#[derive(Debug, Clone, Copy)]
pub struct ThemeColors {
    pub bg_window: Hsla,
    pub bg_surface: Hsla,
    pub bg_elevated: Hsla,
    pub bg_input: Hsla,
    pub bg_hover: Hsla,
    pub border: Hsla,
    pub border_focus: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub accent: Hsla,
    pub selection_bg: Hsla,
    pub selection_text: Hsla,
    pub danger: Hsla,
    pub skeleton: Hsla,
}

impl ThemeColors {
    pub fn dark() -> Self {
        Self {
            bg_window: rgb(0x0D0F14).into(),
            bg_surface: rgb(0x13161E).into(),
            bg_elevated: rgb(0x1A1E29).into(),
            bg_input: rgb(0x0B0D12).into(),
            bg_hover: rgb(0x1F2433).into(),
            border: rgb(0x262B38).into(),
            border_focus: rgb(0x3B82F6).into(),
            text_primary: rgb(0xF1F5F9).into(),
            text_secondary: rgb(0x94A3B8).into(),
            text_muted: rgb(0x64748B).into(),
            accent: rgb(0x3B82F6).into(),
            selection_bg: rgb(0x2563EB).into(),
            selection_text: rgb(0xFFFFFF).into(),
            danger: rgb(0xEF4444).into(),
            skeleton: rgb(0x1E2433).into(),
        }
    }

    pub fn light() -> Self {
        Self {
            bg_window: rgb(0xFFFFFF).into(),
            bg_surface: rgb(0xF8FAFC).into(),
            bg_elevated: rgb(0xFFFFFF).into(),
            bg_input: rgb(0xFFFFFF).into(),
            bg_hover: rgb(0xF1F5F9).into(),
            border: rgb(0xE2E8F0).into(),
            border_focus: rgb(0x2563EB).into(),
            text_primary: rgb(0x0F172A).into(),
            text_secondary: rgb(0x475569).into(),
            text_muted: rgb(0x94A3B8).into(),
            accent: rgb(0x2563EB).into(),
            selection_bg: rgb(0x2563EB).into(),
            selection_text: rgb(0xFFFFFF).into(),
            danger: rgb(0xDC2626).into(),
            skeleton: rgb(0xE2E8F0).into(),
        }
    }
}

/// High-contrast semantic TEXT colors for HTTP methods (no background fill).
pub fn method_text_color(method: HttpMethod, dark_mode: bool) -> Hsla {
    if dark_mode {
        match method {
            HttpMethod::Get => rgb(0x22C55E).into(),     // Crisp Green
            HttpMethod::Post => rgb(0xF97316).into(),    // Crisp Orange
            HttpMethod::Put => rgb(0x60A5FA).into(),     // Crisp Blue
            HttpMethod::Patch => rgb(0xC084FC).into(),   // Crisp Purple
            HttpMethod::Delete => rgb(0xF87171).into(),  // Crisp Red
            HttpMethod::Head => rgb(0x2DD4BF).into(),    // Crisp Teal
            HttpMethod::Options => rgb(0x94A3B8).into(), // Crisp Slate
        }
    } else {
        match method {
            HttpMethod::Get => rgb(0x15803D).into(),
            HttpMethod::Post => rgb(0xC2410C).into(),
            HttpMethod::Put => rgb(0x1D4ED8).into(),
            HttpMethod::Patch => rgb(0x7E22CE).into(),
            HttpMethod::Delete => rgb(0xB91C1C).into(),
            HttpMethod::Head => rgb(0x0F766E).into(),
            HttpMethod::Options => rgb(0x475569).into(),
        }
    }
}

/// THE ONLY solid colored badge in the UI: HTTP Status Code (2xx green, 4xx orange, 5xx red).
pub fn status_solid_color(status: u16) -> Hsla {
    match status {
        100..=199 => rgb(0x0284C7).into(),
        200..=299 => rgb(0x16A34A).into(),
        300..=399 => rgb(0x2563EB).into(),
        400..=499 => rgb(0xD97706).into(),
        _ => rgb(0xDC2626).into(),
    }
}

pub fn format_bytes(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}
