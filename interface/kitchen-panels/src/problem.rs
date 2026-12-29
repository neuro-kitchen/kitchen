//! What is wrong with a panel, said so its writer finds it: file, line, what to do.

use std::fmt;
use std::path::{Path, PathBuf};

/// One thing wrong with a panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The file, when it is one's.
    pub file: Option<PathBuf>,
    /// The line, from 1.
    pub line: Option<u32>,
    /// The column, from 1.
    pub column: Option<u32>,
    /// What is wrong.
    pub message: String,
    /// What to do about it.
    pub help: Option<String>,
}

impl Problem {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self { file: None, line: None, column: None, message: message.into(), help: None }
    }

    pub(crate) fn at(mut self, file: impl Into<PathBuf>, line: Option<u32>) -> Self {
        (self.file, self.line) = (Some(file.into()), line);
        self
    }

    pub(crate) fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// The error `text` of a script in `folder`: what happened, then the calls that led there, of
    /// which the first in the folder is the place.
    pub(crate) fn of_script(folder: &Path, text: &str) -> Self {
        let is_call = |line: &&str| line.trim_start().starts_with("at ") && line.starts_with(char::is_whitespace);
        let message: Vec<&str> = text.lines().take_while(|l| !is_call(l)).collect();
        let mut problem = Self::new(message.join("\n").trim());
        let root = folder.to_string_lossy();
        // An error of the engine's own names the place in its message
        for line in text.lines().filter(is_call).chain(message.iter().copied()) {
            let Some(at) = line.find(root.as_ref()) else { continue };
            let place = line[at..].split(')').next().unwrap_or_default();
            if let Some((file, line, column)) = place_of(place) {
                problem.file = Some(file.into());
                (problem.line, problem.column) = (Some(line), column);
                break;
            }
        }
        problem
    }

    /// The first line of the message, with the place, on one line.
    pub fn short(&self) -> String {
        let first = self.message.lines().next().unwrap_or_default();
        match self.place() {
            Some(place) => format!("{place}: {first}"),
            None => first.to_string(),
        }
    }

    /// `main.js:12:5`, with the file's name only.
    fn place(&self) -> Option<String> {
        let name = self.file.as_ref()?.file_name()?.to_string_lossy();
        Some(match (self.line, self.column) {
            (Some(line), Some(column)) => format!("{name}:{line}:{column}"),
            (Some(line), None) => format!("{name}:{line}"),
            _ => name.into_owned(),
        })
    }
}

/// `path:line:column` or `path:line`, whatever tag the loader put after the path.
fn place_of(text: &str) -> Option<(String, u32, Option<u32>)> {
    // The engine says how often a frame was repeated after its place
    let text = text.split(" \u{d7}").next()?;
    // What comes after a place on its line: "path:3:1 and more"
    let end = text.rfind(|c: char| c.is_ascii_digit())? + 1;
    let (rest, last) = text[..end].rsplit_once(':')?;
    let last: u32 = last.parse().ok()?;
    let (path, line, column) = match rest.rsplit_once(':').and_then(|(p, l)| Some((p, l.parse::<u32>().ok()?))) {
        Some((path, line)) => (path, line, Some(last)),
        None => (rest, last, None),
    };
    let path = path.split_once("?v=").map_or(path, |(path, _)| path);
    Some((path.to_string(), line, column))
}

/// As compilers say it: `file:line:column: what`, then what to do.
impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{}", file.display())?;
            for n in [self.line, self.column].into_iter().flatten() {
                write!(f, ":{n}")?;
            }
            write!(f, ": ")?;
        }
        write!(f, "{}", self.message.replace('\n', "\n    "))?;
        if let Some(help) = &self.help {
            write!(f, "\n    {}", help.replace('\n', "\n    "))?;
        }
        Ok(())
    }
}

impl std::error::Error for Problem {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scripts_error_has_its_place() {
        let text = "TypeError: not a function\n    at row (/p/units/lib/row.js:7:12)\n    at render (/p/units/main.js:40:3) \u{d7}3";
        let p = Problem::of_script(Path::new("/p/units"), text);
        assert_eq!(p.message, "TypeError: not a function");
        assert_eq!((p.file.as_deref(), p.line, p.column), (Some(Path::new("/p/units/lib/row.js")), Some(7), Some(12)));
        assert_eq!(p.short(), "row.js:7:12: TypeError: not a function");
        // The tag of the loader, a place without a column, a repeated frame
        let p = Problem::of_script(Path::new("/p"), "SyntaxError: x\n    at /p/main.js?v=4:3 \u{d7}2");
        assert_eq!((p.file.as_deref(), p.line), (Some(Path::new("/p/main.js")), Some(3)));
        let p = Problem::of_script(Path::new("/p"), "render() ran for 2 s\nCheck for a loop");
        assert_eq!((p.file.clone(), p.message.lines().count()), (None, 2));
    }

    #[test]
    fn a_problem_reads_as_a_compilers() {
        let p = Problem::new("no such call").at("/p/main.js", Some(3)).help("Add it");
        assert_eq!(p.to_string(), "/p/main.js:3: no such call\n    Add it");
    }
}
