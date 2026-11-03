//! Source files, byte spans, and the map that places several files in one
//! address space.

use std::ops::Range;

/// A byte range in a source file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Self {
            start: start as u32,
            end: end as u32,
        }
    }

    pub fn range(self) -> Range<usize> {
        self.start as usize..self.end as usize
    }

    /// The smallest span covering both.
    pub fn merge(self, other: Span) -> Span {
        Span {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

impl From<Range<usize>> for Span {
    fn from(range: Range<usize>) -> Self {
        Span::new(range.start, range.end)
    }
}

/// A source file held in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFile {
    pub name: String,
    pub text: String,
}

impl SourceFile {
    /// A file of the program, its CRLF line ends read as LF: the spans of
    /// the module, and so its build id (spec 3.8), are the same whichever
    /// line ends the file was saved with (#126).
    pub fn new(name: impl Into<String>, text: impl Into<String>) -> Self {
        let text: String = text.into();
        let text = if text.contains("\r\n") {
            text.replace("\r\n", "\n")
        } else {
            text
        };
        Self {
            name: name.into(),
            text,
        }
    }

    /// 1-based line and column (in characters) of a byte offset.
    pub fn line_col(&self, offset: usize) -> (usize, usize) {
        let mut offset = offset.min(self.text.len());
        while !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        let before = &self.text[..offset];
        let line = before.matches('\n').count() + 1;
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        let col = before[line_start..].chars().count() + 1;
        (line, col)
    }

    /// The text of a 1-based line, without its line break.
    pub fn line_text(&self, line: usize) -> &str {
        self.text.lines().nth(line.saturating_sub(1)).unwrap_or("")
    }
}

/// Several source files in one address space, so that a `Span` stays two
/// integers and still names its file: file `k` occupies
/// `base_k .. base_k + len_k`, and `base_{k+1} = base_k + len_k + 1` (the gap
/// keeps an end-of-file span of one file apart from the start of the next).
/// The root file comes first; the loader adds the imported files after it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceMap {
    files: Vec<SourceFile>,
    bases: Vec<u32>,
}

impl SourceMap {
    /// Add a file and return the base offset its spans start at.
    pub fn add(&mut self, file: SourceFile) -> u32 {
        let base = match (self.files.last(), self.bases.last()) {
            (Some(last), Some(base)) => base + last.text.len() as u32 + 1,
            _ => 0,
        };
        self.files.push(file);
        self.bases.push(base);
        base
    }

    pub fn files(&self) -> &[SourceFile] {
        &self.files
    }

    /// The file a span lies in, with the span made local to that file.
    pub fn locate(&self, span: Span) -> Option<(usize, Range<usize>)> {
        let index = self.bases.partition_point(|base| *base <= span.start);
        let index = index.checked_sub(1)?;
        let base = self.bases[index];
        let file = &self.files[index];
        if span.end > base + file.text.len() as u32 {
            return None;
        }
        Some((
            index,
            (span.start - base) as usize..(span.end - base) as usize,
        ))
    }

    /// The file a span lies in and the 1-based line and column of its start.
    pub fn position(&self, span: Span) -> Option<(&SourceFile, usize, usize)> {
        let (index, range) = self.locate(span)?;
        let file = &self.files[index];
        let (line, col) = file.line_col(range.start);
        Some((file, line, col))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_places_files_one_after_another() {
        let mut map = SourceMap::default();
        assert_eq!(
            map.add(SourceFile::new(
                "a", "ab
"
            )),
            0
        );
        assert_eq!(map.add(SourceFile::new("b", "cde")), 4);
        assert_eq!(map.locate(Span::new(1, 2)), Some((0, 1..2)));
        assert_eq!(map.locate(Span::new(3, 3)), Some((0, 3..3)));
        assert_eq!(map.locate(Span::new(4, 7)), Some((1, 0..3)));
        assert_eq!(map.locate(Span::new(4, 8)), None);
        let (file, line, col) = map.position(Span::new(5, 6)).unwrap();
        assert_eq!((file.name.as_str(), line, col), ("b", 1, 2));
    }

    #[test]
    fn line_and_column_are_one_based() {
        assert_eq!(SourceFile::new("f", "ab\r\ncd\r\n").text, "ab\ncd\n");
        let file = SourceFile::new("f", "ab\ncd\n");
        assert_eq!(file.line_col(0), (1, 1));
        assert_eq!(file.line_col(2), (1, 3));
        assert_eq!(file.line_col(3), (2, 1));
        assert_eq!(file.line_col(4), (2, 2));
        assert_eq!(file.line_text(2), "cd");
        assert_eq!(file.line_text(9), "");
    }
}
