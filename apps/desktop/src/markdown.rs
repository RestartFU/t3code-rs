use std::path::Path;

use crate::assets::Icon;
use crate::theme::{Appearance, Theme, MONO_FONT};
use gpui::{
    div, img, prelude::*, px, AnyElement, App, Div, ElementId, FontStyle, FontWeight,
    HighlightStyle, Hsla, InteractiveText, SharedString, StrikethroughStyle, StyledText, Window,
};

pub use t3_markdown::{parse, Block, Document, Inline, Style};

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

fn image_element(alt: &str, src: &str, palette: &Palette) -> AnyElement {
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
                    alt.to_owned().into()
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

    #[test]
    fn list_markers_follow_nesting() {
        assert_eq!(list_marker(None, 0, 1), "◦");
        assert_eq!(list_marker(Some(3), 1, 0), "4.");
        assert_eq!(list_marker(Some(1), 27, 1), "ab.");
        assert_eq!(list_marker(Some(1), 3, 2), "iv.");
    }
}
