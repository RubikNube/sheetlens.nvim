use anyhow::{bail, ensure, Context, Result};
use chrono::{Duration, NaiveDate};
use roxmltree::Node;
use std::collections::HashMap;

pub type Pos = (u32, u32);
pub const LIMIT: Pos = (1048576, 16384);

pub const MAX_CELLS: usize = 100_000;

pub fn validate_range(start: Pos, (rows, cols): Pos) -> Result<()> {
    ensure!(
        rows > 0 && cols > 0 && rows.saturating_mul(cols) <= MAX_CELLS as u32,
        "Select between 1 and 100,000 cells"
    );
    ensure!(
        rows <= LIMIT.0 - start.0 + 1 && cols <= LIMIT.1 - start.1 + 1,
        "Range exceeds worksheet boundaries"
    );
    Ok(())
}

pub fn pos(s: &str) -> Result<Pos> {
    let clean = s.replace('$', "").to_ascii_uppercase();
    let i = clean
        .find(|c: char| c.is_ascii_digit())
        .context("Missing row")?;
    let mut col = 0;
    for b in clean[..i].bytes() {
        ensure!(b.is_ascii_uppercase(), "Invalid column");
        col = col * 26 + u32::from(b - b'A' + 1);
        ensure!(col <= LIMIT.1, "Column outside worksheet");
    }
    let row = clean[i..].parse()?;
    ensure!(row > 0 && row <= LIMIT.0 && col > 0, "Invalid address {s}");
    Ok((row, col))
}
pub fn address((row, mut col): Pos) -> String {
    let mut s = row.to_string();
    while col > 0 {
        col -= 1;
        s.insert(0, (b'A' + (col % 26) as u8) as char);
        col /= 26;
    }
    s
}
pub fn rect(s: &str) -> Result<(Pos, Pos)> {
    let (a, b) = s.split_once(':').unwrap_or((s, s));
    Ok((pos(a)?, pos(b)?))
}
pub fn contains((a, b): (Pos, Pos), p: Pos) -> bool {
    a.0 <= p.0 && p.0 <= b.0 && a.1 <= p.1 && p.1 <= b.1
}
pub fn child<'a, 'b>(n: Node<'a, 'b>, tag: &str) -> Option<Node<'a, 'b>> {
    n.children().find(|c| c.has_tag_name(tag))
}
pub fn rich(n: Node) -> String {
    n.descendants()
        .filter(|c| c.has_tag_name("t") && !c.ancestors().any(|a| a.has_tag_name("rPh")))
        .filter_map(|c| c.text())
        .collect()
}

