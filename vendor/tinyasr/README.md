# TinyASR, as Weft uses it

Speech recognition by Telegram, from <https://github.com/dkaraush/tinyasr> at commit
`c2e03f26442ab2e4b9e14c3919a85eede2f86d84`, under the [Apache License 2.0](LICENSE).
The crate `tinyasr` 0.1.0 on crates.io is older and under another licence: never use it.

Left out: its models, its C interface and its build without `std`. Changed: those three files' lines in `src/lib.rs`
and `src/lid/mod.rs`, and `Cargo.toml`. To take a newer one, copy `src/` again and take the same out.
