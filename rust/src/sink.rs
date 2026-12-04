//! Print into a buffer instead of the terminal: for a panel in a window of your own, for a
//! reply on a connection, for anything that is not the process's standard output and error.
//!
//! A [`Sink`] has its own mode, width, environment and standard input, and touches none of the
//! real ones. Several can be in use at once, each on its own threads, while the process's
//! terminal keeps its own mode.
//!
//! ```
//! use clikit::{Mode, Sink};
//!
//! let sink = Sink::new(Mode::Agent).width(120);
//! sink.run(|| {
//!     clikit::ok("Built");
//!     clikit::list(&["a", "b"]);
//! });
//! let printed = sink.finish();
//! assert_eq!(printed.err, "ok: Built\n");
//! assert_eq!(printed.out, "- a\n- b\n");
//! ```

use std::collections::HashMap;
use std::sync::Mutex;

use crate::ctx::{self, Mode, Scope, Shared, Stream};

/// What was printed into a [`Sink`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Captured {
    /// Standard output: content.
    pub out: String,
    /// Standard error: status lines and prompts.
    pub err: String,
}

/// A place to print into, with a mode and a width of its own.
///
/// Code that runs inside [`Sink::run`] prints into the sink. So does code on another thread
/// that runs inside [`Handle::enter`], and so do the [`Tasks`](crate::Tasks),
/// [`Progress`](crate::Progress) and [`Live`](crate::Live) that were made inside the sink,
/// wherever they are used later: a task handed to a worker thread still reports to the sink it
/// came from.
///
/// ```
/// use clikit::{Mode, Sink};
///
/// let sink = Sink::new(Mode::Plain);
/// let handle = sink.handle();
/// std::thread::spawn(move || handle.enter(|| clikit::ok("from a worker"))).join().unwrap();
/// assert_eq!(sink.finish().err, "[OK] from a worker\n");
/// ```
///
/// A sink starts 80 columns wide with a UTF-8 locale and no other environment variable, so
/// what it prints does not depend on where the program runs. Without input, a prompt inside a
/// sink gets no answer: it takes its default, or fails.
pub struct Sink {
    scope: Shared,
    mode: Mode,
}

impl Sink {
    /// A sink for a reader in `mode`.
    pub fn new(mode: Mode) -> Sink {
        let mut env = HashMap::new();
        env.insert("COLUMNS".to_string(), "80".to_string());
        env.insert("LANG".to_string(), "en_US.UTF-8".to_string());
        Sink { scope: Shared::new(Mutex::new(Scope::new(mode, env, ""))), mode }
    }

    /// How wide the output may be, in columns. Tables, timelines and bars fit themselves to it.
    pub fn width(self, columns: usize) -> Sink {
        self.env("COLUMNS", &columns.max(1).to_string())
    }

    /// Set an environment variable for what is printed here, such as `NO_COLOR`, `CLI_QUIET`
    /// or `CLI_MODE_STDERR`.
    pub fn env(self, name: &str, value: &str) -> Sink {
        {
            let mut scope = ctx::locked(&self.scope);
            scope.env.insert(name.to_string(), value.to_string());
            scope.retheme(self.mode);
        }
        self
    }

    /// What prompts will read. With `CLI_INTERACTIVE=1` these are key presses.
    pub fn stdin(self, text: &str) -> Sink {
        ctx::locked(&self.scope).input.extend(text.bytes());
        self
    }

    /// Get every piece of text at the moment it is printed, for a reader that wants lines as
    /// they come. Nothing is kept for [`Sink::take`] and [`Sink::finish`] then.
    ///
    /// The function is called on the thread that prints, while the sink is busy: it must not
    /// print with this crate itself.
    ///
    /// ```
    /// use clikit::{Mode, Sink, Stream};
    /// use std::sync::mpsc::channel;
    ///
    /// let (lines, reader) = channel();
    /// let sink = Sink::new(Mode::Agent).on_write(move |stream, text| {
    ///     let _ = lines.send((stream, text.to_string()));
    /// });
    /// sink.run(|| clikit::warn("disk almost full"));
    /// assert_eq!(reader.recv().unwrap(), (Stream::Err, "warn: disk almost full\n".to_string()));
    /// ```
    pub fn on_write(self, write: impl FnMut(Stream, &str) + Send + 'static) -> Sink {
        ctx::locked(&self.scope).writer = Some(Box::new(write));
        self
    }

    /// A handle that prints into this sink from any thread.
    pub fn handle(&self) -> Handle {
        Handle { scope: self.scope.clone() }
    }

    /// Run `work` on this thread with everything it prints going into the sink.
    pub fn run<R>(&self, work: impl FnOnce() -> R) -> R {
        self.handle().enter(work)
    }

    /// What was printed since the last call, and forget it: for reading while work goes on.
    pub fn take(&self) -> Captured {
        let mut scope = ctx::locked(&self.scope);
        Captured { out: std::mem::take(&mut scope.out), err: std::mem::take(&mut scope.err) }
    }

    /// End the capture and return what was printed. What a handle prints after this is dropped.
    pub fn finish(self) -> Captured {
        let mut scope = ctx::locked(&self.scope);
        scope.closed = true;
        Captured { out: std::mem::take(&mut scope.out), err: std::mem::take(&mut scope.err) }
    }
}

/// Prints into a [`Sink`] from any thread. It can be cloned and sent.
#[derive(Clone)]
pub struct Handle {
    scope: Shared,
}

impl Handle {
    /// The sink this thread is printing into right now, if any: to take along to a thread
    /// that is about to be started.
    pub fn current() -> Option<Handle> {
        ctx::current().map(|scope| Handle { scope })
    }

    /// Run `work` on this thread with everything it prints going into the sink. When it
    /// returns, the thread prints where it printed before.
    pub fn enter<R>(&self, work: impl FnOnce() -> R) -> R {
        let _entered = ctx::enter(self.scope.clone());
        work()
    }
}

/// Write to standard output the way the crate does: into the [`Sink`] this thread prints into,
/// otherwise to the real standard output. For what a program prints itself, next to what this
/// crate prints for it.
pub fn print(text: &str) {
    ctx::out(text);
}
