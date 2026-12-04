//! The reader of the output: the mode, the colours and symbols that follow from it, and the
//! three streams. Everything else in the crate prints and reads through this module, which
//! is what lets a [`crate::Sink`] capture a run.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock};
use std::time::{Duration, Instant};

/// Who the output is written for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// A person at a terminal: colours, symbols, animation, key-driven prompts.
    Rich,
    /// A pipe, a file, CI: the same words without escape codes or animation.
    Plain,
    /// An LLM agent: only what is needed, in as few tokens as possible.
    Agent,
}

impl Mode {
    /// The name used by `CLI_MODE`: `rich`, `plain` or `agent`.
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Rich => "rich",
            Mode::Plain => "plain",
            Mode::Agent => "agent",
        }
    }

    /// The reverse of [`Mode::as_str`].
    pub fn parse(name: &str) -> Option<Mode> {
        match name {
            "rich" => Some(Mode::Rich),
            "plain" => Some(Mode::Plain),
            "agent" => Some(Mode::Agent),
            _ => None,
        }
    }
}

impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

pub(crate) const RESET: &str = "\x1b[0m";
pub(crate) const BOLD: &str = "\x1b[1m";
pub(crate) const DIM: &str = "\x1b[2m";
pub(crate) const RED: &str = "\x1b[31m";
pub(crate) const GREEN: &str = "\x1b[32m";
pub(crate) const YELLOW: &str = "\x1b[33m";
pub(crate) const BLUE: &str = "\x1b[34m";
pub(crate) const MAGENTA: &str = "\x1b[35m";
pub(crate) const CYAN: &str = "\x1b[36m";
pub(crate) const GRAY: &str = "\x1b[90m";

/// Environment variables that common agent harnesses set.
const HARNESSES: [&str; 7] =
    ["CLAUDECODE", "CURSOR_AGENT", "GEMINI_CLI", "CODEX_SANDBOX", "OPENCODE", "AI_AGENT", "AGENT"];

#[derive(Clone, Copy, Debug)]
pub(crate) struct Theme {
    pub mode: Mode,
    pub color: bool,
    /// Unicode symbols; only ever true in rich mode.
    pub utf: bool,
}

impl Theme {
    fn detect(env: &dyn Fn(&str) -> Option<String>, tty: bool, mode: Option<Mode>, color: Option<bool>) -> Theme {
        let mode =
            mode.or_else(|| env("CLI_MODE").and_then(|m| Mode::parse(&m))).unwrap_or_else(|| Theme::auto(env, tty));
        let locale =
            env("LC_ALL").or_else(|| env("LC_CTYPE")).or_else(|| env("LANG")).unwrap_or_default().to_ascii_lowercase();
        let utf = locale.contains("utf-8") || locale.contains("utf8") || (cfg!(windows) && env("WT_SESSION").is_some());
        Theme {
            mode,
            color: mode == Mode::Rich && color.unwrap_or_else(|| env("NO_COLOR").is_none()),
            utf: mode == Mode::Rich && utf,
        }
    }

    fn auto(env: &dyn Fn(&str) -> Option<String>, tty: bool) -> Mode {
        match env("CLI_AGENT").as_deref() {
            Some("1" | "true" | "yes") => return Mode::Agent,
            Some("0" | "false" | "no") => {}
            _ => {
                if HARNESSES.iter().any(|name| env(name).is_some()) {
                    return Mode::Agent;
                }
            }
        }
        if env("TERM").as_deref() == Some("dumb") {
            return Mode::Plain;
        }
        if env("FORCE_COLOR").is_some_and(|v| v != "0") {
            return Mode::Rich;
        }
        if tty {
            Mode::Rich
        } else {
            Mode::Plain
        }
    }

    /// A colour code, or nothing when colours are off.
    pub fn c(&self, code: &'static str) -> &'static str {
        if self.color {
            code
        } else {
            ""
        }
    }

    /// The Unicode symbol, or its ASCII stand-in.
    pub fn g(&self, unicode: &'static str, ascii: &'static str) -> &'static str {
        if self.utf {
            unicode
        } else {
            ascii
        }
    }
}

/// Counters that belong to a run, not to a call.
#[derive(Default)]
pub(crate) struct State {
    pub step_i: u32,
    pub step_n: u32,
}

