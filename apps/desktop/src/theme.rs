use gpui::{px, rgb, rgba, Hsla, Pixels};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Appearance {
    Light,
    Dark,
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub appearance: Appearance,
    pub background: Hsla,
    pub foreground: Hsla,
    pub card: Hsla,
    pub primary: Hsla,
    pub primary_foreground: Hsla,
    pub muted: Hsla,
    pub muted_foreground: Hsla,
    pub info_foreground: Hsla,
    pub accent: Hsla,
    pub border: Hsla,
    pub input: Hsla,
    pub message_surface: Hsla,
    pub sidebar: Hsla,
    pub sidebar_foreground: Hsla,
    pub sidebar_muted: Hsla,
    pub sidebar_border: Hsla,
    pub row_hover: Hsla,
    pub row_active: Hsla,
    pub row_selected: Hsla,
    pub secondary_label: Hsla,
    pub icon_muted: Hsla,
    pub sidebar_icon: Hsla,
    pub main_foreground: Hsla,
    pub send_idle: Hsla,
    pub warning: Hsla,
    pub warning_foreground: Hsla,
    pub error: Hsla,
    pub error_foreground: Hsla,
    pub status: StatusColors,
}

#[derive(Clone, Debug)]
pub struct StatusColors {
    pub working: Hsla,
    pub approval: Hsla,
    pub input: Hsla,
    pub plan: Hsla,
    pub done: Hsla,
    pub failed: Hsla,
}

#[cfg(target_os = "macos")]
pub const UI_FONT: &str = ".SystemUIFont";
#[cfg(not(target_os = "macos"))]
pub const UI_FONT: &str = "Inter";

#[cfg(target_os = "macos")]
pub const MONO_FONT: &str = "Menlo";
#[cfg(target_os = "windows")]
pub const MONO_FONT: &str = "Consolas";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const MONO_FONT: &str = "Liberation Mono";

pub const SIDEBAR_WIDTH: Pixels = px(256.);
pub const SIDEBAR_MIN_WIDTH: Pixels = px(208.);
pub const HEADER_HEIGHT: Pixels = px(52.);
pub const LANE_WIDTH: Pixels = px(736.);
pub const CARD_HEIGHT: Pixels = px(78.);
pub const SLIM_HEIGHT: Pixels = px(36.);

fn alpha(color: u32, opacity: f32) -> Hsla {
    let mut hsla: Hsla = rgb(color).into();
    hsla.a = opacity;
    hsla
}

impl Theme {
    pub fn dark() -> Self {
        Self {
            appearance: Appearance::Dark,
            background: rgb(0x000000).into(),
            foreground: rgb(0xf5f5f5).into(),
            card: rgb(0x111111).into(),
            primary: rgb(0x346bf1).into(),
            primary_foreground: rgb(0xffffff).into(),
            muted: rgba(0xffffff08).into(),
            muted_foreground: rgb(0xa1a1a1).into(),
            info_foreground: rgb(0x51a2ff).into(),
            accent: rgba(0xffffff0a).into(),
            border: rgba(0xffffff14).into(),
            input: rgba(0xffffff1c).into(),
            message_surface: rgb(0x1e1e1e).into(),
            sidebar: rgb(0x000000).into(),
            sidebar_foreground: rgb(0xf1f3f7).into(),
            sidebar_muted: rgb(0xa3a3a3).into(),
            sidebar_border: rgba(0xffffff14).into(),
            row_hover: rgb(0x131313).into(),
            row_active: rgb(0x1a1b1b).into(),
            row_selected: rgb(0x111111).into(),
            secondary_label: rgb(0x8f8f8f).into(),
            icon_muted: rgb(0xa1a1a1).into(),
            sidebar_icon: rgb(0x8b8b8b).into(),
            main_foreground: rgb(0xf5f5f5).into(),
            send_idle: rgba(0xf7f7f71f).into(),
            warning: rgb(0xfe9a00).into(),
            warning_foreground: rgb(0xffb900).into(),
            error: rgb(0xfb414a).into(),
            error_foreground: rgb(0xff6467).into(),
            status: StatusColors {
                working: alpha(0x7dd3fc, 0.8),
                approval: alpha(0xfcd34d, 0.9),
                input: rgb(0xa5b4fc).into(),
                plan: rgb(0xc4b5fd).into(),
                done: rgb(0x6ee7b7).into(),
                failed: rgb(0xfca5a5).into(),
            },
        }
    }

