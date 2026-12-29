# seeds

Git-native issue tracker and dependency-graph triage CLI (`seeds`). Issues are stored in `.seeds/issues.jsonl` using the upstream Seeds issue format: `id`, `title`, `status`, `type`, `priority`, ISO-8601 `createdAt`/`updatedAt`, optional `closedAt`, and optional camelCase fields such as `blockedBy`, `blocks`, `labels`, and `extensions`. Unknown upstream fields are preserved. `.seeds/index.db` is a disposable Turso index rebuilt from a projection of that source.

## Commands

- `seeds init` creates `.seeds/config.yaml` with the project name and `.seeds/.gitignore` for disposable files. Issue IDs use the configured project name and a random six-digit hexadecimal suffix.
- `seeds create --title <text> [--type task|bug|feature|epic] [--priority P0..P4] [--labels label1,label2] [--assignee <name>] [--description <text>]`
- `seeds list [--all] [--status open|in-progress|closed] [--type <type>] [--assignee <name>] [--priority P0..P4] [--label <label>] [--ready] [--sort id|priority|title|created|updated] [--limit <n>]`
- `seeds show <id>` / `seeds update <id> [--title <text>] [--description <text>] [--assignee <name>] [--type <type>] [--status <status>] [--priority P0..P4] [--add-label <label>] [--remove-label <label>] [--claim]` / `seeds close <id>... [--reason <text>]`
- `seeds dep add|remove <id> <blocked-by-id>` / `seeds dep list <id>`
- `seeds label add|remove <id> <label>` / `seeds label list <id>`
- `seeds ready` / `seeds blocked` / `seeds search <text>` / `seeds stats`
- `seeds triage` / `seeds graph [--dot]` / `seeds priority` / `seeds insights` / `seeds slack` / `seeds find-cycles`
- `seeds doctor [--fix]` / `seeds completions <bash|zsh|fish|nushell|powershell>`

Use `--json`, `--robot`, or `--format toon` for machine envelopes. Piped output defaults to JSON; `graph --dot` emits DOT. `--format human` selects human-readable output, and `--quiet` suppresses successful output.
