//! The assistant's replies are Markdown: [`parse`] turns one into a small layout model (headings,
//! paragraphs, lists, quotes, code, tables; bold, italic, strikethrough, inline code and links)
//! and [`show`] lays that out to the panel's width, never wider.

use egui::text::LayoutJob;
use egui::{Align, FontSelection, Layout, RichText, Stroke, vec2};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::ubotapps::UbotApp;

/// Lists and quotes nested deeper than this are laid out flat (hostile input cannot recurse the UI).
const MAX_DEPTH: usize = 12;
/// A table whose columns would be narrower than this shows each row as a record instead.
const MIN_COLUMN: f32 = 56.0;

/// A run of text with one style.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub strong: bool,
    pub emphasis: bool,
    pub strike: bool,
    pub code: bool,
    /// Where the run links to.
    pub link: Option<String>,
}

impl Span {
    fn same_style(&self, other: &Span) -> bool {
        (self.strong, self.emphasis, self.strike, self.code, &self.link) == (other.strong, other.emphasis, other.strike, other.code, &other.link)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        spans: Vec<Span>,
    },
    Paragraph(Vec<Span>),
    /// `start` is the first number of an ordered list; `None` for bullets.
    List {
        start: Option<u64>,
        items: Vec<Vec<Block>>,
    },
    Quote(Vec<Block>),
    Code(String),
    Table {
        head: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
    Rule,
}

enum Container {
    Root(Vec<Block>),
    Quote(Vec<Block>),
    List { start: Option<u64>, items: Vec<Vec<Block>> },
    Item(Vec<Block>),
}

#[derive(Default)]
struct TableBuild {
    head: Vec<Vec<Span>>,
    rows: Vec<Vec<Vec<Span>>>,
    row: Vec<Vec<Span>>,
}

#[derive(Default)]
struct Builder {
    stack: Vec<Container>,
    spans: Vec<Span>,
    strong: usize,
    emphasis: usize,
    strike: usize,
    links: Vec<String>,
    code: Option<String>,
    table: Option<TableBuild>,
    /// Containers opened past [`MAX_DEPTH`] and not built.
    overflow: usize,
}

impl Builder {
    fn push_block(&mut self, block: Block) {
        match self.stack.last_mut() {
            Some(Container::Root(blocks) | Container::Quote(blocks) | Container::Item(blocks)) => blocks.push(block),
            Some(Container::List { items, .. }) => items.push(vec![block]),
            None => self.stack.push(Container::Root(vec![block])),
        }
    }

    /// The inline text so far becomes a paragraph of the innermost container.
    fn flush(&mut self) {
        if self.table.is_none() && !self.spans.is_empty() {
            let spans = std::mem::take(&mut self.spans);
            self.push_block(Block::Paragraph(spans));
        }
    }

    fn text(&mut self, text: &str, code: bool) {
        if let Some(block) = &mut self.code {
            block.push_str(text);
            return;
        }
        let span = Span {
            text: text.to_owned(),
            strong: self.strong > 0,
            emphasis: self.emphasis > 0,
            strike: self.strike > 0,
            code,
            link: self.links.last().cloned(),
        };
        match self.spans.last_mut() {
            Some(last) if last.same_style(&span) => last.text.push_str(text),
            _ => self.spans.push(span),
        }
    }

    fn open(&mut self, container: Container) {
        self.flush();
        if self.overflow > 0 || self.stack.len() > MAX_DEPTH {
            self.overflow += 1;
        } else {
            self.stack.push(container);
        }
    }

