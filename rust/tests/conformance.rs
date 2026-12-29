//! Runs the shared conformance cases (`../conformance/cases.txt`) against this crate.
//! The shell implementation runs the same file; see `SPEC.md` for the format.

use std::process::Command;

use clikit::testing::Session;
use clikit::{Cmd, Help, Live, Mode, Opt, Progress, PromptError, Task, Tasks};

/// What lasts from one call of a case to the next: the progress bar, the group of tasks with
/// its tasks by name, the block that is redrawn in place, and the program the help pages are
/// about, with the command that was declared last.
#[derive(Default)]
struct Running {
    bar: Option<Progress>,
    group: Option<(Tasks, Vec<(String, Task)>)>,
    live: Option<Live>,
    page: Help,
    command: Option<usize>,
}

impl Running {
    /// The task of that name. A name not seen before joins the group, and without a group
    /// one called "Total" starts, as in the shell.
    fn task(&mut self, name: &str) -> Task {
        let (tasks, named) = self.group.get_or_insert_with(|| (Tasks::new("Total"), Vec::new()));
        if let Some((_, task)) = named.iter().find(|(known, _)| known == name) {
            return task.clone();
        }
        let task = tasks.add(name, 1);
        named.push((name.to_string(), task.clone()));
        task
    }
}

#[derive(Default)]
struct Case {
    line: usize,
    mode: String,
    name: String,
    env: Vec<(String, String)>,
    calls: Vec<String>,
    stdin: String,
    out: String,
    err: String,
    status: i32,
}

/// `\e` `\t` `\r` `\s` `\b` are escapes; a trailing `\c` means "no newline after this line".
fn decode(text: &str) -> String {
    let text = text.replace("\\e", "\x1b").replace("\\t", "\t").replace("\\r", "\r").replace("\\s", " ");
    let text = text.replace("\\b", "\x7f");
    match text.strip_suffix("\\c") {
        Some(open) => open.to_string(),
        None => text + "\n",
    }
}

/// In a call, `\e` `\t` `\n` `\r` `\b` are the characters themselves: escape, tab, line feed,
/// carriage return and DEL. `\u{202E}` is the character with that number.
fn in_call(text: &str) -> String {
    let text = text.replace("\\e", "\x1b").replace("\\t", "\t").replace("\\n", "\n");
    let mut text = text.replace("\\r", "\r").replace("\\b", "\x7f");
    while let Some((before, rest)) = text.split_once("\\u{") {
        let (number, after) = rest.split_once('}').expect("\\u{HEX}");
        let character =
            u32::from_str_radix(number, 16).ok().and_then(char::from_u32).expect("the number of a character");
        text = format!("{before}{character}{after}");
    }
    text
}

fn parse(source: &str) -> Vec<Case> {
    let mut cases = Vec::new();
    let mut case: Option<Case> = None;
    for (i, line) in source.lines().enumerate() {
        if line.starts_with('#') {
            continue;
        }
        if line.is_empty() || line.starts_with('[') {
            cases.extend(case.take());
        }
        if let Some(rest) = line.strip_prefix('[') {
            let (mode, name) = rest.split_once("] ").expect("[mode] name");
            case = Some(Case { line: i + 1, mode: mode.into(), name: name.into(), ..Case::default() });
            continue;
        }
        let Some(case) = case.as_mut() else { continue };
        if let Some(pair) = line.strip_prefix("% ") {
            let (name, value) = pair.split_once('=').expect("% NAME=value");
            case.env.push((name.into(), value.into()));
        } else if let Some(call) = line.strip_prefix("$ ") {
            case.calls.push(call.into());
        } else if let Some(input) = line.strip_prefix('<') {
            case.stdin.push_str(&decode(input.strip_prefix(' ').unwrap_or(input)));
        } else if let Some(text) = line.strip_prefix('|') {
            case.out.push_str(&decode(text));
        } else if let Some(text) = line.strip_prefix('!') {
            case.err.push_str(&decode(text));
        } else if let Some(status) = line.strip_prefix("= ") {
            case.status = status.parse().expect("= N");
        }
    }
    cases.extend(case);
    cases
}

