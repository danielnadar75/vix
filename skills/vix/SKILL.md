---
name: vix
description: Use when running inside a vix terminal/agent buffer (VIX_TERMINAL=1), reading or managing vix review comments, or integrating agent status via vix hook / OSC 7501 / OSC 7577.
---

# vix Agent Skill

## 1. Environment Check
- Inside a `vix` PTY buffer: `test "${VIX_TERMINAL:-}" = 1`
- `vix review` works in any Git repo (`.git/vix-review.json`), even outside `VIX_TERMINAL=1`.
- Print this skill from any binary: `vix --skill`

## 2. `vix review` CLI
```sh
vix review list [--json] [--all] [--file <path>] [--kind file|terminal] [--session <name>]
vix review add <file>:<line> <msg...> [--side new|old] [--author <name>]
vix review resolve <id>      # mark resolved (<id> or #<id>)
vix review reopen <id>       # reopen comment
vix review delete <id>       # delete comment
vix review clear [--resolved]
vix review path              # print .git/vix-review.json path
```
- Prefer `--json`; `list` returns open comments by default (`--all` includes resolved).
- `add` defaults to `--side new` and `--author agent`.
- JSON fields: `id`, `file`, `line`, `side` (`new|old`), `line_text`, `author`, `body`, `resolved`, `created_at` (plus `kind`, `session` for terminal comments).

## 3. `vix hook` & OSC 7501 / 7577
```sh
vix hook claude              # handle Claude Code hook JSON on stdin
vix hook codex               # handle Codex CLI hook payload
vix hook print-config        # print ready-to-paste hook config
vix hook emit <state> [opts] # emit status directly
```
- Writes escape sequences to `/dev/tty` only when `VIX_TERMINAL=1` (no-op otherwise; `stdout`-safe).
- **OSC 7501** (status): `ESC ] 7501;state=working|blocked|error|done|idle|clear:kind=permission|question|auth|notification:progress=0..100:title=...:msg=... BEL`
- **OSC 7577** (control): gated by `OSC7577_TOKEN`; prefer `vix hook` over raw escapes.

## 4. Workspaces, Inbox & Preview
- Users can manage folders and Git worktrees via `<leader>w`, `<leader>fw`, `]w`/`[w`, or `:ws` (`w` creates a worktree; `Ctrl+a` spawns an agent).
- The Global Agent Inbox (`<leader>a`, `Tab` scope) tracks waiting sessions across all workspaces.
- Clicking file paths or pressing `gf` in terminal copy mode opens a transient right-side preview split (`q` closes).

## 5. Safety Invariants
- **Never** run bare `vix` or `vix <file>` from a non-interactive shell (launches full-screen TUI).
- **Never** edit `~/.vixrc` without explicit user consent.
- Exit codes: `0` ok, `1` error, `2` usage.
