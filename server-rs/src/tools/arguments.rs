//! Command lines read by the rules of Python's `argparse`, which the tools used: the same
//! shortened options, the same messages, and the usage before a mistake.

use std::process::ExitCode;

use crate::python::repr_text;

const BAD_ARGUMENTS: u8 = 2;

/// One command, such as `rc-sim scan`.
pub struct Command {
    /// What it is run as.
    pub name: &'static str,
    /// What `--help` prints. It starts with the usage, up to the first empty line.
    pub help: &'static str,
    pub options: &'static [Opt],
    /// The arguments that aren't options, if there are any.
    pub positional: Option<Positional>,
}

pub struct Opt {
    pub name: &'static str,
    pub takes: Takes,
    pub required: bool,
}

/// Says what is wrong with a value, such as `invalid float value: 'x'`.
type Check = fn(&str) -> Result<(), String>;

pub enum Takes {
    Nothing,
    One(Check),
    /// Everything up to the next option.
    Any,
}

pub struct Positional {
    pub name: &'static str,
    /// One or more, or exactly one.
    pub several: bool,
}

/// Why a command isn't run.
#[derive(Debug, PartialEq)]
pub enum Stop {
    /// Help was asked for: this is it.
    Help(&'static str),
    /// The whole text for a mistake.
    Mistake(String),
}

impl Stop {
    pub fn tell(&self) -> ExitCode {
        match self {
            Self::Help(text) => {
                print!("{text}");
                ExitCode::SUCCESS
            }
            Self::Mistake(text) => {
                eprint!("{text}");
                ExitCode::from(BAD_ARGUMENTS)
            }
        }
    }
}

/// The values that were given.
#[derive(Debug, Default)]
pub struct Arguments {
    pub positional: Vec<String>,
    options: Vec<(&'static str, Vec<String>)>,
    /// What no option or argument took.
    unrecognized: Vec<String>,
}

impl Arguments {
    /// The value of an option that takes one. The last wins, if it was given more than once.
    pub fn one(&self, name: &str) -> Option<&str> {
        self.all(name).first().map(String::as_str)
    }

    pub fn all(&self, name: &str) -> &[String] {
        let given = self.options.iter().rfind(|(option, _)| *option == name);
        given.map_or(&[], |(_, values)| values)
    }

    pub fn has(&self, name: &str) -> bool {
        self.options.iter().any(|(option, _)| *option == name)
    }
}

impl Command {
    pub fn parse(&self, arguments: &[String]) -> Result<Arguments, Stop> {
        let given = self.read(arguments)?;
        self.no_unrecognized(&given.unrecognized)?;
        Ok(given)
    }

    fn read(&self, arguments: &[String]) -> Result<Arguments, Stop> {
        let mut given = Arguments::default();
        let (arguments, after_dashes) = split_at_dashes(arguments);
        let mut rest = arguments;
        while let Some((argument, after)) = rest.split_first() {
            if !looks_like_option(argument) {
                let values = up_to_next_option(rest);
                self.take_positional(values, &mut given);
                rest = &rest[values.len()..];
                continue;
            }
            rest = after;
            let (name, value) = match argument.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (argument.as_str(), None),
            };
            if name == "-h" {
                return Err(Stop::Help(self.help));
            }
            let Some(option) = self.find(name, argument)? else {
                given.unrecognized.push(argument.clone());
                continue;
            };
            let refuse =
                |problem: String| self.mistake(&format!("argument {}: {problem}", option.name));
            let values = match (&option.takes, value) {
                (Takes::Nothing, None) if option.name == HELP.name => {
                    return Err(Stop::Help(self.help));
                }
                (Takes::Nothing, None) => vec![],
                (Takes::Nothing, Some(value)) => {
                    let value = repr_text(&value);
                    return Err(refuse(format!("ignored explicit argument {value}")));
                }
                (_, Some(value)) => vec![value],
                (Takes::One(_), None) => {
                    let value = up_to_next_option(rest).first();
                    let value = value.ok_or_else(|| refuse("expected one argument".to_owned()))?;
                    rest = &rest[1..];
                    vec![value.clone()]
                }
                (Takes::Any, None) => {
                    let values = up_to_next_option(rest);
                    rest = &rest[values.len()..];
                    values.to_vec()
                }
            };
            if let Takes::One(check) = option.takes {
                check(&values[0]).map_err(refuse)?;
            }
            given.options.push((option.name, values));
        }
        if !after_dashes.is_empty() {
            self.take_positional(after_dashes, &mut given);
        }
        self.no_missing(&given)?;
        Ok(given)
    }

    /// The positional argument takes what it can the first time; nothing takes the rest.
    fn take_positional(&self, values: &[String], given: &mut Arguments) {
        let taken = match &self.positional {
            Some(_) if !given.positional.is_empty() => 0,
            Some(positional) if positional.several => values.len(),
            Some(_) => 1,
            None => 0,
        };
        let (taken, left) = values.split_at(taken);
        given.positional.extend_from_slice(taken);
        given.unrecognized.extend_from_slice(left);
    }