/// Replace every duration (`12ms`, `4.2s`, `3s`) with `<T>`.
fn without_durations(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut result = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let mut j = i;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            let mut end = j;
            if end + 1 < chars.len() && chars[end] == '.' && chars[end + 1].is_ascii_digit() {
                end += 2;
            }
            if end < chars.len() && chars[end] == 'm' {
                end += 1;
            }
            if end < chars.len() && chars[end] == 's' {
                result.push_str("<T>");
                i = end + 1;
                continue;
            }
            result.extend(&chars[i..j]);
            i = j;
            continue;
        }
        result.push(chars[i]);
        i += 1;
    }
    result
}

fn command(words: &[String]) -> Command {
    let mut command = Command::new(&words[0]);
    command.args(&words[1..]);
    command
}

fn status_of(result: std::io::Result<std::process::ExitStatus>) -> i32 {
    result.map(clikit::exit_code).unwrap_or(127)
}

fn prompt_status<T>(result: Result<T, PromptError>, print: impl FnOnce(T)) -> i32 {
    match result {
        Ok(answer) => {
            print(answer);
            0
        }
        Err(PromptError::NoOptions) => 2,
        Err(PromptError::Cancelled) => 3,
        Err(_) => 1,
    }
}

fn seconds(text: &str) -> std::time::Duration {
    std::time::Duration::from_secs(text.parse().expect("seconds"))
}

/// Leading `FLAG VALUE` pairs, then the rest.
fn values<'a>(flag: &str, args: &'a [String]) -> (Vec<&'a str>, &'a [String]) {
    let mut found = Vec::new();
    let mut rest = args;
    while rest.len() >= 2 && rest[0] == flag {
        found.push(rest[1].as_str());
        rest = &rest[2..];
    }
    (found, rest)
}

