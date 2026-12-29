- **CI:** Reject committed Git merge conflict markers (`<<<<<<<`, `|||||||`,
  `>>>>>>>`, and matching `=======` lines) in tracked text files via
  `tools/check-conflict-markers.mjs`, wired into `Agent instructions` while
  preserving standalone TLA+ and Markdown dividers (#969).
