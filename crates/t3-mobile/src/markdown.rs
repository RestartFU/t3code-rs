use t3_markdown::{Block, Inline};

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Cell {
    pub spans: Vec<Span>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ListItem {
    pub blocks: Vec<MarkdownBlock>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TableRow {
    pub cells: Vec<Cell>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum MarkdownBlock {
    Paragraph {
        spans: Vec<Span>,
    },
    Heading {
        level: u8,
        spans: Vec<Span>,
    },
    ItemList {
        start: Option<u64>,
        items: Vec<ListItem>,
    },
    Quote {
        blocks: Vec<MarkdownBlock>,
    },
    Code {
        language: Option<String>,
        text: String,
    },
    Rule,
    Table {
        head: Vec<Cell>,
        rows: Vec<TableRow>,
    },
    Image {
        alt: String,
        src: String,
    },
}

fn spans(inline: &Inline) -> Vec<Span> {
    inline
        .spans
        .iter()
        .map(|(range, style)| Span {
            text: inline.text[range.clone()].to_owned(),
            bold: style.bold,
            italic: style.italic,
            strike: style.strike,
            code: style.code,
            link: style.link.clone(),
        })
        .collect()
}

fn cells(inlines: &[Inline]) -> Vec<Cell> {
    inlines
        .iter()
        .map(|inline| Cell {
            spans: spans(inline),
        })
        .collect()
}

fn block(block: &Block) -> MarkdownBlock {
    match block {
        Block::Paragraph(inline) => MarkdownBlock::Paragraph {
            spans: spans(inline),
        },
        Block::Heading(level, inline) => MarkdownBlock::Heading {
            level: *level,
            spans: spans(inline),
        },
        Block::List { start, items } => MarkdownBlock::ItemList {
            start: *start,
            items: items
                .iter()
                .map(|item| ListItem {
                    blocks: item.iter().map(self::block).collect(),
                })
                .collect(),
        },
        Block::Quote(blocks) => MarkdownBlock::Quote {
            blocks: blocks.iter().map(self::block).collect(),
        },
        Block::Code { language, text } => MarkdownBlock::Code {
            language: language.clone(),
            text: text.clone(),
        },
        Block::Rule => MarkdownBlock::Rule,
        Block::Table { head, rows } => MarkdownBlock::Table {
            head: cells(head),
            rows: rows
                .iter()
                .map(|row| TableRow { cells: cells(row) })
                .collect(),
        },
        Block::Image { alt, src } => MarkdownBlock::Image {
            alt: alt.clone(),
            src: src.clone(),
        },
    }
}

pub fn blocks(source: &str) -> Vec<MarkdownBlock> {
    t3_markdown::parse(source).iter().map(block).collect()
}
