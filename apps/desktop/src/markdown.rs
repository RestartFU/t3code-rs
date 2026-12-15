use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use gpui::{
    div, img, prelude::*, px, AnyElement, App, Div, ElementId, FontStyle, FontWeight,
    HighlightStyle, Hsla, InteractiveText, SharedString, StrikethroughStyle, StyledText, Window,
};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::assets::Icon;
use crate::theme::{Appearance, Theme, MONO_FONT};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<SharedString>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inline {
    pub text: String,
    pub spans: Vec<(Range<usize>, Style)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Paragraph(Inline),
    Heading(u8, Inline),
    List {
        start: Option<u64>,
        items: Vec<Vec<Block>>,
    },
    Quote(Vec<Block>),
    Code {
        language: Option<SharedString>,
        text: SharedString,
    },
    Rule,
    Table {
        head: Vec<Inline>,
        rows: Vec<Vec<Inline>>,
    },
    Image {
        alt: SharedString,
        src: SharedString,
    },
}

pub type Document = Arc<Vec<Block>>;

impl Inline {
    fn push(&mut self, text: &str, style: &Style) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        let end = self.text.len();
        match self.spans.last_mut() {
            Some((range, last)) if range.end == start && last == style => range.end = end,
            _ => self.spans.push((start..end, style.clone())),
        }
    }

    fn trimmed(mut self) -> Self {
        let trimmed = self.text.trim_end().len();
        self.text.truncate(trimmed);
        self.spans.retain_mut(|(range, _)| {
            range.end = range.end.min(trimmed);
            range.start < range.end
        });
        self
    }

    fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }
}

enum Frame {
    Blocks(Vec<Block>),
    Quote(Vec<Block>),
    List {
        start: Option<u64>,
        items: Vec<Vec<Block>>,
    },
    Item(Vec<Block>),
    Table {
        head: Vec<Inline>,
        rows: Vec<Vec<Inline>>,
        row: Vec<Inline>,
    },
}

enum Target {
    Paragraph,
    Heading(u8),
    Cell,
}

struct Builder {
    frames: Vec<Frame>,
    inline: Option<(Target, Inline)>,
    style: Style,
    styles: Vec<Style>,
    code: Option<(Option<SharedString>, String)>,
    image: Option<(String, String)>,
}

impl Builder {
    fn push_block(&mut self, block: Block) {
        if let Some(Frame::Blocks(blocks) | Frame::Quote(blocks) | Frame::Item(blocks)) =
            self.frames.last_mut()
        {
            blocks.push(block);
        }
    }

    fn open_inline(&mut self, target: Target) {
        self.flush_inline();
        self.inline = Some((target, Inline::default()));
    }

    fn flush_inline(&mut self) {
        let Some((target, inline)) = self.inline.take() else {
            return;
        };
        let inline = inline.trimmed();
        match target {
            Target::Cell => {
                if let Some(Frame::Table { row, .. }) = self.frames.last_mut() {
                    row.push(inline);
                }
            }
            Target::Paragraph if inline.is_blank() => {}
            Target::Paragraph => self.push_block(Block::Paragraph(inline)),
            Target::Heading(level) => self.push_block(Block::Heading(level, inline)),
        }
    }

    fn text(&mut self, text: &str) {
        if let Some((_, alt)) = self.image.as_mut() {
            alt.push_str(text);
            return;
        }
        if let Some((_, code)) = self.code.as_mut() {
            code.push_str(text);
            return;
        }
        if self.inline.is_none() {
            self.inline = Some((Target::Paragraph, Inline::default()));
        }
        if let Some((_, inline)) = self.inline.as_mut() {
            inline.push(text, &self.style);
        }
    }

    fn enter_style(&mut self, change: impl FnOnce(&mut Style)) {
        self.styles.push(self.style.clone());
        change(&mut self.style);
    }

