use std::ops::Range;
use std::sync::Arc;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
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
        language: Option<String>,
        text: String,
    },
    Rule,
    Table {
        head: Vec<Inline>,
        rows: Vec<Vec<Inline>>,
    },
    Image {
        alt: String,
        src: String,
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
    code: Option<(Option<String>, String)>,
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
                        .map(str::to_owned),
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
                let link = dest_url.to_string();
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
                    self.push_block(Block::Code { language, text });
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
                    self.push_block(Block::Image { alt, src });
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
}
