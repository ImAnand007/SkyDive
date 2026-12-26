# Checklist: SkyDive

Checked on 25 December 2026. Update a line when it changes, and check the whole list before you publish.

9 done, 12 to do, 1 need you, 18 not needed.

## Tests and releases

| | Item | Status | Note |
|---|---|---|---|
| [ ] | CI/CD | To do | No git repository or automatic checks yet. |
| [x] | Unit tests | Done | 38 passed on 25 December: 32 for the safety rules and local model, 6 for the panel. |
| [ ] | Smoke tests | To do | The test that uses the real mouse was not run, because it takes over the computer. |
| [x] | Regression tests | Done | cargo test and npm test. |
| [x] | Dependency audit | Done | 634 packages checked. No known security problems. Three (zbus_names, zvariant, zvariant_derive) are no longer maintained. |
| [ ] | Tested on several devices | To do | Tested only on this PC. |
| [ ] | Tested on slow networks | To do | Not measured. |
| – | Staging environment | Not needed | Runs only on your PC. Needed once it is online. |
| [ ] | Rollback plan for bad deploys | To do | No git history. The 24 December backup in _backup_2026-12-24 is the only way back. |

## Security

| | Item | Status | Note |
|---|---|---|---|
| – | Auth on every endpoint | Not needed | No accounts and no private endpoints. |
| [x] | Secrets kept out of the project | Done | The Claude key is kept in Windows Credential Manager. |
| – | Leaked keys rotated | Not needed | No leaked key was found. |
| [x] | Rate limiting | Done | Stops at a step, time and token limit. |
| – | Email auth (SPF, DKIM, DMARC) | Not needed | Sends no email. |

## Running it

| | Item | Status | Note |
|---|---|---|---|
| [ ] | Logging | To do | Keeps no log file. |
| [ ] | Error tracking | To do | A log file on this PC is enough. |
| – | Alerting | Not needed | Nothing is running online. |
| – | Uptime monitoring | Not needed | Not online. |
| [ ] | Performance monitoring | To do | No measurements are kept. |
| – | Analytics | Not needed | Not online. |
| [ ] | Spend caps and billing alerts | Needs you | One task stops at 400,000 tokens. Also set a monthly limit in your Anthropic account. |
| – | Database or data backup | Not needed | No database. |
| [x] | Restore actually tested | Done | The 24 December project backup was unpacked on 25 December: all 390 files across all projects came back. Work done after that date is not in it. |
| – | Caching | Not needed | Not online. |
| – | Custom domain and SSL | Not needed | A desktop program. |

## AI

| | Item | Status | Note |
|---|---|---|---|
| [ ] | Evals | To do | No set of tasks that is scored against the real model. |
| [ ] | Prompt injection tests | To do | The prompt says text on the screen is never an instruction, and risky actions ask first. I found no test that tries an attack on a real model. |
| [ ] | Fallback when the model is down | To do | If Claude cannot be reached the task stops with a clear message. You can pick the model on this PC, but it does not switch by itself. |
| [x] | Token limits and context overflow | Done | Old steps are shortened and a task stops at 400,000 tokens. |

## Pages and people

| | Item | Status | Note |
|---|---|---|---|
| [x] | 404, 500, empty and loading states | Done | Clear messages for a bad key, a rate limit and no internet. |
| [ ] | Accessibility | To do | No full keyboard or screen reader check of the panel. |
| – | SEO and AEO (sitemap, robots.txt, structured data) | Not needed | A desktop program, not a website. |
| – | OG images and favicon | Not needed | A desktop program, not a website. |
| – | Optimised images | Not needed | No web images. |
| – | Privacy policy and terms | Not needed | The README explains where screenshots go. A policy is needed only if you give it to others. |
| – | Cookie consent | Not needed | Sets no cookies. |
| – | People can delete their account and data | Not needed | No accounts. |
| – | Password reset | Not needed | No accounts. |
| – | Email verification | Not needed | No accounts. |
| [x] | README | Done | README.md |
