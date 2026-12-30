use crate::cell::*;
use anyhow::{ensure, Context, Result};
use roxmltree::Document;
use std::{
    collections::{BTreeMap, HashMap},
    io::{Cursor, Read},
};
use zip::ZipArchive;

pub type Archive<'a> = ZipArchive<Cursor<&'a [u8]>>;
pub fn xml(z: &mut Archive, name: &str) -> Result<String> {
    let mut f = z.by_name(name).with_context(|| format!("Missing {name}"))?;
    ensure!(f.size() <= 128 * 1024 * 1024, "{name} too large");
    let mut s = String::new();
    (&mut f)
        .take(128 * 1024 * 1024 + 1)
        .read_to_string(&mut s)?;
    ensure!(s.len() <= 128 * 1024 * 1024, "XML too large");
    Ok(s)
}
#[derive(Default)]
pub struct Sheet {
    pub name: String,
    pub path: String,
    pub cells: BTreeMap<Pos, Value>,
    pub formats: HashMap<Pos, Format>,
    pub cache: HashMap<Pos, Value>,
    pub merges: Vec<(Pos, Pos)>,
    pub locked: Vec<(Pos, Pos)>,
    pub protected: bool,
    pub changes: BTreeMap<Pos, Value>,
}
impl Sheet {
    pub fn value(&self, p: Pos) -> &Value {
        self.changes
            .get(&p)
            .or(self.cells.get(&p))
            .unwrap_or(&Value::Blank)
    }
    pub fn format(&self, p: Pos) -> Format {
        self.formats.get(&p).copied().unwrap_or_default()
    }
    pub fn display(&self, p: Pos, mac: bool, dirty: bool) -> String {
        let val = self.value(p);
        if matches!(val, Value::Formula(_)) && !self.changes.contains_key(&p) {
            if let Some(v) = self.cache.get(&p) {
                let text = self.format(p).display(v, mac);
                return if dirty
                    || self.protected
                    || self.locked.iter().any(|area| contains(*area, p))
                {
                    format!("~{text}")
                } else {
                    text
                };
            }
        }
        self.format(p).display(val, mac)
    }
    pub fn edit(&mut self, p: Pos, v: Value) {
        if self.cells.get(&p).unwrap_or(&Value::Blank) == &v {
            self.changes.remove(&p);
        } else {
            self.changes.insert(p, v);
        }
    }
    pub fn check(&self, p: Pos) -> Result<()> {
        ensure!(!self.protected, "Protected worksheet");
        ensure!(
            !self.locked.iter().any(|r| contains(*r, p)),
            "Unsupported formula or metadata region"
        );
        ensure!(
            !self.merges.iter().any(|r| r.0 != p && contains(*r, p)),
            "Edit the merged cell at its top left"
        );
        Ok(())
    }
    fn read(&mut self, source: &str, strings: &[String], styles: &[Format]) -> Result<()> {
        let doc = Document::parse(source)?;
        let root = doc.root_element();
        ensure!(root.has_tag_name("worksheet"), "Unsupported worksheet");
        self.protected = child(root, "sheetProtection").is_some();
        if let Some(ms) = child(root, "mergeCells") {
            for m in ms.children().filter(|n| n.has_tag_name("mergeCell")) {
                self.merges
                    .push(rect(m.attribute("ref").context("Missing merged range")?)?);
            }
        }
        let data = child(root, "sheetData").context("Missing sheetData")?;
        let mut row = 0;
        for r in data.children().filter(|n| n.has_tag_name("row")) {
            let next = r.attribute("r").context("Missing row index")?.parse()?;
            ensure!(next > row && next <= LIMIT.0, "Out-of-order row");
            row = next;
            let mut col = 0;
            for c in r.children().filter(|n| n.has_tag_name("c")) {
                let p = pos(c.attribute("r").context("Missing cell address")?)?;
                ensure!(p.0 == row && p.1 > col, "Out-of-order cell");
                col = p.1;
                if let Some(id) = c.attribute("s") {
                    self.formats.insert(
                        p,
                        *styles
                            .get(id.parse::<usize>()?)
                            .context("Invalid style index")?,
                    );
                }
                if c.attribute("cm").is_some()
                    || c.attribute("vm").is_some()
                    || child(c, "extLst").is_some()
                {
                    self.locked.push((p, p));
                }
                let mut v = Value::parse(c, strings)?;
                if let Some(f) = child(c, "f") {
                    if f.attribute("t").unwrap_or("normal") != "normal"
                        || f.attribute("ref").is_some()
                    {
                        self.locked.push((p, p));
                        if let Some(area) = f.attribute("ref") {
                            self.locked.push(rect(area)?)
                        }
                    }
                    if v != Value::Blank {
                        self.cache.insert(p, v);
                    }
                    v = Value::Formula(f.text().unwrap_or_default().into());
                }
                if v != Value::Blank {
                    self.cells.insert(p, v);
                }
            }
        }
        Ok(())
    }
}
pub struct Book {
    pub sheets: Vec<Sheet>,
    pub mac: bool,
    pub readonly: Option<String>,
}
impl Book {
    pub fn dirty(&self) -> bool {
        self.sheets.iter().any(|s| !s.changes.is_empty())
    }
    pub fn load(bytes: &[u8]) -> Result<Self> {
        let mut z =
            ZipArchive::new(Cursor::new(bytes)).context("Invalid or encrypted XLSX archive")?;
        let mut readonly = None;
        let mut total = 0u64;
        for i in 0..z.len() {
            let f = z.by_index_raw(i)?;
            total = total.saturating_add(f.size());
            ensure!(
                total <= 512 * 1024 * 1024,
                "Workbook exceeds 512 MiB expanded size"
            );
            let n = f.name().to_ascii_lowercase();
            if n.contains("_xmlsignatures/")
                || n.contains("vbaproject")
                || n.contains("revisions/")
                || n.contains("macrosheets/")
            {
                readonly = Some("Signed, macro-enabled or revision-tracked workbook".into());
            }
        }
        let types = xml(&mut z, "[Content_Types].xml")?;
        ensure!(
            types.contains("spreadsheetml.sheet.main+xml"),
            "Only ordinary .xlsx workbooks are supported"
        );
        let wb = xml(&mut z, "xl/workbook.xml")?;
        let doc = Document::parse(&wb)?;
        let root = doc.root_element();
        if child(root, "workbookProtection").is_some_and(|n| n.attributes().len() > 0) {
            readonly = Some("Protected workbook".into());
        }
        let mac = matches!(
            child(root, "workbookPr").and_then(|n| n.attribute("date1904")),
            Some("1" | "true")
        );
        let rels = xml(&mut z, "xl/_rels/workbook.xml.rels")?;
        let rels = Document::parse(&rels)?;
        let mut paths = HashMap::new();
        let mut styles = vec![Format::General];
        let mut strings = vec![];
        for rel in rels.root_element().children().filter(|n| n.is_element()) {
            let target = rel
                .attribute("Target")
                .context("Missing relationship target")?;
            let path = if let Some(stripped) = target.strip_prefix('/') {
                stripped.into()
            } else {
                format!("xl/{target}")
            };
            match rel
                .attribute("Type")
                .unwrap_or("")
                .rsplit('/')
                .next()
                .unwrap()
            {
                "worksheet" => {
                    paths.insert(
                        rel.attribute("Id").context("Missing relationship ID")?,
                        path,
                    );
                }
                "styles" => {
                    styles = Format::read(Document::parse(&xml(&mut z, &path)?)?.root_element())?
                }
                "sharedStrings" => {
                    strings = Document::parse(&xml(&mut z, &path)?)?
                        .root_element()
                        .children()
                        .filter(|n| n.has_tag_name("si"))
                        .map(rich)
                        .collect()
                }
                "calcChain" => ensure!(
                    path == "xl/calcChain.xml",
                    "Unsupported calculation chain location"
                ),
                _ => (),
            }
        }
        let mut sheets = vec![];
        for n in child(root, "sheets")
            .context("Missing sheets")?
            .children()
            .filter(|n| n.has_tag_name("sheet"))
        {
            let id = n
                .attributes()
                .find(|a| a.name() == "id")
                .context("Missing worksheet ID")?
                .value();
            let Some(path) = paths.get(id) else { continue };
            let mut s = Sheet {
                name: n.attribute("name").context("Missing sheet name")?.into(),
                path: path.clone(),
                ..Sheet::default()
            };
            s.read(&xml(&mut z, path)?, &strings, &styles)
                .with_context(|| format!("Reading {}", s.name))?;
            sheets.push(s);
        }
        ensure!(!sheets.is_empty(), "No worksheets found");
        Ok(Self {
            sheets,
            mac,
            readonly,
        })
    }
}