/// What is being redrawn in place on standard error: a block of task lines, or a progress bar.
/// A status line that arrives meanwhile goes above it: `clear`, the line, then `text` again.
#[derive(Clone)]
pub(crate) struct Live {
    /// Moves to where the drawing starts and erases it.
    pub clear: String,
    /// Draws it again.
    pub text: String,
}

/// One of the two streams a program writes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    /// Standard output: content.
    Out,
    /// Standard error: status lines, progress, prompts.
    Err,
}

/// Gets every piece of text as it is printed, in place of the two buffers.
pub(crate) type Writer = Box<dyn FnMut(Stream, &str) + Send>;

/// A captured run: its own mode, environment, input and output.
pub(crate) struct Scope {
    pub live: Option<Live>,
    /// For standard error: status lines, progress, prompts.
    pub theme: Theme,
    /// For standard output: content.
    pub theme_out: Theme,
    pub env: HashMap<String, String>,
    /// Variables that are not in `env` are looked up in the real environment.
    pub real_env: bool,
    pub out: String,
    pub err: String,
    pub writer: Option<Writer>,
    /// The capture has ended: what is printed now is dropped.
    pub closed: bool,
    pub input: VecDeque<u8>,
    pub state: State,
}

impl Scope {
    pub fn new(mode: Mode, env: HashMap<String, String>, input: &str) -> Scope {
        let plain = Theme { mode, color: false, utf: false };
        let mut scope = Scope::with_themes(plain, plain, env, false);
        scope.input = input.bytes().collect();
        scope.retheme(mode);
        scope
    }

    /// A scope that prints the way these themes say, whatever its environment holds.
    pub fn with_themes(theme: Theme, theme_out: Theme, env: HashMap<String, String>, real_env: bool) -> Scope {
        Scope {
            live: None,
            theme,
            theme_out,
            env,
            real_env,
            out: String::new(),
            err: String::new(),
            writer: None,
            closed: false,
            input: VecDeque::new(),
            state: State::default(),
        }
    }

    fn lookup(&self, name: &str) -> Option<String> {
        match self.env.get(name) {
            Some(value) => Some(value.clone()).filter(|v| !v.is_empty()),
            None if self.real_env => real_env(name),
            None => None,
        }
    }

    /// Work out colours and symbols again: the mode or the environment has changed.
    pub fn retheme(&mut self, mode: Mode) {
        let lookup = |name: &str| self.lookup(name);
        let theme_out = Theme::detect(&lookup, false, Some(mode), None);
        let theme = Theme::detect(&lookup, false, Some(stderr_mode(&lookup).unwrap_or(mode)), None);
        (self.theme, self.theme_out) = (theme, theme_out);
    }

    fn write(&mut self, stream: Stream, text: &str) {
        if self.closed || text.is_empty() {
            return;
        }
        match (self.writer.as_mut(), stream) {
            (Some(writer), _) => writer(stream, text),
            (None, Stream::Out) => self.out.push_str(text),
            (None, Stream::Err) => self.err.push_str(text),
        }
    }
}

/// A scope that several threads can print into.
pub(crate) type Shared = Arc<Mutex<Scope>>;

pub(crate) fn locked(scope: &Shared) -> MutexGuard<'_, Scope> {
    scope.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

thread_local! {
    static SCOPE: RefCell<Option<Shared>> = const { RefCell::new(None) };
}

/// The scope this thread prints into, if its output is captured.
pub(crate) fn current() -> Option<Shared> {
    SCOPE.with(|s| s.borrow().clone())
}

/// Puts back, when dropped, the scope the thread printed into before.
pub(crate) struct Entered(Option<Shared>);

impl Drop for Entered {
    fn drop(&mut self) {
        let before = self.0.take();
        SCOPE.with(|s| *s.borrow_mut() = before);
    }
}

/// From now until the guard is dropped, this thread prints into `scope`.
pub(crate) fn enter(scope: Shared) -> Entered {
    Entered(SCOPE.with(|s| s.borrow_mut().replace(scope)))
}

/// Print into the scope something was made in, wherever it is used: a task handed to a worker
/// thread still belongs to the capture it came from.
pub(crate) fn enter_home(home: &Option<Shared>) -> Option<Entered> {
    home.as_ref().map(|scope| enter(scope.clone()))
}

