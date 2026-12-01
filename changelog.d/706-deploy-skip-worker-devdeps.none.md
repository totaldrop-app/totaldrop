Narrow Cloudflare Worker deploy triggers in `.github/workflows/deploy.yml`
to `src/**`, `wrangler.jsonc`, and `tsconfig.json` so devDependency, test,
and README-only updates do not queue waiting deploys in the `cloudflare`
environment; enforce lockstep via `server/tools/test-deploy-triggers.mjs`
(wired in `server.yml`, `ci.yml` `server`/`site` area filters, and
`.pre-commit-config-extra.yaml`) and document the `wrangler` bump
trade-off in `docs/surec.md` (#706).
