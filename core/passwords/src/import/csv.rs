//! CSV, as the password managers and browsers write it (RFC 4180: quoted
//! fields, doubled quotes, line breaks inside quotes, a byte-order mark)

/// What a file may hold: rows and the size of a field
pub const MOST_ROWS: usize = 100_000;
pub const MOST_FIELD: usize = 1 << 20;

/// The rows of `text`, each a list of fields. Empty lines are skipped. A
/// quote that never closes, a stray quote inside an unquoted field's middle
/// is kept as it is, and more than `MOST_ROWS` rows is an error
pub fn parse(text: &str) -> Result<Vec<Vec<String>>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut was_quoted = false;
    let mut chars = text.chars().peekable();
    let end_row = |row: &mut Vec<String>, field: &mut String, was_quoted: &mut bool, rows: &mut Vec<Vec<String>>| -> Result<(), String> {
        row.push(std::mem::take(field));
        let empty = row.len() == 1 && row[0].is_empty() && !*was_quoted;
        *was_quoted = false;
        if empty {
            row.clear();
        } else {
            if rows.len() >= MOST_ROWS + 1 {
                return Err(format!("more than {MOST_ROWS} rows"));
            }
            rows.push(std::mem::take(row));
        }
        Ok(())
    };
    while let Some(c) = chars.next() {
        if field.len() > MOST_FIELD {
            return Err("a field is over 1 MB".into());
        }
        match (c, quoted) {
            ('"', true) => {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    quoted = false;
                }
            }
            ('"', false) if field.is_empty() && !was_quoted => {
                quoted = true;
                was_quoted = true;
            }
            (',', false) => {
                row.push(std::mem::take(&mut field));
                was_quoted = false;
            }
            ('\r', false) => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                end_row(&mut row, &mut field, &mut was_quoted, &mut rows)?;
            }
            ('\n', false) => end_row(&mut row, &mut field, &mut was_quoted, &mut rows)?,
            (c, _) => field.push(c),
        }
    }
    if quoted {
        return Err("a quoted field never ends".into());
    }
    if !field.is_empty() || !row.is_empty() || was_quoted {
        end_row(&mut row, &mut field, &mut was_quoted, &mut rows)?;
    }
    Ok(rows)
}

/// A field written out: quoted when it needs to be
pub fn quote(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) || s.starts_with(' ') || s.ends_with(' ') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc_4180() {
        let r = parse("\u{feff}a,b,c\r\n1,\"two, 2\",\"th\"\"ree\"\n\"line\nbreak\",,x\n\n").unwrap();
        assert_eq!(r, [["a", "b", "c"], ["1", "two, 2", "th\"ree"], ["line\nbreak", "", "x"]]);
        assert_eq!(parse("a,b").unwrap(), [["a", "b"]]);
        assert_eq!(parse("a,\"\"\nb,c").unwrap(), [["a", ""], ["b", "c"]]);
        assert_eq!(parse("\"\"\n").unwrap(), [[""]], "a quoted empty field is a row");
        assert_eq!(parse("").unwrap().len(), 0);
        assert_eq!(parse("a,b\r\n").unwrap().len(), 1);
        assert_eq!(parse("x\"y,z").unwrap(), [["x\"y", "z"]], "a quote in the middle is a character");
    }

    #[test]
    fn refusals() {
        assert!(parse("a,\"never ends").is_err());
        assert!(parse(&format!("a,{}", "x".repeat(MOST_FIELD + 2))).is_err());
        let many = "a\n".repeat(MOST_ROWS + 5);
        assert!(parse(&many).is_err());
        assert_eq!(parse(&"a\n".repeat(MOST_ROWS + 1)).unwrap().len(), MOST_ROWS + 1);
    }

    #[test]
    fn written_back() {
        for s in ["plain", "a,b", "q\"uote", " pad", "line\nbreak", ""] {
            let back = parse(&format!("{},x", quote(s))).unwrap();
            assert_eq!(back[0][0], s, "{s:?}");
        }
    }
}
