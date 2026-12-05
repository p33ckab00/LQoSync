//! Plain text tables for the CLI.

/// Left-aligned columns, two spaces apart, no trailing spaces.
/// Width is the char count, so non-ASCII names stay aligned.
pub fn render_table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for r in rows {
        for (w, c) in widths.iter_mut().zip(r) {
            *w = (*w).max(c.chars().count());
        }
    }
    let line = |cells: &mut dyn Iterator<Item = &str>| {
        let mut s = String::new();
        for (c, w) in cells.zip(&widths) {
            s.push_str(&format!("{c:<w$}  "));
        }
        s.truncate(s.trim_end().len());
        s.push('\n');
        s
    };
    let mut out = line(&mut headers.iter().copied());
    for r in rows {
        out.push_str(&line(&mut r.iter().map(String::as_str)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_columns_align() {
        let rows = vec![
            vec!["Peña".to_string(), "1".to_string()],
            vec!["Al".to_string(), "22".to_string()],
        ];
        let t = render_table(&["Name", "N"], &rows);
        assert_eq!(t, "Name  N\nPeña  1\nAl    22\n");
    }

    #[test]
    fn table_header_only_has_no_trailing_space() {
        assert_eq!(render_table(&["A", "B"], &[]), "A  B\n");
    }
}
