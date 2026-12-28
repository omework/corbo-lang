use super::*;
use std::fmt::{self, Write};

fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}
fn width(text: &str) -> usize {
    text.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

impl Diagnostic {
    pub fn render(&self, color: bool) -> String {
        let paint = |n: &str, s: &str| {
            if color {
                format!("\x1b[{n}m{s}\x1b[0m")
            } else {
                s.to_string()
            }
        };
        let mut out = String::new();
        let title = format!("{}[{}]", self.severity.name(), self.code.id());
        writeln!(
            out,
            "{}: {} ({})",
            paint("1;31", &title),
            plain(&self.message),
            self.stage.name()
        )
        .unwrap();
        let mut labels: Vec<_> = self.secondary.iter().collect();
        labels.push(&self.primary);
        labels.sort_by_key(|l| {
            (
                l.location.path != self.path,
                &l.location.path,
                l.location.span.line,
                l.location.span.column,
            )
        });
        let mut last = None;
        let mut last_line = None;
        for l in labels {
            let at = &l.location;
            let sp = at.span;
            let primary = std::ptr::eq(l, &self.primary);
            if last != Some(&at.path) {
                let show = if at.path == self.path { self.span } else { sp };
                let cwd = std::env::current_dir().unwrap_or_default();
                let path = at
                    .path
                    .strip_prefix(&cwd)
                    .ok()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(&at.path);
                let mut location = plain(&path.display().to_string());
                if show.line > 0 {
                    write!(location, ":{}:{}", show.line, show.column.max(1)).unwrap();
                }
                writeln!(out, "  {} {location}", paint("36", "-->")).unwrap();
                last = Some(&at.path);
                last_line = None;
            }
            if let Some(text) = &at.source
                && sp.line > 0
                && let Some(line) = text.split('\n').nth(sp.line - 1)
            {
                let line = line.trim_end_matches('\r');
                let before: String = line.chars().take(sp.column.saturating_sub(1)).collect();
                let marked: String = line[before.len()..]
                    .chars()
                    .take(sp.end.saturating_sub(sp.start))
                    .collect();
                let underline = if primary { "^" } else { "-" }.repeat(width(&marked).max(1));
                let number = sp.line.to_string();
                let pad = number.len().max(4);
                if last_line != Some(sp.line) {
                    writeln!(
                        out,
                        " {number:>pad$} | {}",
                        plain(line).replace('\t', "    ")
                    )
                    .unwrap();
                    last_line = Some(sp.line);
                }
                let annotation = format!("{} {}", underline, plain(&l.message));
                writeln!(
                    out,
                    " {:pad$} | {}{}",
                    "",
                    " ".repeat(width(&before)),
                    paint(if primary { "1;31" } else { "36" }, annotation.trim_end())
                )
                .unwrap();
            } else if !l.message.is_empty() {
                writeln!(out, "      {}", plain(&l.message)).unwrap();
            }
        }
        for note in &self.notes {
            writeln!(out, "{} {}", paint("36", "note:"), plain(note)).unwrap();
        }
        for suggestion in &self.suggestions {
            writeln!(
                out,
                "{} {}",
                paint("1;32", "help:"),
                plain(&suggestion.message)
            )
            .unwrap();
            for edit in &suggestion.edits {
                let sp = edit.location.span;
                if sp.start == sp.end && edit.replacement.ends_with('\n') {
                    for line in edit.replacement.lines() {
                        writeln!(out, "    + | {}", paint("32", &plain(line))).unwrap();
                    }
                    continue;
                }
                if sp.line > 0
                    && let Some(line) = edit
                        .location
                        .source
                        .as_ref()
                        .and_then(|s| s.lines().nth(sp.line - 1))
                {
                    let from = sp.column.saturating_sub(1);
                    let end = from.saturating_add(sp.end.saturating_sub(sp.start));
                    if end <= line.chars().count() {
                        let fixed = format!(
                            "{}{}{}",
                            line.chars().take(from).collect::<String>(),
                            edit.replacement,
                            line.chars().skip(end).collect::<String>()
                        );
                        writeln!(out, "    + | {}", paint("32", &plain(&fixed))).unwrap();
                    }
                }
            }
        }
        out
    }
}
impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render(false))
    }
}
