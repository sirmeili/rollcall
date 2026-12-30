//! Named values from the environment and from a `.env` file, by the rules the Python server uses
//! (pydantic-settings, with python-dotenv for the file).

use std::env;
use std::fs;

const FILE: &str = ".env";

pub struct Variables {
    environment: Vec<(String, String)>,
    file: Vec<(String, String)>,
}

impl Variables {
    /// This process's environment, and the `.env` file in its folder, if there is one.
    pub fn read() -> Self {
        let environment: Vec<(String, String)> = env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
            .collect();
        // Without the file, or permission to read it, the Python server uses the environment too.
        let file = fs::read_to_string(FILE).unwrap_or_default();
        let file = parse_file(&file, &environment);
        Self { environment, file }
    }

    /// This environment, and the text of a `.env` file. For tests.
    pub fn new(environment: &[(&str, &str)], file: &str) -> Self {
        let environment: Vec<(String, String)> = environment
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        let file = parse_file(file, &environment);
        Self { environment, file }
    }

    /// The value of a setting, whose name may be in any case. The environment wins over the file.
    pub fn get(&self, name: &str) -> Option<String> {
        let named = |variables: &[(String, String)]| {
            variables
                .iter()
                .rfind(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.clone())
        };
        named(&self.environment).or_else(|| named(&self.file))
    }

    pub fn get_or(&self, name: &str, default: &str) -> String {
        self.get(name).unwrap_or(default.to_owned())
    }

    /// The value of a variable in the environment only, by its exact name.
    pub fn in_environment(&self, name: &str) -> Option<String> {
        lookup(&self.environment, name)
    }
}

fn lookup(variables: &[(String, String)], name: &str) -> Option<String> {
    let found = variables.iter().rfind(|(key, _)| key == name)?;
    Some(found.1.clone())
}

/// The names and values in a `.env` file. A line that makes no sense is skipped.
fn parse_file(text: &str, environment: &[(String, String)]) -> Vec<(String, String)> {
    let mut found = Vec::new();
    // Some Windows editors start a file with this invisible character.
    let mut rest = text.trim_start_matches('\u{feff}').trim_start();
    while !rest.is_empty() {
        let (name, after_name) = parse_name(rest);
        let (value, after) = match after_name.trim_start_matches(SPACES).strip_prefix('=') {
            Some(value) => parse_value(value),
            None => (None, after_name),
        };
        let (left_over, next_line) = split_line(after);
        // After a quoted value, only a comment may follow.
        let left_over = left_over.trim();
        let complete = left_over.is_empty() || left_over.starts_with('#');
        if let (Some(value), false, true) = (value, name.is_empty(), complete) {
            let value = with_variables(&value, environment, &found);
            found.push((name.to_owned(), value));
        }
        rest = next_line.trim_start();
    }
    found
}

const SPACES: [char; 2] = [' ', '\t'];

/// Up to the end of the line, and from there.
fn split_line(text: &str) -> (&str, &str) {
    text.split_at(text.find(['\r', '\n']).unwrap_or(text.len()))
}

/// The name at the start of a line, which may have `export` before it and quotes around it, and
/// the text after it. The name is empty if there is none, as in a comment.
fn parse_name(line: &str) -> (&str, &str) {
    let line = match line.strip_prefix("export") {
        Some(rest) if rest.starts_with(SPACES) => rest.trim_start_matches(SPACES),
        _ => line,
    };
    if let Some((name, after)) = line
        .strip_prefix('\'')
        .and_then(|rest| rest.split_once('\''))
    {
        return (name, after);
    }
    let end = line.find(|c: char| c == '=' || c == '#' || c.is_whitespace());
    line.split_at(end.unwrap_or(line.len()))
}

/// The value after the `=`, and the text after it. None if its closing quote is missing.
fn parse_value(text: &str) -> (Option<String>, &str) {
    let start = text.trim_start_matches(SPACES);
    match start.chars().next() {
        // A quoted value may go on over several lines.
        Some(quote @ ('"' | '\'')) => match quoted(&start[1..], quote) {
            Some((value, after)) => (Some(value), after),
            None => (None, start),
        },
        // Only a comment.
        Some('#') if start.len() < text.len() => (Some(String::new()), start),
        _ => {
            let (value, after) = split_line(start);
            (Some(without_comment(value).to_owned()), after)
        }
    }
}