    fn leave_style(&mut self) {
        if let Some(style) = self.styles.pop() {
            self.style = style;
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => self.open_inline(Target::Paragraph),
            Tag::Heading { level, .. } => self.open_inline(Target::Heading(heading_level(level))),
            Tag::BlockQuote(_) => {
                self.flush_inline();
                self.frames.push(Frame::Quote(Vec::new()));
            }
            Tag::CodeBlock(kind) => {
                self.flush_inline();
                let language = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .filter(|language| !language.is_empty())
                        .map(|language| SharedString::from(language.to_string())),
                    CodeBlockKind::Indented => None,
                };
                self.code = Some((language, String::new()));
            }
            Tag::List(start) => {
                self.flush_inline();
                self.frames.push(Frame::List {
                    start,
                    items: Vec::new(),
                });
            }
            Tag::Item => {
                self.flush_inline();
                self.frames.push(Frame::Item(Vec::new()));
            }
            Tag::Table(_) => {
                self.flush_inline();
                self.frames.push(Frame::Table {
                    head: Vec::new(),
                    rows: Vec::new(),
                    row: Vec::new(),
                });
            }
            Tag::TableCell => self.open_inline(Target::Cell),
            Tag::Emphasis => self.enter_style(|style| style.italic = true),
            Tag::Strong => self.enter_style(|style| style.bold = true),
            Tag::Strikethrough => self.enter_style(|style| style.strike = true),
            Tag::Link { dest_url, .. } => {
                let link = SharedString::from(dest_url.to_string());
                self.enter_style(|style| style.link = Some(link));
            }
            Tag::Image { dest_url, .. } => {
                self.image = Some((dest_url.to_string(), String::new()));
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::TableCell => self.flush_inline(),
            TagEnd::BlockQuote(_) => {
                self.flush_inline();
                if let Some(Frame::Quote(blocks)) = self.frames.pop() {
                    self.push_block(Block::Quote(blocks));
                }
            }
            TagEnd::CodeBlock => {
                if let Some((language, mut text)) = self.code.take() {
                    if text.ends_with('\n') {
                        text.pop();
                    }
                    self.push_block(Block::Code {
                        language,
                        text: text.into(),
                    });
                }
            }
            TagEnd::List(_) => {
                self.flush_inline();
                if let Some(Frame::List { start, items }) = self.frames.pop() {
                    self.push_block(Block::List { start, items });
                }
            }
            TagEnd::Item => {
                self.flush_inline();
                if let Some(Frame::Item(blocks)) = self.frames.pop() {
                    if let Some(Frame::List { items, .. }) = self.frames.last_mut() {
                        items.push(blocks);
                    }
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                self.flush_inline();
                if let Some(Frame::Table { head, rows, row }) = self.frames.last_mut() {
                    let cells = std::mem::take(row);
                    if matches!(tag, TagEnd::TableHead) {
                        *head = cells;
                    } else {
                        rows.push(cells);
                    }
                }
            }
            TagEnd::Table => {
                if let Some(Frame::Table { head, rows, .. }) = self.frames.pop() {
                    self.push_block(Block::Table { head, rows });
                }
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link => {
                self.leave_style()
            }
            TagEnd::Image => {
                let Some((src, alt)) = self.image.take() else {
                    return;
                };
                if matches!(self.inline, Some((Target::Paragraph, _)) | None) {
                    self.flush_inline();
                    self.push_block(Block::Image {
                        alt: alt.into(),
                        src: src.into(),
                    });
                    self.inline = Some((Target::Paragraph, Inline::default()));
                } else {
                    self.text(&alt);
                }
            }
            _ => {}
        }
    }
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

pub fn parse(source: &str) -> Vec<Block> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM;
    let mut builder = Builder {
        frames: vec![Frame::Blocks(Vec::new())],
        inline: None,
        style: Style::default(),
        styles: Vec::new(),
        code: None,
        image: None,
    };
    for event in Parser::new_ext(source, options) {
        match event {
            Event::Start(tag) => builder.start(tag),
            Event::End(tag) => builder.end(tag),
            Event::Text(text) => builder.text(&text),
            Event::Code(code) => {
                builder.enter_style(|style| style.code = true);
                builder.text(&code);
                builder.leave_style();
            }
            Event::InlineHtml(html) | Event::Html(html) => builder.text(&html),
            Event::InlineMath(math) | Event::DisplayMath(math) => builder.text(&math),
            Event::FootnoteReference(label) => builder.text(&format!("[{label}]")),
            Event::SoftBreak => builder.text(" "),
            Event::HardBreak => builder.text("\n"),
            Event::Rule => {
                builder.flush_inline();
                builder.push_block(Block::Rule);
            }
            Event::TaskListMarker(done) => builder.text(if done { "☑ " } else { "☐ " }),
        }
    }
    builder.flush_inline();
    match builder.frames.into_iter().next() {
        Some(Frame::Blocks(blocks)) => blocks,
        _ => Vec::new(),
    }
}

pub struct Palette {
    pub code_block: Hsla,
    pub code_block_border: Option<Hsla>,
    pub text: Hsla,
    pub strong: Hsla,
    pub link: Hsla,
    pub code_background: Hsla,
    pub border: Hsla,
    pub muted: Hsla,
    pub muted_foreground: Hsla,
}

impl Palette {
    pub fn new(theme: &Theme, text: Hsla) -> Self {
        let (code_block, code_block_border) = match theme.appearance {
            Appearance::Dark => (Theme::with_alpha(gpui::white(), 0.11 * 0.32), None),
            Appearance::Light => (
                gpui::rgb(0xfafafa).into(),
                Some(Theme::with_alpha(theme.border, 0.7)),
            ),
        };
        Self {
            code_block,
            code_block_border,
            text,
            strong: theme.foreground,
            link: theme.info_foreground,
            code_background: Theme::with_alpha(theme.foreground, 0.1),
            border: theme.border,
            muted: theme.muted,
            muted_foreground: theme.muted_foreground,
        }
    }
}

const BLOCK_GAP: f32 = 10.4;
const LIST_GUTTER: f32 = 20.;

fn inline_element(id: ElementId, inline: &Inline, palette: &Palette) -> AnyElement {
    let mut highlights = Vec::new();
    let mut fonts = Vec::new();
    let mut links = Vec::new();
    for (range, style) in &inline.spans {
        let mut highlight = HighlightStyle::default();
        if style.bold {
            highlight.font_weight = Some(FontWeight::BOLD);
            highlight.color = Some(palette.strong);
        }
        if style.italic {
            highlight.font_style = Some(FontStyle::Italic);
        }
        if style.strike {
            highlight.strikethrough = Some(StrikethroughStyle {
                thickness: px(1.),
                color: None,
            });
        }
        if style.code {
            highlight.background_color = Some(palette.code_background);
            highlight.color = Some(palette.strong);
            fonts.push((range.clone(), SharedString::from(MONO_FONT)));
        }
        if let Some(link) = &style.link {
            highlight.color = Some(palette.link);
            links.push((range.clone(), link.clone()));
        }
        if highlight != HighlightStyle::default() {
            highlights.push((range.clone(), highlight));
        }
    }
    let text = StyledText::new(SharedString::from(inline.text.clone()))
        .with_highlights(highlights)
        .with_font_family_overrides(fonts);
    if links.is_empty() {
        return text.into_any_element();
    }
    let ranges = links.iter().map(|(range, _)| range.clone()).collect();
    InteractiveText::new(id, text)
        .on_click(ranges, move |index, _: &mut Window, cx: &mut App| {
            if let Some((_, url)) = links.get(index) {
                open_link(url, cx);
            }
        })
        .into_any_element()
}

fn open_link(url: &str, cx: &mut App) {
    if url.contains("://") || url.starts_with("mailto:") {
        cx.open_url(url);
    } else if Path::new(url).exists() {
        cx.open_with_system(Path::new(url));
    }
}

fn list_marker(start: Option<u64>, index: usize, depth: usize) -> String {
    let Some(start) = start else {
        return match depth % 3 {
            0 => "•",
            1 => "◦",
            _ => "▪",
        }
        .to_string();
    };
    let number = start + index as u64;
    match depth % 3 {
        1 => format!("{}.", alpha_marker(number)),
        2 => format!("{}.", roman_marker(number)),
        _ => format!("{number}."),
    }
}

fn alpha_marker(mut number: u64) -> String {
    let mut out = Vec::new();
    while number > 0 {
        number -= 1;
        out.push(b'a' + (number % 26) as u8);
        number /= 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

fn roman_marker(mut number: u64) -> String {
    const NUMERALS: [(u64, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = String::new();
    for (value, numeral) in NUMERALS {
        while number >= value {
            out.push_str(numeral);
            number -= value;
        }
    }
    out
}

struct Context<'a> {
    id: &'a str,
    palette: &'a Palette,
    depth: usize,
    ordered_depth: usize,
}

fn blocks(blocks: &[Block], path: &str, context: &Context) -> Div {
    let mut column = div().flex().flex_col().min_w_0();
    let mut previous: Option<&Block> = None;
    for (index, block) in blocks.iter().enumerate() {
        let path = format!("{path}.{index}");
        let gap = match (previous, block) {
            (None, _) => 0.,
            (_, Block::Heading(..)) => 20.,
            (Some(Block::Heading(..)), _) => 8.,
            _ => BLOCK_GAP,
        };
        column = column.child(
            div()
                .mt(px(gap))
                .child(block_element(block, &path, context)),
        );
        previous = Some(block);
    }
    column
}

fn block_element(block: &Block, path: &str, context: &Context) -> AnyElement {
    let palette = context.palette;
    let id = || ElementId::Name(format!("{}{path}", context.id).into());
    match block {
        Block::Paragraph(inline) => div()
            .child(inline_element(id(), inline, palette))
            .into_any(),
        Block::Heading(level, inline) => {
            let size = match level {
                1 => 20.,
                2 => 18.,
                3 => 16.,
                _ => 14.,
            };
            div()
                .text_size(px(size))
                .line_height(px(size * 1.3))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if *level == 6 {
                    palette.muted_foreground
                } else {
                    palette.strong
                })
                .child(inline_element(id(), inline, palette))
                .into_any()
        }
        Block::List { start, items } => {
            let depth = if start.is_some() {
                context.ordered_depth
            } else {
                context.depth
            };
            let nested = Context {
                id: context.id,
                palette,
                depth: context.depth + usize::from(start.is_none()),
                ordered_depth: context.ordered_depth + usize::from(start.is_some()),
            };
            let mut list = div().flex().flex_col().gap(px(4.));
            for (index, item) in items.iter().enumerate() {
                list = list.child(
                    div()
                        .flex()
                        .child(
                            div()
                                .flex_none()
                                .w(px(LIST_GUTTER))
                                .pr(px(6.))
                                .flex()
                                .justify_end()
                                .text_color(palette.muted_foreground)
                                .child(list_marker(*start, index, depth)),
                        )
                        .child(div().flex_1().min_w_0().child(blocks(
                            item,
                            &format!("{path}.{index}"),
                            &nested,
                        ))),
                );
            }
            list.into_any()
        }
        Block::Quote(inner) => div()
            .border_l_2()
            .border_color(Theme::with_alpha(palette.text, 0.35))
            .pl(px(12.8))
            .child(blocks(inner, path, context))
            .into_any(),
        Block::Code { language, text } => div()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(8.))
            .bg(palette.code_block)
            .when_some(palette.code_block_border, |block, border| {
                block.border_1().border_color(border)
            })
            .line_height(px(19.25))
            .child(
                div()
                    .flex()
                    .items_center()
                    .min_h(px(6.))
                    .pt(px(6.))
                    .pl(px(12.))
                    .pr(px(6.))
                    .font_family(MONO_FONT)
                    .text_size(px(11.))
                    .text_color(Theme::with_alpha(palette.strong, 0.72))
                    .children(language.clone()),
            )
            .child(
                div()
                    .px(px(14.4))
                    .py(px(12.8))
                    .font_family(MONO_FONT)
                    .text_color(palette.strong)
                    .child(text.clone()),
            )
            .into_any(),
        Block::Rule => div()
            .h(px(1.))
            .w_full()
            .my(px(8.))
            .bg(palette.border)
            .into_any(),
        Block::Table { head, rows } => {
            let row_border = Theme::with_alpha(palette.border, 0.6);
            let row = |cells: &[Inline], index: usize, header: bool| {
                let count = cells.len();
                div()
                    .flex()
                    .w_full()
                    .border_b_1()
                    .border_color(row_border)
                    .when(header, |row| row.font_weight(FontWeight::SEMIBOLD))
                    .children(cells.iter().enumerate().map(|(column, cell)| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .py(px(if header { 8.8 } else { 7.2 }))
                            .pl(px(if column == 0 { 0. } else { 12. }))
                            .pr(px(if column + 1 == count { 0. } else { 12. }))
                            .child(inline_element(
                                ElementId::Name(
                                    format!("{}{path}.{index}.{column}", context.id).into(),
                                ),
                                cell,
                                palette,
                            ))
                    }))
            };
            div()
                .flex()
                .flex_col()
                .w_full()
                .text_size(px(14.))
                .child(row(head, 0, true))
                .children(
                    rows.iter()
                        .enumerate()
                        .map(|(index, cells)| row(cells, index + 1, false)),
                )
                .into_any()
        }
        Block::Image { alt, src } => image_element(alt, src, palette),
    }
}

fn image_element(alt: &SharedString, src: &SharedString, palette: &Palette) -> AnyElement {
    let local = src.strip_prefix("file://").unwrap_or(src);
    if !src.contains("://") || src.starts_with("file://") {
        let path = Path::new(local);
        if path.is_absolute() && path.is_file() {
            return img(path.to_path_buf())
                .max_w(px(448.))
                .max_h(px(448.))
                .rounded(px(8.))
                .into_any_element();
        }
    }
    div()
        .flex()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(6.))
                .border_1()
                .border_color(Theme::with_alpha(palette.border, 0.4))
                .bg(Theme::with_alpha(palette.muted, 0.4))
                .px(px(8.))
                .py(px(4.))
                .text_xs()
                .text_color(palette.muted_foreground)
                .child(
                    Icon::CircleAlert
                        .render(px(14.))
                        .text_color(palette.muted_foreground),
                )
                .child(if alt.is_empty() {
                    SharedString::from("Image unavailable")
                } else {
                    alt.clone()
                }),
        )
        .into_any_element()
}

