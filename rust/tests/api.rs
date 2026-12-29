//! What the shared conformance cases cannot reach: the parts of the API that only exist here.

use clikit::testing::{capture, Session};
use clikit::{Mode, Progress, Timer};

#[test]
fn spin_reports_success_and_failure() {
    let run = capture(Mode::Agent, || {
        let fine: Result<u32, String> = clikit::spin("Thinking", || Ok(42));
        assert_eq!(fine, Ok(42));
        let broken: Result<(), String> = clikit::spin("Linking", || Err("missing symbol: main".into()));
        assert!(broken.is_err());
    });
    let lines: Vec<&str> = run.err.lines().collect();
    assert!(lines[0].starts_with("ok: Thinking ("), "{}", run.err);
    // An agent gets the error on the line that says what failed.
    assert!(lines[1].starts_with("error: Linking failed ("), "{}", run.err);
    assert!(lines[1].ends_with("): missing symbol: main"), "{}", run.err);
    assert_eq!(lines.len(), 2, "{}", run.err);
}

#[test]
fn spin_gives_an_agent_one_line_and_people_the_error_under_it() {
    let failed = |mode, text: &'static str| {
        let run = capture(mode, || assert!(clikit::spin("Sync", || Err::<(), _>(text)).is_err()));
        run.err
    };
    // The lines of a longer error are joined.
    let err = failed(Mode::Agent, "no route\r\n  to host\n\n");
    assert!(err.starts_with("error: Sync failed (") && err.ends_with("): no route to host\n"), "{err}");
    assert_eq!(err.lines().count(), 1, "{err}");
    // An error that says nothing adds nothing.
    let err = failed(Mode::Agent, "");
    assert!(err.starts_with("error: Sync failed (") && err.ends_with(")\n"), "{err}");
    assert_eq!(err.lines().count(), 1, "{err}");
    // For people the error stands under the line, as before.
    let err = failed(Mode::Plain, "no route\nto host");
    assert!(err.starts_with("[....] Sync\n[ERROR] Sync failed ("), "{err}");
    assert!(err.ends_with(")\n  no route\n  to host\n"), "{err}");
}

#[test]
fn spin_command_that_cannot_start() {
    let run = capture(Mode::Plain, || {
        let result = clikit::spin_command("Build", &mut std::process::Command::new("no-such-program-xyz"));
        assert!(result.is_err());
    });
    assert!(run.err.starts_with("[....] Build\n[ERROR] Build failed ("), "{}", run.err);
}

#[test]
fn progress_inc_and_drop() {
    let run = capture(Mode::Agent, || {
        let mut bar = Progress::new(3, "Copying");
        bar.inc();
        bar.inc();
        assert!(!bar.is_done());
    });
    assert!(run.err.starts_with("Copying: 2/3 "), "an unfinished bar reports where it stopped: {}", run.err);

    let run = capture(Mode::Plain, || {
        let mut bar = Progress::new(2, "");
        bar.inc();
        bar.inc();
        assert!(bar.is_done());
    });
    assert_eq!(run.err, "50% (1/2)\n100% (2/2)\n");

    assert_eq!(capture(Mode::Agent, || drop(Progress::new(5, "Unused"))).err, "");
}

#[test]
fn tasks_under_one_total() {
    let run = capture(Mode::Plain, || {
        let job = clikit::Tasks::new("Job");
        let (first, second) = (job.add("first", 1), job.add("second", 3));
        first.start();
        first.done();
        second.set(2, 4);
        second.fail(format_args!("exit {}", 3));
        assert!(!job.finish(), "a failed task fails the group");
        assert!(!job.finish(), "and ending twice says the same without printing again");
    });
    let lines: Vec<&str> = run.err.lines().collect();
    assert!(lines[0].starts_with("[OK] first ("), "{}", run.err);
    assert_eq!(lines[1..3], ["Job: 25% (1/2)", "Job: 62% (1/2)"]);
    assert_eq!(lines[3], "[ERROR] second: exit 3");
    assert!(lines[4].starts_with("[ERROR] Job (1/2, ") && lines.len() == 5, "{}", run.err);

    // Dropped: a group that was used reports where it stopped, one that was not says nothing.
    let run = capture(Mode::Agent, || clikit::Tasks::new("Job").add("only", 1).set(1, 2));
    assert!(run.err.starts_with("Job: 0/1 "), "{}", run.err);
    let run = capture(Mode::Agent, || drop(clikit::Tasks::new("Unused").add("only", 1)));
    assert_eq!(run.err, "");
}

#[test]
fn status_lines_and_content_go_above_what_is_redrawn() {
    let run = Session::new(Mode::Rich).env("NO_COLOR", "1").env("LANG", "en_US.UTF-8").run(|| {
        let job = clikit::Tasks::new("Job");
        job.add("a", 1).set(1, 2);
        clikit::list(&["content"]);
        job.finish();
        clikit::list(&["after"]);
    });
    // Standard output gets the content only; the block is taken away before it and put back after.
    assert_eq!(run.out, "  • content\n  • after\n");
    let block = "⠋ a    ████████████░░░░░░░░░░░░  50%  1/2\x1b[K\n";
    assert!(run.err.starts_with(block), "{:?}", run.err);
    assert_eq!(run.err.matches("\x1b[2A\x1b[J").count(), 1, "erased once, for the content: {:?}", run.err);
    assert_eq!(run.err.matches(block).count(), 2, "drawn, and drawn again under the content: {:?}", run.err);
}

#[test]
fn what_the_theme_decided_can_be_asked() {
    let utf = |mode| Session::new(mode).env("LANG", "en_US.UTF-8").env("COLUMNS", "42");
    utf(Mode::Rich).run(|| assert_eq!((clikit::color(), clikit::unicode(), clikit::width()), (true, true, 42)));
    utf(Mode::Rich).env("NO_COLOR", "1").run(|| assert_eq!((clikit::color(), clikit::unicode()), (false, true)));
    utf(Mode::Plain).run(|| assert_eq!((clikit::color(), clikit::unicode()), (false, false)));
    Session::new(Mode::Rich).env("LANG", "C").run(|| assert_eq!((clikit::color(), clikit::unicode()), (true, false)));
    Session::new(Mode::Agent).run(|| assert_eq!(clikit::width(), 80));
}

