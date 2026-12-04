//! Help pages from plain data: for a program that declares its commands itself, without clap.
//!
//! A [`Help`] says what the program is, which commands it has and which options they take.
//! From that come the page a person reads, the compact reference an agent gets, the page of
//! one command, the error for a command that does not exist, and what Tab offers at a prompt.
//! Parsing stays with the program.

use crate::ctx::{self, BOLD, CYAN, RESET};
use crate::msg::{msg, Level};
use crate::text::{pad, width};

/// An option: its flags as they are typed, and what it does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opt {
    /// The flags, with the value if it takes one: `-p, --priority <n>`, `--all`, `-v`.
    pub flags: String,
    pub about: String,
    /// The value it has when it is not given, shown as `(default: 2)`.
    pub default: Option<String>,
    /// For an option of the program itself: it goes with the program run without a command,
    /// and is listed on the main page only, not on the page of every command.
    pub local: bool,
}

impl Opt {
    pub fn new(flags: impl Into<String>, about: impl Into<String>) -> Opt {
        Opt { flags: flags.into(), about: about.into(), default: None, local: false }
    }

    /// The value the option has when it is not given.
    pub fn default_value(mut self, value: impl Into<String>) -> Opt {
        self.default = Some(value.into());
        self
    }

    /// List it on the main page only: an option of the program itself, not of its commands.
    pub fn local(mut self) -> Opt {
        self.local = true;
        self
    }

    /// What Tab completes to: the long flag, or the short one when there is no long one.
    fn flag(&self) -> Option<&str> {
        let flags = || self.flags.split([',', ' ']).filter(|flag| flag.starts_with('-'));
        flags().find(|flag| flag.starts_with("--")).or_else(|| flags().next())
    }

    fn row(&self) -> (String, String) {
        let about = match &self.default {
            Some(default) => format!("{} (default: {default})", self.about),
            None => self.about.clone(),
        };
        (self.flags.clone(), about)
    }
}

/// A command: its name, its arguments, what it does, its options, and the commands inside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cmd {
    pub name: String,
    /// The arguments it takes, as a help page writes them: `<file> [more]...`.
    pub args: String,
    pub about: String,
    pub options: Vec<Opt>,
    /// Example command lines, shown on the command's own page.
    pub examples: Vec<String>,
    /// Commands inside this one: `add` inside `remote` is typed `remote add`.
    pub commands: Vec<Cmd>,
}

impl Cmd {
    pub fn new(name: impl Into<String>, about: impl Into<String>) -> Cmd {
        Cmd { name: name.into(), about: about.into(), ..Cmd::default() }
    }

    /// The arguments it takes: `<file> [more]...`.
    pub fn args(mut self, synopsis: impl Into<String>) -> Cmd {
        self.args = synopsis.into();
        self
    }

    pub fn option(mut self, option: Opt) -> Cmd {
        self.options.push(option);
        self
    }

    /// An example command line for the command's own page.
    pub fn example(mut self, line: impl Into<String>) -> Cmd {
        self.examples.push(line.into());
        self
    }

    /// A command inside this one.
    pub fn command(mut self, command: Cmd) -> Cmd {
        self.commands.push(command);
        self
    }
}

/// What a program is and what it can be told to do: the data its help pages are made from.
///
/// ```
/// use clikit::{Cmd, Help, Mode, Opt, Sink};
///
/// let page = Help::new("todo")
///     .version("1.0.0")
///     .about("A tiny todo list")
///     .command(
///         Cmd::new("add", "Add a task")
///             .args("<text>")
///             .option(Opt::new("-p, --priority <n>", "1 (high) to 3 (low)").default_value("2")),
///     )
///     .command(Cmd::new("list", "Show the tasks").option(Opt::new("-a, --all", "Include finished tasks")))
///     .option(Opt::new("-v, --verbose", "Say more"));
///
/// let sink = Sink::new(Mode::Agent);
/// sink.run(|| page.print());
/// assert_eq!(
///     sink.finish().out,
///     "todo 1.0.0 - A tiny todo list
/// usage: todo <command> [args]
/// commands:
///   add <text>  Add a task
///     -p, --priority <n>  1 (high) to 3 (low) (default: 2)
///   list  Show the tasks
///     -a, --all  Include finished tasks
/// options:
///   -v, --verbose  Say more
/// "
/// );
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Help {
    pub name: String,
    pub version: String,
    pub about: String,
    /// The arguments of a program without commands: `<file>...`.
    pub args: String,
    pub commands: Vec<Cmd>,
    /// Options that go with every command.
    pub options: Vec<Opt>,
}

