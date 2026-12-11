//! `save` as an Office file: an Excel workbook (xlsx) or a Word document (docx) returned to the
//! chat like a saved drawing, never written to a path. Its content is the table the agent gives
//! (`columns`, `rows`; for a Word document also a `title` and `text` paragraphs), typically rows it
//! counted or measured with the drawing tools; without any, the drawing's block references and
//! their attributes as DATAEXTRACTION counts them.

use cadcraft_engine::cmd::clipboard::docx_write;
use cadcraft_engine::cmd::clipboard::xlsx_write::{self, Out};
use cadcraft_engine::cmd::file::base64_encode;
use cadcraft_mcp::Backend;
use cadcraft_ui_egui::CadApp;
use serde_json::{Value, json};

use super::{AppBackend, Reply, SavedFile, bad_request, error_result, files, text_result};

pub(super) const FORMATS: &[&str] = &["xlsx", "docx"];
/// What only an Office file takes.
const FIELDS: [&str; 4] = ["title", "text", "columns", "rows"];
const MAX_ROWS: usize = 10_000;
const MAX_COLUMNS: usize = 200;
const MAX_PARAGRAPHS: usize = 500;
const MAX_TITLE: usize = 200;
/// A Word document's title when it holds the extracted blocks.
const BLOCKS_TITLE: &str = "Thống kê khối và thuộc tính";
const NO_BLOCKS: &str = "The drawing has no block references to extract. Count or measure what the user asked for with the drawing tools, then pass the result as columns and rows.";

/// What the file holds.
struct Content {
    title: String,
    text: Vec<String>,
    columns: Vec<String>,
    rows: Vec<Vec<Out>>,
    /// From DATAEXTRACTION, not from the agent.
    blocks: bool,
}

fn given(args: &Value, key: &str) -> bool {
    !matches!(args.get(key), None | Some(Value::Null))
}

/// Whether `args` carry content only an Office format takes.
pub(super) fn has_content(args: &Value) -> bool {
    FIELDS.iter().any(|key| given(args, key))
}

/// A cell of the agent's or the extraction's rows.
fn cell(value: &Value) -> Result<Out, String> {
    match value {
        Value::Number(n) => n.as_f64().filter(|v| v.is_finite()).map(Out::Num).ok_or_else(|| "A number in `rows` is out of range.".to_owned()),
        Value::String(text) => Ok(Out::Text(text.clone())),
        Value::Bool(yes) => Ok(Out::Text(if *yes { "Có" } else { "Không" }.to_owned())),
        Value::Null => Ok(Out::Text(String::new())),
        _ => Err("Each cell in `rows` must be a number, text, true/false or null.".to_owned()),
    }
}

fn columns_of(value: Option<&Value>) -> Result<Vec<String>, String> {
    let Some(value) = value.filter(|value| !value.is_null()) else { return Ok(Vec::new()) };
    let names = value.as_array().ok_or("`columns` must be a list of column names.")?;
    if names.len() > MAX_COLUMNS {
        return Err(format!("At most {MAX_COLUMNS} columns."));
    }
    names
        .iter()
        .map(|name| match name {
            Value::String(name) => Ok(name.clone()),
            Value::Number(n) => Ok(n.to_string()),
            _ => Err("`columns` must be a list of column names.".to_owned()),
        })
        .collect()
}

fn rows_of(value: Option<&Value>) -> Result<Vec<Vec<Out>>, String> {
    let Some(value) = value.filter(|value| !value.is_null()) else { return Ok(Vec::new()) };
    let rows = value.as_array().ok_or("`rows` must be a list of rows, each a list of cells.")?;
    if rows.len() > MAX_ROWS {
        return Err(format!("At most {MAX_ROWS} rows; split the table."));
    }
    rows.iter()
        .map(|row| {
            let cells = row.as_array().ok_or("`rows` must be a list of rows, each a list of cells.")?;
            if cells.len() > MAX_COLUMNS {
                return Err(format!("At most {MAX_COLUMNS} cells in a row."));
            }
            cells.iter().map(cell).collect()
        })
        .collect()
}

