use gpui::{rgb, Rgba};

pub const BG_RAIL: u32 = 0x0E1117;
pub const BG_SIDEBAR: u32 = 0x151922;
pub const BG_MAIN: u32 = 0x1A1F2B;
pub const BG_PANEL: u32 = 0x161B25;
pub const BG_SURFACE: u32 = 0x222838;
pub const BG_SURFACE_HOVER: u32 = 0x2A3245;
pub const BG_SURFACE_ACTIVE: u32 = 0x323C54;
pub const BG_INPUT: u32 = 0x131720;
pub const BG_CODE: u32 = 0x11151D;
pub const BG_MODAL_BACKDROP: u32 = 0x080A0E;

pub const BORDER: u32 = 0x2A3142;
pub const BORDER_STRONG: u32 = 0x3B455E;

pub const TEXT_PRIMARY: u32 = 0xE8ECF4;
pub const TEXT_SECONDARY: u32 = 0xA6B0C3;
pub const TEXT_MUTED: u32 = 0x6F7B91;

pub const ACCENT: u32 = 0xF5A623;
pub const ACCENT_HOVER: u32 = 0xFFB845;
pub const ACCENT_TEXT: u32 = 0x12151C;
pub const ACCENT_SOFT: u32 = 0x2F271B;

pub const SUCCESS: u32 = 0x22C55E;
pub const WARNING: u32 = 0xF59E0B;
pub const DANGER: u32 = 0xEF4444;
pub const INFO: u32 = 0x38BDF8;

const AVATAR_PALETTE: [u32; 8] = [
    0xD97706, 0x2563EB, 0x059669, 0x9333EA, 0xDB2777, 0x0891B2, 0xCA8A04, 0x4F46E5,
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
