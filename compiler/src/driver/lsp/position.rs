//! Corbo offsets count Unicode scalar values. LSP counts UTF-16 code units
//! within a line. Keep the two coordinates separate, including for edits.
use super::*;

pub fn path(uri: &str) -> Option<PathBuf> {
    let file = url::Url::parse(uri).ok()?.to_file_path().ok()?;
    package::absolute(&file).ok()
}
pub fn uri(path: &Path) -> String {
    url::Url::from_file_path(path)
        .map(String::from)
        .unwrap_or_default()
}

pub fn offset(text: &str, pos: &Value) -> Option<usize> {
    let row = usize::try_from(pos["line"].as_u64()?).ok()?;
    let col = usize::try_from(pos["character"].as_u64()?).ok()?;
    let mut line = 0;
    let mut units = 0;
    for (i, c) in text.chars().enumerate() {
        if line == row {
            if units == col {
                return Some(i);
            }
            if units > col || c == '\n' {
                return None;
            }
            units += c.len_utf16();
        }
        if c == '\n' {
            line += 1;
        }
    }
    (row == line && units == col).then(|| text.chars().count())
}

pub fn change(text: &str, changes: &Value) -> Option<String> {
    let mut text = text.to_owned();
    for change in changes.as_array()? {
        let new = change["text"].as_str()?;
        let Some(range) = change.get("range") else {
            text = new.to_owned();
            continue;
        };
        let byte = |p: &Value| {
            Some(
                text.char_indices()
                    .nth(offset(&text, p)?)
                    .map_or(text.len(), |(i, _)| i),
            )
        };
        let start = byte(&range["start"])?;
        let end = byte(&range["end"])?;
        if end < start {
            return None;
        }
        text.replace_range(start..end, new);
    }
    Some(text)
}

#[derive(Default)]
pub struct Lines {
    starts: Vec<usize>,
    wide: Vec<usize>,
}
impl Lines {
    pub fn new(text: &str) -> Self {
        let mut lines = Self {
            starts: vec![0],
            wide: vec![],
        };
        for (i, c) in text.chars().enumerate() {
            if c == '\n' {
                lines.starts.push(i + 1)
            } else if c.len_utf16() == 2 {
                lines.wide.push(i)
            }
        }
        lines
    }
    pub fn at(&self, i: usize) -> (usize, usize) {
        let row = self.starts.partition_point(|&n| n <= i) - 1;
        let start = self.starts[row];
        let count = |end| self.wide.partition_point(|&n| n < end);
        (row, i - start + count(i) - count(start))
    }
    pub fn range(&self, span: Span) -> Value {
        let pos = |n| {
            let (line, character) = self.at(n);
            json!({"line":line,"character":character})
        };
        json!({"start":pos(span.start),"end":pos(span.end)})
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_are_sequential_and_cannot_split_a_surrogate_pair() {
        let text = "a🚀\r\nbc";
        let p = |c| json!({"line":0,"character":c});
        assert_eq!(offset(text, &p(2)), None);
        assert_eq!(Lines::new(text).at(5), (1, 1));
        assert_eq!(
            change(
                text,
                &json!([
                    {"range":{"start":p(1),"end":p(3)},"text":"e"},
                    {"range":{"start":p(2),"end":p(2)},"text":"!"}
                ])
            )
            .unwrap(),
            "ae!\r\nbc"
        );
    }
}
