# Gallery test fixture

A gallery with one app, signed with a throwaway key that no longer exists.
`src/gallery.rs` tests against it.

To make a new one, write an app folder as described in `docs/gallery.md`, then run
`tauri signer generate --ci -p test -w test.key`, `cargo run --example gallery -- build …`,
`tauri signer sign` and `cargo run --example gallery -- pack …` (see
`examples/gallery.rs`), and copy the results here with `test.key.pub` as
`test.pub`. The tests expect serial 7 and a German name.
