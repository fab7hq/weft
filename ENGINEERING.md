# How Weft's code is written

[ARCHITECTURE.md](ARCHITECTURE.md) says what the parts are. This file says how each part is written, and what checks it.

**Every rule names its check:** the compiler, a lint, a test, or a reader. "Reader" means that no tool can see it, so whoever reviews the change looks for it.

## Shape

| Rule | Why | Checked by |
| --- | --- | --- |
| Dependencies point inward: apps → protocol → rules | The rules can be tested alone, and a second app cannot disagree with the first | `tests/the_layers_hold.rs` |
| The core decides and does nothing: state and event in, new state and a list of effects out. Time and ids come in with the event | Any order of events can be tried in a test, in microseconds | `the_layers_hold.rs`; random orders in `weft-core` |
| The daemon does and does not decide: it saves, then carries the effects out, and what happened comes back as an event | A crash in between leaves something known | Reader |
| A view draws. What it draws is a view model: plain data and the acts it offers | A screen is tested without a screen | Reader; the view models' tests |
| Each fact has one owner. Everybody else holds a copy and never edits it | Two owners disagree sooner or later | Reader |
| What differs between harnesses, tunnels or readers of speech is data, or an adapter behind one trait, made in one place | A new one is a new file, not a change in ten | `the_harnesses_are_data.rs`, `the_tunnels_are_data.rs` |
| Each request of an app is a type with one handler | Nothing is taken apart twice, and a missing case does not compile | The compiler |
| A function stays under 100 lines, a file under 1,000 before its tests | What does not fit in the head hides faults | `clippy::too_many_lines`; `tests/the_files_stay_small.rs` |

## Data

| Rule | Why | Checked by |
| --- | --- | --- |
| Parse once, at the edge: a message, an event or a kept file becomes a type before it goes further in | Past the edge nobody asks again whether a field is there | Reader |
| A word not known reads as "not known", never as the first of a list | A guess shown as a fact is a lie | Tests of each kept format |
| States are enums. A state that cannot be cannot be written | The compiler finds the case that was forgotten | The compiler, where no `_` stands for the rest; reader |
| Kept files are written whole or not at all, by the one module that owns them | A crash leaves the old file, not half of the new one | Reader; the owner's tests |
| A kept file that cannot be read is put aside and said, never written over | It is the person's data | The owner's tests |

## Threads

Weft uses threads and channels, no async runtime.

| Rule | Why | Checked by |
| --- | --- | --- |
| One loop owns the daemon's state. Nothing slow runs on it: no network, no waiting for a program, no large file | One slow act would stop every agent and every window. One exception: a coach's Git steps, 20 seconds at most, as they must stay in order | Reader; `tests/a_slow_ringframe_stops_nothing.rs` |
| Slow work goes to a thread and comes back as a message | The loop stays the only writer | Reader |
| A thread has a name, an owner, and a way to end. It ends when its channel closes | A thread nobody can end is a leak | Reader |
| No lock is held while sending, waiting, reading or writing | Two threads waiting for each other never go on | `clippy::significant_drop_in_scrutinee`; reader |
| A queue filled from outside has a limit, and it is said what happens at it | A slow phone must not fill the computer's memory | Tests of each queue |
| A wait has a time limit | What never answers is an error too | Reader |

## Failures

| Rule | Why | Checked by |
| --- | --- | --- |
| What can go wrong outside is a `Result` with a code. The apps turn the code into words | A person can act on it, and a test can name it | Reader |
| `unwrap` is for tests. `expect` says why it cannot fail, and is only for a fault in our own code | A panic is a bug report, not an answer to bad input | `clippy::unwrap_used` |
| Input from outside never panics, whatever it is | A stranger could end the program | Tests with broken input at each edge |
| A result thrown away says why, beside it | "It cannot fail" and "nobody looked" read the same | Reader |
| A panic in a helper thread is told to the loop, which says so to the person | A thread that died silently looks like slow work | Reader |

## Memory and `unsafe`

| Rule | Why | Checked by |
| --- | --- | --- |
| `unsafe` only to call the system, in a small function that is safe to call from anywhere | One place to read, and to get right | Reader |
| Each `unsafe` block does one thing and has a `SAFETY:` line that says why it holds | The reader checks the reason, not the hope | `clippy::undocumented_unsafe_blocks` |
| What grows with use has a limit: a transcript in memory, a cache, a list of ids already seen | Weft runs for weeks | Reader |
| Processes, sockets and temporary files belong to a value that ends them when it is dropped | Every way out cleans up, also the unexpected one | Reader |

## What comes from outside

A device, a harness, a repository and a downloaded file are all outside. Weft is a utility, not a security product: these rules keep it running and keep the person's words private. They do not guard the person from what they
choose to do.

| Rule | Why | Checked by |
| --- | --- | --- |
| A message has a largest size | One message must not end the program | Tests at each edge |
| Before a device has signed in it can say hello or ask to be paired, and nothing else | The rest is not a stranger's business | `weft-remote/tests/allow.rs` |
| A path from outside is resolved, then compared with the folder it must stay in | `..` and links lead out | Tests of files |
| No key, token or word of a conversation is in a log, an error or a program's arguments | Those are read by others | Reader |
| Packages have no known hole, and a licence we can ship with | | `cargo deny check` |

## Tests

| Rule | Why |
| --- | --- |
| A fix comes with a test that fails without it | Otherwise nobody knows that it was fixed |
| A test goes through the public way in, and looks at what a person or another program would see | It survives a change inside |
| A harness is stood in for by its own captured events | An invented event proves nothing |
| A test waits for something to happen, never for a time to pass | Time differs on every machine |

## Names and comments

- A name says what a thing is to the person, in the words of the screens. No `Manager`, `Helper`, `Util`.
- A comment says why, or what must hold. The code says what.
- A lint is switched off at one place at a time, with `#[expect(…, reason = "…")]`.

## Sources

[Pragmatic Rust Guidelines](https://microsoft.github.io/rust-guidelines/), [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/), [Functional core, imperative shell](https://www.destroyallsoftware.com/screencasts/catalog/functional-core-imperative-shell),
[Parse, don't validate](https://lexi-lambda.github.io/blog/2019/11/05/parse-don-t-validate/), [Ports and adapters](https://alistair.cockburn.us/hexagonal-architecture).