#[test]
fn sizes_and_what_a_task_shows() {
    assert_eq!([clikit::size(0), clikit::size(1023), clikit::size(1024)], ["0 B", "1023 B", "1.0 KB"]);
    assert_eq!([clikit::size(1_048_575), clikit::size(u64::MAX)], ["1.0 MB", "16384.0 PB"]);

    use std::time::Duration;
    let run =
        Session::new(Mode::Rich).env("NO_COLOR", "1").env("LANG", "en_US.UTF-8").env("COLUMNS", "100").run(|| {
            let job = clikit::Tasks::new("Copy");
            job.started(Duration::from_secs(7200));
            let photos = job.add("Photos", 1).bytes().rate().eta();
            photos.started(Duration::from_secs(1000));
            photos.set(11_744_051_200, 35_232_153_600);
            photos.note("verifying");
            job.add("Earlier", 1).done_in(Duration::from_secs(842));
        });
    let lines: Vec<&str> = run.err.lines().collect();
    assert!(lines[0].contains("33%  10.9 GB/32.8 GB  11.2 MB/s  33m "), "{}", lines[0]);
    // In its first second a task has no rate yet.
    let fresh = Session::new(Mode::Rich)
        .env("NO_COLOR", "1")
        .run(|| clikit::Tasks::new("Copy").add("Files", 1).rate().eta().set(5, 10));
    assert!(fresh.err.contains("50%  5/10\x1b[K"), "{:?}", fresh.err);
    assert!(run.err.contains(" left  verifying"), "the note comes last: {}", run.err);
    assert!(run.err.contains("✓ Earlier  14m 02s"), "{}", run.err);
    assert!(run.err.contains("● Copy (1/2, 2h 00m)"), "{}", run.err);
    assert!(run.err.contains("■ Photos"), "a task still running at the end was stopped: {}", run.err);

    let run = Session::new(Mode::Rich).env("NO_COLOR", "1").env("LANG", "en_US.UTF-8").run(|| {
        let job = clikit::Tasks::new("Job");
        let (first, second) = (job.add("first", 1), job.add("second", 1));
        first.skip();
        second.done_in(Duration::from_secs(2));
        second.note("3 files");
        assert!(job.finish(), "a skipped task is no failure");
    });
    assert!(run.err.contains("– first   skipped\x1b[K\n✓ second  2.0s  3 files\x1b[K\n"), "{:?}", run.err);
    assert!(run.err.ends_with("✓ Job (2/2, 0ms)\n") || run.err.contains("✓ Job (2/2, "), "{:?}", run.err);
}

#[test]
fn tables_measure_what_a_terminal_shows() {
    let online = "\x1b[32monline\x1b[0m";
    let run = Session::new(Mode::Rich).env("NO_COLOR", "1").env("LANG", "en_US.UTF-8").env("COLUMNS", "40").run(|| {
        clikit::table(&[["Name", "State"], ["📱 Küche", online], ["日本語", "idle"]]);
        clikit::Table::new()
            .keep("Id")
            .keep("7")
            .print(&[["Name", "State", "Id"], ["A device with a long name", "online", "00008150-001A2B3C4D5E6F78"]]);
    });
    let lines: Vec<&str> = run.out.lines().collect();
    assert_eq!(
        lines[..4],
        ["  Name      State", "  ────────  ──────", "  📱 Küche  \x1b[32monline\x1b[0m", "  日本語    idle"]
    );
    assert_eq!(lines[6], "  A d…  onli…  00008150-001A2B3C4D5E6F78", "the column that is kept is whole");
}

#[test]
fn text_from_somewhere_else_is_made_safe_to_print() {
    // A control character becomes a space: C0 and DEL, C1, the two Unicode line breaks.
    assert_eq!(clikit::plain("a\x1b[2Jb\tc\x7fd"), "a [2Jb c d");
    assert_eq!(clikit::plain("x\u{85}y\u{9b}z p\u{2028}q\u{2029}r"), "x y z p q r");
    // What turns the direction of the text around is dropped.
    assert_eq!(clikit::plain("r\u{202E}s\u{2066}t\u{2069}u\u{202A}v"), "rstuv");
    // Their neighbours stay (a no-break space, U+2026, U+2030, U+2065, U+206A), and so does
    // text whose bytes look like theirs.
    let kept = "w\u{a0}é k\u{2026}l\u{2030}m\u{2065}n\u{206A}o 日本語 📱";
    assert_eq!(clikit::plain(kept), kept);
    assert_eq!(clikit::plain(format_args!("{}\n", 42)), "42 ", "anything that can be printed");
}

#[test]
fn an_agents_rows_hold_whatever_is_in_a_cell() {
    let print = || {
        clikit::table(&[["Name", "Note"], ["Ana\tB", "first\r\nsecond"]]);
        clikit::Table::new().header(false).border(true).print(&[[" x\t", "\ny "]]);
        clikit::kv(&[("no\tte", "a\nb")]);
    };
    assert_eq!(capture(Mode::Agent, print).out, "Name\tNote\nAna B\tfirst  second\nx\ty\nno te: a b\n");
    // For people a cell is printed as it is given: what is in it is the program's to decide.
    assert_eq!(capture(Mode::Plain, || clikit::kv(&[("k", "a\tb")])).out, "  k: a\tb\n");
    assert_eq!(capture(Mode::Plain, || clikit::table(&[["a\tb"]])).out, "  a\tb\n  --\n");
}

#[test]
fn each_stream_has_its_own_mode() {
    let run =
        Session::new(Mode::Plain).env("CLI_MODE_STDERR", "rich").env("NO_COLOR", "1").env("LANG", "en_US.UTF-8").run(
            || {
                assert_eq!((clikit::mode(), clikit::status_mode()), (Mode::Plain, Mode::Rich));
                assert!(!clikit::unicode(), "what a program draws on standard output follows that stream");
                clikit::ok("Built");
                clikit::list(&["a"]);
                clikit::tree(&[["x/y"]]);
                clikit::set_mode(Mode::Agent);
                assert_eq!((clikit::mode(), clikit::status_mode()), (Mode::Agent, Mode::Agent), "set_mode sets both");
            },
        );
    assert_eq!(run.err, "✓ Built\n");
    assert_eq!(run.out, "  - a\nx/\n`-- y\n");
}

