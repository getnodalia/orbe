# Contributing to Orbe

Orbe is written in Rust. [`AGENTS.md`](AGENTS.md) holds the rules that apply to people and agents
alike.

## Reporting a problem

Open an issue at <https://github.com/getnodalia/orbe/issues> with what you did, what you expected,
what happened, your system and the version (`orbe --version`). A small project that shows the
problem helps most.

## Changing the code

```sh
cargo run -p orbe-studio
cargo xtask ci   # format, lints, tests and layers: it has to pass
```

- A change reaches `main` through a pull request, with a test that fails without it.
- Changes to the interface come with a screenshot, in light and dark.
- Commit messages follow Conventional Commits (`feat:`, `fix:`, `docs:`, `chore:`).
