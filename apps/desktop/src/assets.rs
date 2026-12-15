use std::borrow::Cow;

use anyhow::Result;
use gpui::{svg, AssetSource, Pixels, SharedString, Styled, Svg};

macro_rules! icons {
    ($($variant:ident => $file:literal),* $(,)?) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Icon {
            $($variant),*
        }

        impl Icon {
            pub fn path(self) -> &'static str {
                match self {
                    $(Icon::$variant => concat!("icons/", $file, ".svg")),*
                }
            }

            fn bytes(path: &str) -> Option<&'static [u8]> {
                match path {
                    $(concat!("icons/", $file, ".svg") => Some(include_bytes!(concat!("../assets/icons/", $file, ".svg"))),)*
                    _ => None,
                }
            }

            const ALL: &'static [Icon] = &[$(Icon::$variant),*];
        }
    };
}

icons! {
    AlarmClock => "alarm-clock",
    ArrowUp => "arrow-up",
    SendArrow => "send-arrow",
    Bot => "bot",
    Check => "check",
    ChevronDown => "chevron-down",
    ChevronLeft => "chevron-left",
    ChevronRight => "chevron-right",
    AlarmClockOff => "alarm-clock-off",
    CircleAlert => "circle-exclamation-point",
    CircleCheck => "circle-check",
    CircleDashed => "circle-dashed",
    CircleDot => "circle-dot",
    CircleDotDashed => "circle-dot-dashed",
    Folder => "folder",
    Gauge => "gauge",
    GitBranch => "git-branch",
    GitPullRequest => "git-pull-request",
    Laptop => "laptop",
    ListTodo => "list-todo",
    Loader => "loader-circle",
    MessageCircleQuestion => "message-circle-question-mark",
    Mic => "mic",
    PanelLeft => "panel-left",
    PanelRight => "panel-right",
    Paperclip => "paperclip",
    Pin => "pin",
    Plus => "plus",
    Search => "search",
    Settings => "settings",
    ShieldQuestion => "shield-question-mark",
    Sparkles => "sparkles",
    SquarePen => "square-pen",
    SquareTerminal => "square-terminal",
    Terminal => "terminal",
    Unplug => "unplug",
    UserRound => "user-round",
    ChartNoAxesColumn => "chart-no-axes-column",
    Cloud => "cloud",
    MessageSquare => "message-square",
    Monitor => "monitor",
    PanelBottom => "panel-bottom",
    Server => "server",
    SquareMenu => "square-menu",
    ProviderClaude => "provider-claude",
    ProviderOpenAI => "provider-openai",
    EmptyCardLeftFill => "empty-card-left-fill",
    EmptyCardLeftStroke => "empty-card-left-stroke",
    EmptyCardRightFill => "empty-card-right-fill",
    EmptyCardRightStroke => "empty-card-right-stroke",
    PanelLeftClose => "panel-left-close",
    GitPullRequestArrow => "git-pull-request-arrow",
    GitPullRequestDraft => "git-pull-request-draft",
    GitPullRequestClosed => "git-pull-request-closed",
    GitMerge => "git-merge",
    Info => "info",
    X => "x",
    WindowMinimize => "window-minimize",
    WindowMaximize => "window-maximize",
    WindowRestore => "window-restore",
    WindowClose => "window-close",
}

impl Icon {
    pub fn render(self, size: Pixels) -> Svg {
        svg().path(self.path()).size(size).flex_none()
    }
}

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(text) = crate::monogram::text_from_path(path) {
            return Ok(crate::monogram::svg(&text).map(|svg| Cow::Owned(svg.into_bytes())));
        }
        if path == GRAIN_PATH {
            return Ok(Some(Cow::Borrowed(GRAIN)));
        }
        Ok(Icon::bytes(path).map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Icon::ALL
            .iter()
            .map(|icon| icon.path())
            .filter(|candidate| candidate.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}

pub const GRAIN_PATH: &str = "surface/grain.png";
const GRAIN: &[u8] = include_bytes!("../assets/surface/grain.png");

pub struct BundledFont {
    pub family: &'static str,
    pub weight: u16,
    pub italic: bool,
    pub bytes: &'static [u8],
}

pub const BUNDLED_FONTS: &[BundledFont] = &[
    BundledFont {
        family: "Inter",
        weight: 400,
        italic: false,
        bytes: include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    },
    BundledFont {
        family: "Inter",
        weight: 500,
        italic: false,
        bytes: include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    },
    BundledFont {
        family: "Inter",
        weight: 600,
        italic: false,
        bytes: include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    },
    BundledFont {
        family: "Inter",
        weight: 400,
        italic: true,
        bytes: include_bytes!("../assets/fonts/Inter-Italic.ttf"),
    },
    BundledFont {
        family: "Liberation Mono",
        weight: 400,
        italic: false,
        bytes: include_bytes!("../assets/fonts/LiberationMono-Regular.ttf"),
    },
    BundledFont {
        family: "Liberation Mono",
        weight: 700,
        italic: false,
        bytes: include_bytes!("../assets/fonts/LiberationMono-Bold.ttf"),
    },
];

pub fn bundled_font(family: &str, weight: f32, italic: bool) -> Option<&'static BundledFont> {
    let candidates: Vec<&BundledFont> = BUNDLED_FONTS
        .iter()
        .filter(|font| font.family == family)
        .collect();
    let styled: Vec<&BundledFont> = candidates
        .iter()
        .copied()
        .filter(|font| font.italic == italic)
        .collect();
    let pool = if styled.is_empty() {
        candidates
    } else {
        styled
    };
    let weight = weight.round() as i32;
    let order = |font: &&BundledFont| -> (u8, i32) {
        let w = font.weight as i32;
        match weight {
            400..=500 if (weight..=500).contains(&w) => (0, w - weight),
            400..=500 if w < weight => (1, weight - w),
            400..=500 => (2, w - weight),
            _ if weight > 500 && w >= weight => (0, w - weight),
            _ if weight > 500 => (1, weight - w),
            _ if w <= weight => (0, weight - w),
            _ => (1, w - weight),
        }
    };
    pool.into_iter().min_by_key(order)
}

pub fn load_fonts(cx: &gpui::App) -> Result<()> {
    cx.text_system().add_fonts(
        BUNDLED_FONTS
            .iter()
            .map(|font| Cow::Borrowed(font.bytes))
            .collect(),
    )
}