impl Help {
    pub fn new(name: impl Into<String>) -> Help {
        Help { name: name.into(), ..Help::default() }
    }

    pub fn version(mut self, version: impl Into<String>) -> Help {
        self.version = version.into();
        self
    }

    pub fn about(mut self, about: impl Into<String>) -> Help {
        self.about = about.into();
        self
    }

    /// The arguments of a program without commands: `<file>...`.
    pub fn args(mut self, synopsis: impl Into<String>) -> Help {
        self.args = synopsis.into();
        self
    }

    pub fn command(mut self, command: Cmd) -> Help {
        self.commands.push(command);
        self
    }

    /// An option that goes with every command; make it [`local`](Opt::local()) when it belongs to
    /// the program run without a command.
    pub fn option(mut self, option: Opt) -> Help {
        self.options.push(option);
        self
    }

    /// The command at the end of `path`: `["remote", "add"]` is `add` inside `remote`.
    pub fn find(&self, path: &[&str]) -> Option<&Cmd> {
        let (first, rest) = path.split_first()?;
        let mut found = self.commands.iter().find(|command| command.name == *first)?;
        for name in rest {
            found = found.commands.iter().find(|command| command.name == *name)?;
        }
        Some(found)
    }

    /// The help page, on standard output: the whole reference in a few lines for an agent, a
    /// page with sections for a person.
    pub fn print(&self) {
        if ctx::is_agent() {
            return ctx::out(&self.agent());
        }
        let t = ctx::theme_out();
        let (bold, reset) = (t.c(BOLD), t.c(RESET));
        let heading = |title: &str| format!("\n{bold}{title}{reset}\n");
        let mut text = format!("{bold}{}{reset}{}{}\n", self.name, lead(" ", &self.version), lead(" - ", &self.about));
        text.push_str(&heading("USAGE"));
        if self.commands.is_empty() {
            let options = if self.options.is_empty() { "" } else { " [options]" };
            text.push_str(&format!("  {}{options}{}\n", self.name, lead(" ", &self.args)));
        } else {
            text.push_str(&format!("  {} <command> [options]\n", self.name));
            text.push_str(&heading("COMMANDS"));
            text.push_str(&columns(self.commands.iter().map(|c| (c.name.clone(), c.about.clone())).collect()));
        }
        if !self.options.is_empty() {
            text.push_str(&heading("OPTIONS"));
            text.push_str(&columns(self.options.iter().map(Opt::row).collect()));
        }
        ctx::out(&text);
    }

