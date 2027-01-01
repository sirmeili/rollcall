//! Reading JSON as Python's `json` module does.
//!
//! When a body isn't JSON, the answer says at which character, and clients see that number. So
//! this finds a mistake at the same place as Python does, which serde_json doesn't. It also
//! takes what Python takes besides standard JSON: `NaN`, `Infinity` and `-Infinity`, and an
//! escape for half of a surrogate pair.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

/// A value in the body.
#[derive(Debug, PartialEq)]
pub enum Json {
    Null,
    Flag(bool),
    /// As it was written.
    Number(String),
    Text(String),
    /// A text with half of a surrogate pair, which is no character.
    BrokenText,
    List(Vec<Json>),
    /// Each name once, in the order in which they were first given.
    Object(Vec<(String, Json)>),
}

/// Why a body can't be read.
#[derive(Debug, PartialEq)]
pub enum Mistake {
    /// It isn't JSON from this character on.
    At(usize),
    /// It isn't UTF-8, or it is JSON that nobody means: a very long number, or very many lists
    /// in each other.
    Unreadable,
}

/// Python reads no whole number with more digits.
const MOST_DIGITS: usize = 4300;
/// How deep lists and objects may be in each other, so reading them can't use up the stack.
const DEEPEST: usize = 200;

pub fn parse(body: &[u8]) -> Result<Json, Mistake> {
    let text = std::str::from_utf8(body).map_err(|_| Mistake::Unreadable)?;
    // Some Windows programs start a text with this invisible character.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut reader = Reader {
        text,
        at: 0,
        depth: 0,
    };
    reader.whole().map_err(|mistake| match mistake {
        Mistake::At(byte) => Mistake::At(text[..byte].chars().count()),
        other => other,
    })
}

struct Reader<'a> {
    text: &'a str,
    /// The byte where the next character starts. A mistake is at such a byte too, until `parse`
    /// counts the characters before it.
    at: usize,
    depth: usize,
}

