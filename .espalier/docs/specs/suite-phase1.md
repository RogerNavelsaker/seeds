# Seeds Phase 1 local implementation contract

The authoritative contract lives in `.espalier/specs.jsonl` under `suite-phase1`. The owning local seed is `suite-phase1-local-plan-0a4b7f`; coordinator references remain `main-2b7200` and `main-55b710`.

## Shared stats

Seeds adopts the suite-wide global `--stats` contract. Compare compact successful or failure Envelope JSON and TOON UTF-8 byte lengths without a trailing newline; compute the signed percentage in `i128`. `--stats` reports on stderr even with `--quiet`, including parse errors and all output modes. Keep root-global `--stats` separate from the `stats` subcommand.

## Explainable robot triage

Keep normal `seeds triage --robot` array output sorted score descending, priority ascending, then ID ascending; `data[0]` remains the top pick and an empty array means no ready candidates. Preserve `criticalPathLength`; include `claim_cmd`, `claim_argv`, `reasons`, and `blocks_count`. `--top-pick` takes precedence over `--limit` and returns one `TriageItem` or `null`. `triage --as <name>` and `update --claim --as <name>` use the same `default_agent`; with `USER` absent, both fall back to `agent`.

Acceptance commands include `seeds triage --robot`, `seeds triage --robot --top-pick`, `seeds triage --robot --limit 3 --top-pick`, and `seeds triage --robot --top-pick --as alice`. Verify the single-item/null shape, fields, and ordering. Claim output must be `claim_cmd: "seeds"` and `claim_argv: ["seeds", "update", "<id>", "--claim", "--as", "alice"]`; run `seeds update <id> --claim --as alice` and verify the same agent is claimed. Run both triage and claim with `USER` removed to verify fallback to `agent`. Triage has no store-lock migration prerequisite.

## Store locks

Migrate Seeds store locks to symlink-safe nofollow acquisition. Exercise the normal CLI with `.seeds` replaced by a symlink to a separate store: `seeds list` must fail closed with Conflict exit 4, without reading or writing through the symlink. Preserve shared/exclusive semantics and existing lock compatibility coverage.

## Guarded close

Use one `.seeds/lock`. `seeds close <ids...> [--reason <text>] --plan` takes Shared and reads records directly without index rebuild. `seeds close <ids...> [--reason <text>] --apply <token>` takes Exclusive and calls lock-free internal mutation helpers. The ID list and normalized reason must match between plan and apply; omitted and empty reasons both normalize to `null`.

A successful preview exits 0 and does not mutate. A valid apply exits 0 and closes the selected records. A stale token returns Conflict exit 4 and includes a fresh token; replay returns Conflict exit 4. Invalid flags/arguments return Usage exit 2, and missing IDs return NotFound exit 3. Test stale state by changing an affected record after preview, then applying the old token.

## Source and packaging gates

Every source slice may use a reviewed candidate Rhizome revision for development. Final source acceptance and the independent nixpkg-seeds package lane require the actual merged 40-hex revision recorded by `main-55b710`; record it as verification evidence, not as another approved seed. Packaging waits on every source slice, restores `doCheck` in `nixpkg-seeds/main/nix/package.nix`, updates package revision and cargo hash/lock as needed, and records the `nix build` result and channel evidence.
