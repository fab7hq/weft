# How Weft is built

Weft runs coding agents side by side on the person's machine. One daemon owns the work. The apps show it and pass on what the person decides.

[ENGINEERING.md](ENGINEERING.md) says how the code is written.

```
desktop app ──┐                         ┌── agent: Claude Code
              ├── socket ── weftd ──────┼── agent: Codex
weft remote ──┘                │        └── agent: …
   │                           │
   └── tunnel ── web app       └── ringframe ── .fab7/rf/
```

## The parts

| Crate | Job | May use |
| --- | --- | --- |
| `weft-core` | Rules, view models and words. Touches no file, clock or program | Parsers only |
| `weft-proto` | What the daemon and the apps say to each other: one line of JSON for each message | `weft-core` |
| `weftd` | The daemon: agents, teams, delivery, files | `weft-core`, `weft-proto`, `weft-term`, `ringframe` |
| `weft-desktop` | The desktop app, drawn with GPUI | `weft-core`, `weft-proto`, `weft-term` |
| `weft-remote` | The way in for the web app: tunnel, sign-in, push. A client like the desktop app | `weft-core`, `weft-proto` |
| `weft-term` | A terminal screen, without its program | Nothing of Weft |
| `ringframe` | Eval, Seal and the ledger. Knows nothing of Weft | Nothing of Weft |

`tests/the_layers_hold.rs` fails when a crate uses what it may not.

## The daemon

**One loop owns the state.** Everything that happens arrives in its queue as a `Wake`: a request from an app, an event of an agent, a tick, the answer of a worker. The loop changes the state, answers, and tells every app what changed.

- Each app has a thread that reads its socket. Each agent has threads that read and write its process.
- Slow work runs on a thread of its own and comes back as a `Wake`. The app that asked gets its answer then.
- An act carries an id. The same id twice is done once, so an app that lost its connection can ask again safely.

There is no async runtime: threads and channels are enough for tens of agents.

## An agent

An agent is a harness running without a terminal, as a child of the daemon. `weftd/src/agent` hides how it speaks:

| Part | What it does |
| --- | --- |
| `Session` | One process: starts it, writes to it, ends it with all it started |
| `Protocol` | One way of speaking. `stream_json`, `app_server` and `acp` turn a harness's lines into the same events |
| Harness file | What a harness does differently, as data, from the [fab7](https://github.com/fab7hq/fab7) repository |

The person can move an agent into its harness's own terminal and back. Only one of the two runs at a time.

## Speech

The apps only record. `weft hear`, a program of its own, turns the sound into words: the daemon starts it at the first recording and lets it end after a quiet minute. Only then does the system get back the hundred megabytes and more
that a language takes. A fault in it ends its recordings, and no agent.

## A message

| State | Meaning |
| --- | --- |
| Waiting | Kept on disk, not handed over yet |
| Handed | Given to the harness, which has not named it yet |
| (gone from the queue) | The harness named it: it arrived |
| Not sent | It was never handed over |
| Unconfirmed | It was handed over and gave no sign |

A message is kept before it is handed over, so a crash never loses it and never sends it twice. Weft does not send again by itself: the person chooses.

## Teams, Eval and Seal

- A team is a folder of files in the project. The rules in `weft-core/src/weave` say what comes next; the daemon does it.
- Eval and Seal belong to RingFrame. The daemon calls it and never writes its ledger.

## The desktop app

| Part | Job |
| --- | --- |
| `store` | A copy of what the daemon last said |
| `places` | Where the person is |
| `acts` | What the person can do. Every click and key becomes an act |
| Views | Draw the store. They keep nothing about the work |

## From another device

`weft remote` is a program of its own, so a fault in it ends no agent. It opens a tunnel the person has installed, checks who asks, and passes on only what a device may ask. Conversations go straight between the device and
the machine. The [web app](https://github.com/fab7hq/weft-app) has a small Worker that signs people in and keeps the machines' addresses.

## What is kept

| Where | What |
| --- | --- |
| `~/.fab7/weft/config.toml` | Settings. The person may edit it |
| `~/.fab7/weft/` | Open projects, accounts, undelivered messages, receipts, files sent, voice packs |
| `~/.fab7/weft/remote/` | This machine's keys and its paired devices |
| `<project>/.fab7/weaves/` | The project's teams, made to be committed |
| `<project>/.fab7/weft/` | The state of work under way |
| `<project>/.fab7/rf/` | RingFrame's ledger. Only `ringframe` writes it, and it only adds |

Conversations stay in each harness's own files. Weft reads them and keeps no copy.

## Adding to it

| To add | Do |
| --- | --- |
| A harness that speaks a known way | A file in fab7's `products/weft/harnesses/`, and its captured events as a test |
| A new way of speaking | One type that implements `Protocol`, and its line in `agent::protocol` |
| A tunnel | A file in fab7's `products/weft/tools/`. No code |
| A reader of speech | One type that implements `Reads` in `weftd/src/voice` |
| A request | A `Call` in `weft-proto`, its handler in the daemon, and a line in `weft-remote` if a device may ask it |
| A settings page | A file in `weft-desktop/src/sheets` and its row in the list |

## Made with

| For | Used | Why |
| --- | --- | --- |
| Everything here | Rust | One program to install, no runtime, memory safety |
| Desktop | GPUI | Native, fast, and the same on macOS and Linux |
| File viewer | A web view with the web app's viewer | One viewer for both apps |
| Terminal | `alacritty_terminal`, `portable-pty` | A proven terminal, without its window |
| Device connections | `tungstenite`, `ureq`, `rustls` | Work with threads, need no runtime |
| Speech | `tinyasr` | Runs on the machine, costs nothing |
