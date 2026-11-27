# Contributing

The project is not yet published. Before outside contributions are accepted, the owner needs
to confirm the licensing terms (a `LICENSE.md` is present) and a contribution policy.

## Workflow

1. Set up with `scripts/setup.ps1` or `scripts/setup.sh`.
2. Branch from `main`.
3. Add tests with behaviour changes. CPU tests must not need a GPU or a model download.
4. Run `scripts/check.ps1` or `scripts/check.sh`.
5. Update the documentation in the same change.

## Commits

[Conventional Commits](https://www.conventionalcommits.org/): `type(scope): summary`, for
example `fix(workers): terminate the process tree on timeout`. Types: `feat`, `fix`, `docs`,
`test`, `refactor`, `perf`, `build`, `ci`, `chore`.

## Content rules

No copyrighted books or recordings as fixtures; use synthetic or clearly licensed data. No
code copied from other applications. New dependencies and models go into the license
inventory (`python scripts/license_inventory.py`, and `docs/third-party/models.md`).
