//! CSV, our own (docs/design/projects.md, Import; Reports, Export): a
//! reader for any file people bring (quoted fields, doubled quotes, line
//! breaks inside quotes, commas, semicolons or tabs, a byte order mark, and
//! the common encodings: UTF-8, UTF-16 with its mark, else Windows-1252),
//! bounded in size, rows and columns; and a writer that quotes what needs it
//! and keeps spreadsheet programs from running a cell as a formula
pub const MAX_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_ROWS: usize = 200_000;
pub const MAX_COLS: usize = 500;
pub const MAX_CELL: usize = 1024 * 1024;

/// Bytes to text: UTF-8 (mark or not), UTF-16 with its mark, else
/// Windows-1252 (which covers Latin-1)
pub fn decode(bytes: &[u8]) -> String {
    if let Some(b) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(b).into_owned();
    }
    if bytes.len() >= 2 && (bytes[..2] == [0xFF, 0xFE] || bytes[..2] == [0xFE, 0xFF]) {
        let le = bytes[0] == 0xFF;
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&b| cp1252(b)).collect(),
    }
}

fn cp1252(b: u8) -> char {
    const HIGH: [u16; 32] = [
        0x20AC, 0xFFFD, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0xFFFD, 0x017D, 0xFFFD,
        0xFFFD, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0xFFFD, 0x017E, 0x0178,
    ];
    match b {
        0x80..=0x9F => char::from_u32(HIGH[(b - 0x80) as usize] as u32).unwrap_or('\u{FFFD}'),
        _ => b as char,
    }
}

/// The separator a file uses: the one of `,` `;` and tab seen most on its
/// first line, outside quotes
pub fn sniff(text: &str) -> char {
    let mut counts = [0usize; 3];
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            '\n' if !quoted => break,
            ',' if !quoted => counts[0] += 1,
            ';' if !quoted => counts[1] += 1,
            '\t' if !quoted => counts[2] += 1,
            _ => {}
        }
    }
    let seps = [',', ';', '\t'];
    let mut best = 0;
    for i in 1..3 {
        if counts[i] > counts[best] {
            best = i;
        }
    }
    seps[best]
}

/// The rows of a CSV text
pub fn parse(text: &str, sep: char) -> Result<Vec<Vec<String>>, String> {
    if text.len() > MAX_BYTES {
        return Err(format!("a file is at most {} MB", MAX_BYTES / 1024 / 1024));
    }
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut chars = text.chars().peekable();
    let push_cell = |row: &mut Vec<String>, cell: &mut String| -> Result<(), String> {
        if row.len() >= MAX_COLS {
            return Err(format!("a row has at most {MAX_COLS} columns"));
        }
        row.push(std::mem::take(cell));
        Ok(())
    };
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
        } else if c == '"' && cell.is_empty() {
            quoted = true;
            started = true;
        } else if c == sep {
            push_cell(&mut row, &mut cell)?;
            started = true;
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            if started || !cell.is_empty() || !row.is_empty() {
                push_cell(&mut row, &mut cell)?;
                rows.push(std::mem::take(&mut row));
                if rows.len() > MAX_ROWS {
                    return Err(format!("a file has at most {MAX_ROWS} rows"));
                }
            }
            started = false;
        } else {
            cell.push(c);
            started = true;
        }
        if cell.len() > MAX_CELL {
            return Err("a cell is at most 1 MB".into());
        }
    }
    if quoted {
        return Err("a quote is not closed".into());
    }
    if started || !cell.is_empty() || !row.is_empty() {
        push_cell(&mut row, &mut cell)?;
        rows.push(row);
        if rows.len() > MAX_ROWS {
            return Err(format!("a file has at most {MAX_ROWS} rows"));
        }
    }
    Ok(rows)
}

/// Bytes of a file to rows, its encoding and separator found
pub fn read(bytes: &[u8]) -> Result<Vec<Vec<String>>, String> {
    if bytes.len() > MAX_BYTES {
        return Err(format!("a file is at most {} MB", MAX_BYTES / 1024 / 1024));
    }
    let text = decode(bytes);
    let sep = sniff(&text);
    parse(&text, sep)
}

/// One cell written: quoted when it holds a separator, a quote or a line
/// break; a leading `=`, `+`, `-`, `@`, tab or carriage return gets a `'`
/// first so no spreadsheet runs it
pub fn cell(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) && !s.parse::<f64>().is_ok() { format!("'{s}") } else { s.to_string() };
    if s.contains([',', '"', '\n', '\r', ';', '\t']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

/// Rows to CSV text, lines ended with CRLF as RFC 4180 says
pub fn write(rows: &[Vec<String>]) -> String {
    let mut out = String::new();
    for r in rows {
        out.push_str(&r.iter().map(|c| cell(c)).collect::<Vec<_>>().join(","));
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_people_bring() {
        let rows = read(b"Title,Notes\r\n\"Fix, the gate\",\"line one\nline \"\"two\"\"\"\r\nPlain,\r\n").unwrap();
        assert_eq!(rows, vec![vec!["Title", "Notes"], vec!["Fix, the gate", "line one\nline \"two\""], vec!["Plain", ""]]);
        assert_eq!(read("a;b\n1;2".as_bytes()).unwrap(), vec![vec!["a", "b"], vec!["1", "2"]]);
        assert_eq!(read(b"a\tb\n1\t2\n").unwrap()[1], vec!["1", "2"]);
        // a mark, UTF-16 and Windows-1252
        assert_eq!(read(b"\xEF\xBB\xBFname\ncaf\xC3\xA9").unwrap()[1][0], "café");
        let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain("x,y\n\u{e9},2".encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        assert_eq!(read(&utf16).unwrap()[1], vec!["é", "2"]);
        assert_eq!(read(b"name\ncaf\xE9 \x80").unwrap()[1][0], "café €");
        assert!(read(b"\"open").is_err());
        assert_eq!(read(b"").unwrap(), Vec::<Vec<String>>::new());
    }

    #[test]
    fn writes_safely_and_round_trips() {
        let rows = vec![vec!["=HYPERLINK(\"x\")".to_string(), "a,b".into(), "-3".into(), "line\nbreak".into()]];
        let text = write(&rows);
        assert!(text.starts_with("\"'=HYPERLINK(\"\"x\"\")\""));
        let back = read(text.as_bytes()).unwrap();
        assert_eq!(back[0][1], "a,b");
        assert_eq!(back[0][2], "-3");
        assert_eq!(back[0][3], "line\nbreak");
        // a tab in the first line is a cell's own, not what parts the cells
        let rows = vec![vec!["a\tb".to_string()], vec![String::new(), "\"c\td".into()]];
        assert_eq!(read(write(&rows).as_bytes()).unwrap(), rows);
    }
}
