# Facebook Group & Page Stats: Chrome extension and dashboard

**Track member growth, followers and new posts for every Facebook group you are in and every Facebook Page you run or follow, on one dashboard.** A free Chrome extension reads the numbers while you browse Facebook and sends them to your own dashboard at [groupstats.fullstackpartner.com](https://groupstats.fullstackpartner.com/).

Facebook removed the Groups API in 2024, so no website can read your groups any more, not even with Login with Facebook. This extension fills that gap, read only.

![Overview dashboard showing member growth and posts per day for all Facebook groups and pages](store/screenshot-1-overview.png)

## Features

- **Facebook group analytics:** members of every group you are in, with growth over 7 and 30 days
- **Facebook Page insights:** followers and likes of every Page you run or follow, with growth
- **Activity:** posts per day in each group, the most active posters and what people post about
- **AI review (optional):** leads and spam flagged by Claude
- **Sortable table:** find your fastest growing or most active group in one click
- **Per-group pages** with history charts
- **Daily auto-scan** while Chrome is open
- **Page moderation (dashboard):** AI hides insulting comments on Pages you manage, by your own rules
- **Read only:** never posts, likes, comments or sends messages

| Groups | Pages | One group |
|---|---|---|
| ![Table of Facebook groups sorted by member growth](store/screenshot-2-groups.png) | ![Table of Facebook Pages with followers and likes](store/screenshot-3-pages.png) | ![Single Facebook group with member and post history](store/screenshot-4-group.png) |

## Install

**Chrome Web Store:** once approved, an "Add to Chrome" button appears on [groupstats.fullstackpartner.com](https://groupstats.fullstackpartner.com/).

**Without the store:**
1. Download `group-stats-plugin-<version>.zip` from the [latest release](https://github.com/OleOldhoj/facebookgroups/releases/latest) and unzip it.
2. Open `chrome://extensions`, turn on **Developer mode**, click **Load unpacked** and pick the folder.
3. Open [groupstats.fullstackpartner.com](https://groupstats.fullstackpartner.com/) and log in. The extension connects by itself.

## How it works

1. Press **Scan now** on the dashboard.
2. A small window visits your group and Page lists, then each group and Page, about one every 20 seconds.
3. The numbers go to your dashboard, which keeps one snapshot per group and Page per day, so growth charts build up over time.
4. After that it scans once a day by itself. You can turn this off in the extension.

## FAQ

**Is there a Facebook Groups API?**
Not any more. Meta shut down the Groups API in 2024. This extension reads the group pages you can already see in your own browser instead.

**Is it safe for my Facebook account?**
It only reads pages you can open yourself, at a slow pace, and never posts or clicks anything on Facebook.

**Where does my data go?**
Only to your own dashboard. Nothing is sold or shared.

**Can I see stats for groups I'm not a member of?**
No. Only groups you are in and Pages you run or follow.

**Does it work in Edge, Brave or Opera?**
Any Chromium browser that can load Chrome extensions should work. Firefox is not supported.

## Tech

Chrome extension (Manifest V3, plain JavaScript) in `extension/`. Server in Rust with SQLite in `api/`, Facebook Graph API for Pages, Claude API for the AI review. Developer and server notes: [docs/SERVER.md](docs/SERVER.md).

Not made by or affiliated with Meta or Facebook.
