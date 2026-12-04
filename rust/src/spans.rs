//! Rich output as data: lines of runs, each with its text and its style, for a reader that
//! draws text itself (a panel in a window, a web page) and has no use for escape codes.
//!
//! ```
//! use clikit::{Color, Mode, Role, Sink};
//!
//! let sink = Sink::new(Mode::Rich);
//! sink.run(|| clikit::ok("Built"));
//! let lines = clikit::spans(&sink.finish().err);
//! assert_eq!(lines[0][0].text, "✓");
//! assert_eq!(lines[0][0].style.color, Some(Color::Green));
//! assert_eq!(lines[0][0].style.role(), Some(Role::Ok));
//! assert_eq!(lines[0][1].text, " Built");
//! ```

use crate::text::columns;

/// The named colours that [`style`](crate::style) accepts and the crate uses itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Color {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
    Gray,
}

/// What a colour means where the crate chooses it: for a theme that has its own colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// Green: something worked, the filled part of a bar.
    Ok,
    /// Red: something failed.
    Error,
    /// Yellow: something needs attention.
    Warning,
    /// Blue: something worth knowing, a directory in a tree.
    Info,
    /// Cyan: what is being pointed at or still running: a spinner, a bullet, the pointer of a menu.
    Accent,
    /// Gray or dimmed: frames, rules, notes, what matters less.
    Muted,
}

/// How a run of text looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub color: Option<Color>,
    pub background: Option<Color>,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
}

impl Style {
    /// What the colour stands for in this crate's own output: green is ok, red an error,
    /// yellow a warning, blue information, cyan an accent, gray or dimmed text is muted.
    ///
    /// Two places use colour to tell things apart and mean nothing by it: the tracks of a
    /// [`timeline`](crate::timeline), and text a program coloured itself with
    /// [`style`](crate::style). There, go by [`Style::color`].
    pub fn role(&self) -> Option<Role> {
        match self.color {
            Some(Color::Green) => Some(Role::Ok),
            Some(Color::Red) => Some(Role::Error),
            Some(Color::Yellow) => Some(Role::Warning),
            Some(Color::Blue) => Some(Role::Info),
            Some(Color::Cyan) => Some(Role::Accent),
            Some(Color::Gray) => Some(Role::Muted),
            None if self.dim => Some(Role::Muted),
            _ => None,
        }
    }

    /// True for text without any colour or weight.
    pub fn is_plain(&self) -> bool {
        *self == Style::default()
    }

    /// Apply one number of a "select graphic rendition" code.
    fn apply(&mut self, code: u32) {
        let color = |n: u32| match n {
            0 => Color::Black,
            1 => Color::Red,
            2 => Color::Green,
            3 => Color::Yellow,
            4 => Color::Blue,
            5 => Color::Magenta,
            6 => Color::Cyan,
            _ => Color::White,
        };
        match code {
            0 => *self = Style::default(),
            1 => self.bold = true,
            2 => self.dim = true,
            3 => self.italic = true,
            4 => self.underline = true,
            7 => self.inverse = true,
            22 => (self.bold, self.dim) = (false, false),
            23 => self.italic = false,
            24 => self.underline = false,
            27 => self.inverse = false,
            30..=37 => self.color = Some(color(code - 30)),
            39 => self.color = None,
            40..=47 => self.background = Some(color(code - 40)),
            49 => self.background = None,
            90 => self.color = Some(Color::Gray),
            91..=97 => self.color = Some(color(code - 90)),
            100 => self.background = Some(Color::Gray),
            101..=107 => self.background = Some(color(code - 100)),
            _ => {}
        }
    }
}

/// A run of text in one style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

/// One column of the screen: a character with the marks that sit on it. The second column of
/// a wide character holds nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Cell {
    text: String,
    style: Style,
}

const BLANK: Cell = Cell { text: String::new(), style: BLANK_STYLE };
const BLANK_STYLE: Style =
    Style { color: None, background: None, bold: false, dim: false, italic: false, underline: false, inverse: false };

/// As much of a terminal as this crate uses: it takes what was printed, escape codes and all,
/// and holds the lines that are on the screen as a result.
///
/// What is redrawn in place (a progress bar, a group of tasks, a [`Live`](crate::Live) block, a
/// menu) arrives as "go up three lines, erase, draw again". Feed everything to a `Screen` and
/// read [`Screen::lines`] after each piece: the lines that changed are the ones to draw again.
///
/// ```
/// use clikit::{Mode, Screen, Sink};
///
/// let sink = Sink::new(Mode::Rich).env("NO_COLOR", "1");
/// let mut screen = Screen::new();
/// sink.run(|| {
///     let mut bar = clikit::Progress::new(4, "Copy");
///     bar.set(2);
///     screen.feed(&sink.take().err);
///     assert!(screen.text().starts_with("⠋ Copy ████████████░░░░░░░░░░░░  50% 2/4"));
///     bar.set(4);
/// });
/// screen.feed(&sink.finish().err);
/// assert!(screen.text().starts_with("✓ Copy (4/4, "));
/// ```
#[derive(Clone, Debug, Default)]
pub struct Screen {
    rows: Vec<Vec<Cell>>,
    row: usize,
    column: usize,
    style: Style,
    /// The start of an escape sequence whose end has not arrived yet.
    pending: String,
}

