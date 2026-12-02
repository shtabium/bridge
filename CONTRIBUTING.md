# Contributing to Shtabium Bridge

This repository contains Shtabium Bridge. The landing page and hosted backend are maintained separately.

## Before starting

Read [AGENTS.md](AGENTS.md) and the relevant sections of [ARCHITECTURE.md](ARCHITECTURE.md).
Maintainers may also have an ignored local implementation status file. Preserve unrelated working
tree changes and choose the smallest verification that covers the requested behavior. Build,
source checks, mocked checks and live Desktop acceptance are separate claims.

## Branches and pull requests

Target `dev` for focused pull requests. Maintainers may commit directly to `dev`.
Explain what changed, the checks that ran and any platform or live Desktop limits.
Squash merging is the default for individual pull requests. Promote verified work to
`main` when it is ready for public distribution; every new successful main push
can publish a release.

## Commit messages

Use [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/):

```text
<type>(<scope>): <short imperative description>
```

Use `!` before the colon or a `BREAKING CHANGE:` footer for incompatible behavior. Keep the
summary specific, concise and free of a trailing period. Add a body when the reason, safety
boundary or verification result is not obvious.

Common types are:

- `feat` for supported product behavior;
- `fix` for a bug or regression;
- `docs` for documentation;
- `refactor` for behavior-preserving structure changes;
- `perf` for performance work;
- `test` for tests and fixtures;
- `build` for packaging and toolchains;
- `ci` for CI and release automation;
- `chore` for maintenance;
- `revert` for a named rollback.

Use a short existing scope such as `launcher`, `helper`, `gateway`, `ui`, `inject`, `installer`,
`updater`, `storage`, `checkout`, `i18n`, `release`, `deps` or `landing`.

Good examples:

```text
fix(gateway): rebind hosted bearer after helper restart
feat(updater): show signed release notes in the notification inbox
build(installer): register the current-user Windows start menu entry
ci(release): publish signed updates from main
docs(repo): document the public release boundary
```

Avoid vague titles such as `fix stuff`, `updates`, `final` or `work`. Keep one logical change
per commit. Include generated contracts, locale output and lockfiles with the source change
that requires them. Do not commit credentials, prompts, responses, local databases, crash dumps,
release artifacts or user-specific paths.

Commit types describe intent. The pipeline increments the patch version by default; maintainers
can deliberately advance the minor or major version.

## Verification and commit procedure

1. Confirm the intended branch and inspect `git status`.
2. Stage only the files belonging to the current change.
3. Run `git diff --cached --check`.
4. Run the smallest relevant check from `AGENTS.md` and record important limits.
5. Commit with a Conventional Commit title.
6. Attempt the configured signed commit first. Report an unsigned fallback when the signing key
   is unavailable.
7. Push only completed and verified task commits to the matching remote branch.

Documentation-only changes need Markdown/link checks. A native Windows installer change needs
the relevant native Windows build. A live Desktop, signed update, payment or hosted inference
claim needs its corresponding real evidence.

## Releases

Build and verify the relevant Desktop behavior before promoting `dev` to `main`.
CI assigns the next patch number, signs the updater packages and publishes a release
with a numeric tag such as `0.1.1`. Do not create the tag manually.

Add a version section to [CHANGELOG.md](CHANGELOG.md) for user-facing changes and
platform limits. Without a matching section, CI summarizes the commits since the
last release. To start a new minor or major version, set the release version floor
with `node scripts/check-version.mjs --set 0.2.0` and commit the resulting version files.
See the [build guide](docs/implementation/BUILD.md#continuous-integration)
for the checks and signing setup.
