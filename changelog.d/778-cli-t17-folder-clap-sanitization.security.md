- **Command line:** Name hidden control and Bidi characters in destination
  folder messages (`cliNoFolder`, `cliFolderNotWritable`,
  `cliFolderNotKept`, `cliPromptSave`) and render `clap` errors and
  `--help` with `Styles::plain()` through `reveal_text` so escape sequences
  in arguments or `argv[0]` are named instead of stripped or sent raw to the
  terminal (#778, T17).
