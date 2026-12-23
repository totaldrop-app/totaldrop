CI-only fix: allow strictly variant-attached `{ .. }` struct-wildcard
patterns before any `if` guard in `isStaticErrorKeyMatch()` so
`E::RelayLimitExceeded { .. }` from #753 passes `check-terminal-text.mjs`
(#960).
