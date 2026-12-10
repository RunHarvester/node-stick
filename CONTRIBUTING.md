# Contributing to RunHarvester Node for LTE sticks

Thank you for helping. This guide explains how to propose a change and what a pull request needs to be merged.

## Where to start

- **Bug:** open an issue with the bug form. Search first; add your details to an existing issue if there is one.
- **Another stick model:** open an issue with the model, the board marking, `adb shell getprop ro.build.display.id`
  and `adb shell pm list packages | grep -i mifi`. Never post IMEI, IMSI, ICCID or phone numbers.
- **Question or idea:** start a thread in [Discussions](https://github.com/RunHarvester/node-stick/discussions).
- **Security problem:** never in public. Follow [SECURITY.md](SECURITY.md).
- **Larger change** (a new panel page, a new stick family, a new dependency): open an issue or a discussion first, so
  we can agree on the approach before you invest time.

## Development setup

The host checks need only Rust stable:

```sh
git clone https://github.com/RunHarvester/node-stick
cd node-stick
cargo test
```

Building for a stick and installing it are described in [docs/BUILDING.md](docs/BUILDING.md). Read
[docs/HOW-IT-WORKS.md](docs/HOW-IT-WORKS.md) and [AGENTS.md](AGENTS.md) before your first change.

## Before you open a pull request

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
```

- Add or update tests for the behaviour you change; parsers of Android output always get one.
- Try anything that runs on the stick on a real stick and say which model and firmware build in the pull request.
- Update `docs/` when behaviour, files on the stick or the panel API change, and `CHANGELOG.md` ("Unreleased") for
  user-visible changes. Attach a screenshot for anything visible in the panel.

## Commit messages

We use [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/):

```text
fix(panel): keep the session after the stick's clock jumps

The session age was measured with the wall clock, which jumps when the network sets the time.

Signed-off-by: Your Name <you@example.com>
```

Types: `feat`, `fix`, `docs`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `style`, `revert`. A breaking change
adds `!` after the type and a `BREAKING CHANGE:` footer. The subject is at most 100 characters. CI checks every commit
and the pull request title (it becomes the squash commit on `main`). The same check runs locally once you turn on the
repository's hooks:

```sh
git config core.hooksPath .githooks
```

## Developer Certificate of Origin

Every commit must be signed off. By adding a `Signed-off-by` line you certify the
[Developer Certificate of Origin 1.1](https://developercertificate.org/): that you wrote the change or otherwise have
the right to submit it under this project's license.

```sh
git commit -s                         # signs off a new commit
git rebase --signoff origin/main      # signs off the commits already on your branch
```

The name and e-mail must match the commit author. A pull request with an unsigned commit fails the `DCO` check. We do
not ask for a contributor license agreement.

## Review and merge

- CI must be green. The first workflow run of a new contributor waits for a maintainer's approval; that is a security
  measure, not a judgement of your change.
- A maintainer reviews every pull request. Expect questions about security (the panel is the way into the stick),
  data use and what the change does on a stick.
- Pull requests are squash-merged into `main`; the title becomes the commit subject, so make it a good Conventional
  Commit.

## License of contributions

Your contribution is licensed under GPL-3.0-or-later, the license of this repository. The RunHarvester name and logo
are not part of that license; see [TRADEMARKS.md](TRADEMARKS.md).
