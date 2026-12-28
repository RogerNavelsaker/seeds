# seeds

Git-native issue tracker and dependency-graph triage CLI (`seeds`). Issues are stored in `.seeds/issues.jsonl` using the upstream Seeds issue format: `id`, `title`, `status`, `type`, `priority`, ISO-8601 `createdAt`/`updatedAt`, optional `closedAt`, and optional camelCase fields such as `blockedBy`, `blocks`, `labels`, and `extensions`. Unknown upstream fields are preserved. `.seeds/index.db` is a disposable Turso index rebuilt from a projection of that source.

## Commands

- `seeds init`
- `seeds create --title <text> [--type task|bug|feature|epic] [--priority 0..4] [--labels <label>] [--assignee <name>] [--description <text>]`
- `seeds list [--status open|in-progress|closed] [--label <label>] [--ready]`
- `seeds show <id>` / `seeds update <id> [--status ...] [--priority 0..4]` / `seeds close <id>`
- `seeds dep add|remove <id> <blocked-by-id>`
- `seeds label add|remove <id> <label>`
- `seeds triage` / `seeds graph`
- `seeds doctor`
- `seeds completions <bash|zsh|fish|nushell|powershell>`

Pass `--json` to return the `rhizome` JSON envelope.