    fn close(&mut self) {
        self.flush();
        if self.overflow > 0 {
            self.overflow -= 1;
            return;
        }
        if self.stack.len() <= 1 {
            return;
        }
        let Some(container) = self.stack.pop() else { return };
        match container {
            Container::Item(blocks) => match self.stack.last_mut() {
                Some(Container::List { items, .. }) => items.push(blocks),
                _ => blocks.into_iter().for_each(|block| self.push_block(block)),
            },
            Container::List { start, items } => self.push_block(Block::List { start, items }),
            Container::Quote(blocks) => self.push_block(Block::Quote(blocks)),
            Container::Root(blocks) => blocks.into_iter().for_each(|block| self.push_block(block)),
        }
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => self.text(&text, false),
            Event::Code(text) | Event::InlineMath(text) | Event::DisplayMath(text) => self.text(&text, true),
            Event::SoftBreak => self.text(" ", false),
            Event::HardBreak => self.text("\n", false),
            Event::Rule => {
                self.flush();
                self.push_block(Block::Rule);
            }
            Event::TaskListMarker(done) => self.text(if done { "[x] " } else { "[ ] " }, false),
            Event::FootnoteReference(name) => self.text(&format!("[{name}]"), false),
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph | Tag::Heading { .. } | Tag::HtmlBlock => self.flush(),
            Tag::BlockQuote(_) => self.open(Container::Quote(Vec::new())),
            Tag::List(start) => self.open(Container::List { start, items: Vec::new() }),
            Tag::Item => self.open(Container::Item(Vec::new())),
            Tag::CodeBlock(_) => {
                self.flush();
                self.code = Some(String::new());
            }
            Tag::Table(_) => {
                self.flush();
                self.table = Some(TableBuild::default());
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(table) = &mut self.table {
                    table.row.clear();
                }
            }
            Tag::Strong => self.strong += 1,
            Tag::Emphasis => self.emphasis += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => self.links.push(dest_url.into_string()),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => self.flush(),
            TagEnd::Heading(level) => {
                let spans = std::mem::take(&mut self.spans);
                if !spans.is_empty() {
                    self.push_block(Block::Heading { level: heading_level(level), spans });
                }
            }
            TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item => self.close(),
            TagEnd::CodeBlock => {
                if let Some(code) = self.code.take() {
                    self.push_block(Block::Code(code.trim_end_matches('\n').to_owned()));
                }
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.spans);
                if let Some(table) = &mut self.table {
                    table.row.push(cell);
                }
            }
            TagEnd::TableHead => {
                if let Some(table) = &mut self.table {
                    table.head = std::mem::take(&mut table.row);
                }
            }
            TagEnd::TableRow => {
                if let Some(table) = &mut self.table {
                    let row = std::mem::take(&mut table.row);
                    table.rows.push(row);
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    self.push_block(Block::Table { head: table.head, rows: table.rows });
                }
            }
            TagEnd::Strong => self.strong = self.strong.saturating_sub(1),
            TagEnd::Emphasis => self.emphasis = self.emphasis.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link | TagEnd::Image => {
                self.links.pop();
            }
            _ => {}
        }
    }

    fn finish(mut self) -> Vec<Block> {
        self.flush();
        if let Some(code) = self.code.take() {
            self.push_block(Block::Code(code));
        }
        while self.stack.len() > 1 {
            self.close();
        }
        match self.stack.pop() {
            Some(Container::Root(blocks)) => blocks,
            _ => Vec::new(),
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

/// The layout model of Markdown `text`.
pub fn parse(text: &str) -> Vec<Block> {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut builder = Builder { stack: vec![Container::Root(Vec::new())], ..Builder::default() };
    for event in Parser::new_ext(text, options) {
        builder.event(event);
    }
    builder.finish()
}

/// Lays out `blocks` in the width `ui` has.
pub fn show(ui: &mut egui::Ui, blocks: &[Block]) {
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 {
            ui.add_space(4.0);
        }
        show_block(ui, block);
    }
}

fn show_block(ui: &mut egui::Ui, block: &Block) {
    let t = crate::theme::Tokens::get();
    match block {
        Block::Heading { level, spans } => {
            let size = match level {
                1 => 18.0,
                2 => 16.0,
                _ => 14.0,
            };
            spans_ui(ui, spans, Some(size));
        }
        Block::Paragraph(spans) => spans_ui(ui, spans, None),
        Block::List { start, items } => {
            for (i, item) in items.iter().enumerate() {
                let marker = match start {
                    Some(first) => format!("{}.", first.saturating_add(i as u64)),
                    None => "•".to_owned(),
                };
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(marker);
                    ui.vertical(|ui| show(ui, item));
                });
            }
        }
        Block::Quote(blocks) => {
            let response = ui.horizontal_top(|ui| {
                ui.add_space(10.0);
                ui.vertical(|ui| show(ui, blocks));
            });
            let rect = response.response.rect;
            ui.painter().vline(rect.left() + 3.0, rect.y_range(), Stroke::new(2.0, t.border));
        }
        Block::Code(code) => {
            egui::Frame::NONE.fill(t.field).corner_radius(3.0).inner_margin(6.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(RichText::new(code).monospace().color(t.text)).wrap());
            });
        }
        Block::Table { head, rows } => table(ui, head, rows),
        Block::Rule => {
            ui.separator();
        }
    }
}

