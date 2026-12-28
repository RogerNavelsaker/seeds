# seeds

Git-native issue tracker and dependency-graph triage CLI (`sd`). Issues are stored in `.seeds/issues.jsonl`; `.seeds/index.db` is a disposable Turso index rebuilt from that source.

## Commands

- `sd init`
- `sd create <title> [--priority 0..4] [--label <label>] [--parent <id>]`
- `sd list [--status open|in-progress|closed] [--label <label>] [--ready]`
- `sd show <id>` / `sd update <id> [--status ...] [--priority 0..4]` / `sd close <id>`
- `sd dep add|rm <id> <blocked-by-id>`
- `sd label add|rm <id> <label>`
- `sd triage` / `sd graph`

Pass `--json` to return the `rhizome` JSON envelope.
