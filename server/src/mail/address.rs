//! Reading the from address, which may have a name, as Python's `email.utils.parseaddr` reads
//! one: with all that old emails could have in it, such as comments, routes and groups.

use crate::accounts::is_address;

/// What separates the words of an address.
pub const SPECIAL: &str = "()<>@,:;.\"[]";
const SPACES: &str = " \t\r\n";

/// An email address, and the name of whoever has it, which may be empty.
#[derive(Clone, Debug, PartialEq)]
pub struct Mailbox {
    pub name: String,
    pub address: String,
}

impl Mailbox {
    /// The one address in a text such as `RollCall <rollcall@example.com>`.
    pub fn read(text: &str) -> Option<Self> {
        if !has_whole_comments(text) {
            return None;
        }
        let mut reader = Reader {
            text: text.chars().collect(),
            at: 0,
            comments: Vec::new(),
        };
        let mut found = Vec::new();
        while reader.next().is_some() {
            found.push(reader.mailboxes());
        }
        // Something that is no address counts as one, so that nothing is overlooked.
        let is_one = found.iter().map(|some| some.len().max(1)).sum::<usize>() == 1;
        let mailbox = found.into_iter().flatten().next().filter(|_| is_one)?;
        (!mailbox.address.contains('[') && is_address(&mailbox.address)).then_some(mailbox)
    }
}

/// Whether every parenthesis outside quotes has its other half.
fn has_whole_comments(text: &str) -> bool {
    let mut open = 0;
    let mut is_quoted = false;
    let mut characters = text.chars();
    // A quote that never ends is none, so what is after it counts.
    let mut open_at_quote = (0, true);
    let mut is_whole = true;
    while let Some(character) = characters.next() {
        match character {
            '\\' => {
                characters.next();
            }
            '"' => {
                if is_quoted {
                    (open, is_whole) = open_at_quote;
                } else {
                    open_at_quote = (open, is_whole);
                }
                is_quoted = !is_quoted;
            }
            '(' => open += 1,
            ')' => {
                open -= 1;
                is_whole &= open >= 0;
            }
            _ => {}
        }
    }
    is_whole && open == 0
}

struct Reader {
    text: Vec<char>,
    at: usize,
    comments: Vec<String>,
}

impl Reader {
    fn next(&self) -> Option<char> {
        self.text.get(self.at).copied()
    }

    /// Go past spaces and comments. Gives the spaces that weren't the end of a line.
    fn skip(&mut self) -> String {
        let mut spaces = String::new();
        while let Some(next) = self.next() {
            if SPACES.contains(next) {
                if !"\r\n".contains(next) {
                    spaces.push(next);
                }
                self.at += 1;
            } else if next == '(' {
                let comment = self.comment();
                self.comments.push(comment);
            } else {
                break;
            }
        }
        spaces
    }

    /// The next address, or all those of a group.
    fn mailboxes(&mut self) -> Vec<Mailbox> {
        self.comments.clear();
        self.skip();
        let (start, comments) = (self.at, self.comments.clone());
        let phrase = self.phrase();
        self.skip();
        let named = |name: String, address: String| vec![Mailbox { name, address }];
        let mut found = Vec::new();
        match self.next() {
            Some('.' | '@') => {
                // It was no name but the address itself.
                (self.at, self.comments) = (start, comments);
                let address = self.address();
                found = named(self.comments.join(" "), address);
            }
            Some(':') => {
                self.at += 1;
                while self.next().is_some() {
                    self.skip();
                    if self.next() == Some(';') {
                        self.at += 1;
                        break;
                    }
                    found.extend(self.mailboxes());
                }
            }
            Some('<') => {
                let address = self.address_in_angles();
                let mut name = phrase.join(" ");
                if !self.comments.is_empty() {
                    name = format!("{name} ({})", self.comments.join(" "));
                }
                found = named(name, address);
            }
            next => {
                if let Some(first) = phrase.into_iter().next() {
                    found = named(self.comments.join(" "), first);
                } else if next.is_some_and(|next| SPECIAL.contains(next)) {
                    self.at += 1;
                }
            }
        }
        self.skip();
        if self.next() == Some(',') {
            self.at += 1;
        }
        found
    }