pub fn render(id: &str, document: &[Block], palette: &Palette) -> Div {
    let context = Context {
        id,
        palette,
        depth: 0,
        ordered_depth: 0,
    };
    blocks(document, "", &context)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> Inline {
        let mut inline = Inline::default();
        inline.push(text, &Style::default());
        inline
    }

    #[test]
    fn parses_emphasis_code_and_links_into_one_paragraph() {
        let parsed =
            parse("Codex **finished** in PR [#1](https://example.com/pull/1) with `cargo`.");
        let [Block::Paragraph(inline)] = parsed.as_slice() else {
            panic!("{parsed:?}");
        };
        assert_eq!(inline.text, "Codex finished in PR #1 with cargo.");
        let styled: Vec<(&str, &Style)> = inline
            .spans
            .iter()
            .map(|(range, style)| (&inline.text[range.clone()], style))
            .collect();
        assert!(styled.contains(&(
            "finished",
            &Style {
                bold: true,
                ..Style::default()
            }
        )));
        assert!(styled.contains(&(
            "#1",
            &Style {
                link: Some("https://example.com/pull/1".into()),
                ..Style::default()
            }
        )));
        assert!(styled.contains(&(
            "cargo",
            &Style {
                code: true,
                ..Style::default()
            }
        )));
    }

    #[test]
    fn parses_headings_lists_code_and_images() {
        let parsed = parse(
            "**What's new:**\n- one\n- two\n  1. nested\n\n## Checks\n```rust\nfn main() {}\n```\n\n![Phone](/tmp/a.png)\n\n---",
        );
        assert!(matches!(&parsed[0], Block::Paragraph(inline) if inline.text == "What's new:"));
        let Block::List { start: None, items } = &parsed[1] else {
            panic!("{parsed:?}");
        };
        assert_eq!(items.len(), 2);
        assert_eq!(items[0], vec![Block::Paragraph(plain("one"))]);
        assert!(matches!(&items[1][1], Block::List { start: Some(1), .. }));
        assert_eq!(parsed[2], Block::Heading(2, plain("Checks")));
        assert_eq!(
            parsed[3],
            Block::Code {
                language: Some("rust".into()),
                text: "fn main() {}".into(),
            }
        );
        assert_eq!(
            parsed[4],
            Block::Image {
                alt: "Phone".into(),
                src: "/tmp/a.png".into(),
            }
        );
        assert_eq!(parsed[5], Block::Rule);
    }

    #[test]
    fn parses_tables_and_quotes() {
        let parsed = parse("> quoted\n\n| a | b |\n|---|---|\n| 1 | 2 |\n");
        assert_eq!(
            parsed[0],
            Block::Quote(vec![Block::Paragraph(plain("quoted"))])
        );
        assert_eq!(
            parsed[1],
            Block::Table {
                head: vec![plain("a"), plain("b")],
                rows: vec![vec![plain("1"), plain("2")]],
            }
        );
    }

    #[test]
    fn list_markers_follow_nesting() {
        assert_eq!(list_marker(None, 0, 1), "◦");
        assert_eq!(list_marker(Some(3), 1, 0), "4.");
        assert_eq!(list_marker(Some(1), 27, 1), "ab.");
        assert_eq!(list_marker(Some(1), 3, 2), "iv.");
    }
}
