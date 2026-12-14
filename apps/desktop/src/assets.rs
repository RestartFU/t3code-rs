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

pub const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Inter-Italic.ttf"),
    include_bytes!("../assets/fonts/LiberationMono-Regular.ttf"),
    include_bytes!("../assets/fonts/LiberationMono-Bold.ttf"),
];

pub fn load_fonts(cx: &gpui::App) -> Result<()> {
    cx.text_system()
        .add_fonts(FONTS.iter().map(|bytes| Cow::Borrowed(*bytes)).collect())
}
