use gpui::{rgb, App, Global, Rgba};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ThemeMode {
    #[default]
    Macchiato,
    Latte,
}

impl ThemeMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Macchiato => Self::Latte,
            Self::Latte => Self::Macchiato,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Macchiato => "Catppuccin Macchiato (Dark)",
            Self::Latte => "Catppuccin Latte (Light)",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Macchiato => "☀",
            Self::Latte => "☾",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ThemePalette {
    pub mode: ThemeMode,
    pub bg_rail: u32,
    pub bg_sidebar: u32,
    pub bg_main: u32,
    pub bg_panel: u32,
    pub bg_surface: u32,
    pub bg_surface_hover: u32,
    pub bg_surface_active: u32,
    pub bg_input: u32,
    pub bg_code: u32,
    pub bg_modal_backdrop: u32,
    pub border: u32,
    pub border_strong: u32,
    pub text_primary: u32,
    pub text_secondary: u32,
    pub text_muted: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub accent_text: u32,
    pub accent_soft: u32,
    pub success: u32,
    pub warning: u32,
    pub danger: u32,
    pub info: u32,
    pub diff_add_bg: u32,
    pub diff_add_fg: u32,
    pub diff_del_bg: u32,
    pub diff_del_fg: u32,
}

impl ThemePalette {
    /// Catppuccin Macchiato with mauve accent (matches Buzz web/Tauri `.dark`).
    pub const MACCHIATO: Self = Self {
        mode: ThemeMode::Macchiato,
        bg_rail: 0x181926,           // Crust
        bg_sidebar: 0x1E2030,        // Mantle
        bg_main: 0x24273A,           // Base
        bg_panel: 0x1E2030,          // Mantle
        bg_surface: 0x363A4F,        // Surface0
        bg_surface_hover: 0x494D64,  // Surface1
        bg_surface_active: 0x5B6078, // Surface2
        bg_input: 0x181926,          // Crust
        bg_code: 0x181926,           // Crust
        bg_modal_backdrop: 0x11121B,
        border: 0x363A4F,         // Surface0
        border_strong: 0x5B6078,  // Surface2
        text_primary: 0xCAD3F5,   // Text
        text_secondary: 0xB8C0E0, // Subtext1
        text_muted: 0x8087A2,     // Overlay1
        accent: 0xC6A0F6,         // Mauve
        accent_hover: 0xD6B8FA,
        accent_text: 0x1E2030, // Mantle
        accent_soft: 0x332C4A,
        success: 0xA6DA95, // Green
        warning: 0xEED49F, // Yellow
        danger: 0xED8796,  // Red
        info: 0x8AADF4,    // Blue
        diff_add_bg: 0x243429,
        diff_add_fg: 0xA6DA95,
        diff_del_bg: 0x3A242B,
        diff_del_fg: 0xED8796,
    };

    /// Catppuccin Latte with mauve accent (matches Buzz web/Tauri `:root`).
    pub const LATTE: Self = Self {
        mode: ThemeMode::Latte,
        bg_rail: 0xDCE0E8,           // Crust
        bg_sidebar: 0xE6E9EF,        // Mantle
        bg_main: 0xEFF1F5,           // Base
        bg_panel: 0xE6E9EF,          // Mantle
        bg_surface: 0xCCD0DA,        // Surface0
        bg_surface_hover: 0xBCC0CC,  // Surface1
        bg_surface_active: 0xACB0BE, // Surface2
        bg_input: 0xFFFFFF,
        bg_code: 0xE6E9EF, // Mantle
        bg_modal_backdrop: 0x1E2030,
        border: 0xCCD0DA,         // Surface0
        border_strong: 0x9CA0B0,  // Overlay0
        text_primary: 0x4C4F69,   // Text
        text_secondary: 0x5C5F77, // Subtext1
        text_muted: 0x7C7F93,     // Overlay2
        accent: 0x8839EF,         // Mauve
        accent_hover: 0x7225D9,
        accent_text: 0xEFF1F5, // Base
        accent_soft: 0xE4D8F8,
        success: 0x40A02B, // Green
        warning: 0xDF8E1D, // Yellow
        danger: 0xD20F39,  // Red
        info: 0x1E66F5,    // Blue
        diff_add_bg: 0xDCEFD9,
        diff_add_fg: 0x2E7D20,
        diff_del_bg: 0xF5D9DE,
        diff_del_fg: 0xB80D32,
    };

    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Macchiato => Self::MACCHIATO,
            ThemeMode::Latte => Self::LATTE,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ActiveTheme(pub ThemeMode);

impl Global for ActiveTheme {}

pub fn current(cx: &App) -> ThemePalette {
    let mode = cx
        .try_global::<ActiveTheme>()
        .map(|t| t.0)
        .unwrap_or_default();
    ThemePalette::for_mode(mode)
}

pub fn toggle(cx: &mut App) -> ThemeMode {
    let next = current(cx).mode.toggle();
    cx.set_global(ActiveTheme(next));
    next
}

const AVATAR_PALETTE: [u32; 8] = [
    0xC6A0F6, // Mauve
    0x8AADF4, // Blue
    0x8BD5CA, // Teal
    0xA6DA95, // Green
    0xF5A97F, // Peach
    0xF0C6C6, // Flamingo
    0xEE99A0, // Maroon
    0x7DC4E4, // Sapphire
];

pub fn color(hex: u32) -> Rgba {
    rgb(hex)
}

pub fn avatar_color(seed: &str) -> Rgba {
    let hash = seed.bytes().fold(5381usize, |acc, byte| {
        acc.wrapping_mul(33) ^ usize::from(byte)
    });
    rgb(AVATAR_PALETTE[hash % AVATAR_PALETTE.len()])
}

pub fn initials(label: &str) -> String {
    let trimmed = label.trim().trim_start_matches(['#', '@']);
    let mut chars = trimmed
        .split_whitespace()
        .filter_map(|part| part.chars().next());
    match (chars.next(), chars.next()) {
        (Some(first), Some(second)) => {
            format!(
                "{}{}",
                first.to_ascii_uppercase(),
                second.to_ascii_uppercase()
            )
        }
        (Some(first), None) => {
            let mut rest = trimmed.chars();
            let _ = rest.next();
            match rest.next() {
                Some(second) => {
                    format!(
                        "{}{}",
                        first.to_ascii_uppercase(),
                        second.to_ascii_uppercase()
                    )
                }
                None => first.to_ascii_uppercase().to_string(),
            }
        }
        _ => "?".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_mode_toggles_between_macchiato_and_latte() {
        assert_eq!(ThemeMode::Macchiato.toggle(), ThemeMode::Latte);
        assert_eq!(ThemeMode::Latte.toggle(), ThemeMode::Macchiato);
        assert_ne!(ThemePalette::MACCHIATO.bg_main, ThemePalette::LATTE.bg_main);
    }
}
