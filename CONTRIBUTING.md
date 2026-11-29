# Contributing to Shtabium Bridge

Bridge is prepared on the internal `dev` branch before its final migration to a public GitHub
repository. The public migration boundary currently covers Bridge only. Landing remains a
separate preparation scope.

## Before starting

Read [AGENTS.md](AGENTS.md) and the relevant sections of [ARCHITECTURE.md](ARCHITECTURE.md).
Maintainers may also have an ignored local implementation status file. Preserve unrelated working
tree changes and choose the smallest verification that covers the requested behavior. Build,
source checks, mocked checks and live Desktop acceptance are separate claims.

## Branches and pull requests

The current internal workflow commits completed work directly on `dev` and keeps `main` for
release preparation. Do not create a feature branch or rewrite a published branch unless the
maintainer explicitly changes that policy.

After the GitHub migration, use short-lived branches and pull requests targeting `dev`. Keep
each pull request focused on one independently reviewable change. The pull request description
should explain the change, why it is needed, checks that ran, and any Desktop, platform, live
service, signing or rollout limits. Squash-merge is the default public-history policy for a
coherent pull request.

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
ci(release): publish semver-tagged signed artifacts
docs(repo): document the public release boundary
```

Avoid vague titles such as `fix stuff`, `updates`, `final` or `work`. Keep one logical change
per commit. Include generated contracts, locale output and lockfiles with the source change
that requires them. Do not commit credentials, prompts, responses, local databases, crash dumps,
release artifacts or user-specific paths.

`feat` normally maps to a SemVer minor release, `fix` to a patch release, and a breaking change
to a major release. The release pipeline owns the actual application version and tag.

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

## Release commits and tags

Release preparation uses an explicit commit such as:

```text
chore(release): prepare 0.1.0
```

Create the matching `v0.1.0` tag on `main` after verifying the candidate on the supported
platforms. The tag starts signing and publication. Release notes should include known
platform or feature limits.