/// One call from a case: the function name as the shell spells it (without `cli_`), then its
/// arguments. Returns the exit status the shell function would give.
fn call(words: &[String], running: &mut Running) -> i32 {
    let bar = &mut running.bar;
    let (name, args) = (words[0].as_str(), &words[1..]);
    let text = args.join(" ");
    match name {
        "info" => clikit::info(text),
        "ok" | "success" => clikit::ok(text),
        "warn" => clikit::warn(text),
        "error" => clikit::error(text),
        "debug" => clikit::debug(text),
        "hint" => clikit::hint(text),
        "steps" => clikit::steps(args[0].parse().unwrap()),
        "step" => clikit::step(text),
        "exec" => return status_of(clikit::exec(&mut command(args))),
        "style" => println_out(&clikit::style(&args[0], args[1..].join(" "))),
        "plain" => println_out(&clikit::plain(text)),
        "header" => clikit::header(text),
        "hr" => clikit::hr(),
        "nl" => clikit::nl(),
        "box" => match args {
            [flag, title, lines @ ..] if flag == "-t" => clikit::boxed(Some(title), lines),
            lines => clikit::boxed(None, lines),
        },
        "list" => match args {
            [flag, items @ ..] if flag == "-n" => clikit::list_numbered(items),
            items => clikit::list(items),
        },
        "kv" => {
            let pairs: Vec<(&String, &String)> = args.chunks_exact(2).map(|pair| (&pair[0], &pair[1])).collect();
            clikit::kv(&pairs);
        }
        "table" => {
            let (mut table, mut separator, mut rows) = (clikit::Table::new(), "|", args);
            loop {
                match rows {
                    [flag, value, rest @ ..] if flag == "-s" => (separator, rows) = (value.as_str(), rest),
                    [flag, value, rest @ ..] if flag == "-a" => (table, rows) = (table.align(value), rest),
                    [flag, value, rest @ ..] if flag == "-k" => (table, rows) = (table.keep(value), rest),
                    [flag, rest @ ..] if flag == "-b" => (table, rows) = (table.border(true), rest),
                    [flag, rest @ ..] if flag == "-H" => (table, rows) = (table.header(false), rest),
                    _ => break,
                }
            }
            let rows: Vec<Vec<&str>> = rows.iter().map(|row| row.split(separator).collect()).collect();
            table.print(&rows);
        }
        "timeline" => {
            let (mut timeline, mut separator, mut rows) = (clikit::Timeline::new(), "|", args);
            loop {
                match rows {
                    [flag, value, rest @ ..] if flag == "-s" => (separator, rows) = (value.as_str(), rest),
                    [flag, rest @ ..] if flag == "-v" => (timeline, rows) = (timeline.vertical(true), rest),
                    [flag, rest @ ..] if flag == "-r" => (timeline, rows) = (timeline.newest_first(true), rest),
                    [flag, value, rest @ ..] if flag == "-n" => (timeline, rows) = (timeline.now(value), rest),
                    _ => break,
                }
            }
            let rows: Vec<Vec<&str>> = rows.iter().map(|row| row.split(separator).collect()).collect();
            timeline.print(&rows);
        }
        "tree" => {
            let (mut tree, mut separator, mut dir, mut rows) = (clikit::Tree::new(), "|", None, args);
            loop {
                match rows {
                    [flag, value, rest @ ..] if flag == "-s" => (separator, rows) = (value.as_str(), rest),
                    [flag, value, rest @ ..] if flag == "-d" => {
                        (tree, rows) = (tree.depth(value.parse().unwrap_or(0)), rest)
                    }
                    [flag, value, rest @ ..] if flag == "-p" => (dir, rows) = (Some(value), rest),
                    [flag, rest @ ..] if flag == "-a" => (tree, rows) = (tree.hidden(true), rest),
                    _ => break,
                }
            }
            if let Some(dir) = dir {
                return i32::from(tree.print_dir(dir).is_err());
            }
            let rows: Vec<Vec<&str>> = rows.iter().map(|row| row.split(separator).collect()).collect();
            tree.print(&rows);
        }
        "browse" => {
            let (mut browse, mut separator, mut list, mut rest) = (clikit::Browse::new(), "|", false, args);
            loop {
                match rest {
                    [flag, value, more @ ..] if flag == "-s" => (separator, rest) = (value.as_str(), more),
                    [flag, more @ ..] if flag == "-l" => (list, rest) = (true, more),
                    [flag, more @ ..] if flag == "-a" => (browse, rest) = (browse.hidden(true), more),
                    [flag, more @ ..] if flag == "-d" => (browse, rest) = (browse.directories(true), more),
                    _ => break,
                }
            }
            if list {
                let rows: Vec<Vec<&str>> = rest[1..].iter().map(|row| row.split(separator).collect()).collect();
                return prompt_status(browse.ask_rows(&rest[0], &rows), |answer| println_out(&answer));
            }
            let dir = rest.get(1).map(String::as_str).unwrap_or(".");
            return prompt_status(browse.ask(&rest[0], dir), |answer| println_out(&answer.display().to_string()));
        }
        "duration" => println_out(&clikit::duration(args[0].parse().unwrap())),
        "time" => return clikit::time(&args[0], || status_of(command(&args[1..]).status())),
        "countdown" => clikit::countdown(args[0].parse().unwrap(), &args[1]),
        "progress" => {
            let label = args.get(2).map(String::as_str).unwrap_or("");
            let active = bar.get_or_insert_with(|| Progress::new(args[1].parse().unwrap(), label));
            active.set(args[0].parse().unwrap());
            if active.is_done() {
                *bar = None;
            }
        }
        "progress_done" => *bar = None,
        "tasks" => {
            if let Some((earlier, _)) = running.group.take() {
                earlier.finish();
            }
            let (mut separator, mut ago, mut rows) = ("|", None, args);
            loop {
                match rows {
                    [flag, value, rest @ ..] if flag == "-s" => (separator, rows) = (value.as_str(), rest),
                    [flag, value, rest @ ..] if flag == "-t" => (ago, rows) = (Some(seconds(value)), rest),
                    _ => break,
                }
            }
            let tasks = Tasks::new(rows.first().map_or("Total", String::as_str));
            if let Some(ago) = ago {
                tasks.started(ago);
            }
            let mut named = Vec::new();
            for row in rows.iter().skip(1) {
                let mut cells = row.split(separator).map(|cell| cell.trim_matches(' '));
                let name = cells.next().unwrap_or_default();
                let weight = cells.next().filter(|weight| weight.bytes().all(|b| b.is_ascii_digit()));
                let show = cells.next().unwrap_or_default();
                if !name.is_empty() {
                    let mut task = tasks.add(name, weight.and_then(|w| w.parse().ok()).unwrap_or(1));
                    for word in show.split(' ') {
                        task = match word {
                            "bytes" => task.bytes(),
                            "percent" => task.percent(),
                            "rate" => task.rate(),
                            "eta" => task.eta(),
                            _ => task,
                        };
                    }
                    named.push((name.to_string(), task));
                }
            }
            running.group = Some((tasks, named));
        }
        "task" => {
            let args = match args {
                [flag, ago, rest @ ..] if flag == "-t" => {
                    running.task(&rest[0]).started(seconds(ago));
                    rest
                }
                rest => rest,
            };
            match args {
                [name, current, total] => running.task(name).set(current.parse().unwrap(), total.parse().unwrap()),
                [name] => running.task(name).start(),
                _ => panic!("task [-t SECONDS] NAME [CURRENT TOTAL]"),
            }
        }
        "task_done" => match args {
            [flag, took, name] if flag == "-t" => running.task(name).done_in(seconds(took)),
            [name] => running.task(name).done(),
            _ => panic!("task_done [-t SECONDS] NAME"),
        },
        "task_skip" => running.task(&args[0]).skip(),
        "task_note" => running.task(&args[0]).note(args.get(1).map_or("", String::as_str)),
        "size" => println_out(&clikit::size(args[0].parse().unwrap())),
        "task_fail" => running.task(&args[0]).fail(args.get(1).map_or("", String::as_str)),
        "tasks_done" => {
            if let Some((tasks, _)) = running.group.take() {
                return i32::from(!tasks.finish());
            }
        }
        "spin" => return status_of(clikit::spin_command(&args[0], &mut command(&args[1..]))),
        "spark" => {
            let (width, values) = match args {
                [flag, width, values @ ..] if flag == "-w" => (width.parse().unwrap_or(0), values),
                values => (0, values),
            };
            let values: Vec<f64> = values.iter().map(|value| number(value)).collect();
            println_out(&clikit::spark(&values, width));
        }
        "meter" => {
            let (width, values) = match args {
                [flag, width, values @ ..] if flag == "-w" => (width.parse().unwrap_or(10), values),
                values => (10, values),
            };
            let value = |i: usize| values.get(i).map_or(f64::NAN, |value| number(value));
            println_out(&clikit::meter(value(0), value(1), width));
        }
        "live" => {
            let (every, block) = match args {
                [flag, seconds, block @ ..] if flag == "-e" => (Some(seconds), block),
                block => (None, block),
            };
            let mut live = running.live.take().unwrap_or_default();
            if let Some(seconds) = every {
                live = live.every(std::time::Duration::from_secs(seconds.parse().unwrap_or(5)));
            }
            live.draw(|| {
                call(block, running);
            });
            running.live = Some(live);
        }
        "live_done" => running.live = None,
        "app" => {
            let text = |i: usize| args.get(i).cloned().unwrap_or_default();
            running.page = Help::new(text(0)).about(text(1)).version(text(2));
            running.command = None;
        }
        "cmd" => {
            running.page.commands.push(Cmd::new(&args[0], args.get(1).cloned().unwrap_or_default()));
            running.command = Some(running.page.commands.len() - 1);
        }
        "args" | "example" | "opt" => {
            let page = &mut running.page;
            let mut option = Opt::new(&args[0], args.get(1).cloned().unwrap_or_default());
            if let Some(default) = args.get(2) {
                option = option.default_value(default);
            }
            match (name, running.command.map(|i| &mut page.commands[i])) {
                ("args", Some(command)) => command.args = args[0].clone(),
                ("args", None) => page.args = args[0].clone(),
                ("example", Some(command)) => command.examples.push(args[0].clone()),
                ("opt", Some(command)) => command.options.push(option),
                ("opt", None) => page.options.push(option),
                _ => {}
            }
        }
        "help" => {
            if let Some(command) = args.first() {
                return running.page.print_for(&[command]);
            }
            // The shell implementation parses the command line too, and lists the options it
            // takes itself on the page that people read.
            let mut page = running.page.clone();
            if !clikit::is_agent() {
                let own = [
                    ("-h, --help", format!("Show help (also: {} help <command>)", page.name)),
                    ("-V, --version", "Show the version".to_string()),
                    ("-i, --interactive", "Start the interactive prompt".to_string()),
                    ("--agent, --plain", "Terse output for LLM agents / no colours".to_string()),
                ];
                let versioned = !page.version.is_empty();
                let own = own.into_iter().filter(|(flags, _)| versioned || *flags != "-V, --version");
                page.options.extend(own.map(|(flags, about)| Opt::new(flags, about).local()));
            }
            page.print();
        }
        "select" => {
            let (found, rest) = values("-d", args);
            let result = clikit::select(&rest[0], &rest[1..], found.first().copied());
            return prompt_status(result, |answer| println_out(&answer));
        }
        "multiselect" => {
            let (found, rest) = values("-d", args);
            let result = clikit::multiselect(&rest[0], &rest[1..], &found);
            return prompt_status(result, |answers| answers.iter().for_each(|answer| println_out(answer)));
        }
        "confirm" => {
            // `-p` prints yes or no instead of answering with the exit status.
            let (print, args) = match args {
                [flag, rest @ ..] if flag == "-p" => (true, rest),
                rest => (false, rest),
            };
            let default = args.get(1).map(|answer| answer.starts_with(['y', 'Y']));
            return match clikit::confirm(&args[0], default) {
                Ok(answer) if print => {
                    println_out(if answer { "yes" } else { "no" });
                    0
                }
                Ok(true) => 0,
                Ok(false) => 1,
                Err(PromptError::Cancelled) => 3,
                Err(_) => 2,
            };
        }
        "input" => {
            let (suggestions, rest) = values("-c", args);
            let result = clikit::input_with(&rest[0], rest.get(1).map(String::as_str), &suggestions);
            return prompt_status(result, |answer| println_out(&answer));
        }
        "password" => return prompt_status(clikit::password(&args[0]), |answer| println_out(&answer)),
        "pause" => clikit::pause(args.first().map(String::as_str)),
        "mode" if args.first().is_some_and(|flag| flag == "-e") => println_out(clikit::status_mode().as_str()),
        "mode" => println_out(clikit::mode().as_str()),
        "width" => println_out(&clikit::width().to_string()),
        "is_agent" => return i32::from(!clikit::is_agent()),
        "has" => return i32::from(!clikit::has(&args[0])),
        other => panic!("the conformance driver does not know the function '{other}'"),
    }
    0
}

