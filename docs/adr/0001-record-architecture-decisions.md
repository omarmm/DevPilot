# 0001 — Record architecture decisions

* Status: Accepted · Date: 2026-12-14

## Context
The repository had no ADR or spec convention. The platform transformation involves several decisions that are expensive to reverse.

## Decision
Record significant decisions as ADRs in `docs/adr/`. Feature-level behaviour specifications go in `docs/specs/`. Each pull request that changes an accepted decision adds a superseding ADR.

## Consequences
Reviewers can see *why* the code looks as it does. The cost is a small amount of writing per decision.
