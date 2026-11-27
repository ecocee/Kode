//! Several source files (a program and its imports) share one offset space,
//! so every span in the compiler points at exactly one place.

use kode_diagnostics::{Diagnostic, Span};
use kode_mir::LineMap;

pub struct SourceFile {
    pub name: String,
    pub text: String,
    /// Offset of the first byte of this file in the shared space.
    pub start: usize,
}

#[derive(Default)]
pub struct SourceMap {
    pub files: Vec<SourceFile>,
}

impl SourceMap {
    /// Add a file and return its start offset.
    pub fn add(&mut self, name: String, text: String) -> usize {
        let start = self
            .files
            .last()
            .map(|f| f.start + f.text.len() + 1)
            .unwrap_or(0);
        self.files.push(SourceFile { name, text, start });
        start
    }

    /// The file that contains `offset`, and the offset inside that file.
    ///
    /// `None` only when the map is empty, which happens when no source could be
    /// read at all. A diagnostic that belongs to such a file still has to be
    /// printable, so every caller must handle it rather than index the map.
    pub fn file_at(&self, offset: usize) -> Option<(&SourceFile, usize)> {
        self.locate(offset)
            .map(|f| (f, offset.saturating_sub(f.start)))
    }

    /// Start offset of a file, by the name it was added under.
    pub fn start_of(&self, name: &str) -> Option<usize> {
        self.files.iter().find(|f| f.name == name).map(|f| f.start)
    }

    fn locate(&self, offset: usize) -> Option<&SourceFile> {
        self.files
            .iter()
            .rev()
            .find(|f| f.start <= offset)
            .or_else(|| self.files.first())
    }

    fn local(&self, d: &Diagnostic) -> Option<(&SourceFile, Diagnostic)> {
        let f = self.locate(d.span.start)?;
        let mut d2 = d.clone();
        d2.span = Span::new(
            d.span.start.saturating_sub(f.start),
            d.span.end.saturating_sub(f.start),
        );
        Some((f, d2))
    }

    pub fn render(&self, d: &Diagnostic) -> String {
        match self.local(d) {
            Some((f, d2)) => d2.render(&f.name, &f.text),
            // No source was recorded. The message and the hint still have to
            // reach the user; there is simply no line to underline.
            None => d.render("<no source>", ""),
        }
    }

    pub fn json(&self, d: &Diagnostic) -> String {
        match self.local(d) {
            Some((f, d2)) => d2.to_json(&f.name, &f.text),
            None => d.to_json("<no source>", ""),
        }
    }
}

impl LineMap for SourceMap {
    fn line_of(&self, offset: usize) -> i64 {
        let Some(f) = self.locate(offset) else {
            return 1;
        };
        let mut local = offset.saturating_sub(f.start).min(f.text.len());
        // A span can only land on a character boundary, but a caller with a
        // byte offset of its own must not be able to split one.
        while local > 0 && !f.text.is_char_boundary(local) {
            local -= 1;
        }
        f.text[..local].matches('\n').count() as i64 + 1
    }
}
