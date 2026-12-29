# Contributing to Darzi

Thanks for wanting to help. Bug reports are as useful as code.

## Report a bug

[Open an issue](https://github.com/Abudora-0/Darzi/issues/new) and include:

- the version of Darzi and of Windows
- what you did, what you expected and what happened
- the exact error text or a screenshot, with personal details removed

## Suggest a change

Open an issue first for anything bigger than a small fix, so nobody spends a weekend on something that does not fit.

## Set up the project

You need Node.js 22 or newer, Rust (MSVC) and a recent full build of FFmpeg.

```
npm install
npm run tauri dev
```

Before you open a pull request, run the checks:

```
npm run check
npm run testdata
cargo test --manifest-path src-tauri/Cargo.toml -- --test-threads=1
```

The README says which FFmpeg build to use and how to add it.

## Send a pull request

1. Fork the repo and make a branch.
2. Keep to one topic per pull request, and match the style of the code around your change.
3. Say what changed and how you tested it. Add a screenshot if it can be seen.

Fixes to the translations in `docs/i18n` are welcome too, especially from native speakers.

By sending a change you agree that it is released under the [PolyForm Noncommercial License 1.0.0](LICENSE). Everyone taking part follows the [code of conduct](CODE_OF_CONDUCT.md).