pub(crate) fn in_scope() -> bool {
    SCOPE.with(|s| s.borrow().is_some())
}

struct Forced {
    mode: Option<Mode>,
    color: Option<bool>,
}

static FORCED: RwLock<Forced> = RwLock::new(Forced { mode: None, color: None });
/// What was decided for standard output and for standard error.
static THEME: RwLock<Option<(Theme, Theme)>> = RwLock::new(None);
static STATE: Mutex<State> = Mutex::new(State { step_i: 0, step_n: 0 });
static LIVE: Mutex<Option<Live>> = Mutex::new(None);
/// The terminal's width and when it was asked for: asking means running `stty`.
static WIDTH: Mutex<Option<(Instant, usize)>> = Mutex::new(None);

fn real_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// An environment variable, if it is set to something.
pub(crate) fn env(name: &str) -> Option<String> {
    match current() {
        Some(scope) => locked(&scope).lookup(name),
        None => real_env(name),
    }
}

/// Every variable the scope of this thread sets itself, and whether the real ones show through.
pub(crate) fn env_view() -> (HashMap<String, String>, bool) {
    match current() {
        Some(scope) => {
            let scope = locked(&scope);
            (scope.env.clone(), scope.real_env)
        }
        None => (HashMap::new(), true),
    }
}

pub(crate) fn flag(name: &str) -> bool {
    env(name).is_some()
}

/// `CLI_MODE_STDERR`: a mode for standard error alone.
fn stderr_mode(env: &dyn Fn(&str) -> Option<String>) -> Option<Mode> {
    env("CLI_MODE_STDERR").and_then(|mode| Mode::parse(&mode))
}

/// The themes of standard output and of standard error. Each stream is judged on its own: with
/// `tool > file` the content is plain and the status lines at the terminal stay rich.
fn themes() -> (Theme, Theme) {
    if let Some(scope) = current() {
        let scope = locked(&scope);
        return (scope.theme_out, scope.theme);
    }
    if let Some(themes) = *THEME.read().unwrap_or_else(|e| e.into_inner()) {
        return themes;
    }
    let forced = FORCED.read().unwrap_or_else(|e| e.into_inner());
    // Without a Windows API call we cannot switch the console to ANSI ourselves.
    let ansi = !cfg!(windows) || real_env("WT_SESSION").is_some() || real_env("TERM").is_some();
    let out = Theme::detect(&real_env, ansi && io::stdout().is_terminal(), forced.mode, forced.color);
    let err_mode = forced.mode.or_else(|| stderr_mode(&real_env));
    let err = Theme::detect(&real_env, ansi && io::stderr().is_terminal(), err_mode, forced.color);
    *THEME.write().unwrap_or_else(|e| e.into_inner()) = Some((out, err));
    (out, err)
}

/// The theme of standard error: status lines, progress, prompts.
pub(crate) fn theme() -> Theme {
    themes().1
}

/// The theme of standard output: content.
pub(crate) fn theme_out() -> Theme {
    themes().0
}

