- **Site:** On Android (including tablets and "Desktop site" mode), the
  "Open in TotalDrop" button on `/r` now uses an `intent://` link naming
  `app.totaldrop`, so another app that registered the `totaldrop://` scheme
  cannot claim the transfer code, and the download card highlights Android
  consistently (#507).
