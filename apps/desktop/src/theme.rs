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

pub const UI_FONT: &str = "Inter";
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
            muted_foreground: rgb(0x818181).into(),
            accent: rgb(0x141414).into(),
            border: rgb(0x191919).into(),
            input: rgba(0xffffff1c).into(),
            message_surface: rgb(0x141414).into(),
            sidebar: rgb(0x000000).into(),
            sidebar_foreground: rgb(0xf1f3f7).into(),
            sidebar_muted: rgb(0xa3a3a3).into(),
            sidebar_border: rgb(0x191919).into(),
            row_hover: rgb(0x131313).into(),
            row_active: rgb(0x1a1b1b).into(),
            row_selected: rgb(0x111111).into(),
            secondary_label: rgb(0x8f8f8f).into(),
            icon_muted: rgb(0x818181).into(),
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
            accent: rgb(0xf4f4f5).into(),
            border: rgb(0xe4e4e7).into(),
            input: rgb(0xd4d4d8).into(),
            message_surface: rgb(0xf4f4f5).into(),
            sidebar: rgb(0xfafafa).into(),
            sidebar_foreground: rgb(0x18181b).into(),
            sidebar_muted: rgb(0x71717b).into(),
            sidebar_border: rgb(0xe4e4e7).into(),
            row_hover: rgb(0xfcfcfc).into(),
            row_active: rgb(0xffffff).into(),
            row_selected: rgb(0xffffff).into(),
            secondary_label: rgb(0x71717b).into(),
            icon_muted: rgb(0x71717b).into(),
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

    pub fn with_alpha(color: Hsla, opacity: f32) -> Hsla {
        Hsla {
            a: color.a * opacity,
            ..color
        }
    }
}

impl gpui::Global for Theme {}