fn text_of(value: Option<&Value>) -> Result<Vec<String>, String> {
    let paragraphs = match value {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(text)) => text.split("\n\n").map(str::to_owned).collect(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned).ok_or("`text` must be text or a list of paragraphs."))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err("`text` must be text or a list of paragraphs.".to_owned()),
    };
    if paragraphs.len() > MAX_PARAGRAPHS {
        return Err(format!("At most {MAX_PARAGRAPHS} paragraphs."));
    }
    Ok(paragraphs)
}

/// The content the agent gave, or `None` when it gave none.
fn given_content(format: &str, args: &Value) -> Result<Option<Content>, String> {
    if !has_content(args) {
        return Ok(None);
    }
    let title = match args.get("title") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(title)) if title.chars().count() <= MAX_TITLE => title.trim().to_owned(),
        Some(_) => return Err(format!("`title` must be text of at most {MAX_TITLE} characters.")),
    };
    let (text, columns, rows) = (text_of(args.get("text"))?, columns_of(args.get("columns"))?, rows_of(args.get("rows"))?);
    if format == "xlsx" {
        if !text.is_empty() {
            return Err("`text` is for docx; in a workbook put notes in rows.".to_owned());
        }
        if columns.is_empty() && rows.is_empty() {
            return Err("A workbook needs `columns` and `rows`.".to_owned());
        }
    }
    Ok(Some(Content { title, text, columns, rows, blocks: false }))
}

/// The drawing's block references and attributes, counted.
fn extracted(app: &mut CadApp, ctx: &egui::Context) -> Result<Content, Reply> {
    let command = json!({"command": "dataextraction", "params": {}});
    let value = cadcraft_engine::lisp::trust::with_mcp_input(|| AppBackend { app, ctx, render: None }.call("engine.execute", command))
        .map_err(|message| Reply::Done { result: error_result(&message), file: None })?;
    let columns = columns_of(value.get("columns")).map_err(|message| Reply::Done { result: error_result(&message), file: None })?;
    let rows = rows_of(value.get("rows")).map_err(|message| Reply::Done { result: error_result(&message), file: None })?;
    if rows.is_empty() {
        return Err(Reply::Done { result: error_result(NO_BLOCKS), file: None });
    }
    Ok(Content { title: String::new(), text: Vec::new(), columns, rows, blocks: true })
}

/// `save` as `format` (one of [`FORMATS`]) under the file stem `stem`; `inline`: the request wants
/// the bytes in the reply, whatever their size.
pub(super) fn save(app: &mut CadApp, ctx: &egui::Context, format: &str, args: &Value, stem: &str, inline: bool) -> Reply {
    let content = match given_content(format, args) {
        Ok(Some(content)) => content,
        Ok(None) => match extracted(app, ctx) {
            Ok(content) => content,
            Err(reply) => return reply,
        },
        Err(message) => return bad_request(message),
    };
    let bytes = if format == "xlsx" {
        let sheet = if content.blocks {
            "Data Extraction"
        } else if content.title.is_empty() {
            stem
        } else {
            content.title.as_str()
        };
        xlsx_write::workbook(sheet, &content.columns, &content.rows)
    } else {
        let title = if content.blocks { BLOCKS_TITLE } else { content.title.as_str() };
        docx_write::document(title, &content.text, &content.columns, &content.rows)
    };
    if let Some(refusal) =
        files::route_refusal(files::save_route(format, bytes.len() as u64, inline), "The file would be larger than 50 MiB; split the table.")
    {
        return bad_request(refusal);
    }
    let name = format!("{stem}.{format}");
    let value = json!({
        "name": name,
        "bytes": bytes.len(),
        "columns": content.columns.len(),
        "rows": content.rows.len(),
        "content": if content.blocks { "the drawing's block references and attributes" } else { "the given content" },
    });
    Reply::Done { result: text_result(&value), file: Some(SavedFile::inline(name, base64_encode(&bytes))) }
}
