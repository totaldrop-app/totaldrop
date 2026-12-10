- **Site:** Attach baseline security headers (HSTS, CSP, Referrer-Policy,
  COOP/CORP, Permissions-Policy) to all Cloudflare Pages Function 301
  redirects, pin Android `/r` fallback links to `package=app.totaldrop` via
  `intent://`, and update `/r` hash changes in place without reloading
  (#507, #771).
