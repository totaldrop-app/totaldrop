- **Core, Android, Mail Worker:** Reject `CONIN$`, `CONOUT$`, `CLOCK$`,
  superscript `COM`/`LPT`, and `ALM`/`LRM`/`RLM` bidi marks in
  `totaldrop-proto`; guard Android `SharedFiles.copyNow` size summation
  against `Long` overflow; harden `server/mail-worker` recipient and loop
  checks; bundle and register SIL OFL 1.1 font licenses in Flutter (#1006).
