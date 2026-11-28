- **Site:** First-time visitors whose browser prefers another language now
  redirect from the six English pages before the page body is painted,
  avoiding the English flash and speeding up the first translated view
  without inline scripts, while translated pages keep `lang.js` deferred
  and explicit `?lang=` links consistently take precedence over a saved
  browser choice even when storage is read-only (#554).