/// The text up to the closing quote, and the text after it.
fn quoted(text: &str, quote: char) -> Option<(String, &str)> {
    let mut value = String::new();
    let mut characters = text.chars();
    loop {
        let character = characters.next()?;
        if character == quote {
            return Some((value, characters.as_str()));
        }
        if character != '\\' {
            value.push(character);
            continue;
        }
        let escaped = characters.next()?;
        match escaped {
            '\\' | '\'' => value.push(escaped),
            '"' if quote == '"' => value.push('"'),
            'n' if quote == '"' => value.push('\n'),
            'r' if quote == '"' => value.push('\r'),
            't' if quote == '"' => value.push('\t'),
            // Any other backslash is only a backslash.
            _ => value.extend(['\\', escaped]),
        }
    }
}

/// An unquoted value ends at a `#` that follows a space.
fn without_comment(value: &str) -> &str {
    let comment = value
        .char_indices()
        .find(|(at, c)| *c == '#' && value[..*at].ends_with(char::is_whitespace));
    value[..comment.map_or(value.len(), |(at, _)| at)].trim_end()
}

/// The value with each `${NAME}` or `${NAME:-default}` replaced. The file's earlier lines win
/// over the environment.
fn with_variables(
    value: &str,
    environment: &[(String, String)],
    file: &[(String, String)],
) -> String {
    let mut result = String::new();
    let mut rest = value;
    while let Some((before, after)) = rest.split_once("${") {
        let Some((inside, after)) = after.split_once('}') else {
            break;
        };
        let (name, default) = inside.split_once(":-").unwrap_or((inside, ""));
        let found = lookup(file, name).or_else(|| lookup(environment, name));
        result.push_str(before);
        result.push_str(&found.unwrap_or(default.to_owned()));
        rest = after;
    }
    result + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_wins_and_names_may_be_in_any_case() {
        let variables = Variables::new(&[("Tz", "UTC"), ("EMPTY", "")], "TZ=a\nempty=b\nOnly=c");

        assert_eq!(variables.get("TZ").as_deref(), Some("UTC"));
        assert_eq!(variables.get("EMPTY").as_deref(), Some(""));
        assert_eq!(variables.get("ONLY").as_deref(), Some("c"));
        assert_eq!(variables.get("NONE"), None);
        assert_eq!(variables.in_environment("TZ"), None);
        assert_eq!(variables.in_environment("Tz").as_deref(), Some("UTC"));
    }

    /// What python-dotenv 1.x makes of the same file.
    #[test]
    fn a_file_is_read_as_python_dotenv_reads_it() {
        let file = "\u{feff}# A comment = not a value\r\n\
                    PLAIN=a b#c   # comment\n\
                    \n\
                    export SPACED =  x  \n\
                    EMPTY=\n\
                    NOTHING\n\
                    COMMENT= # only\n\
                    SINGLE='it\\'s \\n # here' # comment\n\
                    DOUBLE=\"a \\\"b\\\"\\n\\q\"\n\
                    LINES='{\n  \"FAKE=1\": 2\n}'\n\
                    'QUOTED'=q\n\
                    JOINED=${PLAIN}/${HOME}/${NOT_SET:-d}/${NOT_SET}/$PLAIN/${\n\
                    UNCLOSED=\"abc\n\
                    A B=c\n\
                    TRAILING='a' b\n\
                    HASH=#a\n\
                    PLAIN=last";
        let variables = Variables::new(&[("HOME", "/root"), ("PLAIN", "no")], file);

        let expected = [
            ("PLAIN", "a b#c"),
            ("SPACED", "x"),
            ("EMPTY", ""),
            ("COMMENT", ""),
            ("SINGLE", "it's \\n # here"),
            ("DOUBLE", "a \"b\"\n\\q"),
            ("LINES", "{\n  \"FAKE=1\": 2\n}"),
            ("QUOTED", "q"),
            ("JOINED", "a b#c//root/d//$PLAIN/${"),
            ("HASH", "#a"),
            ("PLAIN", "last"),
        ];
        let expected = expected.map(|(name, value)| (name.to_owned(), value.to_owned()));
        assert_eq!(variables.file, expected);
    }
}
