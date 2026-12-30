use crate::{
    cell::{address, contains, Pos, Value, LIMIT},
    workbook::Sheet,
    Change, Request,
};
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value as Json};

const MAX_CELLS: usize = 100_000;

fn validate(start: Pos, (rows, cols): Pos) -> Result<()> {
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

fn append_field(out: &mut String, field: &str) {
    if field.contains(['\n', '\r', '\t', '"']) {
        out.push('"');
        out.push_str(&field.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(field);
    }
}

// A final record terminator is optional. Empty fields (including trailing
// columns) are significant, and a quoted field can span physical lines.
fn parse_tsv(text: &str) -> Result<Vec<Vec<String>>> {
    let mut chars = text.chars().peekable();
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut count = 0;
    loop {
        count += 1;
        ensure!(count <= MAX_CELLS, "Clipboard exceeds 100,000 cells");
        let mut field = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            loop {
                let c = chars.next().context("Unclosed quoted field")?;
                if c == '"' {
                    if chars.peek() != Some(&'"') {
                        break;
                    }
                    chars.next();
                }
                field.push(c);
            }
            ensure!(
                matches!(chars.peek(), None | Some('\r' | '\n' | '\t')),
                "Unexpected text after quoted field"
            );
        } else {
            while chars
                .peek()
                .is_some_and(|c| !matches!(c, '\t' | '\r' | '\n'))
            {
                field.push(chars.next().unwrap());
            }
        }
        row.push(field);
        match chars.next() {
            Some('\t') => continue,
            Some('\r') if chars.peek() == Some(&'\n') => {
                chars.next();
            }
            _ => (),
        }
        if let Some(first) = rows.first() {
            ensure!(
                Vec::len(first) == row.len(),
                "Clipboard rows have different widths"
            );
        }
        rows.push(std::mem::take(&mut row));
        if chars.peek().is_none() {
            break;
        }
    }
    Ok(rows)
}

pub fn copy(s: &Sheet, mac: bool, start: Pos, size: Pos) -> Result<Json> {
    validate(start, size)?;
    let mut text = String::new();
    let mut values = Vec::new();
    for r in 0..size.0 {
        if r != 0 {
            text.push('\n')
        }
        let mut row = Vec::new();
        for c in 0..size.1 {
            if c != 0 {
                text.push('\t')
            }
            let p = (start.0 + r, start.1 + c);
            ensure!(
                !s.locked.iter().any(|area| contains(*area, p)),
                "Unsupported cell at {}",
                address(p)
            );
            let v = s.value(p);
            // Export the cached result without the grid's stale marker.
            let shown = if matches!(v, Value::Formula(_)) && !s.changes.contains_key(&p) {
                s.cache.get(&p).unwrap_or(v)
            } else {
                v
            };
            let field = s.format(p).display(shown, mac);
            // Distinguish a trailing empty row from a final newline.
            if size.1 == 1 && size.0 > 1 && r + 1 == size.0 && field.is_empty() {
                text.push_str("\"\"");
            } else {
                append_field(&mut text, &field);
            }
            row.push(v);
        }
        values.push(row);
    }
    // Only the text reaches the register. Lua retains this opaque snapshot
    // across buffers, including those backed by different helper processes.
    Ok(json!({"text":text,"snapshot":serde_json::to_string(&values)?}))
}

pub fn paste(s: &Sheet, mac: bool, start: Pos, q: &Request) -> Result<Vec<Change>> {
    let typed: Option<Vec<Vec<Value>>> = q
        .snapshot
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?;
    let fields;
    let size = if let Some(values) = &typed {
        let cols = values.first().context("Empty snapshot")?.len();
        ensure!(
            values.iter().all(|row| row.len() == cols),
            "Invalid snapshot"
        );
        fields = vec![];
        (values.len() as u32, cols as u32)
    } else {
        if q.text.is_empty() {
            return Ok(vec![]);
        }
        fields = parse_tsv(&q.text)?;
        (fields.len() as u32, fields[0].len() as u32)
    };
    let dest = if (q.rows, q.cols) == (0, 0) {
        size
    } else {
        (q.rows, q.cols)
    };
    validate(start, dest)?;
    let fill = size == (1, 1);
    ensure!(
        fill || dest == size,
        "Clipboard size {}×{} does not match selection {}×{}",
        size.0,
        size.1,
        dest.0,
        dest.1
    );

    // Stage the entire edit before changing either the worksheet or history.
    let mut changes = Vec::new();
    for row in 0..dest.0 {
        for col in 0..dest.1 {
            let p = (start.0 + row, start.1 + col);
            s.check(p)
                .with_context(|| format!("Cannot paste at {}", address(p)))?;
            let (r, c) = if fill {
                (0, 0)
            } else {
                (row as usize, col as usize)
            };
            let after = if let Some(values) = &typed {
                values[r][c].clone()
            } else {
                Value::external(&fields[r][c], s.format(p), mac)?
            };
            if let Some(change) = Change::new(s, p, after) {
                changes.push(change);
            }
        }
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoted_fields_and_record_endings() {
        let fields = ["a\tb", "\nquote\"", "", "猫"];
        let mut line = String::new();
        for (i, s) in fields.iter().enumerate() {
            if i > 0 {
                line.push('\t')
            }
            append_field(&mut line, s);
        }
        assert_eq!(
            parse_tsv(&format!("{line}\r\n{line}\n")).unwrap(),
            [fields, fields]
        );
        assert_eq!(parse_tsv("a\t\n\tb").unwrap(), [["a", ""], ["", "b"]]);
        for invalid in ["a\tb\nc", "\"oops", "\"x\"zzz"] {
            assert!(parse_tsv(invalid).is_err());
        }
    }

    #[test]
    fn bounds() {
        assert!(validate((1, 1), (1000, 100)).is_ok());
        assert!(validate((1, 1), (1001, 100)).is_err());
        assert!(validate(LIMIT, (2, 1)).is_err());
        assert!(validate(LIMIT, (1, 1)).is_ok());
        assert!(parse_tsv(&"\t".repeat(100000)).is_err());
    }

    #[test]
    fn external_values_are_not_formulas() {
        use crate::cell::Format;
        for (input, value) in [
            ("=1+1", Value::Text("=1+1".into())),
            ("007", Value::Text("007".into())),
            ("'abc", Value::Text("'abc".into())),
            ("42", Value::Number("42".into())),
            ("2024-01-01", Value::Iso("2024-01-01".into())),
            ("FALSE", Value::Bool(false)),
        ] {
            assert_eq!(
                Value::external(input, Format::General, false).unwrap(),
                value
            );
        }
    }
}