    pub fn light() -> Self {
        Self {
            appearance: Appearance::Light,
            background: rgb(0xfcfcfc).into(),
            foreground: rgb(0x18181b).into(),
            card: rgb(0xffffff).into(),
            primary: rgb(0x1b4ed8).into(),
            primary_foreground: rgb(0xffffff).into(),
            muted: rgb(0xfafafa).into(),
            muted_foreground: rgb(0x71717b).into(),
            info_foreground: rgb(0x1447e6).into(),
            accent: rgb(0xf4f4f5).into(),
            border: rgb(0xe4e4e7).into(),
            input: rgb(0xd4d4d8).into(),
            message_surface: rgb(0xebebed).into(),
            sidebar: rgb(0xfafafa).into(),
            sidebar_foreground: rgb(0x18181b).into(),
            sidebar_muted: rgb(0x71717b).into(),
            sidebar_border: rgb(0xe4e4e7).into(),
            row_hover: rgb(0xfcfcfc).into(),
            row_active: rgb(0xffffff).into(),
            row_selected: rgb(0xffffff).into(),
            secondary_label: rgb(0x71717b).into(),
            icon_muted: rgb(0x71717b).into(),
            sidebar_icon: rgb(0x85868e).into(),
            main_foreground: rgb(0x262626).into(),
            send_idle: rgba(0x1919191f).into(),
            warning: rgb(0xfe9a00).into(),
            warning_foreground: rgb(0xbb4d00).into(),
            error: rgb(0xfb2c36).into(),
            error_foreground: rgb(0xc10007).into(),
            status: StatusColors {
                working: rgb(0x0284c7).into(),
                approval: rgb(0xd97706).into(),
                input: rgb(0x4f46e5).into(),
                plan: rgb(0x7c3aed).into(),
                done: rgb(0x059669).into(),
                failed: rgb(0xdc2626).into(),
            },
        }
    }

    pub fn project_color(&self, name: &str) -> Hsla {
        let (dark, light) = match name {
            "red" => (0xf87171, 0xdc2626),
            "orange" => (0xfb923c, 0xea580c),
            "amber" => (0xfbbf24, 0xd97706),
            "yellow" => (0xfacc15, 0xca8a04),
            "lime" => (0xa3e635, 0x65a30d),
            "green" => (0x4ade80, 0x16a34a),
            "emerald" => (0x34d399, 0x059669),
            "teal" => (0x2dd4bf, 0x0d9488),
            "cyan" => (0x22d3ee, 0x0891b2),
            "sky" => (0x38bdf8, 0x0284c7),
            "blue" => (0x60a5fa, 0x2563eb),
            "indigo" => (0x818cf8, 0x4f46e5),
            "violet" => (0xa78bfa, 0x7c3aed),
            "purple" => (0xc084fc, 0x9333ea),
            "fuchsia" => (0xe879f9, 0xc026d3),
            "pink" => (0xf472b6, 0xdb2777),
            "rose" => (0xfb7185, 0xe11d48),
            _ => (0x9ca3af, 0x4b5563),
        };
        match self.appearance {
            Appearance::Dark => rgb(dark).into(),
            Appearance::Light => rgb(light).into(),
        }
    }

    pub fn with_alpha(color: Hsla, opacity: f32) -> Hsla {
        Hsla {
            a: color.a * opacity,
            ..color
        }
    }
}

impl gpui::Global for Theme {}

pub trait TextScale: gpui::Styled + Sized {
    fn text_xs_lh(self) -> Self {
        self.text_size(px(12.)).line_height(px(16.))
    }

    fn text_xs_block(self) -> Self {
        self.text_xs_lh().relative().top(px(-0.5))
    }

    fn text_sm_lh(self) -> Self {
        self.text_size(px(14.)).line_height(px(20.))
    }
}

impl<T: gpui::Styled> TextScale for T {}
