# Homebrew distribution

**Decision recorded. Publication is deferred.**

Use `omework/homebrew-tap` as a shared Homebrew repository. The name
`tap` leaves room for other Omework tools. Homebrew strips the
`homebrew-` prefix for the short GitHub name `omework/tap`.

The planned formula is `Formula/corbo.rb`. The package name is `corbo`
and the executable remains `corboc`. Once published, users can install
the formula with `brew install omework/tap/corbo`.

Ship the compiler and the matching std sources together under the same prefix.

```text
bin/corboc
share/corbo/stdlib/src/
```

The [package loader](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/package/graph.rs) already searches this layout
relative to the resolved executable. The formula test should check a program
that imports std through the linked executable with `CORBO_STDLIB_DIR` unset.

See [Homebrew tap naming](https://docs.brew.sh/Taps#repository-naming-conventions).
