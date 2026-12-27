# Server and developer notes

How the live sites groupdash.fullstackpartner.com and groupstats.fullstackpartner.com are built, run and deployed.

## groupdash.fullstackpartner.com

Private dashboard: Facebook pages you manage (Graph API, with posting), new posts in your groups
(Chrome extension in `extension/`, since Facebook has no Groups API since 2024), and an AI review of every post (Claude API).

- Code: `/var/www/facebookgroups/api` (Rust, one program on 127.0.0.1:3279, helpers from /opt/smallweb). Test, build and install: `api/deploy.sh`. Data: `/var/lib/fbgroups/app.sqlite`.
- Config: `env.php` (template `env.example.php`). FB app + Claude key can also be set on /settings.
- Service `fbgroups` (user `fbgroups`), nginx `/etc/nginx/conf.d/groupdash.fullstackpartner.com.conf`.
- Cron `/etc/cron.d/fbgroups`: `fbgroups cron` every 5 min runs page moderation (`api/src/ai.rs`) and the next video; page sync + AI review every 15 min. Facebook is left alone while its token is dead. Messages: `journalctl -t fbgroups`.
- Tests: set `FAKE=http://...` and every call to Facebook and Claude goes to that stand-in instead.
- Moderation (/moderation): reads comments + visitor posts on every page, Claude classifies them in batches of 40 against the owner's rules, insults are hidden with `POST /{id}?is_hidden=true` (needs `pages_manage_engagement` + MODERATE task). Unhide by the owner sets verdict `approved` so the AI never re-hides it. Modes: auto / review / off.
- Extension zip is built on the fly at `/extension.zip` with the server URL and token inside.

## Logs of other programs

`api/src/logs.rs`: any program can `POST /api/log?app=NAME&pc=<32 hex>&version=V` with plain text, one entry per line, each may start with
`YYYY-MM-DD HH:MM:SS ` in UTC. No key (the programs are public); 128 KB per call and 3,000 lines per address per hour. Kept 30 days,
at most 50,000 lines, table `app_log`. The owner reads them on `/logs`. Used by the Facebook Stories screensaver instead of log.txt.

## groupstats.fullstackpartner.com

Same app, chosen by host (`is_stats_host()`), code in `api/src/stats.rs`, also at `/stats` on the groups dashboard.
Visitors see fixed example data; the owner (same URL login) sees their own groups: members (+7d/30d), posts per day,
top posters, AI categories, per-group pages at `/group/<id>`. Extension 1.1 reads "N members" + public/private from the
group header and the server keeps one snapshot per group per day in `group_stats`. Posts are dated by first capture.
Own LE cert (webroot), nginx `conf.d/groupstats.fullstackpartner.com.conf`.

Pages (plugin 1.3): the scan first visits groups/joins and pages/?category=your_pages + ?category=liked, then every group and page
from `/api/targets`, oldest scan first. Page header gives followers + likes -> `tracked_pages` + `page_stats` (one row per day).
Page ids: lower-case username or `id:<number>`. Only pages found in those lists are tracked; random profile visits are ignored.

Build the plugin zip: `bin/build-plugin.sh`. Chrome Web Store listing text, screenshots and promo tile: `store/`.