impl Reader<'_> {
    fn whole(&mut self) -> Result<Json, Mistake> {
        self.skip_spaces();
        let value = self.value()?;
        self.skip_spaces();
        if self.at < self.text.len() {
            return Err(Mistake::At(self.at));
        }
        Ok(value)
    }

    fn next(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    /// Move past `character` if it is next.
    fn takes(&mut self, character: char) -> bool {
        let found = self.next() == Some(character);
        self.at += if found { character.len_utf8() } else { 0 };
        found
    }

    /// Move past `word` if it is next.
    fn takes_word(&mut self, word: &str) -> bool {
        let found = self.text[self.at..].starts_with(word);
        self.at += if found { word.len() } else { 0 };
        found
    }

    fn takes_digits(&mut self) -> usize {
        let start = self.at;
        while self.next().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        self.at - start
    }

    fn skip_spaces(&mut self) {
        while let Some(' ' | '\t' | '\n' | '\r') = self.next() {
            self.at += 1;
        }
    }

    fn value(&mut self) -> Result<Json, Mistake> {
        const WORDS: [&str; 3] = ["NaN", "Infinity", "-Infinity"];
        match self.next() {
            Some('"') => return Ok(self.text()?.map_or(Json::BrokenText, Json::Text)),
            Some('[') => return self.nested(Self::list),
            Some('{') => return self.nested(Self::object),
            _ => {}
        }
        for (word, value) in [
            ("null", Json::Null),
            ("true", Json::Flag(true)),
            ("false", Json::Flag(false)),
        ] {
            if self.takes_word(word) {
                return Ok(value);
            }
        }
        if let Some(word) = WORDS.into_iter().find(|word| self.takes_word(word)) {
            return Ok(Json::Number(word.to_owned()));
        }
        self.number()
    }

    fn nested(&mut self, read: fn(&mut Self) -> Result<Json, Mistake>) -> Result<Json, Mistake> {
        if self.depth == DEEPEST {
            return Err(Mistake::Unreadable);
        }
        self.depth += 1;
        self.at += 1;
        self.skip_spaces();
        let value = read(self)?;
        self.depth -= 1;
        Ok(value)
    }

    /// From after the `[`.
    fn list(&mut self) -> Result<Json, Mistake> {
        let mut items = Vec::new();
        if self.takes(']') {
            return Ok(Json::List(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_spaces();
            if self.takes(']') {
                return Ok(Json::List(items));
            }
            self.must_take(',')?;
        }
    }

    /// From after the `{`.
    fn object(&mut self) -> Result<Json, Mistake> {
        // Each with its place. Looking through a list for a name that was given before would take
        // very long in an object with very many.
        let mut fields: HashMap<String, (usize, Json)> = HashMap::new();
        if self.takes('}') {
            return Ok(Json::Object(Vec::new()));
        }
        loop {
            if self.next() != Some('"') {
                return Err(Mistake::At(self.at));
            }
            let name = self.text()?.unwrap_or_default();
            self.skip_spaces();
            self.must_take(':')?;
            let value = self.value()?;
            // The last value of a name that is given twice counts.
            let place = fields.len();
            match fields.entry(name) {
                Entry::Occupied(mut known) => known.get_mut().1 = value,
                Entry::Vacant(new) => {
                    new.insert((place, value));
                }
            }
            self.skip_spaces();
            if self.takes('}') {
                return Ok(Json::Object(in_order(fields)));
            }
            self.must_take(',')?;
        }
    }

    /// Move past `character` and the spaces after it.
    fn must_take(&mut self, character: char) -> Result<(), Mistake> {
        if !self.takes(character) {
            return Err(Mistake::At(self.at));
        }
        self.skip_spaces();
        Ok(())
    }

    /// The longest number from here: in `01`, that is `0`.
    fn number(&mut self) -> Result<Json, Mistake> {
        let start = self.at;
        self.takes('-');
        let digits = if self.takes('0') {
            1
        } else {
            self.takes_digits()
        };
        if digits == 0 {
            return Err(Mistake::At(start));
        }
        let mut end = self.at;
        if self.takes('.') && self.takes_digits() > 0 {
            end = self.at;
        }
        self.at = end;
        if self.takes('e') || self.takes('E') {
            let _ = self.takes('+') || self.takes('-');
            if self.takes_digits() > 0 {
                end = self.at;
            }
        }
        self.at = end;
        let number = self.text[start..end].to_owned();
        let whole = !number.contains(['.', 'e', 'E']);
        if whole && digits > MOST_DIGITS {
            return Err(Mistake::Unreadable);
        }
        Ok(Json::Number(number))
    }

    /// From the opening quote. None if it has half of a surrogate pair.
    fn text(&mut self) -> Result<Option<String>, Mistake> {
        let start = self.at;
        self.at += 1;
        // As UTF-16, in which the escapes are written.
        let mut text: Vec<u16> = Vec::new();
        loop {
            let next = self.next().ok_or(Mistake::At(start))?;
            match next {
                '"' => {
                    self.at += 1;
                    return Ok(String::from_utf16(&text).ok());
                }
                '\\' => text.push(self.escape(start)?),
                '\0'..='\u{1f}' => return Err(Mistake::At(self.at)),
                _ => {
                    self.at += next.len_utf8();
                    text.extend_from_slice(next.encode_utf16(&mut [0; 2]));
                }
            }
        }
    }

    /// From the backslash, in the text that starts at `start`.
    fn escape(&mut self, start: usize) -> Result<u16, Mistake> {
        let backslash = self.at;
        self.at += 1;
        let escaped = self.next().ok_or(Mistake::At(start))?;
        let character = match escaped {
            '"' | '\\' | '/' => escaped,
            'b' => '\u{8}',
            'f' => '\u{c}',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'u' => return self.four_digits(),
            _ => return Err(Mistake::At(backslash)),
        };
        self.at += 1;
        // Every one of them is ASCII.
        Ok(character as u16)
    }

    /// From the `u` in `\u00e9`.
    fn four_digits(&mut self) -> Result<u16, Mistake> {
        let mistake = Mistake::At(self.at);
        let digits: Option<Vec<u32>> = (1..=4)
            .map(|ahead| {
                let digit = self.text.as_bytes().get(self.at + ahead)?;
                char::from(*digit).to_digit(16)
            })
            .collect();
        let Some(digits) = digits else {
            return Err(mistake);
        };
        self.at += 5;
        // Four digits always fit.
        Ok(digits
            .iter()
            .fold(0, |number, digit| number * 16 + *digit as u16))
    }
}

fn in_order(fields: HashMap<String, (usize, Json)>) -> Vec<(String, Json)> {
    let mut fields: Vec<_> = fields.into_iter().collect();
    fields.sort_unstable_by_key(|(_, (place, _))| *place);
    let fields = fields.into_iter();
    fields.map(|(name, (_, value))| (name, value)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// tests/writing.rs has what Python makes of more bodies.
    #[test]
    fn values_of_every_kind_are_read() {
        let text = |text: &str| Json::Text(text.to_owned());
        let number = |number: &str| Json::Number(number.to_owned());
        for (body, value) in [
            ("null", Json::Null),
            (" true\n", Json::Flag(true)),
            ("-0.5E+10", number("-0.5E+10")),
            ("-Infinity", number("-Infinity")),
            (r#""\u00e9\ud83d\udd11/\/""#, text("é🔑//")),
            (r#""\ud83d""#, Json::BrokenText),
            ("[ ]", Json::List(vec![])),
            (
                "[1 , []]",
                Json::List(vec![number("1"), Json::List(vec![])]),
            ),
            (
                r#"{"b":1,"a":2,"b":3}"#,
                Json::Object(vec![
                    ("b".to_owned(), number("3")),
                    ("a".to_owned(), number("2")),
                ]),
            ),
        ] {
            assert_eq!(parse(body.as_bytes()), Ok(value), "{body}");
        }
    }

    #[test]
    fn a_mistake_is_at_a_character_and_not_a_byte() {
        for (body, character) in [
            (r#"{"é🔑": x}"#, 7),
            (r#"["é", "🔑" 1]"#, 10),
            ("[\"é\n\"]", 3),
            (r#"["é\x"]"#, 3),
            (r#"["é\u00é9"]"#, 4),
            (r#"["é", "🔑"#, 6),
            ("[1] é", 4),
        ] {
            assert_eq!(
                parse(body.as_bytes()),
                Err(Mistake::At(character)),
                "{body}"
            );
        }
    }

    #[test]
    fn what_nobody_means_is_refused() {
        let nested = |depth: usize| "[".repeat(depth) + &"]".repeat(depth);
        assert!(parse(nested(DEEPEST).as_bytes()).is_ok());
        // Beside each other isn't deeper.
        let beside = format!("[{}]", ["[]"; 2 * DEEPEST].join(","));
        assert!(parse(beside.as_bytes()).is_ok());
        assert_eq!(
            parse(nested(DEEPEST + 1).as_bytes()),
            Err(Mistake::Unreadable)
        );
        assert!(parse("1".repeat(MOST_DIGITS).as_bytes()).is_ok());
        let long = "1".repeat(MOST_DIGITS + 1);
        assert_eq!(parse(long.as_bytes()), Err(Mistake::Unreadable));
        assert!(parse(format!("{long}.0").as_bytes()).is_ok());
        assert_eq!(parse(b"\"\xff\""), Err(Mistake::Unreadable));
    }
}
