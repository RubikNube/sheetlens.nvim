use crate::{cell::*, workbook::*};
use anyhow::{ensure, Context, Result};
use roxmltree::{Document, Node};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Write},
    ops::Range,
    path::Path,
};
use tempfile::NamedTempFile;
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

// Offsets refer to the unmodified XML. Equal-position insertions stay in cell order.
type Patch = (Range<usize>, String);
fn apply(source: &str, mut patches: Vec<Patch>) -> Result<String> {
    patches.sort_by_key(|(r, _)| (r.start, r.end));
    let mut out = String::new();
    let mut last = 0;
    for (r, text) in patches {
        ensure!(r.start >= last, "Overlapping XML changes");
        out.push_str(&source[last..r.start]);
        out.push_str(&text);
        last = r.end;
    }
    out.push_str(&source[last..]);
    Ok(out)
}
fn escape(t: &str) -> String {
    t.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\r', "&#13;")
}
fn cell(p: Pos, v: &Value, old: Option<Node>) -> Result<String> {
    let mut start = format!("<c r=\"{}\"", address(p));
    if let Some(c) = old {
        for a in c.attributes() {
            ensure!(
                a.namespace().is_none(),
                "Cannot safely replace namespaced cell attributes"
            );
            if !matches!(a.name(), "r" | "t") {
                start.push_str(&format!(
                    " {}=\"{}\"",
                    a.name(),
                    escape(a.value()).replace('"', "&quot;")
                ));
            }
        }
        ensure!(
            c.children()
                .filter(|n| n.is_element())
                .all(|n| matches!(n.tag_name().name(), "f" | "v" | "is")),
            "Unsupported cell metadata"
        );
    }
    let text = escape(&v.raw());
    Ok(match v {
        Value::Blank => format!("{start}/>"),
        Value::Text(_) => {
            format!("{start} t=\"inlineStr\"><is><t xml:space=\"preserve\">{text}</t></is></c>")
        }
        Value::Bool(b) => format!("{start} t=\"b\"><v>{}</v></c>", u8::from(*b)),
        Value::Formula(f) => format!("{start}><f>{}</f></c>", escape(f)),
        Value::Number(_) => format!("{start}><v>{text}</v></c>"),
        Value::Iso(_) => format!("{start} t=\"d\"><v>{text}</v></c>"),
        Value::Error(_) => format!("{start} t=\"e\"><v>{text}</v></c>"),
    })
}
fn append(src: &str, node: Node, body: String) -> Result<Patch> {
    let r = node.range();
    let tag = node.tag_name().name();
    if src[r.clone()].ends_with("/>") {
        Ok((r.end - 2..r.end, format!(">{body}</{tag}>")))
    } else {
        let end = r.start + src[r.clone()].rfind("</").context("Missing closing tag")?;
        Ok((end..end, body))
    }
}
fn worksheet(src: &str, s: &Sheet) -> Result<String> {
    let doc = Document::parse(src)?;
    let root = doc.root_element();
    let data = child(root, "sheetData").context("Missing sheetData")?;
    ensure!(
        data.default_namespace() == data.tag_name().namespace()
            && src[data.range()].starts_with("<sheetData"),
        "Cannot edit prefixed sheet XML"
    );
    let mut patches = vec![];
    let mut pending: BTreeMap<u32, Vec<_>> = BTreeMap::new();
    for (&p, v) in &s.changes {
        pending.entry(p.0).or_default().push((p, v));
    }
    let rows: BTreeMap<u32, _> = data
        .children()
        .filter(|n| n.has_tag_name("row"))
        .map(|r| Ok((r.attribute("r").context("Missing row")?.parse()?, r)))
        .collect::<Result<_>>()?;
    for (&row, &r) in &rows {
        let mut edits = pending
            .remove(&row)
            .unwrap_or_default()
            .into_iter()
            .peekable();
        for c in r.children().filter(|n| n.has_tag_name("c")) {
            let p = pos(c.attribute("r").context("Missing cell")?)?;
            while edits.peek().is_some_and(|(q, _)| *q < p) {
                let (q, v) = edits.next().unwrap();
                let i = c.range().start;
                patches.push((i..i, cell(q, v, None)?));
            }
            if edits.peek().is_some_and(|(q, _)| *q == p) {
                let (_, v) = edits.next().unwrap();
                patches.push((c.range(), cell(p, v, Some(c))?));
            } else if child(c, "f").is_some() && !s.locked.iter().any(|area| contains(*area, p)) {
                // Cached results can depend on cells from any sheet.
                if let Some(v) = child(c, "v") {
                    patches.push((v.range(), String::new()));
                }
                if let Some(t) = c.attribute_node("t") {
                    patches.push((t.range(), String::new()));
                }
            }
        }
        let mut tail = String::new();
        for (p, v) in edits {
            tail.push_str(&cell(p, v, None)?);
        }
        if !tail.is_empty() {
            if let Some(ext) = child(r, "extLst") {
                let i = ext.range().start;
                patches.push((i..i, tail));
            } else {
                patches.push(append(src, r, tail)?);
            }
        }
        if s.changes.range((row, 0)..=(row, LIMIT.1)).next().is_some() {
            if let Some(a) = r.attribute_node("spans") {
                patches.push((a.range(), String::new()));
            }
        }
    }
    let mut tail = String::new();
    for (row, edits) in pending {
        let mut text = format!("<row r=\"{row}\">");
        for (p, v) in edits {
            text.push_str(&cell(p, v, None)?);
        }
        text.push_str("</row>");
        if let Some((_, r)) = rows.range(row..).next() {
            let i = r.range().start;
            patches.push((i..i, text));
        } else {
            tail.push_str(&text);
        }
    }
    if !tail.is_empty() {
        patches.push(append(src, data, tail)?);
    }
    if let Some(a) = child(root, "dimension").and_then(|d| d.attribute_node("ref")) {
        let (mut lo, mut hi) = rect(a.value())?;
        for &(r, c) in s.changes.keys() {
            lo = (lo.0.min(r), lo.1.min(c));
            hi = (hi.0.max(r), hi.1.max(c));
        }
        patches.push((a.range_value(), format!("{}:{}", address(lo), address(hi))));
    }
    apply(src, patches)
}
fn recalc(src: &str) -> Result<String> {
    let doc = Document::parse(src)?;
    let root = doc.root_element();
    let mut patches = vec![];
    if let Some(n) = child(root, "calcPr") {
        for key in ["fullCalcOnLoad", "forceFullCalc"] {
            if let Some(a) = n.attribute_node(key) {
                patches.push((a.range_value(), "1".into()));
            } else {
                let i = n.range().start
                    + src[n.range()]
                        .find([' ', '\t', '\n', '\r', '/', '>'])
                        .context("Invalid calcPr")?;
                patches.push((i..i, format!(" {key}=\"1\"")));
            }
        }
    } else {
        ensure!(
            root.default_namespace() == root.tag_name().namespace(),
            "Unsupported workbook namespace"
        );
        let before = root.children().find(|n| {
            matches!(
                n.tag_name().name(),
                "oleSize"
                    | "customWorkbookViews"
                    | "pivotCaches"
                    | "smartTagPr"
                    | "smartTagTypes"
                    | "webPublishing"
                    | "fileRecoveryPr"
                    | "webPublishObjects"
                    | "extLst"
            )
        });
        let text = "<calcPr fullCalcOnLoad=\"1\" forceFullCalc=\"1\"/>".to_string();
        patches.push(if let Some(n) = before {
            let i = n.range().start;
            (i..i, text)
        } else {
            append(src, root, text)?
        });
    }
    apply(src, patches)
}
fn remove_chain(src: &str) -> Result<String> {
    let doc = Document::parse(src)?;
    apply(
        src,
        doc.root_element()
            .children()
            .filter(|n| {
                n.attribute("PartName") == Some("/xl/calcChain.xml")
                    || n.attribute("Type")
                        .is_some_and(|s| s.ends_with("/calcChain"))
            })
            .map(|n| (n.range(), String::new()))
            .collect(),
    )
}
fn encode(book: &Book, bytes: &[u8], file: &mut NamedTempFile) -> Result<()> {
    let mut z = ZipArchive::new(Cursor::new(bytes))?;
    let mut out = ZipWriter::new(file.as_file_mut());
    for i in 0..z.len() {
        let name = z.by_index_raw(i)?.name().to_owned();
        let replacement = match name.as_str() {
            "xl/calcChain.xml" => continue,
            "xl/workbook.xml" => Some(recalc(&xml(&mut z, &name)?)?),
            "[Content_Types].xml" | "xl/_rels/workbook.xml.rels" => {
                Some(remove_chain(&xml(&mut z, &name)?)?)
            }
            _ => {
                if let Some(s) = book.sheets.iter().find(|s| {
                    s.path == name
                        && (!s.changes.is_empty() || (!s.protected && !s.cache.is_empty()))
                }) {
                    Some(worksheet(&xml(&mut z, &name)?, s)?)
                } else {
                    None
                }
            }
        };
        if let Some(text) = replacement {
            out.start_file(name, SimpleFileOptions::default())?;
            out.write_all(text.as_bytes())?;
        } else {
            out.raw_copy_file(z.by_index(i)?)?;
        }
    }
    out.finish()?;
    Ok(())
}
pub fn save(path: &Path, bytes: &[u8], book: &Book, make_backup: bool) -> Result<(Vec<u8>, Book)> {
    ensure!(book.readonly.is_none(), "Read-only workbook");
    let check = || -> Result<()> {
        ensure!(
            fs::symlink_metadata(path)?.is_file() && fs::read(path)? == bytes,
            "Workbook changed externally. Save refused"
        );
        Ok(())
    };
    check()?;
    let parent = path.parent().context("No parent directory")?;
    let permissions = fs::metadata(path)?.permissions();
    ensure!(!permissions.readonly(), "File is read-only");
    let mut temp = NamedTempFile::new_in(parent)?;
    encode(book, bytes, &mut temp)?;
    temp.as_file().set_permissions(permissions)?;
    temp.as_file().sync_all()?;
    let new = fs::read(temp.path())?;
    let parsed = Book::load(&new)?;
    ensure!(
        parsed.sheets.len() == book.sheets.len(),
        "Worksheet count changed"
    );
    for (old, s) in book.sheets.iter().zip(&parsed.sheets) {
        ensure!(old.name == s.name, "Worksheet order changed");
        for (&p, v) in &old.changes {
            ensure!(s.value(p) == v, "Verification failed at {}", address(p));
        }
    }
    if make_backup {
        let mut backup = NamedTempFile::new_in(parent)?;
        backup.write_all(bytes)?;
        backup.as_file().sync_all()?;
        let mut bak = path.as_os_str().to_os_string();
        bak.push(".bak");
        check()?;
        backup.persist(bak)?;
    }
    check()?;
    temp.persist(path)?;
    Ok((new, parsed))
}