/// Opened by a click: web and mail addresses only, never a local file or program.
fn safe_link(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    ["https://", "http://", "mailto:"].iter().any(|scheme| lower.starts_with(scheme))
}

fn rich(span: &Span, size: Option<f32>) -> RichText {
    let mut text = RichText::new(&span.text);
    if let Some(size) = size {
        text = text.size(size).strong();
    }
    if span.code {
        text = text.code();
    }
    if span.strong {
        text = text.strong();
    }
    if span.emphasis {
        text = text.italics();
    }
    if span.strike {
        text = text.strikethrough();
    }
    if span.link.is_some() {
        text = text.color(crate::theme::Tokens::get().accent).underline();
    }
    text
}

/// One paragraph's runs, wrapped to the width: one label, unless it holds links to click.
fn spans_ui(ui: &mut egui::Ui, spans: &[Span], size: Option<f32>) {
    let app = |span: &Span| span.link.as_deref().and_then(UbotApp::from_link);
    if spans.iter().any(|span| span.link.as_deref().is_some_and(safe_link) || app(span).is_some()) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for span in spans {
                // A link to PI Sàn or PI Kết cấu is a button that starts the installed app, else opens its web page.
                if let Some(app) = app(span) {
                    // Not installed: the button says so, never a launch that does not happen.
                    let (text, hover) =
                        if app.is_installed() { (span.text.as_str(), app.hover()) } else { (app.missing_label(), app.missing_hover()) };
                    if ui.add(egui::Button::new(RichText::new(text).strong())).on_hover_text(hover).clicked() {
                        let launch: crate::ubotapps::Launch = ui.data(|d| d.get_temp(crate::ubotapps::Launch::id())).unwrap_or_default();
                        app.open(ui.ctx(), &launch);
                    }
                    continue;
                }
                match span.link.as_deref().filter(|url| safe_link(url)) {
                    Some(url) => {
                        ui.hyperlink_to(rich(span, size), url);
                    }
                    None => {
                        ui.add(egui::Label::new(rich(span, size)).wrap());
                    }
                }
            }
        });
        return;
    }
    let mut job = LayoutJob::default();
    // Centred, so inline code (a shorter font) sits on the line, not above it.
    for span in spans {
        rich(span, size).append_to(&mut job, ui.style(), FontSelection::Default, Align::Center);
    }
    ui.add(egui::Label::new(job).wrap());
}

