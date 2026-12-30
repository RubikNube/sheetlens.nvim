use crate::{
    cell::{address, base, validate_range, Pos, Value},
    workbook::Sheet,
    Change, Request,
};
use anyhow::{bail, ensure, Context, Result};
use chrono::{NaiveDate, NaiveDateTime};
use std::cmp::Ordering;

// Variant order defines the ascending order of mixed columns.
#[derive(PartialEq, PartialOrd)]
enum Key {
    Number(f64),
    Text(String),
    Bool(bool),
    Error(String),
    Blank,
}

fn key(value: &Value, mac: bool) -> Result<Key> {
    Ok(match value {
        Value::Number(s) => {
            let n = s.parse::<f64>()?;
            ensure!(n.is_finite(), "Invalid number");
            Key::Number(n)
        }
        Value::Iso(s) => {
            let dt = s
                .trim_end_matches('Z')
                .parse::<NaiveDateTime>()
                .or_else(|_| {
                    s.parse::<NaiveDate>()
                        .map(|d| d.and_time(Default::default()))
                })?;
            let elapsed = dt - base(mac).and_time(Default::default());
            let mut days = elapsed.as_seconds_f64() / 86400.0;
            if !mac && days >= 60.0 {
                days += 1.0;
            }
            Key::Number(days)
        }
        Value::Text(s) => Key::Text(s.to_lowercase()),
        Value::Bool(b) => Key::Bool(*b),
        Value::Error(s) => Key::Error(s.clone()),
        Value::Blank => Key::Blank,
        Value::Formula(_) => bail!("Cannot sort formulas"),
    })
}

fn compare(a: &Key, b: &Key, desc: bool) -> Ordering {
    let order = a.partial_cmp(b).expect("numeric keys are finite");
    if desc && *a != Key::Blank && *b != Key::Blank {
        order.reverse()
    } else {
        order
    }
}

pub fn sort(sheet: &Sheet, mac: bool, start: Pos, q: &Request) -> Result<Vec<Change>> {
    validate_range(start, (q.rows, q.cols))?;
    let top = start.0 + u32::from(q.header);
    let left = start.1;
    let bottom = start.0 + q.rows - 1;
    let right = left + q.cols - 1;
    ensure!(top <= bottom, "Select data below the header");
    ensure!(
        (left..=right).contains(&q.column),
        "Sort column outside selection"
    );
    ensure!(
        matches!(q.direction.as_str(), "asc" | "desc"),
        "Expected asc or desc"
    );
    ensure!(!sheet.protected, "Protected worksheet");
    for (regions, reason) in [
        (&sheet.merges, "merged cells"),
        (&sheet.locked, "unsupported formula or metadata region"),
    ] {
        for &(a, b) in regions {
            if a.0 <= bottom && b.0 >= top && a.1 <= right && b.1 >= left {
                bail!("Cannot sort {reason} at {}", address(a));
            }
        }
    }

    // Read the effective values (including pending edits) before building the edit.
    let mut rows = Vec::new();
    for row in top..=bottom {
        for col in left..=right {
            let p = (row, col);
            ensure!(
                !matches!(sheet.value(p), Value::Formula(_)),
                "Cannot sort formula at {}",
                address(p)
            );
        }
        let p = (row, q.column);
        rows.push((
            row,
            key(sheet.value(p), mac)
                .with_context(|| format!("Invalid sort key at {}", address(p)))?,
        ));
    }
    let desc = q.direction == "desc";
    rows.sort_by(|a, b| compare(&a.1, &b.1, desc));
    let mut changes = Vec::new();
    for (dest, (src, _)) in (top..=bottom).zip(rows) {
        if src == dest {
            continue;
        }
        for col in left..=right {
            if let Some(change) = Change::new(sheet, (dest, col), sheet.value((src, col)).clone()) {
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
    fn stable_mixed_keys_and_blanks() {
        let values = [
            Value::Blank,
            Value::Text("Ä".into()),
            Value::Number("10".into()),
            Value::Bool(true),
            Value::Text("ä".into()),
            Value::Number("2".into()),
            Value::Bool(false),
            Value::Error("#REF!".into()),
            Value::Blank,
        ];
        for (desc, expected) in [
            (false, [5, 2, 1, 4, 6, 3, 7, 0, 8]),
            (true, [7, 3, 6, 1, 4, 2, 5, 0, 8]),
        ] {
            let mut rows: Vec<_> = values
                .iter()
                .map(|v| key(v, false).unwrap())
                .enumerate()
                .collect();
            rows.sort_by(|a, b| compare(&a.1, &b.1, desc));
            assert_eq!(rows.iter().map(|r| r.0).collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn iso_dates_match_excel_serials() {
        for (mac, serial) in [(true, 0.0), (false, 1462.0)] {
            let date = key(&Value::Iso("1904-01-01".into()), mac).unwrap();
            assert!(date == Key::Number(serial));
            let noon = key(&Value::Iso("1904-01-01T12:00:00Z".into()), mac).unwrap();
            assert!(noon == Key::Number(serial + 0.5));
        }
    }
}