impl Screen {
    /// An empty screen with the cursor in its first column.
    pub fn new() -> Screen {
        Screen::default()
    }

    /// Take in what was printed. It may come in pieces of any size.
    pub fn feed(&mut self, text: &str) {
        let joined;
        let text = if self.pending.is_empty() {
            text
        } else {
            joined = std::mem::take(&mut self.pending) + text;
            &joined
        };
        let mut chars = text.char_indices().peekable();
        while let Some((at, c)) = chars.next() {
            match c {
                '\x1b' => {
                    let rest = &text[at..];
                    match sequence(rest) {
                        Sequence::Incomplete => {
                            self.pending = rest.to_string();
                            return;
                        }
                        Sequence::Other(len) => skip(&mut chars, at + len),
                        Sequence::Csi(len, numbers, kind) => {
                            self.control(&numbers, kind);
                            skip(&mut chars, at + len);
                        }
                    }
                }
                '\n' => (self.row, self.column) = (self.row + 1, 0),
                '\r' => self.column = 0,
                '\x08' => self.column = self.column.saturating_sub(1),
                '\t' => self.column = (self.column / 8 + 1) * 8,
                c if (c as u32) < 0x20 || c == '\x7f' => {}
                c => self.put(c),
            }
        }
    }

    fn control(&mut self, numbers: &[u32], kind: char) {
        let n = numbers.first().copied().filter(|n| *n > 0).unwrap_or(1) as usize;
        match kind {
            'm' if numbers.is_empty() => self.style = Style::default(),
            'm' => numbers.iter().for_each(|code| self.style.apply(*code)),
            'A' => self.row = self.row.saturating_sub(n),
            'B' => self.row += n,
            'C' => self.column += n,
            'D' => self.column = self.column.saturating_sub(n),
            'G' => self.column = n - 1,
            'K' => match numbers.first().copied().unwrap_or(0) {
                0 => self.cut_row(),
                _ => {
                    // To the start of the line, or all of it: blanks, so that what follows stays put.
                    let (row, upto) = (self.row, self.column);
                    let all = numbers.first() == Some(&2);
                    if let Some(cells) = self.rows.get_mut(row) {
                        let end = if all { cells.len() } else { cells.len().min(upto + 1) };
                        cells[..end].iter_mut().for_each(|cell| *cell = Cell { text: " ".into(), style: BLANK_STYLE });
                    }
                }
            },
            'J' => {
                self.cut_row();
                self.rows.truncate(self.row + 1);
            }
            _ => {}
        }
    }

    /// Erase from the cursor to the end of its line.
    fn cut_row(&mut self) {
        let (row, column) = (self.row, self.column);
        if let Some(cells) = self.rows.get_mut(row) {
            cells.truncate(column);
        }
    }

    fn put(&mut self, c: char) {
        while self.rows.len() <= self.row {
            self.rows.push(Vec::new());
        }
        let (style, column) = (self.style, self.column);
        let cells = &mut self.rows[self.row];
        let wide = columns(c);
        if wide == 0 {
            // A mark that sits on the character before it.
            if let Some(cell) = column.checked_sub(1).and_then(|before| cells.get_mut(before)) {
                cell.text.push(c);
            }
            return;
        }
        while cells.len() < column + wide {
            cells.push(Cell { text: " ".into(), style: BLANK_STYLE });
        }
        // Half of a wide character that is written over leaves a space where the other half was.
        if cells[column].text.is_empty() && column > 0 {
            cells[column - 1] = Cell { text: " ".into(), style: BLANK_STYLE };
        }
        if cells.get(column + wide).is_some_and(|after| after.text.is_empty()) {
            cells[column + wide] = Cell { text: " ".into(), style: BLANK_STYLE };
        }
        cells[column] = Cell { text: c.to_string(), style };
        if wide == 2 {
            cells[column + 1] = BLANK;
        }
        self.column += wide;
    }

    /// The lines on the screen, each as runs of text in one style. Empty lines at the bottom
    /// are left out.
    pub fn lines(&self) -> Vec<Vec<Span>> {
        let mut lines: Vec<Vec<Span>> = Vec::new();
        for cells in &self.rows {
            let mut line: Vec<Span> = Vec::new();
            for cell in cells {
                match line.last_mut() {
                    Some(span) if span.style == cell.style => span.text.push_str(&cell.text),
                    _ if cell.text.is_empty() => {}
                    _ => line.push(Span { text: cell.text.clone(), style: cell.style }),
                }
            }
            lines.push(line);
        }
        while lines.last().is_some_and(|line| line.iter().all(|span| span.text.trim().is_empty())) {
            lines.pop();
        }
        lines
    }

    /// The lines on the screen as plain text, one line each, without styles.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for line in self.lines() {
            line.iter().for_each(|span| text.push_str(&span.text));
            text.push('\n');
        }
        text
    }
}

