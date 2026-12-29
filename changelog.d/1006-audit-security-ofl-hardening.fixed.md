- **Core, Android, Mail Worker:** Reject `CONIN$`, `CONOUT$`, `CLOCK$`,
  and superscript `COM`/`LPT` reserved names in `totaldrop-proto` (keeping
  `ALM`/`LRM`/`RLM` direction marks allowed for RTL filenames); guard
  Android `SharedFiles.copyNow` size summation against `Long` overflow;
  harden `server/mail-worker` recipient checks and drop `Precedence: junk`
  in automated-loop checks; bundle and register SIL OFL 1.1 font licenses
  in Flutter (#1006).
