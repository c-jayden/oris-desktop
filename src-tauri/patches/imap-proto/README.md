# imap-proto 0.10.2 compatibility patch

This is the published `imap-proto` 0.10.2 source used by `imap` 2.4.1.
Upstream: https://github.com/djc/tokio-imap/tree/08f269400ec95b176d30cac7b23730820fe94d7e/imap-proto

Local changes are limited to compiler compatibility:

- Remove trailing semicolons from four forwarding macro arms in `src/macros.rs`.
  They return parser results; the old spelling triggers
  `semicolon_in_expressions_from_macros` and will become a compiler error.
- Spell six already-inferred lifetimes as `'_` so signatures remain unambiguous.
- Remove the unused numeric payload of the private initial parser state. It was
  always constructed as zero and ignored; subsequent states still carry offsets.

No parser rules, public type meanings or dependency versions are changed. Both
upstream licenses are retained. The Cargo patch also applies transitively inside
`imap`, so two parser implementations are not introduced.

Keep this patch until the IMAP client can use a compatible upstream parser without
the warning. Do not edit the Cargo registry cache or suppress the lint globally.
