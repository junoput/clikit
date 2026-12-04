//! A block of any content that is redrawn in place: a table of rates, a few key-values.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::ctx::{self, Mode, Scope};
use crate::layout::fit;
use crate::text::width;

/// How often a log or an agent gets the block, unless [`Live::every`] says otherwise.
const EVERY: Duration = Duration::from_secs(5);

/// A block that is redrawn in place, on standard error: for `status --watch` and its kind.
///
/// Each [`draw`](Live::draw) prints a block with the usual calls ([`table`](crate::table),
/// [`kv`](crate::kv), anything) and it takes the place of the block before. Status lines that
/// arrive meanwhile go above it. [`end`](Live::end), or dropping it, leaves the last block on
/// the screen.
///
/// | Reader | Gets |
/// |---|---|
/// | a person at a terminal | the block, redrawn in place |
/// | a log | the block when it is first drawn, then at most every five seconds, and at the end |
/// | an agent | at the same moments, only the lines that were not in the block it saw last |
///
/// A block that did not change is not printed again.
///
/// ```
/// let mut live = clikit::Live::new();
/// for second in 0..3 {
///     let rate = format!("{} /s", 30 - second);
///     live.draw(|| clikit::table(&[["kind", "rate"], ["depth", rate.as_str()], ["lidar", "10 /s"]]));
/// }
/// live.end();
/// ```
///
/// One thing is redrawn at a time: a `Live` block, a [`Progress`](crate::Progress) bar and a
/// group of [`Tasks`](crate::Tasks) do not share the screen.
pub struct Live {
    /// The lines of the last block that was drawn.
    last: Vec<String>,
    /// The lines of the last block a log or an agent got.
    printed: Vec<String>,
    /// When that was.
    at: Option<Instant>,
    /// The lines on the screen that the next drawing replaces.
    drawn: usize,
    every: Duration,
    ended: bool,
    /// The sink the block was made in. It is drawn there, whichever thread draws it.
    home: Option<ctx::Shared>,
}

impl Default for Live {
    fn default() -> Live {
        Live::new()
    }
}

impl Live {
    /// A block that is not on the screen yet.
    pub fn new() -> Live {
        Live {
            last: Vec::new(),
            printed: Vec::new(),
            at: None,
            drawn: 0,
            every: EVERY,
            ended: false,
            home: ctx::current(),
        }
    }

    /// How often a log or an agent gets the block: at most once in this time. A person at a
    /// terminal sees every drawing.
    pub fn every(mut self, time: Duration) -> Live {
        self.every = time;
        self
    }

    /// Draw the block: what `block` prints takes the place of what the call before printed.
    /// Content and status lines both go into the block, in the order they are printed, and
    /// are written for the reader of standard error, where the block is drawn.
    pub fn draw(&mut self, block: impl FnOnce()) {
        let _home = ctx::enter_home(&self.home);
        let t = ctx::theme();
        // The block is printed into a buffer of its own: same reader, same width, same environment.
        let (mut env, real_env) = ctx::env_view();
        let columns = ctx::width();
        env.insert("COLUMNS".to_string(), columns.to_string());
        let text = Arc::new(Mutex::new(String::new()));
        let mut scope = Scope::with_themes(t, t, env, real_env);
        let buffer = text.clone();
        scope.writer = Some(Box::new(move |_, piece| buffer.lock().unwrap_or_else(|e| e.into_inner()).push_str(piece)));
        {
            let _inside = ctx::enter(Arc::new(Mutex::new(scope)));
            block();
        }
        let text = std::mem::take(&mut *text.lock().unwrap_or_else(|e| e.into_inner()));
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        // Blank lines at the end of a block are not part of it.
        while lines.last().is_some_and(|line| line.is_empty()) {
            lines.pop();
        }
        self.ended = false;
        if t.mode != Mode::Rich {
            self.last = lines;
            if self.at.map_or(true, |at| at.elapsed() >= self.every) {
                self.print();
            }
            return;
        }
        // A line that is too long would wrap, and the next drawing would start too low.
        let ellipsis = t.g("…", "~");
        for line in &mut lines {
            if width(line) > columns {
                *line = fit(line, columns, 'l', ellipsis);
            }
        }
        let body: String = lines.iter().map(|line| format!("{line}\x1b[K\n")).collect();
        let up = if self.drawn > 0 { format!("\x1b[{}A", self.drawn) } else { String::new() };
        let again = format!("{body}\x1b[J");
        let live = ctx::Live { clear: format!("\x1b[{}A\x1b[J", lines.len()), text: again.clone() };
        ctx::live(&format!("{up}{again}"), if lines.is_empty() { None } else { Some(live) });
        self.drawn = lines.len();
        self.last = lines;
    }

    /// What a log or an agent gets: the block, or the lines of it that are new.
    fn print(&mut self) {
        if self.last == self.printed {
            return;
        }
        let agent = ctx::theme().mode == Mode::Agent;
        let mut text = String::new();
        for line in &self.last {
            if !agent || (!line.is_empty() && !self.printed.contains(line)) {
                text.push_str(line);
                text.push('\n');
            }
        }
        ctx::err(&text);
        self.printed = self.last.clone();
        self.at = Some(Instant::now());
    }

    /// End the block. Its last state stays on the screen; a log or an agent gets that state
    /// now, if it was held back. Drawing again after this starts a new block.
    pub fn end(&mut self) {
        if self.ended {
            return;
        }
        self.ended = true;
        let _home = ctx::enter_home(&self.home);
        if ctx::theme().mode == Mode::Rich {
            if self.drawn > 0 {
                ctx::live("", None);
            }
        } else {
            self.print();
        }
        // What is drawn after this is a new block.
        (self.drawn, self.at) = (0, None);
        self.last.clear();
        self.printed.clear();
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.end();
    }
}