fn table(ui: &mut egui::Ui, head: &[Vec<Span>], rows: &[Vec<Vec<Span>>]) {
    let t = crate::theme::Tokens::get();
    let columns = rows.iter().map(Vec::len).chain([head.len()]).max().unwrap_or(0).max(1);
    let gap = 6.0;
    let width = ui.available_width();
    let column = (width - gap * (columns - 1) as f32) / columns as f32;
    if column < MIN_COLUMN {
        // Too narrow for a grid: each row is a record of "heading: value" lines.
        for row in rows {
            egui::Frame::NONE.stroke(Stroke::new(1.0, t.border)).corner_radius(3.0).inner_margin(4.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                for (i, cell) in row.iter().enumerate() {
                    let mut line = head.get(i).cloned().unwrap_or_default();
                    if !line.is_empty() {
                        line.iter_mut().for_each(|span| span.strong = true);
                        line.push(Span { text: ": ".into(), ..Span::default() });
                    }
                    line.extend(cell.iter().cloned());
                    spans_ui(ui, &line, None);
                }
            });
        }
        return;
    }
    let lines = std::iter::once((true, head)).filter(|(_, row)| !row.is_empty()).chain(rows.iter().map(|row| (false, row.as_slice())));
    for (is_head, row) in lines {
        let response = ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for c in 0..columns {
                let cell: Vec<Span> = row.get(c).cloned().unwrap_or_default();
                let cell = if is_head { cell.into_iter().map(|span| Span { strong: true, ..span }).collect() } else { cell };
                ui.allocate_ui_with_layout(vec2(column, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(column);
                    spans_ui(ui, &cell, None);
                });
            }
        });
        let rect = response.response.rect;
        ui.painter().hline(rect.x_range(), rect.bottom() + 1.0, Stroke::new(1.0, t.border));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> Span {
        Span { text: text.into(), ..Span::default() }
    }

    #[test]
    fn markdown_renders_headings_lists_code_and_tables() {
        let text = "# Mặt bằng\n\
            \n\
            Đã vẽ **lưới trục** và *cột* `C1`, xem [bản vẽ](https://pi-core.example/x).\n\
            \n\
            - trục A\n\
            - trục B\n  1. nhịp 6 m\n\
            \n\
            3. bước ba\n\
            \n\
            > ghi chú\n\
            \n\
            ```\n\
            LINE 0,0 10,0\n\
            ```\n\
            \n\
            | Trục | Nhịp |\n\
            |---|---|\n\
            | A | 6 m |\n\
            \n\
            ---\n";
        let blocks = parse(text);
        assert_eq!(blocks[0], Block::Heading { level: 1, spans: vec![plain("Mặt bằng")] });
        let Block::Paragraph(spans) = &blocks[1] else { panic!("{:?}", blocks[1]) };
        assert_eq!(spans[0], plain("Đã vẽ "));
        assert_eq!(spans[1], Span { strong: true, ..plain("lưới trục") });
        assert_eq!(spans[3], Span { emphasis: true, ..plain("cột") });
        assert_eq!(spans[5], Span { code: true, ..plain("C1") });
        assert_eq!(spans[7], Span { link: Some("https://pi-core.example/x".into()), ..plain("bản vẽ") });
        let Block::List { start: None, items } = &blocks[2] else { panic!("{:?}", blocks[2]) };
        assert_eq!(items[0], vec![Block::Paragraph(vec![plain("trục A")])]);
        assert_eq!(items[1][1], Block::List { start: Some(1), items: vec![vec![Block::Paragraph(vec![plain("nhịp 6 m")])]] });
        assert_eq!(blocks[3], Block::List { start: Some(3), items: vec![vec![Block::Paragraph(vec![plain("bước ba")])]] });
        assert_eq!(blocks[4], Block::Quote(vec![Block::Paragraph(vec![plain("ghi chú")])]));
        assert_eq!(blocks[5], Block::Code("LINE 0,0 10,0".into()));
        assert_eq!(
            blocks[6],
            Block::Table { head: vec![vec![plain("Trục")], vec![plain("Nhịp")]], rows: vec![vec![vec![plain("A")], vec![plain("6 m")]]] }
        );
        assert_eq!(blocks[7], Block::Rule);
        assert_eq!(blocks.len(), 8);
    }

    #[test]
    fn deep_nesting_is_laid_out_flat() {
        let text = format!("{}deep", "> ".repeat(500));
        let blocks = parse(&text);
        let mut depth = 0;
        let mut level = &blocks;
        while let Some(Block::Quote(inner)) = level.first() {
            depth += 1;
            level = inner;
        }
        assert!(depth <= MAX_DEPTH + 1, "{depth}");
        assert_eq!(level.first(), Some(&Block::Paragraph(vec![plain("deep")])));
    }

    #[test]
    fn only_web_and_mail_links_open() {
        assert!(safe_link("https://pi-core.example/chat/1"));
        assert!(safe_link("mailto:an@example.com"));
        assert!(!safe_link("file:///C:/Windows/system32/calc.exe"));
        assert!(!safe_link("javascript:alert(1)"));
    }

    #[test]
    fn an_app_link_keeps_its_target_for_the_button() {
        let blocks = parse("Chưa có kết quả tính sàn. [Mở PI Sàn](ubot-app://ubotslab)");
        let Block::Paragraph(spans) = &blocks[0] else { panic!("{:?}", blocks[0]) };
        assert_eq!(spans[1], Span { link: Some("ubot-app://ubotslab".into()), ..plain("Mở PI Sàn") });
        assert_eq!(UbotApp::from_link("ubot-app://ubotslab"), Some(UbotApp::Slab));
        assert!(!safe_link("ubot-app://ubotslab"), "never opened as a web link");
    }
}
