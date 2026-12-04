//! Capture what a piece of code prints, for tests.
//!
//! A captured run has its own mode, environment and standard input, and touches none of the
//! real ones, so tests can run in parallel. It is a [`Sink`] that is entered, run and ended in
//! one call; use a [`Sink`] itself to capture in a program, or from several threads.
//!
//! ```
//! use clikit::testing::Session;
//! use clikit::Mode;
//!
//! let run = Session::new(Mode::Agent).run(|| {
//!     clikit::ok("Built");
//!     clikit::list(&["a", "b"]);
//! });
//! assert_eq!(run.err, "ok: Built\n");
//! assert_eq!(run.out, "- a\n- b\n");
//! ```

use crate::ctx::Mode;
use crate::sink::Sink;

pub use crate::sink::{print, Captured};

/// The setting for a captured run.
pub struct Session {
    sink: Sink,
}

impl Session {
    /// A run in `mode`, 80 columns wide, with a UTF-8 locale, no other environment variables
    /// and empty standard input.
    pub fn new(mode: Mode) -> Session {
        Session { sink: Sink::new(mode) }
    }

    /// Set an environment variable for the run, such as `NO_COLOR` or `CLI_QUIET`.
    pub fn env(self, name: &str, value: &str) -> Session {
        Session { sink: self.sink.env(name, value) }
    }

    /// How wide the output may be, in columns.
    pub fn width(self, columns: usize) -> Session {
        Session { sink: self.sink.width(columns) }
    }

    /// What prompts will read. With `CLI_INTERACTIVE=1` these are key presses.
    pub fn stdin(self, text: &str) -> Session {
        Session { sink: self.sink.stdin(text) }
    }

    /// Run `work` and return what it printed.
    pub fn run(self, work: impl FnOnce()) -> Captured {
        self.sink.run(work);
        self.sink.finish()
    }
}

/// Run `work` in `mode` and return what it printed. See [`Session`] for more control.
pub fn capture(mode: Mode, work: impl FnOnce()) -> Captured {
    Session::new(mode).run(work)
}