#[test]
fn editor_completes_with_descriptions_and_keeps_its_history() {
    use clikit::{Candidate, Editor, Read};
    let file = std::env::temp_dir().join(format!("clikit-history-{}", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let keys = "op\t\t\nclose\n\x1b[A\x1b[A\n   \n\x03";
    let run = Session::new(Mode::Rich).env("CLI_INTERACTIVE", "1").env("NO_COLOR", "1").stdin(keys).run(|| {
        let mut editor = Editor::new()
            .history_file(&file)
            .completer(|_| vec![Candidate::new("opal", "A stone"), ("open", "Open a file").into(), "close".into()]);
        assert_eq!(editor.read("> "), Read::Line("open".into()), "Tab twice: the second candidate that fits");
        assert_eq!(editor.read("> "), Read::Line("close".into()));
        assert_eq!(editor.read("> "), Read::Line("open".into()), "Up twice: the line before the last");
        assert_eq!(editor.read("> "), Read::Line("   ".into()), "a blank line is a line, and not history");
        assert_eq!(editor.read("> "), Read::Interrupted, "Ctrl-C on an empty line");
        assert_eq!(editor.history(), ["open", "close", "open"]);
    });
    assert!(run.err.contains("A stone") && run.err.contains("Open a file"), "{:?}", run.err);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "open\nclose\nopen\n");
    // The next run of the program has the history.
    assert_eq!(Editor::new().history_file(&file).history(), ["open", "close", "open"]);
    // Without keys it reads lines.
    Session::new(Mode::Plain).stdin("one\n").run(|| {
        let mut editor = Editor::new();
        assert_eq!((editor.read("> "), editor.read("> ")), (Read::Line("one".into()), Read::End));
    });
    std::fs::remove_file(&file).unwrap();
}

#[test]
fn editor_leaves_out_of_its_history_what_the_program_says() {
    use clikit::{Editor, Read};
    let file = std::env::temp_dir().join(format!("clikit-history-filter-{}", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let no_token = |line: &str| !line.contains("--token");
    // A line; one with a secret; Up and Enter; Ctrl-R, a search for the secret and Enter; a line.
    let keys = "list\nlogin --token s3cret\n\x1b[A\n\x12s3c\nexit\n";
    Session::new(Mode::Rich).env("CLI_INTERACTIVE", "1").env("NO_COLOR", "1").stdin(keys).run(|| {
        let mut editor = Editor::new().history_file(&file).history_filter(no_token);
        assert_eq!(editor.read("> "), Read::Line("list".into()));
        assert_eq!(editor.read("> "), Read::Line("login --token s3cret".into()), "the line is read all the same");
        assert_eq!(editor.read("> "), Read::Line("list".into()), "Up: the line before the one that was left out");
        assert_eq!(editor.read("> "), Read::Line("exit".into()), "the search found nothing to run");
        editor.remember("login --token again");
        assert_eq!(editor.history(), ["list", "exit"]);
    });
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "list\nexit\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode & 0o077, 0, "a new history file is for its owner alone, and this one is {mode:o}");
    }
    // A file from an earlier run may hold such a line. It is not read back in, whichever is
    // named first, the file or the filter.
    std::fs::write(&file, "list\nlogin --token old\nexit\n").unwrap();
    assert_eq!(Editor::new().history_file(&file).history_filter(no_token).history(), ["list", "exit"]);
    assert_eq!(Editor::new().history_filter(no_token).history_file(&file).history(), ["list", "exit"]);
    std::fs::remove_file(&file).unwrap();
}

/// Type `keys` at an [`clikit::Editor`] with this completer and give back the lines it read.
fn typed_lines(columns: &str, keys: &str, complete: impl Fn(&str) -> clikit::Completion) -> (Vec<String>, String) {
    use clikit::{Editor, Read};
    let mut lines = Vec::new();
    let session = Session::new(Mode::Rich).env("CLI_INTERACTIVE", "1").env("NO_COLOR", "1").env("LANG", "en_US.UTF-8");
    let run = session.env("COLUMNS", columns).stdin(keys).run(|| {
        let mut editor = Editor::new().completer(complete);
        while let Read::Line(line) = editor.read("> ") {
            lines.push(line);
        }
    });
    (lines, run.err)
}

#[test]
fn editor_completes_words_the_way_a_shell_splits_them() {
    use clikit::{Candidate, Completion};
    let complete = |before: &str| -> Completion {
        if let Some(typed) = before.strip_prefix("go ") {
            // The completer says itself what is replaced, and what goes in.
            let rooms =
                vec![Candidate::new("Room 1", "upstairs").insert("room-1"), Candidate::new("Room 2", "the cellar")];
            return Completion::at(before.len() - typed.len(), rooms);
        }
        match before.starts_with("open ") {
            true => vec!["Annual report".into(), "Annual review".into(), "notes.txt".into()].into(),
            false => vec![Candidate::from("open")].into(),
        }
    };
    let keys = "op\tAn\t\nopen \"Annual rev\t\nopen no\t\ngo xyz\t\t\n";
    let (lines, err) = typed_lines("80", keys, complete);
    assert_eq!(lines[0], "open \"Annual report\"", "a name with a space goes in as one quoted word");
    assert_eq!(lines[1], "open \"Annual review\" ", "a word that was begun in quotes is completed whole");
    assert_eq!(lines[2], "open notes.txt ", "a plain name stays plain");
    assert_eq!(lines[3], "go \"Room 2\"", "all candidates are kept when the completer gave the place");
    // Candidates with words about them are a list: one per line, then back up over both lines.
    assert!(err.contains("\nRoom 1  upstairs\nRoom 2  the cellar\x1b[2A\r> go room-1"), "{err:?}");
}

#[test]
fn editor_goes_on_behind_a_candidate_that_is_part_of_a_word() {
    use clikit::{Candidate, Completion};
    const PATHS: [&str; 4] =
        ["Library/", "Library/Application Support/", "Library/Application Support/Prefs", "notes.txt"];
    // What is one level below what was typed; a folder is only part of the word.
    let complete = |before: &str| -> Completion {
        let typed = before.trim_start_matches("ls ").trim_start_matches('"');
        PATHS
            .iter()
            .copied()
            .filter(|path| path.starts_with(typed) && !path[typed.len()..].trim_end_matches('/').contains('/'))
            .map(|path| if path.ends_with('/') { Candidate::from(path).partial() } else { Candidate::from(path) })
            .collect::<Vec<_>>()
            .into()
    };
    // Three Tabs walk down the path, with nothing to delete in between.
    let (lines, err) = typed_lines("80", "ls Li\tAp\tP\t\n", complete);
    assert_eq!(lines, ["ls \"Library/Application Support/Prefs\" "]);
    assert!(err.contains("\r\x1b[J> ls Library/\r"), "no space behind a folder: {err:?}");
    assert!(err.contains("\r\x1b[J> ls \"Library/Application Support/\r"), "and its quote stays open: {err:?}");
}

#[test]
fn editor_scrolls_a_long_line_and_moves_by_words() {
    let none = |_: &str| clikit::Completion::default();
    // 40 characters in a terminal of 30: the end is on show, then (Ctrl-A) the start.
    let long = "0123456789".repeat(4);
    let (lines, err) = typed_lines("30", &format!("{long}\x01\n"), none);
    assert_eq!(lines, std::slice::from_ref(&long), "the whole line comes back");
    assert!(err.contains("\r\x1b[J> …5678901234567890123456789"), "{err:?}");
    assert!(err.contains("\r\x1b[J> 01234567890123456789012345…\x1b[27D"), "{err:?}");

    // Alt-B twice and a letter; Ctrl-Left twice, Alt-F and a letter; then Ctrl-R finds a line
    // of the history: Enter runs it, Escape leaves it on the line to go on with.
    let keys = "alpha beta gamma\x1bb\x1bbX\none two\x1b[1;5D\x1b[1;5D\x1bf!\n\x12alp\n\x12one\x1b?\n";
    let (lines, err) = typed_lines("80", keys, none);
    assert_eq!(lines, ["alpha Xbeta gamma", "one! two", "alpha Xbeta gamma", "one! two?"]);
    assert!(err.contains("(search) alp: alpha Xbeta gamma"), "{err:?}");
}

#[test]
fn tasks_on_threads() {
    let run = capture(Mode::Agent, || {
        let job = clikit::Tasks::new("Job");
        let workers: Vec<_> = (0..4)
            .map(|worker| {
                let task = job.add(format!("worker {worker}"), 1);
                std::thread::spawn(move || (1..=50).for_each(|step| task.set(step, 50)))
            })
            .collect();
        workers.into_iter().for_each(|worker| worker.join().unwrap());
        assert!(job.finish());
    });
    assert!(run.err.starts_with("Job: 4/4 "), "{}", run.err);
}

#[test]
fn timer_and_time() {
    let timer = Timer::start();
    std::thread::sleep(std::time::Duration::from_millis(30));
    assert!((30..2000).contains(&timer.ms()), "{}", timer.ms());
    assert!(timer.elapsed().ends_with("ms"), "{}", timer.elapsed());

    let run = capture(Mode::Plain, || assert_eq!(clikit::time("Adding", || 1 + 1), 2));
    assert!(run.err.starts_with("[INFO] Adding: "), "{}", run.err);
}

#[test]
fn display_values_are_accepted() {
    let run = capture(Mode::Agent, || {
        clikit::info(42);
        clikit::error(std::io::Error::new(std::io::ErrorKind::NotFound, "no such file"));
        clikit::ok(format!("{} files", 3));
    });
    assert_eq!(run.err, "42\nerror: no such file\nok: 3 files\n");
}

#[test]
fn set_mode_changes_a_captured_run() {
    let run = capture(Mode::Plain, || {
        clikit::ok("a");
        clikit::set_mode(Mode::Agent);
        assert!(clikit::is_agent());
        clikit::ok("b");
    });
    assert_eq!(run.err, "[OK] a\nok: b\n");
}

#[test]
fn captures_do_not_leak_between_threads() {
    let threads: Vec<_> = [Mode::Agent, Mode::Plain]
        .into_iter()
        .map(|mode| {
            std::thread::spawn(move || (0..200).map(|_| capture(mode, || clikit::ok("x")).err).collect::<Vec<_>>())
        })
        .collect();
    let results: Vec<Vec<String>> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    assert!(results[0].iter().all(|err| err == "ok: x\n"));
    assert!(results[1].iter().all(|err| err == "[OK] x\n"));
}

#[test]
fn a_panic_ends_the_capture() {
    let result = std::panic::catch_unwind(|| capture(Mode::Agent, || panic!("boom")));
    assert!(result.is_err());
    // Not captured any more: this goes to the real stderr and the next capture starts clean.
    assert_eq!(capture(Mode::Agent, || clikit::ok("after")).err, "ok: after\n");
}

#[test]
fn split_words() {
    assert_eq!(clikit::split_words("  a  'b c' \"d \\\" e\" f\\ g ''").unwrap(), ["a", "b c", "d \" e", "f g", ""]);
    assert!(clikit::split_words("a 'b").is_err());
    assert!(clikit::split_words("").unwrap().is_empty());
}

#[test]
fn table_and_kv_take_owned_and_borrowed_text() {
    let rows = vec![vec!["Name".to_string(), "Size".to_string()], vec!["app".to_string(), "4 MB".to_string()]];
    let run = Session::new(Mode::Agent).run(|| {
        clikit::table(&rows);
        clikit::table(&[["a", "b"], ["c", "d"]]);
        clikit::kv(&[("host", "example.org".to_string())]);
        clikit::table::<[&str; 0], &str>(&[]);
    });
    assert_eq!(run.out, "Name\tSize\napp\t4 MB\na\tb\nc\td\nhost: example.org\n");
}

#[derive(Default, Debug, PartialEq)]
struct Answers {
    name: String,
    fruit: String,
    save: bool,
}

fn ask_name(a: &mut Answers) -> Result<(), clikit::PromptError> {
    a.name = clikit::input("Name", Some(&a.name))?;
    Ok(())
}

fn ask_fruit(a: &mut Answers) -> Result<(), clikit::PromptError> {
    let default = if a.fruit.is_empty() { "apple" } else { &a.fruit };
    a.fruit = clikit::select("Fruit", &["apple", "banana", "cherry"], Some(default))?;
    Ok(())
}

fn ask_save(a: &mut Answers) -> Result<(), clikit::PromptError> {
    a.save = clikit::confirm("Save", Some(true))?;
    Ok(())
}

#[test]
fn wizard_steps_back_on_escape() {
    // name; fruit: back; name: enter keeps it; fruit: banana; save: back; fruit: one further; save: yes
    let keys = "ana\n\x1b\n\n\x1b[B\n\x1b\n\x1b[B\ny";
    let mut answers = Answers::default();
    let mut result = Ok(());
    Session::new(Mode::Rich).env("CLI_INTERACTIVE", "1").stdin(keys).run(|| {
        result = clikit::wizard(&mut answers, &[&ask_name, &ask_fruit, &ask_save]);
    });
    assert_eq!(result, Ok(()));
    assert_eq!(answers, Answers { name: "ana".into(), fruit: "cherry".into(), save: true });
}

#[test]
fn wizard_ends_on_escape_at_the_first_question_and_on_other_errors() {
    let mut answers = Answers::default();
    let mut result = Ok(());
    Session::new(Mode::Rich).env("CLI_INTERACTIVE", "1").stdin("\x1b\n").run(|| {
        result = clikit::wizard(&mut answers, &[&ask_name, &ask_fruit]);
    });
    assert_eq!(result, Err(clikit::PromptError::Cancelled));

    // Without keys nothing can step back: questions are asked in order, and a missing answer ends it.
    let mut answers = Answers::default();
    let run = Session::new(Mode::Agent).stdin("bo\n").run(|| {
        result = clikit::wizard(&mut answers, &[&ask_name, &ask_fruit, &ask_save]);
    });
    assert_eq!(result, Ok(()));
    assert_eq!(answers, Answers { name: "bo".into(), fruit: "apple".into(), save: true });
    assert_eq!(run.err, "Name: bo\nFruit: apple\nSave y\n");

    let mut answers = Answers::default();
    Session::new(Mode::Agent).run(|| result = clikit::wizard(&mut answers, &[&ask_name, &ask_fruit]));
    assert_eq!(result, Err(clikit::PromptError::NoAnswer));
}

#[test]
fn table_builder() {
    let rows = [["Item", "Qty"], ["Apple", "3"], ["Melon", "12"]];
    let run = capture(Mode::Plain, || {
        clikit::table(&rows);
        clikit::Table::new().border(true).print(&rows[..2]);
        clikit::Table::new().header(false).align("rl").print(&rows[1..]);
    });
    assert_eq!(
        run.out,
        "  Item   Qty\n  -----  ---\n  Apple    3\n  Melon   12\n\
         +-------+-----+\n| Item  | Qty |\n+-------+-----+\n| Apple |   3 |\n+-------+-----+\n  \
         Apple  3\n  Melon  12\n"
    );
}

#[test]
fn timeline_takes_ragged_owned_and_borrowed_rows() {
    let owned = vec![
        vec!["2".to_string(), "b".to_string(), "y".to_string(), "a".to_string()],
        vec!["1".to_string(), "a".to_string()],
    ];
    let run = capture(Mode::Plain, || {
        clikit::Timeline::new().vertical(true).print(&owned);
        clikit::Timeline::new().vertical(true).newest_first(true).print(&[["1", "a"], ["2", "a"]]);
        clikit::timeline::<[&str; 0], &str>(&[]);
        clikit::timeline(&[["", "", ""]]);
    });
    assert_eq!(run.out, "  *    1  a\n  +-*  2  b  y\n  *  2  a\n  *  1  a\n");

    let across = Session::new(Mode::Rich).env("COLUMNS", "17").env("NO_COLOR", "1").env("LANG", "en_US.UTF-8");
    let run = across.run(|| clikit::timeline(&[vec!["9", "b"], vec!["1", "a"], vec!["5", "b", "", "a"]]));
    assert_eq!(run.out, "     1          9\n  a  ●─────╮\n  b        ●────●\n");
}

#[test]
fn editing_keys() {
    let keys = "junk\x15one twx\x17two three\x17\x01<\x05>!!\x1b[D\x1b[D\x0b\n";
    let mut answer = String::new();
    Session::new(Mode::Rich).env("CLI_INTERACTIVE", "1").stdin(keys).run(|| {
        answer = clikit::input("Text", None).unwrap();
    });
    assert_eq!(answer, "<one two >");
}

/// A directory to walk through: `top/{a/, b/inner/x, link -> ../elsewhere, Z, broken, .dot}`.
#[cfg(unix)]
fn files(name: &str) -> std::path::PathBuf {
    use std::fs;
    let root = std::env::temp_dir().join(format!("clikit-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for dir in ["top/b/inner", "top/a", "elsewhere/deep"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    for file in ["top/b/inner/x", "top/Z", "top/.dot", "elsewhere/deep/y", "top/a/e\x1b[31mx"] {
        fs::write(root.join(file), "").unwrap();
    }
    std::os::unix::fs::symlink("../elsewhere", root.join("top/link")).unwrap();
    std::os::unix::fs::symlink("nowhere", root.join("top/broken")).unwrap();
    root
}

#[cfg(unix)]
#[test]
fn tree_of_a_directory() {
    let root = files("tree");
    let top = root.join("top");
    let run = capture(Mode::Plain, || {
        clikit::tree_dir(&top).unwrap();
        clikit::Tree::new().depth(1).hidden(true).print_dir(top.join("b/")).unwrap();
        assert!(clikit::tree_dir(top.join("Z")).is_err());
    });
    let (top, sub) = (top.display(), "|-- a/\n|   `-- e?[31mx\n|-- b/\n|   `-- inner/\n|       `-- x\n");
    // Directories first, a link is shown and not followed, an escape code in a name is defused.
    assert_eq!(run.out, format!("{top}/\n{sub}|-- link/ ...\n|-- Z\n`-- broken\n{top}/b/\n`-- inner/ ...\n"));
    assert_eq!(run.err, format!("[ERROR] tree: not a directory: {top}/Z\n"));
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn browse_walks_through_files() {
    use clikit::{Browse, PromptError};
    let root = files("browse");
    let top = root.join("top");
    let keys = |keys: &str| Session::new(Mode::Rich).env("CLI_INTERACTIVE", "1").stdin(keys);
    keys("jjjljlj\n").run(|| assert_eq!(clikit::browse("Pick", &top), Ok(top.join("link/deep/y"))));
    keys("jjjj\n").run(|| assert_eq!(Browse::new().hidden(true).ask("Pick", &top), Ok(top.join(".dot"))));
    keys(".jjjj\n").run(|| assert_eq!(clikit::browse("Pick", &top), Ok(top.join(".dot"))));
    // Left on the directory itself shows the one above it.
    keys("hk\n").run(|| assert_eq!(Browse::new().directories(true).ask("Pick", top.join("b")), Ok(top.join("a"))));
    keys("j\x1b\n").run(|| assert_eq!(clikit::browse("Pick", &top), Err(PromptError::Cancelled)));
    Session::new(Mode::Agent).stdin("Z\n").run(|| assert_eq!(clikit::browse("Pick", &top), Ok(top.join("Z"))));
    Session::new(Mode::Agent).run(|| assert_eq!(clikit::browse("Pick", &top), Err(PromptError::NoAnswer)));
    Session::new(Mode::Agent).run(|| assert_eq!(clikit::browse("Pick", top.join("Z")), Err(PromptError::NoOptions)));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn tree_and_browse_take_ragged_owned_and_borrowed_rows() {
    let owned = vec![vec!["a/b".to_string(), "note".to_string()], vec!["c".to_string()]];
    let run = capture(Mode::Agent, || {
        clikit::tree(&owned);
        clikit::tree(&[["a/b"], ["c"]]);
        clikit::tree::<[&str; 1], &str>(&[]);
    });
    assert_eq!(run.out, "a/\n b\tnote\nc\na/\n b\nc\n");
    let picked = Session::new(Mode::Agent).stdin("a/b\n");
    picked.run(|| assert_eq!(clikit::Browse::new().ask_rows("Pick", &owned), Ok("a/b".to_string())));
}

// ── printing into a sink ─────────────────────────────────────────────────────

use clikit::{Cmd, Color, Help, Live, Opt, Role, Screen, Sink, Stream};

#[test]
fn a_sink_has_its_own_mode_and_width() {
    let sink = Sink::new(Mode::Rich).width(40).env("NO_COLOR", "1");
    sink.run(|| {
        assert_eq!((clikit::mode(), clikit::width(), clikit::color()), (Mode::Rich, 40, false));
        clikit::hr();
    });
    assert_eq!(sink.finish().out, format!("{}\n", "─".repeat(40)));
    // Two sinks side by side, each in its own mode, on one thread.
    let (agent, plain) = (Sink::new(Mode::Agent), Sink::new(Mode::Plain));
    agent.run(|| {
        clikit::ok("one");
        plain.run(|| clikit::ok("two"));
        clikit::ok("three");
    });
    assert_eq!(agent.finish().err, "ok: one\nok: three\n");
    assert_eq!(plain.finish().err, "[OK] two\n");
}

#[test]
fn a_handle_prints_into_the_sink_from_another_thread() {
    let sink = Sink::new(Mode::Agent);
    let handle = sink.handle();
    std::thread::spawn(move || handle.enter(|| clikit::ok("from worker"))).join().unwrap();
    sink.run(|| {
        // The sink this thread prints into can be taken along.
        let here = clikit::Handle::current().expect("inside a sink");
        std::thread::spawn(move || here.enter(|| clikit::list(&["also from a worker"]))).join().unwrap();
        clikit::ok("from caller");
    });
    assert!(clikit::Handle::current().is_none(), "outside the sink again");
    let printed = sink.finish();
    assert_eq!(printed.err, "ok: from worker\nok: from caller\n");
    assert_eq!(printed.out, "- also from a worker\n");
}

#[test]
fn tasks_and_bars_report_to_the_sink_they_were_made_in() {
    // A task handed to a worker thread: its lines belong to the capture, not to the terminal.
    let run = Session::new(Mode::Plain).run(|| {
        let tasks = clikit::Tasks::new("Import");
        let scan = tasks.add("scan-a", 1);
        scan.start();
        std::thread::spawn(move || {
            scan.set(5, 10);
            scan.done();
        })
        .join()
        .unwrap();
        tasks.finish();
    });
    let lines: Vec<&str> = run.err.lines().collect();
    assert_eq!(lines.len(), 3, "{}", run.err);
    assert_eq!(lines[0], "Import: 50% (0/1)", "progress reported by the worker");
    assert!(lines[1].starts_with("[OK] scan-a ("), "{}", run.err);
    assert!(lines[2].starts_with("[OK] Import (1/1, "), "{}", run.err);

    // The same for a bar, a block that is redrawn, and a group that ends when it is dropped.
    let sink = Sink::new(Mode::Agent);
    let (bar, live, group) = sink.run(|| (Progress::new(2, "Copy"), Live::new(), clikit::Tasks::new("Sync")));
    std::thread::spawn(move || {
        let mut bar = bar;
        bar.inc();
        bar.inc();
        let mut live = live;
        live.draw(|| clikit::kv(&[("lag", "3 ms")]));
        group.add("phone", 1).fail("unplugged");
    })
    .join()
    .unwrap();
    let err = sink.finish().err;
    let lines: Vec<&str> = err.lines().collect();
    assert!(lines[0].starts_with("Copy: 2/2 "), "{err}");
    assert_eq!(lines[1..3], ["lag: 3 ms", "error: phone: unplugged"], "{err}");
    assert!(lines[3].starts_with("Sync: 0/1 "), "{err}");
}

#[test]
fn a_sink_can_be_read_while_work_goes_on() {
    let sink = Sink::new(Mode::Plain);
    sink.run(|| clikit::info("one"));
    assert_eq!(sink.take().err, "[INFO] one\n");
    sink.run(|| clikit::info("two"));
    assert_eq!(sink.take().err, "[INFO] two\n");
    let handle = sink.handle();
    assert_eq!(sink.finish(), clikit::Captured::default());
    handle.enter(|| clikit::info("too late")); // dropped, and not printed on the terminal either

    // Or every piece the moment it is printed.
    let (pieces, reader) = std::sync::mpsc::channel();
    let sink = Sink::new(Mode::Agent).on_write(move |stream, text| pieces.send((stream, text.to_string())).unwrap());
    sink.run(|| {
        clikit::warn("slow");
        clikit::print("done\n");
    });
    assert_eq!(sink.finish(), clikit::Captured::default(), "nothing is kept beside the stream");
    let got: Vec<(Stream, String)> = reader.try_iter().collect();
    assert_eq!(got, [(Stream::Err, "warn: slow\n".to_string()), (Stream::Out, "done\n".to_string())]);
}

#[test]
fn a_sink_takes_its_input_and_a_prompt_never_waits_for_a_terminal() {
    let sink = Sink::new(Mode::Agent).stdin("staging\n");
    let first = sink.run(|| clikit::select("Deploy to", &["staging", "production"], None));
    let second = sink.run(|| clikit::select("Then", &["a", "b"], None));
    assert_eq!(first.as_deref().ok(), Some("staging"));
    assert!(second.is_err(), "the input ran out: no answer, and no waiting");
}

// ── styled spans ─────────────────────────────────────────────────────────────

fn text_of(line: &[clikit::Span]) -> String {
    line.iter().map(|span| span.text.as_str()).collect()
}

#[test]
fn rich_output_as_styled_runs() {
    let sink = Sink::new(Mode::Rich);
    sink.run(|| {
        clikit::ok("Built");
        clikit::error("Broke");
        clikit::warn("Careful");
        clikit::info("Note");
        clikit::hint("a tip");
        clikit::table(&[["kind", "state"], ["depth", clikit::style("bold red", "lost").as_str()]]);
    });
    let printed = sink.finish();
    let status = clikit::spans(&printed.err);
    let roles: Vec<Option<Role>> = status.iter().map(|line| line[0].style.role()).collect();
    assert_eq!(roles, [Some(Role::Ok), Some(Role::Error), Some(Role::Warning), Some(Role::Info), Some(Role::Muted)]);
    assert_eq!(text_of(&status[0]), "✓ Built");
    assert!(status[0][1].style.is_plain(), "only the symbol is coloured");
    assert!(status[4][0].style.dim);

    let table = clikit::spans(&printed.out);
    assert_eq!(
        table.iter().map(|line| text_of(line)).collect::<Vec<_>>(),
        ["  kind   state", "  ─────  ─────", "  depth  lost"]
    );
    let lost = table[2].last().unwrap();
    assert_eq!((lost.text.as_str(), lost.style.color, lost.style.bold), ("lost", Some(Color::Red), true));
}

#[test]
fn a_screen_follows_what_is_redrawn_in_place() {
    let sink = Sink::new(Mode::Rich);
    let mut screen = Screen::new();
    sink.run(|| {
        let mut live = Live::new();
        for rate in [30, 28] {
            let rate = format!("{rate} /s");
            live.draw(|| clikit::kv(&[("depth", rate.as_str()), ("lidar", "10 /s")]));
            screen.feed(&sink.take().err);
            assert_eq!(screen.text(), format!("  depth: {rate}\n  lidar: 10 /s\n"));
        }
        clikit::ok("saved"); // goes above the block
        screen.feed(&sink.take().err);
        assert_eq!(screen.text(), "✓ saved\n  depth: 28 /s\n  lidar: 10 /s\n");
        live.draw(|| clikit::kv(&[("depth", "27 /s")])); // a shorter block leaves nothing behind
        live.end();
        clikit::ok("done");
    });
    screen.feed(&sink.finish().err);
    assert_eq!(screen.text(), "✓ saved\n  depth: 27 /s\n✓ done\n");
    let lines = screen.lines();
    let key = lines[1].iter().find(|span| span.text.contains("depth")).unwrap();
    assert_eq!(key.style.role(), Some(Role::Muted), "the key of a key-value is dimmed");
    assert_eq!(lines[2][0].style.color, Some(Color::Green));
}

#[test]
fn tasks_on_a_screen_end_as_one_line_each() {
    let sink = Sink::new(Mode::Rich).width(60);
    sink.run(|| {
        let job = clikit::Tasks::new("Job");
        let (first, second) = (job.add("first", 1), job.add("second", 1));
        first.set(1, 2);
        clikit::warn("above the bars");
        first.done();
        second.fail("no route");
        job.finish();
    });
    let lines = clikit::spans(&sink.finish().err);
    assert_eq!(lines.len(), 4);
    assert_eq!(text_of(&lines[0]), "▲ above the bars");
    assert!(text_of(&lines[1]).starts_with("✓ first "));
    assert_eq!(text_of(&lines[2]), "✗ second  no route");
    assert!(text_of(&lines[3]).starts_with("✗ Job (1/2, "));
    assert_eq!(lines[2][0].style.role(), Some(Role::Error));
}

// ── a block that is redrawn in place ─────────────────────────────────────────

#[test]
fn a_live_block_for_a_log_comes_at_most_so_often() {
    let run = capture(Mode::Plain, || {
        let mut live = Live::new().every(std::time::Duration::from_millis(40));
        live.draw(|| clikit::kv(&[("rate", "30")]));
        live.draw(|| clikit::kv(&[("rate", "29")])); // too soon
        std::thread::sleep(std::time::Duration::from_millis(60));
        live.draw(|| clikit::kv(&[("rate", "28")]));
        live.draw(|| clikit::kv(&[("rate", "27")])); // too soon, but it is the last state
    });
    assert_eq!(run.err, "  rate: 30\n  rate: 28\n  rate: 27\n", "dropping the block ends it");
    assert_eq!(run.out, "", "the block is status: it goes to standard error");
}

#[test]
fn a_live_block_starts_anew_after_its_end() {
    let run = capture(Mode::Agent, || {
        let mut live = Live::new();
        live.draw(|| clikit::kv(&[("a", "1"), ("b", "2")]));
        live.end();
        live.end(); // nothing is left to print
        live.draw(|| clikit::kv(&[("a", "1")])); // the same line again, but in a new block
        live.end();
    });
    assert_eq!(run.err, "a: 1\nb: 2\na: 1\n");
}

#[test]
fn a_live_block_keeps_the_width_and_the_environment_around_it() {
    let run = Session::new(Mode::Rich).width(24).env("NO_COLOR", "1").env("CLI_QUIET", "1").run(|| {
        let mut live = Live::new();
        live.draw(|| {
            assert_eq!(clikit::width(), 24);
            clikit::info("dropped: the run is quiet");
            clikit::hr();
        });
    });
    assert_eq!(run.err, format!("{}\x1b[K\n\x1b[J", "─".repeat(24)));
}

// ── sparklines and meters ────────────────────────────────────────────────────

#[test]
fn spark_and_meter_fit_in_a_cell() {
    let run = Session::new(Mode::Rich).env("NO_COLOR", "1").run(|| {
        let rates = [0.0, 12.0, 30.0, f64::NAN, f64::INFINITY, 30.0];
        assert_eq!(clikit::spark(&rates, 0), "▁▄█  █");
        assert_eq!(clikit::spark(&rates, 2), " █", "the last two: a gap and a value");
        assert_eq!(clikit::spark(&[], 8), "");
        assert_eq!(clikit::spark(&[-2.0, -1.0], 0), "▁▅", "below zero the scale ends at zero");
        assert_eq!(clikit::meter(0.5, 1.0, 5), "███░░");
        assert_eq!(clikit::meter(f64::NAN, 1.0, 3), "░░░");
        assert_eq!(clikit::meter(1.0, 1.0, 0), "");
        clikit::table(&[["kind", "last"], ["depth", clikit::spark(&rates, 0).as_str()], ["日本", "1"]]);
    });
    assert_eq!(run.out, "  kind   last\n  ─────  ──────\n  depth  ▁▄█  █\n  日本   1\n");
    let coloured = capture(Mode::Rich, || {
        let meter = clikit::style("yellow", clikit::meter(3.0, 4.0, 4));
        assert_eq!(meter, "\x1b[33m███\x1b[2m░\x1b[0m\x1b[0m", "the colour around it is the colour of the bar");
        clikit::kv(&[("lag", meter)]);
    });
    let line = &clikit::spans(&coloured.out)[0];
    let bar = line.iter().find(|span| span.text == "███").expect("the filled part is one run");
    assert_eq!((bar.style.color, bar.style.dim), (Some(Color::Yellow), false));
    let rest = line.iter().find(|span| span.text == "░").unwrap();
    assert_eq!((rest.style.color, rest.style.dim), (Some(Color::Yellow), true));
}

// ── help pages from plain data ───────────────────────────────────────────────

fn git() -> Help {
    Help::new("git")
        .about("Version control")
        .option(Opt::new("-C <path>", "Run as if started there"))
        .option(Opt::new("--version", "Show the version").local())
        .command(Cmd::new("status", "Show what changed").option(Opt::new("-s, --short", "One line per file")))
        .command(
            Cmd::new("remote", "Other copies of the repository")
                .command(Cmd::new("add", "Add one").args("<name> <url>").option(Opt::new("-f", "Fetch it at once")))
                .command(Cmd::new("remove", "Forget one").args("<name>").example("git remote remove origin")),
        )
}

#[test]
fn help_for_commands_inside_commands() {
    let page = git();
    let agent = |work: &dyn Fn() -> i32| {
        let mut status = 0;
        let run = capture(Mode::Agent, || status = work());
        (status, run.out, run.err)
    };
    let (_, out, _) = agent(&|| page.print_for(&[]));
    assert_eq!(
        out,
        "git - Version control\nusage: git <command> [args]\ncommands:\n  status  Show what changed\n    \
         -s, --short  One line per file\n  remote  Other copies of the repository\n  remote add <name> <url>  Add one\n    \
         -f  Fetch it at once\n  remote remove <name>  Forget one\noptions:\n  -C <path>  Run as if started there\n  \
         --version  Show the version\n"
    );
    assert_eq!(out, page.agent());
    let (status, out, _) = agent(&|| page.print_for(&["remote", "remove"]));
    assert_eq!(status, 0);
    assert_eq!(
        out,
        "git remote remove <name>  Forget one\n  -C <path>  Run as if started there\n  e.g. git remote remove origin\n",
        "an option of the program alone (--version) is not listed with a command"
    );
    let (status, out, err) = agent(&|| page.print_for(&["remote", "rename"]));
    assert_eq!((status, out.as_str()), (2, ""));
    assert_eq!(err, "error: unknown command 'rename'; commands: add remove\n");
    assert_eq!(agent(&|| page.unknown("stat")).2, "error: unknown command 'stat'; commands: status remote\n");
    assert_eq!(page.agent_for(&["nope"]), None);

    let people = capture(Mode::Plain, || {
        assert_eq!(page.print_for(&["remote"]), 0);
        assert_eq!(page.unknown("stat"), 2);
    });
    assert_eq!(
        people.out,
        "git remote - Other copies of the repository\n\nUSAGE\n  git remote [options] <command>\n\nOPTIONS\n  \
         -C <path>  Run as if started there\n\nCOMMANDS\n  add     Add one\n  remove  Forget one\n"
    );
    assert_eq!(
        people.err,
        "[ERROR] unknown command 'stat'. Did you mean 'status'?\nRun 'git help' to see every command.\n"
    );
}

#[test]
fn help_without_commands_and_what_tab_completes() {
    let page = Help::new("wc").version("2.0").args("<file>...").option(Opt::new("-l, --lines", "Count lines"));
    assert_eq!(page.agent(), "wc 2.0\nusage: wc <file>...\noptions:\n  -l, --lines  Count lines\n");
    let people = capture(Mode::Plain, || page.print());
    assert_eq!(people.out, "wc 2.0\n\nUSAGE\n  wc [options] <file>...\n\nOPTIONS\n  -l, --lines  Count lines\n");

    let page = git();
    assert_eq!(page.complete("st"), ["status", "remote", "help", "exit"], "the editor keeps those that fit");
    assert_eq!(page.complete("help "), ["status", "remote"]);
    assert_eq!(page.complete("remote "), ["add", "remove"]);
    assert_eq!(page.complete("remote add -"), ["-f", "-C", "--help"]);
    assert_eq!(page.complete("status -"), ["--short", "-C", "--help"]);
    assert_eq!(page.complete("status file "), Vec::<String>::new());
    assert_eq!(page.complete("-"), ["-C", "--version", "--help"], "before a command: the program's own options");

    // With the line editor, that is a prompt for a program that parses its own commands.
    let run = Session::new(Mode::Rich).env("CLI_INTERACTIVE", "1").stdin("rem\t ad\t\r").run(|| {
        let words = |before: &str| page.complete(before).into_iter().map(clikit::Candidate::from).collect::<Vec<_>>();
        let mut editor = clikit::Editor::new().completer(words);
        assert_eq!(editor.read("git> "), clikit::Read::Line("remote  add ".to_string()));
    });
    assert!(run.err.contains("remote  add"), "{}", run.err);
    assert_eq!(page.complete("remote   add -"), ["-f", "-C", "--help"], "more than one space between words");
}

// ── spans on a timeline, and coloured cells ──────────────────────────────────

#[test]
fn timeline_spans_through_the_builder() {
    let rows = [
        vec!["2026-03-14 09:00", "pass", "first", "", "2026-03-14 09:40"],
        vec!["2026-03-14 10:00", "pass", "second", "", "..."],
    ];
    let run = Session::new(Mode::Plain).width(50).run(|| {
        clikit::Timeline::new().now("2026-03-14 11:00").print(&rows);
        clikit::Timeline::new().vertical(true).print(&rows);
    });
    assert_eq!(
        run.out,
        "        2026-03-14 09:00     10:00\n  pass  [=============]      [===================>\n  \
         *  2026-03-14 09:00 - 2026-03-14 09:40  pass  first\n  *  2026-03-14 10:00 - ...               pass  second\n"
    );
    // A status colour in a label keeps the columns straight.
    let run = Session::new(Mode::Rich).run(|| {
        let lost = clikit::style("red", "lost");
        clikit::Timeline::new().vertical(true).print(&[["1", "tracking", lost.as_str()], ["2", "tracking", "found"]]);
    });
    let lines = clikit::spans(&run.out);
    assert_eq!(text_of(&lines[0]), "  ●  1  tracking  lost");
    assert_eq!(lines[0].last().unwrap().style.color, Some(Color::Red));
}