    /// The option with this name, or the only one that starts with it.
    fn find(&self, name: &str, argument: &str) -> Result<Option<&Opt>, Stop> {
        let options = || std::iter::once(&HELP).chain(self.options);
        if let Some(option) = options().find(|option| option.name == name) {
            return Ok(Some(option));
        }
        let matching: Vec<&Opt> = options()
            .filter(|option| name.starts_with("--") && option.name.starts_with(name))
            .collect();
        match matching[..] {
            [] => Ok(None),
            [option] => Ok(Some(option)),
            _ => {
                let names: Vec<&str> = matching.iter().map(|option| option.name).collect();
                let names = names.join(", ");
                Err(self.mistake(&format!("ambiguous option: {argument} could match {names}")))
            }
        }
    }

    fn no_missing(&self, given: &Arguments) -> Result<(), Stop> {
        let options = self.options.iter();
        let options = options.filter(|option| option.required && !given.has(option.name));
        let positional = self.positional.iter();
        let positional = positional.filter(|_| given.positional.is_empty());
        // In the order that argparse has them in, for every command so far: options first.
        let missing: Vec<&str> = options
            .map(|option| option.name)
            .chain(positional.map(|positional| positional.name))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        let missing = missing.join(", ");
        Err(self.mistake(&format!("the following arguments are required: {missing}")))
    }

    fn no_unrecognized(&self, unrecognized: &[String]) -> Result<(), Stop> {
        if unrecognized.is_empty() {
            return Ok(());
        }
        let unrecognized = unrecognized.join(" ");
        Err(self.mistake(&format!("unrecognized arguments: {unrecognized}")))
    }

    fn mistake(&self, problem: &str) -> Stop {
        let usage = self.help.split("\n\n").next().unwrap_or_default();
        Stop::Mistake(format!("{usage}\n{}: error: {problem}\n", self.name))
    }
}

const HELP: Opt = Opt {
    name: "--help",
    takes: Takes::Nothing,
    required: false,
};

/// A tool with several commands, such as `rc-sim`.
pub struct Tool {
    /// Its name and help. It has no options but `--help`.
    pub itself: Command,
    /// Each command by the word that chooses it.
    pub commands: &'static [(&'static str, Command)],
}

impl Tool {
    /// The word for the chosen command, and what it was given.
    pub fn parse(&self, arguments: &[String]) -> Result<(&'static str, Arguments), Stop> {
        let command = arguments.iter().position(|word| !looks_like_option(word));
        let (before, after) = arguments.split_at(command.unwrap_or(arguments.len()));
        // Only --help can come before the command, so this finds that and what isn't recognized.
        let mut unrecognized = self.itself.read(before)?.unrecognized;
        let Some((word, arguments)) = after.split_first() else {
            return Err(self
                .itself
                .mistake("the following arguments are required: command"));
        };
        let chosen = self.commands.iter().find(|(name, _)| name == word);
        let Some((word, command)) = chosen else {
            let known: Vec<&str> = self.commands.iter().map(|(name, _)| *name).collect();
            let problem = invalid_choice(word, &known);
            return Err(self.itself.mistake(&format!("argument command: {problem}")));
        };
        let given = command.read(arguments)?;
        unrecognized.extend_from_slice(&given.unrecognized);
        self.itself.no_unrecognized(&unrecognized)?;
        Ok((word, given))
    }
}

pub fn anything(_: &str) -> Result<(), String> {
    Ok(())
}

pub fn invalid_choice(value: &str, known: &[&str]) -> String {
    let (value, known) = (repr_text(value), known.join(", "));
    format!("invalid choice: {value} (choose from {known})")
}

/// A number as Python's `float` reads it, for a time in seconds.
pub fn seconds(text: &str) -> Result<f64, String> {
    let number = text.trim().parse();
    number.map_err(|_| format!("invalid float value: {}", repr_text(text)))
}

pub fn port(text: &str) -> Result<i64, String> {
    let number = text.trim().parse();
    number.map_err(|_| format!("invalid int value: {}", repr_text(text)))
}

/// What is before and after a `--`, which says that no options follow.
fn split_at_dashes(arguments: &[String]) -> (&[String], &[String]) {
    match arguments.iter().position(|argument| argument == "--") {
        Some(at) => (&arguments[..at], &arguments[at + 1..]),
        None => (arguments, &[]),
    }
}

fn up_to_next_option(arguments: &[String]) -> &[String] {
    let next = arguments.iter().position(|word| looks_like_option(word));
    &arguments[..next.unwrap_or(arguments.len())]
}

/// A dash alone, a negative number or text with a space is a value, although it starts like an
/// option.
fn looks_like_option(argument: &str) -> bool {
    let Some(rest) = argument.strip_prefix('-') else {
        return false;
    };
    let (whole, part) = rest.split_once('.').unwrap_or(("", rest));
    let is_digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    let is_number = !part.is_empty() && is_digits(whole) && is_digits(part);
    let spaced = argument.contains(' ') && !argument.starts_with("--");
    !rest.is_empty() && !is_number && !spaced
}