    /// The page of one command, named by its path: `["add"]`, or `["remote", "add"]` for a
    /// command inside another. Returns 0, or 2 after the error for a command that does not
    /// exist ([`Help::unknown`]). An empty path prints the main page.
    pub fn print_for(&self, path: &[&str]) -> i32 {
        if path.is_empty() {
            self.print();
            return 0;
        }
        let Some(command) = self.find(path) else {
            // Say which word is wrong, and what could stand in its place.
            let known = (1..path.len()).rev().find_map(|n| self.find(&path[..n]).map(|found| (n, found)));
            let (wrong, commands) = match known {
                Some((n, found)) => (path[n], &found.commands),
                None => (path[0], &self.commands),
            };
            return unknown(&self.name, commands, wrong);
        };
        if ctx::is_agent() {
            ctx::out(&self.agent_command(path, command));
            return 0;
        }
        let t = ctx::theme_out();
        let (bold, reset) = (t.c(BOLD), t.c(RESET));
        let heading = |title: &str| format!("\n{bold}{title}{reset}\n");
        let called = format!("{} {}", self.name, path.join(" "));
        let rows: Vec<(String, String)> =
            command.options.iter().chain(self.options.iter().filter(|option| !option.local)).map(Opt::row).collect();
        let mut text = format!("{bold}{called}{reset}{}\n", lead(" - ", &command.about));
        text.push_str(&heading("USAGE"));
        let options = if rows.is_empty() { "" } else { " [options]" };
        let args = match (command.args.is_empty(), command.commands.is_empty()) {
            (true, false) => " <command>".to_string(),
            _ => lead(" ", &command.args),
        };
        text.push_str(&format!("  {called}{options}{args}\n"));
        if !rows.is_empty() {
            text.push_str(&heading("OPTIONS"));
            text.push_str(&columns(rows));
        }
        if !command.commands.is_empty() {
            text.push_str(&heading("COMMANDS"));
            text.push_str(&columns(command.commands.iter().map(|c| (c.name.clone(), c.about.clone())).collect()));
        }
        if !command.examples.is_empty() {
            text.push_str(&heading("EXAMPLES"));
            command.examples.iter().for_each(|example| text.push_str(&format!("  {example}\n")));
        }
        ctx::out(&text);
        0
    }

    /// The error for a command that does not exist, on standard error, and the exit status
    /// that goes with it: 2. An agent gets the commands there are
    /// (`error: unknown command 'lst'; commands: add list`); a person gets a guess and a hint.
    pub fn unknown(&self, word: &str) -> i32 {
        unknown(&self.name, &self.commands, word)
    }

    /// What an agent gets for help: the whole reference in one page.
    pub fn agent(&self) -> String {
        let mut text = format!("{}{}{}\n", self.name, lead(" ", &self.version), lead(" - ", &self.about));
        if !self.commands.is_empty() {
            text.push_str(&format!("usage: {} <command> [args]\ncommands:\n", self.name));
            text.push_str(&command_lines(&self.commands, "", "  "));
        } else if !self.args.is_empty() {
            text.push_str(&format!("usage: {} {}\n", self.name, self.args));
        }
        if !self.options.is_empty() {
            text.push_str("options:\n");
            text.push_str(&option_lines(self.options.iter(), "  "));
        }
        text
    }

    /// What an agent gets for the help of one command, or `None` when there is no such command.
    pub fn agent_for(&self, path: &[&str]) -> Option<String> {
        self.find(path).map(|command| self.agent_command(path, command))
    }

    fn agent_command(&self, path: &[&str], command: &Cmd) -> String {
        let called = path.join(" ");
        let mut text = format!("{} {called}{}  {}\n", self.name, lead(" ", &command.args), command.about);
        text.push_str(&option_lines(command.options.iter(), "  "));
        text.push_str(&option_lines(self.options.iter().filter(|option| !option.local), "  "));
        command.examples.iter().for_each(|example| text.push_str(&format!("  e.g. {example}\n")));
        text.push_str(&command_lines(&command.commands, &format!("{called} "), "  "));
        text
    }

