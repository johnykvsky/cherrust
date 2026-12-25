//! The command line.

use std::ffi::OsString;
use std::path::PathBuf;

pub const HELP: &str = "Usage: cherrust [FILE]

Opens a document (.crb), or makes a new one if there is no such file.
Without FILE, the last document is opened.

  -h, --help     Show this help
  -V, --version  Show the version

For a file whose name starts with a dash, write ./-name or -- -name";

#[derive(Debug, PartialEq)]
pub enum Start {
    Window(Option<PathBuf>),
    Help,
    Version,
}

/// Understands the arguments after the name of the program.
pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Start, String> {
    let mut file = None;
    let mut only_files = false;
    for argument in arguments {
        if !only_files && argument.as_encoded_bytes().starts_with(b"-") {
            match argument.to_str() {
                Some("-h" | "--help") => return Ok(Start::Help),
                Some("-V" | "--version") => return Ok(Start::Version),
                Some("--") => only_files = true,
                _ => return Err(format!("unknown option {}", argument.display())),
            }
        } else if file.is_some() {
            return Err("only one document can be opened".into());
        } else {
            file = Some(PathBuf::from(argument));
        }
    }
    Ok(Start::Window(file))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(arguments: &[&str]) -> Result<Start, String> {
        parse(arguments.iter().map(OsString::from))
    }

    #[test]
    fn options_are_not_file_names() {
        let file = |name: &str| Ok(Start::Window(Some(name.into())));
        assert_eq!(start(&[]), Ok(Start::Window(None)));
        assert_eq!(start(&["a.crb"]), file("a.crb"));
        assert_eq!(start(&["--help"]), Ok(Start::Help));
        assert_eq!(start(&["-V"]), Ok(Start::Version));
        assert_eq!(start(&["--", "--help"]), file("--help"));
        assert!(start(&["--hlep"]).unwrap_err().contains("--hlep"));
        assert!(start(&["a.crb", "b.crb"]).is_err());
    }
}