fn force(change: impl Fn(&mut Forced)) {
    if let Some(scope) = current() {
        let mut scope = locked(&scope);
        let themes = {
            let lookup = |name: &str| scope.lookup(name);
            let apply = |theme: Theme| {
                let mut forced = Forced { mode: Some(theme.mode), color: None };
                change(&mut forced);
                Theme::detect(&lookup, false, forced.mode, forced.color)
            };
            (apply(scope.theme), apply(scope.theme_out))
        };
        (scope.theme, scope.theme_out) = themes;
        return;
    }
    change(&mut FORCED.write().unwrap_or_else(|e| e.into_inner()));
    *THEME.write().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The mode in use, for standard output: what a program's own content should follow.
///
/// Each stream is judged on its own. With `tool > file` or `tool | grep x` this is
/// [`Mode::Plain`] while [`status_mode`] stays [`Mode::Rich`] at the terminal. `CLI_MODE`,
/// [`set_mode`] and agent detection set both.
pub fn mode() -> Mode {
    theme_out().mode
}

/// The mode of standard error: status lines, progress bars and prompts.
pub fn status_mode() -> Mode {
    theme().mode
}

/// True when the output is being read by an LLM agent.
pub fn is_agent() -> bool {
    theme_out().mode == Mode::Agent
}

/// True when output is coloured: rich mode, and colours not turned off (`NO_COLOR`,
/// `--no-color`, [`set_color`]). For a program that draws something of its own.
pub fn color() -> bool {
    theme_out().color
}

/// True when Unicode symbols are used: rich mode with a UTF-8 locale. Otherwise the ASCII
/// stand-ins are (`+` for `✓`, `#` for `█`).
pub fn unicode() -> bool {
    theme_out().utf
}

/// Force a mode for the rest of the run, whatever the environment says.
pub fn set_mode(mode: Mode) {
    force(|f| f.mode = Some(mode));
}

/// Go back to choosing the mode from the environment.
pub fn auto_mode() {
    force(|f| f.mode = None);
}

/// Turn colours off (or back on) without changing the mode.
pub fn set_color(on: bool) {
    force(|f| f.color = Some(on));
}

/// The mode and colour that were forced, to put back later with [`set_forced`].
pub(crate) fn forced() -> (Option<Mode>, Option<bool>) {
    if let Some(scope) = current() {
        let theme = locked(&scope).theme_out;
        return (Some(theme.mode), Some(theme.color));
    }
    let forced = FORCED.read().unwrap_or_else(|e| e.into_inner());
    (forced.mode, forced.color)
}

pub(crate) fn set_forced(mode: Option<Mode>, color: Option<bool>) {
    force(|f| (f.mode, f.color) = (mode, color));
}

/// Puts the mode and the colours back, when dropped, to what they were when it was made.
pub struct ModeGuard {
    mode: Option<Mode>,
    color: Option<bool>,
}

/// Remember the mode; it is put back when the guard is dropped.
///
/// For a program with its own command prompt: `--agent`, `--plain` and `--no-color` on one line
/// (see [`crate::clap::try_parse_from`]) and [`set_mode`] inside a command should not outlast it.
///
/// ```
/// {
///     let _line = clikit::mode_guard();
///     clikit::set_mode(clikit::Mode::Agent); // what `--agent` on that line does
/// }
/// // Here the mode is what it was.
/// ```
pub fn mode_guard() -> ModeGuard {
    let (mode, color) = forced();
    ModeGuard { mode, color }
}

impl Drop for ModeGuard {
    fn drop(&mut self) {
        set_forced(self.mode, self.color);
    }
}

/// The mode, if [`set_mode`] forced one, or the one of a captured run. Child processes are
/// told about it.
pub(crate) fn forced_mode() -> Option<Mode> {
    if let Some(scope) = current() {
        return Some(locked(&scope).theme_out.mode);
    }
    FORCED.read().unwrap_or_else(|e| e.into_inner()).mode
}

pub(crate) fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    match current() {
        Some(scope) => f(&mut locked(&scope).state),
        None => f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner())),
    }
}

fn with_live<R>(f: impl FnOnce(&mut Option<Live>) -> R) -> R {
    match current() {
        Some(scope) => f(&mut locked(&scope).live),
        None => f(&mut LIVE.lock().unwrap_or_else(|e| e.into_inner())),
    }
}

/// Draw something that is redrawn in place (`text`), and say how a status line gets past it.
/// `None` when the drawing has ended.
pub(crate) fn live(text: &str, now: Option<Live>) {
    err(text);
    with_live(|slot| *slot = now);
}

/// A status line. It goes above whatever is being redrawn in place.
pub(crate) fn status(line: &str) {
    match with_live(|slot| slot.clone()) {
        Some(live) => err(&format!("{}{line}{}", live.clear, live.text)),
        None => err(line),
    }
}

/// Write content to standard output.
pub(crate) fn out(text: &str) {
    // Content printed while something is redrawn in place goes above it, like a status line.
    // Only when both are on the terminal: content on its way to a file or a pipe is not in
    // the way.
    let on_screen = theme_out().mode == Mode::Rich;
    if let Some(live) = with_live(|slot| slot.clone()).filter(|_| on_screen) {
        err(&live.clear);
        out_raw(text);
        err(&live.text);
        return;
    }
    out_raw(text);
}

fn out_raw(text: &str) {
    if let Some(scope) = current() {
        return locked(&scope).write(Stream::Out, text);
    }
    let mut stream = io::stdout().lock();
    let _ = stream.write_all(text.as_bytes());
    let _ = stream.flush();
}