fn skip(chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>, upto: usize) {
    while chars.peek().is_some_and(|(at, _)| *at < upto) {
        chars.next();
    }
}

enum Sequence {
    /// Its end is not there yet.
    Incomplete,
    /// `ESC [ numbers letter`: its length in bytes, the numbers, the letter.
    Csi(usize, Vec<u32>, char),
    /// An escape sequence the screen has no use for: its length in bytes.
    Other(usize),
}

/// Read the escape sequence that `text` starts with.
fn sequence(text: &str) -> Sequence {
    let mut chars = text.char_indices().skip(1);
    match chars.next() {
        None => Sequence::Incomplete,
        Some((_, '[')) => {
            for (at, c) in chars {
                if ('\x40'..='\x7e').contains(&c) {
                    let inside = &text[2..at];
                    // A private sequence (`ESC [ ? 25 l`, the cursor) is none of ours.
                    if inside.starts_with(['?', '>', '<', '=']) {
                        return Sequence::Other(at + 1);
                    }
                    let numbers = inside.split([';', ':']).filter_map(|n| n.parse().ok()).collect();
                    return Sequence::Csi(at + 1, numbers, c);
                }
            }
            Sequence::Incomplete
        }
        Some((at, c)) => Sequence::Other(at + c.len_utf8()),
    }
}

/// Rich output as lines of styled runs: what a terminal would show after `rich` was printed
/// to it, with the colours as data.
///
/// Escape codes that move the cursor or erase are carried out, so the result of a bar or a
/// block that was redrawn many times is its last state. One `Vec` per line. See [`Screen`] to
/// follow output while it is still coming.
///
/// ```
/// use clikit::{Mode, Sink, Style};
///
/// let sink = Sink::new(Mode::Rich);
/// sink.run(|| clikit::table(&[["kind", "rate"], ["depth", "30 /s"]]));
/// let lines = clikit::spans(&sink.finish().out);
/// assert_eq!(lines.len(), 3);
/// assert_eq!(lines[0][1].text, "kind   rate");
/// assert!(lines[0][1].style.bold);
/// assert_eq!(lines[2][0].style, Style::default());
/// ```
pub fn spans(rich: &str) -> Vec<Vec<Span>> {
    let mut screen = Screen::new();
    screen.feed(rich);
    screen.lines()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(lines: &[Vec<Span>]) -> Vec<String> {
        lines.iter().map(|line| line.iter().map(|span| span.text.as_str()).collect()).collect()
    }

    #[test]
    fn styles_become_runs() {
        let lines = spans("\x1b[32m✓\x1b[0m Built\n\x1b[1m\x1b[36m[1/2] \x1b[0m\x1b[1mBuild\x1b[0m\n");
        assert_eq!(lines.len(), 2);
        assert_eq!(
            lines[0][0],
            Span { text: "✓".into(), style: Style { color: Some(Color::Green), ..Style::default() } }
        );
        assert_eq!(lines[0][1], Span { text: " Built".into(), style: Style::default() });
        assert!(lines[1][0].style.bold && lines[1][0].style.color == Some(Color::Cyan));
        assert_eq!(lines[1][0].style.role(), Some(Role::Accent));
        assert!(lines[1][1].style.bold && lines[1][1].style.color.is_none());
    }

    #[test]
    fn what_is_redrawn_in_place_is_replaced() {
        // A bar, erased by a line that takes its place.
        assert_eq!(plain(&spans("\rCopy ██░░  50%\x1b[K\r\x1b[K● Copy (2/4)\n")), ["● Copy (2/4)"]);
        // A block of two lines, drawn twice, then a status line that goes above it.
        let block = |a: &str, b: &str| format!("{a}\x1b[K\n{b}\x1b[K\n\x1b[J");
        let mut text = block("depth  30 /s", "lidar  10 /s");
        text += &format!("\x1b[2A{}", block("depth  28 /s", "lidar  10 /s"));
        text += &format!("\x1b[2A\x1b[J[ok] saved\n{}", block("depth  28 /s", "lidar  10 /s"));
        assert_eq!(plain(&spans(&text)), ["[ok] saved", "depth  28 /s", "lidar  10 /s"]);
    }

    #[test]
    fn a_sequence_may_arrive_in_two_pieces() {
        let mut screen = Screen::new();
        screen.feed("a\x1b[3");
        screen.feed("1mb\x1b");
        screen.feed("[0m\x1b[?25lc");
        let lines = screen.lines();
        assert_eq!(plain(&lines), ["abc"]);
        assert_eq!(lines[0][1].style.color, Some(Color::Red));
        assert!(lines[0][2].style.is_plain());
    }

    #[test]
    fn wide_characters_and_cursor_moves() {
        // The cursor goes back over two columns: one wide character.
        assert_eq!(plain(&spans("ab日\x1b[2DX")), ["abX "]);
        assert_eq!(plain(&spans("abc\x1b[2D\x1b[K")), ["a"]);
        assert_eq!(plain(&spans("e\u{301}x")), ["e\u{301}x"]);
        assert_eq!(spans("one\n\n"), vec![vec![Span { text: "one".into(), style: Style::default() }]]);
    }
}
