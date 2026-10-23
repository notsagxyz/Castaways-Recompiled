# Contributing to Castaways Recompiled

Thanks for wanting to help! A few ground rules.

## The short version

- Code is judged on quality, not on where it came from.
- You must understand, and be able to explain, every line you submit.
- PR descriptions and replies must be written by you, **not** generated.
- Accuracy is the bar for anything touching game behaviour.

## Code quality

What matters is whether a change meets or improves the project's patterns and standards, and the
only way to measure that is by reading it. Low-quality code is not merged, whoever or whatever
wrote it.

## If you use AI tools

That's fine, with two rules:

1. **You must be able to explain your changes.** If a reviewer asks why a line exists and you
   can't answer, the PR will be closed. "The AI wrote it" is not an explanation.
2. **Write your own PR description**, in your words: what changed and why.

## Pull requests

- Keep PRs focused: one change per PR where possible. Small PRs get reviewed fast.
- Explain **what** and **why**, and reference the issue if there is one.
- For anything affecting game behaviour, behaving like the original game on a real Wii is the
  goal. Be ready to show that your change doesn't diverge from it.
- Performance changes need a before/after measurement (`projects/castaway/bench_load.ps1`), and
  every optional graphics or CPU cost must be switchable: the project also targets low-end and
  mobile hardware.
- Hard-coded guest addresses must be Castaway's: look them up in the decompilation's
  `symbols.txt` and confirm them in the disassembly (see `projects/castaway/PORT_NOTES.md`).

## Bug reports

Use the issue templates, and attach `console.log` from
`%LOCALAPPDATA%\CastawaysRecompiled\Logs`.

## Legal

- Never include game code, assets, translated output, executables built from the game, or any
  other data derived from the game in a PR, an issue or anywhere else in this project. No
  exceptions.
- By contributing, you agree that your contributions are licensed under the
  [GPL v3.0](LICENSE), like the rest of the project.