/// Write status to standard error.
pub(crate) fn err(text: &str) {
    if let Some(scope) = current() {
        return locked(&scope).write(Stream::Err, text);
    }
    let mut stream = io::stderr().lock();
    let _ = stream.write_all(text.as_bytes());
    let _ = stream.flush();
}

pub(crate) fn stdin_tty() -> bool {
    !in_scope() && io::stdin().is_terminal()
}

pub(crate) fn stderr_tty() -> bool {
    !in_scope() && io::stderr().is_terminal()
}

/// The terminal's width in columns: `COLUMNS` when it is set, otherwise what the terminal says
/// (asked at most once a second), otherwise 80.
pub fn width() -> usize {
    if let Some(columns) = env("COLUMNS").and_then(|c| c.parse::<usize>().ok()).filter(|c| *c > 0) {
        return columns;
    }
    if stdin_tty() && cfg!(unix) {
        // A second is soon enough to notice a resized window, and a progress bar asks often.
        let mut cached = WIDTH.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, columns)) = *cached {
            if at.elapsed() < Duration::from_secs(1) {
                return columns;
            }
        }
        let size = std::process::Command::new("stty")
            .arg("size")
            .stdin(std::process::Stdio::inherit())
            .stderr(std::process::Stdio::null())
            .output();
        if let Ok(size) = size {
            let text = String::from_utf8_lossy(&size.stdout);
            if let Some(columns) = text.split_whitespace().nth(1).and_then(|c| c.parse().ok()) {
                if columns > 0 {
                    *cached = Some((Instant::now(), columns));
                    return columns;
                }
            }
        }
    }
    80
}

fn chomp(mut line: String) -> String {
    if line.ends_with('\n') {
        line.pop();
        if cfg!(windows) && line.ends_with('\r') {
            line.pop();
        }
    }
    line
}

fn scoped_input<R>(f: impl FnOnce(&mut VecDeque<u8>) -> R) -> Option<R> {
    current().map(|scope| f(&mut locked(&scope).input))
}

/// One line of standard input, without its newline. `None` at the end of the input.
pub(crate) fn read_line() -> Option<String> {
    let scoped = scoped_input(|input| {
        if input.is_empty() {
            return None;
        }
        let mut bytes = Vec::new();
        while let Some(byte) = input.pop_front() {
            if byte == b'\n' {
                break;
            }
            bytes.push(byte);
        }
        Some(String::from_utf8_lossy(&bytes).into_owned())
    });
    if let Some(line) = scoped {
        return line;
    }
    let mut line = String::new();
    match io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(chomp(line)),
    }
}

/// Like [`read_line`], but gives up after `wait`. Used for agents, which must never hang.
pub(crate) fn read_line_timeout(wait: Duration) -> Option<String> {
    if in_scope() {
        return read_line();
    }
    // One reader thread for the whole run. The rendezvous channel keeps it from reading more
    // than one line ahead of what was asked for.
    static LINES: OnceLock<Mutex<Receiver<Option<String>>>> = OnceLock::new();
    let lines = LINES.get_or_init(|| {
        let (tx, rx) = sync_channel(0);
        std::thread::spawn(move || loop {
            let mut line = String::new();
            let read = io::stdin().lock().read_line(&mut line);
            let item = match read {
                Ok(0) | Err(_) => None,
                Ok(_) => Some(chomp(line)),
            };
            let done = item.is_none();
            if tx.send(item).is_err() || done {
                break;
            }
        });
        Mutex::new(rx)
    });
    lines.lock().unwrap_or_else(|e| e.into_inner()).recv_timeout(wait).ok().flatten()
}

/// What one attempt to read a byte gave.
pub(crate) enum Byte {
    Got(u8),
    /// Nothing yet: a raw terminal read timed out.
    Nothing,
    End,
}

pub(crate) fn read_byte() -> Byte {
    let scoped = scoped_input(|input| input.pop_front());
    if let Some(byte) = scoped {
        return byte.map_or(Byte::End, Byte::Got);
    }
    let mut buffer = [0u8; 1];
    match io::stdin().lock().read(&mut buffer) {
        Ok(1) => Byte::Got(buffer[0]),
        // A terminal in raw mode with a read timeout reports "nothing yet" as a zero-length read.
        Ok(_) if io::stdin().is_terminal() => Byte::Nothing,
        _ => Byte::End,
    }
}
