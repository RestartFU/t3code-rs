# t3code-rs

> **Unofficial.** Not affiliated with, endorsed by, or maintained by T3 Tools, Inc.

A Rust front for the T3 Code server that answers reconnects without waiting on Node. See
[RestartFU/t3code-rs](https://github.com/RestartFU/t3code-rs).

```sh
npm install -g t3code-rs
t3code-rs
```

The package is a small launcher. On first run it downloads the `t3code-rs` executable for your
platform from the GitHub Release into `~/.t3code-rs/runtime/versions/<version>` and checks it
against the release's `SHA256SUMS`. The executable then installs the T3 Code server it fronts from
the upstream release into `~/.t3/runtime/versions/<version>`, unless that version is already there.