#[derive(Clone, Debug, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum Value {
    #[default]
    Blank,
    Text(String),
    Number(String),
    Bool(bool),
    Formula(String),
    Error(String),
    Iso(String),
}
impl Value {
    pub fn raw(&self) -> String {
        match self {
            Self::Blank => String::new(),
            Self::Text(t) | Self::Number(t) | Self::Error(t) | Self::Iso(t) => t.clone(),
            Self::Bool(b) => if *b { "TRUE" } else { "FALSE" }.into(),
            Self::Formula(f) => format!("={f}"),
        }
    }
    pub fn input(s: &str, fmt: Format, mac: bool) -> Result<Self> {
        Self::parse_input(s, fmt, mac, false)
    }
    pub fn external(s: &str, fmt: Format, mac: bool) -> Result<Self> {
        Self::parse_input(s, fmt, mac, true)
    }
    fn parse_input(s: &str, fmt: Format, mac: bool, external: bool) -> Result<Self> {
        ensure!(
            !s.chars()
                .any(|c| (c < ' ' && !matches!(c, '\n' | '\t' | '\r'))
                    || matches!(c, '\u{fffe}' | '\u{ffff}')),
            "Invalid XML character"
        );
        ensure!(s.encode_utf16().count() <= 32767, "Cell content too long");
        if s.is_empty() {
            return Ok(Self::Blank);
        }
        if external && s.starts_with(['=', '\'']) {
            return Ok(Self::Text(s.into()));
        }
        if let Some(t) = s.strip_prefix('\'') {
            return Ok(Self::Text(t.into()));
        }
        if let Some(f) = s.strip_prefix('=') {
            ensure!(
                !f.trim().is_empty() && f.encode_utf16().count() <= 8192,
                "Invalid formula length"
            );
            return Ok(Self::Formula(f.into()));
        }
        if s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("false") {
            return Ok(Self::Bool(s.eq_ignore_ascii_case("true")));
        }
        if (external || fmt == Format::Date) && s.len() == 10 {
            if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
                if fmt != Format::Date {
                    return Ok(Self::Iso(s.into()));
                }
                let mut days = (d - base(mac)).num_days();
                if !mac && days >= 60 {
                    days += 1
                }
                ensure!(days >= 0, "Date precedes workbook epoch");
                return Ok(Self::Number(days.to_string()));
            }
        }
        let unsigned = s.trim_start_matches(['-', '+']);
        if s.parse::<f64>().is_ok_and(f64::is_finite)
            && !(unsigned.starts_with('0')
                && unsigned.as_bytes().get(1).is_some_and(u8::is_ascii_digit))
            && s.bytes().filter(u8::is_ascii_digit).count() <= 15
        {
            return Ok(Self::Number(s.into()));
        }
        Ok(Self::Text(s.into()))
    }
    pub fn parse(c: Node, strings: &[String]) -> Result<Self> {
        let v = child(c, "v").and_then(|n| n.text()).unwrap_or("");
        Ok(match c.attribute("t").unwrap_or("n") {
            "inlineStr" => Self::Text(rich(c)),
            _ if v.is_empty() => Self::Blank,
            "s" => Self::Text(
                strings
                    .get(v.parse::<usize>()?)
                    .context("Missing shared string")?
                    .clone(),
            ),
            "b" => Self::Bool(matches!(v, "1" | "true")),
            "str" => Self::Text(v.into()),
            "d" => Self::Iso(v.into()),
            "e" => Self::Error(v.into()),
            "n" => Self::Number(v.into()),
            t => bail!("Unsupported cell type {t}"),
        })
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub enum Format {
    #[default]
    General,
    Date,
    Decimal(usize, bool, bool),
}
pub fn base(mac: bool) -> NaiveDate {
    if mac {
        NaiveDate::from_ymd_opt(1904, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(1899, 12, 31)
    }
    .unwrap()
}
impl Format {
    pub fn read(root: Node) -> Result<Vec<Self>> {
        let custom: HashMap<_, _> = root
            .descendants()
            .filter(|n| n.has_tag_name("numFmt"))
            .filter_map(|n| Some((n.attribute("numFmtId")?, n.attribute("formatCode")?)))
            .collect();
        let mut out = vec![];
        if let Some(xfs) = child(root, "cellXfs") {
            for xf in xfs.children().filter(|n| n.has_tag_name("xf")) {
                let id = xf.attribute("numFmtId").unwrap_or("0");
                out.push(match id.parse::<u32>()? {
                    14..=17 => Self::Date,
                    1..=4 => Self::Decimal(
                        usize::from(matches!(id, "2" | "4")) * 2,
                        false,
                        matches!(id, "3" | "4"),
                    ),
                    9 | 10 => Self::Decimal(if id == "9" { 0 } else { 2 }, true, false),
                    _ => {
                        let code = custom
                            .get(id)
                            .unwrap_or(&"")
                            .split(';')
                            .next()
                            .unwrap()
                            .to_lowercase();
                        if code.contains('d') && !code.contains('h') && !code.contains('"') {
                            Self::Date
                        } else if code.contains('0') && code.chars().all(|c| "0#,.%".contains(c)) {
                            Self::Decimal(
                                code.split_once('.').map_or(0, |(_, s)| {
                                    s.chars().take_while(|c| *c == '0').count().min(15)
                                }),
                                code.contains('%'),
                                code.contains(','),
                            )
                        } else {
                            Self::General
                        }
                    }
                });
            }
        }
        Ok(out)
    }
    pub fn display(self, v: &Value, mac: bool) -> String {
        if let Value::Number(s) = v {
            if let Ok(n) = s.parse::<f64>() {
                match self {
                    Self::Date if (0.0..=2958465.0).contains(&n) => {
                        let d = n as i64;
                        if !mac && d == 60 {
                            return "1900-02-29".into();
                        }
                        return (base(mac) + Duration::days(d - i64::from(!mac && d > 60)))
                            .to_string();
                    }
                    Self::Decimal(k, pct, group) => {
                        let mut text = format!("{:.*}", k, if pct { n * 100. } else { n });
                        if group {
                            let mut i = text.find('.').unwrap_or(text.len());
                            while i > 3 + usize::from(text.starts_with('-')) {
                                i -= 3;
                                text.insert(i, ',');
                            }
                        }
                        if pct {
                            text.push('%')
                        }
                        return text;
                    }
                    _ => (),
                }
            }
        }
        v.raw()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn coordinates() {
        for s in ["A1", "Z99", "AA21", "XFD1048576"] {
            assert_eq!(address(pos(s).unwrap()), s)
        }
        assert_eq!(pos("$b$2").unwrap(), (2, 2));
        for s in ["", "A0", "XFE1", "1", "A1048577"] {
            assert!(pos(s).is_err());
        }
    }
    #[test]
    fn input_types() {
        for (s, v) in [
            ("", Value::Blank),
            ("=1+2", Value::Formula("1+2".into())),
            ("'=1+2", Value::Text("=1+2".into())),
            ("007", Value::Text("007".into())),
            ("FALSE", Value::Bool(false)),
            ("-2.5", Value::Number("-2.5".into())),
            ("1234567890123456", Value::Text("1234567890123456".into())),
        ] {
            assert_eq!(Value::input(s, Format::General, false).unwrap(), v);
        }
        assert!(Value::input("=", Format::General, false).is_err());
    }
    #[test]
    fn dates_and_numbers() {
        for (date, serial, mac) in [
            ("1900-02-28", "59", false),
            ("1900-03-01", "61", false),
            ("1904-01-01", "0", true),
            ("2024-01-01", "45292", false),
        ] {
            let v = Value::input(date, Format::Date, mac).unwrap();
            assert_eq!(v.raw(), serial);
            assert_eq!(Format::Date.display(&v, mac), date);
        }
        assert_eq!(
            Format::Decimal(2, true, false).display(&Value::Number("0.25".into()), false),
            "25.00%"
        );
        assert_eq!(
            Format::Decimal(2, false, true).display(&Value::Number("-1200".into()), false),
            "-1,200.00"
        );
    }
}