    /// The address between `<` and `>`, without the route that may be before it.
    fn address_in_angles(&mut self) -> String {
        self.at += 1;
        self.skip();
        let mut is_route = false;
        while let Some(next) = self.next() {
            if is_route {
                self.domain();
                is_route = false;
            } else if next == '>' {
                self.at += 1;
                break;
            } else if next == '@' {
                self.at += 1;
                is_route = true;
            } else if next == ':' {
                self.at += 1;
            } else {
                let address = self.address();
                self.at += 1;
                return address;
            }
            self.skip();
        }
        String::new()
    }

    fn address(&mut self) -> String {
        let mut parts: Vec<String> = Vec::new();
        let without_last_spaces = |parts: &mut Vec<String>| {
            if parts.last().is_some_and(|last| last.trim().is_empty()) {
                parts.pop();
            }
        };
        self.skip();
        while let Some(next) = self.next() {
            if next == '.' {
                without_last_spaces(&mut parts);
                parts.push(".".to_owned());
                self.at += 1;
                self.skip();
                continue;
            }
            if next == '"' {
                let text = self.quoted().replace('\\', "\\\\").replace('"', "\\\"");
                parts.push(format!("\"{text}\""));
            } else if is_end_of_word(next) {
                without_last_spaces(&mut parts);
                break;
            } else {
                parts.push(self.word(is_end_of_word));
            }
            let spaces = self.skip();
            if !spaces.is_empty() {
                parts.push(spaces);
            }
        }
        if self.next() != Some('@') {
            return parts.concat();
        }
        self.at += 1;
        self.skip();
        match self.domain() {
            domain if domain.is_empty() => domain,
            domain => format!("{}@{domain}", parts.concat()),
        }
    }

    /// Empty if there is another `@` in it.
    fn domain(&mut self) -> String {
        let mut domain = String::new();
        while let Some(next) = self.next() {
            match next {
                ' ' | '\t' => self.at += 1,
                '(' => {
                    let comment = self.comment();
                    self.comments.push(comment);
                }
                '[' => {
                    let address = self.up_to("]\r", false);
                    domain.push_str(&format!("[{address}]"));
                }
                '.' => {
                    self.at += 1;
                    domain.push('.');
                }
                '@' => return String::new(),
                _ if is_end_of_word(next) => break,
                _ => domain.push_str(&self.word(is_end_of_word)),
            }
        }
        domain
    }

    /// The words of a name.
    fn phrase(&mut self) -> Vec<String> {
        let is_end = |next: char| next != '.' && is_end_of_word(next);
        let mut words = Vec::new();
        while let Some(next) = self.next() {
            if SPACES.contains(next) {
                self.at += 1;
            } else if next == '"' {
                words.push(self.quoted());
            } else if next == '(' {
                let comment = self.comment();
                self.comments.push(comment);
            } else if is_end(next) {
                break;
            } else {
                words.push(self.word(is_end));
            }
        }
        words
    }

    fn word(&mut self, is_end: impl Fn(char) -> bool) -> String {
        let mut word = String::new();
        while let Some(next) = self.next().filter(|next| !is_end(*next)) {
            word.push(next);
            self.at += 1;
        }
        word
    }

    fn quoted(&mut self) -> String {
        self.up_to("\"\r", false)
    }

    fn comment(&mut self) -> String {
        self.up_to(")\r", true)
    }

    /// The text after the character here and up to one of `ends`, without the backslashes that
    /// stand before a character.
    fn up_to(&mut self, ends: &str, may_have_comments: bool) -> String {
        let mut text = String::new();
        self.at += 1;
        while let Some(next) = self.next() {
            if may_have_comments && next == '(' {
                text.push_str(&self.comment());
                continue;
            }
            self.at += 1;
            if ends.contains(next) {
                break;
            }
            if next != '\\' {
                text.push(next);
            } else if let Some(escaped) = self.next() {
                text.push(escaped);
                self.at += 1;
            }
        }
        text
    }
}

fn is_end_of_word(character: char) -> bool {
    SPECIAL.contains(character) || SPACES.contains(character)
}
