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

Use `--format table|json|toon` or `--robot` for machine envelopes. Piped output defaults to JSON; `graph --dot` emits DOT. `--format table` selects table output, and `--quiet` suppresses successful output.

## Execution plans

`seeds plan submit <parent-id> --plan <file>` validates a template blueprint and creates or adopts ordered child issues. The JSON file has `template`, optional `name`, and a `sections` object; feature plans require `context`, `approach`, at least two `steps`, and `acceptance`. A step has a `title` or an `existing_seed`, with optional `type`, `priority`, `labels`, and 1-based `blocks` step indices. `--overwrite` revises an existing plan and matches existing children by title. `--record-decision [--domain <name>]` best-effort runs the local `mulch record <domain> --type decision --title ... --rationale ... --evidence-seeds ... --format json` command after the plan is saved and the Seeds lock is released.

Use `seeds plan create <parent-id>` for an adopt-only plan, then `adopt [--at N|--before ID|--after ID]`, `release`, or `reorder` to maintain its child set and exact execution order. `show` and `list` read `.seeds/plans.jsonl`; `templates`, `prompt`, and `validate` use built-in templates plus `plan_templates` in `.seeds/config.yaml`. Prompt domain inference checks explicit input, issue labels, then path references; when `.mulch/mulch.config.yaml` and the matching `.mulch/expertise/<domain>.jsonl` are present, approach, risks, and acceptance sections receive up to five matching prior-art entries. Missing Mulch data leaves empty prior-art arrays. `edit`, `outcome`, and `review` update plan metadata. Plan writes journal issue and plan JSONL together under the Seeds lock so the next mutation can recover an interrupted write. `tracks` remains the dependency view; plans provide ordered child execution data and do not run workers.
