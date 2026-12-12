<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/weft-banner-dark.svg">
    <img alt="Weft" src="assets/weft-banner-light.svg" width="378">
  </picture>
</p>

<p align="center">
  <img alt="Weft's walkthrough of one change: each one-line request goes out unchanged with its rules, a Plan, a /goal and a fix, Eval checks the work against the Asks, and Seal records the decision." src="assets/weft-sdlc.gif" width="880">
</p>
<p align="center"><sub>Weft's own screens, illustrative, with sample data.
<a href="https://docs.getfab7.com/weft/getting-started">Get started</a> ·
<a href="https://docs.getfab7.com/weft/teams">Teams</a> ·
<a href="https://docs.getfab7.com/weft/sdlc">Map your SDLC</a></sub></p>

Weft checks what your coding agents call "done". An Eval reads the whole
change at once with an independent reader you pick, re-reads only what it is
unsure of, and shows what to look at with cited lines and confidence dots —
never calling the work done. Seal asks what you meant, one question at a time,
and every later Eval remembers your decisions.

With **[Teams](https://docs.getfab7.com/weft/teams)**, a lead and worker agents
run one kind of work on their own within your limits — started by your word, a
schedule, or a watched command, from four templates (software delivery, market
research, content writing, sales prospecting). Teams are plain files in your
repository, never seal, and learn from your Seals.

Around the check, every agent is in one place, at your desk or on your
phone. It has no cloud model of its own: Sense, a small model that runs
on your machine, proposes each Ask's route and rules and reads an agent's
screen where its hooks are silent. RingFrame is the warp, the fixed
record; Weft is the thread carried across it.

## What is here

- `weft-desktop`: the app, on macOS and Linux
- `weft`, `weftd`: the command line and the daemon that keeps your agents running
- `crates/ringframe`: Ask, Eval and Seal over the record in `.fab7/rf/`
- [weft.getfab7.com](https://weft.getfab7.com): the same agents from a phone
  or browser ([fab7hq/weft-app](https://github.com/fab7hq/weft-app))

Works with Claude Code, Codex, Antigravity and Grok Build.

## Install

```sh
curl -fsSL https://github.com/fab7hq/weft/releases/latest/download/install.sh | sh
```

It installs the Weft app — in Applications on macOS, in your desktop's apps
on Linux — and `weft` and `ringframe`. On Linux it also installs git and the
libraries the app draws with, if missing, through your package manager. Open
Weft, or run `weft`. Run the same line again to install the next release.

On macOS, Homebrew installs the same app:

```sh
brew install --cask fab7hq/tap/weft
```

`brew upgrade --cask weft` installs the next release.

## Docs

Setting up your harness, the loop from Ask to Seal, and Weft on your phone:
**[docs.getfab7.com](https://docs.getfab7.com)**.

## Development

```sh
cargo build
cargo nextest run --workspace
./bin/reinstall-local                    # build and use Weft Local, beside the released Weft
./bin/reinstall-local --plugin --force   # and each harness's plugin from ../fab7, reinstalled
./bin/reinstall-local --release          # use the released Weft again
```

Docs and their walkthroughs live in [fab7hq/docs](https://github.com/fab7hq/docs),
pinned to a Weft release.

## Releases

Tagged `vX.Y.Z`: [Releases](https://github.com/fab7hq/weft/releases). Weft
takes the newest [fab7](https://github.com/fab7hq/fab7) release whose files it
reads: each release names its parts' schemas, and versions are each their own.

## License

Apache-2.0. Part of [Fab7](https://getfab7.com).