    /// What could come next on a command line, given the text before the cursor: a command
    /// for the first word (or the program's own options, when it starts with `-`), a command after `help`, the commands inside a command, and for a
    /// word that starts with `-` the options of the command, then those that go with every
    /// command, then `--help`. An [`Editor`](crate::Editor) keeps those that fit what is typed.
    ///
    /// ```
    /// use clikit::{Candidate, Cmd, Editor, Help, Opt};
    ///
    /// let page = Help::new("todo").command(Cmd::new("add", "Add a task").option(Opt::new("-p, --priority <n>", "")));
    /// assert_eq!(page.complete(""), ["add", "help", "exit"]);
    /// assert_eq!(page.complete("add -"), ["--priority", "--help"]);
    /// let words = |before: &str| page.complete(before).into_iter().map(Candidate::from).collect::<Vec<_>>();
    /// let _prompt = Editor::new().completer(words);
    /// ```
    pub fn complete(&self, before: &str) -> Vec<String> {
        let names = |commands: &[Cmd]| commands.iter().map(|command| command.name.clone()).collect::<Vec<_>>();
        let mut words: Vec<&str> = before.trim_start_matches(' ').split(' ').collect();
        let typing = words.pop().unwrap_or_default();
        words.retain(|word| !word.is_empty()); // more than one space between two words
        if words.is_empty() && typing.starts_with('-') {
            // Before any command: the options of the program itself.
            let own = self.options.iter().filter_map(Opt::flag).map(str::to_string);
            return own.chain(["--help".to_string()]).collect();
        }
        if words.is_empty() {
            return names(&self.commands).into_iter().chain(["help".to_string(), "exit".to_string()]).collect();
        }
        if words[0] == "help" {
            return names(&self.commands);
        }
        // Follow the commands that were typed, as deep as they go.
        let (mut commands, mut current, mut depth) = (&self.commands, None, 0);
        for word in &words {
            match commands.iter().find(|command| command.name == *word) {
                Some(command) => (commands, current, depth) = (&command.commands, Some(command), depth + 1),
                None => break,
            }
        }
        if !typing.starts_with('-') {
            // After commands only, the commands inside the last one; after anything else, nothing.
            return if depth == words.len() { names(commands) } else { Vec::new() };
        }
        let mut found = Vec::new();
        if let Some(command) = current {
            let all = command.options.iter().chain(self.options.iter().filter(|option| !option.local));
            found.extend(all.filter_map(Opt::flag).map(str::to_string));
        }
        found.push("--help".to_string());
        found
    }
}

/// `text` with `before` in front of it, or nothing when there is no text.
fn lead(before: &str, text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else {
        format!("{before}{text}")
    }
}

/// `  -p, --priority <n>  What it does (default: 2)` lines.
fn option_lines<'a>(options: impl Iterator<Item = &'a Opt>, indent: &str) -> String {
    let mut text = String::new();
    for option in options {
        let (flags, about) = option.row();
        text.push_str(&format!("{indent}{flags}  {about}\n"));
    }
    text
}

/// One line per command, each followed by its options; commands inside commands come after
/// their parent, with its name in front.
fn command_lines(commands: &[Cmd], prefix: &str, indent: &str) -> String {
    let mut text = String::new();
    for command in commands {
        let name = format!("{prefix}{}", command.name);
        text.push_str(&format!("{indent}{name}{}  {}\n", lead(" ", &command.args), command.about));
        text.push_str(&option_lines(command.options.iter(), &format!("{indent}  ")));
        text.push_str(&command_lines(&command.commands, &format!("{name} "), indent));
    }
    text
}

/// Two columns for people: the left one in colour and padded to its longest.
fn columns(rows: Vec<(String, String)>) -> String {
    let t = ctx::theme_out();
    let wide = rows.iter().map(|(left, _)| width(left)).max().unwrap_or(0);
    let mut text = String::new();
    for (left, right) in rows.iter().filter(|(left, _)| !left.is_empty()) {
        text.push_str(&format!("  {}{}{}  {right}\n", t.c(CYAN), pad(left, wide), t.c(RESET)));
    }
    text
}

fn unknown(program: &str, commands: &[Cmd], word: &str) -> i32 {
    if ctx::is_agent() {
        let names: Vec<&str> = commands.iter().map(|command| command.name.as_str()).collect();
        msg(Level::Error, &format!("unknown command '{word}'; commands: {}", names.join(" ")));
        return 2;
    }
    // The last command that starts with what was typed, else the first with the same first letter.
    let mut guess: Option<&str> = None;
    for command in commands {
        let name = command.name.as_str();
        let same_start = word.chars().next().is_some_and(|first| name.starts_with(first));
        if name.starts_with(word) || (guess.is_none() && same_start) {
            guess = Some(name);
        }
    }
    let meant = guess.map(|guess| format!(". Did you mean '{guess}'?")).unwrap_or_default();
    msg(Level::Error, &format!("unknown command '{word}'{meant}"));
    crate::msg::hint(format!("Run '{program} help' to see every command."));
    2
}
