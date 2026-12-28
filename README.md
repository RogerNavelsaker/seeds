# seeds

Git-native issue tracker and dependency-graph triage CLI (`sd`). Issues are stored in `.seeds/issues.jsonl` using the upstream Seeds issue format: `id`, `title`, `status`, `type`, `priority`, ISO-8601 `createdAt`/`updatedAt`, optional `closedAt`, and optional camelCase fields such as `blockedBy`, `blocks`, `labels`, and `extensions`. Unknown upstream fields are preserved. `.seeds/index.db` is a disposable Turso index rebuilt from a projection of that source.

## Commands

- `sd init`
- `sd create --title <text> [--type task|bug|feature|epic] [--priority 0..4] [--labels <label>] [--assignee <name>] [--description <text>]`
- `sd list [--status open|in-progress|closed] [--label <label>] [--ready]`
- `sd show <id>` / `sd update <id> [--status ...] [--priority 0..4]` / `sd close <id>`
- `sd dep add|remove <id> <blocked-by-id>`
- `sd label add|remove <id> <label>`
- `sd triage` / `sd graph`

Pass `--json` to return the `rhizome` JSON envelope.
