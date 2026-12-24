<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/weft-banner-dark.svg">
    <img alt="Weft" src="assets/weft-banner-light.svg" width="378">
  </picture>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/weft-eval-dark.webp">
    <img alt="Weft desktop workspace showing an independent Eval report with cited lines, confidence dots, and standing decisions beside a finished agent turn." src="assets/weft-eval-light.webp" width="880">
  </picture>
</p>
<p align="center"><sub>Weft desktop, illustrative, with sample data.
<a href="https://docs.getfab7.com/weft/getting-started">Get started</a> ·
<a href="https://docs.getfab7.com/weft/teams">Teams</a> ·
<a href="https://docs.getfab7.com/adlc">Your ADLC</a></sub></p>

Weft checks what your coding agents call "done". When you ask for one, an Eval
has an independent reader you pick read the whole change against your messages,
re-read only what it is unsure of, and show what to look at with cited lines —
never calling the work done. Seal asks what you meant, one question at a time,
and every later Eval remembers your decisions.

With **[Teams](https://docs.getfab7.com/weft/teams)**, a lead and worker agents
run one kind of work on their own within your limits — started by your word, a
schedule, or a watched command, from four templates (software delivery, market
research, content writing, sales prospecting). Teams are plain files in your
repository, and never seal.

Around the check, every agent is in one place, at your desk or on your
phone. Weft has no model of its own: it shows what each agent's harness
reports. RingFrame is the warp, the fixed record; Weft is the thread
carried across it.

## What is here

- `weft-desktop`: the app, on macOS and Linux
- `weft`, `weftd`: the command line and the daemon that keeps your agents running
- `crates/ringframe`: Eval and Seal over the record in `.fab7/rf/`
- [weft.getfab7.com](https://weft.getfab7.com): the same agents from a phone
  or browser ([fab7hq/weft-app](https://github.com/fab7hq/weft-app))

Works with Claude Code, Codex, Antigravity and Grok Build.

## Install

Ask your coding agent to install and configure Weft from [`docs.getfab7.com/weft/llms.txt`](https://docs.getfab7.com/weft/llms.txt):

```text
Install and setup Weft for me, follow https://docs.getfab7.com/weft/llms.txt
```

Or run the installer directly:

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

Setting up your harness, Eval and Seal, and Weft on your phone:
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
