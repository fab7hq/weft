# Weft

Weft runs coding agents side by side on the person's machine. This repository holds its daemon, its desktop app and RingFrame.

Read [ARCHITECTURE.md](ARCHITECTURE.md) for the parts and how they work together, and [ENGINEERING.md](ENGINEERING.md) before writing code.

## Commands

```sh
cargo nextest run -p <crate>        # after each change
cargo nextest run --workspace       # before handing over, with the two below
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

Use nextest, not `cargo test`: some tests set `HOME` and need a process of their own.

`bin/reinstall-local` builds and installs Weft Local. It restarts the daemon and ends the agents running in it, so run it only when asked.

## Layout

| Crate | Job |
| --- | --- |
| `weft-core` | Rules and words. Touches no file, clock or program |
| `weft-proto` | What the daemon and the apps say to each other |
| `weftd` | The daemon. Owns sessions, teams and delivery |
| `weft-desktop` | The desktop app. Draws what the daemon says and decides nothing about the work |
| `weft-remote` | The connection for the web app |
| `weft-term` | A harness's own terminal, on the desktop |
| `ringframe` | Eval, Seal and the ledger. Knows nothing of Weft |

`tests/the_layers_hold.rs` checks which crate may depend on which.

## Rules

- **Name no harness in code.** What a harness does differently is in its file in the [fab7](https://github.com/fab7hq/fab7) repository, or behind the session interface in
  `weftd/src/agent`. `tests/the_harnesses_are_data.rs` checks it.
- **Send the person's words unchanged.**
- **Never send again by itself** when delivery is not confirmed. Show it and let the person choose.
- **Show what is not known as not known.** Never guess a state.
- **Read states from the harness's own events and codes,** never from the wording of a message or from its screen.
- **One writer per session.** End the headless process before opening the harness's terminal on it. Only the person types there.
- **Weft never grants a permission** and never starts a harness with one.
- **Only `ringframe` writes `.fab7/rf/`.** Old records stay readable and are never rewritten.
- **An error has a code.** The apps turn the code into a few words.

## Words

Every word on screen is in `crates/weft-core/src/words.rs`. After changing one:

```sh
WEFT_WRITE_WORDS=1 cargo test -p weft-core --test words_json
```

Then run `npm run words` in [weft-app](https://github.com/fab7hq/weft-app), which shows the same words.

`crates/weft-desktop/viewer/` is built in weft-app (`npm run viewer`). Do not edit it here.

## Code and tests

- A fix comes with a test that fails without it. Do not test colours, logos or icons.
- Tests call no model and no real harness: use the stand-ins in `tests/support` and the captured events in `crates/*/tests/fixtures`.
- Comments say what the code does now. No plan, phase, ticket or decision numbers.
- The tests in `tests/` start real daemons and wait on them. One that fails on a busy machine is run again alone before you call it a defect.
- Slow build? Check `du -sh target`. Run `cargo clean` only if `pgrep -fl cargo` shows nothing else using it.
- Stop a daemon you started by its process id. The person's own Weft may be running.
