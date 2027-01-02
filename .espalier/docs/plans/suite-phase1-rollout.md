# Seeds Phase 1 implementation and packaging rollout

The authoritative steps live in `.espalier/plans.jsonl` under `suite-phase1-rollout`; its owning local seed is `suite-phase1-local-plan-0a4b7f`.

1. Review the global rollout and local graph. A reviewed candidate Rhizome revision is allowed for development of each source slice.
2. Implement stats wiring and explainable triage independently. Migrate store locks; guarded close depends on that migration.
3. Implement guarded close with Shared `--plan`, Exclusive `--apply <token>`, one `.seeds/lock`, normalized reason, stale-token detection, and replay rejection.
4. Verify all approved CLI acceptance in `docs/specs/suite-phase1.md`, plus compatibility behavior for each slice.
5. After `main-55b710` records the actual merged 40-hex Rhizome revision, pin it and rerun final source acceptance for every slice. Send source revision and evidence to `main-2b7200`.
6. Only after all source slices pass final acceptance against that merged pin, proceed with independent nixpkg-seeds packaging. Restore `doCheck`, update revision/cargo hash/lock as needed, run `nix build`, and report package revision, hash, lock changes, command/result, and channel evidence to `main-f33057`.
