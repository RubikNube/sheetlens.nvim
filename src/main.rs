mod cell;
mod workbook;
mod writer;
use anyhow::{bail, ensure, Context, Result};
use cell::{address, pos, Pos, Value, LIMIT};
use serde::Deserialize;
use serde_json::{json, Value as Json};
use std::{
    fs,
    io::{self, BufRead, Write},
    path::PathBuf,
};
use workbook::Book;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Request {
    op: String,
    path: PathBuf,
    sheet: usize,
    addr: String,
    rows: u32,
    cols: u32,
    text: String,
    backup: Option<bool>,
}
struct Edit {
    sheet: usize,
    p: Pos,
    before: Value,
    after: Value,
}
struct Session {
    path: PathBuf,
    bytes: Vec<u8>,
    book: Book,
    clipboard: Option<Value>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
}
impl Session {
    fn open(path: PathBuf) -> Result<Self> {
        ensure!(
            path.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("xlsx")),
            "Expected a .xlsx file"
        );
        ensure!(
            fs::metadata(&path)?.len() <= 256 * 1024 * 1024,
            "Workbook exceeds 256 MiB"
        );
        let bytes = fs::read(&path)?;
        let book = Book::load(&bytes)?;
        Ok(Self {
            path,
            bytes,
            book,
            clipboard: None,
            undo: vec![],
            redo: vec![],
        })
    }
    fn request(&mut self, q: Request) -> Result<Json> {
        let b = &mut self.book;
        let mac = b.mac;
        let dirty = b.dirty();
        let s = b.sheets.get(q.sheet).context("Unknown worksheet")?;
        match q.op.as_str() {
            "open" | "list_sheets" => {
                return Ok(
                    json!({"sheets":b.sheets.iter().map(|s|&s.name).collect::<Vec<_>>(),"readonly":b.readonly}),
                )
            }
            "save" => {
                if dirty {
                    let (bytes, book) =
                        writer::save(&self.path, &self.bytes, b, q.backup.unwrap_or(true))?;
                    self.bytes = bytes;
                    *b = book;
                }
                return Ok(json!({"dirty":false}));
            }
            "undo" | "redo" => {
                let undo = q.op == "undo";
                let (from, to) = if undo {
                    (&mut self.undo, &mut self.redo)
                } else {
                    (&mut self.redo, &mut self.undo)
                };
                let e = from.pop().context("No more changes")?;
                b.sheets[e.sheet].edit(
                    e.p,
                    if undo {
                        e.before.clone()
                    } else {
                        e.after.clone()
                    },
                );
                let result = json!({"sheet":e.sheet,"pos":e.p,"dirty":b.dirty()});
                to.push(e);
                return Ok(result);
            }
            _ => (),
        }
        let p = pos(&q.addr)?;
        match q.op.as_str() {
            "copy" => {
                ensure!(
                    !s.locked.iter().any(|area| cell::contains(*area, p)),
                    "Unsupported cell"
                );
                self.clipboard = Some(s.value(p).clone());
                Ok(json!({}))
            }
            "get_cell" => {
                let v = s.value(p);
                let raw = v.raw();
                let input = if matches!(v, Value::Text(_))
                    && Value::input(&raw, s.format(p), mac).as_ref().ok() != Some(v)
                {
                    format!("'{raw}")
                } else {
                    raw.clone()
                };
                Ok(
                    json!({"raw":raw,"input":input,"display":s.display(p,mac,dirty),"locked":s.check(p).err().map(|e|e.to_string()).or(b.readonly.clone())}),
                )
            }
            "get_range" => {
                ensure!(
                    q.rows > 0 && q.cols > 0 && q.rows.saturating_mul(q.cols) <= 100000,
                    "Invalid viewport"
                );
                let end = (LIMIT.0.min(p.0 + q.rows - 1), LIMIT.1.min(p.1 + q.cols - 1));
                let mut cells = vec![];
                for r in p.0..=end.0 {
                    for (&at, _) in s
                        .cells
                        .range((r, p.1)..=(r, end.1))
                        .filter(|(k, _)| !s.changes.contains_key(k))
                        .chain(s.changes.range((r, p.1)..=(r, end.1)))
                    {
                        cells.push(json!([
                            at.0,
                            at.1,
                            s.display(at, mac, dirty),
                            matches!(s.value(at), Value::Number(_) | Value::Formula(_))
                        ]));
                    }
                }
                let merges: Vec<_> = s
                    .merges
                    .iter()
                    .filter(|(a, z)| a.0 <= end.0 && a.1 <= end.1 && z.0 >= p.0 && z.1 >= p.1)
                    .collect();
                Ok(json!({"cells":cells,"dirty":dirty,"merges":merges,"protected":s.protected}))
            }
            "search" | "first" | "last" | "left" | "right" => {
                let query = q.text.to_lowercase();
                let mut best = None;
                let mut key = (true, LIMIT);
                for (&at, v) in s
                    .cells
                    .iter()
                    .filter(|(k, _)| !s.changes.contains_key(k))
                    .chain(s.changes.iter())
                {
                    if v == &Value::Blank {
                        continue;
                    }
                    let rank = match q.op.as_str() {
                        "search"
                            if v.raw().to_lowercase().contains(&query)
                                || s.display(at, mac, dirty).to_lowercase().contains(&query) =>
                        {
                            (at <= p, at)
                        }
                        "first" => (false, at),
                        "last" => (false, (LIMIT.0 - at.0, at.1)),
                        "left" if at.0 == p.0 => (false, at),
                        "right" if at.0 == p.0 => (false, (0, LIMIT.1 - at.1)),
                        _ => continue,
                    };
                    if best.is_none() || rank < key {
                        key = rank;
                        best = Some(at);
                    }
                }
                let at = best.context("No matching cell")?;
                Ok(json!({"pos":at,"addr":address(at)}))
            }
            "set_cell" | "clear_cell" | "paste" => {
                if let Some(reason) = &b.readonly {
                    bail!("{reason}")
                }
                s.check(p)?;
                let before = s.value(p).clone();
                let after = match q.op.as_str() {
                    "clear_cell" => Value::Blank,
                    "paste" => {
                        // The clipboard stores a typed snapshot from the original yank.
                        self.clipboard.clone().context("Yank a cell first")?
                    }
                    _ => Value::input(&q.text, s.format(p), mac)?,
                };
                if before != after {
                    self.redo.clear();
                    self.undo.push(Edit {
                        sheet: q.sheet,
                        p,
                        before,
                        after: after.clone(),
                    });
                    b.sheets[q.sheet].edit(p, after);
                }
                Ok(json!({"dirty":b.dirty()}))
            }
            _ => bail!("Unknown operation {}", q.op),
        }
    }
}
fn run(session: &mut Option<Session>, input: Json) -> Result<Json> {
    let q: Request = serde_json::from_value(input)?;
    if q.op == "open" {
        *session = Some(Session::open(q.path.clone())?);
    }
    session
        .as_mut()
        .context("Open a workbook first")?
        .request(q)
}
fn main() -> Result<()> {
    let mut session = None;
    let mut stdout = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let input: Json = serde_json::from_str(&line?).unwrap_or(Json::Null);
        let id = input["id"].clone();
        if input["op"] == "close" {
            break;
        }
        let response = match run(&mut session, input) {
            Ok(result) => json!({"id":id,"result":result}),
            Err(e) => json!({"id":id,"error":format!("{e:#}")}),
        };
        writeln!(stdout, "{response}")?;
        stdout.flush()?;
    }
    Ok(())
}
