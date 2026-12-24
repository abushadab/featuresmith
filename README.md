# Featuresmith

**Stop babysitting Claude Code. No drift. No over-engineering. Just the feature.**

You talk to one agent. It asks what is unclear, then runs the team in the background: spec, plan, code, test,
review. You get a finished git branch, and you ship the pull request.

![You talk to Featuresmith. It runs a spec team (research, write, review) and a build team (plan, code, test, review). You get a finished branch.](docs/featuresmith.png)

It is spec-driven development with one rule: if it's not needed, it doesn't get built.

```text
$ cd my-project
$ feat

you    Build a small web app for shared expenses. Friends add what each person
       paid, and the app shows who owes whom.

agent  One question: how should an expense be split?
         1. Equally, among the people you pick (recommended)
         2. Always equally among everyone
         3. Custom amounts per person
you    Option 1.

agent  The app is finished. All its tests passed, and a separate reviewer checked
       the code. It is on the branch build/shared-expenses-single. Nothing was pushed.
```

This is a real run, shortened. It took about 16 minutes. A smaller job, a one-page tip calculator, took
under 6. Your times will differ.

## Why you need it

One AI coding agent can write a feature alone, but the same things tend to go wrong:

| One agent alone | With Featuresmith |
| --- | --- |
| It builds more than you asked for. | Every new part of a spec needs a reason: who needs it now, and what breaks without it. |
| It guesses when your request is unclear. | It asks you first, with a recommendation. |
| It forgets decisions on longer work. | Spec and plan are saved in files, and each step has its own agent. |
| It says "done" and its own work is good. | A different agent reviews the code. |
| You have to check every step. | You answer a few questions and check one finished branch. |

## Install

You need [Claude Code](https://code.claude.com/docs/en/overview) and `git`, on Linux or macOS. On Windows,
use WSL. Featuresmith is free and uses your own Claude plan.

```bash
curl -fsSL https://raw.githubusercontent.com/abushadab/featuresmith/main/install.sh | sh
```

It installs one program in `~/.local/bin`, without `sudo`.

## Start

In your project, which must be a git repository:

```bash
feat
```

The first time, it shows your settings and asks if they are right. If you say yes, it also marks the
project as trusted in Claude Code. Then you say what you want, in plain words.

(`feat` is short for `featuresmith`. Both work.)

## How it works

You talk to one agent. It gives the work to background Claude Code sessions, and they use subagents for
each step. It picks one of two ways to work, and you can always choose the other:

- **Light**, for a clear, small change: one agent builds it, another reviews it.
- **Full**, for a new feature with open choices: it writes a spec and a plan, has both reviewed, then
  builds the feature and has the code reviewed. Changes to security, permissions, data or public APIs
  always start here.

Small technical questions it decides itself, and it tells you what it decided. Questions about the
product, safety or your data come to you.

## How is this different from Superpowers?

[Superpowers](https://github.com/obra/superpowers) is a great project. It has spec, plan and review too, works
in many more tools and has been used by many more people. Two things are different here:

- **Where the work happens.** Superpowers teaches your session a process. Featuresmith runs the process
  outside your session, so the agent you talk to stays free for you.
- **What the agents are told.** In the full flow, a new table, API or service must show why it is needed
  now, or it is left out. A code reviewer must try to prove its own findings wrong, and may not ask for "best
  practice" without a real risk.

The price: Featuresmith works only with Claude Code, and several agents use more of your plan than one session.
We have not measured the two against each other.

## Commands

| Command | What it does |
| --- | --- |
| `feat` | Start the agent |
| `feat -- --continue` | Continue your last conversation |
| `feat status` | Show what is running, waiting, stuck or done |
| `feat doctor` | Check that everything is set up |
| `feat update` | Install the latest version |

## Safety: read this first

- **This is not a sandbox. Use it only on code you trust.** The background sessions do not ask you
  before each step. Claude Code's auto mode checks what they do and blocks what looks dangerous, but they do
  run your project's own code, such as its tests.
- **It does not push by itself.** Pushing is blocked in the background sessions. The agent you talk to
  asks you first.
- **A cloned project cannot quietly start its own programs.** Settings, hooks and tools that would run
  something are blocked, or shown to you first.

These rules stop accidents. They do not stop an agent that is determined to get around them.

## Uninstall

```bash
rm ~/.local/bin/featuresmith ~/.local/bin/feat
```

Each project also has a `.featuresmith/` folder with its settings, specs and plans. Delete it if you do
not need them. [More about uninstalling](docs/reference.md#uninstall)

## More

- [Reference](docs/reference.md): all settings, commands, files and known limits
- [Design](DESIGN.md) and [Contributing](CONTRIBUTING.md)
- [MIT license](LICENSE)
