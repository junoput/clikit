# clikit

Command-line output that adapts to whoever is reading it, for more than one language.

![A backup in four stages, each with its own bar, under one bar for the whole](docs/img/tasks.svg)

| Reader | Gets |
|---|---|
| a person at a terminal | colours, symbols, progress bars, spinners, timelines, trees, arrow-key menus, a file browser |
| a pipe, a log file, CI | the same words without escape codes or animation |
| both at once (`tool > file`) | plain content in the file, colours and live bars at the terminal |
| an LLM agent | only what is needed, in as few tokens as possible |

```
rich                                      plain                 agent
✓ Built                                   [OK] Built            ok: Built
⠹ Copying ████████████░░░░░░░░░░  50%     Copying: 50% (2/4)    (nothing yet)
✓ Copying (4/4, 1.1s)                     Copying: 100% (4/4)   Copying: 4/4 1.1s
❯ staging                                 choice [staging]:     Deploy to: staging
  production
```

## Features

Every picture is drawn by [`docs/render.py`](docs/render.py) from what the code prints at a
terminal, so it shows the real thing. The ones that move are recordings of a run as it happened,
the keys that were typed and their timing included. The Rust crate prints the same bytes as the
shell functions named in the pictures.

### Status lines and steps

![Two numbered steps with an info line, a green tick, a warning, an error and a hint](docs/img/messages.svg)

Info, ok, warning, error, numbered steps, hints. They go to standard error, so they never mix
with a program's output, and they appear above a live bar, not through it.

### Progress bar and spinner

![A finished bar and a finished spinner as one line each, a failed command with its output, and a live bar](docs/img/progress.svg)

A bar for work that can be counted, a spinner around a command. Finished work becomes one
line with the time it took; a command's output shows only when it fails.

### Several tasks under one total

![Five tasks: one skipped, two with sizes, speed and time left, one with a note, one failed, over the bar of the total](docs/img/stack.svg)

The stages of a job one after the other (the animation at the top of this page), or tasks side
by side. Each task can show sizes, its speed and the time left, or only a percentage and a
note; it can fail or be skipped; weights say how much of the total each one is.

### A block that is redrawn in place

![A table of two streams with sparklines, a buffer meter and a clock, updating in place under a warning](docs/img/live.svg)

Any content, drawn again where it stands: a table of live figures, a few key-values, a timeline
that grows. Status lines go above it. A log gets the block now and then instead of every
drawing, and an agent only the rows that changed.

### Tables

![A table with right-aligned numbers, and one whose long names are cut while the id column stays whole](docs/img/table.svg)

Columns align themselves, numbers to the right. Cells may be coloured, emoji and CJK text keep
the columns straight, and when the terminal is too narrow a column you name is never cut.

### Sparklines and meters

![A table whose cells hold a sparkline of recent values and a coloured meter of a buffer](docs/img/spark.svg)

How a figure went lately, and how full something is, each small enough for a table cell. The
meter takes the colour you give it. An agent gets the numbers: `29 (6..30)`, `3.2/8`.

### Headers, lists, key-values, boxes

![A header, a bulleted list, two aligned key-value lines and a box with a title](docs/img/layout.svg)

The small pieces most output is made of.

### Timelines

![Three devices' backups over three years, along a time axis and as one row per event](docs/img/timeline.svg)

Events on tracks: along an axis that fits the terminal, or one row per event, as long as it
needs to be. A track is anything: a device, a branch, a photo album.

![Builds as bars with gaps between them, deploys as dots, an incident as a bar hanging from a deploy](docs/img/spans.svg)

A row with an end is a span: something that lasted. A track of spans shows the gaps between
them, and a span that is still open runs up to now.

### Trees

![A tree of files with their sizes](docs/img/tree.svg)

From a list of paths, or from the files on disk.

### File browser

![The file browser with a directory open and the cursor inside it](docs/img/browse.svg)

Walk through a tree with the arrow keys and pick a file or a directory: the files on disk, or
any list of paths, such as the contents of an archive.

### Questions

![An answered menu, a confirmation and a list with two options ticked](docs/img/prompts.svg)

Menus, several choices, yes or no, text with suggestions, a hidden password. Escape goes back
one question. They work while the program's output is piped, and without a terminal they read
a line of standard input.

### Commands and help pages

![The help page of a small todo program](docs/img/help.svg)

Declare commands and options; parsing, help pages and error messages follow. In Rust the same
comes on top of clap, or from plain data for a program that parses its own commands.

### Interactive prompt

![A prompt that ran two commands and now shows the commands Tab can complete](docs/img/interactive.svg)

Any program with commands gets a prompt that runs them: Tab completion, history, Ctrl-C to
drop a line.

### A line editor for a prompt of your own

![A prompt completing a file name: the candidates as a list, each with a few words about it](docs/img/editor.svg)

For a program that is a shell itself (Rust): completion from your program with a list of what
each candidate is, names with spaces quoted for you, history kept in a file that is private to
its owner, lines with a secret kept out of that history, Ctrl-R, long lines.

### Output into a buffer, and as styled runs

![What a sink holds, shown in a box, and the same output as a table of runs with their style and role](docs/img/embed.svg)

For a program with a window of its own (Rust): print into a sink instead of the terminal, in
the mode and at the width you ask for, from any thread. Read it back as text with escape codes,
or as runs of text with a style and a role (ok, error, warning, muted), with what was redrawn in
place already resolved.

### And the small things

Durations (`3m 07s`), sizes (`27.9 GB`), stopwatches, the terminal's width, whether colours are on,
and text from somewhere else made safe to print: no escape codes, no line breaks.

## Implementations

| Language | Where | Use it for | Install |
|---|---|---|---|
| Shell (bash 3.2+, zsh 5.3+) | [`sh/`](sh/README.md) | scripts | copy `sh/cli.sh`, then `. ./cli.sh` |
| Rust (1.75+) | [`rust/`](rust/README.md) | programs, with or without clap | a git dependency on this repository |

Both print the same bytes for the same call. [`SPEC.md`](SPEC.md) is the contract, and
[`conformance/cases.txt`](conformance/cases.txt) holds 508 cases that both test suites run.

## Try it

```sh
sh/examples/demo.sh                                    # shell: a menu of every feature
cd rust && cargo run --features clap --example demo    # Rust: the same
```

Add `all` to run everything, `mock` for a pretend release that uses most features together, and
`CLI_AGENT=1` in front to see what an agent gets.

## Tests

```sh
sh/test/all.sh                              # shell: unit tests and conformance, in every shell found
cd rust && cargo test --all-features        # Rust: conformance, clap integration, API, doc tests
python3 conformance/terminal.py             # both, in a real terminal: Ctrl-C leaves it as it was
python3 docs/render.py                      # draw the pictures above again, from the shell implementation
```

## Adding a language

Read `SPEC.md`, write a driver for `conformance/cases.txt`, and make every case pass.