/// A value as the shell reads it: digits with an optional sign and decimals; anything else
/// is not a number.
fn number(text: &str) -> f64 {
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let (whole, decimals) = digits.split_once('.').unwrap_or((digits, ""));
    let plain = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    if digits.is_empty() || digits == "." || !plain(whole) || !plain(decimals) {
        return f64::NAN;
    }
    text.parse().unwrap_or(f64::NAN)
}

/// Content printed by the driver itself goes through the crate, so that it is captured.
fn println_out(text: &str) {
    clikit::testing::print(&format!("{text}\n"));
}

#[test]
fn conformance() {
    // The tree and browse cases read `conformance/files`, by that relative name.
    std::env::set_current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../conformance")).expect("conformance/");
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../conformance/cases.txt");
    let cases = parse(&std::fs::read_to_string(path).expect("conformance/cases.txt"));
    assert!(cases.len() > 100, "only {} cases were found", cases.len());
    let mut failures = Vec::new();
    for case in &cases {
        let mode = Mode::parse(&case.mode).expect("a known mode");
        let mut session = Session::new(mode).env("TERM", "xterm").stdin(&case.stdin);
        for (name, value) in &case.env {
            session = session.env(name, value);
        }
        let mut status = 0;
        let run = session.run(|| {
            let mut running = Running::default();
            for line in &case.calls {
                let words = clikit::split_words(&in_call(line)).expect("a well-formed call");
                status = call(&words, &mut running);
            }
        });
        let timed = case.out.contains("<T>") || case.err.contains("<T>");
        let (out, err) =
            if timed { (without_durations(&run.out), without_durations(&run.err)) } else { (run.out, run.err) };
        if out != case.out || err != case.err || status != case.status {
            failures.push(format!(
                "line {}: [{}] {}\n  status {} (expected {})\n  stdout {:?}\n  wanted {:?}\n  stderr {:?}\n  wanted {:?}",
                case.line, case.mode, case.name, status, case.status, out, case.out, err, case.err
            ));
        }
    }
    assert!(failures.is_empty(), "{} of {} cases failed:\n\n{}", failures.len(), cases.len(), failures.join("\n\n"));
    println!("{} conformance cases passed", cases.len());
}
